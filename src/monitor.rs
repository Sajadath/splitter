use base64::Engine;
use ferrisetw::{
    parser::Parser,
    provider::{
        kernel_providers::{KernelProvider, TCP_IP_PROVIDER},
        Provider,
    },
    schema_locator::SchemaLocator,
    trace::*,
    EventRecord,
};
use serde::Serialize;
use std::{
    collections::BTreeMap as Map,
    ffi::CStr,
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::{Arc, Mutex},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    NetworkManagement::IpHelper::*,
    System::{Diagnostics::ToolHelp::*, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

type Rates = Map<u32, [u64; 2]>;
pub type Counters = Arc<Mutex<Rates>>;
pub fn track(bytes: Counters) -> Result<KernelTrace, String> {
    let udp = KernelProvider::new(
        "bf3a50c5-a9c9-4988-a005-2df0b7c80f80".into(),
        TCP_IP_PROVIDER.flags,
    );
    let callback = move |r: &EventRecord, s: &SchemaLocator| {
        let dir = match r.opcode() {
            11 | 27 => 0,
            10 | 26 => 1,
            _ => return,
        };
        if let Ok(schema) = s.event_schema(r) {
            let p = Parser::create(r, &schema);
            let pid: Result<u32, _> = p.try_parse("PID");
            let n: Result<u32, _> = p.try_parse("size");
            if let (Ok(pid), Ok(n)) = (pid, n) {
                bytes.lock().unwrap().entry(pid).or_default()[dir] += n as u64;
            }
        }
    };
    KernelTrace::new()
        .named(format!("Splitter-Network-{}", std::process::id()))
        .enable(
            Provider::kernel(&TCP_IP_PROVIDER)
                .add_callback(callback.clone())
                .build(),
        )
        .enable(Provider::kernel(&udp).add_callback(callback).build())
        .start_and_process()
        .map_err(|err| format!("Windows network trace failed: {err:?}"))
}
fn wide(v: &[u16]) -> String {
    String::from_utf16_lossy(v.split(|c| *c == 0).next().unwrap())
}
#[derive(Default, Serialize)]
pub struct App {
    pub pids: Vec<u32>,
    pub rate: [u64; 2],
}
pub fn apps(mut rates: Rates, dt: f64) -> Map<String, App> {
    unsafe {
        let mut out = Map::<String, App>::new();
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as _;
        let mut ok = Process32FirstW(h, &mut e);
        let mut path = [0u16; 32768];
        while ok != 0 {
            let pid = e.th32ProcessID;
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !p.is_null() {
                let mut len = path.len() as u32;
                if QueryFullProcessImageNameW(p, 0, path.as_mut_ptr(), &mut len) != 0 {
                    let file = String::from_utf16_lossy(&path[..len as usize]);
                    if !file.ends_with("\\sing-box.exe") && pid != std::process::id() {
                        let app = out.entry(file).or_default();
                        app.pids.push(pid);
                        if let Some(b) = rates.remove(&pid) {
                            for i in 0..2 {
                                app.rate[i] += (b[i] as f64 / dt) as u64;
                            }
                        }
                    }
                }
                CloseHandle(p);
            }
            ok = Process32NextW(h, &mut e);
        }
        CloseHandle(h);
        out
    }
}
pub fn icon(path: &str) -> Option<String> {
    unsafe {
        let mut f: SHFILEINFOW = zeroed();
        let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
        if SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut f,
            size_of::<SHFILEINFOW>() as _,
            SHGFI_ICON,
        ) == 0
        {
            return None;
        }
        let mut info: ICONINFO = zeroed();
        let ok = GetIconInfo(f.hIcon, &mut info);
        DestroyIcon(f.hIcon);
        if ok == 0 {
            return None;
        }
        let mut bmp: BITMAP = zeroed();
        GetObjectW(
            info.hbmColor,
            size_of::<BITMAP>() as _,
            &mut bmp as *mut _ as _,
        );
        let w = bmp.bmWidth;
        let mut data = vec![0; (w * w * 4) as usize];
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as _;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -w;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biPlanes = 1;
        let dc = GetDC(null_mut());
        let n = GetDIBits(
            dc,
            info.hbmColor,
            0,
            w as _,
            data.as_mut_ptr() as _,
            &mut bi,
            DIB_RGB_COLORS,
        );
        ReleaseDC(null_mut(), dc);
        DeleteObject(info.hbmColor);
        DeleteObject(info.hbmMask);
        if n == 0 {
            return None;
        }
        for c in data.chunks_exact_mut(4) {
            c.swap(0, 2);
        }
        let mut buf = Vec::new();
        let mut enc = png::Encoder::new(&mut buf, w as _, w as _);
        enc.set_color(png::ColorType::Rgba);
        enc.write_header().ok()?.write_image_data(&data).ok()?;
        Some(base64::engine::general_purpose::STANDARD.encode(buf))
    }
}
#[derive(Serialize, Default, Clone)]
pub struct Net {
    pub name: String,
    pub ip: String,
    pub kind: u32,
    pub index: u32,
    pub rate: [u64; 2],
    #[serde(skip)]
    total: [u64; 2],
}
pub type Nets = Map<String, Net>;
pub fn networks(prev: &Nets, dt: f64) -> Nets {
    unsafe {
        let mut out = Nets::new();
        let mut len = 65536;
        let mut buf = vec![0u64; len as usize / 8];
        let mut a = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        if GetAdaptersAddresses(0, GAA_FLAG_INCLUDE_GATEWAYS, null_mut(), a, &mut len) != 0 {
            return out;
        }
        while let Some(v) = a.as_ref() {
            a = v.Next;
            if v.OperStatus != 1 || v.IfType == 24 || v.FirstGatewayAddress.is_null() {
                continue;
            }
            let mut row: MIB_IF_ROW2 = zeroed();
            row.InterfaceLuid = v.Luid;
            if GetIfEntry2(&mut row) != 0 {
                continue;
            }
            let name = wide(&row.Alias);
            if name == "SplitterTun" {
                continue;
            }
            let mut addr = v.FirstUnicastAddress;
            let mut ip = String::new();
            while let Some(u) = addr.as_ref() {
                addr = u.Next;
                let sa = u.Address.lpSockaddr;
                if sa.is_null() {
                    continue;
                }
                match (*sa).sa_family {
                    2 => {
                        ip = std::net::Ipv4Addr::from(
                            (*sa.cast::<windows_sys::Win32::Networking::WinSock::SOCKADDR_IN>())
                                .sin_addr
                                .S_un
                                .S_addr
                                .to_ne_bytes(),
                        )
                        .to_string();
                        break;
                    }
                    23 => {
                        let x = std::net::Ipv6Addr::from(
                            (*sa.cast::<windows_sys::Win32::Networking::WinSock::SOCKADDR_IN6>())
                                .sin6_addr
                                .u
                                .Byte,
                        );
                        if !x.is_unicast_link_local() {
                            ip = x.to_string()
                        }
                    }
                    _ => {}
                }
            }
            if ip.is_empty() {
                continue;
            }
            let key = CStr::from_ptr(v.AdapterName.cast())
                .to_string_lossy()
                .into_owned();
            let total = [row.InOctets, row.OutOctets];
            let rate = prev
                .get(&key)
                .map(|old| {
                    std::array::from_fn(|i| {
                        (total[i].saturating_sub(old.total[i]) as f64 / dt) as u64
                    })
                })
                .unwrap_or_default();
            out.insert(
                key,
                Net {
                    name,
                    ip,
                    kind: v.IfType,
                    index: row.InterfaceIndex,
                    rate,
                    total,
                },
            );
        }
        out
    }
}
