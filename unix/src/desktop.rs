use super::*;
use base64::Engine;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Instant,
};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::WindowBuilder,
};
pub fn run(mode: &str) -> io::Result<()> {
    let smoke = mode == "--smoke";
    let routing = mode == "--routing";
    let el = EventLoopBuilder::<String>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Splitter Preview")
        .with_inner_size(tao::dpi::LogicalSize::new(1080., 760.))
        .with_min_inner_size(tao::dpi::LogicalSize::new(820., 585.))
        .build(&el)
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let proxy = el.create_proxy();
    let html=include_str!("../../src/ui.html").replace("__MINI__","false")
 .replace("__BRAND__",&base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../assets/Splitter.png")))
 .replace("Windows","System").replace(r#".split("\\")"#,r#".split("/")"#)
 .replace("</style>",r#"#controls,#filter,#manual,#update,#export,.setting:has([id^="pref-"]),button[id^="pref-"]{display:none!important}</style>"#);
    let builder = wry::WebViewBuilder::new()
        .with_html(html)
        .with_navigation_handler(|url| url == "about:blank" || url.starts_with("data:text/html"))
        .with_ipc_handler(move |msg| {
            let _ = tx.send(msg.body().to_owned());
        });
    #[cfg(target_os = "linux")]
    let web = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().unwrap()).unwrap()
    };
    #[cfg(target_os = "macos")]
    let web = builder.build(&window).unwrap();
    thread::spawn(move || {
        if let Err(e) = worker(proxy, rx, routing) {
            eprintln!("{e}");
            std::process::exit(1)
        }
    });
    el.run(move |event,_,flow|{
 let _=&window;
 *flow=ControlFlow::Wait;
 match event{
 Event::UserEvent(js)=>{let _=web.evaluate_script(&js);if smoke && js.starts_with("window.update"){let _=web.evaluate_script("if(document.querySelectorAll('#views button').length===3 && document.querySelector('#routingText').textContent) window.ipc.postMessage('verified')");}}
 Event::WindowEvent{event:WindowEvent::CloseRequested,..}=>*flow=ControlFlow::Exit,
 _=>()
 }
 })
}
fn worker(
    proxy: EventLoopProxy<String>,
    rx: mpsc::Receiver<String>,
    routing: bool,
) -> io::Result<()> {
    let dir =
        PathBuf::from(std::env::var_os("HOME").ok_or_else(|| io::Error::other("Missing home"))?)
            .join(".config/splitter");
    fs::create_dir_all(&dir)?;
    let file = dir.join("settings.json");
    let mut s: Settings = match fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Settings::default(),
        Err(e) => return Err(e),
    };
    if !s.profiles.contains_key(&s.profile) {
        return Err(io::Error::other("Invalid profile"));
    }
    s.enabled = false;
    s.combine = false;
    let mut agent = if routing {
        let mut child = Command::new("/usr/bin/sudo")
            .args(["-n", "--", "/opt/splitter/splitter", "--agent"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let reader = BufReader::new(child.stdout.take().unwrap());
        Some((child, reader))
    } else {
        None
    };
    let mut sys = sysinfo::System::new();
    let mut links = sysinfo::Networks::new_with_refreshed_list();
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut nets = Nets::new();
    let mut apps = BTreeMap::<String, Vec<u32>>::new();
    let mut error = String::new();
    let mut tests = BTreeMap::<String, Arc<AtomicBool>>::new();
    loop {
        let dt = last.elapsed().as_secs_f64();
        if dt >= 1. {
            last = Instant::now();
            nets = interfaces()?;
            links.refresh(true);
            for (id, n) in &mut nets {
                if let Some(v) = links.get(id) {
                    n.rate = [
                        (v.received() as f64 / dt) as u64,
                        (v.transmitted() as f64 / dt) as u64,
                    ]
                }
            }
            sys.refresh_processes_specifics(
                sysinfo::ProcessesToUpdate::All,
                true,
                sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
            );
            apps.clear();
            for (pid, p) in sys.processes() {
                if let Some(path) = p
                    .exe()
                    .and_then(|p| p.to_str())
                    .filter(|p| p.starts_with('/'))
                {
                    apps.entry(path.into()).or_default().push(pid.as_u32());
                }
            }
            tests.retain(|id, stop| {
                if !nets.contains_key(id) {
                    stop.store(true, Ordering::Relaxed);
                    false
                } else {
                    Arc::strong_count(stop) > 1
                }
            });
        }
        s.health = false;
        if s.expire() {
            fs::write(&file, serde_json::to_vec(&s)?)?
        }
        if !s.combine && s.profiles[&s.profile].is_empty() {
            s.enabled = false;
        }
        let mut live = false;
        if let Some((child, reader)) = &mut agent {
            let stdin = child.stdin.as_mut().unwrap();
            writeln!(stdin, "{}", serde_json::to_string(&s)?)?;
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let status: Value = serde_json::from_str(&line)?;
            live = status["live"] == true;
            if !live && s.enabled {
                error = status["error"].as_str().unwrap_or("Routing failed").into();
                s.enabled = false;
                s.combine = false;
            }
        }
        let running = apps
            .iter()
            .map(|(p, ids)| (p, json!({"pids":ids,"rate":[0,0]})))
            .collect::<BTreeMap<_, _>>();
        let state = json!({"version":env!("CARGO_PKG_VERSION"),"config":s,"apps":running,"nets":nets,"error":error,"live":live,"enabled":s.enabled,"health":{},"effective":s.effective(&nets,&Default::default()),"icons":{},"recent":[],"observed":{},"meter":false,"admin":routing});
        if proxy
            .send_event(format!("window.update?.({state})"))
            .is_err()
        {
            break;
        }
        let msg = match rx.recv_timeout(Duration::from_secs(1).saturating_sub(last.elapsed())) {
            Ok(x) => x,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        if msg == "verified" && std::env::args().nth(1).as_deref() == Some("--smoke") {
            println!("WebView rendered");
            std::process::exit(0)
        }
        let Ok(m) = serde_json::from_str::<Value>(&msg) else {
            continue;
        };
        let id = m["id"].as_str().unwrap_or("").to_string();
        error.clear();
        match m["action"].as_str() {
            Some("save") => {
                if let Ok(mut new) = serde_json::from_value::<Settings>(m["config"].clone()) {
                    if new.profiles.contains_key(&new.profile) {
                        new.combine = s.combine;
                        new.enabled = s.enabled;
                        s = new;
                    }
                }
            }
            Some("reset") => s = Settings::default(),
            Some("resetRules") => {
                s.enabled = false;
                s.combine = false;
                for p in s.profiles.values_mut() {
                    p.clear()
                }
            }
            Some("toggle" | "combine") if !routing => {
                error = "Quit and run /opt/splitter/launch in Terminal for routing".into()
            }
            Some("toggle") => {
                s.enabled = !s.enabled;
                s.combine = false
            }
            Some("combine") => {
                s.enabled = true;
                s.combine = true
            }
            Some("test" | "cancelTest") => {
                if let Some(old) = tests.remove(&id) {
                    old.store(true, Ordering::Relaxed)
                }
                if m["action"] == "test" {
                    if let Some(n) = nets.get(&id).cloned() {
                        let stop = Arc::new(AtomicBool::new(false));
                        tests.insert(id, stop.clone());
                        let sender = proxy.clone();
                        thread::spawn(move || testspeed::run(n, m, stop, sender));
                    }
                }
                continue;
            }
            Some("directory") => {
                let sender = proxy.clone();
                thread::spawn(move || {
                    let _ =
                        sender.send_event(format!("window.testEvent({})", testspeed::directory()));
                });
                continue;
            }
            _ => continue,
        }
        let temp = dir.join(format!("{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec_pretty(&s)?)?;
        fs::rename(temp, &file)?;
    }
    Ok(())
}
