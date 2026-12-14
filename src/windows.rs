use std::{
    io,
    net::{Ipv4Addr, TcpStream},
    os::windows::io::FromRawSocket,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*, Networking::WinSock::*, System::Registry::*, UI::Controls::Dialogs::*,
};
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn startup(on: bool) -> io::Result<()> {
    unsafe {
        let mut key = null_mut();
        let code = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run").as_ptr(),
            0,
            null_mut(),
            0,
            KEY_SET_VALUE,
            null_mut(),
            &mut key,
            null_mut(),
        );
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as _));
        }
        let name = wide("Splitter");
        let path = wide(&format!(
            "\"{}\" --startup",
            std::env::current_exe()?.display()
        ));
        let code = if on {
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                path.as_ptr().cast(),
                (path.len() * 2) as _,
            )
        } else {
            RegDeleteValueW(key, name.as_ptr())
        };
        RegCloseKey(key);
        if code != 0 && code != ERROR_FILE_NOT_FOUND {
            return Err(io::Error::from_raw_os_error(code as _));
        }
        Ok(())
    }
}
pub fn pick(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        let mut path = [0u16; 32768];
        let types = wide("Applications (*.exe)\0*.exe\0");
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as _;
        ofn.hwndOwner = hwnd;
        ofn.lpstrFile = path.as_mut_ptr();
        ofn.nMaxFile = path.len() as _;
        ofn.lpstrFilter = types.as_ptr();
        ofn.Flags = OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
        let file = String::from_utf16_lossy(&path[..path.iter().position(|v| *v == 0)?]);
        file.to_lowercase().ends_with(".exe").then_some(file)
    }
}
pub fn dial(index: u32, ip: Ipv4Addr, port: u16) -> io::Result<TcpStream> {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let _ = std::net::UdpSocket::bind("127.0.0.1:0");
    });
    unsafe {
        let fd = socket(AF_INET as _, SOCK_STREAM, IPPROTO_TCP);
        if fd == INVALID_SOCKET {
            return Err(io::Error::from_raw_os_error(WSAGetLastError()));
        }
        let stream = TcpStream::from_raw_socket(fd as _);
        let fail = || io::Error::from_raw_os_error(WSAGetLastError());
        if setsockopt(
            fd,
            IPPROTO_IP,
            IP_UNICAST_IF,
            index.to_be_bytes().as_ptr(),
            4,
        ) != 0
        {
            return Err(fail());
        }
        let mut addr: SOCKADDR_IN = std::mem::zeroed();
        addr.sin_family = AF_INET;
        addr.sin_port = port.to_be();
        addr.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());
        stream.set_nonblocking(true)?;
        if connect(
            fd,
            &addr as *const _ as _,
            std::mem::size_of_val(&addr) as _,
        ) != 0
        {
            if WSAGetLastError() != WSAEWOULDBLOCK {
                return Err(fail());
            }
            let mut fds: FD_SET = std::mem::zeroed();
            fds.fd_count = 1;
            fds.fd_array[0] = fd;
            let mut errors = fds;
            if select(
                0,
                null_mut(),
                &mut fds,
                &mut errors,
                &TIMEVAL {
                    tv_sec: 3,
                    tv_usec: 0,
                },
            ) <= 0
            {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if let Some(e) = stream.take_error()? {
                return Err(e);
            }
        }
        stream.set_nonblocking(false)?;
        Ok(stream)
    }
}
