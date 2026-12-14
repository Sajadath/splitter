use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::atomic::{AtomicBool, AtomicU32, Ordering::*},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub const CLASS: &str = "Splitter.Routing.Main";
const TRAY: u32 = WM_APP + 203;
const OPEN: u32 = TRAY + 1;
static CREATED: AtomicU32 = AtomicU32::new(0);
static PRESENT: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicBool = AtomicBool::new(false);
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn message(s: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(s).as_ptr(),
            wide("Splitter").as_ptr(),
            MB_ICONERROR,
        );
    }
}
pub fn acquire() -> bool {
    unsafe {
        // Elevated handoff starts while the old event loop is still shutting down.
        let retry = std::env::args().nth(1).as_deref() == Some("--handoff");
        for _ in 0..100 {
            let h = CreateMutexW(
                null_mut(),
                0,
                wide("Local\\SplitterRoutingDesktop").as_ptr(),
            );
            if h.is_null() {
                message("Cannot open the Splitter instance lock.");
                return false;
            }
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return true;
            }
            CloseHandle(h);
            if !retry {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let hwnd = FindWindowW(wide(CLASS).as_ptr(), std::ptr::null());
        if !hwnd.is_null() {
            PostMessageW(hwnd, OPEN, 0, 0);
        }
        false
    }
}
unsafe fn notify(hwnd: HWND, cmd: u32) -> bool {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = size_of::<NOTIFYICONDATAW>() as _;
    n.hWnd = hwnd;
    n.uID = 1;
    n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    n.uCallbackMessage = TRAY;
    n.hIcon = icon(GetSystemMetrics(SM_CXSMICON));
    let label = wide(if LIVE.load(Relaxed) {
        "Splitter | IPv4 routing on"
    } else {
        "Splitter | Routing inactive"
    });
    n.szTip[..label.len()].copy_from_slice(&label);
    Shell_NotifyIconW(cmd, &n) != 0
}
unsafe fn icon(px: i32) -> HICON {
    LoadImageW(
        GetModuleHandleW(std::ptr::null()),
        1usize as _,
        IMAGE_ICON,
        px,
        px,
        LR_SHARED,
    )
}
unsafe fn restore(hwnd: HWND) {
    ShowWindow(
        hwnd,
        if IsIconic(hwnd) != 0 {
            SW_RESTORE
        } else {
            SW_SHOW
        },
    );
    SetForegroundWindow(hwnd);
}
pub fn install(hwnd: HWND) {
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETICON,
            ICON_BIG as _,
            icon(GetSystemMetrics(SM_CXICON)) as _,
        );
        SendMessageW(
            hwnd,
            WM_SETICON,
            ICON_SMALL as _,
            icon(GetSystemMetrics(SM_CXSMICON)) as _,
        );
        let created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        CREATED.store(created, Relaxed);
        for msg in [created, OPEN] {
            ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, null_mut());
        }
        if SetWindowSubclass(hwnd, Some(proc), 1, 0) != 0 {
            PRESENT.store(notify(hwnd, NIM_ADD), Relaxed);
        }
    }
}
pub fn update(hwnd: HWND, on: bool) {
    unsafe {
        if LIVE.swap(on, Relaxed) != on && PRESENT.load(Relaxed) {
            notify(hwnd, NIM_MODIFY);
        }
    }
}
pub fn remove(hwnd: HWND) {
    unsafe {
        if PRESENT.swap(false, Relaxed) {
            notify(hwnd, NIM_DELETE);
        }
        RemoveWindowSubclass(hwnd, Some(proc), 1);
    }
}
unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    if msg != 0 && msg == CREATED.load(Relaxed) {
        let ok = notify(hwnd, NIM_ADD);
        PRESENT.store(ok, Relaxed);
        if !ok && IsWindowVisible(hwnd) == 0 {
            restore(hwnd)
        }
        return 0;
    }
    match msg {
        OPEN => {
            restore(hwnd);
            return 0;
        }
        WM_SIZE if w == SIZE_MINIMIZED as usize && PRESENT.load(Relaxed) => {
            if notify(hwnd, NIM_MODIFY) {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
        TRAY => {
            match l as u32 {
                WM_LBUTTONUP => restore(hwnd),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    let menu = CreatePopupMenu();
                    let mut point = zeroed();
                    GetCursorPos(&mut point);
                    AppendMenuW(menu, MF_STRING, 1, wide("Open Splitter").as_ptr());
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                    AppendMenuW(menu, MF_STRING, 2, wide("Quit Splitter").as_ptr());
                    SetForegroundWindow(hwnd);
                    let item = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        point.x,
                        point.y,
                        0,
                        hwnd,
                        std::ptr::null(),
                    );
                    DestroyMenu(menu);
                    PostMessageW(hwnd, WM_NULL, 0, 0);
                    match item {
                        1 => restore(hwnd),
                        2 => {
                            PostMessageW(hwnd, WM_CLOSE, 0, 0);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            return 0;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, w, l)
}
