use crate::monitor::Nets;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    mem::{size_of, zeroed},
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, Command, Stdio},
    ptr::null_mut,
};
use windows_sys::Win32::{Foundation::*, System::JobObjects::*};
pub type Rules = BTreeMap<String, (String, String)>;

use std::{net::TcpListener, path::PathBuf, time::Duration};
pub struct Plan {
    pub links: BTreeMap<String, String>,
    pub rules: Rules,
    pub pool: Vec<u32>,
    pub limits: crate::limit::Limits,
    relays: Vec<crate::limit::Relay>,
    dir: PathBuf,
    pub cfg: Value,
    api: u16,
}
pub fn links(nets: &Nets) -> BTreeMap<String, String> {
    nets.iter()
        .map(|(k, v)| (k.clone(), v.name.clone()))
        .collect()
}
impl Plan {
    pub fn new(nets: &Nets, rules: &Rules) -> io::Result<Self> {
        Self::with_limits(nets, rules, Default::default())
    }
    pub fn with_limits(
        nets: &Nets,
        rules: &Rules,
        limits: crate::limit::Limits,
    ) -> io::Result<Self> {
        Self::build(nets, rules, limits, vec![])
    }
    pub fn build(
        nets: &Nets,
        rules: &Rules,
        limits: crate::limit::Limits,
        pool: Vec<u32>,
    ) -> io::Result<Self> {
        let addr = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
        let mut key = [0u8; 32];
        getrandom::getrandom(&mut key).map_err(|_| io::Error::other("No random source"))?;
        let secret = format!("{:x}", Sha256::digest(key));
        let dir = std::env::temp_dir().join(format!("Splitter-{}", &secret[..12]));
        std::fs::create_dir(&dir)?;
        let mut out = vec![json!({"type":"direct","tag":"windows"})];
        let mut sets = vec![
            json!({"type":"local","tag":"blocked","format":"source","path":dir.join("blocked.json")}),
        ];
        let mut routes = vec![json!({"rule_set":"blocked","action":"reject"})];
        let mut relays = vec![];
        if let Some(first) = pool.first() {
            let primary = nets
                .values()
                .position(|n| n.index == *first)
                .ok_or_else(|| io::Error::other("Network disconnected"))?;
            let relay = crate::limit::Relay::pool(pool.clone(), 0, 0, secret.clone())?;
            out.push(json!({"type":"socks","tag":"combine","server":"127.0.0.1","server_port":relay.port,"version":"5","username":"split","password":secret}));
            routes.push(json!({"network":"tcp","action":"route","outbound":"combine"}));
            routes
                .push(json!({"network":"udp","action":"route","outbound":format!("nic{primary}")}));
            relays.push(relay);
        }
        for (i, (path, (index, down, up, _))) in limits.iter().enumerate() {
            let tag = format!("rate{i}");
            let relay = crate::limit::Relay::start(*index, *down, *up, secret.clone())?;
            out.push(json!({"type":"socks","tag":tag,"server":"127.0.0.1","server_port":relay.port,"version":"5","username":"split","password":secret}));
            routes.push(
                json!({"network":"tcp","process_path":[path],"action":"route","outbound":tag}),
            );
            relays.push(relay);
        }
        for (i, n) in nets.values().enumerate() {
            let tag = format!("nic{i}");
            out.push(json!({"type":"direct","tag":tag,"bind_interface":n.name}));
            sets.push(json!({"type":"local","tag":tag,"format":"source","path":dir.join(format!("{tag}.json"))}));
            routes.push(json!({"rule_set":tag,"action":"route","outbound":tag}));
        }
        out.push(json!({"type":"selector","tag":"other","outbounds":out.iter().map(|x|&x["tag"]).collect::<Vec<_>>()}));
        let cfg = json!({"log":{"level":"error","timestamp":false},
 "experimental":{"clash_api":{"external_controller":addr.to_string(),"secret":secret}},
 "inbounds":[{"type":"tun","interface_name":"SplitterTun","address":["172.30.252.1/30"],"auto_route":true,"stack":"gvisor","mtu":1500,"dns_mode":"disabled"}],
 "outbounds":out,"route":{"auto_detect_interface":true,"rule_set":sets,"rules":routes,"final":"other"}});
        let mut p = Self {
            links: links(nets),
            pool,
            limits,
            relays,
            rules: Rules::new(),
            dir,
            cfg,
            api: addr.port(),
        };
        p.write_sets(rules)?;
        p.cfg["outbounds"]
            .as_array_mut()
            .unwrap()
            .last_mut()
            .unwrap()["default"] = json!(p.tag("*", rules));
        p.rules = rules.clone();
        Ok(p)
    }
    pub fn tag(&self, path: &str, rules: &Rules) -> String {
        if rules.get(path).is_some_and(|r| r.0 == "reject") {
            return "reject".into();
        }
        rules
            .get(path)
            .and_then(|(id, _)| self.links.keys().position(|k| k == id))
            .map(|i| format!("nic{i}"))
            .unwrap_or_else(|| "windows".into())
    }
    fn write_sets(&self, rules: &Rules) -> io::Result<()> {
        for (i, id) in self
            .links
            .keys()
            .map(String::as_str)
            .chain(["reject"])
            .enumerate()
        {
            let paths: Vec<_> = rules
                .iter()
                .filter(|(p, r)| p.as_str() != "*" && r.0 == id)
                .map(|(p, _)| p)
                .collect();
            let items = if paths.is_empty() {
                vec![]
            } else {
                vec![json!({"process_path":paths})]
            };
            let data = serde_json::to_vec(&json!({"version":3,"rules":items}))?;
            let path = self.dir.join(if id == "reject" {
                "blocked.json".into()
            } else {
                format!("nic{i}.json")
            });
            if std::fs::read(&path).ok().as_ref() != Some(&data) {
                std::fs::write(path, data)?;
            }
        }
        Ok(())
    }
    fn auth(&self) -> String {
        format!(
            "Bearer {}",
            self.cfg["experimental"]["clash_api"]["secret"]
                .as_str()
                .unwrap()
        )
    }
    pub fn flows(&self) -> io::Result<Vec<Value>> {
        let data: Value = serde_json::from_slice(&crate::control::request(
            self.api,
            &self.auth(),
            "GET",
            "/connections",
            "",
        )?)?;
        Ok(data["connections"].as_array().cloned().unwrap_or_default())
    }
    pub fn apply(&mut self, rules: &Rules) -> io::Result<()> {
        if self.rules == *rules {
            return Ok(());
        }
        let old = self.flows()?;
        self.write_sets(rules)?;
        let default = self.tag("*", rules);
        if default != self.tag("*", &self.rules) {
            crate::control::request(
                self.api,
                &self.auth(),
                "PUT",
                "/proxies/other",
                &json!({"name":default}).to_string(),
            )?;
        }
        std::thread::sleep(Duration::from_millis(600));
        for c in old {
            let Some(path) = flow_path(&c) else { continue };
            let route = |r: &Rules| self.tag(if r.contains_key(path) { path } else { "*" }, r);
            if route(&self.rules) == route(rules) {
                continue;
            }
            let Some(id) = c["id"].as_str() else { continue };
            if id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') && !id.is_empty() {
                crate::control::request(
                    self.api,
                    &self.auth(),
                    "DELETE",
                    &format!("/connections/{id}"),
                    "",
                )?;
            }
        }
        self.rules = rules.clone();
        Ok(())
    }
}
pub fn flow_path(c: &Value) -> Option<&str> {
    c["metadata"]["processPath"]
        .as_str()
        .filter(|p| !p.is_empty())
        .or_else(|| c["metadata"]["process"].as_str())
}
impl Drop for Plan {
    fn drop(&mut self) {
        self.relays.clear();
        let _ = std::fs::remove_file(self.dir.join("blocked.json"));
        for i in 0..self.links.len() {
            let _ = std::fs::remove_file(self.dir.join(format!("nic{i}.json")));
        }
        let _ = std::fs::remove_dir(&self.dir);
    }
}
pub struct Router {
    pub child: Child,
    job: HANDLE,
    pub plan: Plan,
    pub first: bool,
    pub started: std::time::Instant,
    errors: std::sync::Arc<std::sync::Mutex<String>>,
    reader: Option<std::thread::JoinHandle<()>>,
}
impl Router {
    pub fn error(&mut self, exited: bool) -> String {
        if exited {
            if let Some(t) = self.reader.take() {
                let _ = t.join();
            }
        }
        self.errors.lock().unwrap().clone()
    }
    pub fn ready(&self) -> bool {
        use windows_sys::Win32::NetworkManagement::IpHelper::*;
        // Ask Windows which adapter would carry an ordinary public IPv4 packet.
        unsafe {
            let mut row: MIB_IF_ROW2 = zeroed();
            if GetBestInterface(0x01010101, &mut row.InterfaceIndex) != 0
                || GetIfEntry2(&mut row) != 0
            {
                return false;
            }
            row.OperStatus == 1
                && String::from_utf16_lossy(&row.Alias).trim_end_matches('\0') == "SplitterTun"
        }
    }
    fn verify(exe: std::path::PathBuf) -> io::Result<()> {
        for (file, digest) in [
            (
                &exe,
                "3b05bed4dcbfcaf2cea3de786486d8bcc0354582b104a31db67c3a7c27ff9b2c",
            ),
            (
                &exe.with_file_name("libcronet.dll"),
                "605af9efeb8daeab3926f6c3f34e0f075edf31645e2952be2e2a5dca13a97fc2",
            ),
        ] {
            let mut hash = Sha256::new();
            io::copy(&mut std::fs::File::open(file)?, &mut hash)?;
            if format!("{:x}", hash.finalize()) != digest {
                return Err(io::Error::other("Routing component checksum mismatch"));
            }
        }
        Ok(())
    }
    pub fn run(plan: Plan, exe: PathBuf) -> io::Result<Self> {
        Self::verify(exe.clone())?;
        let mut child = Command::new(&exe)
            .args(["run", "-c", "stdin"])
            .current_dir(exe.parent().unwrap())
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        // The helper cannot start routing until it receives its config inside the job.
        unsafe {
            let job = CreateJobObjectW(null_mut(), null_mut());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if job.is_null()
                || SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &limits as *const _ as _,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as _,
                ) == 0
                || AssignProcessToJobObject(job, child.as_raw_handle()) == 0
            {
                let e = io::Error::last_os_error();
                if !job.is_null() {
                    CloseHandle(job);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            let stderr = child.stderr.take().unwrap();
            let errors = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            let latest = errors.clone();
            let reader = std::thread::spawn(move || {
                use std::io::BufRead;
                for line in io::BufReader::new(stderr).lines().map_while(Result::ok) {
                    *latest.lock().unwrap() = line;
                }
            });
            let mut r = Self {
                child,
                job,
                plan,
                first: true,
                started: std::time::Instant::now(),
                errors,
                reader: Some(reader),
            };
            r.child
                .stdin
                .take()
                .unwrap()
                .write_all(r.plan.cfg.to_string().as_bytes())?;
            Ok(r)
        }
    }
}
impl Drop for Router {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.job);
        }
        let _ = self.child.wait();
    }
}
