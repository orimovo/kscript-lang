// Shared by the VM and generated programs. As with the copy prototype, roots
// must be trusted and stationary. Path checks cannot prevent concurrent swaps.
use crate::{
    gc::Shared,
    values::{MAX_BYTES, Val},
};
use std::{
    cell::RefCell,
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const FRAME: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
const COOKIES: usize = 8;
/// How long a worker keeps what the host has no room to send.
pub(crate) const ROOM: Duration = Duration::from_secs(2);
// The longest that one call can wait for another program.
const MAX_PROCESS_MS: u64 = 900_000;
// The largest step budget an operator can set.
const MAX_RUN_STEPS: usize = usize::MAX / 2;
pub(crate) const DENIED: &str = "KS_GRANT";

/// The variables that a test run may read and a script of a library's test may
/// not, and what stops that script when it asks for one.
#[cfg(feature = "testing")]
type Withheld = (Vec<String>, fn(&str) -> !);
#[cfg(feature = "testing")]
static WITHHELD: std::sync::OnceLock<Withheld> = std::sync::OnceLock::new();

#[cfg(feature = "testing")]
pub(crate) fn withhold(names: Vec<String>, stop: fn(&str) -> !) {
    let _ = WITHHELD.set((names, stop));
}
// A helper thread was told to stop, or this run ends here and another begins
// once all of its request is in. No program sees this.
const STOPPED: &str = "KS_CANCELLED";
const LIMIT: &str = "KS_VALUE_LIMIT";
/// The most random bytes of one call.
const MAX_RANDOM_BYTES: usize = 65536;
const MISSING: &str = "KS_FILE_MISSING";
const MAX_NOTES: usize = 10_000;
const MAX_ENV: usize = 16;
const MAX_ENV_BYTES: usize = 16 * 1024;
pub(crate) type Checked<T> = Result<T, &'static str>;
/// Tells a program started by `--service` what its standard input carries.
pub(crate) const FRAMES: (&str, &str) = ("KSCRIPT_STDIN", "frames");
/// The reads outside this process that a `parallel` block may start early.
/// Each is a listed read of the compiler, and the only host operations a
/// helper thread can call besides measuring text.
pub(crate) const AHEAD: [&str; 4] = [
    "hostRead",
    "hostReadBytes",
    "hostServiceRead",
    "hostRedisRead",
];

/// What such a read returns, in a form that can cross threads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Reply {
    Text(String),
    Bytes(Vec<u8>),
    /// A provider's error code, empty for none, its values, and the bytes
    /// behind them.
    Provider(String, Vec<String>, Option<Vec<u8>>),
}

impl Reply {
    pub(crate) fn size(&self) -> usize {
        match self {
            Reply::Text(text) => text.len(),
            Reply::Bytes(bytes) => bytes.len(),
            Reply::Provider(code, values, data) => {
                let text = values.iter().map(String::len).sum::<usize>();
                code.len() + text + data.as_ref().map_or(0, Vec::len)
            }
        }
    }

    pub(crate) fn value(self) -> Val {
        match self {
            Reply::Text(text) => Val::Str(text.into()),
            Reply::Bytes(bytes) => Val::Bytes(bytes.into()),
            Reply::Provider(code, values, data) => {
                let values = values.into_iter().map(|v| Val::Str(v.into())).collect();
                let mut fields = crate::values::Entries::from([
                    ("ok".into(), Val::Bool(code.is_empty())),
                    ("code".into(), Val::Str(code.into())),
                    ("values".into(), Val::List(Shared::new(values))),
                ]);
                if let Some(data) = data {
                    fields.insert("data".into(), Val::Bytes(data.into()));
                }
                Val::Map(Shared::new(fields))
            }
        }
    }
}

thread_local! {
    /// The steps that a route's `->timeout` just added or took.
    static GAINED: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// What the last `hostExtend` changed of the steps that are left, once.
pub(crate) fn gained_steps() -> isize {
    GAINED.replace(0)
}

/// The caller's grants for `AHEAD`, and its deadlines. Nothing else is lent.
#[derive(Clone)]
pub(crate) struct Lent {
    scratch: Arc<Scratch>,
    connect: Option<std::net::SocketAddr>,
    provider: Option<PathBuf>,
    read: Option<PathBuf>,
    further: Vec<Further>,
    deadline: Option<Instant>,
    until: Option<Instant>,
    workers: usize,
    steps: usize,
    computer: bool,
}

/// `None` where the caller itself may not read: a worker before its first
/// request.
pub(crate) fn lend(steps: usize) -> Option<Lent> {
    if parallel() && !deadline_active() {
        return None;
    }
    HOST.with_borrow(|host| {
        Some(Lent {
            scratch: host.scratch.clone(),
            connect: host.connect,
            provider: host.provider.clone(),
            read: host.read.clone(),
            further: host.further.clone(),
            computer: host.computer,
            deadline: host.deadline,
            until: host.until,
            workers: host.workers.unwrap_or(1),
            steps,
        })
    })
}

/// The folder of a project that the case of a test reads without a flag.
#[cfg(feature = "testing")]
static OWN_FILES: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

#[cfg(feature = "testing")]
pub(crate) fn own_files(folder: Option<PathBuf>) {
    *OWN_FILES.write().unwrap_or_else(|held| held.into_inner()) = folder;
}

/// Whether a name stays out of what a test reads without a flag: a file or a
/// folder whose name starts with a dot, also where another name leads to it,
/// and a file with a second name, which can be such a one.
#[cfg(feature = "testing")]
fn kept_out(root: &Option<PathBuf>, name: &str) -> bool {
    let Some(root) = root.as_ref().filter(|_| reads_own(root)) else {
        return false;
    };
    let dotted = |path: &Path| {
        path.components()
            .any(|part| part.as_os_str().as_encoded_bytes().starts_with(b"."))
    };
    if !name.is_empty() && name.split('/').any(|part| part.starts_with('.')) {
        return true;
    }
    let mut path = root.clone();
    path.extend(name.split('/').filter(|part| !part.is_empty()));
    // What the disk calls it, such as the long name behind a short one.
    let Ok(real) = path.canonicalize() else {
        return false;
    };
    real.strip_prefix(root).map_or(true, dotted)
        || real
            .metadata()
            .is_ok_and(|found| found.is_file() && !single_name(&found))
}

/// Whether the folder is the one of the project that needed no flag.
pub(crate) fn reads_own(root: &Option<PathBuf>) -> bool {
    #[cfg(feature = "testing")]
    return root.is_some() && *OWN_FILES.read().unwrap_or_else(|held| held.into_inner()) == *root;
    #[cfg(not(feature = "testing"))]
    {
        let _ = root;
        false
    }
}

/// Refuses such a name before the call looks at it.
pub(crate) fn readable(root: &Option<PathBuf>, name: &str) -> Checked<()> {
    #[cfg(feature = "testing")]
    if kept_out(root, name) {
        return Err(DENIED);
    }
    #[cfg(not(feature = "testing"))]
    let _ = (root, name);
    Ok(())
}

/// Makes a helper thread's rights those of the block it helps. Its provider
/// process, if it has one, stays for the next block.
pub(crate) fn borrow(lent: Lent) {
    HOST.with_borrow_mut(|host| {
        let mut service = std::mem::take(&mut host.service);
        service.help(lent.workers);
        *host = Host {
            scratch: lent.scratch,
            connect: lent.connect,
            provider: lent.provider,
            read: lent.read,
            further: lent.further,
            computer: lent.computer,
            deadline: lent.deadline,
            until: lent.until,
            steps: Some(lent.steps),
            service,
            ..Host::default()
        };
    });
}

/// A helper thread ends, and its provider process now rather than later.
pub(crate) fn end_help() {
    HOST.set(Host::default());
}

/// Between blocks a helper has no grants.
pub(crate) fn give_back() {
    HOST.with_borrow_mut(|host| {
        let service = std::mem::take(&mut host.service);
        *host = Host {
            service,
            ..Host::default()
        };
    });
}

/// Workers start one after another, and none takes a request before all are
/// there. What a program builds before it waits stays, so workers that start
/// together, or beside a first request, would take that memory from each other.
struct Start {
    ready: Option<mpsc::Sender<()>>,
    open: Arc<(Mutex<bool>, Condvar)>,
}

impl Start {
    fn arrive(self) {
        if let Some(ready) = &self.ready {
            let _ = ready.send(());
            let (open, changed) = &*self.open;
            let mut open = open.lock().unwrap_or_else(|e| e.into_inner());
            while !*open {
                open = changed.wait(open).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

impl Drop for Start {
    fn drop(&mut self) {
        // The last one, whether it arrived or failed.
        if self.ready.is_none() {
            *self.open.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
            self.open.1.notify_all();
        }
    }
}

#[derive(Default)]
struct Host {
    /// Where `temp:` names are, for the request or the run.
    scratch: Arc<Scratch>,
    /// Whether this joined thread helps to answer a request.
    #[cfg(feature = "parallel-exec")]
    helps: bool,
    /// What `hostRunning` last said.
    running: String,
    /// While that task runs: the run's deadlines before it, and when its time
    /// is over.
    limited: Option<(Option<Instant>, Option<Instant>, Instant)>,
    connect: Option<std::net::SocketAddr>,
    exec: crate::process::Programs,
    provider: Option<PathBuf>,
    service: crate::service::Service,
    own: crate::own::Own,
    read: Option<PathBuf>,
    write: Option<PathBuf>,
    // What is there may change. `write` is then the same folder.
    edit: Option<PathBuf>,
    // The folders that have a name of their own.
    further: Vec<Further>,
    // Standard input belongs to a person or a pipe, not to a service.
    ask: bool,
    // `--read-computer`: the temporary folder and the names of account and machine.
    computer: bool,
    // The folders of the application itself, and where a test has them.
    apps: Option<Option<PathBuf>>,
    // Static files the HTTP adapter may serve, and their remembered hashes.
    assets: Option<PathBuf>,
    /// By name and domain, what `hostCookie` keeps for the answer.
    cookies: Vec<(String, String)>,
    files: crate::files::Files,
    listen: Option<SocketAddr>,
    listener: Option<Arc<OnceLock<Checked<TcpListener>>>>,
    // Until this worker first waits for a request.
    start: Option<Start>,
    serve: bool,
    announce_http: bool,
    public: bool,
    workers: Option<usize>,
    // Socket limits from the operator: seconds, seconds and a count.
    memory: Option<String>,
    socket_idle: Option<u64>,
    socket_head: Option<u64>,
    socket_per_ip: Option<u64>,
    // Names granted with --read-env. Values are never stored.
    env: Vec<String>,
    // What a debugger gives a script in place of the process's variables.
    #[cfg(feature = "debug")]
    given: std::collections::BTreeMap<String, Option<String>>,
    trust: crate::proxy::Trust,
    // A person develops here, and sees why something fails.
    dev: bool,
    #[cfg(feature = "testing")]
    pending: Option<(TcpStream, std::net::SocketAddr)>,
    // A test hands over each connection in `pending`. It never listens.
    #[cfg(feature = "testing")]
    private: bool,
    stream: Option<Connection>,
    sockets: crate::sockets::Sockets,
    // Who asked, and whether that is the developer on this computer.
    seen: Option<crate::proxy::Seen>,
    near: bool,
    // The developer's browser opens a page with this request.
    #[cfg(feature = "ide")]
    opened: bool,
    // Method and address of the request, and the pattern of its route.
    asked: String,
    route: String,
    /// The project's own page for a request whose program ended.
    error_page: String,
    // The socket whose event this request runs, held back from other workers.
    current: Option<u64>,
    // The socket this request upgraded. An error after the upgrade closes it.
    upgraded: Option<u64>,
    deadline: Option<Instant>,
    // The time the route of this request asked for, and its place among the
    // long ones.
    allowed: Option<Duration>,
    long: Option<crate::sockets::Long>,
    // Operator budget for a whole run. Unlike `deadline` it never marks a request.
    until: Option<Instant>,
    /// What `--deadline` said, for each job of a worker.
    budget: Option<Duration>,
    steps: Option<usize>,
    // What `--log-format` and `--log-level` said.
    log: [bool; 2],
}

// One rule for manifest delegations and runtime grants. No wildcard matches.
pub fn env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 64
        && bytes.next().is_some_and(|b| b.is_ascii_uppercase())
        && bytes.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

struct Connection {
    socket: TcpStream,
    // The first read can include part or all of the next frame.
    remainder: Option<Vec<u8>>,
    // The head `next` already read, for the HTTP library to read again.
    replay: Option<String>,
    // The head of the request, kept to check an upgrade against.
    head: Option<String>,
    // An HTTP request, so the host can answer it where the program could not.
    http: bool,
    // Its place among its address's connections, held until the reply is out.
    claim: Option<crate::sockets::Claim>,
    // The client sends a body that nobody has read.
    unread: bool,
    // All of the request is in, so what the socket still holds is no part of it.
    whole: bool,
    // Who asks, as far as the host believes it.
    seen: Option<crate::proxy::Seen>,
    // Reads and writes wait, unlike those of a connection as the host has it.
    waits: bool,
    // It may carry another request, and whether this one asks for a head only.
    keep: Option<(crate::sockets::Kept, bool)>,
}

fn http(head: &str) -> bool {
    let line = head.lines().next().unwrap_or_default();
    line.ends_with(" HTTP/1.1") || line.ends_with(" HTTP/1.0")
}

/// The host's own answer. The page it can hold is for the developer, and no
/// page of another site can read it.
fn bare(status: &str, text: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\n\
            Content-Length: {}\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n\
            Cross-Origin-Resource-Policy: same-origin\r\nContent-Security-Policy: default-src 'none'\r\n\
            Connection: close\r\n\r\n{text}",
        text.len()
    )
}

/// Answers a request whose program ended before it did. Without memory in time
/// another try is worth it.
fn failed(stream: &TcpStream, short: bool, page: &str, own: &str) {
    let until = Instant::now() + Duration::from_secs(1);
    let status = if short {
        "503 Service Unavailable\r\nRetry-After: 5"
    } else {
        "500 Internal Server Error"
    };
    // The page holds nothing about the failure, and runs no script.
    let reply = if page.is_empty() && !short && !own.is_empty() {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
                Content-Length: {}\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n\
                Cross-Origin-Resource-Policy: same-origin\r\n\
                Content-Security-Policy: default-src 'none'; style-src 'self'; img-src 'self'\r\n\
                Connection: close\r\n\r\n{own}",
            own.len()
        )
    } else {
        bare(status, page)
    };
    if stream.set_nonblocking(false).is_ok()
        && send(TimedSocket(stream, until), reply.as_bytes(), until).is_ok()
    {
        let _ = end(stream);
    }
}

/// How the task of a job begins. The name of a scheduled task has no space.
const JOB: &str = "job ";

/// What a run that failed tells whoever started it. Nobody reads that of a
/// service: its log gets the failure.
pub(crate) fn told(
    code: &str,
    said: Option<String>,
    places: &[crate::runtime::Place],
) -> Option<String> {
    // Taken, so that a later failure on this thread names no earlier task.
    let (task, late) = HOST.with_borrow_mut(|host| {
        let late = host.limited.is_some_and(|(.., end)| Instant::now() >= end);
        let task = std::mem::take(&mut host.running);
        host.run_task("", 0);
        (task, late)
    });
    // A job comes with a second line, which holds its payload and its lease.
    let named = task.lines().next().unwrap_or_default();
    match code {
        "KS_STEP_LIMIT" if !task.is_empty() => {
            crate::log::ran_out("task ran out of steps", named, "--steps");
        }
        // `kscript/worker` names a job with a time limit so. The attempt is
        // settled in a turn of its own, with what stayed in this process.
        "KS_TIMEOUT" if late && task.starts_with(JOB) => {
            crate::runtime::expire(&task);
            crate::log::ran_out("job ran out of time", named, "timeout");
        }
        "KS_TIMEOUT" if late => crate::log::ran_out("task ran out of time", named, "lease"),
        _ => {}
    }
    let said = match code {
        "KS_STEP_LIMIT" => crate::room::text_took().or(said),
        _ => said,
    };
    if crate::runtime::logged() {
        crate::runtime::fatal(code, places);
        return None;
    }
    HOST.with_borrow(|host| {
        let late = |until| Instant::now() >= until;
        let flag = match code {
            "KS_TIMEOUT" if host.until.is_some_and(late) => "--deadline",
            "KS_STEP_LIMIT" if host.steps.is_some() && crate::room::text_took().is_none() => {
                "--steps"
            }
            _ => return said,
        };
        Some(format!(
            "This run reached the limit of its {flag}. Raise it, or leave it out"
        ))
    })
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
    // What the request in hand brought, for as long as it runs.
    static BODY: RefCell<Option<crate::bodies::Body>> = const { RefCell::new(None) };
    // What kscript/component remembers for as long as the request runs.
    static NOTES: RefCell<crate::values::Entries> = const { RefCell::new(crate::values::Entries::new()) };
}

#[cfg(feature = "ide")]
pub(crate) fn with_plan_deadline<T>(plan: impl FnOnce() -> T) -> T {
    let previous = HOST.with_borrow_mut(|host| {
        let limit = Instant::now() + TIMEOUT;
        host.deadline
            .replace(host.deadline.map_or(limit, |d| d.min(limit)))
    });
    let result = plan();
    HOST.with_borrow_mut(|host| host.deadline = previous);
    result
}

/// What a signal means for the program that runs now: nothing to this file,
/// the end of the program once one comes, or that one came.
#[cfg(feature = "ide")]
static SIGNAL: AtomicU8 = AtomicU8::new(0);
#[cfg(feature = "ide")]
const AWAITED: u8 = 1;
#[cfg(feature = "ide")]
const CAME: u8 = 2;

/// Until this is dropped, [`interrupt`] ends the program. What tidies up after it
/// runs to its end.
#[cfg(feature = "ide")]
pub(crate) struct Endable;

#[cfg(feature = "ide")]
pub(crate) fn endable() -> Endable {
    SIGNAL.store(AWAITED, std::sync::atomic::Ordering::SeqCst);
    Endable
}

#[cfg(feature = "ide")]
impl Drop for Endable {
    fn drop(&mut self) {
        SIGNAL.store(0, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Ends the program that runs, whatever it catches. Safe in a signal handler.
#[cfg(feature = "ide")]
pub(crate) fn interrupt() {
    use std::sync::atomic::Ordering::SeqCst;
    let _ = SIGNAL.compare_exchange(AWAITED, CAME, SeqCst, SeqCst);
}

fn ended() -> bool {
    #[cfg(feature = "ide")]
    return SIGNAL.load(std::sync::atomic::Ordering::Relaxed) == CAME;
    #[cfg(not(feature = "ide"))]
    false
}

// Both backends poll this between instructions in a request handler or a run
// with a deadline.
pub fn check_deadline() -> Checked<()> {
    HOST.with_borrow(|host| {
        host.deadline
            .into_iter()
            .chain(host.until)
            .min()
            .map_or(Ok(()), timely)
    })?;
    if ended() || crate::ahead::stopped() || departed() {
        return Err(STOPPED);
    }
    Ok(())
}

/// Gives the next job of a worker the whole time of `--deadline`.
// A built program calls this too, and it is made without the CLI's features.
#[cfg_attr(not(feature = "ide"), allow(dead_code))]
pub fn renew() {
    HOST.with_borrow_mut(|host| {
        let next = (host.budget).and_then(|budget| Instant::now().checked_add(budget));
        host.until = next.or(host.until);
    });
}

/// Gives one test no longer than `time`, within what the run has. Gives what
/// there was, for `until` to put back.
#[cfg(feature = "testing")]
pub(crate) fn within(time: Duration) -> Option<Instant> {
    HOST.with_borrow_mut(|host| {
        let before = host.until;
        let end = Instant::now().checked_add(time);
        host.until = before.into_iter().chain(end).min();
        before
    })
}

/// Puts back what `within` took.
#[cfg(feature = "testing")]
pub(crate) fn until(before: Option<Instant>) {
    HOST.with_borrow_mut(|host| host.until = before);
}

/// A person started this command and can stop it, so one call may take as long
/// as the whole run.
#[cfg(feature = "ide")]
pub(crate) fn attended() {
    HOST.with_borrow_mut(|host| {
        let longest = Instant::now() + Duration::from_millis(MAX_PROCESS_MS);
        host.deadline = Some(host.until.unwrap_or(longest));
    });
}

/// Whether this thread answers a request, whose deadline is its own.
pub fn answering() -> bool {
    HOST.with_borrow(|host| {
        #[cfg(feature = "parallel-exec")]
        if host.helps {
            return true;
        }
        host.deadline.is_some()
    })
}

/// The earliest deadline of this thread and whether it answers a request, for
/// the threads it joins.
#[cfg(feature = "parallel-exec")]
pub(crate) fn deadline() -> (Option<Instant>, bool) {
    let earliest = HOST.with_borrow(|host| host.deadline.into_iter().chain(host.until).min());
    (earliest, answering())
}

/// A joined thread has no grants, only its caller's deadline and the limits of
/// the request that it helps to answer.
#[cfg(feature = "parallel-exec")]
pub(crate) fn inherit((deadline, helps): (Option<Instant>, bool)) {
    HOST.with_borrow_mut(|host| (host.until, host.helps) = (deadline, helps));
}

/// Fails once the operator's run deadline has passed.
pub(crate) fn check_run() -> Checked<()> {
    HOST.with_borrow(|host| host.until.map_or(Ok(()), check))
}

/// The step budget for one execution. A service has a count for each request,
/// beside its deadline.
pub(crate) fn steps() -> usize {
    HOST.with_borrow(|host| match host.steps {
        Some(steps) => steps,
        None if host.serve || host.listen.is_some() => crate::runtime::STEPS,
        None => crate::runtime::steps(),
    })
}

// A request is in flight.
pub(crate) fn deadline_active() -> bool {
    HOST.with_borrow(|host| host.deadline.is_some())
}

// Execution must keep polling, so work cannot be folded past the clock.
pub(crate) fn timed() -> bool {
    #[cfg(feature = "ide")]
    if SIGNAL.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        return true;
    }
    crate::ahead::helping()
        || HOST.with_borrow(|host| host.deadline.is_some() || host.until.is_some())
}

pub fn parallel() -> bool {
    HOST.with_borrow(|host| host.workers.unwrap_or(1) > 1)
}

// Any other failure at the start is every worker's, and the caller reports it.
fn unavailable<T, E>(result: &Result<T, E>, error_code: fn(&E) -> &str) {
    if let Err(error) = result
        && error_code(error) == crate::memory::CODE
    {
        crate::runtime::report(format_args!("Worker unavailable: {}", crate::memory::CODE));
    }
}

/// The longest that one line may take, within the run's own `--deadline`.
const SINK_TIME: Duration = Duration::from_secs(10);
/// How long after the deadline a run still waits for the thread to end.
const SINK_LAST: Duration = Duration::from_millis(200);
/// How many lines wait at the most.
const SINK_LINES: usize = 100;
/// Ends when the thread of `sink` has had every line that waits.
static SINK_END: std::sync::Mutex<Option<SinkEnd>> = std::sync::Mutex::new(None);
/// What tells that the lines are given, and the end of the whole run, if it
/// has one.
type SinkEnd = (mpsc::Receiver<()>, Option<Instant>);
thread_local! {
    /// The line that the program on this thread is to give its function.
    static SINK_LINE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Runs the program that `make` builds once for each error line, on a thread of
/// its own with the rights of this run, so no reply waits for it. Its first
/// instructions call the function of `log.send` and end there.
pub fn sink<F: Fn() -> Result<(), String>>(make: impl FnOnce() -> F + Send + 'static) {
    let host = HOST.with_borrow(|host| Host {
        connect: host.connect,
        exec: host.exec.clone(),
        provider: host.provider.clone(),
        env: host.env.clone(),
        read: host.read.clone(),
        write: host.write.clone(),
        edit: host.edit.clone(),
        further: host.further.clone(),
        apps: host.apps.clone(),
        computer: host.computer,
        steps: host.steps,
        until: host.until,
        budget: host.budget,
        ..Host::default()
    });
    let run_ends = host.until;
    let (send, lines) = mpsc::sync_channel::<String>(SINK_LINES);
    let (end, ended) = mpsc::channel();
    let started = std::thread::Builder::new()
        .stack_size(crate::runtime::STACK)
        .spawn(move || {
            HOST.set(host);
            // Ctrl+C is for the script, whose `finally` has to run.
            crate::meter::tidy::aside();
            crate::log::sending();
            let call = make();
            let mut told = false;
            for line in lines {
                HOST.with_borrow_mut(|host| {
                    host.until = sooner(Instant::now().checked_add(SINK_TIME), run_ends);
                });
                SINK_LINE.set(Some(line));
                let done = call();
                crate::ahead::finish();
                HOST.with_borrow_mut(|host| host.service.done());
                // Once, and never as a log line, which would come back here.
                if let Err(code) = done
                    && !std::mem::replace(&mut told, true)
                {
                    crate::runtime::report(format_args!(
                        "NOTE The log.send function failed: {code}"
                    ));
                }
            }
            let _ = end.send(());
        });
    if started.is_err() {
        return;
    }
    if let Ok(mut held) = SINK_END.lock() {
        *held = Some((ended, run_ends));
    }
    let _ = crate::runtime::AT_END.set(sink_end);
    SINKS.store(true, Ordering::SeqCst);
    crate::log::send_to(Some(send));
}

/// Set where a thread gives lines to the function of `log.send`.
static SINKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set once the run no longer waits for that thread. It can be in the middle of
/// a line: a program that it runs then ends, and it starts no other one.
static OVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Held while the thread above may be and a program starts, so that none starts
/// unseen as the run stops waiting.
static STARTING: Mutex<()> = Mutex::new(());

/// Starts a program by `start`, unless the run is past waiting for it.
pub(crate) fn starting<T>(start: impl FnOnce() -> Checked<T>) -> Checked<T> {
    let _turn = SINKS.load(Ordering::SeqCst).then(|| {
        STARTING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    });
    if over() {
        return Err("KS_TIMEOUT");
    }
    start()
}

/// Whether what still runs has to end.
pub(crate) fn over() -> bool {
    OVER.load(Ordering::SeqCst)
}

/// Lets the lines that wait be given, for a short time. Called as a run ends.
pub fn sink_end() {
    crate::log::send_to(None);
    let ended = SINK_END.lock().ok().and_then(|mut held| held.take());
    if let Some((ended, run_ends)) = ended {
        let rest = run_ends.map(|end| end.saturating_duration_since(Instant::now()));
        // A moment past what is left: the thread stops at the deadline itself,
        // and then has its failure to tell.
        let wait = rest.map_or(SINK_TIME, |rest| rest.min(SINK_TIME) + SINK_LAST);
        if ended.recv_timeout(wait).is_ok() {
            return;
        }
        {
            let _turn = STARTING
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            OVER.store(true, Ordering::SeqCst);
        }
        // The thread that waits for a program sees it within `LOOK_OVER`, and
        // kills the program before this process ends.
        let _ = ended.recv_timeout(LOOK_OVER * 10);
    }
}

/// How often a wait for a program looks whether the run is past it.
const LOOK_OVER: Duration = Duration::from_millis(50);

fn sooner(line: Option<Instant>, run: Option<Instant>) -> Option<Instant> {
    match (line, run) {
        (Some(line), Some(run)) => Some(line.min(run)),
        (line, run) => line.or(run),
    }
}

// The calling thread counts towards the worker budget. Each extra thread
// builds its own interpreter once. Only the listener crosses request boundaries.
pub fn run<T, E, F: Fn() -> Result<T, E>>(
    execute: impl Fn() -> Result<T, E>,
    make_worker: impl Fn() -> F + Sync,
    error_code: fn(&E) -> &str,
) -> Result<T, E> {
    let serve = HOST.with_borrow(|host| host.serve);
    #[cfg(feature = "testing")]
    if serve || HOST.with_borrow(|host| host.listen.is_some()) {
        crate::process::serves();
    }
    if serve {
        crate::log::ready();
        crate::runtime::serving();
    }
    if serve && long_routes() && HOST.with_borrow(|host| host.workers == Some(1)) {
        crate::runtime::refuse(
            true,
            3,
            format_args!(
                "A route sets ->timeout, so one worker is not enough. Give --workers 2 or more, or leave --workers out"
            ),
        );
    }
    if !parallel() {
        if serve {
            crate::memory::workers(1);
            crate::service::serving(1);
        }
        let result = worker(execute, error_code);
        crate::ahead::close();
        crate::process::end_all();
        // A stop that the program handles itself ends here.
        crate::meter::orphan::end();
        crate::runtime::served();
        return result;
    }
    let result = std::thread::scope(|scope| {
        let make_worker = &make_worker;
        let workers = HOST.with_borrow_mut(|host| {
            host.listener = Some(Arc::default());
            host.workers.unwrap()
        });
        let fit = crate::memory::workers(workers);
        if fit < workers {
            crate::runtime::report(format_args!("Worker unavailable: {}", crate::memory::CODE));
        }
        // Before any worker starts a provider.
        crate::service::serving(fit);
        let open = Arc::default();
        let mut started = 1;
        for _ in 1..fit {
            let (ready, arrived) = mpsc::channel();
            let start = Some(Start {
                ready: Some(ready),
                open: Arc::clone(&open),
            });
            let host = HOST.with_borrow(|host| Host {
                connect: host.connect,
                exec: host.exec.clone(),
                provider: host.provider.clone(),
                env: host.env.clone(),
                read: host.read.clone(),
                write: host.write.clone(),
                edit: host.edit.clone(),
                further: host.further.clone(),
                apps: host.apps.clone(),
                computer: host.computer,
                assets: host.assets.clone(),
                listen: host.listen,
                listener: host.listener.clone(),
                start,
                serve: true,
                announce_http: host.announce_http,
                public: host.public,
                workers: host.workers,
                sockets: host.sockets.clone(),
                dev: host.dev,
                ..Host::default()
            });
            // A host with a lower thread quota can still serve requests with
            // the workers already running. Never spawn a thread per client.
            if std::thread::Builder::new()
                .stack_size(crate::runtime::STACK)
                .spawn_scoped(scope, move || {
                    HOST.set(host);
                    unavailable(&worker(make_worker(), error_code), error_code);
                    // Tells the starting thread that it will not arrive.
                    HOST.with_borrow_mut(|host| host.start = None);
                })
                .is_err()
            {
                crate::runtime::report(format_args!("Worker unavailable: KS_RESOURCE_LIMIT"));
                break;
            }
            if arrived.recv().is_err() {
                break;
            }
            started += 1;
        }
        crate::memory::started(started);
        crate::service::serving(started);
        HOST.with_borrow_mut(|host| {
            host.sockets.room(started);
            host.start = Some(Start {
                ready: None,
                open: Arc::clone(&open),
            });
        });
        let result = worker(execute, error_code);
        // It can end before it waits. The others go on.
        HOST.with_borrow_mut(|host| host.start = None);
        if started > 1 {
            crate::memory::started(started - 1);
            crate::service::serving(started - 1);
            unavailable(&result, error_code);
        }
        result
    });
    crate::ahead::close();
    crate::meter::orphan::end();
    crate::runtime::served();
    result
}

// Reuse code and the listener, never a failed execution's state or budget.
// Only accepting a connection arms a retry. Startup and bind errors still
// reach the caller and a script without a receive cannot spin.
fn worker<T, E>(
    mut execute: impl FnMut() -> Result<T, E>,
    error_code: impl Fn(&E) -> &str,
) -> Result<T, E> {
    let mut served = false;
    let mut waiting = false;
    loop {
        let result = execute();
        // A failure can leave a block before its end.
        crate::ahead::finish();
        let code = result.as_ref().err().map(&error_code);
        let handled = HOST.with_borrow_mut(|host| {
            host.service.done();
            host.ended(code)
        });

        // Between requests the process can be out of memory for a moment. A
        // program that starts is worth another try, one that never did is not.
        #[cfg(feature = "ide")]
        if !handled {
            match crate::reload::after(code) {
                crate::reload::After::Again => continue,
                crate::reload::After::Stop => return result,
                crate::reload::After::End => {}
            }
        }
        let short = served
            && result
                .as_ref()
                .is_err_and(|error| error_code(error) == crate::memory::CODE);
        if !handled && !short {
            return result;
        }
        served = true;
        if !handled {
            std::thread::sleep(Duration::from_millis(50));
        }
        // Say once that it waits, not at every try.
        let told = std::mem::replace(&mut waiting, !handled) || handled;
        if let Err(error) = result
            && !told
        {
            // No request ended, so nothing else tells of it.
            let failed = crate::runtime::failed();
            let places = failed.as_ref().map(crate::failures::places);
            let kind = failed.as_ref().map(|failed| failed.kind.as_str());
            crate::log::request(&crate::log::Request {
                failed: true,
                error: kind.unwrap_or(error_code(&error)),
                places: &places.unwrap_or_default(),
                ..Default::default()
            });
        }
    }
}

/// What the thread that reloads a site needs of the host: the public folder,
/// the connections, and the names of variables the settings may read.
#[cfg(feature = "ide")]
pub fn shared() -> (Option<PathBuf>, crate::sockets::Sockets, Vec<String>) {
    HOST.with_borrow(|h| (h.assets.clone(), h.sockets.clone(), h.env.clone()))
}

#[cfg(feature = "ide")]
pub fn only_env(env: Vec<String>) {
    HOST.set(Host {
        env,
        ..Host::default()
    });
}

/// Whether changes are taken over while the site runs.
#[cfg(feature = "ide")]
pub fn local() -> bool {
    HOST.with_borrow(|host| !host.public)
}

/// Whether a person develops here.
#[cfg(feature = "ide")]
pub fn developing() -> bool {
    HOST.with_borrow(|host| host.dev)
}

pub fn configure(flags: &[String]) -> Result<(), String> {
    configure_host(flags, false)
}

/// A script that a test runs gets its input from the test, so it may ask.
#[cfg(feature = "testing")]
pub(crate) fn may_ask() {
    HOST.with_borrow_mut(|host| host.ask = true);
}

/// Whether the tests that run now were given `--read-computer`. A site of a
/// test is configured on a thread of its own, so it is kept for every thread.
#[cfg(feature = "testing")]
static TEST_COMPUTER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "testing")]
pub(crate) fn test_computer(given: bool) {
    TEST_COMPUTER.store(given, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a program that a test starts gets `--read-computer` too.
#[cfg(feature = "testing")]
pub(crate) fn test_has_computer() -> bool {
    TEST_COMPUTER.load(std::sync::atomic::Ordering::Relaxed)
}

/// The rights a person gives to the tests of one file. Nobody is there to ask.
#[cfg(feature = "testing")]
pub fn configure_test(flags: &[String]) -> Result<(), String> {
    #[cfg(feature = "testing")]
    own_files(None);
    // The runner names the folder that takes the place of the system's.
    let (flags, apps) = match flags {
        [flags @ .., flag, folder] if flag == "--app-data" => (flags, Some(root(folder)?)),
        _ => (flags, None),
    };
    configure_host(flags, false)?;
    HOST.with_borrow_mut(|host| {
        host.ask = false;
        host.apps = apps.map(Some);
        // A program that a test starts has it from its own flags.
        host.computer |= test_has_computer();
    });
    Ok(())
}

/// The rights a person gave on the command line of a debugger. Nobody is there
/// to ask, one worker can pause, and nobody else may reach it. `given` takes
/// the place of the process's variables, for the names that may be read.
#[cfg(feature = "debug")]
pub(crate) fn configure_debug(
    flags: &[String],
    serve: bool,
    given: std::collections::BTreeMap<String, Option<String>>,
) -> Result<(), String> {
    let own: Vec<String> = flags
        .iter()
        .filter(|flag| !serve || *flag != "--serve")
        .cloned()
        .collect();
    configure_host(&own, serve)?;
    HOST.with_borrow_mut(|host| {
        if host.public || host.workers.unwrap_or(1) > 1 {
            *host = Host::default();
            return Err(DENIED.into());
        }
        host.ask = false;
        host.given = given;
        Ok(())
    })
}

/// Runs a program as `run` does, for a debugger: it hears what a service would
/// log, and every right ends with it.
#[cfg(feature = "debug")]
pub(crate) fn debugged<E>(
    execute: impl FnMut() -> Result<(), E>,
    error_code: fn(&E) -> &str,
) -> Result<(), E> {
    if HOST.with_borrow(|host| host.serve) {
        crate::memory::workers(1);
    }
    let result = worker(execute, error_code);
    crate::ahead::close();
    HOST.set(Host::default());
    WAITING.set(None);
    result
}

#[cfg(feature = "debug")]
thread_local! {
    static WAITING: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}
#[cfg(feature = "debug")]
static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Calls this now and then while the program waits for a request. It cannot
/// use the host.
#[cfg(feature = "debug")]
pub(crate) fn waiting(heard: Box<dyn FnMut()>) {
    WAITING.set(Some(heard));
}

/// Ends every wait of the program that is debugged.
#[cfg(feature = "debug")]
pub(crate) fn stop() {
    STOP.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The clocks of a program that a person has paused.
#[cfg(feature = "debug")]
pub(crate) struct Clocks(Instant, Option<Instant>, Option<Instant>);

#[cfg(feature = "debug")]
pub(crate) fn hold_clocks() -> Clocks {
    HOST.with_borrow_mut(|host| Clocks(Instant::now(), host.deadline.take(), host.until.take()))
}

#[cfg(feature = "debug")]
impl Clocks {
    pub(crate) fn go_on(self) {
        let paused = self.0.elapsed();
        HOST.with_borrow_mut(|host| {
            host.deadline = self.1.map(|at| at + paused);
            host.until = self.2.map(|at| at + paused);
            if let Some(until) = host.deadline {
                crate::runtime::until(until);
            }
        });
    }
}

/// How long to wait for a request before looking again.
fn turn() -> Checked<Duration> {
    #[cfg(feature = "debug")]
    if WAITING.with_borrow_mut(|heard| heard.as_mut().map(|heard| heard()).is_some()) {
        return if STOP.load(std::sync::atomic::Ordering::Relaxed) {
            Err(STOPPED)
        } else {
            Ok(Duration::from_millis(50))
        };
    }
    Ok(TIMEOUT)
}

/// What the compiler saw in the program, for [`notices`]: that paths without a
/// route get files of the `--public` folder, and what the policy of the site
/// does to the script and to the requests of live components. Each of those two
/// is a number in two bits: 0 allowed, 1 may not be, 2 not.
pub(crate) const FILES: u8 = 1;
pub(crate) const SCRIPT: u8 = 2;
pub(crate) const CONNECT: u8 = 8;
/// A route sets `->timeout`, so more than one worker serves.
pub(crate) const LONG: u8 = 32;
/// The longest a route may ask for, in milliseconds.
pub(crate) const LONGEST: i64 = 15 * 60 * 1000;
static AT_START: AtomicU8 = AtomicU8::new(0);

/// Takes what the compiler saw in the program that is about to run.
pub fn at_start(notices: u8) {
    AT_START.store(notices, Ordering::Relaxed);
    two_for_long_routes();
}

fn long_routes() -> bool {
    AT_START.load(Ordering::Relaxed) & LONG != 0
}

/// A route with a longer time limit needs a second worker, so one such request
/// never holds them all. A number that the person wrote stays.
fn two_for_long_routes() {
    if long_routes() {
        HOST.with_borrow_mut(|host| {
            if host.serve {
                host.workers.get_or_insert(2);
            }
        });
    }
}

/// Whoever waits for the answer of a long request, to see when it has left.
struct Visitor {
    client: TcpStream,
    looked: Instant,
    left: bool,
}

thread_local! {
    static VISITOR: RefCell<Option<Visitor>> = const { RefCell::new(None) };
}

// How often a long request looks, and the longest it waits without looking.
const LOOK: Duration = Duration::from_millis(100);

/// How long the body of this request is, `None` where the head leaves that to
/// the program to judge. `Expect: 100-continue` asks for a word first, which
/// the host says.
pub(crate) fn framed(head: &str) -> Option<u64> {
    let mut found = None;
    for line in head.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if ["transfer-encoding", "upgrade"]
            .iter()
            .any(|other| name.eq_ignore_ascii_case(other))
            || (name.eq_ignore_ascii_case("expect")
                && !value.trim().eq_ignore_ascii_case("100-continue"))
        {
            return None;
        }
        if name.eq_ignore_ascii_case("content-length") {
            if found.is_some() {
                return None;
            }
            found = Some(value.trim());
        }
    }
    let Some(size) = found else {
        return Some(0);
    };
    let digits = size.bytes().all(|b| b.is_ascii_digit());
    size.parse().ok().filter(|_| digits)
}

/// Whether `have` bytes after this head are all that the request has.
fn all_in(head: &str, have: usize) -> bool {
    framed(head).is_some_and(|size| size <= have as u64)
}

/// Reads and drops what a client sent behind its request. True once it has
/// closed. Bounded, so one that keeps sending does not hold the program.
fn hung_up(mut client: &TcpStream) -> bool {
    let mut rest = [0; 4096];
    for _ in 0..16 {
        match client.read(&mut rest) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(error) => return left(&error),
        }
    }
    false
}

/// The client of the long request on this thread closed its connection.
fn departed() -> bool {
    VISITOR.with_borrow_mut(|visitor| {
        let Some(visitor) = visitor else {
            return false;
        };
        if !visitor.left && visitor.looked.elapsed() >= LOOK {
            visitor.looked = Instant::now();
            // A socket that waits does so for no time here. Whoever reads it
            // sets its own limit again.
            let _ = visitor
                .client
                .set_read_timeout(Some(Duration::from_millis(1)));
            // The request is all in, so what comes now is no part of it, and
            // the end of the stream shows only behind it.
            visitor.left = hung_up(&visitor.client);
        }
        visitor.left
    })
}

/// No longer than this thread may wait before it looks again.
fn until_next_look(budget: Duration) -> Duration {
    match VISITOR.with_borrow(Option::is_some) {
        true => budget.min(LOOK),
        false => budget,
    }
}

/// What another thread sends before `deadline`, `None` once it has gone. Gives
/// up as soon as the client of a long request has left.
pub(crate) fn receive<T>(from: &mpsc::Receiver<T>, deadline: Instant) -> Checked<Option<T>> {
    loop {
        let mut budget = until_next_look(deadline.saturating_duration_since(Instant::now()));
        // A Ctrl+C that reaches this process alone ends no wait by itself.
        if crate::meter::tidy::watching() || SINKS.load(Ordering::SeqCst) {
            budget = budget.min(LOOK_OVER);
        }
        match from.recv_timeout(budget) {
            Ok(sent) => return Ok(Some(sent)),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) if over() => return Err("KS_TIMEOUT"),
            Err(mpsc::RecvTimeoutError::Timeout) => check(deadline)?,
        }
    }
}

/// How long to sleep now, before `deadline` or the next look.
pub(crate) fn pause(deadline: Instant, most: Duration) -> Checked<Duration> {
    check(deadline)?;
    Ok(deadline.saturating_duration_since(Instant::now()).min(most))
}

/// What would quietly not work in a service that starts now. A line has the
/// same words every time, and what differs is in its fields.
fn notices<'a>(public: Option<&Path>, mut reads: impl Iterator<Item = &'a PathBuf>) {
    let seen = AT_START.load(Ordering::Relaxed);
    if seen & FILES != 0
        && let Some(public) = public
        && let Some(read) = reads.find(|read| public.starts_with(read))
    {
        announce(format_args!(
            "Public files are not sent without a route, because --read holds the --public folder. Give --read another folder public=\"{}\" read=\"{}\"",
            public.display(),
            read.display()
        ));
    }
    let (script, connect) = (seen / SCRIPT % 4, seen / CONNECT % 4);
    let message = match script.max(connect) {
        0 => return,
        1 => "The Content-Security-Policy of kscript.json may stop live components",
        _ => "The Content-Security-Policy of kscript.json stops live components",
    };
    let level = |level: u8| ["allowed", "may", "stops"][usize::from(level.min(2))];
    announce(format_args!(
        "{message}: it must allow script-src 'self' and connect-src 'self' setting=http.headers script={} connect={}",
        level(script),
        level(connect)
    ));
}

/// What a person who starts a service needs to know. It is no log.
fn announce(line: std::fmt::Arguments) {
    #[cfg(feature = "debug")]
    if crate::runtime::told("console", &format!("{line}\n")) {
        return;
    }
    // Every worker waits while this is said, and nobody may read it.
    crate::runtime::report(line);
}

/// Runs a program for each connection that `next` hands over, as `run` does
/// for those it accepts. The outer error is a right that cannot be given.
#[cfg(feature = "testing")]
pub(crate) fn asked<E>(
    flags: &[String],
    next: impl Fn() -> Option<TcpStream>,
    execute: impl Fn() -> Result<(), E>,
    error_code: fn(&E) -> &str,
) -> Result<Result<(), E>, String> {
    configure_test(flags)?;
    HOST.with_borrow_mut(|host| {
        host.serve = true;
        host.private = true;
        host.listen = Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
    });
    let execute = || {
        let Some(stream) = next() else {
            return Ok(());
        };
        if let Ok(peer) = stream.peer_addr() {
            HOST.with_borrow_mut(|host| host.pending = Some((stream, peer)));
        }
        execute()
    };
    let result = worker(execute, error_code);
    // The helpers keep a service of their own, with the data of this app.
    crate::ahead::close();
    HOST.set(Host::default());
    Ok(result)
}

// The serve subcommand, or a plain run of an entry whose locked manifest
// delegates listen, grants the default loopback listener.
// A run or standalone program still needs both --serve and a listener.
/// The front of HTTPS has said the address that visitors use. Only what carries
/// its secret is believed, and a public front makes the site public: no reload.
#[cfg(feature = "ide")]
pub(crate) fn behind_front(secret: String, public: bool) -> Result<(), String> {
    HOST.with_borrow_mut(|host| {
        host.announce_http = false;
        host.public = public;
        host.trust.expect(secret)?;
        host.trust.front = true;
        host.sockets.trust(host.trust.clone());
        Ok::<_, &'static str>(())
    })
    .map_err(str::to_owned)
}

pub fn configure_serve(flags: &[String]) -> Result<(), String> {
    configure_host(flags, true)
}

// A failed configuration must revoke all rights and close any old sockets.
fn configure_host(flags: &[String], serve_command: bool) -> Result<(), String> {
    HOST.set(Host::default());
    NOTES.take();
    crate::seal::check()?;
    let mut host = Host {
        serve: serve_command,
        announce_http: serve_command,
        ..Host::default()
    };
    let mut args = flags.iter();
    while let Some(flag) = args.next() {
        if flag == "--serve" && !host.serve {
            host.serve = true;
            continue;
        }
        if flag == "--dev" && serve_command {
            host.dev = true;
            continue;
        }
        if flag == "--app-data" && host.apps.is_none() {
            host.apps = Some(None);
            continue;
        }
        if flag == "--read-computer" && !host.computer {
            host.computer = true;
            continue;
        }
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or(DENIED)?;
        match flag.as_str() {
            "--deadline" if host.until.is_none() => {
                let seconds = Duration::from_secs(budget(value, u64::MAX)?);
                host.until = Some(Instant::now().checked_add(seconds).ok_or(DENIED)?);
                host.budget = Some(seconds);
            }
            "--steps" if host.steps.is_none() => {
                let steps = budget(value, MAX_RUN_STEPS as u64)?;
                host.steps = Some(steps as usize);
            }
            "--workers" if host.workers.is_none() => {
                host.workers = Some(
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=32).contains(n) && n.to_string() == *value)
                        .ok_or(DENIED)?,
                );
            }
            "--log-format" | "--log-level"
                if !std::mem::replace(&mut host.log[usize::from(flag == "--log-level")], true) =>
            {
                crate::log::set(flag, value).ok_or("KS_USAGE")?
            }
            "--memory" if host.memory.is_none() => host.memory = Some(value.clone()),
            "--log-file" => crate::log::file(value).ok_or("KS_USAGE")?,
            "--socket-idle" if host.socket_idle.is_none() => {
                host.socket_idle = Some(budget(value, 3600)?);
            }
            // Only shorter than the 5 s default: a longer head wait would
            // weaken it.
            "--socket-head" if host.socket_head.is_none() => {
                host.socket_head = Some(budget(value, 5)?);
            }
            "--socket-per-ip" if host.socket_per_ip.is_none() => {
                host.socket_per_ip = Some(budget(value, 256)?);
            }
            "--trust-proxy" => host.trust.add(value).map_err(|why| {
                crate::runtime::report(format_args!("{why}"));
                DENIED
            })?,
            "--connect" if host.connect.is_none() => {
                host.connect = Some(crate::connect::grant(value)?)
            }
            "--service" if host.own.grant(value)? => {}
            "--service" if host.provider.is_none() => {
                host.provider = Some(crate::process::grant(value)?)
            }
            "--exec" if host.exec.len() < crate::process::MAX_PROGRAMS => {
                let (name, path) = crate::process::named(value)?;
                if host.exec.iter().any(|(taken, _)| *taken == name) {
                    return Err(DENIED.into());
                }
                host.exec.push((name, path));
            }
            "--read-env"
                if host.env.len() < MAX_ENV && env_name(value) && !host.env.contains(value) =>
            {
                host.env.push(value.clone())
            }
            "--read" | "--write" | "--edit" => host.grant_folder(flag, value)?,
            "--public" if host.assets.is_none() => host.assets = Some(root(value)?),
            "--port" if serve_command && host.listen.is_none() => {
                let port = value
                    .parse::<u16>()
                    .ok()
                    .filter(|p| p.to_string() == *value)
                    .ok_or(DENIED)?;
                host.listen = Some(SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
            }
            "--listen" | "--listen-public" if host.listen.is_none() => {
                let addr = listen_address(flag, value)?;
                host.listen = Some(addr);
                host.public = flag == "--listen-public";
            }
            _ => return Err(DENIED.into()),
        }
    }
    // A built site started with `--serve` alone: its own computer only.
    if host.serve && !serve_command && host.listen.is_none() {
        host.listen = Some((Ipv4Addr::LOCALHOST, 8080).into());
    }
    // A file created in one folder and changed in another would be two files.
    // So it is for the folders without a name, and for those of each name.
    let slots = host.further.iter_mut().map(|f| (&mut f.write, &f.edit));
    for (write, edit) in std::iter::once((&mut host.write, &host.edit)).chain(slots) {
        let Some(edit) = edit else { continue };
        if write.get_or_insert_with(|| edit.clone()) != edit {
            return Err(DENIED.into());
        }
        // Replacing a granted program would grant every other one.
        let programs = host.exec.iter().map(|(_, path)| path);
        let mut programs = programs.chain(&host.provider);
        if programs.any(|program| program.starts_with(edit)) || host.own.within(edit) {
            return Err(DENIED.into());
        }
    }
    // A writable public folder would publish whatever the program stores.
    if let Some(public) = &host.assets {
        let writes = host.further.iter().map(|f| &f.write);
        let mut writes = std::iter::once(&host.write).chain(writes).flatten();
        if writes.any(|write| public.starts_with(write) || write.starts_with(public)) {
            return Err(DENIED.into());
        }
    }
    if serve_command {
        host.listen
            .get_or_insert(SocketAddr::from((Ipv4Addr::LOCALHOST, 8000)));
    }
    // Socket limits belong to a service.
    if !host.serve
        && (host.socket_idle.is_some()
            || host.socket_head.is_some()
            || host.socket_per_ip.is_some()
            || !host.trust.is_empty())
    {
        return Err(DENIED.into());
    }
    host.sockets
        .configure(host.socket_idle, host.socket_head, host.socket_per_ip);
    host.sockets.trust(host.trust.clone());
    if (host.serve && host.listen.is_none()) || (host.workers.is_some() && !host.serve) {
        return Err(DENIED.into());
    }
    // These bound a whole run. Each request keeps the limits it has.
    if (host.until.is_some() || host.steps.is_some()) && (host.serve || host.listen.is_some()) {
        return Err("KS_USAGE".into());
    }
    // A service that cannot fit says so now, not at some request.
    if host.serve || host.memory.is_some() {
        crate::memory::configure(host.memory.as_deref())?;
    }
    host.ask = !host.serve && host.listen.is_none() && std::env::var_os(FRAMES.0).is_none();
    HOST.set(host);
    two_for_long_routes();
    Ok(())
}

// Canonical decimal from 1 to the ceiling.
fn budget(value: &str, ceiling: u64) -> Checked<u64> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=ceiling).contains(n) && n.to_string() == value)
        .ok_or(DENIED)
}

/// Run flags that change a budget. They need configuration even without host calls.
pub fn budget_flag(flag: &str) -> bool {
    matches!(flag, "--deadline" | "--steps" | "--memory")
}

/// One address of one machine. An IPv4 address written as IPv6 is refused, so
/// that each has one spelling.
fn unicast(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => !(ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast()),
        IpAddr::V6(ip) => {
            !(ip.is_unspecified() || ip.is_multicast() || ip.to_ipv4_mapped().is_some())
        }
    }
}

/// The address of `--listen` or `--listen-public`, when it may be listened on.
pub(crate) fn listen_address(flag: &str, value: &str) -> Result<SocketAddr, String> {
    let addr = match value.parse::<SocketAddr>() {
        Ok(addr) => addr,
        Err(_) if flag == "--listen-public" => named(value)?,
        Err(_) => return Err(DENIED.into()),
    };
    let ip = addr.ip();
    let here = ip == IpAddr::V4(Ipv4Addr::LOCALHOST) || ip == IpAddr::V6(Ipv6Addr::LOCALHOST);
    // A scope or a flow label would say more than the address does.
    let plain = match addr {
        SocketAddr::V6(v6) => v6.scope_id() == 0 && v6.flowinfo() == 0,
        SocketAddr::V4(_) => true,
    };
    if (flag == "--listen" && !here)
        || !plain
        || !(unicast(ip) || flag == "--listen-public" && ip.is_unspecified())
    {
        return Err(DENIED.into());
    }
    Ok(addr)
}

/// Resolves `NAME:PORT` to the one address of this machine that the name points at.
fn named(value: &str) -> Result<SocketAddr, String> {
    let mut local: Vec<SocketAddr> = value
        .to_socket_addrs()
        .map_err(|_| DENIED)?
        // A name stands for an IPv4 address. Write an IPv6 one itself.
        .filter(SocketAddr::is_ipv4)
        .filter(|addr| unicast(addr.ip()) && std::net::UdpSocket::bind((addr.ip(), 0)).is_ok())
        .collect();
    local.sort();
    local.dedup();
    match local[..] {
        [addr] => Ok(addr),
        _ => Err(DENIED.into()),
    }
}

// When a program must end, and whether that is its own limit: a longer
// `timeout` helps only then.
fn process_deadline(limit: i64, outer: Option<Instant>) -> Checked<(Instant, bool)> {
    let ms = u64::try_from(limit)
        .ok()
        .filter(|ms| (1..=MAX_PROCESS_MS).contains(ms))
        .ok_or(LIMIT)?;
    let own = Instant::now() + Duration::from_millis(ms);
    Ok(match outer {
        Some(outer) if outer <= own => (outer, false),
        _ => (own, true),
    })
}

impl Host {
    /// Holds the run to a task's time, so that whatever honours `--deadline`
    /// honours it too, and gives the run its own time back after the task.
    fn run_task(&mut self, task: &str, limit: i64) {
        if let Some((until, deadline, _)) = self.limited.take() {
            (self.until, self.deadline) = (until, deadline);
        }
        self.running = task.into();
        let limit = Duration::from_millis(limit.try_into().unwrap_or(0));
        let Some(end) = Instant::now()
            .checked_add(limit)
            .filter(|_| !task.is_empty())
        else {
            return;
        };
        self.limited = Some((self.until, self.deadline, end));
        self.until = Some(self.until.map_or(end, |until| until.min(end)));
        self.deadline = self.deadline.map(|deadline| deadline.min(end));
    }

    /// A variable of the shell, or what a debugger gives in its place, for a
    /// name that is allowed.
    fn shell(&self, name: &str) -> Option<std::ffi::OsString> {
        #[cfg(feature = "testing")]
        if let Some((names, stop)) = WITHHELD.get()
            && names.iter().any(|n| n == name)
        {
            stop("--read-env");
        }
        if !self.env.iter().any(|n| n == name) {
            return None;
        }
        #[cfg(feature = "debug")]
        if let Some(value) = self.given.get(name) {
            return value.clone().map(Into::into);
        }
        std::env::var_os(name)
    }

    /// Lets the provider fetch an answer of any size and writes it to a file,
    /// which has its name only once all of it is there. The provider never
    /// learns the name. An answer without a file, such as a 404, is no error.
    fn fetch(&mut self, args: &Val, file: &str, limit: i64, replace: bool) -> Checked<Val> {
        // Only a reply without a file ends the writing with this.
        const NO_FILE: &str = "";
        let provider = self.provider.as_deref().ok_or(DENIED)?;
        let outer = self.deadline.into_iter().chain(self.until).min();
        let (deadline, own) = process_deadline(limit, outer)?;
        let mut hash = crate::sha256::Parts::new();
        let mut reply = None;
        let service = &mut self.service;
        let mut write = |file: &fs::File| {
            let mut keep = |part: &[u8]| {
                hash.add(part);
                send(file, part, deadline)
            };
            let (answer, all) = service.fetch(provider, args, deadline, &mut keep)?;
            reply = Some(answer);
            if all { Ok(()) } else { Err(NO_FILE) }
        };
        let (name, file) = further(file);
        let [_, create, edit] = match name {
            None => [&self.read, &self.write, &self.edit],
            Some(name) => {
                let found = self.further.iter().find(|f| f.name == name);
                let f = found.ok_or(DENIED)?;
                [&f.read, &f.write, &f.edit]
            }
        };
        let done = if replace {
            let root = Some(edit).filter(|root| root.is_some());
            crate::disk::replace_by(root.ok_or("KS_EDIT")?, file, deadline, write).map(drop)
        } else {
            whole(create, file, deadline, false, |file| {
                write(file).and_then(|()| kept(file))
            })
        };
        let (code, mut values) = match (done, reply) {
            (Ok(()) | Err(NO_FILE), Some(Reply::Provider(code, values, _))) => (code, values),
            // What the disk or the network does is not the program's mistake.
            (Err("KS_EXISTS"), _) => ("exists".into(), vec![]),
            (Err("KS_SERVICE"), _) => ("unavailable".into(), vec![]),
            (Err("KS_IO"), _) => ("disk".into(), vec![]),
            (Err("KS_TIMEOUT"), _) if own => ("timeout".into(), vec![]),
            (Err(code), _) => return Err(code),
            _ => return Err("KS_SERVICE"),
        };
        // In the place of the text of an ordinary answer.
        if code.is_empty() {
            if values.len() < 2 {
                return Err("KS_SERVICE");
            }
            let (size, sha256) = if done.is_ok() {
                hash.end()
            } else {
                (0, String::new())
            };
            values.splice(1..2, [size.to_string(), sha256]);
        }
        Ok(Reply::Provider(code, values, None).value())
    }

    /// An operation on files in a folder of the application itself. The folders
    /// that were granted take no part in it, so there is nothing to put back.
    fn app(
        &self,
        app: &str,
        kind: &str,
        name: &str,
        args: &[Val],
        deadline: Instant,
    ) -> Checked<Val> {
        let given = self.apps.as_ref().ok_or(DENIED)?;
        let folder = crate::app_folders::folder(app, kind, given.as_deref())?;
        // A page or a program that is started may not be one it can change.
        let programs = self.exec.iter().map(|(_, path)| path);
        let mut fixed = programs.chain(&self.provider).chain(&self.assets);
        let public = self.assets.as_ref();
        if fixed.any(|path| path.starts_with(&folder))
            || public.is_some_and(|public| folder.starts_with(public))
        {
            return Err(DENIED);
        }
        let shown = folder.to_str().map(|path| without_long_prefix(path).into());
        match (name, args) {
            ("path", []) => shown.map(Val::Str).ok_or("KS_UTF8"),
            (name, args) => Self::within(&Some(folder), name, args, deadline),
        }
    }

    /// A file operation whose names are all below `root`.
    fn within(root: &Option<PathBuf>, name: &str, args: &[Val], deadline: Instant) -> Checked<Val> {
        let folders = Folders {
            read: root,
            write: root,
            edit: root,
            public: &None,
            others: &[],
        };
        match (name, args) {
            ("hostRead", [Val::Str(file)]) => {
                let bytes = read_whole(root, file, deadline)?;
                text_of(bytes).map(|text| Val::Str(text.into()))
            }
            ("hostReadBytes", [Val::Str(file), Val::Int(from), length]) => {
                part(root, file, *from, length, deadline).map(|bytes| Val::Bytes(bytes.into()))
            }
            ("hostReadOrNull", [Val::Str(file), Val::Bool(bytes)]) => {
                read_or_null(root, file, *bytes, deadline)
            }
            ("hostReadLines", args) => crate::lines::call(root, args, deadline),
            ("hostWrite", [Val::Str(file), data]) => create(root, file, data, deadline),
            (name, args) => crate::disk::call(name, args, &folders, deadline),
        }
    }

    /// The operations in `AHEAD`, on the caller and on a helper alike.
    fn read(&mut self, name: &str, args: &[Val], deadline: Instant) -> Checked<Reply> {
        match (name, args) {
            // What a built program carries needs no flag to be read. With
            // `--read` the disk answers, as before.
            ("hostRead", [Val::Str(file)])
                if self.read.is_none() && carried_file(file).is_some() =>
            {
                let bytes = carried_file(file).ok_or(DENIED)?;
                large(bytes.len())?;
                let text = std::str::from_utf8(bytes).map_err(|_| "KS_UTF8")?;
                Ok(Reply::Text(text.to_owned()))
            }
            ("hostReadBytes", [Val::Str(file), Val::Int(from), length])
                if self.read.is_none() && carried_file(file).is_some() =>
            {
                let bytes = carried_file(file).ok_or(DENIED)?;
                let from = usize::try_from(*from).map_err(|_| "KS_ARGUMENT")?;
                let rest = bytes.get(from..).unwrap_or_default();
                let length = match length {
                    Val::Null => rest.len(),
                    Val::Int(length) => usize::try_from(*length).map_err(|_| "KS_ARGUMENT")?,
                    _ => return Err("KS_TYPE"),
                };
                let part = &rest[..length.min(rest.len())];
                match args.last() {
                    Some(Val::Null) => large(part.len())?,
                    _ if part.len() > MAX_BYTES => return Err(LIMIT),
                    _ => {}
                }
                Ok(Reply::Bytes(part.to_vec()))
            }
            ("hostRead", [Val::Str(file)]) => {
                let (root, file) = self.to_read(file)?;
                let (root, file) = scratch_or(&self.scratch, root, file)?;
                let bytes = read_whole(&root, file, deadline)?;
                text_of(bytes).map(Reply::Text)
            }
            ("hostReadBytes", [Val::Str(file), Val::Int(from), length]) => {
                let (root, file) = self.to_read(file)?;
                let (root, file) = scratch_or(&self.scratch, root, file)?;
                part(&root, file, *from, length, deadline).map(Reply::Bytes)
            }
            ("hostRedisRead", [args]) => {
                crate::connect::read(self.connect.ok_or(DENIED)?, args, deadline).map(Reply::Text)
            }
            ("hostServiceRead", [args]) => self.service.call(
                self.provider.as_deref().ok_or(DENIED)?,
                args,
                true,
                deadline,
            ),
            _ => Err("KS_TYPE"),
        }
    }
}

/// `ip`, `scheme` and `visitor` of who asks: added to the request that the
/// adapter passes, or a map of their own. A request that a test made has none.
fn with_peer(seen: Option<crate::proxy::Seen>, into: Val) -> Val {
    let Some(seen) = seen else { return into };
    let mut map = match into {
        Val::Map(map) => map,
        _ => Shared::new(crate::values::Entries::new()),
    };
    let ip = Val::Str(seen.ip.to_string().into());
    // An IPv4 address is its own network.
    let visitor = match seen.ip {
        std::net::IpAddr::V4(_) => ip.clone(),
        std::net::IpAddr::V6(_) => Val::Str(seen.network().into()),
    };
    let scheme = Val::Str(if seen.https { "https" } else { "http" }.into());
    let fields = map.make_mut();
    fields.insert("ip".to_owned(), ip);
    fields.insert("scheme".to_owned(), scheme);
    fields.insert("visitor".to_owned(), visitor);
    Val::Map(map)
}

/// A window is for the one person at this computer: no service has one. A wait
/// without an end would hold its worker, and a guarded call gives it new steps.
pub(crate) fn alone() -> Checked<()> {
    let served = |host: &Host| {
        host.serve || host.workers.is_some() || host.listen.is_some() || host.deadline.is_some()
    };
    match crate::ahead::helping() || HOST.with_borrow(served) {
        true => Err(DENIED),
        false => Ok(()),
    }
}

fn own(program: &str, fields: &Val, wait: bool) -> Checked<Val> {
    alone()?;
    let reply = HOST.with_borrow_mut(|host| host.own.call(program, fields, wait, host.until));
    // The end of the run cuts a wait short.
    reply.map_err(|code| check_run().err().unwrap_or(code))
}

pub(crate) fn own_gone() -> bool {
    HOST.with_borrow_mut(|host| host.own.gone())
}

/// Whether the frame of a program starts with a mark that only the host
/// writes, in front of a frame of its own.
fn marked(fields: Option<&Val>) -> bool {
    let Some(Val::List(fields)) = fields else {
        return false;
    };
    matches!(fields.first(), Some(Val::Str(word)) if matches!(&**word, "read" | "held" | "within" | "stream"))
}

pub fn call(name: &str, stack: &mut Vec<Val>) -> Result<Val, String> {
    // The compiler proves that a `check:` of a type reaches no host call. This
    // holds if that proof is ever wrong.
    if crate::refinement::checking() {
        return Err("KS_CHECK".into());
    }
    let count = match name {
        "hostSettingReady" => 0,
        "hostSettingKept" | "hostSettingFailed" => 1,
        "hostSetting" | "hostSettingKeep" | "hostSettingOverride" => 2,
        "hostService" | "hostServiceRead" | "hostRedisRead" | "hostRead" | "hostReceive"
        | "hostReceiveBytes" | "hostByteLength" | "hostFileInfo" | "hostSocket" => 1,
        "hostProcess" | "hostSendFile" | "hostReadBytes" | "hostBodyBytes" | "hostServiceSave"
        | "hostServiceReplace" => 3,
        "hostSendRange" | "hostSendPublic" => 6,
        "hostReceiveRaw" | "hostBodyParts" => 1,
        "hostExchange" | "hostWrite" | "hostSend" | "hostBodyAccept" | "hostBodySave"
        | "hostServiceBytes" => 2,
        "hostNamed" | "hostEnv" | "hostStat" | "hostCreated" | "hostCreateFolder" | "hostAsk"
        | "hostAskHidden" | "hostAskKey" | "hostPrintError" | "hostRoute" | "hostDigest"
        | "hostRandom" | "hostSetClock" | "hostErrorPage" | "hostExtend" => 1,
        "hostList" | "hostCopy" | "hostReplace" | "hostAppend" | "hostMove" | "hostDelete"
        | "hostNote" | "hostTell" | "hostCookie" | "hostReadOrNull" => 2,
        "hostSeal" => 3,
        "hostReadLines" | "hostApp" => 4,
        "hostClock" | "hostTerminal" | "hostNear" | "hostInRequest" | "hostCookies" | "hostOs"
        | "hostScript" | "hostSinkLine" | "hostTemp" | "hostUser" | "hostMachine" => 0,
        "hostSleep" => 1,
        "hostLogs" | "hostPeer" => 1,
        "hostRunning" => 2,
        "hostLog" => 4,
        "hostOwn" | "hostOwnWait" if crate::own::HERE => 2,
        #[cfg(feature = "testing")]
        "hostLogged" => 0,
        #[cfg(feature = "testing")]
        crate::test_app::CALL => 1,
        "hostTestSent" | "hostTestSteps" | "hostTestMark" | "hostTestHeard" => 0,
        "hostTestCheck" | "hostTestFake" | "hostTestPrinted" | "hostTestBudget"
        | "hostTestRelease" => 1,
        "hostTestBuild" | "hostTestCalls" | "hostTestServer" | "hostTestSocket" => 1,
        "hostTestReplace" | "hostTestListen" => 2,
        "hostTestRun" | "hostTestExec" | "hostTestCli" => 3,
        _ => return Err(DENIED.into()),
    };
    let start = stack.len().checked_sub(count).ok_or("KS_STACK")?;
    let mut args = stack.drain(start..);
    // The first instructions of a program with a `log.send` function ask.
    if name == "hostSinkLine" {
        let line = SINK_LINE.with_borrow(Clone::clone);
        return Ok(line.map_or(Val::Null, |line| Val::Str(line.as_str().into())));
    }
    // Every program can log, also before a request, and nothing hidden is in it.
    if name.starts_with("hostLog") {
        return crate::log::call(name, args.as_slice()).map_err(str::to_owned);
    }
    // A declared setting is read by every worker alike, may be secret and
    // stays in the program.
    if name.starts_with("hostSetting") {
        let shell = |name: &str| HOST.with_borrow(|host| host.shell(name));
        return crate::settings::call(name, args.as_slice(), shell);
    }
    // Nothing hidden leaves the program: reveal it where it is sent.
    if args.as_slice().iter().any(Val::holds_hidden) {
        return Err("KS_HIDDEN".into());
    }
    // `hostServiceRead` sends listed reads only, so it refuses them itself.
    if name.starts_with("hostService")
        && name != "hostServiceRead"
        && marked(args.as_slice().first())
    {
        return Err(DENIED.into());
    }
    if crate::own::HERE {
        if let ("hostOwn" | "hostOwnWait", [Val::Str(program), fields]) = (name, args.as_slice()) {
            return own(program, fields, name == "hostOwnWait").map_err(str::to_owned);
        }
        // Closing the window ends work that goes on after it.
        if own_gone() {
            return Err("KS_SERVICE".into());
        }
    }
    if let ("hostAsk" | "hostAskHidden" | "hostAskKey", [Val::Str(question)]) =
        (name, args.as_slice())
    {
        return ask(question, name).map_err(str::to_owned);
    }
    #[cfg(feature = "testing")]
    if name == crate::test_app::CALL {
        return match args.as_slice() {
            [Val::Str(request)] => crate::test_app::answer(request),
            _ => Err("KS_TYPE".into()),
        };
    }
    if name.starts_with("hostTest") {
        #[cfg(feature = "testing")]
        return match (name, args.as_slice()) {
            _ if !crate::test_runner::calls::running() => Err("KS_TEST_ONLY".into()),
            ("hostTestBudget", [bytes]) => {
                let bytes = match bytes {
                    Val::Int(bytes) => Some(usize::try_from(*bytes).unwrap_or(0)),
                    _ => None,
                };
                Ok(Val::Int(crate::memory::narrow(bytes) as i64))
            }
            ("hostTestRelease", [Val::Int(held)]) => crate::memory::release(*held as isize)
                .map(|()| Val::Bool(true))
                .map_err(str::to_owned),
            (name, args) => crate::test_runner::calls::call(name, args),
        };
        #[cfg(not(feature = "testing"))]
        return Err("KS_TEST_ONLY".into());
    }
    // Before the first receive, all workers must follow the same startup path.
    // In particular do not duplicate an effect for every idle worker.
    // Reading the clock, random bytes or a granted variable is not an effect,
    // and a line on standard error is one that `echo` has too.
    if parallel()
        && !deadline_active()
        && !matches!(
            name,
            "hostReceive"
                | "hostByteLength"
                | "hostInRequest"
                | "hostClock"
                | "hostOs"
                | "hostScript"
                | "hostTemp"
                | "hostUser"
                | "hostMachine"
                | "hostRandom"
                | "hostEnv"
                | "hostTerminal"
                | "hostPrintError"
                | "hostTell"
                | "hostRoute"
                | "hostErrorPage"
        )
        && !matches!(args.as_slice(), [Val::Map(m)] if name == "hostSocket" && matches!(m.get("op"), Some(Val::Str(op)) if &**op == "next"))
    {
        return Err(DENIED.into());
    }
    let deadline = HOST.with_borrow(|host| {
        host.deadline.unwrap_or_else(|| {
            let limit = Instant::now() + TIMEOUT;
            host.until.map_or(limit, |until| until.min(limit))
        })
    });
    // A fake client of a test answers before any provider is looked for.
    #[cfg(feature = "testing")]
    if let Some(answer) = crate::test_runner::calls::faked(name, args.as_slice()) {
        let (values, data) = answer?;
        return Ok(Reply::Provider(String::new(), values, Some(data)).value());
    }
    if AHEAD.contains(&name) {
        let ready = || {
            HOST.with_borrow_mut(|host| match (name, &host.provider) {
                ("hostServiceRead", Some(path)) => {
                    host.service.ready(path, args.as_slice(), deadline)
                }
                _ => true,
            })
        };
        let run = || HOST.with_borrow_mut(|host| host.read(name, args.as_slice(), deadline));
        return crate::ahead::read(name, args.as_slice(), deadline, ready, run)
            .map(Reply::value)
            .map_err(str::to_owned);
    }
    // A helper thread is lent reads only. The compiler admits nothing else in
    // an entry, and this holds even if it did.
    if crate::ahead::helping() && !matches!(name, "hostByteLength" | "hostInRequest" | "hostNamed")
    {
        return Err(DENIED.into());
    }
    // Taken by value: a request that nothing else holds is not copied.
    if name == "hostPeer" {
        let seen = HOST.with_borrow(|host| host.seen);
        return Ok(with_peer(seen, args.next().unwrap_or(Val::Null)));
    }
    // A name of the run's own folder takes no part in what was granted.
    if let Some(inside) = scratch_args(name, args.as_slice())? {
        let scratch = HOST.with_borrow(|host| host.scratch.clone());
        let root = Some(scratch.folder()?);
        return Host::within(&root, name, &inside, deadline).map_err(str::to_owned);
    }
    HOST.with_borrow_mut(|host| match (name, args.as_slice()) {
        // Before each call of the service: see `service::frame_allowed`.
        ("hostNamed", [Val::Str(names)]) => {
            host.service.list(names);
            Ok(Val::Null)
        }
        ("hostExtend", [Val::Int(time)]) => host.extend(*time),
        ("hostExchange", [Val::Str(data), Val::Str(delimiter)]) => {
            crate::connect::exchange(host.connect.ok_or(DENIED)?, data, delimiter, deadline)
                .map(|text| Val::Str(text.into()))
        }
        ("hostService", [args]) => host
            .service
            .call(
                host.provider.as_deref().ok_or(DENIED)?,
                args,
                false,
                deadline,
            )
            .map(Reply::value),
        ("hostServiceBytes", [args, Val::Bytes(data)]) => host
            .service
            .call_bytes(
                host.provider.as_deref().ok_or(DENIED)?,
                args,
                data,
                deadline,
            )
            .map(Reply::value),
        (
            "hostServiceSave" | "hostServiceReplace",
            [args, Val::Str(file), Val::Duration(limit)],
        ) => host.fetch(args, file, *limit, name == "hostServiceReplace"),
        ("hostProcess", [args, Val::Duration(limit), how]) => {
            // The program's own limit, inside any request or run deadline.
            let outer = host.deadline.into_iter().chain(host.until).min();
            let (deadline, own) = process_deadline(*limit, outer)?;
            let root = host.read.as_ref().or(host.write.as_ref()).cloned();
            // As `hostEnv` finds a value, but always with a flag.
            let kept = |name: &str| {
                if !host.env.iter().any(|granted| granted == name) {
                    return Err(DENIED);
                }
                let line = || crate::settings::line(name).map(|(value, _)| value.into());
                Ok(host.shell(name).or_else(line))
            };
            crate::process::run(&host.exec, &root, kept, args, how, deadline).map_err(|code| {
                match code {
                    "KS_TIMEOUT" if own => "KS_PROCESS_TIMEOUT",
                    code => code,
                }
            })
        }
        ("hostProcess", _) => Err("KS_TYPE"),
        ("hostReadOrNull", [Val::Str(file), Val::Bool(bytes)])
            if host.read.is_none() && carried_file(file).is_some() =>
        {
            let found = carried_file(file).ok_or(DENIED)?;
            if found.len() > MAX_BYTES {
                return Err(LIMIT);
            }
            match bytes {
                true => Ok(Val::Bytes(found.to_vec().into())),
                false => std::str::from_utf8(found)
                    .map(|text| Val::Str(text.into()))
                    .map_err(|_| "KS_UTF8"),
            }
        }
        ("hostReadOrNull", [Val::Str(file), Val::Bool(bytes)]) => {
            let (root, file) = host.to_read(file)?;
            read_or_null(root, file, *bytes, deadline)
        }
        ("hostReadLines", args @ [Val::Str(file), ..])
            if host.read.is_none() && carried_file(file).is_some() =>
        {
            crate::lines::carried(carried_file(file).ok_or(DENIED)?, args)
        }
        ("hostStat", [Val::Str(name)]) if host.read.is_none() && carried_stat(name).is_some() => {
            carried_stat(name).ok_or(DENIED)
        }
        // A carried file has no time of its own.
        ("hostCreated", [Val::Str(name)])
            if host.read.is_none() && carried_stat(name).is_some() =>
        {
            Ok(Val::Null)
        }
        ("hostList", [Val::Str(name), Val::Bool(deep)])
            if host.read.is_none() && carried_list(name, *deep).is_some() =>
        {
            carried_list(name, *deep).ok_or(DENIED)
        }
        ("hostReadLines", [Val::Str(file), rest @ ..]) => {
            let (root, file) = host.to_read(file)?;
            let args = [&[Val::Str(file.into())], rest].concat();
            crate::lines::call(root, &args, deadline)
        }
        ("hostReadLines", args) => crate::lines::call(&host.read, args, deadline),
        (
            "hostApp",
            [
                Val::Str(app),
                Val::Str(kind),
                Val::Str(name),
                Val::List(args),
            ],
        ) => host.app(app, kind, name, args, deadline),
        ("hostClock", []) => clock(),
        ("hostOs", []) => Ok(Val::Str(std::env::consts::OS.into())),
        ("hostScript", []) => script_folder().map(|folder| Val::Str(folder.into())),
        ("hostTemp" | "hostUser" | "hostMachine", []) if !host.computer => Err(DENIED),
        ("hostTemp", []) => temporary_folder().map(|folder| Val::Str(folder.into())),
        ("hostUser", []) => Ok(Val::Str(account().into())),
        ("hostMachine", []) => Ok(Val::Str(crate::meter::machine::name().into())),
        ("hostSleep", [Val::Duration(time)]) => {
            sleep(*time, host.deadline.into_iter().chain(host.until).min())
        }
        ("hostRandom", [Val::Int(count)]) => random(*count),
        ("hostSetClock", [Val::Int(at)]) => set_clock(Some(*at)),
        ("hostSetClock", [Val::Null]) => set_clock(None),
        ("hostNote", [Val::Str(name), value]) => NOTES.with_borrow_mut(|notes| {
            let before = match value {
                Val::Null => notes.get(&**name).cloned(),
                _ if notes.len() >= MAX_NOTES => return Err(LIMIT),
                _ => notes.insert(name.to_string(), value.clone()),
            };
            Ok(before.unwrap_or(Val::Null))
        }),
        ("hostSeal", [Val::Str(text), stamp, Val::Int(seconds)]) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let now = now.map_err(|_| "KS_IO")?.as_secs();
            match stamp {
                // Never for a stamp, which a visitor sends.
                Val::Null if *seconds < 0 => Ok(Val::Str(crate::seal::name(text).into())),
                Val::Null => Ok(Val::Str(crate::seal::sign(text, now).into())),
                Val::Str(stamp) if crate::seal::holds(text, stamp, now, *seconds) => {
                    Ok(Val::Str(stamp.clone()))
                }
                _ => Ok(Val::Null),
            }
        }
        // Read at the call, never at build time. Errors carry codes only. A
        // `.env` file of the project needs no flag, the shell does.
        ("hostEnv", [Val::Str(name)]) => {
            let granted = host.env.iter().any(|n| n.as_str() == &**name);
            match host.shell(name) {
                None => match crate::settings::line(name) {
                    Some((value, _)) => Ok(Val::Str(value.into())),
                    None if granted => Ok(Val::Null),
                    None => Err(DENIED),
                },
                Some(value) if value.len() > MAX_ENV_BYTES => Err(LIMIT),
                Some(value) => value
                    .into_string()
                    .map(|v| Val::Str(v.into()))
                    .map_err(|_| "KS_UTF8"),
            }
        }
        ("hostWrite", [Val::Str(file), data]) => {
            let (root, file) = host.to_write(file)?;
            create(root, file, data, deadline)
        }
        ("hostTerminal", []) => Ok(crate::asking::screen(host.ask)),
        ("hostPrintError", [Val::Str(text)]) => {
            crate::runtime::report(format_args!("{}", &**text));
            Ok(Val::Bool(true))
        }
        // What an answer got wrong is for the developer alone.
        ("hostTell", [Val::Str(text), Val::Bool(always)]) => {
            if !text.is_empty() && (*always || host.near) {
                crate::runtime::report(format_args!("{}", &**text));
            }
            Ok(Val::Bool(host.near))
        }
        ("hostErrorPage", [Val::Str(page)]) => {
            host.error_page.clear();
            host.error_page.push_str(page);
            Ok(Val::Bool(true))
        }
        ("hostRoute", [Val::Str(pattern)]) => {
            host.route.clear();
            host.route.push_str(pattern);
            Ok(Val::Bool(true))
        }
        // The lines that every answer to this request carries. Without a line it
        // says whether there is still an answer to come.
        ("hostCookie", [Val::Str(name), Val::Str(line)]) => {
            let cookies = &mut host.cookies;
            cookies.retain(|(known, _)| **known != **name);
            let room = host.stream.is_some() && cookies.len() < COOKIES;
            if room && !line.is_empty() {
                cookies.push((name.to_string(), line.to_string()));
            }
            Ok(Val::Bool(room))
        }
        ("hostCookies", []) => {
            let lines: String = host.cookies.iter().map(|(_, line)| &**line).collect();
            Ok(Val::Str(lines.into()))
        }
        ("hostSocket", [Val::Map(request)]) => host.socket(request, deadline),
        ("hostReceive", [Val::Str(delimiter)]) => host.receive(delimiter, deadline),
        ("hostReceiveBytes", [Val::Int(size)]) => host.receive_bytes(*size, deadline),
        // Whether the visitor is on this computer.
        ("hostNear", []) => {
            let peer = host.stream.as_ref().map(|c| c.socket.peer_addr());
            let near = |peer: std::net::SocketAddr| peer.ip().is_loopback();
            Ok(Val::Bool(peer.is_some_and(|p| p.is_ok_and(near))))
        }
        ("hostReceiveRaw", [Val::Int(size)]) => host.receive_raw(*size, deadline),
        ("hostBodyAccept", [Val::Int(size), Val::Str(boundary)]) => {
            host.accept_body(*size, boundary, deadline)
        }
        ("hostBodyParts", [Val::Str(boundary)]) => {
            let part = |part: &crate::bodies::Part| {
                Val::Map(Shared::new(crate::values::Entries::from([
                    ("head".into(), Val::Str(part.head.as_str().into())),
                    ("size".into(), Val::Int(part.size as i64)),
                    ("text".into(), Val::Bool(part.text)),
                ])))
            };
            BODY.with_borrow_mut(|body| {
                let Some(body) = body else {
                    return Ok(Val::Bool(false));
                };
                Ok(body.parts(boundary)?.map_or(Val::Null, |parts| {
                    Val::List(Shared::new(parts.iter().map(part).collect()))
                }))
            })
        }
        ("hostBodyBytes", [Val::Int(part), Val::Int(from), Val::Int(length)]) => BODY
            .with_borrow_mut(|body| {
                let body = body.as_mut().ok_or("KS_STREAM")?;
                body.bytes(*part, *from, *length, deadline).map(Val::Bytes)
            }),
        ("hostBodySave", [Val::Int(part), Val::Str(file)]) => {
            let (root, file) = host.to_write(file)?;
            BODY.with_borrow_mut(|body| {
                let body = body.as_mut().ok_or("KS_STREAM")?;
                let saved = whole(root, file, deadline, false, |file| {
                    body.copy(*part, file, deadline)?;
                    kept(file)
                });
                // Which names are taken is up to other visitors.
                match saved {
                    Err("KS_EXISTS") => Ok(Val::Bool(false)),
                    saved => saved.map(|()| Val::Bool(true)),
                }
            })
        }
        // Whether the few seconds of a request are all there is.
        ("hostInRequest", []) => Ok(Val::Bool(host.deadline.is_some())),
        // The task of a scheduler that runs from here on, or none, and the time
        // that it has: see `told`. Says whether this round follows another.
        ("hostRunning", [Val::Str(task), Val::Duration(limit)]) => {
            if !task.is_empty() {
                crate::runtime::tasked(true);
            }
            host.run_task(task, *limit);
            Ok(Val::Bool(crate::runtime::follows()))
        }
        ("hostByteLength", [Val::Str(text)]) => Ok(Val::Int(text.len() as i64)),
        // The tag of an answer that a browser may keep.
        ("hostDigest", [Val::Str(text)]) => {
            Ok(Val::Str(crate::sha256::digest(text.as_bytes()).into()))
        }
        ("hostFileInfo", [Val::Str(file)]) => {
            // `?` asks for a path that no route answers. Without a folder of
            // files there is just no such file. No visitor can write it here,
            // because a path ends at a question mark.
            let (raw, public) = match file.strip_prefix('?') {
                Some(rest) if host.assets.is_none() => (rest, None),
                Some(rest) => (rest, host.assets.as_deref()),
                None => (&**file, Some(host.assets.as_deref().ok_or(DENIED)?)),
            };
            let near = host.near;
            let note = |why: &str| {
                if near {
                    crate::runtime::report(format_args!("Not served: {raw}. {why}"));
                }
            };
            let Some(root) = public else {
                return Ok(Val::Null);
            };
            let found = host.files.info(root, raw, deadline, note)?;
            // The program can read this one itself, and may have a check of its
            // own before it answers with it. That needs no second address.
            if raw.len() < file.len() && !matches!(found, Val::Null) && {
                let further = host.further.iter().map(|f| &f.read);
                let mut reads = std::iter::once(&host.read).chain(further);
                reads.any(|read| crate::files::below(root, raw, read))
            } {
                note("It is below the --read folder, so only a route sends it");
                return Ok(Val::Null);
            }
            Ok(found)
        }
        ("hostSendFile", [Val::Str(head), Val::Str(file), Val::Str(sha256)]) => {
            host.listen.ok_or(DENIED)?;
            let root = host.assets.as_deref().ok_or(DENIED)?;
            let head = payload(head)?;
            // A changed file leaves the reply socket for an error response.
            let Some((body, seen)) = host.files.unchanged(root, file, sha256, deadline) else {
                return Ok(Val::Bool(false));
            };
            check(deadline)?;
            let stream = host.stream.take().ok_or("KS_STREAM")?;
            let rest = crate::files::Rest::new(body, seen);
            host.deliver(stream, [head, b""], Some(rest), deadline)?;
            host.told(head, None);
            Ok(Val::Bool(true))
        }
        (
            "hostSendRange" | "hostSendPublic",
            [
                Val::Str(head),
                Val::Str(file),
                Val::Int(from),
                Val::Int(length),
                Val::Int(size),
                Val::Int(changed),
            ],
        ) => {
            host.listen.ok_or(DENIED)?;
            let public = name == "hostSendPublic";
            let (root, file) = match public {
                true => (&host.assets, &**file),
                false => host.to_read(file)?,
            };
            let folder = root.as_deref().ok_or(DENIED)?;
            let head = payload(head)?;
            let part = (*from, *length);
            let found = match public {
                true => crate::files::public(folder, file, deadline),
                false => crate::files::chosen(root, file, deadline)?,
            };
            // As above when it is no longer the file that was looked at.
            let Some(rest) =
                found.and_then(|found| crate::files::part(found, part, (*size, *changed)))
            else {
                return Ok(Val::Bool(false));
            };
            check(deadline)?;
            let stream = host.stream.take().ok_or("KS_STREAM")?;
            host.deliver(stream, [head, b""], Some(rest), deadline)?;
            host.told(head, None);
            Ok(Val::Bool(true))
        }
        ("hostSend", [Val::Str(head), body]) => {
            host.listen.ok_or(DENIED)?;
            // What came before can have used up the time. Its client hears so.
            check(deadline)?;
            let stream = host.stream.take().ok_or("KS_STREAM")?;
            let bytes = [payload(head)?, contents(body)?];
            let failed = Some(bytes[0])
                .filter(|head| status(head).is_some_and(|status| status >= 500))
                .and_then(|_| crate::runtime::failed());
            // What the program wrote about its own failure gives way to more.
            let page = failed.as_ref().filter(|failed| !failed.exposed);
            let page = page.map_or(String::new(), |failed| host.page(status(bytes[0]), failed));
            let page = match page.as_str() {
                "" => page,
                text => {
                    let line = head.lines().next().unwrap_or("");
                    bare(line.split_once(' ').map_or("500", |line| line.1), text)
                }
            };
            let sent = if page.is_empty() {
                bytes
            } else {
                [page.as_bytes(), b""]
            };
            #[cfg(feature = "ide")]
            let more = (host.opened && crate::reload::on())
                .then(|| crate::reload::page::with_script(&sent.concat()))
                .flatten();
            #[cfg(feature = "ide")]
            let sent = more.as_ref().map_or(sent, |more| [more, b""]);
            host.deliver(stream, sent, None, deadline)?;
            host.told(bytes[0], failed.as_ref());
            Ok(Val::Bool(true))
        }
        (_, args) => host.disk_call(name, args, deadline),
    })
    .map_err(String::from)
}

/// The folders of one `--read NAME=DIR`, `--write NAME=DIR` or
/// `--edit NAME=DIR` and its neighbours. `NAME:file` is in one of them.
#[derive(Clone, Default)]
struct Further {
    name: String,
    read: Option<PathBuf>,
    write: Option<PathBuf>,
    edit: Option<PathBuf>,
}

/// As many names as a command line may give.
const MOST_FURTHER: usize = 16;

/// A name of a folder, in a flag and in front of a file name. One letter would
/// read like a drive, and `temp` and `known` mean something else.
fn folder_name(name: &str) -> bool {
    (2..=32).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !["temp", "known"].contains(&name)
}

/// The name and the folder of a flag value `NAME=DIR`. Any other value is a
/// folder that has no name.
pub(crate) fn named_flag(value: &str) -> (Option<&str>, &str) {
    match value.split_once('=').filter(|(name, _)| folder_name(name)) {
        Some((name, dir)) => (Some(name), dir),
        None => (None, value),
    }
}

/// The folder on the disk that a value of `--read`, `--write` or `--edit`
/// grants. Whoever guards a folder reads the value as the run does.
#[cfg(feature = "testing")]
pub(crate) fn flag_folder(value: &str) -> Option<PathBuf> {
    let dir = named_flag(value).1;
    let path = match dir.strip_prefix("known:") {
        Some(name) => known(name)?,
        None => PathBuf::from(dir),
    };
    path.canonicalize().ok()
}

/// The folder and the file of a name `NAME:file`.
fn further(name: &str) -> (Option<&str>, &str) {
    match name
        .split_once(':')
        .filter(|(folder, _)| folder_name(folder))
    {
        Some((folder, rest)) => (Some(folder), rest),
        None => (None, name),
    }
}

impl Host {
    /// `--read DIR`, or `--read NAME=DIR` for a folder of its own name. Each
    /// is given once.
    fn grant_folder(&mut self, flag: &str, value: &str) -> Checked<()> {
        let (named, dir) = named_flag(value);
        let slots = match named {
            Some(name) => {
                let at = self.further.iter().position(|f| f.name == name);
                let at = match at {
                    Some(at) => at,
                    None if self.further.len() < MOST_FURTHER => {
                        self.further.push(Further {
                            name: name.to_owned(),
                            ..Further::default()
                        });
                        self.further.len() - 1
                    }
                    None => return Err(DENIED),
                };
                let f = &mut self.further[at];
                [&mut f.read, &mut f.write, &mut f.edit]
            }
            None => [&mut self.read, &mut self.write, &mut self.edit],
        };
        let [read, write, edit] = slots;
        let slot = match flag {
            "--read" => read,
            "--write" => write,
            _ => edit,
        };
        if slot.is_some() {
            return Err(DENIED);
        }
        *slot = Some(folder(dir)?);
        Ok(())
    }

    /// The `--read`, `--write` and `--edit` folders that go by `name`. A name
    /// that no flag gave reaches nothing.
    fn folders_of(&self, name: Option<&str>) -> Checked<[&Option<PathBuf>; 3]> {
        match name {
            None => Ok([&self.read, &self.write, &self.edit]),
            Some(name) => {
                let found = self.further.iter().find(|f| f.name == name);
                let f = found.ok_or(DENIED)?;
                Ok([&f.read, &f.write, &f.edit])
            }
        }
    }

    /// The folder to read and the name in it that `file` means.
    fn to_read<'a>(&self, file: &'a str) -> Checked<(&Option<PathBuf>, &'a str)> {
        let (name, file) = further(file);
        Ok((self.folders_of(name)?[0], file))
    }

    /// The same for a new file.
    fn to_write<'a>(&self, file: &'a str) -> Checked<(&Option<PathBuf>, &'a str)> {
        let (name, file) = further(file);
        Ok((self.folders_of(name)?[1], file))
    }

    /// A file operation of `disk`, with the folders that its names mean. A
    /// move stays in one folder. A copy reads from one and creates in one.
    fn disk_call(&mut self, name: &str, args: &[Val], deadline: Instant) -> Checked<Val> {
        let two = matches!(name, "hostCopy" | "hostMove");
        let part = |at: usize| match args.get(at) {
            Some(Val::Str(file)) => further(file),
            _ => (None, ""),
        };
        let first = part(0).0;
        let second = if two { part(1).0 } else { first };
        if name == "hostMove" && first != second {
            return Err(DENIED);
        }
        let mut args = args.to_vec();
        for (at, arg) in args.iter_mut().enumerate().take(if two { 2 } else { 1 }) {
            if matches!(arg, Val::Str(_)) && part(at).0.is_some() {
                *arg = Val::Str(part(at).1.into());
            }
        }
        let [read, _, edit] = self.folders_of(first)?;
        let [_, write, _] = self.folders_of(second)?;
        let every = self.further.iter();
        let every = every.flat_map(|f| [&f.read, &f.write, &f.edit]);
        let others: Vec<_> = [&self.read, &self.write, &self.edit]
            .into_iter()
            .chain(every)
            .cloned()
            .collect();
        let folders = Folders {
            read,
            write,
            edit,
            public: &self.assets,
            others: &others,
        };
        crate::disk::call(name, &args, &folders, deadline)
    }
}

/// The folders this run was granted.
pub(crate) struct Folders<'a> {
    pub(crate) read: &'a Option<PathBuf>,
    pub(crate) write: &'a Option<PathBuf>,
    pub(crate) edit: &'a Option<PathBuf>,
    pub(crate) public: &'a Option<PathBuf>,
    /// Every further folder of the run, which stays where it is like these.
    pub(crate) others: &'a [Option<PathBuf>],
}

/// The time a person takes to answer is not the script's.
fn ask(question: &str, call: &str) -> Checked<Val> {
    if !HOST.with_borrow(|host| host.ask) {
        return Err("KS_ASK");
    }
    check_run()?;
    // A scheduler's task has its lease, which goes on while a person thinks.
    let stop = HOST.with_borrow(|host| host.limited.map(|(.., end)| end));
    let asked = Instant::now();
    let answer = match call {
        "hostAskKey" => crate::asking::key(question, stop),
        _ => crate::asking::ask(question, call == "hostAskHidden", stop),
    };
    HOST.with_borrow_mut(|host| {
        if let Some(until) = &mut host.until
            && stop.is_none()
        {
            *until += asked.elapsed();
        }
    });
    answer
}

fn create(root: &Option<PathBuf>, file: &str, data: &Val, deadline: Instant) -> Checked<Val> {
    let bytes = file_contents(data)?;
    whole(root, file, deadline, false, |file| {
        send(file, bytes, deadline)
    })?;
    Ok(Val::Bool(true))
}

/// The one way a script's file name becomes an open file to read.
pub(crate) fn open_text(
    root: &Option<PathBuf>,
    name: &str,
    deadline: Instant,
) -> Checked<fs::File> {
    let (file, found) = opened(root, name, deadline)?;
    (found.len() <= MAX_BYTES as u64)
        .then_some(file)
        .ok_or(LIMIT)
}

/// `None` outside `kscript test`. Inside it, the time that a case holds the clock at.
#[cfg(feature = "testing")]
static TEST_CLOCK: std::sync::Mutex<Option<Option<i64>>> = std::sync::Mutex::new(None);

#[cfg(feature = "testing")]
fn test_clock() -> std::sync::MutexGuard<'static, Option<Option<i64>>> {
    TEST_CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Each case of a test starts at the real time.
#[cfg(feature = "testing")]
pub(crate) fn real_clock() {
    *test_clock() = Some(None);
    publish_clock();
}

/// Where a provider of a test reads the held time: a file in a folder of this
/// run that only this user can open. Only a `kscript-services` built with
/// `test-clock` looks at it.
#[cfg(feature = "testing")]
static CLOCK_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(feature = "testing")]
pub(crate) fn clock_file() -> Option<&'static PathBuf> {
    let in_test = test_clock().is_some()
        || std::env::var_os("KSCRIPT_TEST_CHILD").is_some()
        || std::env::var_os("KSCRIPT_TEST_WORKER").is_some();
    if !in_test {
        return None;
    }
    let file = CLOCK_FILE.get_or_init(|| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let name = format!(
            "kscript-clock-{}-{}",
            std::process::id(),
            now.map_or(0, |time| time.as_nanos())
        );
        std::env::temp_dir().join(name).join("clock")
    });
    publish_clock();
    Some(file)
}

#[cfg(feature = "testing")]
fn publish_clock() {
    let Some(file) = CLOCK_FILE.get() else {
        return;
    };
    let Some(folder) = file.parent() else {
        return;
    };
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    // A folder that another made is never written into.
    if builder.create(folder).is_err() && !file.exists() {
        return;
    }
    let new = folder.join("new");
    let text = held_time().map_or_else(String::new, |at| at.to_string());
    if std::fs::write(&new, text).is_ok() {
        let _ = std::fs::rename(&new, file);
    }
}

/// Removes the folder of the clock file when a test file is done.
#[cfg(feature = "testing")]
pub(crate) fn drop_clock_file() {
    if let Some(folder) = CLOCK_FILE.get().and_then(|file| file.parent()) {
        let _ = std::fs::remove_dir_all(folder);
    }
}

fn set_clock(_at: Option<i64>) -> Result<Val, &'static str> {
    #[cfg(feature = "testing")]
    {
        let set = test_clock().as_mut().map(|held| *held = _at).is_some();
        if set {
            publish_clock();
            return Ok(Val::Bool(true));
        }
    }
    Err("KS_TEST_ONLY")
}

/// A name that starts so is of the run's own folder, which needs no grant.
const SCRATCH: &str = "temp:";

/// The folder behind `temp:` names, made when first asked for. A run has one,
/// and each request of a site and each test case its own. It goes when the last
/// holder lets go of it, or else when the run ends.
#[derive(Default)]
struct Scratch(std::sync::Mutex<Option<PathBuf>>);

impl Scratch {
    /// It is new and for its owner alone.
    fn folder(&self) -> Checked<PathBuf> {
        let mut made = self.0.lock().map_err(|_| "KS_IO")?;
        if let Some(folder) = made.as_ref() {
            return Ok(folder.clone());
        }
        let folder = std::env::temp_dir().join(temporary());
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // Fails when the name is taken, so nothing prepared there is used.
        builder.create(&folder).map_err(|_| "KS_IO")?;
        let folder = folder.canonicalize().map_err(|_| "KS_IO")?;
        crate::runtime::scratch(folder.clone());
        *made = Some(folder.clone());
        Ok(folder)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Ok(Some(folder)) = self.0.get_mut().map(Option::take) {
            crate::runtime::unscratch(&folder);
        }
    }
}

/// When the test case that runs has to be over, for what waits on its behalf.
#[cfg(feature = "testing")]
pub(crate) fn case_end() -> Option<Instant> {
    HOST.with_borrow(|host| host.deadline.into_iter().chain(host.until).min())
}

/// Gives the next test case, or a program that is started again, a folder of
/// its own for `temp:` names.
#[cfg(any(feature = "testing", feature = "ide"))]
pub(crate) fn new_scratch() {
    let old = HOST.with_borrow_mut(|host| std::mem::take(&mut host.scratch));
    drop(old);
}

/// The folder and the name in it that `name` means: the run's own for a
/// `temp:` name, else `root`.
fn scratch_or<'a>(
    scratch: &Scratch,
    root: &Option<PathBuf>,
    name: &'a str,
) -> Checked<(Option<PathBuf>, &'a str)> {
    match name.strip_prefix(SCRATCH) {
        Some(rest) => Ok((Some(scratch.folder()?), rest)),
        None => Ok((root.clone(), name)),
    }
}

/// The arguments of a file operation on `temp:` names, without the prefix. One
/// operation stays in one folder, so it cannot move a file out of a granted one.
fn scratch_args(name: &str, args: &[Val]) -> Checked<Option<Vec<Val>>> {
    let names = match name {
        "hostCopy" | "hostMove" => 2,
        "hostReadOrNull" | "hostReadLines" | "hostStat" | "hostCreated" | "hostList"
        | "hostWrite" | "hostAppend" | "hostReplace" | "hostDelete" | "hostCreateFolder" => 1,
        _ => return Ok(None),
    };
    let bare = |arg: &Val| match arg {
        Val::Str(name) => name.strip_prefix(SCRATCH).map(|rest| Val::Str(rest.into())),
        _ => None,
    };
    let inside: Vec<Val> = args.iter().take(names).filter_map(bare).collect();
    if inside.is_empty() {
        return Ok(None);
    }
    if inside.len() != names {
        return Err(DENIED);
    }
    Ok(Some(
        inside
            .into_iter()
            .chain(args.iter().skip(names).cloned())
            .collect(),
    ))
}

/// The folder of the script that runs. A built program has none, and then it
/// is the folder of the program itself.
static SCRIPT_FOLDER: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Tells what `script.dir` is, from the file that a command starts with.
#[cfg_attr(not(feature = "ide"), allow(dead_code))]
pub fn script_at(file: &std::path::Path) {
    let file = file.canonicalize().unwrap_or_else(|_| file.to_owned());
    if let Ok(mut script) = SCRIPT_FOLDER.lock() {
        *script = file.parent().map(std::path::Path::to_owned);
    }
}

fn script_folder() -> Checked<String> {
    let told = SCRIPT_FOLDER.lock().map_err(|_| "KS_IO")?.clone();
    let folder = match told {
        Some(folder) => folder,
        None => {
            let program = std::env::current_exe().map_err(|_| "KS_IO")?;
            // As for a script: Windows may start a program by a short name.
            let program = program.canonicalize().unwrap_or(program);
            program.parent().ok_or("KS_IO")?.to_owned()
        }
    };
    let folder = folder.to_str().ok_or("KS_UTF8")?;
    Ok(without_long_prefix(folder))
}

fn temporary_folder() -> Checked<String> {
    let folder = std::env::temp_dir();
    let folder = folder.canonicalize().unwrap_or(folder);
    Ok(without_long_prefix(folder.to_str().ok_or("KS_UTF8")?))
}

/// The name of the account as the system told the program when it started.
/// Empty when it did not.
fn account() -> String {
    let named = if cfg!(windows) {
        &["USERNAME"][..]
    } else {
        &["USER", "LOGNAME"][..]
    };
    let found = named.iter().find_map(|name| std::env::var(name).ok());
    found.unwrap_or_default()
}

/// A canonical Windows path without its long form prefix. A network share has
/// one of its own, which stands for `\\`.
pub(crate) fn without_long_prefix(folder: &str) -> String {
    match folder.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => folder.trim_start_matches(r"\\?\").to_owned(),
    }
}

/// The longest that one `sleep` may ask for, in milliseconds.
const LONGEST_SLEEP: i64 = 15 * 60 * 1000;

/// Waits. The end of the request or of the run stops the wait there.
fn sleep(millis: i64, end: Option<Instant>) -> Result<Val, &'static str> {
    if !(0..=LONGEST_SLEEP).contains(&millis) {
        return Err(LIMIT);
    }
    let time = Duration::from_millis(millis.unsigned_abs());
    let left = end.map(|end| end.saturating_duration_since(Instant::now()));
    match left {
        Some(left) if left < time => {
            std::thread::sleep(left);
            Err("KS_TIMEOUT")
        }
        _ => {
            if !crate::meter::tidy::watching() {
                std::thread::sleep(time);
                return Ok(Val::Bool(true));
            }
            let end = Instant::now() + time;
            loop {
                if crate::meter::tidy::pending() {
                    return Err(STOPPED);
                }
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Ok(Val::Bool(true));
                }
                std::thread::sleep(left.min(Duration::from_millis(50)));
            }
        }
    }
}

/// The time that a case holds, for the programs that it starts.
#[cfg(feature = "testing")]
pub(crate) const HELD_TIME: &str = "KSCRIPT_TEST_CLOCK";

#[cfg(feature = "testing")]
pub(crate) fn held_time() -> Option<i64> {
    if let Some(Some(at)) = *test_clock() {
        return Some(at);
    }
    // A program that a test started, at the time of the case that started it.
    std::env::var_os("KSCRIPT_TEST_CHILD").or_else(|| std::env::var_os("KSCRIPT_TEST_WORKER"))?;
    std::env::var(HELD_TIME).ok()?.parse().ok()
}

fn clock() -> Result<Val, &'static str> {
    #[cfg(feature = "testing")]
    if let Some(at) = held_time() {
        return Ok(Val::Int(at));
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .map(Val::Int)
        .ok_or("KS_IO")
}

/// Bytes from the system's secure source as hexadecimal digits. There is no
/// other source: without it the program stops.
/// The steps that `hostRandom` costs beyond its own: one for each byte asked.
/// A count that it refuses draws nothing.
pub(crate) fn random_steps(stack: &[Val]) -> usize {
    match stack.last() {
        Some(&Val::Int(count)) => usize::try_from(count)
            .ok()
            .filter(|count| *count <= MAX_RANDOM_BYTES)
            .unwrap_or(0),
        _ => 0,
    }
}

fn random(count: i64) -> Result<Val, &'static str> {
    let count = usize::try_from(count)
        .ok()
        .filter(|count| (1..=MAX_RANDOM_BYTES).contains(count))
        .ok_or(LIMIT)?;
    let mut bytes = vec![0; count];
    entropy(&mut bytes).ok_or("KS_ENTROPY")?;
    let digit = |half: u8| char::from(b"0123456789abcdef"[usize::from(half)]);
    let hex: String = bytes
        .iter()
        .flat_map(|byte| [digit(byte >> 4), digit(byte & 15)])
        .collect();
    Ok(Val::Str(hex.into()))
}

#[cfg(unix)]
pub(crate) fn entropy(into: &mut [u8]) -> Option<()> {
    let mut source = std::fs::File::open("/dev/urandom").ok()?;
    std::io::Read::read_exact(&mut source, into).ok()
}

// `ProcessPrng`, which needs `unsafe` when called from this crate.
#[cfg(all(windows, feature = "host"))]
pub(crate) fn entropy(into: &mut [u8]) -> Option<()> {
    getrandom::fill(into).ok()
}

// A `--native` build on Windows has no crates to take it from.
#[cfg(not(any(unix, all(windows, feature = "host"))))]
fn entropy(_into: &mut [u8]) -> Option<()> {
    None
}

/// When a file last changed, in milliseconds since 1970 as `hostClock` counts.
/// Some disks keep none.
pub(crate) fn changed(meta: &fs::Metadata) -> i64 {
    let ms = |time: Duration| i64::try_from(time.as_millis());
    meta.modified()
        .map_or(0, |at| match at.duration_since(UNIX_EPOCH) {
            Ok(after) => ms(after).unwrap_or(i64::MAX),
            Err(before) => ms(before.duration()).map_or(i64::MIN, |ms| -ms),
        })
}

/// A file to read, and what is known of the file that was opened. Its size, its
/// age and its rights come from here: a look at the name can be one at another
/// file, which had the name before.
pub(crate) fn opened(
    root: &Option<PathBuf>,
    name: &str,
    deadline: Instant,
) -> Checked<(fs::File, Found)> {
    readable(root, name)?;
    settled(|| {
        let path = resolve(root, name, deadline)?;
        open(&path, fs::OpenOptions::new().read(true), &look(&path)?)
    })
}

fn part(
    root: &Option<PathBuf>,
    name: &str,
    from: i64,
    length: &Val,
    deadline: Instant,
) -> Checked<Vec<u8>> {
    let length = match length {
        Val::Null => None,
        Val::Int(length) => Some(*length),
        _ => return Err("KS_TYPE"),
    };
    read_part(root, name, from, length, true, deadline)
}

/// All of a file as text or bytes, or null when nothing has the name. One look:
/// a file that was there a moment ago can be gone.
fn read_or_null(
    root: &Option<PathBuf>,
    name: &str,
    bytes: bool,
    deadline: Instant,
) -> Checked<Val> {
    let found = if bytes {
        read_part(root, name, 0, None, false, deadline).map(|bytes| Val::Bytes(bytes.into()))
    } else {
        open_text(root, name, deadline)
            .and_then(|file| read_string(file, None, deadline))
            .map(|(text, _)| Val::Str(text.into()))
    };
    match found {
        Err(MISSING) => Ok(Val::Null),
        found => found,
    }
}

/// The `build.files` of a built program, as they stand in it.
static CARRIED: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();

#[allow(dead_code)]
pub(crate) fn carry(pack: &'static [u8]) {
    let _ = CARRIED.set(pack);
}

/// The carried files, with `/` between their folders.
fn carried_files() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    fn number(rest: &mut &[u8]) -> Option<usize> {
        let (number, after) = rest.split_first_chunk()?;
        *rest = after;
        Some(u32::from_le_bytes(*number) as usize)
    }
    let mut rest = CARRIED.get().copied().unwrap_or_default();
    let count = number(&mut rest).unwrap_or(0);
    (0..count).map_while(move |_| {
        let (long, size) = (number(&mut rest)?, number(&mut rest)?);
        let (name, after) = rest.split_at_checked(long)?;
        let (data, after) = after.split_at_checked(size)?;
        rest = after;
        Some((std::str::from_utf8(name).ok()?, data))
    })
}

/// The carried file of exactly this name. Only a name of the list is found:
/// nothing is resolved, so no `..` leads anywhere.
fn carried_file(name: &str) -> Option<&'static [u8]> {
    carried_files()
        .find(|(found, _)| *found == name)
        .map(|(_, data)| data)
}

/// One entry, as `hostStat` and `hostList` tell of a file on a disk.
fn carried_entry(name: &str, folder: bool, size: usize) -> Val {
    Val::Map(Shared::new(crate::values::Entries::from([
        ("name".into(), Val::Str(name.into())),
        ("folder".into(), Val::Bool(folder)),
        (
            "size".into(),
            Val::Int(i64::try_from(size).unwrap_or(i64::MAX)),
        ),
        ("changed".into(), Val::Int(0)),
    ])))
}

/// What `hostStat` says of a carried file or folder.
fn carried_stat(name: &str) -> Option<Val> {
    if let Some(data) = carried_file(name) {
        return Some(carried_entry(name, false, data.len()));
    }
    let inside = |found: &str| {
        found
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('/'))
    };
    carried_files()
        .any(|(found, _)| inside(found))
        .then(|| carried_entry(name, true, 0))
}

/// What `hostList` says of a carried folder. "" is all that the program carries.
fn carried_list(folder: &str, deep: bool) -> Option<Val> {
    let mut found: Vec<(Vec<&str>, bool, usize)> = vec![];
    for (name, data) in carried_files() {
        let rest = match folder {
            "" => Some(name),
            _ => name
                .strip_prefix(folder)
                .and_then(|rest| rest.strip_prefix('/')),
        };
        let Some(rest) = rest else { continue };
        let parts: Vec<&str> = rest.split('/').collect();
        let shown = if deep { parts.len() } else { 1 };
        for end in 1..=shown {
            let is_folder = end < parts.len();
            let size = if is_folder { 0 } else { data.len() };
            found.push((parts[..end].to_vec(), is_folder, size));
        }
    }
    if found.is_empty() {
        return None;
    }
    // By parts, so each folder is followed by what is in it.
    found.sort();
    found.dedup();
    let items = found
        .into_iter()
        .map(|(parts, is_folder, size)| {
            let mut name = parts.join("/");
            if !folder.is_empty() {
                name = format!("{folder}/{name}");
            }
            carried_entry(&name, is_folder, size)
        })
        .collect();
    Some(Val::Map(Shared::new(crate::values::Entries::from([
        ("items".into(), Val::List(Shared::new(items))),
        ("more".into(), Val::Bool(false)),
        ("skipped".into(), Val::Int(0)),
    ]))))
}

/// Part of a file as it is, up to its end. Without a length all that is left,
/// which must fit one value.
fn read_part(
    root: &Option<PathBuf>,
    name: &str,
    from: i64,
    length: Option<i64>,
    whole: bool,
    deadline: Instant,
) -> Checked<Vec<u8>> {
    let from = u64::try_from(from).map_err(|_| LIMIT)?;
    let length = length.map(u64::try_from).transpose().map_err(|_| LIMIT)?;
    let (mut file, found) = opened(root, name, deadline)?;
    let left = found.len().saturating_sub(from);
    // Only a read with no length takes a large file.
    let most = match (length, whole) {
        (None, true) => FILE_BYTES,
        _ => MAX_BYTES,
    };
    if length.unwrap_or(left) > most as u64 {
        return Err(LIMIT);
    }
    let size = length.map_or(left, |length| length.min(left)) as usize;
    if size == 0 {
        return Ok(Vec::new());
    }
    large(size)?;
    file.seek(SeekFrom::Start(from)).map_err(|_| "KS_IO")?;
    fill(file, size, deadline)
}

/// `size` bytes, or fewer when the input ends before.
pub(crate) fn fill(mut input: impl Read, size: usize, deadline: Instant) -> Checked<Vec<u8>> {
    let mut bytes = vec![0; size];
    let mut offset = 0;
    while offset < size {
        let end = size.min(offset + FRAME);
        let count = retry(deadline, || input.read(&mut bytes[offset..end]))?;
        if count == 0 {
            bytes.truncate(offset);
            break;
        }
        offset += count;
    }
    Ok(bytes)
}

/// What was checked is not what has the name now.
pub(crate) const MOVED: &str = "KS_FILE_CHANGED";
/// Another program holds it, on Windows. Only `settled` sees this.
const BUSY: &str = "busy";
/// The system refused, and no reason is known that belongs to this moment.
/// macOS has some for a folder that is being deleted. Only `settled` sees this.
const UNSURE: &str = "unsure";
/// How long a call looks again while others change the same name.
const PATIENCE: Duration = Duration::from_secs(1);
/// The looks that a call has at the least, for all its names together. A
/// computer with much to do can stop one of them for longer than `PATIENCE`,
/// with next to none behind it.
const LOOKS: usize = 100;
/// The looks that each name has whatever those before it used up, so that a
/// file that is just being replaced is not left out. No wait is longer than
/// letting another thread run.
const OWN: usize = 3;

/// Checks and acts again while another program changes what has the name, as
/// each replacement in one step does. One that never ends is told.
pub(crate) fn settled<T>(act: impl FnMut() -> Checked<T>) -> Checked<T> {
    patient(&Patience::default(), act)
}

/// Until when to look again, and how often that was done. The time begins at
/// the first look that needs another one.
pub(crate) type Patience = std::cell::Cell<(Option<Instant>, usize)>;

/// As `settled`, for looks that have one second between them.
pub(crate) fn patient<T>(until: &Patience, mut act: impl FnMut() -> Checked<T>) -> Checked<T> {
    let (mut own, mut unsure) = (0, 0);
    loop {
        let code = match act() {
            Err(code) if [MOVED, BUSY, UNSURE].contains(&code) => code,
            done => return done,
        };
        let (end, tries) = until.get();
        let end = end.unwrap_or_else(|| Instant::now() + PATIENCE);
        until.set((Some(end), tries + 1));
        own += 1;
        unsure += usize::from(code == UNSURE);
        let spent = tries >= LOOKS && Instant::now() >= end;
        // Such as a full disk. The next look says it when something is gone.
        if spent && own >= OWN || unsure > 3 {
            return Err(if code == MOVED { code } else { "KS_IO" });
        }
        if spent || tries + 1 < LOOKS {
            std::thread::yield_now();
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// The code for a failure after a check, inside `settled`. What the check saw
/// is gone or something else by now, so the next look says what is wrong.
pub(crate) fn since(error: io::Error) -> &'static str {
    #[cfg(unix)]
    let other = error.raw_os_error();
    #[cfg(unix)]
    let other = other.is_some_and(|code| flags::OTHER.contains(&code));
    #[cfg(not(unix))]
    let other = false;
    if other || gone(&error) {
        MOVED
    } else if busy(&error) {
        BUSY
    } else {
        UNSURE
    }
}

/// Whether something is there no more, or by now.
fn gone(error: &io::Error) -> bool {
    use io::ErrorKind::{AlreadyExists, DirectoryNotEmpty, IsADirectory, NotADirectory, NotFound};
    matches!(
        error.kind(),
        NotFound | AlreadyExists | NotADirectory | IsADirectory | DirectoryNotEmpty
    )
}

/// How files and folders are opened, in the numbers of each system. Nothing here
/// follows a link, and nothing waits, as opening a pipe does for its other end.
#[cfg(target_os = "linux")]
pub(crate) mod flags {
    const ARM: bool = cfg!(any(target_arch = "aarch64", target_arch = "arm"));
    const NO_LINK: i32 = if ARM { 0o100_000 } else { 0o400_000 };
    pub const FILE: i32 = NO_LINK | 0o4000;
    /// Only to start from, so a folder that may not be listed is one too.
    pub const FOLDER: i32 = NO_LINK | if ARM { 0o40_000 } else { 0o200_000 } | 0o10_000_000;
    /// A pipe or a socket, and a link, where the check saw a file.
    pub const OTHER: [i32; 2] = [6, 40];
}

#[cfg(all(unix, not(target_os = "linux")))]
pub(crate) mod flags {
    pub const FILE: i32 = 0x104;
    pub const FOLDER: i32 = 0x4010_0100;
    pub const OTHER: [i32; 3] = [6, 62, 102];
}

/// Whether Windows refuses because of what another program does right now: no
/// access, as for a file that is being deleted, shared, or locked.
fn busy(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33 | 303))
}

/// Opens what has the name now, never a link. When it is no file any more it is
/// `MOVED`, and `settled` looks at the new one. So it is when the open file does
/// not have this name now: what is added to it would be gone with it.
pub(crate) fn open(
    path: &Path,
    options: &fs::OpenOptions,
    checked: &Found,
) -> Checked<(fs::File, Found)> {
    if !checked.regular() {
        return Err(DENIED);
    }
    let mut options = options.clone();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, flags::FILE);
    // A link that came since is opened itself, and found out below.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x20_0000);
    let file = options.open(path).map_err(|e| match since(e) {
        BUSY if checked.permissions().readonly() => "KS_IO",
        code => code,
    })?;
    let meta = file.metadata().map_err(|_| "KS_IO")?;
    #[cfg(windows)]
    if linked(&meta) || held(path, &meta) {
        return Err(MOVED);
    }
    #[cfg(unix)]
    if !same(&path.symlink_metadata().map_err(since)?, &meta) {
        return Err(MOVED);
    }
    let found = Found { meta };
    found.regular().then_some((file, found)).ok_or(MOVED)
}

/// What has a name, seen at one moment.
pub(crate) struct Found {
    meta: fs::Metadata,
}

impl std::ops::Deref for Found {
    type Target = fs::Metadata;
    fn deref(&self) -> &fs::Metadata {
        &self.meta
    }
}

impl Found {
    /// A file. Another name that it has, also one outside, changes nothing.
    pub(crate) fn regular(&self) -> bool {
        self.is_file()
    }
}

/// Whether the file has no other name. Windows is not asked.
pub(crate) fn single_name(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::MetadataExt::nlink(meta) == 1;
    #[cfg(not(unix))]
    {
        let _ = meta;
        true
    }
}

#[cfg(unix)]
pub(crate) fn same(one: &fs::Metadata, other: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (one.dev(), one.ino()) == (other.dev(), other.ino())
}

#[cfg(windows)]
fn linked(meta: &fs::Metadata) -> bool {
    std::os::windows::fs::MetadataExt::file_attributes(meta) & 0x400 != 0
}

/// What is at a path itself, never where a link leads. `KS_FILE_MISSING` when
/// the name is free.
pub(crate) fn metadata(path: &Path) -> Checked<Found> {
    settled(|| look(path))
}

/// One look, for use inside `settled`.
pub(crate) fn look(path: &Path) -> Checked<Found> {
    let meta = path.symlink_metadata().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => MISSING,
        _ if busy(&e) => BUSY,
        _ => DENIED,
    });
    #[cfg(test)]
    let meta = SEEN.with_borrow_mut(Vec::pop).map_or(meta, Ok);
    #[cfg(test)]
    CHECKED.get()(path);
    let meta = meta?;
    if held(path, &meta) {
        return Err(MOVED);
    }
    #[cfg(windows)]
    if linked(&meta) {
        return Err(DENIED);
    }
    if meta.is_symlink() {
        return Err(DENIED);
    }
    // Without a name it was replaced or deleted during the look.
    #[cfg(unix)]
    if meta.is_file() && std::os::unix::fs::MetadataExt::nlink(&meta) == 0 {
        return Err(MOVED);
    }
    Ok(Found { meta })
}

#[cfg(test)]
thread_local! {
    /// What a test does to a path between its check and its use.
    pub(crate) static CHECKED: std::cell::Cell<fn(&Path)> = const { std::cell::Cell::new(|_| {}) };
    /// What a test does to a folder that is just being opened.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) static ENTERED: std::cell::Cell<fn(&Path)> = const { std::cell::Cell::new(|_| {}) };
    /// What the next looks find, in place of what is there.
    pub(crate) static SEEN: std::cell::RefCell<Vec<fs::Metadata>> = const { std::cell::RefCell::new(vec![]) };
}

/// A folder of the person's own that a flag names, such as
/// `--read known:downloads`. Only the person who types the flag gives it.
fn known(name: &str) -> Option<PathBuf> {
    let variable = |name: &str| {
        let value = std::env::var_os(name).filter(|value| !value.is_empty());
        value.map(PathBuf::from)
    };
    let home = variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let (setting, usual) = match name {
        "home" => return Some(home),
        "desktop" => ("XDG_DESKTOP_DIR", "Desktop"),
        "documents" => ("XDG_DOCUMENTS_DIR", "Documents"),
        "downloads" => ("XDG_DOWNLOAD_DIR", "Downloads"),
        "music" => ("XDG_MUSIC_DIR", "Music"),
        "pictures" => ("XDG_PICTURES_DIR", "Pictures"),
        "videos" => ("XDG_VIDEOS_DIR", "Videos"),
        _ => return None,
    };
    // macOS calls the folder of videos Movies.
    let usual = match usual {
        "Videos" if cfg!(target_os = "macos") => "Movies",
        other => other,
    };
    // Linux lets a person move and rename these, and says so in this file.
    let moved = (!cfg!(any(windows, target_os = "macos")))
        .then(|| {
            let config = variable("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
            let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
            let line = text
                .lines()
                .find_map(|line| line.trim().strip_prefix(setting)?.strip_prefix("=\""))?;
            let path = line.strip_suffix('"')?;
            let path = match path.strip_prefix("$HOME/") {
                Some(below) => home.join(below),
                None => PathBuf::from(path),
            };
            // The home folder stands for "none" there.
            (path.is_absolute() && path != home).then_some(path)
        })
        .flatten();
    Some(moved.unwrap_or_else(|| home.join(usual)))
}

/// The folder of `--read`, `--write` and `--edit`: a path, or `known:` and the
/// name of a folder of the person's own.
fn folder(value: &str) -> Checked<PathBuf> {
    let Some(name) = value.strip_prefix("known:") else {
        return root(value);
    };
    let path = known(name).ok_or(DENIED)?;
    // A home folder reached by a link is still the person's home folder.
    let path = path.canonicalize().map_err(|_| DENIED)?;
    root(path.to_str().ok_or(DENIED)?)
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
    // `absolute` keeps a trailing separator, which would make the metadata
    // call follow a final link, so rebuild the path from its components.
    let path: PathBuf = path.components().collect();
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if !metadata(part).map_err(|_| DENIED)?.is_dir() {
            return Err(DENIED);
        }
    }
    path.canonicalize().map_err(|_| DENIED)
}

/// A name below a granted folder. The folder it is in stays open and the path
/// starts there, so a folder on the way that is swapped for a link after its
/// check leads nowhere else.
#[derive(Clone)]
pub(crate) struct Place {
    path: PathBuf,
    folder: Option<Arc<fs::File>>,
}

impl std::ops::Deref for Place {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl Place {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path, folder: None }
    }

    /// A name in this folder.
    pub(crate) fn below(&self, name: impl AsRef<Path>) -> Self {
        let (path, folder) = (self.path.join(name), self.folder.clone());
        Self { path, folder }
    }

    /// Another name in the folder of this one.
    fn beside(&self, name: String) -> Self {
        let (path, folder) = (self.path.with_file_name(name), self.folder.clone());
        Self { path, folder }
    }

    /// Opens the folder with this name, never a link. What comes below starts from
    /// it, wherever it is moved to. For use inside `settled`.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn enter(&mut self) -> Checked<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = fs::OpenOptions::new();
        options.read(true).custom_flags(flags::FOLDER);
        let folder = options.open(&self.path).map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied => DENIED,
            _ => since(e),
        })?;
        #[cfg(test)]
        ENTERED.get()(&self.path);
        let meta = folder.metadata().map_err(|_| "KS_IO")?;
        let is = |now: io::Result<fs::Metadata>| now.is_ok_and(|now| same(&now, &meta));
        #[cfg(target_os = "linux")]
        let path = {
            use std::os::fd::AsRawFd;
            format!("/proc/self/fd/{}", folder.as_raw_fd())
        };
        #[cfg(target_os = "macos")]
        let path = {
            use std::os::unix::fs::MetadataExt;
            format!("/.vol/{}/{}", meta.dev(), meta.ino())
        };
        if is(fs::metadata(&path)) {
            self.path = path.into();
            self.folder = Some(Arc::new(folder));
            return Ok(());
        }
        // Without /proc, and on some disks, there is only the name.
        is(self.path.symlink_metadata()).then_some(()).ok_or(MOVED)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub(crate) fn enter(&mut self) -> Checked<()> {
        Ok(())
    }
}

/// For use inside `settled`.
pub(crate) fn resolve(root: &Option<PathBuf>, name: &str, deadline: Instant) -> Checked<Place> {
    let mut place = Place::new(root.as_ref().ok_or(DENIED)?.clone());
    if name.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    // The whole name before the disk: what a name outside the folder is
    // refused with must not depend on what is there.
    for part in name.split('/') {
        check(deadline)?;
        if !plain(part) {
            return Err(DENIED);
        }
    }
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        check(deadline)?;
        place.path.push(part);
        // A file has nothing below it, and a link is refused by `look`.
        if parts.peek().is_some() {
            if !look(&place)?.is_dir() {
                return Err(MISSING);
            }
            place.enter()?;
        }
    }
    Ok(place)
}

/// A folder to work in: the granted one, or one below it that was entered.
pub(crate) fn entered(root: &Option<PathBuf>, folder: &str, deadline: Instant) -> Checked<Place> {
    settled(|| {
        let mut path = match folder {
            "" => Place::new(root.clone().ok_or(DENIED)?),
            _ => resolve(root, folder, deadline)?,
        };
        let found = look(&path)?;
        if !found.is_dir() {
            return Err(if found.regular() { MISSING } else { DENIED });
        }
        if !folder.is_empty() {
            path.enter()?;
        }
        Ok(path)
    })
}

/// A name of the host's own for a file that is not finished.
pub(crate) fn temporary() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |at| at.as_nanos());
    format!(".kscript-{}-{now}-{unique}.tmp", std::process::id())
}

/// The name of the host's own that says which file has it. Whoever finds a file
/// with two names can so tell whether the other one is this.
#[cfg(unix)]
fn numbered(meta: &fs::Metadata) -> String {
    format!(".kscript-{}.tmp", std::os::unix::fs::MetadataExt::ino(meta))
}

/// A new file in the folder of `path`, under a name of the host's own. A private
/// one will take the rights of another, and is for its owner alone until then.
pub(crate) fn beside(path: &Place, private: bool) -> io::Result<(fs::File, Place)> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let at = path.beside(temporary());
    let file = options.open(&*at)?;
    #[cfg(unix)]
    if let Ok(meta) = file.metadata() {
        let named = path.beside(numbered(&meta));
        if fs::rename(&*at, &*named).is_ok() {
            return Ok((file, named));
        }
    }
    Ok((file, at))
}

/// Takes away what is left of a file that did not get its name.
pub(crate) fn clear<T>(done: Checked<T>, beside: &Path) -> Checked<T> {
    // Windows refuses while somebody else holds the file, as a call that is
    // deleting its folder does, so look again.
    let removed = settled(|| match fs::remove_file(beside) {
        Err(e) if busy(&e) => Err(BUSY),
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err("KS_CLEANUP"),
        _ => Ok(()),
    });
    match removed {
        Ok(()) => done,
        Err(_) => Err("KS_CLEANUP"),
    }
}

/// Takes away the host's own name of a file that has two. A program that was
/// killed can have left it, and then it would stay when the file goes. The name
/// has the number of the file, and the number of one that is gone goes to the
/// next new one, which another program may be writing under it. So the file is
/// held open meanwhile, and both names are its own.
pub(crate) fn single(path: &Place, found: &Found) {
    #[cfg(unix)]
    if found.is_file() && std::os::unix::fs::MetadataExt::nlink(&**found) == 2 {
        let mut how = fs::OpenOptions::new();
        std::os::unix::fs::OpenOptionsExt::custom_flags(how.read(true), flags::FILE);
        let Ok(held) = how.open(&**path) else {
            return;
        };
        let other = path.beside(numbered(found));
        let both = (held.metadata(), other.symlink_metadata());
        if matches!(both, (Ok(one), Ok(two)) if same(&one, found) && same(&one, &two)) {
            let _ = fs::remove_file(&*other);
        }
    }
    #[cfg(not(unix))]
    let _ = (path, found);
}

/// Without this a power cut can keep the name of a file and lose the contents.
pub(crate) fn kept(file: &fs::File) -> Checked<()> {
    file.sync_all().map_err(|_| "KS_IO")
}

/// Creates a file that has its name only once all of it is there, and never
/// takes the name of another.
pub(crate) fn whole<T>(
    root: &Option<PathBuf>,
    name: &str,
    deadline: Instant,
    private: bool,
    write: impl FnOnce(&fs::File) -> Checked<T>,
) -> Checked<T> {
    let free = || {
        let path = resolve(root, name, deadline)?;
        match look(&path) {
            Err(MISSING) => Ok(path),
            Ok(_) | Err(DENIED) => Err("KS_EXISTS"),
            Err(code) => Err(code),
        }
    };
    let (file, beside) = settled(|| beside(&free()?, private).map_err(since))?;
    // Until its name is cleared, no new file gets the number of this one.
    #[cfg(unix)]
    let _held = file.try_clone();
    let done = write(&file).and_then(|value| {
        check(deadline)?;
        drop(file);
        settled(|| place(&beside, &free()?).map_err(since)).map(|()| value)
    });
    clear(done, &beside)
}

/// Gives a finished file its name, unless something has that name. `from` may
/// stay behind.
pub(crate) fn place(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        // Some disks give a file one name only. Not when the folder is gone or
        // busy: what holds the name could stay in it.
        Err(e) if !gone(&e) && !busy(&e) => take(from, to),
        done => done,
    }
}

/// What is there to move or delete, and the turn to do it.
#[cfg(not(windows))]
pub(crate) fn claim(path: &Path) -> Checked<((), Found)> {
    Ok(((), look(path)?))
}

/// Windows tells two programs that move or delete one thing at once that each of
/// them did it, so they take turns: only a look during the turn counts. The
/// system deletes the file when the program closes it, also when it is killed.
#[cfg(windows)]
pub(crate) fn claim(path: &Path) -> Checked<(fs::File, Found)> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::os::windows::fs::OpenOptionsExt;
    look(path)?;
    let mut hash = DefaultHasher::new();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // Two names with one hash only wait for each other.
    name.to_lowercase().hash(&mut hash);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Writes and deletes, shares with nobody, and is deleted when closed.
    options.access_mode(0x4001_0000).share_mode(0);
    options.custom_flags(0x0400_0000);
    let own = format!(".kscript-turn-{:x}.tmp", hash.finish());
    let turn = options.open(path.with_file_name(own)).map_err(since)?;
    Ok((turn, look(path)?))
}

/// Gives a file another name, unless something has that name.
pub(crate) fn take(from: &Path, to: &Path) -> io::Result<()> {
    // The system would replace what is there, so hold the name first.
    hold(to)?;
    fs::rename(from, to).inspect_err(|_| {
        let _ = fs::remove_file(to);
    })
}

/// Takes a free name with something that `held` knows, so that nobody reads or
/// extends it before the file is there.
pub(crate) fn hold(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let done = std::os::unix::fs::symlink(temporary(), path);
    #[cfg(windows)]
    let done = {
        use std::os::windows::fs::OpenOptionsExt;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true).attributes(HELD);
        options.open(path).map(drop)
    };
    match done {
        // Some disks have no links.
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => fs::File::create_new(path).map(drop),
        done => done,
    }
}

/// Hidden and temporary: no program makes an empty file like this one.
#[cfg(windows)]
const HELD: u32 = 0x102;

/// Whether a program holds this name for a file that comes in the next moment.
fn held(path: &Path, meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    return meta.is_symlink()
        && match fs::read_link(path) {
            Ok(to) => to.to_str().is_some_and(unfinished),
            // The file came since the look, or the name is free again.
            Err(e) => matches!(
                e.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::NotFound
            ),
        };
    #[cfg(windows)]
    {
        let _ = path;
        let attributes = std::os::windows::fs::MetadataExt::file_attributes(meta);
        meta.is_file() && meta.len() == 0 && attributes & HELD == HELD
    }
}

/// The file that says that a folder belongs to an application.
pub(crate) const MARKER: &str = ".kscript-app";

/// The name of a file that the host has not finished, or its marker. No program
/// reaches one, whatever disk tells capitals apart. For APFS two more characters
/// are a K and an S, and HFS+ passes over some that nobody sees.
pub(crate) fn unfinished(part: &str) -> bool {
    let unseen = |c: &char| matches!(c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}');
    let plain = |c| match c {
        '\u{212a}' => 'k',
        '\u{17f}' => 's',
        _ => c.to_ascii_lowercase(),
    };
    let part: String = part.chars().filter(|c| !unseen(c)).map(plain).collect();
    part.starts_with(".kscript-") && part.ends_with(".tmp") || part == MARKER
}

/// Use one relative path grammar across platforms. Exclude Windows drive
/// names, alternate streams, device files and dot/space aliases.
pub(crate) fn plain(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part.contains(['/', '\\', ':', '\0'])
        || unfinished(part)
    {
        return false;
    }
    let base = part
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    !(matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix)
            .is_some_and(|n| "0123456789¹²³".contains(n) && n.chars().count() == 1)
    }))
}

/// Sends what the client takes right now.
pub(crate) fn push(mut stream: &TcpStream, bytes: &[u8]) -> Checked<usize> {
    push_with(bytes, &mut |part| stream.write(part))
}

/// A client closed the connection before it had the whole answer.
const LEFT: &str = "LEFT";

fn left(error: &io::Error) -> bool {
    use io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, NotConnected};
    matches!(
        error.kind(),
        BrokenPipe | ConnectionAborted | ConnectionReset | NotConnected
    )
}

fn push_with(bytes: &[u8], write: &mut dyn FnMut(&[u8]) -> io::Result<usize>) -> Checked<usize> {
    let mut sent = 0;
    while sent < bytes.len() {
        match write(&bytes[sent..bytes.len().min(sent + FRAME)]) {
            Ok(0) => return Err("KS_IO"),
            Ok(n) => sent += n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if left(&e) => return Err(LEFT),
            Err(_) => return Err("KS_IO"),
        }
    }
    Ok(sent)
}

/// The same for a part of a reply, of which another part or the end follows.
/// Linux can join the last one and the FIN in one TCP segment.
#[cfg(all(target_os = "linux", feature = "host"))]
fn push_part(stream: &TcpStream, bytes: &[u8]) -> Checked<usize> {
    // No signal when the client has gone, and more to come.
    const FLAGS: i32 = 0x4000 | 0x8000;
    let socket = socket2::SockRef::from(stream);
    push_with(bytes, &mut |part| socket.send_with_flags(part, FLAGS))
}

#[cfg(not(all(target_os = "linux", feature = "host")))]
fn push_part(stream: &TcpStream, bytes: &[u8]) -> Checked<usize> {
    push(stream, bytes)
}

/// Sends what the last part left behind, for others who send the rest.
fn flush(_stream: &TcpStream) {
    #[cfg(all(target_os = "linux", feature = "host"))]
    let _ = socket2::SockRef::from(_stream).set_tcp_cork(false);
}

impl Host {
    /// Sends a reply and closes the connection. In a service this worker only
    /// sends what the client takes at once: the host does the rest, so a client
    /// that reads slowly holds nobody up.
    fn deliver(
        &mut self,
        connection: Connection,
        parts: [&[u8]; 2],
        rest: Option<crate::files::Rest>,
        deadline: Instant,
    ) -> Checked<()> {
        // The answer is on its way: a visitor who closes now has not left, and
        // what the program still does goes on.
        VISITOR.take();
        match self.reply(connection, parts, rest, deadline) {
            // A visitor who left is no failed request.
            Err(LEFT) => Ok(()),
            other => other,
        }
    }

    fn reply(
        &mut self,
        connection: Connection,
        parts: [&[u8]; 2],
        mut rest: Option<crate::files::Rest>,
        deadline: Instant,
    ) -> Checked<()> {
        let Connection {
            socket: stream,
            claim,
            unread,
            waits,
            keep,
            ..
        } = connection;
        // A long request reads what its client sends behind it, to see it leave.
        let keep = keep.filter(|_| self.sockets.attached() && !unread && self.long.is_none());
        let more = rest.as_ref().map_or(0, crate::files::Rest::left);
        let lasting = keep.and_then(|(kept, head_only)| {
            crate::sockets::persistent(parts, more, head_only).map(|head| (kept, head))
        });
        let (again, parts) = match &lasting {
            Some((kept, head)) => (Some(*kept), [head.as_slice(), parts[1]]),
            None => (None, parts),
        };
        if !self.sockets.attached() {
            for bytes in parts {
                send(TimedSocket(&stream, deadline), bytes, deadline)?;
            }
            if let Some(rest) = &mut rest {
                let last = Instant::now() + rest.allowance(0);
                let mut chunk = Vec::new();
                while rest.next(&mut chunk)? {
                    let until = last.min(Instant::now() + crate::files::STALL);
                    send(TimedSocket(&stream, until), &chunk, until)?;
                }
            }
            return end(&stream);
        }
        if waits {
            stream.set_nonblocking(true).map_err(|_| "KS_IO")?;
        }
        let mut left = Vec::new();
        for bytes in parts {
            // After what the client did not take there is no use in trying.
            let sent = if left.is_empty() {
                push_part(&stream, bytes)?
            } else {
                0
            };
            left.extend_from_slice(&bytes[sent..]);
        }
        let sockets = self.sockets.clone();
        let done = |stream: TcpStream, claim: Option<crate::sockets::Claim>| {
            if let Some(kept) = again {
                flush(&stream);
                sockets.again(stream, claim, kept);
                return Ok(());
            }
            hang_up(&stream)?;
            // This place among the replies is free while the rest goes by.
            if unread {
                sockets.linger(stream);
            }
            Ok(())
        };
        // A large file is the host's after its first megabyte.
        for _ in 0..16 {
            if !left.is_empty() {
                break;
            }
            let Some(file) = &mut rest else {
                return done(stream, claim);
            };
            if !file.next(&mut left)? {
                return done(stream, claim);
            }
            let sent = push_part(&stream, &left)?;
            left.drain(..sent);
        }
        flush(&stream);
        // Without room it stays here until those furthest behind give way. When
        // all keep up this one is cut, so its worker serves others again.
        let until = Instant::now() + ROOM;
        let mut unsent = crate::sockets::Unsent {
            again,
            stream,
            claim,
            bytes: left,
            rest,
        };
        while let Some(back) = self.sockets.reply(unsent) {
            unsent = back;
            check(deadline)?;
            if Instant::now() >= until {
                return Err(LIMIT);
            }
            std::thread::sleep(Duration::from_millis(5));
            let sent = push(&unsent.stream, &unsent.bytes)?;
            unsent.bytes.drain(..sent);
            // Its client took it all meanwhile.
            if unsent.bytes.is_empty() && unsent.rest.is_none() {
                return done(unsent.stream, unsent.claim);
            }
        }
        Ok(())
    }

    fn listener(&mut self) -> Checked<&TcpListener> {
        let addr = self.listen.ok_or(DENIED)?;
        #[cfg(feature = "testing")]
        if self.private {
            return Err(DENIED);
        }
        let serve = self.serve;
        self.listener
            .get_or_insert_with(Arc::default)
            .get_or_init(|| {
                let listener = TcpListener::bind(addr).map_err(|_| "KS_IO")?;
                listener.set_nonblocking(!serve).map_err(|_| "KS_IO")?;
                let address = listener.local_addr().map_err(|_| "KS_IO")?;
                announce(format_args!("LISTENING {address}"));
                #[cfg(feature = "ide")]
                crate::open_browser::listening(address);
                if self.announce_http {
                    let site = format!("http://{address}");
                    // Accounts have one name for this computer.
                    #[cfg(feature = "ide")]
                    let site = crate::local_service::listening(address).unwrap_or(site);
                    announce(format_args!("Serving {site}/"));
                    #[cfg(feature = "ide")]
                    if crate::reload::on() {
                        announce(format_args!("Reloads on a save"));
                    }
                    if self.public {
                        announce(format_args!("Warning  --listen-public exposes plain HTTP. Use a TLS reverse proxy for public HTTPS."));
                    }
                }
                if serve {
                    let further = self.further.iter().map(|f| &f.read);
                    let reads = std::iter::once(&self.read).chain(further).flatten();
                    notices(self.assets.as_deref(), reads);
                }
                // Asked beside the first requests, as a provider may start slowly.
                if serve && let Some(provider) = self.provider.clone() {
                    let asking = move || match crate::service::notices(&provider) {
                        Some(lines) => {
                            for line in lines {
                                announce(format_args!("Service  {line}"));
                            }
                        }
                        // Silence would look like no lowered setting.
                        None => {
                            let name = provider.file_name().unwrap_or_default();
                            announce(format_args!(
                                "Warning  The provider did not say its start lines, so a setting that lowers a protection is not shown here provider={}",
                                crate::service::printable(&name.to_string_lossy())
                            ));
                        }
                    };
                    let _ = std::thread::Builder::new().spawn(asking);
                }
                if serve && long_routes() {
                    announce(format_args!(
                        "A route sets ->timeout, so more than one worker serves and one stays free for other requests workers={}",
                        self.workers.unwrap_or(1)
                    ));
                }
                Ok(listener)
            })
            .as_ref()
            .map_err(|e| *e)
    }

    fn receive(&mut self, delimiter: &str, deadline: Instant) -> Checked<Val> {
        let addr = self.listen.ok_or(DENIED)?;
        // `next` already read the head of this connection.
        if let Some(head) = self.stream.as_mut().and_then(|c| c.replay.take()) {
            return if delimiter == "\r\n\r\n" {
                Ok(Val::Str(head.into()))
            } else {
                Err("KS_STREAM")
            };
        }
        if self.stream.is_some() || self.deadline.is_some() || delimiter.is_empty() {
            return Err("KS_STREAM");
        }
        if delimiter.len() > FRAME {
            return Err(LIMIT);
        }
        #[cfg(feature = "testing")]
        if let Some((stream, peer)) = self.pending.take() {
            return self.admit(stream, peer, addr, delimiter, deadline, false);
        }
        let serve = self.serve;
        let sockets = self.sockets.clone();
        let start = self.start.take();
        let listener = self.listener()?;
        if let Some(start) = start {
            start.arrive();
        }
        // Do not charge idle time to a client.
        let (stream, peer) = if serve {
            sockets.attach(listener, addr.ip().is_loopback(), delimiter)?;
            loop {
                match sockets.next(turn()?, false) {
                    Some(crate::sockets::Next::Http(ready)) => {
                        #[cfg(feature = "ide")]
                        let Some(ready) = self.page_asks(ready) else {
                            continue;
                        };
                        return self.accepted(ready, false);
                    }
                    #[cfg(feature = "ide")]
                    Some(crate::sockets::Next::Turned) => return Err(STOPPED),
                    _ => {}
                }
            }
        } else {
            retry(deadline, || crate::process::accept(listener))?
        };
        self.admit(stream, peer, addr, delimiter, deadline, false)
    }

    // Knows who asks. A page that another computer or another name leads to is
    // not the developer's own, however this program was started.
    fn meet(&mut self, seen: Option<crate::proxy::Seen>, head: &str) {
        self.seen = seen;
        let line = head.lines().next().unwrap_or_default();
        let line = line.rsplit_once(' ').map_or(line, |(line, _)| line);
        let line = line.split_once('?').map_or(line, |(line, _)| line);
        self.asked.clear();
        self.asked.push_str(line);
        let own = |line: &str| {
            let host = line
                .split_once(':')
                .filter(|(name, _)| name.eq_ignore_ascii_case("host"));
            host.is_some_and(|(_, host)| {
                let host = host.trim();
                let port = host
                    .rsplit_once(':')
                    .filter(|(_, port)| !port.ends_with(']'));
                matches!(
                    port.map_or(host, |p| p.0),
                    "localhost" | "127.0.0.1" | "[::1]"
                )
            })
        };
        self.near = self.dev
            && !self.public
            && seen.is_some_and(|seen| seen.ip.is_loopback() && !seen.forwarded)
            && head.lines().skip(1).any(own);
        #[cfg(feature = "ide")]
        {
            let page = |line: &str| line.eq_ignore_ascii_case("sec-fetch-dest: document");
            self.opened = self.near && self.asked.starts_with("GET ") && head.lines().any(page);
        }
    }

    // Work is in: the usual budget, no more.
    fn begin(&mut self) -> Instant {
        let until = Instant::now() + TIMEOUT;
        self.deadline = Some(until);
        self.allowed = None;
        // What an earlier request left behind says nothing about this one.
        crate::runtime::failed();
        self.cookies.clear();
        crate::runtime::until(until);
        crate::memory::accepted(until);
        until
    }

    // `->timeout` of the route that was chosen: the request has this long from
    // its start. More than the usual time takes one of the places that leave a
    // worker for everybody else.
    fn extend(&mut self, time: i64) -> Checked<Val> {
        let Some(deadline) = self.deadline.filter(|_| self.serve) else {
            return Ok(Val::Bool(true));
        };
        let time = u64::try_from(time.min(LONGEST)).map_err(|_| "KS_TYPE")?;
        let time = Duration::from_millis(time);
        if time > TIMEOUT && self.long.is_none() {
            let connection = self.stream.as_ref().ok_or("KS_STREAM")?;
            // What is still to come hides a client that left, so such a
            // request has no more than the usual time.
            if !connection.whole {
                return Ok(Val::Bool(true));
            }
            let client = connection.socket.try_clone().map_err(|_| "KS_IO")?;
            let Some(place) = self.sockets.long() else {
                self.full();
                return Err(STOPPED);
            };
            self.long = Some(place);
            VISITOR.set(Some(Visitor {
                client,
                looked: Instant::now(),
                left: false,
            }));
        }
        let before = self.allowed.unwrap_or(TIMEOUT);
        // The request has steps for each second of its time.
        let steps = |time: Duration| {
            let per = crate::runtime::STEPS / TIMEOUT.as_millis() as usize;
            isize::try_from(time.as_millis() * per as u128).unwrap_or(isize::MAX)
        };
        GAINED.set(steps(time).saturating_sub(steps(before)));
        let until = deadline - before + time;
        self.deadline = Some(until);
        self.allowed = Some(time);
        crate::runtime::until(until);
        Ok(Val::Bool(true))
    }

    /// Every worker that may take a long request has one: another try is worth
    /// it, and the run ends here.
    fn full(&mut self) {
        if let Some(connection) = self.stream.take().filter(|c| c.http) {
            failed(&connection.socket, true, "", "");
            if connection.unread {
                self.sockets.linger(connection.socket);
            }
            self.request(Some(503)).tell(None);
        }
    }

    // A connection is in: apply the request deadline, refuse a remote peer on
    // a loopback listener and read the head.
    fn admit(
        &mut self,
        stream: TcpStream,
        peer: std::net::SocketAddr,
        addr: SocketAddr,
        delimiter: &str,
        deadline: Instant,
        replay: bool,
    ) -> Checked<Val> {
        let serve = self.serve;
        let deadline = if serve { self.begin() } else { deadline };
        if addr.ip().is_loopback() && !peer.ip().is_loopback() {
            return Err(DENIED);
        }
        // The persistent listener already accepts blocking sockets. A
        // one-shot listener can pass on nonblocking mode on some systems.
        // An accepted socket never keeps the listener's nonblocking mode.
        if !serve || replay {
            stream.set_nonblocking(false).map_err(|_| "KS_IO")?;
        }
        let (mut value, remainder) = read_text(
            TimedSocket(&stream, deadline),
            Some(delimiter.as_bytes()),
            deadline,
        )?;
        let mut seen = None;
        if let Val::Str(head) = &value
            && http(head)
        {
            let mut head = head.to_string();
            seen = Some(self.trust.read(peer.ip(), &mut head));
            self.meet(seen, &head);
            value = Val::Str(head.into());
        }
        let head = match (&value, replay) {
            (Val::Str(head), true) => Some(head.to_string()),
            _ => None,
        };
        let whole = matches!(&value, Val::Str(head) if all_in(head, remainder.len()));
        self.stream = Some(Connection {
            keep: None,
            socket: stream,
            remainder: Some(remainder),
            http: matches!(&value, Val::Str(head) if http(head)),
            claim: None,
            head: head.clone(),
            replay: head,
            unread: false,
            whole,
            seen,
            waits: true,
        });
        Ok(value)
    }

    // The worker's wait for work: a new connection, or an event on a socket
    // the host owns. The result tells the entry which, so one entry serves
    // both without a worker waiting on any idle socket.
    fn next(&mut self, deadline: Instant) -> Checked<Val> {
        let addr = self.listen.ok_or(DENIED)?;
        if self.stream.is_some() || self.deadline.is_some() {
            return Err("KS_STREAM");
        }
        self.release();
        #[cfg(feature = "testing")]
        if let Some((stream, peer)) = self.pending.take() {
            let head = self.admit(stream, peer, addr, "\r\n\r\n", deadline, true)?;
            return Ok(crate::sockets::http(head));
        }
        let serve = self.serve;
        if serve {
            // The host accepts and reads requests, so this worker waits on
            // nothing but its own queue: a connection that stalls before its
            // request is complete costs no worker time.
            let sockets = self.sockets.clone();
            if !sockets.attached() {
                let listener = self.listener()?;
                sockets.attach(listener, addr.ip().is_loopback(), "\r\n\r\n")?;
            }
            if let Some(start) = self.start.take() {
                start.arrive();
            }
            return loop {
                match self.sockets.next(turn()?, true) {
                    Some(crate::sockets::Next::Socket(id, event)) => {
                        self.current = Some(id);
                        // An event is a request: the usual budget, no more.
                        self.begin();
                        break Ok(event);
                    }
                    Some(crate::sockets::Next::Http(ready)) => {
                        #[cfg(feature = "ide")]
                        let Some(ready) = self.page_asks(ready) else {
                            continue;
                        };
                        break self.accepted(ready, true);
                    }
                    #[cfg(feature = "ide")]
                    Some(crate::sockets::Next::Turned) => break Err(STOPPED),
                    None => {}
                }
            };
        }
        let listener = self.listener()?.try_clone().map_err(|_| "KS_IO")?;
        listener.set_nonblocking(true).map_err(|_| "KS_IO")?;
        loop {
            if let Some((id, event)) = self.sockets.event() {
                self.current = Some(id);
                // An event is a request: the usual budget, no more.
                self.begin();
                return Ok(event);
            }
            match crate::process::accept(&listener) {
                Ok((stream, peer)) => {
                    let head = self.admit(stream, peer, addr, "\r\n\r\n", deadline, true)?;
                    return Ok(crate::sockets::http(head));
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if !serve {
                        check(deadline)?;
                    }
                    self.sockets.wait(Duration::from_millis(5));
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted
                            | io::ErrorKind::ConnectionAborted
                            | io::ErrorKind::ConnectionReset
                    ) => {}
                Err(_) => return Err("KS_IO"),
            }
        }
    }

    /// Answers a page of this site that asks which version is there. Anybody
    /// else's request is for the program.
    #[cfg(feature = "ide")]
    fn page_asks(&mut self, ready: crate::sockets::Ready) -> Option<crate::sockets::Ready> {
        self.meet(ready.seen, &ready.head);
        let own = |line: &str| line.eq_ignore_ascii_case("sec-fetch-site: same-origin");
        if self.asked != crate::reload::ADDRESS
            || !(crate::reload::on() && self.near && ready.head.lines().any(own))
        {
            return Some(ready);
        }
        let until = Instant::now() + Duration::from_secs(1);
        let reply = bare("200 OK", &crate::reload::answer());
        if ready.stream.set_nonblocking(false).is_ok()
            && send(TimedSocket(&ready.stream, until), reply.as_bytes(), until).is_ok()
        {
            let _ = end(&ready.stream);
        }
        None
    }

    // A connection whose request the host has already read. `next` gives the
    // head again to the library that asks for it.
    fn accepted(&mut self, ready: crate::sockets::Ready, next: bool) -> Checked<Val> {
        let crate::sockets::Ready {
            stream,
            head,
            remainder,
            claim,
            unread,
            body,
            seen,
            keep,
            ..
        } = ready;
        let keep = keep.map(|kept| (kept, head.starts_with("HEAD ")));
        self.meet(seen, &head);
        self.begin();
        // A body in a file is one that the host waited for to its end.
        let whole = body.is_some() || !unread && all_in(&head, remainder.len());
        BODY.set(body.map(Into::into));
        let again = next.then(|| head.clone());
        self.stream = Some(Connection {
            keep,
            socket: stream,
            remainder: Some(remainder),
            http: http(&head),
            // The request begins again with it once its body is in.
            head: again.clone().or_else(|| unread.then(|| head.clone())),
            replay: again,
            claim,
            unread,
            whole,
            seen,
            waits: false,
        });
        let head = Val::Str(head.into());
        Ok(if next {
            crate::sockets::http(head)
        } else {
            head
        })
    }

    /// Whether the run that ended was one of a request. Its failure has a line,
    /// and its client an answer.
    fn ended(&mut self, code: Option<&str>) -> bool {
        if !self.serve || self.deadline.is_none() {
            return false;
        }
        let stream = self.stream.take();
        let short = crate::memory::waited();
        if let Some(code) = code.filter(|code| *code != STOPPED) {
            let failed = crate::runtime::failed();
            let failed = failed.unwrap_or_else(|| crate::runtime::Failed {
                kind: code.to_owned(),
                message: String::new(),
                exposed: false,
                places: Vec::new(),
            });
            let mut status = None;
            if let Some(connection) = stream.filter(|c| c.http) {
                status = Some(if short { 503 } else { 500 });
                let page = self.page(status, &failed);
                self::failed(&connection.socket, short, &page, &self.error_page);
                // A client that still sends its body would not see the reply.
                if connection.unread {
                    self.sockets.linger(connection.socket);
                }
            }
            #[cfg(feature = "testing")]
            let quiet = self.private;
            #[cfg(not(feature = "testing"))]
            let quiet = false;
            // The report of a test says it.
            if !quiet {
                self.request(status).tell(Some(&failed));
            }
        }
        self.deadline = None;
        self.finish(code.is_some());
        true
    }

    fn request(&self, status: Option<u16>) -> crate::failures::Told<'_> {
        let left = self
            .deadline
            .map(|until| until.saturating_duration_since(Instant::now()));
        crate::failures::Told {
            asked: &self.asked,
            route: &self.route,
            status,
            took: {
                let allowed = self.allowed.unwrap_or(TIMEOUT);
                allowed.saturating_sub(left.unwrap_or(allowed))
            },
            near: self.near,
        }
    }

    /// A page about a failure for the developer at this computer, else nothing.
    fn page(&self, status: Option<u16>, failed: &crate::runtime::Failed) -> String {
        let shown = self.near && !self.asked.starts_with("HEAD ");
        let page = crate::failures::PAGE.get().filter(|_| shown);
        page.map_or(String::new(), |page| page(&self.request(status), failed))
    }

    /// An answer is out.
    fn told(&self, head: &[u8], failed: Option<&crate::runtime::Failed>) {
        #[cfg(feature = "testing")]
        if self.private {
            return;
        }
        self.request(status(head)).tell(failed);
    }

    // The request ended. One that upgraded a socket and then failed leaves
    // no open socket, so a half-run `open` never receives messages.
    fn finish(&mut self, failed: bool) {
        if let Some(id) = self.upgraded.take()
            && failed
        {
            self.sockets.fail(id);
        }
        self.release();
    }

    fn release(&mut self) {
        self.upgraded = None;
        self.seen = None;
        self.near = false;
        self.asked.clear();
        self.route.clear();
        self.cookies.clear();
        self.allowed = None;
        self.long = None;
        // What one visitor's request left is nothing to the next one.
        self.scratch = Arc::default();
        VISITOR.take();
        BODY.take();
        NOTES.take();
        if let Some(id) = self.current.take() {
            self.sockets.release(id);
        }
    }

    // `hostSocket`: wait for work, upgrade the connection in hand, or act on
    // one socket by handle or exclusive name. Needs the listener grant.
    fn socket(&mut self, request: &crate::values::Entries, deadline: Instant) -> Checked<Val> {
        self.listen.ok_or(DENIED)?;
        let Some(Val::Str(op)) = request.get("op") else {
            return Err("KS_TYPE");
        };
        match &**op {
            "next" => self.next(deadline),
            "upgrade" => {
                let connection = self.stream.as_ref().ok_or("KS_STREAM")?;
                let head = connection.head.as_deref().ok_or("KS_STREAM")?;
                let remainder = connection.remainder.clone().unwrap_or_default();
                let result = self.sockets.upgrade(
                    &connection.socket,
                    connection.seen,
                    remainder,
                    head,
                    request,
                )?;
                // The host owns the connection now. Its first event waits
                // for this request to finish.
                if let Val::Map(m) = &result
                    && let Some(Val::Int(id)) = m.get("socket")
                {
                    self.stream = None;
                    self.current = Some(*id as u64);
                    self.upgraded = Some(*id as u64);
                    // The socket has its own way of saying it closed.
                    VISITOR.take();
                }
                Ok(result)
            }
            other => self.sockets.command(other, request, deadline),
        }
    }

    fn receive_bytes(&mut self, size: i64, deadline: Instant) -> Checked<Val> {
        // Leave a reply socket for a protocol error on malformed text.
        let bytes = self.receive_body(size, deadline)?;
        let text = bytes.and_then(|bytes| String::from_utf8(bytes).ok());
        Ok(text.map_or(Val::Null, |text| Val::Str(text.into())))
    }

    fn receive_raw(&mut self, size: i64, deadline: Instant) -> Checked<Val> {
        let Some(bytes) = self.receive_body(size, deadline)? else {
            return Ok(Val::Null);
        };
        let bytes: std::rc::Rc<[u8]> = bytes.into();
        BODY.set(Some(bytes.clone().into()));
        Ok(Val::Bytes(bytes))
    }

    /// Nothing when the client sent less than it announced.
    fn receive_body(&mut self, size: i64, deadline: Instant) -> Checked<Option<Vec<u8>>> {
        self.listen.ok_or(DENIED)?;
        let stream = self.stream.as_mut().ok_or("KS_STREAM")?;
        let pending = stream.remainder.take().ok_or("KS_STREAM")?;
        let size = usize::try_from(size).map_err(|_| LIMIT)?;
        if size > MAX_BYTES {
            return Err(LIMIT);
        }
        // The host has read the body, unless its length was not clear.
        let bytes = if pending.len() == size {
            pending
        } else {
            let socket = &stream.socket;
            // One that the host accepted never waits by itself.
            socket.set_nonblocking(false).map_err(|_| "KS_IO")?;
            stream.waits = true;
            // What is read here could be the start of the next request.
            stream.keep = None;
            let input = pending
                .as_slice()
                .chain(TimedSocket(&stream.socket, deadline));
            fill(input, size, deadline)?
        };
        Ok((bytes.len() == size).then_some(bytes))
    }

    /// Has a body that no value could hold read into a file. True once it is
    /// there, false without a folder for it and null without a place among
    /// those that wait. Under `--serve` the run ends here: another one begins
    /// when all of it is in, so no worker waits for a client.
    fn accept_body(&mut self, size: i64, boundary: &str, deadline: Instant) -> Checked<Val> {
        self.listen.ok_or(DENIED)?;
        if BODY.with_borrow(|body| body.as_ref().is_some_and(crate::bodies::Body::waited)) {
            return Ok(Val::Bool(true));
        }
        let size = u64::try_from(size)
            .ok()
            .filter(|size| *size <= crate::bodies::LARGEST)
            .ok_or(LIMIT)?;
        let Some(folder) = &self.write else {
            crate::runtime::report(format_args!(
                "A posted file waits below --write DIR, which this run does not have"
            ));
            return Ok(Val::Bool(false));
        };
        let file = crate::bodies::nameless(folder)?;
        let mut connection = self.stream.take().ok_or("KS_STREAM")?;
        let Some(begun) = connection.remainder.take() else {
            self.stream = Some(connection);
            return Err("KS_STREAM");
        };
        let incoming = crate::bodies::Incoming {
            file,
            size,
            boundary: boundary.to_owned(),
            begun,
        };
        if !self.sockets.attached() {
            let body = incoming.wait(&connection.socket, deadline)?;
            connection.unread = false;
            connection.remainder = Some(Vec::new());
            self.stream = Some(connection);
            BODY.set(Some(body.into()));
            return Ok(Val::Bool(true));
        }
        let upload = crate::sockets::Upload {
            stream: connection.socket,
            head: connection.head.take().ok_or("KS_STREAM")?,
            claim: connection.claim.take(),
            incoming,
            seen: connection.seen,
        };
        let Some(back) = self.sockets.receive(upload)? else {
            return Err(STOPPED);
        };
        self.stream = Some(Connection {
            keep: None,
            socket: back.stream,
            remainder: Some(back.incoming.begun),
            replay: None,
            head: Some(back.head),
            http: true,
            claim: back.claim,
            unread: true,
            whole: false,
            seen: back.seen,
            waits: true,
        });
        Ok(Val::Null)
    }
}

pub(crate) fn check(deadline: Instant) -> Checked<()> {
    timely(deadline)?;
    // A wait ends for Ctrl+C, so that a `finally` still has its time.
    if crate::meter::tidy::pending() {
        return Err(STOPPED);
    }
    Ok(())
}

fn timely(deadline: Instant) -> Checked<()> {
    if Instant::now() >= deadline {
        return Err("KS_TIMEOUT");
    }
    #[cfg(feature = "debug")]
    if STOP.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(STOPPED);
    }
    // Every transfer and wait polls here, so a helper stops as early.
    if ended() || crate::ahead::stopped() || departed() {
        return Err(STOPPED);
    }
    Ok(())
}

// Let the kernel wake us when bytes arrive. Recompute the remaining time
// before every partial transfer so slow peers cannot renew a request budget.
pub(crate) struct TimedSocket<'a>(pub(crate) &'a TcpStream, pub(crate) Instant);

impl TimedSocket<'_> {
    fn remaining(&self) -> io::Result<Duration> {
        self.1
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .map(until_next_look)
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
pub(crate) fn retry<T>(deadline: Instant, mut op: impl FnMut() -> io::Result<T>) -> Checked<T> {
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
    input: impl Read,
    delimiter: Option<&[u8]>,
    deadline: Instant,
) -> Checked<(Val, Vec<u8>)> {
    read_string(input, delimiter, deadline).map(|(text, rest)| (Val::Str(text.into()), rest))
}

// Plain text, which unlike a value can cross threads.
pub(crate) fn read_string(
    mut input: impl Read,
    delimiter: Option<&[u8]>,
    deadline: Instant,
) -> Checked<(String, Vec<u8>)> {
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
            if let Some(i) = find(&bytes[start..], end) {
                remainder = bytes.split_off(start + i + end.len());
                break;
            }
        }
        if bytes.len() == limit {
            return Err(LIMIT);
        }
    }
    let text = String::from_utf8(bytes).map_err(|_| "KS_UTF8")?;
    Ok((text, remainder))
}

/// Where the first `delimiter` begins, which is not empty.
pub(crate) fn find(bytes: &[u8], delimiter: &[u8]) -> Option<usize> {
    // Few bytes are its first, so few need the whole comparison.
    let first = delimiter[0];
    let begins = |(at, byte): (usize, &u8)| *byte == first && bytes[at..].starts_with(delimiter);
    bytes.iter().enumerate().position(begins)
}

// A close with unread input can reset the connection on macOS and discard
// a queued reply. Half-close first, then discard only bytes already available.
// Never wait for a peer to close or let a sender occupy a worker indefinitely.
pub(crate) fn end(stream: &TcpStream) -> Checked<()> {
    stream.set_nonblocking(true).map_err(|_| "KS_IO")?;
    hang_up(stream)
}

/// The same for one that never waits.
fn hang_up(mut stream: &TcpStream) -> Checked<()> {
    stream
        .shutdown(std::net::Shutdown::Write)
        .map_err(|e| if left(&e) { LEFT } else { "KS_IO" })?;
    // Hardly any client has sent more, so only those who did cost a large buffer.
    if !matches!(stream.read(&mut [0; 64]), Ok(1..)) {
        return Ok(());
    }
    let mut scratch = [0u8; 4096];
    for _ in 0..FRAME / scratch.len() {
        match stream.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    Ok(())
}

/// The status in the first line of an answer.
fn status(head: &[u8]) -> Option<u16> {
    let digits = head.strip_prefix(b"HTTP/1.1 ")?.get(..3)?;
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// The largest file that is read or written as one value.
pub(crate) const FILE_BYTES: usize = 64 * 1024 * 1024;

/// Before a value of a whole file is made or leaves: the budget has to have its
/// room, and each 16 bytes above the first MiB count as a step.
fn large(size: usize) -> Checked<()> {
    if size > FILE_BYTES {
        return Err(LIMIT);
    }
    // A helper of a `parallel` block leaves a large file to the program.
    if size > MAX_BYTES && crate::ahead::helping() {
        return Err(STOPPED);
    }
    crate::room::room(size)?;
    crate::room::owe(size)
}

/// All of a file of at most `FILE_BYTES`.
fn read_whole(root: &Option<PathBuf>, name: &str, deadline: Instant) -> Checked<Vec<u8>> {
    let (mut file, found) = opened(root, name, deadline)?;
    let size = usize::try_from(found.len()).map_err(|_| LIMIT)?;
    large(size)?;
    // A file that grows meanwhile has what a small one may have.
    let most = size.max(MAX_BYTES);
    let mut bytes = Vec::with_capacity(size + 1);
    loop {
        let end = bytes.len();
        // No more than the file has and one byte, so that a small one costs
        // little. A file that grew is read on.
        let want = if end <= size { size } else { most } + 1 - end;
        bytes.resize(end + FRAME.min(want), 0);
        let count = retry(deadline, || file.read(&mut bytes[end..]))?;
        bytes.truncate(end + count);
        if count == 0 {
            return Ok(bytes);
        }
        if bytes.len() > most {
            return Err(LIMIT);
        }
    }
}

fn text_of(bytes: Vec<u8>) -> Checked<String> {
    String::from_utf8(bytes).map_err(|_| "KS_UTF8")
}

/// As `contents`, for what becomes the content of a file.
pub(crate) fn file_contents(data: &Val) -> Checked<&[u8]> {
    let bytes = match data {
        Val::Str(text) => text.as_bytes(),
        Val::Bytes(bytes) => bytes,
        _ => return Err("KS_TYPE"),
    };
    large(bytes.len())?;
    Ok(bytes)
}

fn payload(text: &str) -> Checked<&[u8]> {
    if text.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    Ok(text.as_bytes())
}

/// Text or bytes that leave as they are.
pub(crate) fn contents(data: &Val) -> Checked<&[u8]> {
    match data {
        Val::Str(text) => payload(text),
        Val::Bytes(bytes) if bytes.len() > MAX_BYTES => Err(LIMIT),
        Val::Bytes(bytes) => Ok(bytes),
        _ => Err("KS_TYPE"),
    }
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
mod tests;
