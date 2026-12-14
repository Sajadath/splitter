#![windows_subsystem = "windows"]
mod control;
mod tray;
use base64::Engine;
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
mod monitor;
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
fn worker(tx: EventLoopProxy<String>, rx: mpsc::Receiver<String>) {
    if rx.recv().as_deref() != Ok("ready") {
        return;
    }
    let bytes = Counters::default();
    let trace = track(bytes.clone());
    let folder =
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Splitter");
    let file = folder.join("rules.json");
    let mut rules: Rules = std::fs::read(&file)
        .ok()
        .and_then(|x| serde_json::from_slice(&x).ok())
        .unwrap_or_default();
    let mut nets = Nets::new();
    let mut engine: Option<Router> = None;
    let mut enabled = false;
    let mut error = String::new();
    let mut seen = HashSet::new();
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut running = apps(Default::default(), 1.);
    loop {
        let mut icons = serde_json::Map::new();
        if last.elapsed() >= Duration::from_secs(1) {
            let dt = last.elapsed().as_secs_f64();
            last = Instant::now();
            let rates = std::mem::take(&mut *bytes.lock().unwrap());
            nets = networks(&nets, dt);
            running = apps(rates, dt);
            for path in running.keys() {
                if !seen.contains(path) {
                    if let Some(b) = icon(path) {
                        icons.insert(path.clone(), Value::String(b));
                    }
                    seen.insert(path.clone());
                }
            }
        }
        if let Some(r) = &mut engine {
            if let Ok(Some(code)) = r.child.try_wait() {
                enabled = false;
                error = format!("Routing stopped ({code}): {}", r.error(true));
            }
        }
        if !enabled
            || nets.is_empty()
            || engine
                .as_ref()
                .is_some_and(|r| r.plan.links != links(&nets))
        {
            engine = None;
        }
        if enabled && engine.is_none() && !nets.is_empty() {
            match Plan::new(&nets, &rules).and_then(|p| {
                Router::run(p, std::env::current_exe()?.with_file_name("sing-box.exe"))
            }) {
                Ok(r) => engine = Some(r),
                Err(e) => {
                    enabled = false;
                    error = e.to_string();
                }
            }
        }
        let mut observed = std::collections::BTreeMap::<String, String>::new();
        let mut live = false;
        if let Some(r) = &mut engine {
            if r.ready() {
                let changed: Vec<_> = rules
                    .iter()
                    .filter(|(path, val)| {
                        path.as_str() != "*" && (r.first || r.plan.rules.get(*path) != Some(*val))
                    })
                    .map(|(p, _)| p.clone())
                    .collect();
                match r.plan.apply(&rules).and_then(|_| r.plan.flows()) {
                    Ok(flows) => {
                        live = true;
                        r.first = false;
                        if !changed.is_empty() {
                            let now = apps(Default::default(), 1.);
                            let pids: Vec<u32> = changed
                                .iter()
                                .filter_map(|p| now.get(p))
                                .flat_map(|a| a.pids.iter().copied())
                                .collect();
                            if let Err(e) = sockets::reconnect(&pids, &nets) {
                                error = format!("Reconnect failed: {e}");
                            }
                        }
                        for c in flows {
                            if let Some(path) = flow_path(&c) {
                                let nic = c["chains"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|v| {
                                        v.as_str()?.strip_prefix("nic")?.parse::<usize>().ok()
                                    })
                                    .next();
                                let name = nic
                                    .and_then(|i| r.plan.links.values().nth(i))
                                    .map(String::as_str)
                                    .unwrap_or("Windows");
                                observed.insert(path.into(), name.into());
                            }
                        }
                    }
                    Err(e) => error = format!("Cannot update routing: {e}"),
                }
            }
            let detail = r.error(false);
            if !live && r.started.elapsed() > Duration::from_secs(15) {
                error = format!("Windows did not select SplitterTun. {detail}");
                enabled = false;
                engine = None;
            } else if !detail.is_empty() {
                error = detail;
            }
        }
        let state = json!({"observed":observed,"nets":nets,"apps":running,"rules":rules,"admin":admin(),"meter":trace.is_some(),"enabled":enabled,"live":live,"starting":engine.is_some()&&!live,"error":error,"icons":icons});
        if tx.send_event(state.to_string()).is_err() {
            break;
        }
        let msg = match rx.recv_timeout(Duration::from_secs(1).saturating_sub(last.elapsed())) {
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
        error.clear();
        match m["action"].as_str() {
            Some("toggle") if admin() && !rules.is_empty() => {
                enabled = !enabled;
                continue;
            }
            Some("reset") => {
                enabled = false;
                engine = None;
                rules.clear();
            }
            Some("set") => {
                let Some(path) = m["path"].as_str() else {
                    continue;
                };
                if let Some(id) = m["id"].as_str() {
                    if let Some(n) = nets.get(id) {
                        if path == "*" || running.contains_key(path) || rules.contains_key(path) {
                            rules.insert(path.into(), (id.into(), n.name.clone()));
                        }
                    }
                } else {
                    rules.remove(path);
                }
                if rules.is_empty() {
                    enabled = false;
                }
            }
            _ => continue,
        }
        if let Err(e) = std::fs::create_dir_all(&folder).and_then(|_| {
            let tmp = folder.join("rules.tmp");
            std::fs::write(&tmp, serde_json::to_vec(&rules)?)?;
            std::fs::rename(tmp, &file)
        }) {
            error = format!("Cannot save rules: {e}");
        }
    }
    drop(engine);
}
fn main() {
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
    if !tray::acquire() {
        return;
    }
    let el = EventLoopBuilder::<String>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Splitter")
        .with_window_classname(tray::CLASS)
        .with_theme(Some(tao::window::Theme::Dark))
        .with_inner_size(LogicalSize::new(1060., 750.))
        .with_min_inner_size(LogicalSize::new(760., 540.))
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
    let web = wry::WebViewBuilder::new_with_web_context(&mut context)
        .with_html(html)
        .with_navigation_handler(|url| url == "about:blank" || url.starts_with("data:text/html"))
        .with_devtools(false)
        .with_ipc_handler(move |msg| {
            if msg.body() == "admin" && !admin() {
                if elevate() {
                    let _ = close.send_event("exit".into());
                }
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
            Event::UserEvent(s) if s == "exit" => *flow = ControlFlow::Exit,
            Event::UserEvent(s) => {
                tray::update(hwnd, s.contains("\"live\":true"));
                let _ = web.evaluate_script(&format!("window.update?.({s})"));
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *flow = ControlFlow::Exit,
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
