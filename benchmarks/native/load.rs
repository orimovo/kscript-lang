// Fresh-connection load client: ADDR PATH CONCURRENCY WARMUP REQUESTS.
// Checks the status line and that every body is the same.
use std::{io::{Read, Write}, net::TcpStream, sync::{atomic::{AtomicUsize, Ordering}, Barrier}, time::{Duration, Instant}};
fn ask(addr: &str, path: &str, want: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut c = TcpStream::connect(addr).map_err(|e| format!("connect {e}"))?;
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(c, "GET {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").map_err(|e| format!("write {e}"))?;
    let mut all = Vec::with_capacity(2048);
    c.read_to_end(&mut all).map_err(|e| format!("read {e}"))?;
    if !all.starts_with(b"HTTP/1.1 200 ") { return Err(format!("status {:?}", String::from_utf8_lossy(&all[..all.len().min(60)]))) }
    let at = all.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no head end")? + 4;
    let body = all.split_off(at);
    if want.is_some_and(|w| w != body) { return Err("body".into()) }
    Ok(body)
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (addr, path) = (a[0].as_str(), a[1].as_str());
    let n = |i: usize| a[i].parse::<usize>().unwrap();
    let (clients, warm, total) = (n(2), n(3), n(4));
    let want = ask(addr, path, None).unwrap();
    for _ in 0..warm { ask(addr, path, Some(&want)).unwrap(); }
    let (left, gate) = (AtomicUsize::new(total), Barrier::new(clients));
    let cpu0 = cpu();
    let t0 = Instant::now();
    let mut times = vec![]; let mut errors = vec![];
    std::thread::scope(|s| {
        let all: Vec<_> = (0..clients).map(|_| s.spawn(|| {
            let (mut t, mut e) = (vec![], vec![]);
            gate.wait();
            while left.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_sub(1)).is_ok() {
                let at = Instant::now();
                match ask(addr, path, Some(&want)) { Ok(_) => t.push(at.elapsed().as_nanos() as u64), Err(m) => e.push(m) }
            }
            (t, e)
        })).collect();
        for h in all { let (t, e) = h.join().unwrap(); times.extend(t); errors.extend(e); }
    });
    let wall = t0.elapsed().as_secs_f64();
    let used = [cpu()[0] - cpu0[0], cpu()[1] - cpu0[1], cpu()[2] - cpu0[2]];
    times.sort_unstable();
    let p = |q: f64| times[((times.len() as f64 * q) as usize).min(times.len() - 1)] as f64 / 1e3;
    println!("{{\"clients\":{clients},\"ok\":{},\"errors\":{},\"firstError\":{:?},\"rps\":{:.1},\"p50Us\":{:.1},\"p95Us\":{:.1},\"p99Us\":{:.1},\"serverCpuUs\":{:.3},\"userTicks\":{},\"sysTicks\":{}}}",
        times.len(), errors.len(), errors.first().cloned().unwrap_or_default(), times.len() as f64 / wall, p(0.5), p(0.95), p(0.99), used[0] as f64 / total as f64 / 1e3, used[1], used[2]);
}
// Server CPU for all its threads: scheduler nanoseconds, then user and system ticks.
fn cpu() -> [u64; 3] {
    let Ok(pid) = std::env::var("SERVER_PID") else { return [0; 3] };
    let ns = std::fs::read_dir(format!("/proc/{pid}/task")).unwrap().filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("schedstat")).ok()?.split(' ').next()?.parse::<u64>().ok()).sum();
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let f: Vec<&str> = stat.rsplit(") ").next().unwrap().split(' ').collect();
    [ns, f[11].parse().unwrap(), f[12].parse().unwrap()]
}
