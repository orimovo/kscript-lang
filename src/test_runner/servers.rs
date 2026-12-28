//! What a case can put on the run's own `--listen` address: the site of the
//! project, a listener that answers what the test says, or a mail server that
//! keeps what it is sent. Each needs that flag, and all end with the case.
use super::calls;
use crate::{gc::Shared, values::Val};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    process::{Child, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The most that one connection may send, and the most connections kept.
const MOST: usize = 1 << 20;
const KEPT: usize = 100;
/// A connection that says nothing for this long is done.
const IDLE: Duration = Duration::from_millis(200);
/// How long a site has to start listening.
const START: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Running {
    stop: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
    sites: Vec<Child>,
    /// Where each site of `sites` that began to listen does so.
    addresses: Vec<(u32, SocketAddr)>,
    peers: Vec<super::peer::Peer>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends what the case started.
pub(super) fn end() {
    let running = held(&RUNNING).take();
    if let Some(mut running) = running {
        running.stop.store(true, Ordering::Relaxed);
        for thread in running.threads.drain(..) {
            let _ = thread.join();
        }
        for mut site in running.sites.drain(..) {
            // Its guard ends it once the input closes.
            drop(site.stdin.take());
            let _ = site.wait();
        }
    }
    held(&HEARD).clear();
}

fn address() -> Result<SocketAddr, &'static str> {
    calls::listen_address()?
        .parse::<SocketAddr>()
        .ok()
        .filter(|address| address.ip().is_loopback())
        .ok_or("KS_GRANT")
}

/// Starts a listener that answers each connection with the next of `replies`,
/// or with `mail` speaks as a mail server. Gives the address it listens on.
pub(super) fn listen(mail: bool, replies: Vec<String>) -> Result<Val, &'static str> {
    let listener = TcpListener::bind(address()?).map_err(|_| "KS_LISTEN")?;
    let address = listener.local_addr().map_err(|_| "KS_LISTEN")?;
    listener.set_nonblocking(true).map_err(|_| "KS_LISTEN")?;
    let mut running = held(&RUNNING);
    let running = running.get_or_insert_default();
    let stop = running.stop.clone();
    running.threads.push(thread::spawn(move || {
        let mut replies = replies.into_iter();
        while !stop.load(Ordering::Relaxed) {
            let Ok((stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
            let _ = match mail {
                true => mail_session(stream, &stop),
                false => answer(stream, replies.next()),
            };
        }
    }));
    Ok(Val::Str(address.to_string().into()))
}

fn keep(text: String) {
    let mut heard = held(&HEARD);
    if heard.len() < KEPT {
        heard.push(text);
    }
}

fn answer(mut stream: TcpStream, reply: Option<String>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IDLE))?;
    let mut all = Vec::new();
    let mut part = [0; 4096];
    let end = Instant::now() + Duration::from_secs(5);
    while all.len() < MOST && Instant::now() < end {
        match stream.read(&mut part) {
            Ok(0) | Err(_) => break,
            Ok(count) => all.extend_from_slice(&part[..count]),
        }
    }
    keep(String::from_utf8_lossy(&all).into_owned());
    stream.write_all(reply.unwrap_or_default().as_bytes())
}

/// A connection that stops waiting when the case ends or its own time is up,
/// however slowly the other side sends.
struct Watched<'a> {
    stream: TcpStream,
    stop: &'a AtomicBool,
    until: Instant,
}

impl Read for Watched<'_> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Relaxed) || Instant::now() >= self.until {
                return Ok(0);
            }
            match self.stream.read(into) {
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                found => return found,
            }
        }
    }
}

/// Enough of SMTP for a client that uses no encryption: every command is
/// taken, and each message is kept as it was sent.
fn mail_session(stream: TcpStream, stop: &AtomicBool) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(50)))?;
    let mut to = stream.try_clone()?;
    let watched = Watched {
        stream,
        stop,
        until: Instant::now() + Duration::from_secs(10),
    };
    let mut from = BufReader::new(watched).take(MOST as u64);
    to.write_all(b"220 test ESMTP\r\n")?;
    let mut line = String::new();
    let mut envelope = String::new();
    loop {
        line.clear();
        if from.read_line(&mut line)? == 0 {
            break;
        }
        let word = line
            .split([' ', '\r', '\n'])
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        match word.as_str() {
            "DATA" => {
                to.write_all(b"354 go on\r\n")?;
                let mut message = std::mem::take(&mut envelope);
                loop {
                    line.clear();
                    if from.read_line(&mut line)? == 0 || line.trim_end() == "." {
                        break;
                    }
                    message.push_str(line.strip_prefix('.').unwrap_or(&line));
                }
                keep(message);
                to.write_all(b"250 kept\r\n")?;
            }
            "QUIT" => return to.write_all(b"221 bye\r\n"),
            "AUTH" => to.write_all(b"235 welcome\r\n")?,
            "EHLO" => to.write_all(b"250-test\r\n250 AUTH PLAIN\r\n")?,
            "MAIL" | "RCPT" => {
                envelope.push_str(&line);
                to.write_all(b"250 OK\r\n")?;
            }
            _ => to.write_all(b"250 OK\r\n")?,
        }
    }
    Ok(())
}

/// A step of the case's own WebSocket client. It reaches the last site of
/// this case that still runs, and nothing else.
pub(super) fn socket(request: &crate::values::Entries) -> Result<Val, &'static str> {
    let mut held = held(&RUNNING);
    let running = held.as_mut().ok_or("KS_TEST_PROCESS")?;
    let Running {
        sites,
        addresses,
        peers,
        ..
    } = running;
    let site = || {
        // A port that a site left may be another program's now.
        addresses.iter().rev().find_map(|(id, address)| {
            let child = sites.iter_mut().find(|child| child.id() == *id)?;
            matches!(child.try_wait(), Ok(None)).then_some(*address)
        })
    };
    super::peer::call(request, site, peers)
}

/// What the listeners of this case were sent, in order.
pub(super) fn heard() -> Val {
    let heard = held(&HEARD);
    let heard = heard.iter().map(|text| Val::Str(text.as_str().into()));
    Val::List(Shared::new(heard.collect()))
}

/// Starts `kscript serve FILE` on the address of the run, with its rights, and
/// waits until it listens.
pub(super) fn site(file: &str) -> Result<Val, String> {
    let wanted = address()?;
    // Bound and let go: port 0 means any free one, and the test has to be told
    // which. A port that another has would answer in the site's place.
    let address = TcpListener::bind(wanted)
        .and_then(|free| free.local_addr())
        .map_err(|_| "KS_LISTEN")?;
    let mut command = calls::serve_command(file, address)?;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "KS_TEST_PROCESS")?;
    // The guard reads the input of the program first, and it has none.
    let sent = child
        .stdin
        .as_mut()
        .map(|input| input.write_all(&0u64.to_le_bytes()));
    let end = Instant::now() + START;
    let listening = sent.is_some_and(|sent| sent.is_ok())
        && loop {
            if TcpStream::connect(address).is_ok() {
                // A site that could not listen ends at once.
                thread::sleep(Duration::from_millis(100));
                break matches!(child.try_wait(), Ok(None));
            }
            if Instant::now() > end || !matches!(child.try_wait(), Ok(None)) {
                break false;
            }
            thread::sleep(Duration::from_millis(10));
        };
    let mut running = held(&RUNNING);
    let running = running.get_or_insert_default();
    if listening {
        running.addresses.push((child.id(), address));
    }
    running.sites.push(child);
    match listening {
        true => Ok(Val::Str(address.to_string().into())),
        false => Err("KS_TEST_PROCESS".into()),
    }
}
