#![windows_subsystem = "windows"]
mod backend;
mod control;
mod limit;
mod service;
mod settings;
mod windows;
use settings::Settings;
mod tray;
mod update;
use base64::Engine;
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
mod monitor;
mod nettest;
mod probe;
mod router;
mod sockets;
#[cfg(test)]
mod tests;
use monitor::*;
use router::*;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    ptr::null_mut,
    sync::mpsc,
    time::{Duration, Instant},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::WindowBuilder,
};
use windows_sys::Win32::UI::Shell::*;
fn admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}
fn elevate() -> bool {
    use std::os::windows::ffi::OsStrExt;
    let file: Vec<_> = std::env::current_exe()
        .unwrap()
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    unsafe {
        ShellExecuteW(
            null_mut(),
            "runas\0".encode_utf16().collect::<Vec<_>>().as_ptr(),
            file.as_ptr(),
            "--handoff\0".encode_utf16().collect::<Vec<_>>().as_ptr(),
            null_mut(),
            1,
        ) as usize
            > 32
    }
}
fn persist(file: &std::path::Path, cfg: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(file.parent().unwrap())?;
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(cfg)?)?;
    std::fs::rename(tmp, file)
}
fn worker(tx: EventLoopProxy<String>, rx: mpsc::Receiver<String>) {
    if rx.recv().as_deref() != Ok("ready") {
        return;
    }
    let bytes = Counters::default();
    let mut client = service::connect();
    let privileged = admin() || client.is_some();
    let trace = if client.is_some() {
        Err(String::new())
    } else {
        track(bytes.clone())
    };
    let folder =
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Splitter");
    let file = folder.join("settings.json");
    let mut cfg: Settings = std::fs::read(&file)
        .ok()
        .and_then(|d| serde_json::from_slice(&d).ok())
        .unwrap_or_default();
    if !cfg.profiles.contains_key(&cfg.profile) {
        cfg = Settings::default()
    }
    let mut health = std::collections::BTreeMap::new();
    let (ht, hr) = mpsc::channel::<(String, String, bool)>();
    let (ut, ur) = mpsc::channel();
    let updater = update::start(folder.join("Updates"), cfg.updates, ut);
    let mut update = json!({"state":"idle"});
    let mut next = Instant::now();
    let mut nets = Nets::new();
    let mut engine: Option<Router> = None;
    let mut enabled = cfg.restore && cfg.enabled && privileged;
    cfg.combine &= enabled;
    let mut error = String::new();
    let mut seen = HashSet::new();
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut recent = std::collections::BTreeMap::<String, Instant>::new();
    let mut tests = nettest::Runs::default();
    let mut running = apps(Default::default(), 1.);
    loop {
        let mut icons = serde_json::Map::new();
        if last.elapsed() >= Duration::from_secs(1) {
            let dt = last.elapsed().as_secs_f64();
            last = Instant::now();
            let rates = std::mem::take(&mut *bytes.lock().unwrap());
            nets = networks(&nets, dt);
            tests.retain_connected(&nets);
            running = apps(rates, dt);
            recent.retain(|p, t| running.contains_key(p) && t.elapsed() < Duration::from_secs(5));
            for path in running.keys() {
                if running[path].rate != [0, 0] {
                    recent.insert(path.clone(), Instant::now());
                }
                if !seen.contains(path) {
                    if let Some(b) = icon(path) {
                        icons.insert(path.clone(), Value::String(b));
                    }
                    seen.insert(path.clone());
                }
            }
        }
        while let Ok(text) = ur.try_recv() {
            if text["state"] == "exit" {
                let _ = tx.send_event("exit".into());
                return;
            }
            update = text;
        }
        if cfg.health && Instant::now() >= next {
            next = Instant::now() + Duration::from_secs(20);
            for (id, n) in &nets {
                let (id, n, ht) = (id.clone(), n.clone(), ht.clone());
                std::thread::spawn(move || {
                    let ok = [[1, 1, 1, 1], [8, 8, 8, 8]]
                        .into_iter()
                        .any(|ip| windows::dial(n.index, ip.into(), 443).is_ok());
                    let _ = ht.send((id, n.ip, ok));
                });
            }
        }
        health.retain(|id, _| nets.contains_key(id) && cfg.health);
        while let Ok((id, ip, ok)) = hr.try_recv() {
            if nets.get(&id).is_some_and(|n| n.ip == ip) {
                health.insert(id, ok);
            }
        }
        if cfg.expire() {
            let _ = persist(&file, &cfg);
        }
        let rules = cfg.effective(&nets, &health);

        if !cfg.combine && cfg.profiles[&cfg.profile].is_empty() {
            enabled = false
        }
        let snapshot = if let Some(pipe) = client.as_mut() {
            match service::request(pipe, &cfg, &health, enabled) {
                Ok(s) => s,
                Err(e) => {
                    tray::message(&format!(
                        "Routing service disconnected: {e}. Relaunch Splitter."
                    ));
                    let _ = tx.send_event("exit".into());
                    break;
                }
            }
        } else {
            backend::tick(&mut engine, &nets, &cfg, &health, enabled)
        };
        if client.is_some() {
            *bytes.lock().unwrap() = snapshot.rates;
        }
        enabled = snapshot.enabled;
        cfg.combine &= enabled;
        let live = snapshot.live;
        if !snapshot.error.is_empty() {
            error = snapshot.error;
        }
        let observed = snapshot.observed;
        let state = json!({"recent":recent.keys().collect::<Vec<_>>(),"meterError":trace.as_ref().err(),"config":cfg,"health":health,"effective":rules,"update":update,"version":env!("CARGO_PKG_VERSION"),"observed":observed,"nets":nets,"apps":running,"rules":rules,"service":client.is_some(),"admin":privileged,"meter":trace.is_ok()||snapshot.meter,"enabled":enabled,"live":live,"starting":snapshot.starting,"error":error,"icons":icons});
        if tx.send_event(state.to_string()).is_err() {
            break;
        }
        let msg = match rx.recv_timeout(
            Duration::from_secs(
                if cfg.eco && tray::HIDDEN.load(std::sync::atomic::Ordering::Relaxed) {
                    4
                } else {
                    1
                },
            )
            .saturating_sub(last.elapsed()),
        ) {
            Ok(s) => s,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        if msg == "quit" {
            break;
        }
        if msg == "ready" {
            seen.clear();
            continue;
        }
        let Ok(m) = serde_json::from_str::<Value>(&msg) else {
            continue;
        };
        if m["action"] == "directory" {
            let sender = tx.clone();
            std::thread::spawn(move || {
                let _ = sender.send_event(format!("test:{}", nettest::directory()));
            });
            continue;
        }
        if m["action"] == "cancelTest" {
            if let Some(id) = m["id"].as_str() {
                tests.stop(id);
            }
            continue;
        }
        if m["action"] == "test" {
            let Some(id) = m["id"].as_str() else { continue };
            let cancel = tests.start(id);
            let sender = tx.clone();
            let net = m["id"].as_str().and_then(|id| nets.get(id)).cloned();
            std::thread::spawn(move || {
                let emit = |data: Value| {
                    let _ = sender.send_event(format!(
                        "test:{}",
                        json!({"id":m["id"],"seq":m["seq"],"data":data})
                    ));
                };
                let result = net
                    .ok_or_else(|| "Network disconnected".to_owned())
                    .and_then(|n| nettest::run(&n, &m, &cancel, emit));
                emit(
                    json!({"done":true,"error":result.err(),"canceled":cancel.load(std::sync::atomic::Ordering::Relaxed)}),
                );
            });
            continue;
        }
        error.clear();
        match m["action"].as_str() {
            Some("combine") if privileged => {
                if cfg.members(&nets, &health).len() < 2 {
                    error = "Select at least two available networks".into();
                    continue;
                }
                enabled = true;
                cfg.enabled = true;
                cfg.combine = true;
            }
            Some("toggle") if privileged && (enabled || !cfg.profiles[&cfg.profile].is_empty()) => {
                cfg.combine = false;
                enabled = !enabled;
                cfg.enabled = enabled;
            }
            Some("resetRules") => {
                enabled = false;
                engine = None;
                cfg.enabled = false;
                cfg.combine = false;
                for profile in cfg.profiles.values_mut() {
                    profile.clear();
                }
            }
            Some("reset") => {
                enabled = false;
                engine = None;
                if cfg.startup {
                    if let Err(e) = windows::startup(false) {
                        error = e.to_string();
                        continue;
                    }
                }
                cfg = Settings::default();
            }
            Some("profile") => {
                if let Some(n) = m["name"].as_str() {
                    if cfg.profiles.contains_key(n) {
                        cfg.profile = n.into();
                    }
                }
            }
            Some("save") => {
                if let Ok(mut new) = serde_json::from_value::<Settings>(m["config"].clone()) {
                    if !new.profiles.contains_key(&new.profile) {
                        continue;
                    }
                    if cfg.startup != new.startup {
                        if let Err(e) = windows::startup(new.startup) {
                            error = e.to_string();
                            new.startup = cfg.startup;
                        }
                    }
                    if new.health != cfg.health {
                        next = Instant::now();
                    }
                    new.enabled = if new.restore && !cfg.restore {
                        enabled
                    } else {
                        cfg.enabled
                    };
                    new.combine = cfg.combine;
                    if cfg.combine
                        && new.selected != cfg.selected
                        && new.members(&nets, &health).is_empty()
                    {
                        error = "Keep at least one available network selected".into();
                        continue;
                    }
                    cfg = new;
                }
            }
            Some(action @ ("update" | "download" | "applyUpdate")) => {
                if !matches!(
                    update["state"].as_str(),
                    Some("applying" | "downloading" | "checking")
                ) && (action != "applyUpdate" || update["state"] == "ready")
                {
                    let _ = updater.send(action.into());
                    update["state"] = json!(match action {
                        "download" => "downloading",
                        "update" => "checking",
                        _ => "applying",
                    });
                }
                continue;
            }
            Some("export") => {
                let _ = std::fs::create_dir_all(&folder);
                let path = folder.join("diagnostics.json");
                let data = json!({"version":env!("CARGO_PKG_VERSION"),"log":m["log"],"admin":admin(),"adapters":nets.len(),"health":health,"live":live,"meter":trace.is_ok()});
                if let Err(e) = std::fs::write(path, serde_json::to_vec_pretty(&data).unwrap()) {
                    error = e.to_string()
                } else {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(&folder)
                        .spawn();
                }
                continue;
            }
            _ => continue,
        }
        if let Err(e) = persist(&file, &cfg) {
            error = e.to_string();
        }
    }
    drop(engine);
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--service") {
        service::dispatch();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--test-tunnel") {
        let result = probe::run();
        let _ = std::fs::write(
            std::env::current_exe()
                .unwrap()
                .with_file_name("probe-result.txt"),
            format!("{result:?}"),
        );
        return;
    }
    if !admin() {
        if std::env::args().nth(1).as_deref() != Some("--handoff") {
            elevate();
        }
        return;
    }
    if !tray::acquire() {
        return;
    }
    let app_id: Vec<u16> = "Sajadath.Splitter.Desktop\0".encode_utf16().collect();
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());
    }
    let el = EventLoopBuilder::<String>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Splitter")
        .with_decorations(false)
        .with_window_classname(tray::CLASS)
        .with_theme(Some(tao::window::Theme::Dark))
        .with_inner_size(LogicalSize::new(1060., 750.))
        .with_min_inner_size(LogicalSize::new(820., 585.))
        .build(&el)
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let proxy = el.create_proxy();
    let close = el.create_proxy();
    let stop = tx.clone();
    let hwnd = window.hwnd() as _;
    let profile = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
        .join("Splitter")
        .join(if admin() { "WebViewAdmin" } else { "WebView" });
    let mut context = wry::WebContext::new(Some(profile));
    let html = include_str!("ui.html").replace(
        "__BRAND__",
        &base64::engine::general_purpose::STANDARD.encode(include_bytes!("../assets/Splitter.png")),
    );
    let _ = tray::SHOW.set(el.create_proxy());
    let popup = WindowBuilder::new()
        .with_title("Splitter Quick Controls")
        .with_window_classname("Splitter.Routing.Quick")
        .with_always_on_top(true)
        .with_decorations(false)
        .with_skip_taskbar(true)
        .with_resizable(false)
        .with_transparent(true)
        .with_visible(false)
        .with_inner_size(LogicalSize::new(338., 365.))
        .build(&el)
        .unwrap();
    for (h, backdrop) in [(hwnd, 1i32), (popup.hwnd() as _, 3)] {
        unsafe {
            use windows_sys::Win32::Graphics::Dwm::*;
            for (k, v) in [(38, backdrop), (33, 2), (20, 1)] {
                DwmSetWindowAttribute(h, k, &v as *const _ as _, 4);
            }
        }
    }
    let mini_evt = el.create_proxy();
    let mini_tx = tx.clone();
    let quick = wry::WebViewBuilder::new_with_web_context(&mut context)
        .with_html(html.replace("__MINI__", "true"))
        .with_transparent(true)
        .with_devtools(false)
        .with_navigation_handler(|url| url == "about:blank" || url.starts_with("data:text/html"))
        .with_ipc_handler(move |m| match m.body().as_str() {
            "exit" | "show" | "requestToggle" => {
                let _ = mini_evt.send_event(m.body().clone());
            }
            "miniReady" => {}
            _ => {
                let _ = mini_tx.send(m.body().clone());
            }
        })
        .build(&popup)
        .unwrap();
    let mut hide = false;
    let mut prev = String::new();
    let mut last = String::new();
    let web = wry::WebViewBuilder::new_with_web_context(&mut context)
        .with_html(html.replace("__MINI__", "false"))
        .with_background_color((22, 24, 28, 255))
        .with_navigation_handler(|url| url == "about:blank" || url.starts_with("data:text/html"))
        .with_devtools(false)
        .with_ipc_handler(move |msg| {
            if matches!(
                msg.body().as_str(),
                "file" | "min" | "max" | "drag" | "close" | "releases"
            ) {
                let _ = close.send_event(msg.body().clone());
            } else {
                let _ = tx.send(msg.body().clone());
            }
        })
        .build(&window);
    let web = match web {
        Ok(w) => w,
        Err(e) => {
            tray::message(&format!(
                "Cannot open the interface. Check Microsoft Edge WebView2 Runtime.\n{e}"
            ));
            return;
        }
    };
    tray::install(hwnd);
    let mut thread = Some(std::thread::spawn(move || worker(proxy, rx)));
    el.run(move |evt, _, flow| {
        let _keep = &window;
        *flow = ControlFlow::Wait;
        match evt {
            Event::UserEvent(s) if s.starts_with("test:") => {
                let _ = web.evaluate_script(&format!("window.testEvent?.({})", &s[5..]));
            }
            Event::UserEvent(s) if s == "exit" => *flow = ControlFlow::Exit,
            Event::UserEvent(s) if !s.starts_with('{') => match s.as_str() {
                "releases" => unsafe {
                    ShellExecuteW(
                        null_mut(),
                        null_mut(),
                        "https://github.com/Sajadath/splitter/releases/latest\0"
                            .encode_utf16()
                            .collect::<Vec<_>>()
                            .as_ptr(),
                        null_mut(),
                        null_mut(),
                        1,
                    );
                },
                "min" => tray::minimize(hwnd),
                "max" => window.set_maximized(!window.is_maximized()),
                "drag" => {
                    let _ = window.drag_window();
                }
                "close" => {
                    if hide && tray::can_hide() {
                        tray::minimize(hwnd)
                    } else {
                        *flow = ControlFlow::Exit
                    }
                }
                "tray" => unsafe {
                    let data: Value = serde_json::from_str(&last).unwrap_or_default();
                    let count = |v: &Value| v.as_object().map_or(0, |o| o.len());
                    let height =
                        161 + count(&data["nets"]) * 39 + count(&data["config"]["profiles"]) * 34;
                    popup.set_inner_size(LogicalSize::new(338., height.min(500) as f64));
                    use windows_sys::Win32::UI::WindowsAndMessaging::*;
                    let mut pt = std::mem::zeroed();
                    GetCursorPos(&mut pt);
                    let size = popup.inner_size();
                    let mut rect: windows_sys::Win32::Foundation::RECT = std::mem::zeroed();
                    SystemParametersInfoW(
                        SPI_GETWORKAREA,
                        0,
                        &mut rect as *mut windows_sys::Win32::Foundation::RECT as _,
                        0,
                    );
                    popup.set_outer_position(tao::dpi::PhysicalPosition::new(
                        (pt.x - size.width as i32 + 16)
                            .max(rect.left)
                            .min(rect.right - size.width as i32),
                        (pt.y - size.height as i32 - 10)
                            .max(rect.top)
                            .min(rect.bottom - size.height as i32),
                    ));
                    popup.set_visible(true);
                    ShowWindow(popup.hwnd() as _, SW_SHOW);
                    SetForegroundWindow(popup.hwnd() as _);
                    let _ = quick.evaluate_script(&format!("window.update?.({last})"));
                },
                "show" | "requestToggle" => {
                    popup.set_visible(false);
                    unsafe { tray::restore(hwnd) }
                    if s == "requestToggle" {
                        let _ = web.evaluate_script("toggle()");
                    }
                }
                "file" => {
                    if let Some(p) = windows::pick(hwnd) {
                        let _ = web.evaluate_script(&format!("edit({})", json!(p)));
                    }
                }
                _ => {}
            },
            Event::UserEvent(s) => {
                let data: Value = serde_json::from_str(&s).unwrap_or_default();
                hide = data["config"]["close"] == true;
                let signature = format!(
                    "{}:{}:{}:{}",
                    data["effective"],
                    data["live"],
                    data["nets"]
                        .as_object()
                        .unwrap()
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(","),
                    data["enabled"]
                );
                if !prev.is_empty() && prev != signature && data["config"]["notifications"] == true
                {
                    tray::balloon(
                        hwnd,
                        if data["error"] != "" {
                            "Routing needs attention"
                        } else if data["enabled"] == true {
                            "Routing or network changed"
                        } else {
                            "Using Windows default routing"
                        },
                    );
                }
                prev = signature;
                last = s.clone();
                if popup.is_visible()
                    && unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                        != popup.hwnd() as _
                {
                    popup.set_visible(false);
                }
                if popup.is_visible() {
                    let _ = quick.evaluate_script(&format!("window.update?.({s})"));
                }

                tray::update(hwnd, s.contains("\"live\":true"));
                let _ = web.evaluate_script(&format!("window.update?.({s})"));
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Resized(_),
                ..
            } if window_id == window.id() => {
                let _ = web.evaluate_script(&format!("window.setMax?.({})", window.is_maximized()));
            }
            Event::WindowEvent {
                window_id, event, ..
            } if window_id == popup.id() => {
                if matches!(event, WindowEvent::CloseRequested) {
                    popup.set_visible(false)
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if hide && tray::can_hide() {
                    tray::minimize(hwnd)
                } else {
                    *flow = ControlFlow::Exit
                }
            }
            Event::LoopDestroyed => {
                tray::remove(hwnd);
                let _ = stop.send("quit".into());
                if let Some(t) = thread.take() {
                    let _ = t.join();
                }
            }
            _ => {}
        }
    });
}
