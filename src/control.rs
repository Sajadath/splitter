use std::{
    ffi::c_void,
    io,
    ptr::{null, null_mut},
};
use windows_sys::Win32::Networking::WinHttp::*;
pub(crate) struct Handle(pub(crate) *mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
pub(crate) fn checked(p: *mut c_void) -> io::Result<Handle> {
    if p.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(Handle(p))
    }
}
pub(crate) fn check(n: i32) -> io::Result<()> {
    if n == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn request(port: u16, auth: &str, method: &str, path: &str, body: &str) -> io::Result<Vec<u8>> {
    unsafe {
        let session = checked(WinHttpOpen(
            null(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(session.0, 1500, 1500, 1500, 1500))?;
        let conn = checked(WinHttpConnect(
            session.0,
            wide("127.0.0.1").as_ptr(),
            port,
            0,
        ))?;
        let req = checked(WinHttpOpenRequest(
            conn.0,
            wide(method).as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            0,
        ))?;
        let disable = WINHTTP_DISABLE_REDIRECTS;
        check(WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            &disable as *const _ as _,
            4,
        ))?;
        let headers = wide(&format!(
            "Authorization: {auth}\r\nContent-Type: application/json\r\n"
        ));
        let len = body.len() as u32;
        check(WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            u32::MAX,
            body.as_ptr() as _,
            len,
            len,
            0,
        ))?;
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
        if !(200..300).contains(&status) && !(method == "DELETE" && status == 404) {
            return Err(io::Error::other(format!("Router HTTP {status}")));
        }
        let mut buf = [0u8; 8192];
        let mut out = Vec::new();
        loop {
            let mut n = 0;
            check(WinHttpReadData(
                req.0,
                buf.as_mut_ptr() as _,
                buf.len() as _,
                &mut n,
            ))?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..n as usize]);
            if out.len() > 16 * 1024 * 1024 {
                return Err(io::Error::other("Router response too large"));
            }
        }
    }
}
