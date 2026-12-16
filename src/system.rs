// Shared by the VM and generated programs. As with the copy prototype, roots
// must be trusted and stationary. Path checks cannot prevent concurrent swaps.
use crate::values::{MAX_BYTES, Val};
use std::{
    cell::RefCell,
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

const FRAME: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
const DENIED: &str = "KS_GRANT";
const LIMIT: &str = "KS_VALUE_LIMIT";
type Checked<T> = Result<T, &'static str>;

#[derive(Default)]
struct Host {
    connect: Option<std::net::SocketAddr>,
    exec: Option<PathBuf>,
    provider: Option<PathBuf>,
    service: crate::service::Service,
    read: Option<PathBuf>,
    write: Option<PathBuf>,
    listen: Option<SocketAddrV4>,
    listener: Option<Arc<OnceLock<Checked<TcpListener>>>>,
    serve: bool,
    workers: Option<usize>,
    stream: Option<Connection>,
    deadline: Option<Instant>,
}

struct Connection {
    socket: TcpStream,
    // The first read can include part or all of the next frame.
    remainder: Option<Vec<u8>>,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
}

// Both backends poll this between instructions in a request handler.
pub fn check_deadline() -> Checked<()> {
    HOST.with_borrow(|host| host.deadline.map_or(Ok(()), check))
}

pub(crate) fn deadline_active() -> bool {
    HOST.with_borrow(|host| host.deadline.is_some())
}

pub fn parallel() -> bool {
    HOST.with_borrow(|host| host.workers.unwrap_or(1) > 1)
}

// The calling thread counts towards the worker budget. Each extra thread
// builds its own interpreter once. Only the listener crosses request boundaries.
pub fn run<T, E, F: Fn() -> Result<T, E>>(
    execute: impl Fn() -> Result<T, E>,
    make_worker: impl Fn() -> F + Sync,
    error_code: fn(&E) -> &str,
) -> Result<T, E> {
    if !parallel() {
        return worker(execute, error_code);
    }
    std::thread::scope(|scope| {
        let make_worker = &make_worker;
        let workers = HOST.with_borrow_mut(|host| {
            host.listener = Some(Arc::default());
            host.workers.unwrap()
        });
        for _ in 1..workers {
            let host = HOST.with_borrow(|host| Host {
                connect: host.connect,
                exec: host.exec.clone(),
                provider: host.provider.clone(),
                read: host.read.clone(),
                write: host.write.clone(),
                listen: host.listen,
                listener: host.listener.clone(),
                serve: true,
                workers: host.workers,
                ..Host::default()
            });
            // A host with a lower thread quota can still serve requests with
            // the workers already running. Never spawn a thread per client.
            if std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    HOST.set(host);
                    let _ = worker(make_worker(), error_code);
                })
                .is_err()
            {
                let _ = writeln!(io::stderr(), "Worker unavailable: KS_RESOURCE_LIMIT");
                break;
            }
        }
        worker(execute, error_code)
    })
}

// Reuse code and the listener, never a failed execution's state or budget.
// Only accepting a connection arms a retry. Startup and bind errors still
// reach the caller and a script without a receive cannot spin.
fn worker<T, E>(
    mut execute: impl FnMut() -> Result<T, E>,
    error_code: impl Fn(&E) -> &str,
) -> Result<T, E> {
    loop {
        let result = execute();
        let handled = HOST.with_borrow_mut(|host| {
            if !host.serve || host.deadline.take().is_none() {
                return false;
            }
            host.stream = None;
            true
        });
        if !handled {
            return result;
        }
        if let Err(error) = result {
            let _ = writeln!(io::stderr(), "Request failed: {}", error_code(&error));
        }
    }
}

// A failed configuration must revoke all rights and close any old sockets.
pub fn configure(flags: &[String]) -> Result<(), String> {
    HOST.set(Host::default());
    let mut host = Host::default();
    let mut args = flags.iter();
    while let Some(flag) = args.next() {
        if flag == "--serve" && !host.serve {
            host.serve = true;
            continue;
        }
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or(DENIED)?;
        match flag.as_str() {
            "--workers" if host.workers.is_none() => {
                host.workers = Some(
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=32).contains(n) && n.to_string() == *value)
                        .ok_or(DENIED)?,
                );
            }
            "--connect" if host.connect.is_none() => {
                host.connect = Some(crate::connect::grant(value)?)
            }
            "--service" if host.provider.is_none() => {
                host.provider = Some(crate::process::grant(value)?)
            }
            "--exec" if host.exec.is_none() => host.exec = Some(crate::process::grant(value)?),
            "--read" if host.read.is_none() => host.read = Some(root(value)?),
            "--write" if host.write.is_none() => host.write = Some(root(value)?),
            "--listen" | "--listen-public" if host.listen.is_none() => {
                let addr = value.parse::<SocketAddrV4>().map_err(|_| DENIED)?;
                let ip = *addr.ip();
                if (flag == "--listen" && ip != Ipv4Addr::LOCALHOST)
                    || ip.is_unspecified()
                    || ip.is_multicast()
                    || ip.is_broadcast()
                {
                    return Err(DENIED.into());
                }
                host.listen = Some(addr);
            }
            _ => return Err(DENIED.into()),
        }
    }
    if (host.serve && host.listen.is_none()) || (host.workers.is_some() && !host.serve) {
        return Err(DENIED.into());
    }
    HOST.set(host);
    Ok(())
}

pub fn call(name: &str, stack: &mut Vec<Val>) -> Result<Val, String> {
    let count = match name {
        "hostService" | "hostProcess" | "hostRead" | "hostReceive" | "hostReceiveBytes"
        | "hostByteLength" | "hostSend" => 1,
        "hostExchange" | "hostWrite" => 2,
        _ => return Err(DENIED.into()),
    };
    let start = stack.len().checked_sub(count).ok_or("KS_STACK")?;
    let args = stack.drain(start..);
    // Before the first receive, all workers must follow the same startup path.
    // In particular do not duplicate an effect for every idle worker.
    if parallel() && !deadline_active() && !matches!(name, "hostReceive" | "hostByteLength") {
        return Err(DENIED.into());
    }
    let deadline = HOST
        .with_borrow(|host| host.deadline)
        .unwrap_or_else(|| Instant::now() + TIMEOUT);
    HOST.with_borrow_mut(|host| match (name, args.as_slice()) {
        ("hostExchange", [Val::Str(data), Val::Str(delimiter)]) => {
            crate::connect::exchange(host.connect.ok_or(DENIED)?, data, delimiter, deadline)
        }
        ("hostService", [args]) => {
            host.service
                .call(host.provider.as_deref().ok_or(DENIED)?, args, deadline)
        }
        ("hostProcess", [args]) => {
            crate::process::run(host.exec.as_deref().ok_or(DENIED)?, args, deadline)
        }
        ("hostRead", [Val::Str(file)]) => {
            let path = resolve(&host.read, file, deadline)?;
            let meta = metadata(&path)?;
            if !meta.is_file() {
                return Err(DENIED);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.nlink() != 1 {
                    return Err(DENIED);
                }
            }
            if meta.len() > MAX_BYTES as u64 {
                return Err(LIMIT);
            }
            let file = fs::File::open(path).map_err(|_| "KS_IO")?;
            read_text(file, None, deadline).map(|(text, _)| text)
        }
        ("hostWrite", [Val::Str(file), Val::Str(text)]) => {
            let path = resolve(&host.write, file, deadline)?;
            let bytes = payload(text)?;
            let file = fs::File::create_new(&path).map_err(|e| match e.kind() {
                io::ErrorKind::AlreadyExists => "KS_EXISTS",
                _ => "KS_IO",
            })?;
            if let Err(code) = send(file, bytes, deadline) {
                fs::remove_file(path).map_err(|_| "KS_CLEANUP")?;
                return Err(code);
            }
            Ok(Val::Bool(true))
        }
        ("hostReceive", [Val::Str(delimiter)]) => host.receive(delimiter, deadline),
        ("hostReceiveBytes", [Val::Int(size)]) => host.receive_bytes(*size, deadline),
        ("hostByteLength", [Val::Str(text)]) => Ok(Val::Int(text.len() as i64)),
        ("hostSend", [Val::Str(text)]) => {
            host.listen.ok_or(DENIED)?;
            let stream = host.stream.take().ok_or("KS_STREAM")?;
            let bytes = payload(text)?;
            // Every reply closes this connection. Linux can join the tail
            // of a single-frame reply and the FIN in one TCP segment. Larger
            // responses keep the original streaming and back-pressure path.
            #[cfg(all(target_os = "linux", feature = "host"))]
            let corked = bytes.len() <= FRAME
                && socket2::SockRef::from(&stream.socket)
                    .set_tcp_cork(true)
                    .is_ok();
            send(TimedSocket(&stream.socket, deadline), bytes, deadline)?;
            #[cfg(all(target_os = "linux", feature = "host"))]
            if corked {
                // A plain close with unread input can reset the connection
                // before the queued bytes leave. Flush with a write shutdown.
                stream
                    .socket
                    .shutdown(std::net::Shutdown::Write)
                    .map_err(|_| "KS_IO")?;
                check(deadline)?;
            }
            #[cfg(not(target_os = "linux"))]
            finish_reply(&stream.socket, deadline)?;
            Ok(Val::Bool(true))
        }
        _ => Err("KS_TYPE"),
    })
    .map_err(String::from)
}

pub(crate) fn metadata(path: &Path) -> Checked<fs::Metadata> {
    let meta = path.symlink_metadata().map_err(|_| DENIED)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(DENIED);
        }
    }
    if meta.is_symlink() {
        return Err(DENIED);
    }
    Ok(meta)
}

pub(crate) fn root(value: &str) -> Checked<PathBuf> {
    let path = std::path::absolute(value).map_err(|_| DENIED)?;
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(DENIED);
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
            return Err(DENIED);
        }
    }
    // Inspect ancestors before resolving the root, including links hidden by
    // a trailing separator or an otherwise ordinary directory below a link.
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if !metadata(part)?.is_dir() {
            return Err(DENIED);
        }
    }
    path.canonicalize().map_err(|_| DENIED)
}

fn resolve(root: &Option<PathBuf>, name: &str, deadline: Instant) -> Checked<PathBuf> {
    let mut path = root.as_ref().ok_or(DENIED)?.clone();
    if name.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        check(deadline)?;
        // Use one relative path grammar across platforms. Exclude Windows
        // drive names, alternate streams, device files and dot/space aliases.
        if part.is_empty() || part.ends_with(['.', ' ']) || part.contains(['\\', ':', '\0']) {
            return Err(DENIED);
        }
        let base = part
            .split('.')
            .next()
            .unwrap()
            .trim_end()
            .to_ascii_uppercase();
        if matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix)
                .is_some_and(|n| "0123456789¹²³".contains(n) && n.chars().count() == 1)
        }) {
            return Err(DENIED);
        }
        path.push(part);
        if parts.peek().is_some() && !metadata(&path)?.is_dir() {
            return Err(DENIED);
        }
    }
    Ok(path)
}

impl Host {
    fn listener(&mut self) -> Checked<&TcpListener> {
        let addr = self.listen.ok_or(DENIED)?;
        let serve = self.serve;
        self.listener
            .get_or_insert_with(Arc::default)
            .get_or_init(|| {
                let listener = TcpListener::bind(addr).map_err(|_| "KS_IO")?;
                listener.set_nonblocking(!serve).map_err(|_| "KS_IO")?;
                eprintln!("LISTENING {}", listener.local_addr().map_err(|_| "KS_IO")?);
                Ok(listener)
            })
            .as_ref()
            .map_err(|e| *e)
    }

    fn receive(&mut self, delimiter: &str, deadline: Instant) -> Checked<Val> {
        let addr = self.listen.ok_or(DENIED)?;
        if self.stream.is_some() || self.deadline.is_some() || delimiter.is_empty() {
            return Err("KS_STREAM");
        }
        if delimiter.len() > FRAME {
            return Err(LIMIT);
        }
        let serve = self.serve;
        let listener = self.listener()?;
        // Idle services sleep in accept. Do not charge idle time to a client.
        let (stream, peer) = if serve {
            loop {
                match listener.accept() {
                    Ok(connection) => break connection,
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::Interrupted
                                | io::ErrorKind::ConnectionAborted
                                | io::ErrorKind::ConnectionReset
                        ) =>
                    {
                        continue;
                    }
                    Err(_) => return Err("KS_IO"),
                }
            }
        } else {
            retry(deadline, || listener.accept())?
        };
        let deadline = if serve {
            let until = Instant::now() + TIMEOUT;
            self.deadline = Some(until);
            until
        } else {
            deadline
        };
        if addr.ip().is_loopback() && !peer.ip().is_loopback() {
            return Err(DENIED);
        }
        // The persistent listener already accepts blocking sockets. A
        // one-shot listener can pass on nonblocking mode on some systems.
        if !serve {
            stream.set_nonblocking(false).map_err(|_| "KS_IO")?;
        }
        let (value, remainder) = read_text(
            TimedSocket(&stream, deadline),
            Some(delimiter.as_bytes()),
            deadline,
        )?;
        self.stream = Some(Connection {
            socket: stream,
            remainder: Some(remainder),
        });
        Ok(value)
    }

    fn receive_bytes(&mut self, size: i64, deadline: Instant) -> Checked<Val> {
        self.listen.ok_or(DENIED)?;
        let stream = self.stream.as_mut().ok_or("KS_STREAM")?;
        let pending = stream.remainder.take().ok_or("KS_STREAM")?;
        let size = usize::try_from(size).map_err(|_| LIMIT)?;
        if size > MAX_BYTES {
            return Err(LIMIT);
        }
        let mut input = pending
            .as_slice()
            .chain(TimedSocket(&stream.socket, deadline));
        let mut bytes = vec![0; size];
        let mut offset = 0;
        while offset < size {
            let n = retry(deadline, || input.read(&mut bytes[offset..]))?;
            if n == 0 {
                return Ok(Val::Null);
            }
            offset += n;
        }
        // Leave a reply socket for a protocol error on malformed text.
        Ok(String::from_utf8(bytes).map_or(Val::Null, |text| Val::Str(text.into())))
    }
}

fn check(deadline: Instant) -> Checked<()> {
    if Instant::now() >= deadline {
        return Err("KS_TIMEOUT");
    }
    Ok(())
}

// Let the kernel wake us when bytes arrive. Recompute the remaining time
// before every partial transfer so slow peers cannot renew a request budget.
struct TimedSocket<'a>(&'a TcpStream, Instant);

impl TimedSocket<'_> {
    fn remaining(&self) -> io::Result<Duration> {
        self.1
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .ok_or(io::ErrorKind::TimedOut.into())
    }
}

impl Read for TimedSocket<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.set_read_timeout(Some(self.remaining()?))?;
        self.0.read(buf)
    }
}

impl Write for TimedSocket<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(Some(self.remaining()?))?;
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

// Keep one deadline across partial transfers. File calls are synchronous
// and can only be checked between OS operations.
fn retry<T>(deadline: Instant, mut op: impl FnMut() -> io::Result<T>) -> Checked<T> {
    loop {
        check(deadline)?;
        match op() {
            Ok(value) => {
                check(deadline)?;
                return Ok(value);
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                // One-shot accept and half-closed outbound sockets poll here.
                // Some platforms also report timeouts as WouldBlock.
                check(deadline)?;
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("KS_IO"),
        }
    }
}

pub(crate) fn read_text(
    mut input: impl Read,
    delimiter: Option<&[u8]>,
    deadline: Instant,
) -> Checked<(Val, Vec<u8>)> {
    let limit = if delimiter.is_some() {
        FRAME
    } else {
        MAX_BYTES + 1
    };
    let mut bytes = Vec::new();
    let mut remainder = Vec::new();
    let mut buf = [0; 8192];
    loop {
        let old = bytes.len();
        let size = buf.len().min(limit - old);
        let count = retry(deadline, || input.read(&mut buf[..size]))?;
        if count == 0 {
            if delimiter.is_some() {
                return Err("KS_STREAM");
            }
            break;
        }
        bytes.extend_from_slice(&buf[..count]);
        // Include delimiters split across reads without rescanning the prefix.
        if let Some(end) = delimiter {
            let start = old.saturating_sub(end.len() - 1);
            if let Some(i) = bytes[start..].windows(end.len()).position(|s| s == end) {
                remainder = bytes.split_off(start + i + end.len());
                break;
            }
        }
        if bytes.len() == limit {
            return Err(LIMIT);
        }
    }
    let text = String::from_utf8(bytes).map_err(|_| "KS_UTF8")?;
    Ok((Val::Str(text.into()), remainder))
}

// A close with unread input can reset the connection on macOS and discard
// a queued reply. Half-close first, then discard only bytes already available.
// Never wait for a peer to close or let a sender occupy a worker indefinitely.
#[cfg(any(not(target_os = "linux"), test))]
fn finish_reply(mut stream: &TcpStream, deadline: Instant) -> Checked<()> {
    stream
        .shutdown(std::net::Shutdown::Write)
        .map_err(|_| "KS_IO")?;
    stream.set_nonblocking(true).map_err(|_| "KS_IO")?;
    let mut scratch = [0u8; 4096];
    for _ in 0..FRAME / scratch.len() {
        check(deadline)?;
        match stream.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    check(deadline)
}

fn payload(text: &str) -> Checked<&[u8]> {
    if text.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    Ok(text.as_bytes())
}

pub(crate) fn send(mut output: impl Write, mut bytes: &[u8], deadline: Instant) -> Checked<()> {
    while !bytes.is_empty() {
        let count = retry(deadline, || output.write(&bytes[..bytes.len().min(FRAME)]))?;
        if count == 0 {
            return Err("KS_IO");
        }
        bytes = &bytes[count..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Val {
        Val::Str(value.into())
    }

    fn invoke(name: &str, args: &[&str]) -> Result<Val, String> {
        let mut stack = vec![Val::Null];
        stack.extend(args.iter().map(|s| text(s)));
        let result = call(name, &mut stack);
        assert_eq!(stack, [Val::Null]);
        result
    }

    fn flags(args: &[&str]) -> Result<(), String> {
        configure(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn failed_configuration_revokes_all_grants() {
        for invalid in [
            &["--read"][..],
            &["--write", ""],
            &["--read", "--write"],
            &["--other", "."],
            &["--read", ".", "--read", "."],
            &["--write", ".", "--write", "."],
            &["--listen", "127.0.0.1:0", "--listen", "127.0.0.1:1"],
            &["--listen", "localhost:0"],
            &["--listen", "[::1]:80"],
            &["--listen", "0.0.0.0:0"],
            &["--listen", "127.0.0.2:1"],
            &["--listen", "127.0.0.1:65536"],
            &["--serve"],
            &["--serve", "--listen", "127.0.0.1:0", "--serve"],
            &["--workers", "2", "--listen", "127.0.0.1:0"],
            &["--workers", "2", "--serve"],
            &["--serve", "--listen", "127.0.0.1:0", "--workers", "0"],
            &["--serve", "--listen", "127.0.0.1:0", "--workers", "33"],
            &["--serve", "--listen", "127.0.0.1:0", "--workers", "+4"],
            &["--serve", "--listen", "127.0.0.1:0", "--workers", "01"],
            &[
                "--serve",
                "--listen",
                "127.0.0.1:0",
                "--workers",
                "1",
                "--workers",
                "2",
            ],
            &["--listen-public", "0.0.0.0:80"],
            &["--listen-public", "224.0.0.1:80"],
            &["--listen-public", "255.255.255.255:80"],
            &["--listen-public", "127.0.0.1:0", "--listen", "127.0.0.1:0"],
        ] {
            flags(&["--read", ".", "--write", ".", "--listen", "127.0.0.1:0"]).unwrap();
            assert_eq!(flags(invalid), Err(DENIED.into()), "{invalid:?}");
            HOST.with_borrow(|h| {
                assert!(h.read.is_none() && h.write.is_none() && h.listen.is_none())
            });
        }
        assert_eq!(invoke("hostRead", &["Cargo.toml"]), Err(DENIED.into()));
        assert_eq!(invoke("hostReceive", &["\n"]), Err(DENIED.into()));
        assert_eq!(invoke("hostSend", &["x"]), Err(DENIED.into()));
        assert_eq!(
            call("hostRead", &mut vec![Val::Null]),
            Err("KS_TYPE".into())
        );
        assert_eq!(call("hostWrite", &mut vec![]), Err("KS_STACK".into()));
    }

    #[test]
    fn startup_failure_returns_once_per_worker_without_retrying() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = AtomicUsize::new(0);
        flags(&["--serve", "--listen", "127.0.0.1:0", "--workers", "3"]).unwrap();
        let execute = || {
            calls.fetch_add(1, Ordering::Relaxed);
            assert!(parallel() && !deadline_active());
            HOST.with_borrow(|host| {
                assert!(host.serve && host.stream.is_none());
                assert!(host.listener.as_ref().unwrap().get().is_none());
                assert!(host.read.is_none() && host.write.is_none());
                assert!(host.exec.is_none() && host.connect.is_none());
            });
            Err::<(), _>("KS_ASSERT")
        };
        assert_eq!(run(execute, || execute, |code| code), Err("KS_ASSERT"));
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        configure(&[]).unwrap();
    }

    #[test]
    fn parallel_services_cannot_duplicate_effects_before_receive() {
        let dir = Temp::new();
        let root = dir.0.to_str().unwrap();
        for workers in ["2", "32"] {
            flags(&[
                "--listen",
                "127.0.0.1:0",
                "--serve",
                "--workers",
                workers,
                "--write",
                root,
                "--read",
                root,
            ])
            .unwrap();
            assert!(parallel());
            assert_eq!(invoke("hostWrite", &["first", "x"]), Err(DENIED.into()));
            assert_eq!(invoke("hostRead", &["first"]), Err(DENIED.into()));
            assert!(!dir.0.join("first").exists());
        }
        flags(&[
            "--serve",
            "--workers",
            "1",
            "--listen",
            "127.0.0.1:0",
            "--write",
            root,
        ])
        .unwrap();
        assert!(!parallel());
        assert_eq!(invoke("hostWrite", &["first", "x"]), Ok(Val::Bool(true)));
    }

    #[test]
    fn public_listener_requires_a_separate_exact_grant() {
        let address = "192.0.2.7:8080";
        assert_eq!(flags(&["--listen", address]), Err(DENIED.into()));
        flags(&["--serve", "--listen-public", address]).unwrap();
        HOST.with_borrow(|host| {
            assert!(host.serve && host.listener.is_none());
            assert_eq!(host.listen, Some(address.parse().unwrap()));
        });
        assert_eq!(invoke("hostRead", &["Cargo.toml"]), Err(DENIED.into()));
        assert_eq!(invoke("hostWrite", &["new", "x"]), Err(DENIED.into()));
        configure(&[]).unwrap();
    }

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
                "ksystem-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::create_dir(&root).unwrap();
            fs::create_dir(root.join("sub")).unwrap();
            let value = root.to_str().unwrap();
            flags(&["--read", value, "--write", value]).unwrap();
            Self(root)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            configure(&[]).unwrap();
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn create_once_and_read_bounded_utf8() {
        let dir = Temp::new();
        let full = "é".repeat(MAX_BYTES / 2);
        assert_eq!(
            invoke("hostWrite", &["sub/file", &full]),
            Ok(Val::Bool(true))
        );
        assert_eq!(
            invoke("hostWrite", &["sub/file", ""]),
            Err("KS_EXISTS".into())
        );
        assert_eq!(invoke("hostRead", &["sub/file"]), Ok(text(&full)));
        let large = format!("{full}x");
        assert_eq!(invoke("hostWrite", &["large", &large]), Err(LIMIT.into()));
        assert!(!dir.0.join("large").exists());
        fs::write(dir.0.join("large"), large).unwrap();
        assert_eq!(invoke("hostRead", &["large"]), Err(LIMIT.into()));
        fs::write(dir.0.join("invalid"), [255]).unwrap();
        assert_eq!(invoke("hostRead", &["invalid"]), Err("KS_UTF8".into()));
        assert_eq!(invoke("hostRead", &["sub"]), Err(DENIED.into()));
        std::thread::spawn(|| {
            assert_eq!(invoke("hostRead", &["sub/file"]), Err(DENIED.into()));
        })
        .join()
        .unwrap();
        flags(&["--read", dir.0.to_str().unwrap()]).unwrap();
        assert_eq!(invoke("hostWrite", &["denied", "x"]), Err(DENIED.into()));
        assert!(!dir.0.join("denied").exists());
        flags(&["--write", dir.0.to_str().unwrap()]).unwrap();
        assert_eq!(invoke("hostRead", &["sub/file"]), Err(DENIED.into()));
    }

    #[test]
    fn reject_escapes_and_device_paths() {
        let _dir = Temp::new();
        for name in [
            "",
            ".",
            "..",
            "sub/../out",
            "sub/./out",
            "sub//out",
            "sub/",
            "/root",
            r"..\outside",
            r"\\server\file",
            "C:/out",
            "file:stream",
            "file\0x",
            ".. /out",
            "nul.txt",
            "COM1",
            "LPT³.xyz",
            "conout$",
            "AUX .txt",
        ] {
            assert_eq!(invoke("hostRead", &[name]), Err(DENIED.into()), "{name:?}");
            assert_eq!(
                invoke("hostWrite", &[name, "x"]),
                Err(DENIED.into()),
                "{name:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuse_symlinks_hardlinks_and_special_files() {
        use std::os::unix::fs::symlink;
        let dir = Temp::new();
        let sub = dir.0.join("sub");
        let grant = sub.to_str().unwrap();
        fs::write(dir.0.join("outside"), "x").unwrap();
        symlink("..", sub.join("alias")).unwrap();
        symlink("../outside", sub.join("link")).unwrap();
        symlink("../new", sub.join("dangling")).unwrap();
        fs::hard_link(dir.0.join("outside"), sub.join("hard")).unwrap();
        flags(&["--read", grant, "--write", grant]).unwrap();
        for file in ["alias/outside", "link", "hard", "dangling"] {
            assert_eq!(invoke("hostRead", &[file]), Err(DENIED.into()));
            assert!(invoke("hostWrite", &[file, "x"]).is_err());
        }
        assert_eq!(invoke("hostWrite", &["alias/new", "x"]), Err(DENIED.into()));
        assert!(!dir.0.join("new").exists());
        assert_eq!(fs::read(dir.0.join("outside")).unwrap(), b"x");
        for name in ["alias", "alias/sub"] {
            assert_eq!(
                flags(&["--read", sub.join(name).to_str().unwrap()]),
                Err(DENIED.into())
            );
        }
        flags(&["--read", "/dev"]).unwrap();
        assert_eq!(invoke("hostRead", &["null"]), Err(DENIED.into()));
    }

    #[test]
    fn frame_includes_split_delimiter_and_respects_byte_limit() {
        let deadline = Instant::now() + TIMEOUT;
        let read = |bytes: &[u8]| read_text(bytes, Some(b"\r\n"), deadline).map(|(text, _)| text);
        let split = format!("{}\r\n", "a".repeat(8191));
        assert_eq!(
            read_text(format!("{split}tail").as_bytes(), Some(b"\r\n"), deadline),
            Ok((text(&split), b"tail".to_vec()))
        );
        let full = format!("{}\r\n", "a".repeat(FRAME - 2));
        assert_eq!(read(full.as_bytes()), Ok(text(&full)));
        assert_eq!(read(format!("a{full}").as_bytes()), Err(LIMIT));
        assert_eq!(read(b"unterminated"), Err("KS_STREAM"));
        assert_eq!(read(b"\xff\r\n"), Err("KS_UTF8"));
        assert_eq!(read(b"ok\r\n\xff"), Ok(text("ok\r\n")));
        assert_eq!(send(io::sink(), b"x", Instant::now()), Err("KS_TIMEOUT"));
    }

    fn listen() -> std::net::SocketAddr {
        flags(&["--listen", "127.0.0.1:0"]).unwrap();
        HOST.with_borrow_mut(|h| h.listener().unwrap().local_addr().unwrap())
    }

    #[test]
    fn one_reply_per_connection_and_one_listener() {
        let addr = listen();
        assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);
        assert_ne!(addr.port(), 0);
        assert_eq!(invoke("hostReceive", &[""]), Err("KS_STREAM".into()));
        assert_eq!(
            invoke("hostReceive", &[&"x".repeat(FRAME + 1)]),
            Err(LIMIT.into())
        );
        assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
        for request in ["one\n", "two\n"] {
            let mut client = TcpStream::connect(addr).unwrap();
            client.set_read_timeout(Some(TIMEOUT)).unwrap();
            client.write_all(request.as_bytes()).unwrap();
            assert_eq!(invoke("hostReceive", &["\n"]), Ok(text(request)));
            assert_eq!(invoke("hostReceive", &["\n"]), Err("KS_STREAM".into()));
            assert_eq!(invoke("hostSend", &["é"]), Ok(Val::Bool(true)));
            assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
            let mut received = String::new();
            client.read_to_string(&mut received).unwrap();
            assert_eq!(received, "é");
        }
        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(b"x").unwrap();
        assert_eq!(invoke("hostReceive", &["x"]), Ok(text("x")));
        assert_eq!(
            invoke("hostSend", &[&"x".repeat(MAX_BYTES + 1)]),
            Err(LIMIT.into())
        );
        assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
    }

    #[test]
    fn finishing_a_reply_does_not_wait_for_the_peer_to_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        server.set_read_timeout(Some(TIMEOUT)).unwrap();
        client.write_all(b"extra").unwrap();
        server.write_all(b"ok").unwrap();
        finish_reply(&server, Instant::now() + TIMEOUT).unwrap();
        let mut reply = Vec::new();
        client.read_to_end(&mut reply).unwrap();
        assert_eq!(reply, b"ok");
    }

    #[test]
    fn replies_flush_even_with_unread_input_and_preserve_frame_boundaries() {
        let addr = listen();
        for size in [128, FRAME, FRAME + 1] {
            let mut client = TcpStream::connect(addr).unwrap();
            client.set_read_timeout(Some(TIMEOUT)).unwrap();
            client.write_all(b"head\n").unwrap();
            assert_eq!(invoke("hostReceive", &["\n"]), Ok(text("head\n")));
            // The server deliberately ignores trailing data after its frame.
            client.write_all(b"ignored").unwrap();
            let reply = "x".repeat(size);
            // A reply may exceed the peer's socket buffer.
            let reader = std::thread::spawn(move || {
                let mut data = vec![0; size];
                client.read_exact(&mut data).unwrap();
                data
            });
            assert_eq!(invoke("hostSend", &[&reply]), Ok(Val::Bool(true)));
            assert_eq!(reader.join().unwrap(), reply.as_bytes());
            assert_eq!(invoke("hostSend", &["again"]), Err("KS_STREAM".into()));
        }
    }

    #[test]
    fn rejected_frames_do_not_leave_a_reply_socket() {
        let addr = listen();
        for (request, code) in [
            (vec![b'x'; FRAME], LIMIT),
            (vec![0xff, b'\n'], "KS_UTF8"),
            (b"incomplete".to_vec(), "KS_STREAM"),
        ] {
            let mut client = TcpStream::connect(addr).unwrap();
            client.set_write_timeout(Some(TIMEOUT)).unwrap();
            let writer = std::thread::spawn(move || client.write_all(&request));
            assert_eq!(invoke("hostReceive", &["\n"]), Err(code.into()));
            writer.join().unwrap().unwrap();
            assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
        }
    }

    #[test]
    fn delayed_body_keeps_the_original_deadline() {
        let addr = listen();
        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(b"head\nA").unwrap();
        assert_eq!(invoke("hostReceive", &["\n"]), Ok(text("head\n")));
        let deadline = Instant::now() + Duration::from_millis(40);
        let result = HOST.with_borrow_mut(|host| host.receive_bytes(2, deadline));
        assert_eq!(result, Err("KS_TIMEOUT"));
        assert!(Instant::now() >= deadline);
        assert_eq!(invoke("hostReceive", &["\n"]), Err("KS_STREAM".into()));
        configure(&[]).unwrap();
    }

    #[test]
    fn deadline_bounds_accept_and_incomplete_frames() {
        let addr = listen();
        let timeout = || {
            HOST.with_borrow_mut(|h| h.receive("\n", Instant::now() + Duration::from_millis(20)))
        };
        assert_eq!(timeout(), Err("KS_TIMEOUT"));
        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(b"partial").unwrap();
        assert_eq!(timeout(), Err("KS_TIMEOUT"));
        assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
        configure(&[]).unwrap();
        HOST.with_borrow(|h| assert!(h.listener.is_none() && h.stream.is_none()));
    }
}
