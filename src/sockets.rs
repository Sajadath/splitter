use std::{io, net::Ipv4Addr};
use windows_sys::Win32::NetworkManagement::IpHelper::*;

fn rows() -> io::Result<Vec<MIB_TCPROW_OWNER_PID>> {
    let mut size = 65536;
    for _ in 0..4 {
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        let rc = unsafe {
            GetExtendedTcpTable(
                buf.as_mut_ptr().cast(),
                &mut size,
                0,
                2,
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        };
        if rc == 122 {
            continue;
        }
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as _));
        }
        let count = buf[0] as usize;
        if count * std::mem::size_of::<MIB_TCPROW_OWNER_PID>() + 4 > buf.len() * 4 {
            break;
        }
        return Ok(
            unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1).cast(), count) }.to_vec(),
        );
    }
    Err(io::Error::other("TCP table unavailable"))
}
pub fn egress(pid: u32, dst: Ipv4Addr) -> io::Result<Vec<Ipv4Addr>> {
    Ok(rows()?
        .into_iter()
        .filter(|r| {
            r.dwOwningPid == pid && r.dwState == 5 && r.dwRemoteAddr.to_ne_bytes() == dst.octets()
        })
        .map(|r| Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()))
        .collect())
}
// Only explicitly assigned processes' pre-tunnel Internet sockets. Never reset
// loopback, LAN, other processes, or flows already handled by the tunnel.
pub fn reconnect(pids: &[u32], nets: &crate::monitor::Nets) -> io::Result<()> {
    if pids.is_empty() {
        return Ok(());
    }
    for r in rows()? {
        if r.dwState != 5 || !pids.contains(&r.dwOwningPid) {
            continue;
        }
        let remote = Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes());
        let local = Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes());
        if remote.is_loopback()
            || remote.is_private()
            || remote.is_link_local()
            || (remote.octets()[0] == 100 && (64..128).contains(&remote.octets()[1]))
            || !nets.values().any(|v| v.ip == local.to_string())
        {
            continue;
        }
        let row = MIB_TCPROW_LH {
            Anonymous: MIB_TCPROW_LH_0 {
                State: MIB_TCP_STATE_DELETE_TCB,
            },
            dwLocalAddr: r.dwLocalAddr,
            dwLocalPort: r.dwLocalPort,
            dwRemoteAddr: r.dwRemoteAddr,
            dwRemotePort: r.dwRemotePort,
        };
        let rc = unsafe { SetTcpEntry(&row) };
        if rc != 0 && rc != 1168 {
            return Err(io::Error::from_raw_os_error(rc as _));
        }
    }
    Ok(())
}
