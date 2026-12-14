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
    let mut r = Router::run(plan, std::fs::canonicalize("release/Splitter/sing-box.exe").unwrap()).unwrap();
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
