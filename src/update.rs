use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Sender},
    thread,
    time::Duration,
};
const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "Sajadath/splitter";
struct Asset {
    name: String,
    version: String,
    size: u64,
    digest: String,
}
fn version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let mut nums = [0; 3];
    for n in &mut nums {
        let part = parts.next()?;
        *n = part.parse().ok()?;
        if n.to_string() != part {
            return None;
        }
    }
    parts.next().is_none().then_some(nums)
}
// Match the two routing binaries bundled by package.ps1, even across skipped releases.
fn app_package(dir: &Path) -> io::Result<String> {
    let mut name = String::from("Splitter-Update");
    for file in ["sing-box.exe", "libcronet.dll"] {
        let mut hash = Sha256::new();
        io::copy(&mut File::open(dir.join(file))?, &mut hash)?;
        name.push('-');
        name.push_str(&format!("{:x}", hash.finalize())[..16]);
    }
    Ok(format!("{name}.exe"))
}
fn release(v: &Value, dir: &Path) -> io::Result<Option<Asset>> {
    let tag = v["tag_name"]
        .as_str()
        .and_then(|t| t.strip_prefix('v'))
        .ok_or_else(|| io::Error::other("Invalid release tag"))?;
    let remote = version(tag).ok_or_else(|| io::Error::other("Unexpected release version"))?;
    if v["draft"] != false || v["prerelease"] != false || remote <= version(VERSION).unwrap() {
        return Ok(None);
    }
    let assets = v["assets"]
        .as_array()
        .ok_or_else(|| io::Error::other("No update packages"))?;
    let (name, a) = [
        app_package(dir).ok(),
        Some("Splitter-Update-Engine.exe".into()),
        Some("Splitter-Setup.exe".into()),
    ]
    .into_iter()
    .flatten()
    .find_map(|name| {
        assets
            .iter()
            .find(|x| x["name"] == name && x["state"] == "uploaded")
            .map(|a| (name, a))
    })
    .ok_or_else(|| io::Error::other("Installer not available"))?;
    let digest = a["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .unwrap_or("");
    let size = a["size"].as_u64().unwrap_or(0);
    if digest.len() != 64
        || !digest.bytes().all(|c| c.is_ascii_hexdigit())
        || !(1..=1024 * 1024 * 1024).contains(&size)
    {
        return Err(io::Error::other("Invalid installer metadata"));
    }
    Ok(Some(Asset {
        name,
        version: tag.into(),
        size,
        digest: digest.to_lowercase(),
    }))
}
fn curl() -> Command {
    let mut c = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/curl.exe"),
    );
    c.creation_flags(0x08000000).args([
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "10",
        "-A",
        "Splitter-Windows",
    ]);
    c
}
fn latest() -> io::Result<Option<Asset>> {
    let res = curl()
        .args(["--max-time", "20", "--max-filesize", "1048576"])
        .arg(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .output()?;
    if !res.status.success() {
        return Err(io::Error::other(
            "Cannot reach GitHub Releases. Try again later.",
        ));
    }
    release(
        &serde_json::from_slice(&res.stdout)?,
        std::env::current_exe()?.parent().unwrap(),
    )
}
fn cache(dir: &Path, a: &Asset) -> PathBuf {
    dir.join(format!("Splitter-{}.exe", a.version))
}
fn cleanup(dir: &Path) {
    if let Ok(files) = fs::read_dir(dir) {
        for entry in files.flatten() {
            let name = entry.file_name();
            let Some(n) = name.to_str().and_then(|s| s.strip_prefix("Splitter-")) else {
                continue;
            };
            if n.strip_suffix(".part").and_then(version).is_some()
                || n.strip_suffix(".exe")
                    .and_then(version)
                    .is_some_and(|v| v <= version(VERSION).unwrap())
            {
                for _ in 0..20 {
                    match fs::remove_file(entry.path()) {
                        Ok(()) => break,
                        Err(e)
                            if e.raw_os_error() == Some(32)
                                || e.kind() == io::ErrorKind::PermissionDenied =>
                        {
                            thread::sleep(Duration::from_millis(500))
                        }
                        _ => break,
                    }
                }
            }
        }
    }
}
fn verify(path: &Path, a: &Asset) -> io::Result<File> {
    // Hold a read-only sharing lock through process creation.
    let mut f = OpenOptions::new().read(true).share_mode(1).open(path)?;
    let mut h = Sha256::new();
    if f.metadata()?.len() != a.size
        || io::copy(&mut f, &mut h)? != a.size
        || format!("{:x}", h.finalize()) != a.digest
    {
        return Err(io::Error::other("Installer checksum mismatch"));
    }
    Ok(f)
}
fn transfer(mut source: impl Read, dir: &Path, a: &Asset, tx: &Sender<Value>) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = cache(dir, a);
    let partial = path.with_extension("part");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    let result = (|| {
        let mut buf = [0; 65536];
        let mut count = 0;
        let mut percent = 0;
        loop {
            let n = source.read(&mut buf)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            if count > a.size {
                return Err(io::Error::other("Unexpected download size"));
            }
            file.write_all(&buf[..n])?;
            let p = count * 100 / a.size;
            if p != percent {
                percent = p;
                tx.send(json!({"state":"downloading","version":a.version,"percent":p,"bytes":count,"total":a.size}))
                    .map_err(|_| io::Error::other("Canceled"))?;
            }
        }
        file.sync_all()?;
        drop(file);
        verify(&partial, a)?;
        fs::rename(&partial, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(partial);
    }
    result
}
fn download(dir: &Path, a: &Asset, tx: &Sender<Value>) -> io::Result<()> {
    let mut child = curl()
        .args([
            "--max-time",
            "1800",
            "--speed-limit",
            "1024",
            "--speed-time",
            "45",
        ])
        .arg(format!(
            "https://github.com/{REPO}/releases/download/v{}/{}",
            a.version, a.name
        ))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = transfer(child.stdout.take().unwrap(), dir, a, tx);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(io::Error::other(
            "Download interrupted. Check the connection and retry.",
        ));
    }
    result
}
fn launch(dir: &Path, a: &Asset) -> io::Result<()> {
    let path = cache(dir, a);
    let _lock = verify(&path, a)?;
    let exe = std::env::current_exe()?;
    let parent = exe.parent().unwrap();
    let mut cmd = Command::new(path);
    cmd.args(["/SILENT", "/NORESTART", "/SP-", "/SPLITTERUPDATE=1"])
        .arg(format!("/DIR={}", parent.display()));
    if !parent.join("unins000.exe").exists() {
        cmd.args(["/PORTABLE=1", "/NOICONS"]);
    }
    cmd.spawn()?;
    Ok(())
}

pub fn start(
    dir: PathBuf,
    auto: bool,
    tx: Sender<Value>,
    on_launch: impl FnOnce() + Send + 'static,
) -> Sender<String> {
    let (send, rx) = mpsc::channel::<String>();
    if auto {
        let _ = send.send("update".into());
    }
    thread::spawn(move || {
        cleanup(&dir);
        let mut asset: Option<Asset> = None;
        for action in rx {
            let r = (|| -> io::Result<Value> {
                if action == "update" {
                    let _ = tx.send(json!({"state":"checking"}));
                    asset = latest()?;
                    let Some(a) = &asset else {
                        return Ok(json!({"state":"current"}));
                    };
                    return Ok(
                        json!({"state":if verify(&cache(&dir,a),a).is_ok(){"ready"}else{"available"},"version":a.version,"total":a.size}),
                    );
                }
                let a = asset
                    .as_ref()
                    .ok_or_else(|| io::Error::other("Check for updates first"))?;
                if action == "download" {
                    let _ = tx.send(json!({"state":"downloading","version":a.version,"percent":0,"bytes":0,"total":a.size}));
                    download(&dir, a, &tx)?;
                    return Ok(json!({"state":"ready","version":a.version}));
                }
                let _ = tx.send(json!({"state":"applying","version":a.version}));
                launch(&dir, a)?;
                Ok(json!({"state":"exit"}))
            })();
            if matches!(&r,Ok(v) if v["state"]=="exit") {
                on_launch();
                return;
            }
            let _ = tx.send(r.unwrap_or_else(
                |e| json!({"state":"error","retry":action!="update","message":e.to_string()}),
            ));
        }
    });
    send
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_only() {
        let mut v = json!({"tag_name":"v16.0.0","draft":false,"prerelease":false,"assets":[{"name":"Splitter-Setup.exe","state":"uploaded","size":123,"digest":format!("sha256:{}","a".repeat(64))}]});
        assert!(release(&v, Path::new("missing")).unwrap().is_some());
        v["draft"] = json!(true);
        assert!(release(&v, Path::new("missing")).unwrap().is_none());
        v["draft"] = json!(false);
        v["tag_name"] = json!("v0.4.0");
        assert!(release(&v, Path::new("missing")).unwrap().is_none());
        assert!(version("../x").is_none());
    }
    #[test]
    fn component_selection() {
        let dir = std::env::temp_dir().join(format!("splitter-selection-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("sing-box.exe"), b"abc").unwrap();
        fs::write(dir.join("libcronet.dll"), b"abc").unwrap();
        let small = "Splitter-Update-ba7816bf8f01cfea-ba7816bf8f01cfea.exe";
        let engine = "Splitter-Update-Engine.exe";
        let assets=["Splitter-Setup.exe",engine,small].map(|name|json!({"name":name,"size":123,"state":"uploaded","digest":format!("sha256:{}","f".repeat(64))}));
        let v = json!({"tag_name":"v15.0.0","draft":false,"prerelease":false,"assets":assets});
        assert_eq!(release(&v, &dir).unwrap().unwrap().name, small);
        fs::write(dir.join("libcronet.dll"), b"changed").unwrap();
        assert_eq!(release(&v, &dir).unwrap().unwrap().name, engine);
        for file in ["sing-box.exe", "libcronet.dll"] {
            fs::remove_file(dir.join(file)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn verified_cache() {
        let dir =
            std::env::temp_dir().join(format!("splitter-updater-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let a = Asset {
            name: "Splitter-Setup.exe".into(),
            version: VERSION.into(),
            size: 3,
            digest: format!("{:x}", Sha256::digest(b"abc")),
        };
        assert!(transfer(&b"bad"[..], &dir, &a, &tx).is_err());
        assert!(!cache(&dir, &a).exists());
        transfer(&b"abc"[..], &dir, &a, &tx).unwrap();
        let progress = rx.try_iter().last().unwrap();
        assert_eq!(progress["percent"], 100);
        assert_eq!(progress["bytes"], 3);
        assert_eq!(progress["total"], 3);
        verify(&cache(&dir, &a), &a).unwrap();
        cleanup(&dir);
        fs::remove_dir(dir).unwrap();
    }
}
