use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
pub type Limits = std::collections::BTreeMap<String, (u32, u32, u32, String)>;
pub fn limits(s: &crate::Settings, nets: &crate::Nets, rules: &crate::Rules) -> Limits {
    s.profiles[&s.profile]
        .iter()
        .filter_map(|(p, r)| {
            if p == "*" || (r.down == 0 && r.up == 0) {
                return None;
            }
            let n = nets.get(&rules.get(p)?.0)?;
            Some((p.clone(), (n.index, r.down, r.up, n.name.clone())))
        })
        .collect()
}
pub struct Relay {
    stop: Arc<AtomicBool>,
    pub port: u16,
}
impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
struct Pace {
    next: Mutex<Instant>,
    kb: u32,
}
impl Pace {
    fn new(kb: u32) -> Self {
        Self {
            next: Mutex::new(Instant::now()),
            kb,
        }
    }
    fn wait(&self, bytes: usize) {
        if self.kb == 0 {
            return;
        }
        let deadline = {
            let mut n = self.next.lock().unwrap();
            *n = (*n).max(Instant::now())
                + Duration::from_secs_f64(bytes as f64 / (1000. * self.kb as f64));
            *n
        };
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
    }
}
struct Config {
    secret: String,
    indices: Vec<u32>,
    next: AtomicUsize,
    up: Pace,
    down: Pace,
}
impl Relay {
    pub fn start(index: u32, down: u32, up: u32, secret: String) -> io::Result<Self> {
        Self::pool(vec![index], down, up, secret)
    }
    pub fn pool(indices: Vec<u32>, down: u32, up: u32, secret: String) -> io::Result<Self> {
        if indices.is_empty() {
            return Err(io::Error::other("No available network"));
        }
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let end = stop.clone();
        let cfg = Arc::new(Config {
            indices,
            next: AtomicUsize::new(0),
            secret,
            down: Pace::new(down),
            up: Pace::new(up),
        });
        thread::spawn(move || {
            while !end.load(Ordering::Acquire) {
                if let Ok((s, _)) = listener.accept() {
                    let cfg = cfg.clone();
                    if Arc::strong_count(&cfg) < 260 {
                        let _ = thread::Builder::new().spawn(move || {
                            if let Err(e) = serve(s, cfg) {
                                #[cfg(test)]
                                eprintln!("relay: {e}");
                                let _ = e;
                            }
                        });
                    }
                } else {
                    thread::sleep(Duration::from_millis(15));
                }
            }
        });
        Ok(Self { port, stop })
    }
}
fn bytes(s: &mut TcpStream, n: usize) -> io::Result<Vec<u8>> {
    let mut b = vec![0; n];
    s.read_exact(&mut b)?;
    Ok(b)
}
fn field(s: &mut TcpStream) -> io::Result<Vec<u8>> {
    let len = bytes(s, 1)?[0];
    bytes(s, len as usize)
}
// Private SOCKS5 ingress, restricted to authenticated IPv4 TCP from our helper.
fn serve(mut s: TcpStream, cfg: Arc<Config>) -> io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    if bytes(&mut s, 1)? != [5] || !field(&mut s)?.contains(&2) {
        return Ok(());
    }
    s.write_all(&[5, 2])?;
    if bytes(&mut s, 1)? != [1]
        || field(&mut s)? != b"split"
        || field(&mut s)? != cfg.secret.as_bytes()
    {
        return Ok(());
    }
    s.write_all(&[1, 0])?;
    if bytes(&mut s, 4)? != [5, 1, 0, 1] {
        return Ok(());
    }
    let ip: [u8; 4] = bytes(&mut s, 4)?.try_into().unwrap();
    let port = u16::from_be_bytes(bytes(&mut s, 2)?.try_into().unwrap());
    let start = cfg.next.fetch_add(1, Ordering::Relaxed) % cfg.indices.len();
    let server = connect(&cfg.indices, start, |index| {
        crate::windows::dial(index, ip.into(), port)
    })
    .inspect_err(|_| {
        let _ = s.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]);
    })?;
    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;
    s.set_read_timeout(None)?;
    let (a, b, other) = (s.try_clone()?, server.try_clone()?, cfg.clone());
    thread::Builder::new().spawn(move || pump(a, b, &other.up))?;
    pump(server, s, &cfg.down);
    Ok(())
}
fn connect<T>(
    indices: &[u32],
    start: usize,
    mut dial: impl FnMut(u32) -> io::Result<T>,
) -> io::Result<T> {
    let mut last = io::Error::other("No available network");
    for &index in indices[start..].iter().chain(&indices[..start]) {
        match dial(index) {
            Ok(socket) => return Ok(socket),
            Err(e) => last = e,
        }
    }
    Err(last)
}
#[test]
fn retry_selected_links() {
    let mut tried = vec![];
    let x = connect(&[2, 7, 9], 2, |i| {
        tried.push(i);
        if i == 2 {
            Ok(i)
        } else {
            Err(io::ErrorKind::TimedOut.into())
        }
    })
    .unwrap();
    assert_eq!(x, 2);
    assert_eq!(tried, [9, 2]);
}
fn pump(mut from: TcpStream, mut to: TcpStream, rate: &Pace) {
    let mut buf = [0; 16384];
    let n = if rate.kb == 0 {
        buf.len()
    } else {
        (rate.kb as usize * 50).clamp(50, buf.len())
    };
    while let Ok(size) = from.read(&mut buf[..n]) {
        if size == 0 {
            break;
        }
        rate.wait(size);
        if to.write_all(&buf[..size]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Write);
}
#[test]
fn pacing() {
    let now = Instant::now();
    let pace = Pace::new(10);
    pace.wait(500);
    pace.wait(500);
    assert!(now.elapsed() >= Duration::from_millis(98));
}
