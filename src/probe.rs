use super::*;
use std::{io, net::TcpStream, thread::sleep};
pub fn run() -> io::Result<Vec<String>> {
    if !admin() {
        return Err(io::Error::other("Administrator rights required"));
    }
    let exe = std::env::current_exe()?;
    let nets = networks(&Nets::new(), 1.);
    let mut rules = Rules::new();
    let mut plan = Plan::new(&nets, &rules)?;
    plan.cfg["inbounds"][0]["route_address"] = json!(["1.0.0.1/32"]);
    let mut r = Router::run(plan, exe.with_file_name("sing-box.exe"))?;
    sleep(Duration::from_secs(3));
    if r.child.try_wait()?.is_some() {
        return Err(io::Error::other(r.error(true)));
    }
    let mut results = vec![];
    let mut last = None;
    for (id, n) in nets.iter().take(2).chain(nets.iter().take(1)) {
        let path = exe.to_string_lossy().to_string();
        rules.insert(path.clone(), (id.clone(), n.name.clone()));
        r.plan.apply(&rules)?;
        let socket =
            TcpStream::connect_timeout(&"1.0.0.1:443".parse().unwrap(), Duration::from_secs(4))?;
        sleep(Duration::from_millis(700));
        let flows = r.plan.flows()?;
        let matched = flows.iter().any(|c| {
            flow_path(c) == Some(path.as_str())
                && c["chains"]
                    .as_array()
                    .is_some_and(|v| v.contains(&json!(r.plan.tag(&path, &rules))))
        });
        let ips = crate::sockets::egress(r.child.id(), "1.0.0.1".parse().unwrap())?;
        results.push(format!(
            "{}: matched={matched} outbound={ips:?} expected={} error={}",
            n.name,
            n.ip,
            r.error(false)
        ));
        last = Some(socket);
    }
    drop(last);
    Ok(results)
}
