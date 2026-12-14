use crate::monitor::Net;
use serde_json::{json, Value};
use std::{
    io,
    net::{Ipv4Addr, ToSocketAddrs},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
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
use crate::control::{check, checked, wide};
use windows_sys::Win32::Networking::{
    WinHttp::*,
    WinSock::{AF_INET, SOCKADDR_IN},
};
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
    let mut data = Vec::new();
    let list = request(
        None,
        "librespeed.org",
        "/backend-servers/servers.php",
        false,
        &Cancel::default(),
        &mut data,
        |_| {},
    )
    .ok()
    .and_then(|_| serde_json::from_slice::<Vec<Value>>(&data).ok())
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
fn request(
    net: Option<&Net>,
    host: &str,
    path: &str,
    upload: bool,
    cancel: &Cancel,
    data: &mut Vec<u8>,
    progress: impl Fn(f64),
) -> io::Result<f64> {
    let start = Instant::now();
    let mut last = start;
    let mut sample = |bytes: u32| {
        if last.elapsed() >= Duration::from_millis(80) {
            progress(bytes as f64 * 8. / start.elapsed().as_secs_f64() / 1e6);
            last = Instant::now();
        }
    };
    let running = || -> io::Result<()> {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("Canceled"));
        }
        if start.elapsed() >= Duration::from_secs(20) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    };
    running()?;
    unsafe {
        let session = checked(WinHttpOpen(
            wide("Splitter").as_ptr(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(session.0, 6000, 6000, 6000, 6000))?;
        if let Some(n) = net {
            check(WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_NETWORK_INTERFACE_AFFINITY,
                &n.index as *const _ as _,
                4,
            ))?;
        }
        let conn = checked(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0))?;
        let req = checked(WinHttpOpenRequest(
            conn.0,
            wide(if upload { "POST" } else { "GET" }).as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disable = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
        check(WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            &disable as *const _ as _,
            4,
        ))?;
        let headers = wide("Cache-Control: no-cache\r\nContent-Type: application/octet-stream\r\n");
        let size = if upload { 512000 } else { 0 };
        check(WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            u32::MAX,
            null(),
            0,
            size,
            0,
        ))?;
        let mut buf = [0u8; 32768];
        let mut sent = 0;
        while sent < size {
            running()?;
            let mut n = 0;
            check(WinHttpWriteData(
                req.0,
                buf.as_ptr().cast(),
                (size - sent).min(buf.len() as u32),
                &mut n,
            ))?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            sent += n;
            sample(sent);
        }
        check(WinHttpReceiveResponse(req.0, null_mut()))?;
        let mut status = 0u32;
        check(WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut _ as _,
            &mut 4,
            null_mut(),
        ))?;
        if !(200..300).contains(&status) {
            return Err(io::Error::other(format!("Server returned HTTP {status}")));
        }
        if let Some(net) = net {
            let mut info: WINHTTP_CONNECTION_INFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of_val(&info) as u32;
            let mut len = info.cbSize;
            check(WinHttpQueryOption(
                req.0,
                WINHTTP_OPTION_CONNECTION_INFO,
                &mut info as *mut _ as _,
                &mut len,
            ))?;
            let addr = &*std::ptr::addr_of!(info.LocalAddress).cast::<SOCKADDR_IN>();
            if addr.sin_family != AF_INET
                || Ipv4Addr::from(addr.sin_addr.S_un.S_addr.to_ne_bytes()).to_string() != net.ip
            {
                return Err(io::Error::other("Windows used a different adapter"));
            }
        }
        let mut received = 0;
        let limit = if net.is_none() { 524288 } else { 10000000 };
        while !upload {
            if net.is_some() && received >= 64000 && start.elapsed() >= Duration::from_secs(20) {
                break;
            }
            running()?;
            let mut n = 0;
            check(WinHttpReadData(
                req.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut n,
            ))?;
            if n == 0 {
                break;
            }
            received += n;
            sample(received);
            if received > limit {
                return Err(io::Error::other("Response too large"));
            }
            if net.is_none() {
                data.extend_from_slice(&buf[..n as usize]);
            }
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("Canceled"));
        }
        let bytes = sent + received;
        if net.is_some() && bytes < 64000 {
            return Err(io::Error::other("Incomplete transfer"));
        }
        Ok(bytes as f64 * 8. / start.elapsed().as_secs_f64() / 1e6)
    }
}
pub fn run(n: &Net, m: &Value, cancel: &Cancel, emit: impl Fn(Value)) -> Result<(), String> {
    let src =
        n.ip.parse::<Ipv4Addr>()
            .map_err(|_| "Select an IPv4 network")?;
    let base = m["base"].as_str().unwrap_or("");
    let (host, urls) = if base == "cloudflare" {
        (
            "speed.cloudflare.com",
            Some(["/__down?bytes=2000000".to_string(), "/__up".to_string()]),
        )
    } else if base.is_empty() {
        (m["host"].as_str().unwrap_or(""), None)
    } else {
        let (host, path) = libre_base(base).ok_or("Use an HTTPS LibreSpeed backend URL")?;
        let root = format!("/{}", path.trim_end_matches('/'));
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
            emit(json!({"stage":label,"speedNow":0}));
            match request(
                Some(n),
                host,
                url,
                i == 1,
                cancel,
                &mut Vec::new(),
                |speed| emit(json!({"speedNow":speed})),
            ) {
                Ok(speed) => emit(json!({(label):speed,"speedNow":speed})),
                Err(e) => emit(json!({"warning":format!("{label}: {e}")})),
            }
        }
    }
    Ok(())
}
#[test]
fn canceled_before_connect() {
    let cancel = Arc::new(AtomicBool::new(true));
    let err = request(
        None,
        "example.invalid",
        "/",
        false,
        &cancel,
        &mut Vec::new(),
        |_| {},
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "Canceled");
}
#[test]
#[ignore = "requires LibreSpeed directory access"]
fn live_directory() {
    let list = directory();
    let servers = list["servers"].as_array().unwrap();
    eprintln!("{} servers", servers.len());
    assert!(!servers.is_empty());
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
