use super::*;
use std::{
    io::{BufRead, Write},
    process::{Child, Command, Stdio},
    thread,
};

const ROOT: &str = "/opt/splitter";
struct Engine {
    child: Child,
    _relays: Vec<limit::Relay>,
}
impl Drop for Engine {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            unsafe {
                libc::kill(self.child.id() as i32, libc::SIGTERM);
            }
            for _ in 0..50 {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(40))
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
fn config(s: &Settings, nets: &Nets) -> io::Result<(Value, Vec<limit::Relay>)> {
    if !s.profiles.contains_key(&s.profile) || nets.is_empty() {
        return Err(io::Error::other("Missing network or profile"));
    }
    let rules = s.effective(nets, &Default::default());
    let mut routes = vec![json!({"ip_is_private":true,"action":"route","outbound":"system"})];
    let mut out = vec![json!({"type":"direct","tag":"system"})];
    for name in nets.keys() {
        out.push(json!({"tag":format!("nic-{name}"),"type":"direct","bind_interface":name}))
    }
    let mut relays = vec![];
    let mut key = [0u8; 32];
    getrandom::getrandom(&mut key).map_err(|_| io::Error::other("No random source"))?;
    let secret = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut relay = |indices: Vec<u32>, down, up| -> io::Result<String> {
        let r = limit::Relay::pool(indices, down, up, secret.clone())?;
        let tag = format!("relay-{}", relays.len());
        out.push(json!({"type":"socks","tag":tag,"server":"127.0.0.1","server_port":r.port,"version":"5","username":"split","password":secret}));
        relays.push(r);
        Ok(tag)
    };
    let mut fallback = "system".to_string();
    if s.combine {
        let pool = s.members(nets, &Default::default());
        let first = nets
            .values()
            .find(|n| pool.first() == Some(&n.index))
            .ok_or_else(|| io::Error::other("No selected networks"))?;
        let tag = relay(pool, 0, 0)?;
        routes.push(json!({"network":"tcp","action":"route","outbound":tag}));
        fallback = format!("nic-{}", first.name);
    } else {
        for (path, (name, _)) in &rules {
            if path == "*" {
                fallback = format!("nic-{name}");
                continue;
            }
            if !path.starts_with('/') {
                return Err(io::Error::other("Invalid executable path"));
            }
            if name == "reject" {
                routes.push(json!({"process_path":[path],"action":"reject"}));
                continue;
            }
            let rule = &s.profiles[&s.profile][path];
            if rule.down > 0 || rule.up > 0 {
                let tag = relay(vec![nets[name].index], rule.down, rule.up)?;
                routes.push(
                    json!({"network":"tcp","process_path":[path],"action":"route","outbound":tag}),
                );
            }
            routes.push(
                json!({"process_path":[path],"action":"route","outbound":format!("nic-{name}")}),
            );
        }
    }
    let cfg = json!({"log":{"level":"error"},"inbounds":[{"type":"tun","address":["172.30.252.1/30"],"auto_route":true,"stack":"gvisor","mtu":1500,"dns_mode":"disabled"}],"outbounds":out,"route":{"auto_detect_interface":true,"rules":routes,"final":fallback}});
    Ok((cfg, relays))
}
fn launch(cfg: Value, relays: Vec<limit::Relay>) -> io::Result<Engine> {
    let child = Command::new("/opt/splitter/sing-box")
        .current_dir(ROOT)
        .env_clear()
        .args(["run", "-c", "stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let mut engine = Engine {
        child,
        _relays: relays,
    };
    serde_json::to_writer(engine.child.stdin.take().unwrap(), &cfg)?;
    for _ in 0..60 {
        if engine.child.try_wait()?.is_some() {
            return Err(io::Error::other("Engine stopped. Check the terminal."));
        }
        if if_addrs::get_if_addrs()?
            .iter()
            .any(|n| n.ip().to_string() == "172.30.252.1")
        {
            return Ok(engine);
        }
        thread::sleep(Duration::from_millis(100))
    }
    Err(io::Error::other("Tunnel startup timed out"))
}
// Accept settings only, never commands, executable paths to launch, or raw engine configs.
pub fn serve() -> io::Result<()> {
    if unsafe { libc::geteuid() } != 0 {
        return Err(io::Error::other("Agent requires administrator access"));
    }
    let mut current = None;
    let mut prev = String::new();
    for line in io::stdin().lock().lines() {
        let input = line?;
        let s: Settings = serde_json::from_str(&input)?;
        let result = (|| -> io::Result<()> {
            if !s.enabled {
                current = None;
                prev.clear();
                return Ok(());
            }
            let nets = interfaces()?;
            let id =
                serde_json::to_string(&(&s.profiles, &s.profile, s.combine, &s.selected, &nets))?;
            if id != prev {
                current = None;
                let (cfg, relays) = config(&s, &nets)?;
                current = Some(launch(cfg, relays)?);
                prev = id;
            }
            if let Some(engine) = current.as_mut() {
                if engine.child.try_wait()?.is_some() {
                    return Err(io::Error::other("Routing stopped"));
                }
            }
            Ok(())
        })();
        if result.is_err() {
            current = None;
            prev.clear();
        }
        println!(
            "{}",
            json!({"live":current.is_some(),"error":result.err().map(|e|e.to_string()).unwrap_or_default()})
        );
        io::stdout().flush()?;
    }
    Ok(())
}
pub fn check() -> io::Result<()> {
    let nets = interfaces()?;
    let mut s = Settings::default();
    let n = nets
        .keys()
        .next()
        .ok_or_else(|| io::Error::other("No adapter"))?;
    s.profiles.get_mut("Default").unwrap().insert(
        "/usr/bin/curl".into(),
        settings::Rule {
            id: n.clone(),
            ..Default::default()
        },
    );
    for combine in [false, true] {
        s.combine = combine;
        let (cfg, _) = config(&s, &nets)?;
        let mut child = Command::new("./sing-box")
            .args(["check", "-c", "stdin"])
            .stdin(Stdio::piped())
            .spawn()?;
        serde_json::to_writer(child.stdin.take().unwrap(), &cfg)?;
        if !child.wait()?.success() {
            return Err(io::Error::other("Invalid routing plan"));
        }
    }
    Ok(())
}
