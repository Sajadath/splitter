use serde_json::{json, Value};
use std::{collections::BTreeMap, io, net::Ipv4Addr, time::Duration};
#[path = "../../src/limit.rs"]
mod limit;
#[path = "../../src/settings.rs"]
mod settings;
use settings::Settings;
mod desktop;
mod engine;
mod testspeed;

type Rules = BTreeMap<String, (String, String)>;
type Nets = BTreeMap<String, Net>;
#[derive(Default, Clone, serde::Serialize)]
struct Net {
    name: String,
    index: u32,
    ip: String,
    kind: u32,
    rate: [u64; 2],
}
fn interfaces() -> io::Result<Nets> {
    let mut nets = Nets::new();
    for dev in if_addrs::get_if_addrs()? {
        let std::net::IpAddr::V4(ip) = dev.ip() else {
            continue;
        };
        let name = dev.name;
        if ip.is_loopback()
            || ip.is_link_local()
            || ip.is_unspecified()
            || ip.octets() == [172, 30, 252, 1]
            || ["utun", "tun", "docker", "veth", "br-", "bridge", "awdl"]
                .iter()
                .any(|p| name.starts_with(p))
        {
            continue;
        }
        let index =
            unsafe { libc::if_nametoindex(std::ffi::CString::new(name.as_bytes())?.as_ptr()) };
        if index == 0 {
            continue;
        }
        let kind = if name.starts_with("wl") { 71 } else { 6 };
        nets.entry(name.clone()).or_insert(Net {
            name,
            index,
            ip: ip.to_string(),
            kind,
            rate: [0; 2],
        });
    }
    Ok(nets)
}
// The shared rate limiter calls this adapter-bound socket function.
mod windows {
    use super::*;
    pub fn dial(index: u32, ip: Ipv4Addr, port: u16) -> io::Result<std::net::TcpStream> {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)?;
        #[cfg(target_os = "linux")]
        {
            let mut buf = [0u8; libc::IF_NAMESIZE];
            if unsafe { libc::if_indextoname(index, buf.as_mut_ptr().cast()) }.is_null() {
                return Err(io::Error::last_os_error());
            }
            socket.bind_device(Some(buf.split(|v| *v == 0).next().unwrap()))?;
        }
        #[cfg(target_os = "macos")]
        if unsafe {
            libc::setsockopt(
                std::os::fd::AsRawFd::as_raw_fd(&socket),
                libc::IPPROTO_IP,
                libc::IP_BOUND_IF,
                (&index as *const u32).cast(),
                4,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        socket.connect_timeout(
            &std::net::SocketAddrV4::new(ip, port).into(),
            Duration::from_secs(4),
        )?;
        Ok(socket.into())
    }
}
fn main() -> io::Result<()> {
    let mode = std::env::args().nth(1).unwrap_or_default();
    if mode == "--agent" {
        return engine::serve();
    }
    if mode == "--check" {
        return engine::check();
    }
    if unsafe { libc::geteuid() } == 0 {
        return Err(io::Error::other("Run the desktop as a normal user"));
    }
    desktop::run(&mode)
}
