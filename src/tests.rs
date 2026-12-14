use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread::sleep,
};
#[test]
#[ignore]
fn switching() {
    let nets = networks(&Nets::new(), 1.);
    let path = std::env::current_exe()
        .unwrap()
        .to_str()
        .unwrap()
        .trim_start_matches(r"\\?\")
        .to_owned();
    let mut rules = Rules::new();
    let mut plan = Plan::new(&nets, &rules).unwrap();
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    plan.cfg["inbounds"] = json!([{"type":"http","listen":"127.0.0.1","listen_port":addr.port()}]);
    let mut r = Router::run(
        plan,
        std::fs::canonicalize("release/Splitter/sing-box.exe").unwrap(),
    )
    .unwrap();
    sleep(Duration::from_secs(2));
    if r.child.try_wait().unwrap().is_some() {
        panic!("{}", r.error(true))
    }
    let mut prev = None;
    for (id, n) in nets.iter().take(2).chain(nets.iter().take(1)) {
        rules.insert(path.clone(), (id.clone(), n.name.clone()));
        r.plan.apply(&rules).unwrap();
        let mut sock = TcpStream::connect(addr).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
        sock.write_all(b"CONNECT 1.1.1.1:443 HTTP/1.1\r\nHost: 1.1.1.1:443\r\n\r\n")
            .unwrap();
        let mut b = [0; 200];
        let count = sock.read(&mut b).unwrap();
        eprintln!(
            "{} {} {}",
            n.name,
            String::from_utf8_lossy(&b[..count]),
            r.error(false)
        );
        let flows = r.plan.flows().unwrap();
        eprintln!("{flows:?}");
        assert_eq!(flows.len(), 1);
        assert_eq!(flow_path(&flows[0]), Some(path.as_str()));
        assert!(flows[0]["chains"]
            .as_array()
            .unwrap()
            .contains(&json!(r.plan.tag(&path, &rules))));
        assert!(count > 0);
        prev = Some(sock);
    }
    drop(prev);
}
#[test]
#[ignore = "requires local routing helper"]
fn routed_limits_and_rejection() {
    use std::net::Ipv4Addr;
    let mut nets = Nets::new();
    let nic = nets.entry("loop".into()).or_default();
    nic.name = "Loopback Pseudo-Interface 1".into();
    nic.index = 1;
    let path = std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    let rules = Rules::from([(path.clone(), ("loop".into(), "local".into()))]);
    let limits = limit::Limits::from([(path.clone(), (1, 80, 0, "local".into()))]);
    let mut p = Plan::with_limits(&nets, &rules, limits).unwrap();
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    p.cfg["inbounds"] = json!([{"type":"http","listen":"127.0.0.1","listen_port":addr.port()}]);
    p.cfg["log"]["level"] = json!("info");
    let mut r = Router::run(
        p,
        std::fs::canonicalize("release/Splitter/sing-box.exe").unwrap(),
    )
    .unwrap();
    for _ in 0..80 {
        if r.plan.flows().is_ok() {
            break;
        }
        if r.child.try_wait().unwrap().is_some() {
            panic!("{}", r.error(true))
        }
        sleep(Duration::from_millis(100))
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let target = listener.local_addr().unwrap();
    let dest = listener.try_clone().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut incoming, _)) = dest.accept() {
            let _ = incoming.read_exact(&mut [0; 1]);
            let _ = incoming.write_all(&[77u8; 80000]);
        }
    });
    let request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n");
    let mut sock = TcpStream::connect(addr).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(7))).unwrap();
    let start = Instant::now();
    sock.write_all(request.as_bytes()).unwrap();
    let mut data = Vec::new();
    sock.write_all(b"x").unwrap();
    let _ = sock.read_to_end(&mut data);
    assert!(
        data.ends_with(&[77; 80000]),
        "{} {:?}",
        r.error(false),
        &data[..data.len().min(60)]
    );
    assert!(start.elapsed() >= Duration::from_millis(970));
    drop(sock);
    let rejected = Rules::from([(path, ("reject".into(), "Blocked".into()))]);
    r.plan.apply(&rejected).unwrap();
    let mut again = TcpStream::connect(addr).unwrap();
    again
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    again.write_all(request.as_bytes()).unwrap();
    let _ = again.write_all(b"x");
    sleep(Duration::from_millis(500));
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
#[test]
#[ignore = "requires administrator access for Windows kernel network events"]
fn live_traffic() {
    let counts = Counters::default();
    let _trace = track(counts.clone()).expect("ETW session");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut socket = listener.accept().unwrap().0;
        socket.write_all(&vec![42; 262144]).unwrap();
    });
    let mut client = TcpStream::connect(address).unwrap();
    client.read_exact(&mut vec![0; 262144]).unwrap();
    server.join().unwrap();
    for _ in 0..60 {
        sleep(Duration::from_millis(100));
        if counts
            .lock()
            .unwrap()
            .get(&std::process::id())
            .is_some_and(|b| b[0] > 0 && b[1] > 0)
        {
            return;
        }
    }
    panic!("No ETW upload/download pair for the test process");
}

#[test]
fn combine_membership() {
    let mut nets = Nets::new();
    for (id, index) in [("a", 3), ("b", 7), ("c", 8)] {
        nets.entry(id.into()).or_default().index = index;
    }
    let mut cfg = Settings::default();
    cfg.profiles.get_mut("Default").unwrap().insert(
        "browser".into(),
        settings::Rule {
            id: "a".into(),
            ..Default::default()
        },
    );
    let mut health = std::collections::BTreeMap::new();
    assert_eq!(cfg.members(&nets, &health), [3, 7, 8]);
    cfg.combine = true;
    cfg.selected = Some(["a".into(), "c".into()].into());
    assert_eq!(cfg.members(&nets, &health), [3, 8]);
    assert!(cfg.effective(&nets, &health).is_empty());
    health.insert("c".into(), false);
    assert_eq!(cfg.members(&nets, &health), [3]);
    nets.remove("a");
    assert!(cfg.members(&nets, &health).is_empty());
    health.clear();
    assert_eq!(cfg.members(&nets, &health), [8]);
}

#[test]
#[ignore = "requires two online adapters and packaged helper"]
fn combine_live() {
    let nets = networks(&Nets::new(), 1.);
    let pool = Settings::default().members(&nets, &Default::default());
    assert!(pool.len() >= 2);
    let mut plan = Plan::build(&nets, &Rules::new(), Default::default(), pool).unwrap();
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    plan.cfg["inbounds"] = json!([{"type":"http","listen":"127.0.0.1","listen_port":addr.port()}]);
    let mut r = Router::run(
        plan,
        std::fs::canonicalize("release/Splitter/sing-box.exe").unwrap(),
    )
    .unwrap();
    for _ in 0..60 {
        if r.plan.flows().is_ok() {
            break;
        }
        if r.child.try_wait().unwrap().is_some() {
            panic!("{}", r.error(true))
        }
        sleep(Duration::from_millis(100))
    }
    use std::net::ToSocketAddrs;
    let ip = ("speed.cloudflare.com", 443)
        .to_socket_addrs()
        .unwrap()
        .find(|x| x.is_ipv4())
        .unwrap()
        .ip();
    std::thread::scope(|scope| {
        for n in nets.values() {
            scope.spawn(move || {
                let result = std::process::Command::new("curl.exe")
                    .args([
                        "-q",
                        "-fsS",
                        "--max-time",
                        "18",
                        "--interface",
                        &n.ip,
                        "--noproxy",
                        "*",
                        "-o",
                        "NUL",
                        "-w",
                        "%{local_ip}",
                        "https://speed.cloudflare.com/__down?bytes=128000",
                    ])
                    .output()
                    .unwrap();
                assert!(
                    result.status.success(),
                    "{}: {}",
                    n.name,
                    String::from_utf8_lossy(&result.stderr)
                );
                assert_eq!(String::from_utf8_lossy(&result.stdout), n.ip);
                eprintln!("{} direct transfer OK", n.name);
                let result = std::process::Command::new("curl.exe")
                    .args([
                        "-q",
                        "-fsS",
                        "--max-time",
                        "18",
                        "--connect-to",
                        &format!("speed.cloudflare.com:443:{ip}:443"),
                        "--proxy",
                        &format!("http://{addr}"),
                        "--noproxy",
                        "",
                        "-o",
                        "NUL",
                        "https://speed.cloudflare.com/__down?bytes=128000",
                    ])
                    .output()
                    .unwrap();
                assert!(
                    result.status.success(),
                    "{}",
                    String::from_utf8_lossy(&result.stderr)
                );
            });
        }
    });
}
