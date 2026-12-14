use std::{path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=assets/Splitter.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    let sdk =
        PathBuf::from(std::env::var_os("ProgramFiles(x86)").unwrap()).join("Windows Kits/10/bin");
    let rc = std::fs::read_dir(sdk)
        .unwrap()
        .flatten()
        .map(|p| p.path().join("x64/rc.exe"))
        .filter(|p| p.exists())
        .max()
        .expect("Windows SDK rc.exe required");
    let res = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("splitter.res");
    assert!(Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg("assets/app.rc")
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-arg={}", res.display());
}
