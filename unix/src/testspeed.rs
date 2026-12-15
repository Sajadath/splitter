use super::*;
use curl::easy::Easy;
use std::{
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};
use tao::event_loop::EventLoopProxy;
fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() < 254
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
        && !s.starts_with('-')
}
fn backend(s: &str) -> Option<(&str, &str)> {
    let url = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("//"))?;
    let (host, path) = url.split_once('/').unwrap_or((url, ""));
    (valid(host)
        && !path.contains("..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_/.".contains(&b)))
    .then_some((host, path.trim_end_matches('/')))
}
fn fetch(
    url: &str,
    net: Option<&Net>,
    upload: bool,
    stop: &AtomicBool,
    mut report: impl FnMut(f64),
) -> Result<(f64, Vec<u8>), String> {
    let mut c = Easy::new();
    let mut data = vec![];
    let start = Instant::now();
    let mut last = start;
    let mut run = || -> Result<(), curl::Error> {
        c.url(url)?;
        c.timeout(Duration::from_secs(20))?;
        c.connect_timeout(Duration::from_secs(6))?;
        c.proxy("")?;
        c.progress(true)?;
        c.ip_resolve(curl::easy::IpResolve::V4)?;
        if let Some(n) = net {
            c.interface(&n.ip)?;
        }
        if upload {
            c.post_fields_copy(&vec![0; 512000])?;
        }
        let mut t = c.transfer();
        t.write_function(|chunk| {
            if data.len() + chunk.len() > if net.is_none() { 524288 } else { 3000000 } {
                return Ok(0);
            }
            data.extend_from_slice(chunk);
            Ok(chunk.len())
        })?;
        t.progress_function(|_, down, _, up| {
            if last.elapsed() > Duration::from_millis(100) {
                report((if upload { up } else { down }) * 8. / start.elapsed().as_secs_f64() / 1e6);
                last = Instant::now()
            }
            !stop.load(Ordering::Relaxed)
        })?;
        t.perform()
    };
    run().map_err(|e| e.to_string())?;
    let count = if upload { 512000 } else { data.len() };
    if !(200..300).contains(&c.response_code().unwrap_or(0))
        || net.is_some_and(|n| c.local_ip().ok().flatten() != Some(n.ip.as_str()) || count < 64000)
    {
        return Err("Could not verify the response or network".into());
    }
    Ok((
        count as f64 * 8. / start.elapsed().as_secs_f64() / 1e6,
        data,
    ))
}
pub fn directory() -> Value {
    let list = fetch(
        "https://librespeed.org/backend-servers/servers.php",
        None,
        false,
        &AtomicBool::new(false),
        |_| {},
    )
    .ok()
    .and_then(|(_, data)| serde_json::from_slice::<Vec<Value>>(&data).ok())
    .unwrap_or_default();
    let servers = list
        .into_iter()
        .take(500)
        .filter_map(|x| {
            let url = x["server"].as_str()?;
            backend(url)?;
            Some(json!({"name":x["name"].as_str()?,"base":url}))
        })
        .collect::<Vec<_>>();
    json!({"servers":servers})
}
pub fn run(n: Net, m: Value, stop: Arc<AtomicBool>, proxy: EventLoopProxy<String>) {
    let emit = |data: Value| {
        let _ = proxy.send_event(format!(
            "window.testEvent({})",
            json!({"id":m["id"],"seq":m["seq"],"data":data})
        ));
    };
    let result = (|| -> Result<(), String> {
        let (host, urls) = match m["base"].as_str().unwrap_or("") {
            "cloudflare" => (
                "speed.cloudflare.com",
                vec![
                    "https://speed.cloudflare.com/__down?bytes=2000000".to_owned(),
                    "https://speed.cloudflare.com/__up".to_owned(),
                ],
            ),
            "" => (m["host"].as_str().unwrap_or(""), vec![]),
            base => {
                let (h, p) = backend(base).ok_or("Invalid HTTPS backend")?;
                let root = format!("https://{h}/{p}");
                let root = root.trim_end_matches('/');
                (
                    h,
                    vec![
                        format!("{root}/garbage.php?ckSize=2"),
                        format!("{root}/empty.php"),
                    ],
                )
            }
        };
        if !valid(host) {
            return Err("Invalid host".into());
        }
        let mut samples = vec![];
        for _ in 0..10 {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            #[cfg(target_os = "linux")]
            let mut ping = Command::new("/usr/bin/ping");
            #[cfg(target_os = "macos")]
            let mut ping = Command::new("/sbin/ping");
            #[cfg(target_os = "linux")]
            ping.args(["-4", "-I", &n.ip, "-W", "1"]);
            #[cfg(target_os = "macos")]
            ping.args(["-S", &n.ip, "-W", "1000"]);
            let output = ping
                .env("LC_ALL", "C")
                .args(["-n", "-c", "1", host])
                .output();
            let Ok(out) = output else {
                emit(json!({"warning":"Ping unavailable"}));
                break;
            };
            let ms = String::from_utf8_lossy(&out.stdout)
                .split_once("time=")
                .and_then(|(_, s)| s.split_whitespace().next()?.parse::<f64>().ok());
            samples.push(ms);
            emit(json!({"samples":samples,"ip":host}));
            std::thread::sleep(Duration::from_millis(160));
        }
        for (i, url) in urls.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let label = if i == 0 { "Download" } else { "Upload" };
            emit(json!({"stage":label,"speedNow":0}));
            match fetch(url, Some(&n), i == 1, &stop, |v| {
                emit(json!({"speedNow":v}))
            }) {
                Ok((speed, _)) => emit(json!({(label):speed,"speedNow":speed})),
                Err(e) => emit(json!({"warning":format!("{label}: {e}")})),
            }
        }
        Ok(())
    })();
    emit(json!({"done":true,"error":result.err(),"canceled":stop.load(Ordering::Relaxed)}));
}
