use crate::monitor::Net;
use serde_json::{json, Value};
use std::{
    io::{self, Write},
    net::{Ipv4Addr, ToSocketAddrs},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
use windows_sys::Win32::{Foundation::*, NetworkManagement::IpHelper::*};

pub type Cancel = Arc<AtomicBool>;

#[derive(Default)]
pub struct Runs(std::collections::BTreeMap<String, Cancel>);
impl Runs {
    pub fn start(&mut self, id: &str) -> Cancel {
        self.stop(id);
        let token = Cancel::default();
        self.0.insert(id.to_owned(), token.clone());
        token
    }
    pub fn stop(&mut self, id: &str) {
        if let Some(token) = self.0.remove(id) {
            token.store(true, Ordering::Relaxed)
        }
    }
    pub fn retain_connected(&mut self, nets: &crate::monitor::Nets) {
        self.0.retain(|id, t| {
            if !nets.contains_key(id) {
                t.store(true, Ordering::Relaxed);
                return false;
            }
            Arc::strong_count(t) > 1
        });
    }
}
impl Drop for Runs {
    fn drop(&mut self) {
        for token in self.0.values() {
            token.store(true, Ordering::Relaxed)
        }
    }
}
#[test]
fn concurrent_tests_are_independent() {
    let mut runs = Runs::default();
    let wifi = runs.start("wifi");
    let lan = runs.start("lan");
    let usb = runs.start("usb");
    runs.stop("lan");
    assert!(lan.load(Ordering::Relaxed));
    assert!(!wifi.load(Ordering::Relaxed) && !usb.load(Ordering::Relaxed));
    let next = runs.start("wifi");
    assert!(wifi.load(Ordering::Relaxed));
    assert!(!next.load(Ordering::Relaxed) && !usb.load(Ordering::Relaxed));
    drop(runs);
    assert!(next.load(Ordering::Relaxed) && usb.load(Ordering::Relaxed));
}
fn curl() -> Command {
    let mut c = Command::new(
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/curl.exe"),
    );
    c.creation_flags(0x02000000).args([
        "-q",
        "-fsS",
        "-4",
        "--globoff",
        "--noproxy",
        "*",
        "--connect-timeout",
        "6",
        "--max-time",
        "20",
        "--proto",
        "=https",
    ]);
    c
}
fn host_ok(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
fn libre_base(s: &str) -> Option<(&str, &str)> {
    let url = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("//"))?;
    let (host, path) = url.split_once('/').unwrap_or((url, ""));
    (host_ok(host)
        && !path.contains("..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_.".contains(&b)))
    .then_some((host, path))
}
pub fn directory() -> Value {
    let list = curl()
        .args([
            "--max-filesize",
            "524288",
            "https://librespeed.org/backend-servers/servers.php",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice::<Vec<Value>>(&o.stdout).ok())
        .unwrap_or_default();
    let mut out = vec![];
    for row in list.iter().take(500) {
        let Some(url) = row["server"].as_str() else {
            continue;
        };
        if libre_base(url).is_some() && row["dlURL"] == "garbage.php" && row["ulURL"] == "empty.php"
        {
            if let Some(name) = row["name"].as_str() {
                out.push(json!({"name":name,"base":url}))
            }
        }
    }
    json!({"servers":out})
}
struct Echo(HANDLE);
impl Drop for Echo {
    fn drop(&mut self) {
        unsafe {
            IcmpCloseHandle(self.0);
        }
    }
}
impl Echo {
    fn ping(&self, src: Ipv4Addr, dst: Ipv4Addr) -> Result<Option<u32>, String> {
        unsafe {
            let mut reply = [0u64; 32];
            let packet = [0u8; 32];
            let count = IcmpSendEcho2Ex(
                self.0,
                std::ptr::null_mut(),
                None,
                std::ptr::null(),
                u32::from_ne_bytes(src.octets()),
                u32::from_ne_bytes(dst.octets()),
                packet.as_ptr().cast(),
                32,
                std::ptr::null(),
                reply.as_mut_ptr().cast(),
                256,
                850,
            );
            if count == 0 {
                let err = GetLastError();
                return match err {
                    11002..=11005 | 11010 => Ok(None),
                    _ => Err(io::Error::from_raw_os_error(err as _).to_string()),
                };
            }
            let r = &*reply.as_ptr().cast::<ICMP_ECHO_REPLY>();
            Ok((r.Status == 0 && r.Address.to_ne_bytes() == dst.octets())
                .then_some(r.RoundTripTime))
        }
    }
}
fn transfer(ip: &str, url: &str, upload: bool, cancel: &Cancel) -> Result<f64, String> {
    let mut c = curl();
    c.args([
        "--interface",
        ip,
        "--output",
        "NUL",
        "--max-filesize",
        "10000000",
        "--write-out",
        r#"{"local_ip":"%{local_ip}","http_code":"%{http_code}","size_download":%{size_download},"size_upload":%{size_upload},"speed_download":%{speed_download},"speed_upload":%{speed_upload}}"#,
        "--header",
        "Cache-Control: no-cache",
    ]);
    if upload {
        c.args([
            "--data-binary",
            "@-",
            "--header",
            "Content-Type: application/octet-stream",
        ])
        .stdin(Stdio::piped());
    }
    let mut child = c
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut writer) = child.stdin.take() {
        thread::spawn(move || {
            let _ = writer.write_all(&vec![0u8; 512_000]);
        });
    }
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Canceled".into());
        }
        thread::sleep(Duration::from_millis(80));
    }
    let result = child.wait_with_output().map_err(|e| e.to_string())?;
    if !result.status.success() && result.status.code() != Some(28) {
        return Err(String::from_utf8_lossy(&result.stderr)
            .trim()
            .chars()
            .take(160)
            .collect());
    }
    let v: Value = serde_json::from_slice(&result.stdout).map_err(|e| e.to_string())?;
    let key = if upload { "upload" } else { "download" };
    if v["local_ip"] != ip
        || !(200..300).contains(
            &v["http_code"]
                .as_str()
                .unwrap_or("")
                .parse::<u16>()
                .unwrap_or_default(),
        )
        || v[format!("size_{key}")].as_f64().unwrap_or_default() < 64_000.
    {
        return Err(if result.status.code() == Some(28) {
            "Transfer timed out. Try another server."
        } else {
            "Could not verify the server response or adapter"
        }
        .into());
    }
    Ok(v[format!("speed_{key}")]
        .as_f64()
        .ok_or("Missing transfer rate")?
        * 8.
        / 1e6)
}
pub fn run(n: &Net, m: &Value, cancel: &Cancel, emit: impl Fn(Value)) -> Result<(), String> {
    let src =
        n.ip.parse::<Ipv4Addr>()
            .map_err(|_| "Select an IPv4 network")?;
    let base = m["base"].as_str().unwrap_or("");
    let (host, urls) = if base == "cloudflare" {
        (
            "speed.cloudflare.com",
            Some([
                "https://speed.cloudflare.com/__down?bytes=8000000".to_string(),
                "https://speed.cloudflare.com/__up".to_string(),
            ]),
        )
    } else if base.is_empty() {
        (m["host"].as_str().unwrap_or(""), None)
    } else {
        let (host, path) = libre_base(base).ok_or("Use an HTTPS LibreSpeed backend URL")?;
        let root = format!("https://{host}/{}", path.trim_end_matches('/'));
        let root = root.trim_end_matches('/');
        (
            host,
            Some([
                format!("{root}/garbage.php?ckSize=2"),
                format!("{root}/empty.php"),
            ]),
        )
    };
    if !host_ok(host) {
        return Err("Enter an IPv4 address or hostname without a port".into());
    }
    let ip = (host, 443)
        .to_socket_addrs()
        .map_err(|_| "Could not resolve destination")?
        .find_map(|v| match v.ip() {
            std::net::IpAddr::V4(ip) => Some(ip),
            _ => None,
        })
        .ok_or("No IPv4 address")?;
    if ip.is_multicast() || ip.is_unspecified() || ip.is_broadcast() {
        return Err("Choose a unicast destination".into());
    }
    let h = Echo(unsafe { IcmpCreateFile() });

    let mut samples = vec![];
    for _ in 0..10 {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        if h.0 == INVALID_HANDLE_VALUE {
            emit(json!({"warning":"ICMP unavailable"}));
            break;
        }
        match h.ping(src, ip) {
            Ok(t) => samples.push(t),
            Err(e) => {
                emit(json!({"warning":e}));
                break;
            }
        }
        emit(json!({"samples":samples,"ip":ip}));
        thread::sleep(Duration::from_millis(160));
    }
    if let Some(urls) = urls {
        for (i, url) in urls.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let label = if i == 0 { "Download" } else { "Upload" };
            emit(json!({"stage":label}));
            match transfer(&n.ip, url, i == 1, cancel) {
                Ok(speed) => emit(json!({(label):speed})),
                Err(e) => emit(json!({"warning":format!("{label}: {e}")})),
            }
        }
    }
    Ok(())
}
#[test]
fn validate_servers() {
    assert!(host_ok("one.one.one.one"));
    assert!(libre_base("//example.org/speed/backend/").is_some());
    for bad in [
        "http://unsafe.test",
        "https://user@host",
        "https://host/../",
        "https://host/x?y",
    ] {
        assert!(libre_base(bad).is_none())
    }
}
#[test]
#[ignore = "live network test using about 2.5 MB per adapter"]
fn live_test() {
    let nets = crate::monitor::networks(&Default::default(), 1.);
    assert!(!nets.is_empty());
    thread::scope(|scope| {
        for n in nets.values() {
            scope.spawn(move || check_transfer(n));
        }
    })
}
#[cfg(test)]
fn check_transfer(n: &Net) {
    let events = std::cell::RefCell::new(vec![]);
    run(n, &json!({"base":"cloudflare"}), &Cancel::default(), |v| {
        events.borrow_mut().push(v)
    })
    .unwrap();
    let values = events.into_inner();
    for v in &values {
        if v.get("samples").is_none() {
            eprintln!("{}: {v}", n.name);
        }
    }
    let samples = values
        .iter()
        .rev()
        .find_map(|v| v["samples"].as_array())
        .unwrap();
    eprintln!("{samples:?}");
    assert_eq!(samples.len(), 10);
    assert!(
        values.iter().any(|v| v["Download"].is_number())
            && values.iter().any(|v| v["Upload"].is_number())
    );
}
