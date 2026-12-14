//! Installed mode only. The service never loads settings from the user's profile.
use crate::{backend, monitor, Settings};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    ptr::null_mut,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    Storage::FileSystem::*,
    System::{Pipes::*, RemoteDesktop::*, Services::*, Threading::*},
};
const PIPE: &str = r"\\.\pipe\SplitterRoutingV5";
static STOP: AtomicBool = AtomicBool::new(false);
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn trusted(pid: u32, client: bool) -> bool {
    unsafe {
        let mut sid = 0;
        if ProcessIdToSessionId(pid, &mut sid) == 0
            || sid
                != if client {
                    WTSGetActiveConsoleSessionId()
                } else {
                    0
                }
        {
            return false;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut path = [0u16; 1024];
        let mut len = 1024;
        let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(h);
        ok != 0
            && std::env::current_exe().is_ok_and(|p| {
                p.to_string_lossy()
                    .eq_ignore_ascii_case(&String::from_utf16_lossy(&path[..len as usize]))
            })
    }
}
pub fn connect() -> Option<File> {
    let f = OpenOptions::new()
        .access_mode(GENERIC_READ | FILE_WRITE_DATA)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(PIPE)
        .ok()?;
    let mut pid = 0;
    if unsafe { GetNamedPipeServerProcessId(f.as_raw_handle(), &mut pid) } == 0
        || !trusted(pid, false)
    {
        return None;
    }
    Some(f)
}
fn send(f: &mut File, v: impl serde::Serialize) -> io::Result<()> {
    let b = serde_json::to_vec(&v)?;
    if b.len() > 1024 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    f.write_all(&(b.len() as u32).to_le_bytes())?;
    f.write_all(&b)
}
fn receive<T: serde::de::DeserializeOwned>(f: &mut File) -> io::Result<T> {
    let mut size = [0; 4];
    f.read_exact(&mut size)?;
    let size = u32::from_le_bytes(size) as usize;
    if size > 1024 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; size];
    f.read_exact(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}
pub fn request(
    f: &mut File,
    cfg: &Settings,
    health: &BTreeMap<String, bool>,
    enabled: bool,
) -> io::Result<backend::Snapshot> {
    send(f, (cfg, health, enabled))?;
    receive(f)
}
fn session(f: &mut File, pid: u32) -> io::Result<()> {
    let mut slot = None;
    let counts = monitor::Counters::default();
    let etw = monitor::track(counts.clone());
    while !STOP.load(Ordering::Relaxed) {
        let (cfg, health, enabled): (Settings, BTreeMap<String, bool>, bool) = receive(f)?;
        if !trusted(pid, true)
            || !cfg.profiles.contains_key(&cfg.profile)
            || cfg.profiles[&cfg.profile].len() > 512
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let nets = monitor::networks(&Default::default(), 1.);
        let mut snap = backend::tick(&mut slot, &nets, &cfg, &health, enabled);
        snap.rates = std::mem::take(&mut *counts.lock().unwrap());
        snap.meter = etw.is_ok();
        send(f, snap)?;
    }
    Ok(())
}
unsafe fn listen() -> io::Result<()> {
    let mut sd = null_mut();
    // Only interactive clients, no remote clients or additional pipe servers.
    if ConvertStringSecurityDescriptorToSecurityDescriptorW(
        wide("D:P(A;;GA;;;SY)(A;;0x12008B;;;IU)").as_ptr(),
        1,
        &mut sd,
        null_mut(),
    ) == 0
    {
        return Err(io::Error::last_os_error());
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as _,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    let h = CreateNamedPipeW(
        wide(PIPE).as_ptr(),
        PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
        PIPE_REJECT_REMOTE_CLIENTS,
        1,
        65536,
        65536,
        0,
        &sa,
    );
    LocalFree(sd);
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let mut file = File::from_raw_handle(h);
    while !STOP.load(Ordering::Relaxed) {
        if ConnectNamedPipe(h, null_mut()) == 0 && GetLastError() != ERROR_PIPE_CONNECTED {
            break;
        }
        let mut pid = 0;
        if GetNamedPipeClientProcessId(h, &mut pid) != 0 && trusted(pid, true) {
            let _ = session(&mut file, pid);
        }
        DisconnectNamedPipe(h);
    }
    Ok(())
}
unsafe extern "system" fn control(
    code: u32,
    _: u32,
    _: *mut std::ffi::c_void,
    _: *mut std::ffi::c_void,
) -> u32 {
    if code == SERVICE_CONTROL_STOP || code == SERVICE_CONTROL_SHUTDOWN {
        STOP.store(true, Ordering::Relaxed);
    }
    0
}
unsafe extern "system" fn start(_: u32, _: *mut *mut u16) {
    let handle =
        RegisterServiceCtrlHandlerExW(wide("SplitterRouting").as_ptr(), Some(control), null_mut());
    if handle.is_null() {
        return;
    }
    let mut s = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: SERVICE_RUNNING,
        dwControlsAccepted: SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
        ..std::mem::zeroed()
    };
    SetServiceStatus(handle, &s);
    let worker = std::thread::spawn(|| {
        let _ = listen();
    });
    while !worker.is_finished() && !STOP.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    s.dwCurrentState = SERVICE_STOPPED;
    s.dwControlsAccepted = 0;
    SetServiceStatus(handle, &s);
}
pub fn dispatch() {
    unsafe {
        let mut name = wide("SplitterRouting");
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: name.as_mut_ptr(),
                lpServiceProc: Some(start),
            },
            std::mem::zeroed(),
        ];
        StartServiceCtrlDispatcherW(table.as_ptr());
    }
}
