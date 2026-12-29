// Server WebSocket sockets (plan step 22). The host owns each upgraded
// connection. No worker waits on an idle socket: a reader thread frames the
// input and queues events, and a worker runs the entry once per event.
//
// Everything here is untrusted input handled as data: headers are checked
// before an upgrade, frames before a message, and every buffer is bounded.
use crate::{gc::Shared, values::Val};
use std::{
    cell::Cell,
    collections::{BTreeMap, VecDeque},
    hash::{BuildHasher, RandomState},
    io::{self, Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

type Checked<T> = Result<T, &'static str>;
const LIMIT: &str = "KS_VALUE_LIMIT";
const ARGUMENT: &str = "KS_ARGUMENT";

/// Open sockets in one host.
pub const MAX_SOCKETS: usize = 256;
/// The ceiling an app may set for one message.
pub const MAX_MESSAGE: usize = 1 << 20;
/// The size used when the app sets none.
pub const DEFAULT_MESSAGE: usize = 64 * 1024;
// Messages waiting for a worker, per socket. Beyond it the host stops reading
// that socket, so TCP flow control pushes back on the peer.
const MAX_PENDING: usize = 8;
// Unsent bytes per socket.
const MAX_OUT: usize = 2 << 20;
// What the host keeps for its clients in each direction, whatever the memory
// budget. A small budget lowers it (`share`).
const MAX_KEPT: usize = 32 << 20;
// A peer that does not read for this long loses its socket.
#[cfg(not(test))]
const SLOW_READER: Duration = Duration::from_secs(10);
#[cfg(test)]
const SLOW_READER: Duration = Duration::from_millis(300);
// The wait for a peer's close frame after ours.
#[cfg(not(test))]
const CLOSE_WAIT: Duration = Duration::from_secs(2);
#[cfg(test)]
const CLOSE_WAIT: Duration = Duration::from_millis(300);
// All that closing may take, however the client reads what is left.
const CLOSE_LIMIT: Duration = Duration::from_secs(30);
// The payload a control frame may have, whatever the message limit.
const MAX_CONTROL: usize = 125;
// A frame that starts and does not finish.
#[cfg(not(test))]
const STALLED: Duration = Duration::from_secs(30);
#[cfg(test)]
const STALLED: Duration = Duration::from_millis(300);
// Strict defaults. The operator may change them with `--socket-idle`,
// `--socket-head` and `--socket-per-ip`, and an app may only shorten the idle
// timeout for its own sockets.
/// A socket that sends no complete frame for this long is closed (1008).
pub const DEFAULT_IDLE: Duration = Duration::from_secs(300);
const MAX_IDLE: u64 = 3600;
/// A connection must send its whole request head within this time.
const DEFAULT_HEAD: Duration = Duration::from_secs(5);
const MAX_HEAD_SECONDS: u64 = 5;
/// Connections one peer address may hold at once, and as many sockets.
const DEFAULT_PER_IP: usize = 16;
// Requests being read, and those read but waiting for a worker.
const MAX_HEADS: usize = 256;
// Connections past their address's limit, which wait for one of its own to
// end. An address has at most four times its limit here.
const MAX_PARKED: usize = 112;
// Replies the host sends for the workers.
const MAX_REPLIES: usize = 128;
// Large bodies in a file, from the first byte until their request ends. While
// one arrives a thread waits for it.
const MAX_UPLOADS: usize = 8;
// When there is no room for more, whoever is further behind than this gives
// way: a request that is not all here, or a reply taken slower than MIN_RATE.
const BEHIND: Duration = Duration::from_secs(1);
// The one whose turn it is gives it up when it is this far behind.
const TURN: Duration = Duration::from_millis(100);
// How long a whole request waits for a worker. With the time it may then take
// its client hears within ten seconds.
const QUEUED: Duration = Duration::from_secs(5);
// The most one pass counts against a client. The rest is a pause of the host,
// such as a suspended process or a machine with too much to do.
const PASS: Duration = Duration::from_millis(100);
// How long the host may leave a client's bytes unread at no cost to it.
const HELD: Duration = Duration::from_secs(30);
// What shows that a client which lost its turn goes on: a quarter of the least
// that the system takes for one. It may have no room to send more. Windows shows
// only the first piece that came, which is small from a distant client.
const GOES_ON: usize = if cfg!(windows) { 512 } else { 4 * 1024 };
const CHUNK: usize = 64 * 1024;
// The most one read takes of a request.
const PIECE: usize = 8 * 1024;
const MAX_HEAD_BYTES: usize = 64 * 1024;
const MAX_REFUSED: usize = 32;
// Many systems let a process have 1024 descriptors. A reply can hold a file
// too, and the program needs some of its own.
const _: () = assert!(
    MAX_HEADS + MAX_PARKED + 2 * (MAX_REPLIES + MAX_UPLOADS) + MAX_SOCKETS + MAX_REFUSED
        <= 1024 - 96
);
const REFUSED_FOR: Duration = Duration::from_secs(2);
// Timers: a floor so a timer cannot become a busy loop, a ceiling for sanity,
// and a few per socket.
const MIN_TIMER: u64 = 100;
const MAX_TIMER: u64 = 24 * 3600 * 1000;
const MAX_TIMERS: usize = 4;
// The reactor sleeps between ticks, longer while nothing happens.
const POLL_MIN: Duration = Duration::from_millis(1);
const POLL_MAX: Duration = Duration::from_millis(5);
const POLL_FRESH: Duration = Duration::from_micros(100);
const POLL_FRESH_FOR: Duration = Duration::from_millis(3);
/// How many new connections a worker looks at before it waits.
const FRESH: usize = 8;
/// A request follows right after its connection. This is less work than to wake
/// the reactor for it. After a silent client nobody is waited for during `HASTY`:
/// else one that only connects would hold up all who come after it.
const FOLLOWS: Duration = Duration::from_micros(50);
const HASTY: Duration = Duration::from_millis(1);
const POLL_EMPTY: Duration = Duration::from_millis(50);
// Else a host at rest would not let its clients' time pass.
const _: () = assert!(PASS.as_millis() >= 2 * POLL_EMPTY.as_millis());
const LOOK: Duration = Duration::from_millis(100);
const QUIET_AFTER: Duration = Duration::from_secs(2);
const SCAN_QUIET: Duration = Duration::from_millis(20);
const MAX_LABELS: usize = 8;
const MAX_TAG: usize = 128;
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

const NORMAL: u16 = 1000;
const PROTOCOL: u16 = 1002;
const UNSUPPORTED: u16 = 1003;
const ABNORMAL: u16 = 1006;
const BAD_DATA: u16 = 1007;
const POLICY: u16 = 1008;
const TOO_BIG: u16 = 1009;
#[cfg(feature = "ide")]
const RESTART: u16 = 1012;
const LATER: u16 = 1013;

/// Time since the host started, from a clock that never goes backwards. Every
/// timeout and timer reads this one clock, so a test can drive it by hand.
type Time = Duration;

#[derive(Clone)]
struct Clock(Arc<ClockState>);

struct ClockState {
    base: Instant,
    manual: bool,
    offset: AtomicU64,
    last: AtomicU64,
}

#[cfg(any(test, kscript_socket_test_clock))]
fn clock_step(previous: u32, bytes: [u8; 4]) -> Option<u32> {
    let ms = u32::from_be_bytes(bytes);
    (ms > previous && ms <= 86_400_000).then_some(ms)
}

// Only a dedicated test build can take clock steps on its private stdin.
// The network reactor keeps running. Wall time, credentials, and application
// clocks are untouched. Never accept commands from a socket or a request.
#[cfg(kscript_socket_test_clock)]
fn test_time() -> Option<u64> {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static NANOS: AtomicU64 = AtomicU64::new(0);
    let enabled = ENABLED.get_or_init(|| {
        if std::env::var("KSCRIPT_TEST_SOCKET_CLOCK").as_deref() != Ok("stdin") {
            return false;
        }
        thread::spawn(|| {
            let mut input = std::io::stdin().lock();
            let mut previous = 0;
            loop {
                let mut bytes = [0; 4];
                if input.read_exact(&mut bytes).is_err() {
                    break;
                }
                // Absolute milliseconds, strictly increasing, at most a day.
                let Some(ms) = clock_step(previous, bytes) else {
                    break;
                };
                previous = ms;
                NANOS.store(u64::from(ms) * 1_000_000, Ordering::SeqCst);
            }
        });
        true
    });
    enabled.then(|| NANOS.load(Ordering::SeqCst))
}

impl Default for Clock {
    fn default() -> Self {
        Clock(Arc::new(ClockState {
            base: Instant::now(),
            manual: false,
            offset: AtomicU64::new(0),
            last: AtomicU64::new(0),
        }))
    }
}

impl Clock {
    fn now(&self) -> Time {
        let state = &*self.0;
        let raw = if state.manual {
            state.offset.load(Ordering::SeqCst)
        } else {
            u64::try_from(state.base.elapsed().as_nanos()).unwrap_or(u64::MAX)
        };
        #[cfg(kscript_socket_test_clock)]
        let raw = test_time().unwrap_or(raw);
        // Never earlier than any reading already given, on any thread.
        Duration::from_nanos(state.last.fetch_max(raw, Ordering::SeqCst).max(raw))
    }

    #[cfg(test)]
    fn manual() -> Self {
        Clock(Arc::new(ClockState {
            base: Instant::now(),
            manual: true,
            offset: AtomicU64::new(0),
            last: AtomicU64::new(0),
        }))
    }

    #[cfg(test)]
    fn advance(&self, by: Duration) {
        let nanos = u64::try_from(by.as_nanos()).unwrap_or(u64::MAX);
        let _ = self
            .0
            .offset
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |t| {
                Some(t.saturating_add(nanos))
            });
    }
}

/// What a socket needs from its connection. A real connection is a nonblocking
/// `TcpStream`; the test client supplies an in-memory pipe.
pub trait Transport: Send {
    fn pull(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn push(&mut self, buf: &[u8]) -> io::Result<usize>;
    fn close(&mut self);
    /// Copies what is here and nobody read yet, and says how much fitted.
    fn ahead(&self, _buf: &mut [u8]) -> usize {
        0
    }
    fn waiting(&self) -> bool {
        self.ahead(&mut [0]) > 0
    }
}

impl Transport for TcpStream {
    fn pull(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        Read::read(self, buf)
    }
    fn push(&mut self, buf: &[u8]) -> io::Result<usize> {
        Write::write(self, buf)
    }
    fn close(&mut self) {
        let _ = self.shutdown(std::net::Shutdown::Both);
    }
    fn ahead(&self, buf: &mut [u8]) -> usize {
        self.peek(buf).unwrap_or(0)
    }
}

#[derive(Clone, Default)]
pub struct Sockets(Arc<Inner>);

#[derive(Default)]
struct Inner {
    table: Mutex<Table>,
    // Workers wait here for an event. The reactor waits on `wake`.
    ready: Condvar,
    wake: Condvar,
    // Requests with a longer time limit, and how many may run at once.
    long: AtomicUsize,
    room: AtomicUsize,
}

/// One of the places for a request with a longer time limit.
pub struct Long(Sockets);

impl Drop for Long {
    fn drop(&mut self) {
        (self.0).0.long.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Sockets {
    /// Long requests never take the last worker.
    pub fn room(&self, workers: usize) {
        self.0
            .room
            .store(workers.saturating_sub(1), Ordering::SeqCst);
    }

    pub fn long(&self) -> Option<Long> {
        let room = self.0.room.load(Ordering::SeqCst);
        let held = &self.0.long;
        // Written out, not `fetch_update`: a built program is made with the
        // rustc its builder has, and a newer one calls that deprecated.
        let mut taken = held.load(Ordering::SeqCst);
        while taken < room {
            match held.compare_exchange_weak(taken, taken + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Some(Long(self.clone())),
                Err(now) => taken = now,
            }
        }
        None
    }
}

impl Inner {
    /// One copy of the code, as many threads begin with it.
    #[inline(never)]
    fn lock(&self) -> MutexGuard<'_, Table> {
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table.refresh();
        table
    }
}

/// Limits for the whole host.
struct Limits {
    idle: Duration,
    head: Duration,
    per_ip: Option<usize>,
    /// Bytes kept for clients in each direction.
    share: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            idle: DEFAULT_IDLE,
            head: DEFAULT_HEAD,
            per_ip: None,
            share: MAX_KEPT,
        }
    }
}

/// The most requests that one connection carries, and how long it may go on
/// taking them, and how long it waits between two.
const MAX_REQUESTS: u16 = 100;
const MAX_AGE: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(3);

/// A connection that may carry another request.
#[derive(Clone, Copy)]
pub struct Kept {
    /// The requests it has carried before this one.
    count: u16,
    born: Time,
    /// The address it connected from, whoever a request of it says it is for.
    peer: IpAddr,
}

/// The head of a message that leaves no doubt where it ends: its first line,
/// the other lines without `Connection`, the declared length, and whether it
/// asks to close. One `name: value` to a line, so nothing reads two ways.
type Framed<'a> = (&'a str, String, Option<u64>, bool);

fn framed(head: &str) -> Option<Framed<'_>> {
    let plain = |line: &str| !line.chars().any(|c| c.is_control() && c != '\t');
    let mut lines = head.split("\r\n");
    let first = lines.next().filter(|line| plain(line))?;
    let (mut rest, mut length, mut close) = (String::new(), None, false);
    for line in lines {
        let (name, value) = line.split_once(':')?;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic()) || !plain(value) {
            return None;
        }
        let is = |other: &str| name.eq_ignore_ascii_case(other);
        if is("transfer-encoding") || is("upgrade") || is("trailer") {
            return None;
        }
        // The host says itself how long it keeps a connection.
        if is("keep-alive") {
            continue;
        }
        if is("connection") {
            let asks = |word: &str| word.trim().eq_ignore_ascii_case("close");
            close |= value.split(',').any(asks);
            continue;
        }
        if is("content-length") {
            let value = value.trim_matches([' ', '\t']);
            if length.is_some() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            length = Some(value.parse().ok()?);
        }
        rest.push_str("\r\n");
        rest.push_str(line);
    }
    Some((first, rest, length, close))
}

/// Whether the end of this request is beyond doubt, so that what follows it
/// starts another one. `body` is all that was read behind the head.
fn reusable(head: &str, body: &[u8]) -> bool {
    head.strip_suffix("\r\n\r\n")
        .and_then(framed)
        .is_some_and(|(first, _, length, close)| {
            first.ends_with(" HTTP/1.1")
                && !first.starts_with("CONNECT ")
                && !close
                && body.len() as u64 == length.unwrap_or(0)
        })
}

/// The first part of a reply as it goes out on a connection that stays open:
/// without its `Connection` lines. Nothing when the client could not tell
/// where the reply ends, or when it says that something went wrong enough to
/// start afresh.
pub fn persistent(parts: [&[u8]; 2], more: u64, head_only: bool) -> Option<Vec<u8>> {
    let end = crate::system::find(parts[0], b"\r\n\r\n")?;
    let (first, rest, length, _) = framed(std::str::from_utf8(&parts[0][..end]).ok()?)?;
    let status: u16 = first.strip_prefix("HTTP/1.1 ")?.get(..3)?.parse().ok()?;
    if !(200..500).contains(&status) || matches!(status, 400 | 408 | 413 | 431) {
        return None;
    }
    let inline = &parts[0][end + 4..];
    let body = inline.len() as u64 + parts[1].len() as u64 + more;
    let ends = if head_only || matches!(status, 204 | 304) {
        body == 0
    } else {
        length == Some(body)
    };
    let said: &[u8] = b"\r\nKeep-Alive: timeout=3\r\n\r\n";
    ends.then(|| [first.as_bytes(), rest.as_bytes(), said, inline].concat())
}

/// A connection that has not sent its whole request. `since` starts again
/// with the body.
struct Head {
    /// The address it connected from.
    peer: IpAddr,
    /// It has answered a request already.
    kept: Option<Kept>,
    stream: TcpStream,
    ip: IpAddr,
    since: Time,
    pace: Pace,
    /// The one that is read when there is no room for the others.
    first: bool,
    bytes: Vec<u8>,
    /// The head once it is complete. `bytes` is then its body.
    head: Option<String>,
    /// Who asks, once the head says so.
    seen: Option<crate::proxy::Seen>,
    body: usize,
    /// Its body is too large to read here.
    unread: bool,
    /// Its body comes in chunks, which the host takes apart.
    chunked: Option<Chunked>,
}

#[derive(Default)]
struct Chunked {
    /// The body so far is at the start of `bytes`, and this is its length.
    done: usize,
    whole: bool,
}

impl Head {
    fn left(&self) -> usize {
        if let Some(chunked) = &self.chunked {
            return if chunked.whole { 0 } else { PIECE };
        }
        let whole = self.head.as_ref().map_or(MAX_HEAD_BYTES + 1, |_| self.body);
        whole.saturating_sub(self.bytes.len())
    }
}

/// A connection whose request is read and that waits for a worker.
pub struct Ready {
    /// The connection may carry another request after this one.
    pub keep: Option<Kept>,
    pub stream: TcpStream,
    pub head: String,
    pub remainder: Vec<u8>,
    /// Always there once a worker has it.
    pub claim: Option<Claim>,
    /// The client sends a body that is too large to wait for here.
    pub unread: bool,
    /// Such a body once a worker asked for it and all of it is in.
    pub body: Option<crate::bodies::Spool>,
    pub seen: Option<crate::proxy::Seen>,
    ip: IpAddr,
    since: Time,
}

/// A request whose body goes into a file before a worker sees it again.
pub struct Upload {
    pub stream: TcpStream,
    pub head: String,
    pub claim: Option<Claim>,
    pub incoming: crate::bodies::Incoming,
    pub seen: Option<crate::proxy::Seen>,
}

/// A place among its address's connections, given back when the connection
/// ends. Never dropped while the table is locked.
pub struct Claim {
    inner: Arc<Inner>,
    ip: IpAddr,
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut table = self.inner.lock();
        table.release_ip(self.ip);
        // Only a connection that waits for its address gains by this.
        let parked = !table.parked.is_empty();
        drop(table);
        if parked {
            self.inner.wake.notify_all();
        }
    }
}

/// A reply as far as its worker got with it.
pub struct Unsent {
    /// It takes another request once all is out.
    pub again: Option<Kept>,
    pub stream: TcpStream,
    pub claim: Option<Claim>,
    pub bytes: Vec<u8>,
    pub rest: Option<crate::files::Rest>,
}

/// What a client has not taken yet, so no worker waits for it.
struct Reply {
    again: Option<Kept>,
    stream: TcpStream,
    ip: Option<IpAddr>,
    bytes: Vec<u8>,
    sent: usize,
    rest: Option<crate::files::Rest>,
    since: Time,
    until: Time,
    progress: Time,
    taken: u64,
}

/// The time that `bytes` may take at the slowest rate that keeps a place when
/// there is no room for more.
fn worth(bytes: u64) -> Duration {
    Duration::from_secs_f64(bytes as f64 / crate::files::MIN_RATE as f64)
}

/// Whether a client keeps up with what it sends. Only its own time counts, and
/// bytes that came early buy it none.
#[derive(Clone, Copy)]
struct Pace {
    due: Time,
    looked: Time,
    held: Duration,
    /// It had its turn and did not use it.
    passed: bool,
}

impl Pace {
    fn new(now: Time) -> Self {
        Pace {
            due: now,
            looked: now,
            held: Duration::ZERO,
            passed: false,
        }
    }

    /// Its turn begins, with its time so far forgiven once.
    fn turn(&mut self, now: Time) {
        if !self.passed {
            self.due = now;
        }
    }

    /// Whether its turn is over. Others go first from then on.
    fn over(&mut self, now: Time) -> bool {
        let over = self.behind(now) > TURN;
        self.passed |= over;
        over
    }

    /// The host did nothing for `pause`.
    fn excuse(&mut self, pause: Duration, now: Time) {
        self.due = (self.due + pause).min(now);
        self.looked = (self.looked + pause).min(now);
    }

    fn got(&mut self, bytes: usize, now: Time) {
        self.due = (self.due + worth(bytes as u64)).min(now);
    }

    /// Whether what `link` has unread is the host's to read. After a lost turn
    /// a few bytes are not enough, unless they are the last: `ends` says so. And
    /// nothing is once even the room for turns is `full`.
    fn held(&self, full: bool, link: &dyn Transport, ends: impl Fn(&[u8]) -> bool) -> bool {
        if !self.passed || full {
            return !self.passed && link.waiting();
        }
        let mut some = [0; GOES_ON];
        let size = link.ahead(&mut some);
        size == GOES_ON || size > 0 && ends(&some[..size])
    }

    /// The time since the last look when it is the host's: `held` says that it
    /// leaves bytes unread. Nobody waits for ever that way.
    fn look(&mut self, now: Time, held: bool) -> Duration {
        let gone = now.saturating_sub(self.looked);
        self.looked = now;
        if !held || self.held > HELD {
            return Duration::ZERO;
        }
        self.held += gone;
        self.due += gone;
        gone
    }

    fn behind(&self, now: Time) -> Duration {
        now.saturating_sub(self.due)
    }

    /// The same as of the last look. Whose time it is since then is not known.
    fn late(&self) -> Duration {
        self.behind(self.looked)
    }
}

/// How busy the workers are. Waiting and running are apart: a request that waits
/// long says nothing about how long programs take.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Load {
    /// Workers that run a request now.
    active: usize,
    /// Since the last report: the longest wait for a worker, the longest run,
    /// the requests that no worker took in time, and the workers busy then.
    waited: Duration,
    ran: Duration,
    late: usize,
    busy: usize,
    reported: Option<Time>,
}

impl Load {
    /// What to tell whoever runs the service, once in a while.
    fn report(&mut self, now: Time) -> Option<Load> {
        let soon = |told: Time| now.saturating_sub(told) < QUEUED;
        if self.late == 0 || self.reported.is_some_and(soon) {
            return None;
        }
        let report = *self;
        *self = Load {
            active: self.active,
            reported: Some(now),
            ..Load::default()
        };
        Some(report)
    }
}

thread_local! {
    /// The request that this worker runs.
    static RUNS: Cell<Option<Running>> = const { Cell::new(None) };
}

/// A worker is busy until this goes, however its run or its thread ends.
struct Running {
    inner: std::sync::Weak<Inner>,
    since: Time,
}

impl Running {
    /// For a worker that has the table anyway. Nothing is left to drop.
    fn end(mut self, table: &mut Table) {
        self.inner = Weak::new();
        table.idle(self.since);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            let mut table = inner.lock();
            table.idle(self.since);
        }
    }
}

/// Since when workers find no room for what they send, and when they last did.
#[derive(Clone, Copy, Default)]
struct Pressure(Option<(Time, Time)>);

impl Pressure {
    /// How far behind one may be while a worker waits for its room: less when
    /// that goes on for more than a moment.
    fn patience(&mut self, now: Time) -> Duration {
        self.0 = self
            .0
            .filter(|(_, last)| now.saturating_sub(*last) <= BEHIND);
        match self.0 {
            Some((since, _)) if now.saturating_sub(since) > BEHIND => TURN,
            _ => BEHIND,
        }
    }

    fn goes_on(&mut self, now: Time) {
        self.0 = Some((self.0.map_or(now, |(since, _)| since), now));
    }
}

impl Reply {
    /// Whether some of its file is not read yet.
    fn more(&self) -> bool {
        self.rest.as_ref().is_some_and(|rest| rest.left() > 0)
    }

    /// The memory it has or is about to have.
    fn kept(&self) -> usize {
        let next = if self.more() { CHUNK } else { 0 };
        self.bytes.capacity().max(next)
    }

    /// False once no more can be sent, or all of it is out and its connection
    /// ends with it. A file that changed ends the reply short of its declared
    /// length. A connection that stays goes back to the host with nothing left
    /// to send.
    fn refill(&mut self) -> bool {
        for _ in 0..16 {
            let next = self.rest.as_mut().map(|rest| rest.next(&mut self.bytes));
            self.sent = 0;
            if matches!(next, Some(Ok(false))) && self.again.is_some() {
                self.bytes.clear();
                return true;
            }
            if !matches!(next, Some(Ok(true))) {
                let _ = crate::system::end(&self.stream);
                return false;
            }
            match crate::system::push(&self.stream, &self.bytes) {
                Ok(sent) => {
                    self.sent = sent;
                    self.taken += sent as u64;
                }
                Err(_) => return false,
            }
            if self.sent < self.bytes.len() {
                break;
            }
        }
        true
    }

    fn behind(&self, now: Time) -> Duration {
        // The system takes the first part without the client reading any.
        let late = now.saturating_sub(self.since + worth(self.taken));
        late.max(now.saturating_sub(self.progress))
    }
}

/// The next piece of work for a worker.
pub enum Next {
    Socket(u64, Val),
    Http(Ready),
    /// Another program answers from now on.
    #[cfg(feature = "ide")]
    Turned,
}

#[derive(Default)]
struct Table {
    /// No worker takes anything while another program takes over.
    #[cfg(feature = "ide")]
    paused: bool,
    sockets: BTreeMap<u64, Sock>,
    names: BTreeMap<String, u64>,
    counter: u64,
    cursor: u64,
    queued: usize,
    out_total: usize,
    reactor: bool,
    clock: Clock,
    now: Time,
    /// When the last pass was.
    passed: Time,
    limits: Limits,
    listener: Option<TcpListener>,
    loopback: bool,
    trust: crate::proxy::Trust,
    /// Whether the operator was told of a proxy that is not trusted.
    told: bool,
    /// What ends a head. Only a blank line means HTTP.
    delimiter: Vec<u8>,
    heads: Vec<Head>,
    /// What each read of a request goes through. Clearing one for every read
    /// would cost more than most requests are long.
    piece: Vec<u8>,
    ready: VecDeque<Ready>,
    parked: VecDeque<(TcpStream, IpAddr, Time)>,
    replies: Vec<Reply>,
    /// Large bodies that are in a file or on their way into one.
    uploads: Vec<(IpAddr, Weak<()>)>,
    load: Load,
    /// Workers that wait on `ready`. A wake costs a call of the system also
    /// when nobody hears it.
    resting: usize,
    /// Since when the reactor waits, unless it soon looks again by itself. It
    /// knows of no connection that came later.
    dozes: Option<Time>,
    /// Whether a client sends or takes much at the moment.
    flows: bool,
    /// When a worker last looked at the requests that are slow to come.
    peeked: Time,
    /// When a worker was last asked for, from those that wait for memory.
    asked: Option<Time>,
    /// Of replies, and of what sockets have to send.
    pressed: [Pressure; 2],
    /// Those that wait for the next part of their file, the memory of the one
    /// that gets it now, and what tells the thread that reads it.
    due: VecDeque<Reply>,
    reading: Option<usize>,
    files: Option<Sender<()>>,
    // Connections per peer address until their reply is sent. Sockets have
    // a count of their own, so they never keep a plain request out.
    ips: BTreeMap<IpAddr, usize>,
    // Bytes received that no worker has yet, as of this pass.
    arrived: usize,
    // The socket that is read when there is no room for the others.
    first: Option<u64>,
    // Refused connections, read until the peer is done or time runs out.
    refused: Vec<(TcpStream, Time)>,
    // Alternates between plain requests and socket events.
    turn: bool,
}

enum Event {
    Message(String),
    /// Only a socket upgraded with `binary` queues these.
    Binary(Vec<u8>),
    Close {
        code: u16,
        peer: bool,
    },
    Timer(String),
}

struct Timer {
    at: Time,
    every: Option<Duration>,
}

#[derive(PartialEq)]
enum State {
    Open,
    Closing(Time),
    Dead,
}

struct Sock {
    stream: Box<dyn Transport>,
    ip: IpAddr,
    max: usize,
    input: Vec<u8>,
    fragments: Vec<u8>,
    fragmenting: bool,
    // The app asked for binary messages at upgrade.
    binary: bool,
    // The message being assembled started as a binary frame.
    binary_message: bool,
    out: VecDeque<u8>,
    progress: Time,
    // Of the client with what is sent to it.
    takes: Pace,
    started: Option<Time>,
    // The first part of a message in several frames.
    begun: Option<Time>,
    // Of the message that is not whole yet.
    pace: Pace,
    // The last complete frame from the peer, and how long silence is allowed.
    active: Time,
    idle: Duration,
    timers: BTreeMap<String, Timer>,
    name: Option<String>,
    labels: Vec<String>,
    pending: VecDeque<Event>,
    queued: usize,
    busy: bool,
    state: State,
    // The peer's close frame arrived, so ours is the last frame.
    peer_closed: bool,
    // A close event is queued or delivered.
    reported: bool,
}

// A decoded frame, or the close code for a violation.
enum Parsed {
    Need,
    Frame {
        fin: bool,
        opcode: u8,
        payload: Vec<u8>,
        used: usize,
    },
    Fail(u16),
}

/// Whether `more` holds the end of the message that `input` begins or goes on
/// with. Other frames can come before its last one.
fn ends(input: &[u8], more: &[u8]) -> bool {
    let size = input.len() + more.len();
    let byte = |i: usize| input.get(i).or_else(|| more.get(i - input.len()));
    let mut at = 0;
    loop {
        let (Some(first), Some(second)) = (byte(at), byte(at + 1)) else {
            return false;
        };
        let (wide, short) = match second & 0x7f {
            126 => (2, 0),
            127 => (8, 0),
            short => (0, u64::from(short)),
        };
        let mut length = short;
        for i in 0..wide {
            let Some(next) = byte(at + 2 + i) else {
                return false;
            };
            length = length << 8 | u64::from(*next);
        }
        // With its key.
        let whole = length.saturating_add((6 + wide) as u64);
        if whole > (size - at) as u64 {
            return false;
        }
        if first & 0x88 == 0x80 {
            return true;
        }
        at += whole as usize;
    }
}

/// Reads one client frame from `input`. A header that breaks a rule fails
/// before any payload is buffered, so an oversize length costs nothing.
fn parse(input: &[u8], max: usize) -> Parsed {
    let [b0, b1, rest @ ..] = input else {
        return Parsed::Need;
    };
    let opcode = b0 & 0x0f;
    if b0 & 0x70 != 0 || !matches!(opcode, 0..=2 | 8..=10) || b1 & 0x80 == 0 {
        return Parsed::Fail(PROTOCOL);
    }
    let fin = b0 & 0x80 != 0;
    let (length, used) = match b1 & 0x7f {
        n @ 0..=125 => (u64::from(n), 2),
        126 => {
            let Some(bytes) = rest.first_chunk::<2>() else {
                return Parsed::Need;
            };
            let n = u64::from(u16::from_be_bytes(*bytes));
            if n < 126 {
                return Parsed::Fail(PROTOCOL);
            }
            (n, 4)
        }
        _ => {
            let Some(bytes) = rest.first_chunk::<8>() else {
                return Parsed::Need;
            };
            let n = u64::from_be_bytes(*bytes);
            if n < 65536 || n >> 63 != 0 {
                return Parsed::Fail(PROTOCOL);
            }
            (n, 10)
        }
    };
    let control = opcode >= 8;
    if control && (!fin || length > 125) {
        return Parsed::Fail(PROTOCOL);
    }
    if !control && length > max as u64 {
        return Parsed::Fail(TOO_BIG);
    }
    let length = length as usize;
    let Some(body) = input.get(used..used + 4 + length) else {
        return Parsed::Need;
    };
    let (key, data) = body.split_at(4);
    let payload = data
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ key[i % 4])
        .collect();
    Parsed::Frame {
        fin,
        opcode,
        payload,
        used: used + 4 + length,
    }
}

/// One unmasked server frame.
fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | opcode];
    match payload.len() {
        n @ 0..=125 => out.push(n as u8),
        n @ 126..=65535 => {
            out.push(126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    out.extend(payload);
    out
}

fn valid_close_code(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

/// Codes an app may close with.
/// A close frame holds 125 bytes, two of them the code.
const MAX_REASON: usize = 123;

fn app_reason(options: &crate::values::Entries) -> Checked<&str> {
    let reason = text(options, "reason")?.unwrap_or_default();
    match reason.len() > MAX_REASON {
        true => Err(ARGUMENT),
        false => Ok(reason),
    }
}

fn app_close_code(code: i64) -> Checked<u16> {
    match code {
        1000 | 1008 | 1009 | 4000..=4999 => Ok(code as u16),
        _ => Err(ARGUMENT),
    }
}

fn tag(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_TAG
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-' | b'/'))
}

impl Sock {
    fn kept(&self) -> usize {
        self.input.len() + self.fragments.len()
    }

    /// Since when a message is not whole.
    fn unfinished(&self) -> Option<Time> {
        self.begun.or(self.started)
    }

    fn queue(&mut self, bytes: Vec<u8>, total: &mut usize, now: Time) {
        if self.out.is_empty() {
            self.progress = now;
            self.takes = Pace::new(now);
        }
        *total += bytes.len();
        // The host thread frees what a worker queues here.
        crate::memory::sent(bytes.capacity());
        crate::memory::aside(|| self.out.extend(bytes));
    }

    fn report(&mut self, code: u16, peer: bool) {
        if !self.reported {
            self.reported = true;
            self.pending.push_back(Event::Close { code, peer });
        }
    }

    /// Drops the messages no worker has yet, and takes them off `total`. An
    /// app that closed a socket hears of its end only.
    fn drop_messages(&mut self, total: &mut usize) {
        self.pending
            .retain(|e| !matches!(e, Event::Message(_) | Event::Binary(_)));
        *total = total.saturating_sub(std::mem::take(&mut self.queued));
    }

    /// A socket that is closing has no timers, and none of its timer events
    /// wait to run.
    fn stop_timers(&mut self) {
        self.timers.clear();
        self.pending.retain(|e| !matches!(e, Event::Timer(_)));
    }
}

impl Table {
    /// A close that the app asked for: `close`, `closeAll` or a replaced name.
    fn end(&mut self, id: u64, code: u16, reason: &str) {
        if let Some(sock) = self.sockets.get_mut(&id) {
            sock.drop_messages(&mut self.queued);
        }
        self.closing(id, code, false, reason);
    }

    fn begin_close(&mut self, id: u64, code: u16, peer: bool) {
        self.closing(id, code, peer, "");
    }

    /// Sends the close frame. `reason` is what the app says to the peer.
    fn closing(&mut self, id: u64, code: u16, peer: bool, reason: &str) {
        let Some(sock) = self.sockets.get_mut(&id) else {
            return;
        };
        if sock.state != State::Open {
            return;
        }
        let mut payload = code.to_be_bytes().to_vec();
        payload.extend_from_slice(reason.as_bytes());
        let bytes = frame(8, &payload);
        let mut total = self.out_total;
        sock.queue(bytes, &mut total, self.now);
        self.out_total = total;
        sock.state = State::Closing(self.now);
        sock.stop_timers();
        sock.report(code, peer);
        if let Some(name) = sock.name.take()
            && self.names.get(&name) == Some(&id)
        {
            self.names.remove(&name);
        }
    }

    fn kill(&mut self, id: u64, code: u16) {
        let Some(sock) = self.sockets.get_mut(&id) else {
            return;
        };
        self.out_total = self.out_total.saturating_sub(sock.out.len());
        // A worker may take a while to hear of it.
        sock.out = VecDeque::new();
        sock.input = Vec::new();
        sock.fragments = Vec::new();
        sock.state = State::Dead;
        sock.stop_timers();
        sock.report(code, false);
        // Closing with unread input can reset the connection and discard the
        // close frame still on its way. Take what has already arrived.
        let mut scratch = [0u8; 4096];
        for _ in 0..16 {
            if !matches!(sock.stream.pull(&mut scratch), Ok(1..)) {
                break;
            }
        }
        sock.stream.close();
        if let Some(name) = sock.name.take()
            && self.names.get(&name) == Some(&id)
        {
            self.names.remove(&name);
        }
    }

    /// Reads the clock. Every entry point calls this first.
    fn refresh(&mut self) {
        self.now = self.clock.now();
    }

    /// A worker is done with what it ran since then.
    fn idle(&mut self, since: Time) {
        let ran = self.now.saturating_sub(since);
        self.load.active = self.load.active.saturating_sub(1);
        self.load.ran = self.load.ran.max(ran);
    }

    /// Behind a proxy on this machine every client has one address, and nobody
    /// else can reach a loopback listener. The totals still hold there. A proxy
    /// that is trusted stands for its visitors, which are counted themselves.
    fn per_ip(&self, ip: IpAddr) -> usize {
        if self.trust.is_proxy(ip) {
            return MAX_HEADS;
        }
        let usual = if self.many(ip) {
            MAX_HEADS
        } else {
            DEFAULT_PER_IP
        };
        self.limits.per_ip.unwrap_or(usual)
    }

    fn many(&self, ip: IpAddr) -> bool {
        self.loopback && ip.is_loopback() || self.trust.is_proxy(ip)
    }

    /// A place for a large body, which ends with what it is given to. Whoever
    /// sends slowly could keep all of them for hours, so an address that stands
    /// for one client has half.
    fn upload_place(&mut self, ip: IpAddr) -> Option<Arc<()>> {
        self.uploads.retain(|(_, place)| place.strong_count() > 0);
        let one = !self.many(ip) && self.limits.per_ip.is_none();
        let own = self.uploads.iter().filter(|(other, _)| *other == ip);
        if self.uploads.len() == MAX_UPLOADS || one && own.count() == MAX_UPLOADS / 2 {
            return None;
        }
        let place = Arc::new(());
        self.uploads.push((ip, Arc::downgrade(&place)));
        Some(place)
    }

    fn sockets_of(&self, ip: IpAddr) -> usize {
        self.sockets.values().filter(|s| s.ip == ip).count()
    }

    /// Bytes of requests and messages that are here but not with a worker.
    fn received(&self) -> usize {
        let head = |h: &Head| h.bytes.capacity() + h.head.as_ref().map_or(0, String::capacity);
        let heads: usize = self.heads.iter().map(head).sum();
        let sockets = self.sockets.values();
        let partial: usize = sockets.map(Sock::kept).sum();
        heads + self.waiting() + partial + self.queued
    }

    /// Bytes of whole requests that no worker has yet.
    fn waiting(&self) -> usize {
        let ready = self.ready.iter();
        ready
            .map(|r| r.head.capacity() + r.remainder.capacity())
            .sum()
    }

    /// Whether a new connection stays where it is for now.
    fn closed(&self) -> bool {
        self.full() || self.waiting() >= self.limits.share
    }

    /// A pause of the host is nobody's fault. Each pass counts for a little, so
    /// a slow host still gets rid of slow clients.
    fn excuse(&mut self) {
        let now = self.now;
        let pause = now.saturating_sub(self.passed).saturating_sub(PASS);
        if pause.is_zero() {
            return;
        }
        // The host still has a pass to make: only one of all this counts.
        self.passed = now.saturating_sub(PASS);
        for head in &mut self.heads {
            head.since = (head.since + pause).min(now);
            head.pace.excuse(pause, now);
        }
        for ready in &mut self.ready {
            ready.since = (ready.since + pause).min(now);
        }
        for sock in self.sockets.values_mut() {
            sock.pace.excuse(pause, now);
            sock.takes.excuse(pause, now);
            sock.progress = (sock.progress + pause).min(now);
        }
        for reply in self.replies.iter_mut().chain(&mut self.due) {
            reply.since = (reply.since + pause).min(now);
            reply.progress = (reply.progress + pause).min(now);
            reply.until += pause;
        }
    }

    /// Workers that only wait for memory are of more use to whoever waits long
    /// for one.
    fn press(&mut self) {
        let waited = |ready: &Ready| self.now.saturating_sub(ready.since) > BEHIND;
        if !self.ready.front().is_some_and(waited) {
            if self.asked.take().is_some() {
                crate::memory::press(false);
            }
        } else if self
            .asked
            .is_none_or(|at| self.now.saturating_sub(at) > BEHIND)
        {
            // The worker that this frees needs a moment to take it.
            self.asked = crate::memory::press(true).then_some(self.now);
        }
    }

    /// Turns away whole requests that no worker took in time. The first is the
    /// oldest.
    fn expire(&mut self) {
        let now = self.now;
        let late = |ready: &Ready| now.saturating_sub(ready.since) > QUEUED;
        while self.ready.front().is_some_and(late)
            && let Some(ready) = self.ready.pop_front()
        {
            self.load.late += 1;
            self.load.busy = self.load.busy.max(self.load.active);
            self.load.waited = self.load.waited.max(now.saturating_sub(ready.since));
            self.turn_away(&ready.stream, "503 Service Unavailable");
            self.release_ip(ready.ip);
        }
        self.press();
    }

    fn short(&self) -> bool {
        self.arrived >= self.limits.share
    }

    fn most(&self) -> usize {
        self.limits.share + 2 * MAX_MESSAGE
    }

    /// Whether even the room for turns is full.
    fn packed(&self) -> bool {
        self.arrived >= self.most()
    }

    /// How far behind one may be while others wait for its room.
    fn patience(&self) -> Duration {
        if self.packed() { TURN } else { BEHIND }
    }

    /// Whether to stop reading a connection that already sent `size`. Each gets
    /// a little whatever the others sent, so a few large bodies or frames
    /// cannot shut out small ones. The `first` goes on until it is whole, so
    /// large ones follow each other: one request and one message at a time.
    fn crowded(&self, size: usize, first: bool) -> bool {
        let most = if first {
            self.most()
        } else {
            self.limits.share
        };
        self.arrived >= most && size >= (self.limits.share / 512).min(16 * 1024)
    }

    /// Picks the first of the requests, the one with the least left to read, and
    /// of the sockets, where the oldest is first. Both have more to read now,
    /// and one that then stalls makes way for the next.
    fn pick(&mut self) {
        let now = self.now;
        // One with too many messages that wait is not read anyway.
        let unfinished = |s: &Sock| {
            s.state == State::Open && s.unfinished().is_some() && s.pending.len() < MAX_PENDING
        };
        if !self.short() {
            self.first = None;
            self.heads.iter_mut().for_each(|head| head.first = false);
            return;
        }
        // Workers have enough to do while whole requests alone fill the share.
        let enough = self.waiting() >= self.limits.share;
        for head in &mut self.heads {
            head.first = head.first && !enough && !head.pace.over(now);
        }
        if !enough && !self.heads.iter().any(|head| head.first) {
            let heads = (0..self.heads.len()).filter(|i| {
                let head = &self.heads[*i];
                self.crowded(head.bytes.len(), false) && head.stream.waiting()
            });
            let order = |i: &usize| {
                let head = &self.heads[*i];
                (head.pace.passed, head.left(), head.since)
            };
            if let Some(i) = heads.min_by_key(order) {
                self.heads[i].first = true;
                self.heads[i].pace.turn(now);
            }
        }
        let first = self.first.and_then(|id| self.sockets.get_mut(&id));
        if !first.is_some_and(|s| unfinished(s) && !s.pace.over(now)) {
            let sockets = self.sockets.iter().filter(|(_, s)| {
                unfinished(s) && self.crowded(s.kept(), false) && s.stream.waiting()
            });
            let first = sockets.min_by_key(|(_, s)| (s.pace.passed, s.unfinished()));
            self.first = first.map(|(id, _)| *id);
            if let Some(sock) = self.first.and_then(|id| self.sockets.get_mut(&id)) {
                sock.pace.turn(now);
            }
        }
    }

    fn http(&self) -> bool {
        self.delimiter == b"\r\n\r\n"
    }

    fn release_ip(&mut self, ip: IpAddr) {
        if let Some(count) = self.ips.get_mut(&ip) {
            *count -= 1;
            if *count == 0 {
                self.ips.remove(&ip);
            }
        }
    }

    /// A connection is refused or dropped before it is a socket. The reply
    /// goes out, then the connection is read until the peer is done, so a peer
    /// that is still sending does not get a reset that discards the reply.
    fn turn_away(&mut self, stream: &TcpStream, status: &str) {
        if self.http() {
            let retry = if status.starts_with("503") {
                "Retry-After: 5\r\n"
            } else {
                ""
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\n{retry}Content-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = Write::write(&mut &*stream, reply.as_bytes());
        }
        let _ = stream.shutdown(std::net::Shutdown::Write);
        if self.refused.len() < MAX_REFUSED
            && let Ok(copy) = stream.try_clone()
        {
            self.refused.push((copy, self.now));
        }
    }

    fn drain_refused(&mut self) {
        if self.refused.is_empty() {
            return;
        }
        let now = self.now;
        // Not on the stack, where the thread would keep the room for good.
        let mut buf = vec![0; 16 * 1024];
        self.refused.retain_mut(|(stream, since)| {
            for _ in 0..8 {
                match Read::read(stream, &mut buf) {
                    Ok(0) => return false,
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        return now.saturating_sub(*since) < REFUSED_FOR;
                    }
                    Err(_) => return false,
                }
            }
            now.saturating_sub(*since) < REFUSED_FOR
        });
    }

    /// A new connection, without ever waiting for it to speak. Past its
    /// address's limit it waits for another of that address to end. The last
    /// place may be gone since the caller looked.
    fn admit(&mut self, stream: TcpStream, ip: IpAddr) {
        if (self.loopback && !ip.is_loopback()) || stream.set_nonblocking(true).is_err() {
            return;
        }
        // An IPv6 host has a /64 of its own, so that is one address here.
        let ip = if ip.is_loopback() || self.trust.is_proxy(ip) {
            ip
        } else {
            crate::proxy::network(ip)
        };
        let limit = self.per_ip(ip);
        // A connection that only waits to be used again gives way to a new one.
        if self.ips.get(&ip).copied().unwrap_or(0) >= limit {
            self.drop_idle(Some(ip));
        }
        if !self.closed() && self.ips.get(&ip).copied().unwrap_or(0) < limit {
            return self.start_head(stream, ip);
        }
        let waiting = self.parked.iter().filter(|(_, other, _)| *other == ip);
        if waiting.count() < 4 * limit && self.parked.len() < MAX_PARKED {
            self.parked.push_back((stream, ip, self.now));
        } else {
            self.turn_away(&stream, "503 Service Unavailable");
        }
    }

    fn start_head(&mut self, stream: TcpStream, ip: IpAddr) {
        self.wait_for_head(stream, ip, None);
    }

    /// Takes the next request of a connection that answered one, when its
    /// address still has a place that no new connection waits for. Else it
    /// closes.
    fn again(&mut self, stream: TcpStream, kept: Kept) {
        let ip = kept.peer;
        if !self.closed()
            && self.parked.iter().all(|(_, other, _)| *other != ip)
            && self.ips.get(&ip).copied().unwrap_or(0) < self.per_ip(ip)
        {
            let count = kept.count + 1;
            self.wait_for_head(stream, ip, Some(Kept { count, ..kept }));
        }
    }

    /// Drops a kept connection that sends nothing, of `ip` when one is named,
    /// to make room for one that does. A request that has arrived and is not
    /// read yet is not nothing: closing would reset it.
    fn drop_idle(&mut self, ip: Option<IpAddr>) -> bool {
        let idle = |head: &Head| {
            head.kept.is_some()
                && head.bytes.is_empty()
                && head.head.is_none()
                && ip.is_none_or(|ip| head.ip == ip)
                && !matches!(head.stream.peek(&mut [0]), Ok(1..))
        };
        let Some(at) = self.heads.iter().position(idle) else {
            return false;
        };
        let head = self.heads.swap_remove(at);
        self.release_ip(head.ip);
        true
    }

    fn wait_for_head(&mut self, stream: TcpStream, ip: IpAddr, kept: Option<Kept>) {
        *self.ips.entry(ip).or_default() += 1;
        let head = Head {
            peer: ip,
            kept,
            stream,
            ip,
            since: self.now,
            pace: Pace::new(self.now),
            first: false,
            bytes: Vec::new(),
            head: None,
            seen: None,
            body: 0,
            unread: false,
            chunked: None,
        };
        // Most clients have sent their request by now.
        if let Some(head) = self.read_head(head).1 {
            self.heads.push(head);
        }
    }

    fn full(&self) -> bool {
        self.heads.len() + self.ready.len() >= MAX_HEADS
    }

    /// What has arrived is all there may be: the unfinished message furthest
    /// behind leaves. Nobody reads that socket any more, so not even its end
    /// would be seen.
    fn shed_message(&mut self) {
        if !self.short() {
            return;
        }
        let late = |s: &Sock| {
            s.unfinished().filter(|_| s.state == State::Open)?;
            Some(s.pace.late()).filter(|late| *late > self.patience())
        };
        let sockets = self.sockets.iter();
        let last = sockets.filter_map(|(id, s)| Some((late(s)?, *id))).max();
        if let Some((_, id)) = last
            && let Some(sock) = self.sockets.get_mut(&id)
        {
            sock.peer_closed = true;
            sock.input = Vec::new();
            sock.fragments = Vec::new();
            self.begin_close(id, LATER, false);
        }
    }

    /// The same for a request body, and for the oldest unfinished request when
    /// no other has a place.
    fn shed(&mut self) {
        while (self.short() || self.full()) && self.drop_idle(None) {}
        let now = self.now;
        let late = |head: &Head| {
            if self.full() {
                now.saturating_sub(head.since)
            } else {
                head.pace.late()
            }
        };
        if (self.short() || self.full())
            && let Some(i) = (0..self.heads.len()).max_by_key(|i| late(&self.heads[*i]))
            && late(&self.heads[i]) > self.patience()
        {
            let head = self.heads.swap_remove(i);
            self.turn_away(&head.stream, "408 Request Timeout");
            self.release_ip(head.ip);
        }
    }

    fn unpark(&mut self) {
        for (stream, ip, since) in std::mem::take(&mut self.parked) {
            if self.now.saturating_sub(since) > self.limits.head {
                self.turn_away(&stream, "503 Service Unavailable");
            } else if !self.closed() && self.ips.get(&ip).copied().unwrap_or(0) < self.per_ip(ip) {
                self.start_head(stream, ip);
            } else {
                self.parked.push_back((stream, ip, since));
            }
        }
    }

    /// Reads requests a little at a time. One that is too slow, too big, not
    /// text or cut off is dropped, and no worker ever waits for one. A worker
    /// that is done with a request looks only at the last few: at those that
    /// began just now while no whole request waits, and so finds the next
    /// ones without the reactor. A slower one it looks at once in a while, as
    /// often as a busy reactor does, so a request in pieces waits for no
    /// thread to wake.
    fn read_heads(&mut self, worker: bool) -> bool {
        let busy = !self.ready.is_empty();
        let again = worker && self.now.saturating_sub(self.peeked) >= POLL_FRESH;
        if again {
            self.peeked = self.now;
            // A worker can be the first to look after a pause.
            self.excuse();
        } else if worker && busy {
            return false;
        }
        let mut active = false;
        let from = self.heads.len().saturating_sub(FRESH);
        for head in self.heads.split_off(if worker { from } else { 0 }) {
            let slow = head.head.is_some() || self.now.saturating_sub(head.since) >= POLL_FRESH_FOR;
            // The rest of a large body comes in while the worker does other
            // things.
            let left = if slow {
                !again || head.head.is_some() && head.body > PIECE
            } else {
                busy
            };
            let (read, rest) = if worker && left {
                (false, Some(head))
            } else {
                self.read_head(head)
            };
            active |= read;
            self.heads.extend(rest);
        }
        active
    }

    /// Whether the reactor sleeps and does not know of a connection, or of one
    /// whose body is on its way.
    fn unseen(&self, body: bool) -> bool {
        let unseen = |head: &Head| self.dozes.is_some_and(|since| head.since >= since);
        let mut heads = self.heads.iter();
        heads.any(|head| unseen(head) && (!body || head.head.is_some()))
    }

    /// Whether a request takes longer to come, and the reactor sleeps since a
    /// while. A worker reads no such request, however much else it has to do.
    fn overdue(&self) -> bool {
        let gone = |since: Time| self.now.saturating_sub(since);
        let slow = |head: &Head| gone(head.since) >= POLL_FRESH_FOR;
        self.dozes.is_some() && gone(self.passed) >= POLL_MIN && self.heads.iter().any(slow)
    }

    /// Whether anything came, and the request if it is not all here yet.
    fn read_head(&mut self, mut head: Head) -> (bool, Option<Head>) {
        let mut active = false;
        // Whether it is complete or done with.
        let mut verdict: Option<bool> = None;
        let held = self.crowded(head.bytes.len(), head.first)
            && head
                .pace
                .held(self.packed(), &head.stream, |more| match head.head {
                    Some(_) => more.len() >= head.left(),
                    None => {
                        // A part of it can have been read.
                        let end = &self.delimiter;
                        let from = (head.bytes.len() + 1).saturating_sub(end.len());
                        let seam = [&head.bytes[from.min(head.bytes.len())..], more].concat();
                        crate::system::find(&seam, end).is_some()
                    }
                });
        head.since += head.pace.look(self.now, held);
        // Whatever came by now came too late.
        let limit = match head.head {
            None => self.limits.head,
            Some(_) => DEFAULT_HEAD,
        };
        // A kept connection that sends no more, or that is old, just ends.
        let idle = head
            .kept
            .filter(|_| head.bytes.is_empty() && head.head.is_none());
        if let Some(kept) = idle
            && (self.now.saturating_sub(head.since) > limit.min(IDLE)
                || self.now.saturating_sub(kept.born) > MAX_AGE)
        {
            self.release_ip(head.ip);
            return (true, None);
        }
        if self.now.saturating_sub(head.since) > limit {
            self.turn_away(&head.stream, "408 Request Timeout");
            self.release_ip(head.ip);
            return (true, None);
        }
        let mut buf = std::mem::take(&mut self.piece);
        buf.resize(PIECE, 0);
        let before = self.arrived;
        for _ in 0..4 {
            let left = head.left();
            if left == 0 {
                verdict = Some(true);
                break;
            }
            let read = if self.crowded(head.bytes.len(), head.first) {
                Err(io::ErrorKind::WouldBlock.into())
            } else {
                let size = left.min(buf.len());
                Read::read(&mut head.stream, &mut buf[..size])
            };
            match read {
                // Chunks that end early are no body.
                Ok(0) if head.chunked.is_some() => {
                    self.turn_away(&head.stream, "400 Bad Request");
                    verdict = Some(false);
                }
                // The program sees that the body ends early.
                Ok(0) => verdict = Some(head.head.is_some()),
                Ok(n) => {
                    active = true;
                    self.arrived += n;
                    head.pace.got(n, self.now);
                    let old = head.bytes.len();
                    // Twice as much each time would be memory for nothing.
                    if head.bytes.capacity() - old < n {
                        head.bytes.reserve_exact(n.max(left.min(old / 4)));
                    }
                    head.bytes.extend_from_slice(&buf[..n]);
                    if head.head.is_none() && !self.end_head(&mut head, old)
                        || !self.take_chunks(&mut head)
                    {
                        verdict = Some(false);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => verdict = Some(false),
            }
            if verdict.is_some() {
                break;
            }
        }
        self.piece = buf;
        self.flows |= self.arrived - before >= 4 * PIECE;
        let Some(whole) = verdict else {
            return (active, Some(head));
        };
        let length = head.bytes.len();
        let sent = head.chunked.is_some();
        let kept = head.kept.unwrap_or(Kept {
            count: 0,
            born: self.now,
            peer: head.peer,
        });
        // The front of this process reads only the first head of a connection.
        let may_keep = self.http()
            && !self.trust.front
            && !head.unread
            && !sent
            && kept.count + 1 < MAX_REQUESTS
            && self.now.saturating_sub(kept.born) < MAX_AGE;
        match head.head.filter(|_| whole) {
            Some(text) => self.ready.push_back(Ready {
                keep: (may_keep && reusable(&text, &head.bytes)).then_some(kept),
                stream: head.stream,
                head: if sent { sized(&text, length) } else { text },
                remainder: head.bytes,
                claim: None,
                unread: head.unread,
                body: None,
                seen: head.seen,
                ip: head.ip,
                since: self.now,
            }),
            None => self.release_ip(head.ip),
        }
        (true, None)
    }

    /// Looks for the end of the head in what was just read, and how much
    /// follows it. False drops the connection.
    fn end_head(&mut self, head: &mut Head, old: usize) -> bool {
        let size = self.delimiter.len();
        let from = old.saturating_sub(size.saturating_sub(1));
        let found = crate::system::find(&head.bytes[from..], &self.delimiter);
        let end = found.map(|i| from + i + size);
        if end.is_none() && head.bytes.len() <= MAX_HEAD_BYTES {
            return true;
        }
        let Some(end) = end.filter(|end| *end <= MAX_HEAD_BYTES) else {
            self.turn_away(&head.stream, "431 Request Header Fields Too Large");
            return false;
        };
        let rest = head.bytes.split_off(end);
        let Ok(mut text) = String::from_utf8(std::mem::replace(&mut head.bytes, rest)) else {
            self.turn_away(&head.stream, "400 Bad Request");
            return false;
        };
        if self.http() {
            (head.body, head.unread) = body(&text);
            head.chunked = chunked(&text).then(Chunked::default);
            if !self.look_behind(head, &mut text) {
                return false;
            }
            if (head.chunked.is_some() || head.bytes.len() < head.body) && waits_for_word(&text) {
                send_continue(&head.stream);
            }
        }
        head.head = Some(text);
        head.since = self.now;
        head.pace = Pace::new(self.now);
        true
    }

    /// Takes apart the chunks that came. False drops the connection.
    fn take_chunks(&mut self, head: &mut Head) -> bool {
        let Some(chunked) = &mut head.chunked else {
            return true;
        };
        let status = match dechunk(&mut head.bytes, &mut chunked.done) {
            Chunks::More => return true,
            Chunks::Whole => {
                chunked.whole = true;
                return true;
            }
            Chunks::Bad => "400 Bad Request",
            Chunks::TooLarge => "413 Content Too Large",
        };
        self.turn_away(&head.stream, status);
        false
    }

    /// Who asks behind a proxy. The connection then counts for that visitor, so
    /// one cannot take the places of all others. False when it has too many.
    fn look_behind(&mut self, head: &mut Head, text: &mut String) -> bool {
        let seen = self.trust.read(head.ip, text);
        head.seen = Some(seen);
        if seen.forwarded && !seen.proxied && !std::mem::replace(&mut self.told, true) {
            crate::runtime::report(format_args!(
                "A request came with X-Forwarded-For, which counts for nothing here. If your own proxy sent it, start with --trust-proxy and its address"
            ));
        }
        let visitor = seen.visitor();
        if !seen.proxied || self.trust.is_proxy(visitor) {
            return true;
        }
        self.release_ip(std::mem::replace(&mut head.ip, visitor));
        let count = self.ips.entry(visitor).or_default();
        *count += 1;
        let fits = *count <= self.per_ip(visitor);
        if !fits {
            self.turn_away(&head.stream, "503 Service Unavailable");
        }
        fits
    }

    /// Sends what clients have not taken yet.
    fn write_replies(&mut self) -> bool {
        let mut active = false;
        let now = self.now;
        // Storage that never answers does not keep the rest waiting for ever.
        while let Some(i) = self.due.iter().position(|reply| now > reply.until) {
            self.give_up(i);
            active = true;
        }
        'replies: for mut reply in std::mem::take(&mut self.replies) {
            // A file of any size: who falls behind ends now, not when all of
            // it would have been due.
            let steady = reply.rest.as_ref().is_some_and(|rest| rest.steady());
            let late = steady && reply.behind(now) > crate::files::STALL;
            let mut ended = late || now > reply.until;
            let before = reply.taken;
            for _ in 0..16 {
                if ended {
                    break;
                }
                if reply.sent == reply.bytes.len() {
                    // Storage can be slow, and nobody else waits for it.
                    if reply.more()
                        && let Some(files) = &self.files
                    {
                        reply.progress = now;
                        if files.send(()).is_ok() {
                            self.due.push_back(reply);
                            continue 'replies;
                        }
                    }
                    if let Some(kept) = reply.again {
                        if let Some(ip) = reply.ip {
                            self.release_ip(ip);
                        }
                        self.again(reply.stream, kept);
                        active = true;
                        continue 'replies;
                    }
                    let _ = crate::system::end(&reply.stream);
                    ended = true;
                    continue;
                }
                let end = reply.bytes.len().min(reply.sent + CHUNK);
                match Write::write(&mut &reply.stream, &reply.bytes[reply.sent..end]) {
                    Ok(0) => ended = true,
                    Ok(n) => {
                        reply.sent += n;
                        reply.taken += n as u64;
                        reply.progress = now;
                        active = true;
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        ended = now.saturating_sub(reply.progress) > crate::files::STALL;
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => ended = true,
                }
            }
            self.flows |= reply.taken - before >= CHUNK as u64;
            if !ended {
                self.replies.push(reply);
            } else if let Some(ip) = reply.ip {
                active = true;
                self.release_ip(ip);
            }
        }
        active
    }

    /// Room for `size` more bytes that a socket has to send. One whose client
    /// takes too little gives way.
    fn make_socket_room(&mut self, id: u64, size: usize) -> bool {
        let now = self.now;
        let patience = self.pressed[1].patience(now);
        while self.out_total + size > self.limits.share {
            let sockets = self.sockets.iter();
            let full = sockets.filter(|(other, s)| **other != id && !s.out.is_empty());
            let last = full.map(|(other, s)| (s.takes.behind(now), *other)).max();
            match last {
                Some((behind, other)) if behind > patience => self.kill(other, LATER),
                _ => {
                    self.pressed[1].goes_on(now);
                    return false;
                }
            }
        }
        true
    }

    /// Ends a reply that waits for its file.
    fn give_up(&mut self, i: usize) {
        if let Some(ip) = self.due.remove(i).and_then(|reply| reply.ip) {
            self.release_ip(ip);
        }
    }

    /// Room for `size` more bytes of a reply.
    fn make_room(&mut self, size: usize) -> bool {
        let now = self.now;
        let patience = self.pressed[0].patience(now);
        loop {
            let all = self.replies.iter().chain(&self.due);
            let kept: usize = all.map(Reply::kept).sum();
            let kept = kept + self.reading.unwrap_or(0);
            let count = self.replies.len() + self.due.len() + usize::from(self.reading.is_some());
            if count < MAX_REPLIES && kept + size <= self.limits.share {
                return true;
            }
            let last = (0..self.replies.len()).max_by_key(|i| self.replies[*i].behind(now));
            match last {
                Some(i) if self.replies[i].behind(now) > patience => {
                    if let Some(ip) = self.replies.swap_remove(i).ip {
                        self.release_ip(ip);
                    }
                }
                // Those that storage holds up go last, the longest wait first.
                _ if self
                    .due
                    .front()
                    .is_some_and(|reply| now.saturating_sub(reply.progress) > patience) =>
                {
                    self.give_up(0)
                }
                _ => {
                    self.pressed[0].goes_on(now);
                    return false;
                }
            }
        }
    }

    /// One pass. `scan` false skips the sockets, for a host that has been
    /// quiet: new connections are still picked up at once.
    fn tick(&mut self, scan: bool) -> bool {
        self.refresh();
        self.excuse();
        self.passed = self.now;
        self.expire();
        self.arrived = self.received();
        self.unpark();
        self.shed();
        self.shed_message();
        self.pick();
        let mut active = self.read_heads(false);
        active |= self.write_replies();
        self.drain_refused();
        if !scan {
            return active;
        }
        let ids: Vec<u64> = self.sockets.keys().copied().collect();
        let now = self.now;
        for id in ids {
            active |= self.service(id, now);
        }
        // A socket is gone once its close event is delivered.
        let gone: Vec<u64> = self
            .sockets
            .iter()
            .filter(|(_, s)| {
                s.state == State::Dead && s.reported && s.pending.is_empty() && !s.busy
            })
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.sockets.remove(&id);
        }
        active
    }

    /// A plain request whose head is read.
    fn take_ready(&mut self) -> Option<Next> {
        self.refresh();
        // The host thread can be the later one to look after a pause.
        self.excuse();
        self.expire();
        let ready = self.ready.pop_front()?;
        self.press();
        let waited = self.now.saturating_sub(ready.since);
        self.load.waited = self.load.waited.max(waited);
        crate::memory::received(ready.head.capacity() + ready.remainder.capacity());
        Some(Next::Http(ready))
    }

    fn take_socket(&mut self) -> Option<Next> {
        let (id, value) = self.take_event()?;
        Some(Next::Socket(id, value))
    }

    fn take_event(&mut self) -> Option<(u64, Val)> {
        let start = self.cursor;
        let id = self
            .sockets
            .range(start..)
            .chain(self.sockets.range(..start))
            .find(|(_, s)| !s.busy && !s.pending.is_empty())
            .map(|(id, _)| *id)?;
        self.cursor = id.wrapping_add(1);
        let sock = self.sockets.get_mut(&id)?;
        sock.busy = true;
        let event = sock.pending.pop_front()?;
        let handle = Val::Int(id as i64);
        let value = match event {
            Event::Message(data) => {
                crate::memory::received(data.capacity());
                sock.queued -= data.len();
                self.queued = self.queued.saturating_sub(data.len());
                message("data", handle, Val::Str(data.into()))
            }
            Event::Binary(data) => {
                crate::memory::received(data.capacity());
                sock.queued -= data.len();
                self.queued = self.queued.saturating_sub(data.len());
                message("bytes", handle, Val::Bytes(data.into()))
            }
            Event::Close { code, peer } => map([
                ("kind", Val::Str("close".into())),
                ("socket", handle),
                ("code", Val::Int(i64::from(code))),
                ("peer", Val::Bool(peer)),
            ]),
            Event::Timer(key) => map([
                ("kind", Val::Str("timer".into())),
                ("socket", handle),
                ("key", Val::Str(key.into())),
            ]),
        };
        Some((id, value))
    }

    fn service(&mut self, id: u64, now: Time) -> bool {
        let first = self.first == Some(id);
        let kept = self.sockets.get(&id).map_or(0, Sock::kept);
        let crowded = self.crowded(kept, first);
        let queued = self.queued >= self.limits.share;
        let packed = self.packed();
        let Some(sock) = self.sockets.get_mut(&id) else {
            return false;
        };
        if sock.state == State::Dead {
            return false;
        }
        // Not reading it is not the peer's silence.
        if sock.unfinished().is_some() {
            let held = (crowded || sock.pending.len() >= MAX_PENDING || queued)
                && sock
                    .pace
                    .held(packed, &*sock.stream, |more| ends(&sock.input, more));
            let gone = sock.pace.look(now, held);
            sock.active += gone;
            sock.started = sock.started.map(|since| since + gone);
            sock.begun = sock.begun.map(|since| since + gone);
        }
        // Write first, so a close frame leaves before the socket is dropped.
        let before = sock.out.len();
        let mut failed = false;
        while !sock.out.is_empty() {
            match sock.stream.push(sock.out.as_slices().0) {
                Ok(0) => {
                    failed = true;
                    break;
                }
                Ok(n) => {
                    sock.out.drain(..n);
                    if sock.out.is_empty() {
                        sock.out = VecDeque::new();
                    }
                    sock.progress = now;
                    sock.takes.got(n, now);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        let sent = before - sock.out.len();
        let mut active = sent > 0;
        self.out_total = self.out_total.saturating_sub(sent);
        if failed {
            self.kill(id, ABNORMAL);
            return true;
        }
        if !sock.out.is_empty() && now.saturating_sub(sock.progress) > SLOW_READER {
            self.kill(id, POLICY);
            return true;
        }
        if let State::Closing(since) = sock.state
            && (now.saturating_sub(since) > CLOSE_LIMIT
                || sock.out.is_empty()
                    && (sock.peer_closed || now.saturating_sub(since) > CLOSE_WAIT))
        {
            self.kill(id, NORMAL);
            return true;
        }
        if sock
            .started
            .is_some_and(|t| now.saturating_sub(t) > STALLED)
        {
            sock.peer_closed = true;
            sock.input.clear();
            sock.started = None;
            self.begin_close(id, PROTOCOL, false);
            return true;
        }
        if sock.state == State::Open {
            // Not reading because workers are behind is not the peer's silence.
            if sock.pending.len() >= MAX_PENDING || self.queued >= self.limits.share {
                sock.active = now;
            }
            // Only a whole frame is activity, so a trickle of bytes cannot
            // keep a socket alive.
            if now.saturating_sub(sock.active) > sock.idle {
                self.begin_close(id, POLICY, false);
                return true;
            }
            let due: Vec<String> = sock
                .timers
                .iter()
                .filter(|(_, t)| t.at <= now)
                .map(|(k, _)| k.clone())
                .collect();
            for key in due {
                // One event per timer at a time: a slow worker never builds a
                // backlog, and a repeating timer skips the beats it missed.
                if sock
                    .pending
                    .iter()
                    .any(|e| matches!(e, Event::Timer(k) if *k == key))
                {
                    // A repeating timer waits for its next beat instead of
                    // firing again the moment the worker catches up.
                    if let Some(timer) = sock.timers.get_mut(&key)
                        && let Some(every) = timer.every
                    {
                        timer.at = now + every;
                    }
                    continue;
                }
                let Some(timer) = sock.timers.get_mut(&key) else {
                    continue;
                };
                match timer.every {
                    Some(every) => timer.at = now + every,
                    None => {
                        sock.timers.remove(&key);
                    }
                }
                sock.pending.push_back(Event::Timer(key));
                active = true;
            }
        }
        // Most polls find nothing, so probe with a small buffer and only
        // use a large one once a read fills it.
        let mut probe = [0u8; 128];
        let mut wide: Vec<u8> = Vec::new();
        for _ in 0..16 {
            let crowded = self.crowded(self.sockets.get(&id).map_or(0, Sock::kept), first);
            let Some(sock) = self.sockets.get_mut(&id) else {
                break;
            };
            let room = sock.max.max(MAX_CONTROL) + 16;
            // Read only while the worker side has room, and past what all
            // may keep only a little.
            if sock.state == State::Dead
                || crowded
                || sock.input.len() >= room
                || sock.pending.len() >= MAX_PENDING
                || self.queued >= self.limits.share
                || sock.peer_closed
            {
                break;
            }
            let buf: &mut [u8] = if wide.is_empty() {
                &mut probe
            } else {
                &mut wide
            };
            let size = buf.len().min(room - sock.input.len());
            match sock.stream.pull(&mut buf[..size]) {
                Ok(0) => {
                    self.kill(id, ABNORMAL);
                    return true;
                }
                Ok(n) => {
                    sock.input.extend_from_slice(&buf[..n]);
                    sock.pace.got(n, now);
                    self.arrived += n;
                    active = true;
                    if wide.is_empty() && n == probe.len() {
                        wide = vec![0u8; 16 * 1024];
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.kill(id, ABNORMAL);
                    return true;
                }
            }
            self.decode(id);
        }
        active | self.decode(id)
    }

    /// Turns buffered bytes into events and replies.
    fn decode(&mut self, id: u64) -> bool {
        let mut active = false;
        loop {
            let Some(sock) = self.sockets.get_mut(&id) else {
                return active;
            };
            if sock.state == State::Dead
                || sock.peer_closed
                || sock.pending.len() >= MAX_PENDING
                || self.queued >= self.limits.share
            {
                break;
            }
            match parse(&sock.input, sock.max) {
                Parsed::Need => {
                    // A partial frame must finish in time.
                    if sock.input.is_empty() {
                        sock.started = None;
                    } else if sock.started.is_none() {
                        if sock.begun.is_none() {
                            sock.pace = Pace::new(self.now);
                        }
                        sock.started = Some(self.now);
                    }
                    break;
                }
                Parsed::Fail(code) => {
                    sock.input.clear();
                    sock.started = None;
                    sock.peer_closed = true;
                    self.begin_close(id, code, false);
                    return true;
                }
                Parsed::Frame {
                    fin,
                    opcode,
                    payload,
                    used,
                } => {
                    sock.input.drain(..used);
                    // An idle socket keeps no room for the message it had.
                    if sock.input.is_empty() {
                        sock.input = Vec::new();
                    }
                    sock.started = None;
                    sock.active = self.now;
                    active = true;
                    self.handle(id, fin, opcode, payload);
                }
            }
        }
        active
    }

    fn handle(&mut self, id: u64, fin: bool, opcode: u8, payload: Vec<u8>) {
        let Some(sock) = self.sockets.get_mut(&id) else {
            return;
        };
        let closing = sock.state != State::Open;
        match opcode {
            9 => {
                if !closing && sock.out.len() < MAX_OUT && self.out_total < self.limits.share {
                    let bytes = frame(10, &payload);
                    let mut total = self.out_total;
                    sock.queue(bytes, &mut total, self.now);
                    self.out_total = total;
                }
            }
            10 => {}
            8 => {
                let code = match payload.len() {
                    0 => Ok(1005),
                    1 => Err(PROTOCOL),
                    _ => {
                        let code = u16::from_be_bytes([payload[0], payload[1]]);
                        if !valid_close_code(code) {
                            Err(PROTOCOL)
                        } else if std::str::from_utf8(&payload[2..]).is_err() {
                            Err(BAD_DATA)
                        } else {
                            Ok(code)
                        }
                    }
                };
                sock.peer_closed = true;
                sock.input.clear();
                if closing {
                    return;
                }
                match code {
                    // Echo the peer's code, and report it.
                    Ok(code) => {
                        self.begin_close(id, if code == 1005 { NORMAL } else { code }, true)
                    }
                    Err(code) => self.begin_close(id, code, false),
                }
            }
            _ if closing => {}
            2 if !sock.binary => {
                sock.input.clear();
                sock.peer_closed = true;
                self.begin_close(id, UNSUPPORTED, false);
            }
            0..=2 => {
                if (opcode == 0) != sock.fragmenting
                    || sock.fragments.len() + payload.len() > sock.max
                {
                    let code = if (opcode == 0) != sock.fragmenting {
                        PROTOCOL
                    } else {
                        TOO_BIG
                    };
                    sock.input.clear();
                    sock.peer_closed = true;
                    self.begin_close(id, code, false);
                    return;
                }
                if opcode != 0 {
                    sock.binary_message = opcode == 2;
                }
                sock.fragments.extend_from_slice(&payload);
                sock.fragmenting = !fin;
                if !fin && sock.begun.is_none() {
                    sock.pace = Pace::new(self.now);
                }
                sock.begun = if fin {
                    None
                } else {
                    sock.begun.or(Some(self.now))
                };
                if !fin {
                    return;
                }
                let bytes = std::mem::take(&mut sock.fragments);
                if sock.binary_message {
                    sock.queued += bytes.len();
                    self.queued += bytes.len();
                    sock.pending.push_back(Event::Binary(bytes));
                    return;
                }
                match String::from_utf8(bytes) {
                    Ok(text) => {
                        sock.queued += text.len();
                        self.queued += text.len();
                        sock.pending.push_back(Event::Message(text));
                    }
                    Err(_) => {
                        sock.input.clear();
                        sock.peer_closed = true;
                        self.begin_close(id, BAD_DATA, false);
                    }
                }
            }
            _ => {}
        }
    }
}

// Standard base64, for the handshake only.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The 16 bytes behind a canonical Sec-WebSocket-Key.
fn key_bytes(key: &str) -> Option<[u8; 16]> {
    if key.len() != 24 || !key.ends_with("==") {
        return None;
    }
    let mut bits = 0u32;
    let mut count = 0;
    let mut out = Vec::new();
    for b in key[..22].bytes() {
        let value = ALPHABET.iter().position(|&a| a == b)? as u32;
        bits = bits << 6 | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    // The last character carries four spare bits that must be zero.
    if bits != 0 {
        return None;
    }
    out.try_into().ok()
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend(((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut out = [0u8; 20];
    for (chunk, word) in out.chunks_mut(4).zip(h) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// The handshake fields of one upgrade request.
struct Handshake {
    key: String,
    origin: Option<String>,
}

/// Header fields that may repeat. Everything the upgrade, the origin check or
/// the framing depends on may not.
fn repeatable(name: &str) -> bool {
    !(matches!(
        name,
        "host" | "origin" | "upgrade" | "content-length" | "transfer-encoding"
    ) || name.starts_with("sec-websocket-"))
}

/// Checks a request head for a WebSocket upgrade. Anything unexpected is a
/// refusal with no side effect, never a guess: this is the whole of "no valid
/// headers, no upgrade".
fn handshake(head: &str) -> Option<Handshake> {
    let (head, tail) = head.split_once("\r\n\r\n")?;
    if !tail.is_empty() || head.len() > 64 * 1024 {
        return None;
    }
    // A bare CR, LF or NUL inside a line could hide a second header.
    if head.contains('\0') || head.replace("\r\n", "").contains(['\r', '\n']) {
        return None;
    }
    let mut lines = head.split("\r\n");
    let mut line = lines.next()?.split(' ');
    let (method, target, version) = (line.next()?, line.next()?, line.next()?);
    if method != "GET" || !target.starts_with('/') || version != "HTTP/1.1" || line.next().is_some()
    {
        return None;
    }
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for field in lines {
        let (name, value) = field.split_once(':')?;
        let name = name.to_ascii_lowercase();
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        {
            return None;
        }
        let value = value.trim_matches([' ', '\t']);
        match seen.get_mut(&name) {
            None => {
                seen.insert(name, value.to_owned());
            }
            // A proxy may add a second line of a list field, such as
            // `X-Forwarded-For`, `Cookie` or `Connection`. The fields that
            // decide the upgrade, the request's identity or its framing
            // must appear once, or the two readers could disagree.
            Some(old) if repeatable(&name) => {
                old.push_str(", ");
                old.push_str(value);
            }
            Some(_) => return None,
        }
    }
    // A body or a second framing rule could smuggle a request.
    if seen.contains_key("transfer-encoding")
        || seen.get("content-length").is_some_and(|v| v != "0")
        || !seen.contains_key("host")
    {
        return None;
    }
    let tokens = |name: &str| -> Vec<String> {
        seen.get(name)
            .map(|v| {
                v.split(',')
                    .map(|t| t.trim().to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or_default()
    };
    if tokens("upgrade") != ["websocket"]
        || !tokens("connection").iter().any(|t| t == "upgrade")
        || seen.get("sec-websocket-version").map(String::as_str) != Some("13")
    {
        return None;
    }
    let key = seen.get("sec-websocket-key")?;
    key_bytes(key)?;
    Some(Handshake {
        key: key.clone(),
        origin: seen.get("origin").cloned(),
    })
}

fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{key}{GUID}").as_bytes()))
}

/// Why an upgrade did not happen, as an HTTP status for the caller.
const BAD_REQUEST: i64 = 400;
const FORBIDDEN: i64 = 403;
const CONFLICT: i64 = 409;
const UNAVAILABLE: i64 = 503;

pub fn http(head: Val) -> Val {
    map([("kind", Val::Str("http".into())), ("head", head)])
}

fn map(pairs: impl IntoIterator<Item = (&'static str, Val)>) -> Val {
    Val::Map(Shared::new(
        pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    ))
}

/// A `message` event carries text in `data` or, on a binary socket, `bytes`.
fn message(field: &'static str, socket: Val, payload: Val) -> Val {
    map([
        ("kind", Val::Str("message".into())),
        ("socket", socket),
        (field, payload),
    ])
}

fn text<'a>(options: &'a crate::values::Entries, name: &str) -> Checked<Option<&'a str>> {
    match options.get(name) {
        None | Some(Val::Null) => Ok(None),
        Some(Val::Str(s)) => Ok(Some(s)),
        Some(_) => Err("KS_TYPE"),
    }
}

fn number(options: &crate::values::Entries, name: &str) -> Checked<Option<i64>> {
    match options.get(name) {
        None | Some(Val::Null) => Ok(None),
        Some(Val::Int(n)) => Ok(Some(*n)),
        Some(_) => Err("KS_TYPE"),
    }
}

fn strings(options: &crate::values::Entries, name: &str, limit: usize) -> Checked<Vec<String>> {
    match options.get(name) {
        None | Some(Val::Null) => Ok(Vec::new()),
        Some(Val::List(items)) => {
            if items.len() > limit {
                return Err(LIMIT);
            }
            items
                .iter()
                .map(|v| match v {
                    Val::Str(s) => Ok(s.to_string()),
                    _ => Err("KS_TYPE"),
                })
                .collect()
        }
        Some(_) => Err("KS_TYPE"),
    }
}

impl Sockets {
    fn lock(&self) -> MutexGuard<'_, Table> {
        self.0.lock()
    }

    /// The next event for a socket with no event running. Marks the socket
    /// busy until `release`, so one socket's events run in order.
    pub fn event(&self) -> Option<(u64, Val)> {
        self.lock().take_event()
    }

    /// The next piece of work, waiting up to `time` for it. A worker that
    /// waits here holds no connection, and waking is by notification, not by
    /// polling.
    /// Without `sockets` only a plain request will do.
    pub fn next(&self, time: Duration, sockets: bool) -> Option<Next> {
        let until = Instant::now() + time;
        // This worker is done with what it had. Another host's is dropped here.
        let own = |ended: &Running| ended.inner.as_ptr() == Arc::as_ptr(&self.0);
        let ended = RUNS.take().filter(own);
        let mut table = self.lock();
        if let Some(ended) = ended {
            ended.end(&mut table);
        }
        let now = table.now;
        if let Some(load) = table.load.report(now) {
            drop(table);
            crate::runtime::report(format_args!(
                "Requests turned away: {}, longest wait {} ms, longest run {} ms, busy workers {}",
                load.late,
                load.waited.as_millis(),
                load.ran.as_millis(),
                load.busy
            ));
            table = self.lock();
        }
        loop {
            #[cfg(feature = "ide")]
            if table.paused {
                table = self.rest(table, Duration::from_millis(20));
                continue;
            } else if crate::reload::turned() {
                return Some(Next::Turned);
            }
            table.turn = !table.turn;
            if !table.heads.is_empty() {
                table.refresh();
                table.read_heads(true);
                if table.unseen(true) || table.overdue() {
                    self.0.wake.notify_all();
                }
            }
            // Short of memory it waits for others to end, but not longer than
            // `time`: sockets free memory only when somebody takes their
            // messages. With no other it goes on at once.
            let short = table.load.active > 0 && crate::memory::full();
            let work = if short && Instant::now() < until {
                None
            } else if !sockets {
                table.take_ready()
            } else if table.turn {
                table.take_ready().or_else(|| table.take_socket())
            } else {
                table.take_socket().or_else(|| table.take_ready())
            };
            if let Some(mut work) = work {
                table.load.active += 1;
                RUNS.set(Some(Running {
                    inner: Arc::downgrade(&self.0),
                    since: table.now,
                }));
                if let Next::Http(ready) = &mut work {
                    ready.claim = Some(Claim {
                        inner: Arc::clone(&self.0),
                        ip: ready.ip,
                    });
                }
                return Some(work);
            }
            let mut left = until.checked_duration_since(Instant::now())?;
            if short {
                left = left.min(Duration::from_millis(20));
            }
            // Whoever is not here yet needs somebody who looks.
            if table.unseen(false) {
                self.0.wake.notify_all();
            }
            table = self.rest(table, left);
        }
    }

    /// Waits for work, at most this long.
    fn rest<'a>(&self, mut table: MutexGuard<'a, Table>, time: Duration) -> MutexGuard<'a, Table> {
        table.resting += 1;
        let woken = self.0.ready.wait_timeout(table, time);
        let mut table = woken.unwrap_or_else(|e| e.into_inner()).0;
        table.resting -= 1;
        table
    }

    /// Does this while no worker has a request. One that takes longer than a
    /// request may is not waited for. Open sockets belong to the program that
    /// opened them, so their pages connect again.
    #[cfg(feature = "ide")]
    pub fn between(&self, act: impl FnOnce()) {
        let until = Instant::now() + Duration::from_secs(6);
        let mut table = self.lock();
        table.paused = true;
        while table.load.active > 0 && Instant::now() < until {
            table = self.rest(table, Duration::from_millis(5));
        }
        act();
        table.refresh();
        let open: Vec<u64> = table.sockets.keys().copied().collect();
        for id in open {
            table.begin_close(id, RESTART, false);
        }
        table.paused = false;
        drop(table);
        self.0.ready.notify_all();
        self.0.wake.notify_all();
    }

    /// Hands the listener to the host, which then accepts connections and reads
    /// whole requests without any worker waiting on one. `delimiter` ends a
    /// head. Later calls only check that they mean the same.
    pub fn attach(&self, listener: &TcpListener, loopback: bool, delimiter: &str) -> Checked<()> {
        let mut table = self.lock();
        if table.listener.is_some() {
            return if table.delimiter == delimiter.as_bytes() {
                Ok(())
            } else {
                Err("KS_STREAM")
            };
        }
        table.limits.share = MAX_KEPT.min(crate::memory::part());
        let copy = listener.try_clone().map_err(|_| "KS_IO")?;
        copy.set_nonblocking(false).map_err(|_| "KS_IO")?;
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            // Connections take these from their listener. What the system
            // buffers for a slow client is memory of this container too.
            let size = (table.limits.share / 512).clamp(16 << 10, 64 << 10);
            crate::meter::buffers(copy.as_raw_fd(), size);
        }
        table.loopback = loopback;
        table.delimiter = delimiter.as_bytes().to_vec();
        self.start(&mut table)?;
        let inner = Arc::downgrade(&self.0);
        thread::Builder::new()
            .name("kscript-accept".into())
            .spawn(move || accept(copy, inner))
            .map_err(|_| "KS_RESOURCE_LIMIT")?;
        // Only now: another worker that finds it waits for these threads.
        table.listener = Some(listener.try_clone().map_err(|_| "KS_IO")?);
        drop(table);
        self.0.wake.notify_all();
        Ok(())
    }

    /// Sends the rest of a reply, and gives the connection's place back when
    /// that is done. It comes back when there is no room.
    pub fn reply(&self, unsent: Unsent) -> Option<Unsent> {
        let mut table = self.lock();
        let next = if unsent.rest.is_some() { CHUNK } else { 0 };
        if self.start(&mut table).is_err()
            || next > 0 && self.start_files(&mut table).is_err()
            || !table.make_room(unsent.bytes.capacity().max(next))
        {
            drop(table);
            return Some(unsent);
        }
        let Unsent {
            again,
            stream,
            claim,
            bytes,
            rest,
        } = unsent;
        let size = bytes.len() as u64;
        let allowance = match &rest {
            Some(rest) => rest.allowance(size),
            None => crate::files::allowance(size),
        };
        crate::memory::sent(bytes.capacity());
        // The table gives the place back from here on.
        let ip = claim.as_ref().map(|claim| claim.ip);
        if let Some(ip) = ip {
            *table.ips.entry(ip).or_default() += 1;
        }
        let now = table.now;
        table.replies.push(Reply {
            again,
            stream,
            ip,
            bytes,
            sent: 0,
            taken: 0,
            rest,
            since: now,
            until: now + allowance,
            progress: now,
        });
        drop(table);
        drop(claim);
        self.0.wake.notify_all();
        None
    }

    /// Reads a large body into its file on a thread of its own. The request
    /// then waits for a worker as if it had just arrived. Without a place for
    /// it the caller has it back.
    pub fn receive(&self, upload: Upload) -> Checked<Option<Upload>> {
        let ip = upload.claim.as_ref().map(|claim| claim.ip);
        let place = ip.and_then(|ip| self.lock().upload_place(ip));
        let Some(place) = place else {
            return Ok(Some(upload));
        };
        let sockets = self.clone();
        let read = move || {
            let Upload {
                stream,
                head,
                claim,
                incoming,
                seen,
            } = upload;
            if incoming.begun.is_empty() && waits_for_word(&head) {
                send_continue(&stream);
            }
            let done = incoming.receive(&stream);
            let _ = stream.set_nonblocking(true);
            let mut table = sockets.lock();
            table.refresh();
            match (done, ip) {
                (Ok(mut body), Some(ip)) => {
                    body.holds(place);
                    // The table gives the place back from here on.
                    *table.ips.entry(ip).or_default() += 1;
                    let since = table.now;
                    table.ready.push_back(Ready {
                        keep: None,
                        stream,
                        head,
                        remainder: Vec::new(),
                        claim: None,
                        unread: false,
                        body: Some(body),
                        seen,
                        ip,
                        since,
                    });
                }
                (Err("KS_STREAM"), _) => {}
                (Err("KS_TIMEOUT"), _) => table.turn_away(&stream, "408 Request Timeout"),
                _ => table.turn_away(&stream, "500 Internal Server Error"),
            }
            let resting = table.resting > 0;
            drop(table);
            drop(claim);
            if resting {
                sockets.0.ready.notify_all();
            }
            sockets.0.wake.notify_all();
        };
        let thread = thread::Builder::new().name("kscript-upload".into());
        thread.spawn(read).map_err(|_| "KS_IO")?;
        Ok(None)
    }

    /// Takes back a connection whose reply is out, for its next request.
    pub fn again(&self, stream: TcpStream, claim: Option<Claim>, kept: Kept) {
        // Its own place first, or it would count twice.
        drop(claim);
        if stream.set_nonblocking(true).is_err() {
            return;
        }
        let mut table = self.lock();
        table.refresh();
        table.again(stream, kept);
        drop(table);
        self.0.wake.notify_all();
    }

    /// Reads and drops what a client still sends after its reply, for a
    /// moment. Without that it would see a reset and not the reply.
    pub fn linger(&self, stream: TcpStream) {
        let mut table = self.lock();
        if table.refused.len() < MAX_REFUSED {
            table.refresh();
            let now = table.now;
            table.refused.push((stream, now));
            drop(table);
            self.0.wake.notify_all();
        }
    }

    /// What a test lets the host keep.
    #[cfg(all(test, not(windows)))]
    pub fn keep(&self, share: usize) {
        self.lock().limits.share = share;
    }

    pub fn attached(&self) -> bool {
        self.lock().listener.is_some()
    }

    /// The proxies to believe about who asks.
    pub fn trust(&self, trust: crate::proxy::Trust) {
        self.lock().trust = trust;
    }

    /// Sets the operator's limits, each in whole seconds or a count. Each is
    /// already checked against its range by the caller.
    pub fn configure(&self, idle: Option<u64>, head: Option<u64>, per_ip: Option<u64>) {
        let mut table = self.lock();
        if let Some(seconds) = idle {
            table.limits.idle = Duration::from_secs(seconds.min(MAX_IDLE));
        }
        if let Some(seconds) = head {
            table.limits.head = Duration::from_secs(seconds.min(MAX_HEAD_SECONDS));
        }
        if let Some(count) = per_ip {
            table.limits.per_ip = Some(usize::try_from(count).unwrap_or(usize::MAX));
        }
    }

    /// The host thread, once. A hand-driven clock has no thread: the test
    /// client ticks the table itself.
    fn start(&self, table: &mut Table) -> Checked<()> {
        if table.reactor || table.clock.0.manual {
            return Ok(());
        }
        let inner = Arc::clone(&self.0);
        thread::Builder::new()
            .name("kscript-sockets".into())
            .spawn(move || reactor(inner))
            .map_err(|_| "KS_RESOURCE_LIMIT")?;
        table.reactor = true;
        Ok(())
    }

    /// A thread of its own reads files, once there is one to send.
    fn start_files(&self, table: &mut Table) -> Checked<()> {
        if table.files.is_none() {
            let (files, due) = std::sync::mpsc::channel();
            let inner = Arc::downgrade(&self.0);
            thread::Builder::new()
                .name("kscript-files".into())
                .spawn(move || read_files(&due, &inner))
                .map_err(|_| "KS_RESOURCE_LIMIT")?;
            table.files = Some(files);
        }
        Ok(())
    }

    /// The upgrading request failed: close with 1011 and deliver nothing
    /// that arrived meanwhile.
    pub fn fail(&self, id: u64) {
        let mut guard = self.lock();
        let table = &mut *guard;
        let Some(sock) = table.sockets.get_mut(&id) else {
            return;
        };
        sock.input.clear();
        sock.peer_closed = true;
        for event in sock.pending.drain(..) {
            let size = match event {
                Event::Message(text) => text.len(),
                Event::Binary(bytes) => bytes.len(),
                Event::Close { .. } | Event::Timer(_) => 0,
            };
            table.queued = table.queued.saturating_sub(size);
        }
        sock.queued = 0;
        table.begin_close(id, 1011, false);
    }

    /// Lets the socket's next event run.
    pub fn release(&self, id: u64) {
        let mut table = self.lock();
        if let Some(sock) = table.sockets.get_mut(&id) {
            sock.busy = false;
        }
        let resting = table.resting > 0;
        drop(table);
        if resting {
            self.0.ready.notify_all();
        }
    }

    /// Waits for the reader thread to queue something.
    pub fn wait(&self, time: Duration) {
        drop(self.rest(self.lock(), time));
    }

    /// Checks the head again and registers the socket. A refusal is a status
    /// for the caller to send over HTTP, and takes nothing from the table.
    pub fn upgrade(
        &self,
        stream: &TcpStream,
        seen: Option<crate::proxy::Seen>,
        remainder: Vec<u8>,
        head: &str,
        options: &crate::values::Entries,
    ) -> Checked<Val> {
        let ip = match seen {
            Some(seen) if seen.proxied => seen.visitor(),
            _ => stream.peer_addr().map_err(|_| "KS_IO")?.ip(),
        };
        let copy = stream.try_clone().map_err(|_| "KS_IO")?;
        copy.set_nonblocking(true).map_err(|_| "KS_IO")?;
        let _ = copy.set_nodelay(true);
        crate::memory::sent(remainder.capacity());
        self.register(Box::new(copy), ip, remainder, head, options)
    }

    /// `upgrade` for any connection that is a `Transport`.
    fn register(
        &self,
        link: Box<dyn Transport>,
        ip: IpAddr,
        remainder: Vec<u8>,
        head: &str,
        options: &crate::values::Entries,
    ) -> Checked<Val> {
        let refuse = |status: i64| Ok(map([("socket", Val::Null), ("status", Val::Int(status))]));
        let max = match number(options, "maxMessage")? {
            None => DEFAULT_MESSAGE,
            Some(n) if (1..=MAX_MESSAGE as i64).contains(&n) => n as usize,
            Some(_) => return Err(LIMIT),
        };
        let name = text(options, "name")?.map(str::to_owned);
        if name.as_deref().is_some_and(|n| !tag(n)) {
            return Err(ARGUMENT);
        }
        let replace = matches!(options.get("replace"), Some(Val::Bool(true)));
        let labels = strings(options, "labels", MAX_LABELS)?;
        if labels.iter().any(|l| !tag(l)) {
            return Err(ARGUMENT);
        }
        let origins = strings(options, "origins", 64)?;
        // Binary messages are refused (1003) unless the app asks for them.
        let binary = match options.get("binary") {
            None | Some(Val::Null) => false,
            Some(Val::Bool(on)) => *on,
            Some(_) => return Err("KS_TYPE"),
        };
        // An app may shorten the host's idle limit for its sockets, never
        // lengthen it.
        let wanted = match number(options, "idle")? {
            None => None,
            Some(n) if (MIN_TIMER as i64..=MAX_TIMER as i64).contains(&n) => {
                Some(Duration::from_millis(n as u64))
            }
            Some(_) => return Err(LIMIT),
        };
        let Some(shake) = handshake(head) else {
            return refuse(BAD_REQUEST);
        };
        // A browser request carries Origin and is refused unless listed.
        if let Some(origin) = &shake.origin
            && !origins.contains(origin)
        {
            return refuse(FORBIDDEN);
        }
        let mut table = self.lock();
        if table.sockets.len() >= MAX_SOCKETS || table.sockets_of(ip) >= table.per_ip(ip) {
            return refuse(UNAVAILABLE);
        }
        let idle = match wanted {
            Some(time) if time > table.limits.idle => return Err(LIMIT),
            Some(time) => time,
            None => table.limits.idle,
        };
        let taken = name.as_ref().and_then(|n| table.names.get(n).copied());
        if taken.is_some() && !replace {
            return refuse(CONFLICT);
        }
        self.start(&mut table)?;
        if let Some(old) = taken {
            table.end(old, POLICY, "");
            if let Some(name) = &name {
                table.names.remove(name);
            }
        }
        // Unguessable handles: a stale or forged integer reaches nothing.
        let hasher = RandomState::new();
        let id = loop {
            table.counter += 1;
            let id = hasher.hash_one(table.counter) >> 2;
            if id != 0 && !table.sockets.contains_key(&id) {
                break id;
            }
        };
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            accept_key(&shake.key)
        );
        let mut sock = Sock {
            stream: link,
            ip,
            max,
            input: remainder,
            fragments: Vec::new(),
            fragmenting: false,
            binary,
            binary_message: false,
            out: VecDeque::new(),
            progress: table.now,
            takes: Pace::new(table.now),
            started: None,
            begun: None,
            pace: Pace::new(table.now),
            active: table.now,
            idle,
            timers: BTreeMap::new(),
            name: name.clone(),
            labels,
            pending: VecDeque::new(),
            queued: 0,
            busy: true,
            state: State::Open,
            peer_closed: false,
            reported: false,
        };
        let mut total = table.out_total;
        sock.queue(response.into_bytes(), &mut total, table.now);
        table.out_total = total;
        if let Some(name) = name {
            table.names.insert(name, id);
        }
        table.sockets.insert(id, sock);
        drop(table);
        self.0.wake.notify_all();
        Ok(map([("socket", Val::Int(id as i64))]))
    }

    /// `send`, `close` and `closeAll`. The reach is one handle, one claimed
    /// name or a label for closing. There is no broadcast.
    pub fn command(
        &self,
        op: &str,
        options: &crate::values::Entries,
        deadline: Instant,
    ) -> Checked<Val> {
        Ok(match self.act_by(op, options, deadline)? {
            Val::Bool(ok) => map([("ok", Val::Bool(ok))]),
            Val::Int(count) => map([("count", Val::Int(count))]),
            other => other,
        })
    }

    #[cfg(test)]
    fn act(&self, op: &str, options: &crate::values::Entries) -> Checked<Val> {
        self.act_by(op, options, Instant::now() + Duration::from_secs(60))
    }

    fn act_by(
        &self,
        op: &str,
        options: &crate::values::Entries,
        deadline: Instant,
    ) -> Checked<Val> {
        if !matches!(
            op,
            "send" | "close" | "closeAll" | "timer" | "cancelTimer" | "idle"
        ) {
            return Err(ARGUMENT);
        }
        let mut table = self.lock();
        if op == "closeAll" {
            let label = text(options, "label")?.ok_or(ARGUMENT)?;
            let code = app_close_code(number(options, "code")?.unwrap_or(1000))?;
            let reason = app_reason(options)?;
            let ids: Vec<u64> = table
                .sockets
                .iter()
                .filter(|(_, s)| s.state == State::Open && s.labels.iter().any(|l| l == label))
                .map(|(id, _)| *id)
                .collect();
            for id in &ids {
                table.end(*id, code, reason);
            }
            drop(table);
            self.0.wake.notify_all();
            return Ok(Val::Int(ids.len() as i64));
        }
        let id = match (number(options, "socket")?, text(options, "name")?) {
            (Some(id), None) => u64::try_from(id).map_err(|_| ARGUMENT)?,
            (None, Some(name)) => match table.names.get(name) {
                Some(id) => *id,
                None => return Ok(Val::Bool(false)),
            },
            _ => return Err(ARGUMENT),
        };
        let open = table
            .sockets
            .get(&id)
            .is_some_and(|s| s.state == State::Open);
        if !open {
            return Ok(Val::Bool(false));
        }
        match op {
            "send" => {
                // Exactly one of `text` and `bytes`. Bytes go only to a
                // socket that asked for binary messages.
                let (opcode, data) = match (options.get("text"), options.get("bytes")) {
                    (Some(Val::Str(text)), None) => (1, text.as_bytes()),
                    (None, Some(Val::Bytes(bytes))) => {
                        if !table.sockets[&id].binary {
                            return Err(ARGUMENT);
                        }
                        (2, &bytes[..])
                    }
                    (Some(_), Some(_)) => return Err(ARGUMENT),
                    _ => return Err("KS_TYPE"),
                };
                if data.len() > MAX_MESSAGE {
                    return Err(LIMIT);
                }
                let bytes = frame(opcode, data);
                let size = bytes.len();
                if size > table.limits.share || table.sockets[&id].out.len() + size > MAX_OUT {
                    return Err(LIMIT);
                }
                // Those furthest behind give way soon.
                let until = Instant::now() + crate::system::ROOM;
                while !table.make_socket_room(id, size) {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err("KS_TIMEOUT");
                    }
                    if table.clock.0.manual || now >= until {
                        return Err(LIMIT);
                    }
                    drop(table);
                    thread::sleep(POLL_MAX.min(deadline - now));
                    table = self.lock();
                    // It can be gone by now, or have got more from others.
                    let Some(sock) = table.sockets.get(&id) else {
                        return Ok(Val::Bool(false));
                    };
                    if sock.state != State::Open {
                        return Ok(Val::Bool(false));
                    }
                    if sock.out.len() + size > MAX_OUT {
                        return Err(LIMIT);
                    }
                }
                let now = table.now;
                let mut total = table.out_total;
                let sock = table.sockets.get_mut(&id).unwrap();
                sock.queue(bytes, &mut total, now);
                table.out_total = total;
                drop(table);
                self.0.wake.notify_all();
                Ok(Val::Bool(true))
            }
            "close" => {
                let code = app_close_code(number(options, "code")?.unwrap_or(1000))?;
                let reason = app_reason(options)?;
                table.end(id, code, reason);
                drop(table);
                self.0.wake.notify_all();
                Ok(Val::Bool(true))
            }
            // One timer per key on a socket: setting it again replaces it.
            // `after` is the first delay and `every` repeats it. Both are
            // milliseconds, from the host's own clock.
            "timer" => {
                let key = text(options, "key")?.filter(|k| tag(k)).ok_or(ARGUMENT)?;
                let delay = |name: &str| -> Checked<Option<Duration>> {
                    match number(options, name)? {
                        None => Ok(None),
                        Some(n) if (MIN_TIMER as i64..=MAX_TIMER as i64).contains(&n) => {
                            Ok(Some(Duration::from_millis(n as u64)))
                        }
                        Some(_) => Err(LIMIT),
                    }
                };
                let (after, every) = (delay("after")?, delay("every")?);
                let Some(first) = after.or(every) else {
                    return Err(ARGUMENT);
                };
                let now = table.now;
                let sock = table.sockets.get_mut(&id).unwrap();
                if !sock.timers.contains_key(key) && sock.timers.len() >= MAX_TIMERS {
                    return Err(LIMIT);
                }
                // A replaced timer's waiting event goes with it.
                sock.pending
                    .retain(|e| !matches!(e, Event::Timer(k) if k == key));
                sock.timers.insert(
                    key.to_owned(),
                    Timer {
                        at: now + first,
                        every,
                    },
                );
                drop(table);
                self.0.wake.notify_all();
                Ok(Val::Bool(true))
            }
            "cancelTimer" => {
                let key = text(options, "key")?.ok_or(ARGUMENT)?;
                let sock = table.sockets.get_mut(&id).unwrap();
                let queued = sock.pending.len();
                sock.pending
                    .retain(|e| !matches!(e, Event::Timer(k) if k == key));
                // True when a timer or its waiting event was there to stop.
                let stopped = sock.timers.remove(key).is_some() || sock.pending.len() < queued;
                Ok(Val::Bool(stopped))
            }
            // The silence allowed on this socket, from now. Never longer than
            // the host's limit.
            "idle" => {
                let ms = number(options, "after")?.ok_or(ARGUMENT)?;
                if !(MIN_TIMER as i64..=MAX_TIMER as i64).contains(&ms) {
                    return Err(LIMIT);
                }
                let time = Duration::from_millis(ms as u64);
                if time > table.limits.idle {
                    return Err(LIMIT);
                }
                let now = table.now;
                let sock = table.sockets.get_mut(&id).unwrap();
                sock.idle = time;
                sock.active = now;
                Ok(Val::Bool(true))
            }
            _ => Err(ARGUMENT),
        }
    }
}

/// Whether the client holds its body back until it is asked for it, as curl
/// does for a large one.
fn waits_for_word(head: &str) -> bool {
    head.lines().skip(1).any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.eq_ignore_ascii_case("expect") && value.trim().eq_ignore_ascii_case("100-continue")
        })
    })
}

/// Asks for that body. The connection has sent nothing yet, so the line fits.
/// A client that does not get it sends the body after a while anyway.
fn send_continue(mut stream: &TcpStream) {
    let _ = stream.write(b"HTTP/1.1 100 Continue\r\n\r\n");
}

/// Whether the host takes the chunks of this request apart. Only the plain form
/// counts: one `Transfer-Encoding: chunked`, no `Content-Length`, no `Upgrade`,
/// no other `Expect` and no bare line break. Every other request with
/// `Transfer-Encoding` goes to the program as it is, which refuses it.
fn chunked(head: &str) -> bool {
    let Some(head) = head.strip_suffix("\r\n\r\n") else {
        return false;
    };
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or_default();
    if first.starts_with("GET ")
        || first.starts_with("HEAD ")
        || !first.ends_with(" HTTP/1.1")
        || first.contains(['\r', '\n'])
    {
        return false;
    }
    let mut encodings = 0;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return false;
        };
        if line.contains(['\r', '\n']) || line.starts_with([' ', '\t']) {
            return false;
        }
        let value = value.trim_matches([' ', '\t']);
        let is = |other: &str| name.eq_ignore_ascii_case(other);
        if is("transfer-encoding") {
            encodings += 1;
            if !value.eq_ignore_ascii_case("chunked") {
                return false;
            }
        } else if is("content-length")
            || is("upgrade")
            || is("expect") && !value.eq_ignore_ascii_case("100-continue")
        {
            return false;
        }
    }
    encodings == 1
}

enum Chunks {
    More,
    Whole,
    Bad,
    TooLarge,
}

/// Takes apart the chunks that are in. `bytes[..*done]` is the body so far, and
/// what follows it is as it came. A size is up to eight hex digits and nothing
/// else, and after the last chunk comes one empty line and no more: no
/// extensions, no trailers, no bare line breaks.
fn dechunk(bytes: &mut Vec<u8>, done: &mut usize) -> Chunks {
    let mut at = *done;
    let state = loop {
        let rest = &bytes[at..];
        let Some(end) = rest.iter().take(10).position(|b| *b == b'\n') else {
            break if rest.len() < 10 {
                Chunks::More
            } else {
                Chunks::Bad
            };
        };
        let size = rest[..end]
            .strip_suffix(b"\r")
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| usize::from_str_radix(digits, 16).ok());
        let Some(size) = size else {
            break Chunks::Bad;
        };
        let from = end + 1;
        if size == 0 {
            break match &rest[from..] {
                b"\r\n" => Chunks::Whole,
                after if b"\r\n".starts_with(after) => Chunks::More,
                _ => Chunks::Bad,
            };
        }
        if size > crate::values::MAX_BYTES - *done {
            break Chunks::TooLarge;
        }
        let Some(after) = rest.get(from + size..from + size + 2) else {
            break Chunks::More;
        };
        if after != b"\r\n" {
            break Chunks::Bad;
        }
        bytes.copy_within(at + from..at + from + size, *done);
        *done += size;
        at += from + size + 2;
    };
    match state {
        Chunks::Whole => bytes.truncate(*done),
        _ => drop(bytes.drain(*done..at)),
    }
    state
}

/// The head of a chunked request once its body is whole: its length takes the
/// place of the encoding, so a program reads it as any other.
fn sized(head: &str, length: usize) -> String {
    let mut out = String::with_capacity(head.len() + 8);
    for line in head.split_inclusive("\r\n") {
        let encoding = line
            .split_once(':')
            .is_some_and(|(name, _)| name.eq_ignore_ascii_case("transfer-encoding"));
        if line == "\r\n" {
            out.push_str(&format!("Content-Length: {length}\r\n"));
        }
        if !encoding {
            out.push_str(line);
        }
    }
    out
}

// Runs while any host holds the sockets. It sleeps between ticks, longer while
// nothing happens, and wakes at once when a worker sends, closes or sets a
// timer. Rust's standard library has no readiness API, so reads are polled:
// every few milliseconds while busy, and every `SCAN_QUIET` once nothing has
// moved for `QUIET_AFTER`, which keeps 256 idle sockets cheap. New
// connections are checked at the shorter interval either way.
/// The length of the body the host reads ahead, and whether it is too large for
/// that. Anything it is not sure of is left for the program to judge.
fn body(head: &str) -> (usize, bool) {
    match crate::system::framed(head) {
        // The program says whether it takes a larger one.
        Some(size) if size > crate::values::MAX_BYTES as u64 => (0, true),
        size => (size.unwrap_or(0) as usize, false),
    }
}

/// Waits in the system for new connections, so an idle service does nothing.
/// Reads the next part of each file and sends what its client takes at once,
/// about a megabyte a turn. The host has the reply again after that.
fn read_files(due: &Receiver<()>, inner: &std::sync::Weak<Inner>) {
    for () in due {
        // It can have ended while it waited.
        let next = || {
            let inner = inner.upgrade()?;
            let mut table = inner.lock();
            let reply = table.due.pop_front()?;
            table.reading = Some(reply.kept());
            Some(reply)
        };
        let Some(mut reply) = next() else {
            continue;
        };
        let goes_on = reply.refill();
        let Some(inner) = inner.upgrade() else {
            return;
        };
        let mut table = inner.lock();
        table.reading = None;
        if goes_on {
            // Its client did not wait for nothing.
            reply.since += table.now.saturating_sub(reply.progress);
            reply.progress = table.now;
            table.replies.push(reply);
        } else if let Some(ip) = reply.ip {
            table.release_ip(ip);
        }
        drop(table);
        inner.wake.notify_all();
    }
}

/// Waits a moment for the first bytes, without the table. `silent` is when the
/// last one came that sent none. Returns whether it looked at all.
fn follows(stream: &TcpStream, now: Instant, silent: &mut Option<Instant>) -> bool {
    if silent.is_some_and(|at| now.saturating_duration_since(at) < HASTY)
        || stream.set_nonblocking(true).is_err()
    {
        return false;
    }
    *silent = None;
    let until = Instant::now() + FOLLOWS;
    while matches!(stream.peek(&mut [0]), Err(e) if e.kind() == io::ErrorKind::WouldBlock) {
        if Instant::now() >= until {
            *silent = Some(now);
            break;
        }
        thread::yield_now();
    }
    true
}

fn accept(listener: TcpListener, inner: std::sync::Weak<Inner>) {
    let mut silent = None;
    loop {
        let accepted = crate::process::accept_next(&listener);
        let Some(inner) = inner.upgrade() else {
            return;
        };
        match accepted {
            Ok((stream, peer)) => {
                let mut table = inner.lock();
                if table.resting > 0 {
                    drop(table);
                    follows(&stream, Instant::now(), &mut silent);
                    table = inner.lock();
                }
                let ready = table.ready.len();
                table.admit(stream, peer.ip());
                let done = table.ready.len() > ready;
                let resting = table.resting > 0;
                let unseen = table.unseen(!resting);
                let mut full = table.closed();
                drop(table);
                // One that is awake looks again before it rests, also for a
                // request that is not here yet.
                if resting && done {
                    inner.ready.notify_one();
                } else if unseen {
                    inner.wake.notify_all();
                }
                // The next one stays in the system's queue.
                while full {
                    thread::sleep(POLL_MAX);
                    full = inner.lock().closed();
                }
            }
            // Out of descriptors, for example. Others may end meanwhile.
            Err(e)
                if !matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::ConnectionAborted
                        | io::ErrorKind::ConnectionReset
                ) =>
            {
                thread::sleep(POLL_MAX);
            }
            Err(_) => {}
        }
    }
}

fn reactor(inner: Arc<Inner>) {
    let mut pause = POLL_MIN;
    let mut looked = Instant::now();
    let mut buffered = 0;
    let mut table = inner.lock();
    table.refresh();
    let mut last_scan = table.now;
    #[cfg(kscript_socket_test_clock)]
    let mut acknowledged = Time::ZERO;
    let mut last_active = table.now;
    let mut woken = true;
    loop {
        if Arc::strong_count(&inner) == 1 {
            break;
        }
        table.refresh();
        let gap = if table.now.saturating_sub(last_active) > QUIET_AFTER {
            SCAN_QUIET
        } else {
            Duration::ZERO
        };
        let scan = woken || table.now.saturating_sub(last_scan) >= gap;
        // Virtual time can remain fixed across many real network polls.
        #[cfg(kscript_socket_test_clock)]
        let scan = scan || test_time().is_some();
        if scan {
            last_scan = table.now;
        }
        let active = table.tick(scan);
        #[cfg(kscript_socket_test_clock)]
        if test_time().is_some() && table.passed > acknowledged {
            acknowledged = table.passed;
            eprintln!("SOCKET_CLOCK {}", acknowledged.as_millis());
        }
        if active {
            last_active = table.now;
        }
        // Events may have become ready without new input.
        if table.resting > 0 && (!table.ready.is_empty() || !table.sockets.is_empty()) {
            inner.ready.notify_all();
        }
        let empty = table.sockets.is_empty()
            && table.heads.is_empty()
            && table.parked.is_empty()
            && table.replies.is_empty()
            && table.refused.is_empty();
        let now = table.now;
        let new = |head: &Head| now.saturating_sub(head.since) < POLL_FRESH_FOR;
        pause = if std::mem::take(&mut table.flows) || table.heads.iter().any(new) {
            // Most clients send their request right after they connect.
            POLL_FRESH
        } else if active {
            POLL_MIN
        } else if empty {
            POLL_EMPTY
        } else if woken {
            // Whatever it was woken for goes on in a moment.
            POLL_FRESH
        } else {
            (pause * 2).min(POLL_MAX)
        };
        if (!empty || buffered > CHUNK) && looked.elapsed() > LOOK {
            // What the system buffers for clients is this container's too, for
            // a moment even after they left.
            drop(table);
            buffered = crate::memory::outside();
            looked = Instant::now();
            table = inner.lock();
        }
        table.dozes = Some(now).filter(|_| pause > POLL_FRESH);
        if table.unseen(false) {
            // It came while the table was free.
            pause = POLL_FRESH;
        }
        let (guard, result) = inner
            .wake
            .wait_timeout(table, pause)
            .unwrap_or_else(|e| e.into_inner());
        table = guard;
        table.dozes = None;
        woken = !result.timed_out();
    }
    table.reactor = false;
}

#[cfg(test)]
mod tests;
