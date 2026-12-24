// Shared by the VM and generated programs. As with the copy prototype, roots
// must be trusted and stationary. Path checks cannot prevent concurrent swaps.
use crate::values::{MAX_BYTES, Val};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, mpsc},
    time::{Duration, Instant},
};

const FRAME: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
/// How long a worker keeps what the host has no room to send.
pub(crate) const ROOM: Duration = Duration::from_secs(2);
// The longest run deadline an operator can set.
const MAX_RUN_SECONDS: u64 = 900;
// A program cannot be given longer than the longest run.
const MAX_PROCESS_MS: u64 = MAX_RUN_SECONDS * 1000;
// The largest step budget an operator can set.
const MAX_RUN_STEPS: u64 = 4_000_000_000;
const DENIED: &str = "KS_GRANT";
// A helper thread was told to stop. No program sees this.
const STOPPED: &str = "KS_CANCELLED";
const LIMIT: &str = "KS_VALUE_LIMIT";
const MISSING: &str = "KS_FILE_MISSING";
const MAX_ENV: usize = 16;
const MAX_ENV_BYTES: usize = 16 * 1024;
pub(crate) type Checked<T> = Result<T, &'static str>;
/// Tells a program started by `--service` what its standard input carries.
pub(crate) const FRAMES: (&str, &str) = ("KSCRIPT_STDIN", "frames");
/// The reads outside this process that a `parallel` block may start early.
/// Each is a listed read of the compiler, and the only host operations a
/// helper thread can call besides measuring text.
pub(crate) const AHEAD: [&str; 3] = ["hostRead", "hostServiceRead", "hostRedisRead"];

/// What such a read returns, in a form that can cross threads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Reply {
    Text(String),
    /// A provider's error code, empty for none, and its values.
    Provider(String, Vec<String>),
}

impl Reply {
    pub(crate) fn size(&self) -> usize {
        match self {
            Reply::Text(text) => text.len(),
            Reply::Provider(code, values) => {
                code.len() + values.iter().map(String::len).sum::<usize>()
            }
        }
    }

    pub(crate) fn value(self) -> Val {
        match self {
            Reply::Text(text) => Val::Str(text.into()),
            Reply::Provider(code, values) => {
                let values = values.into_iter().map(|v| Val::Str(v.into())).collect();
                Val::Map(crate::gc::Shared::new(BTreeMap::from([
                    ("ok".into(), Val::Bool(code.is_empty())),
                    ("code".into(), Val::Str(code.into())),
                    ("values".into(), Val::List(crate::gc::Shared::new(values))),
                ])))
            }
        }
    }
}

/// The caller's grants for `AHEAD`, and its deadlines. Nothing else is lent.
#[derive(Clone)]
pub(crate) struct Lent {
    connect: Option<std::net::SocketAddr>,
    provider: Option<PathBuf>,
    read: Option<PathBuf>,
    deadline: Option<Instant>,
    until: Option<Instant>,
    workers: usize,
    steps: usize,
}

/// `None` where the caller itself may not read: a worker before its first
/// request.
pub(crate) fn lend(steps: usize) -> Option<Lent> {
    if parallel() && !deadline_active() {
        return None;
    }
    HOST.with_borrow(|host| {
        Some(Lent {
            connect: host.connect,
            provider: host.provider.clone(),
            read: host.read.clone(),
            deadline: host.deadline,
            until: host.until,
            workers: host.workers.unwrap_or(1),
            steps,
        })
    })
}

/// Makes a helper thread's rights those of the block it helps. Its provider
/// process, if it has one, stays for the next block.
pub(crate) fn borrow(lent: Lent) {
    HOST.with_borrow_mut(|host| {
        let mut service = std::mem::take(&mut host.service);
        service.help(lent.workers);
        *host = Host {
            connect: lent.connect,
            provider: lent.provider,
            read: lent.read,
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
    connect: Option<std::net::SocketAddr>,
    exec: Option<PathBuf>,
    provider: Option<PathBuf>,
    service: crate::service::Service,
    read: Option<PathBuf>,
    write: Option<PathBuf>,
    // What is there may change. `write` is then the same folder.
    edit: Option<PathBuf>,
    // Standard input belongs to a person or a pipe, not to a service.
    ask: bool,
    // Static files the HTTP adapter may serve, and their remembered hashes.
    assets: Option<PathBuf>,
    files: crate::files::Files,
    listen: Option<SocketAddrV4>,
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
    given: BTreeMap<String, Option<String>>,
    #[cfg(any(feature = "ide", feature = "testing"))]
    pending: Option<(TcpStream, std::net::SocketAddr)>,
    // A test hands over each connection in `pending`. It never listens.
    #[cfg(feature = "testing")]
    private: bool,
    stream: Option<Connection>,
    sockets: crate::sockets::Sockets,
    // The socket whose event this request runs, held back from other workers.
    current: Option<u64>,
    // The socket this request upgraded. An error after the upgrade closes it.
    upgraded: Option<u64>,
    deadline: Option<Instant>,
    // Operator budget for a whole run. Unlike `deadline` it never marks a request.
    until: Option<Instant>,
    steps: Option<usize>,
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
}

fn http(head: &str) -> bool {
    let line = head.lines().next().unwrap_or_default();
    line.ends_with(" HTTP/1.1") || line.ends_with(" HTTP/1.0")
}

/// Answers a request whose program ended before it did. Without memory in time
/// another try is worth it.
fn failed(stream: &TcpStream, short: bool) {
    let until = Instant::now() + Duration::from_secs(1);
    let reply: &[u8] = if short {
        b"HTTP/1.1 503 Service Unavailable\r\nRetry-After: 5\r\n\
            Content-Length: 0\r\nConnection: close\r\n\r\n"
    } else {
        b"HTTP/1.1 500 Internal Server Error\r\n\
            Content-Length: 0\r\nConnection: close\r\n\r\n"
    };
    if send(TimedSocket(stream, until), reply, until).is_ok() {
        let _ = end(stream);
    }
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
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

// Both backends poll this between instructions in a request handler or a run
// with a deadline.
pub fn check_deadline() -> Checked<()> {
    HOST.with_borrow(|host| {
        host.deadline
            .into_iter()
            .chain(host.until)
            .min()
            .map_or(Ok(()), check)
    })?;
    if crate::ahead::stopped() {
        return Err(STOPPED);
    }
    Ok(())
}

/// The earliest deadline of this thread, for the threads it joins.
#[cfg(feature = "parallel-exec")]
pub(crate) fn deadline() -> Option<Instant> {
    HOST.with_borrow(|host| host.deadline.into_iter().chain(host.until).min())
}

/// A joined thread has no grants, only its caller's deadline.
#[cfg(feature = "parallel-exec")]
pub(crate) fn inherit(deadline: Option<Instant>) {
    HOST.with_borrow_mut(|host| host.until = deadline);
}

/// Fails once the operator's run deadline has passed.
pub(crate) fn check_run() -> Checked<()> {
    HOST.with_borrow(|host| host.until.map_or(Ok(()), check))
}

/// The step budget for one execution.
pub(crate) fn steps() -> usize {
    HOST.with_borrow(|host| host.steps.unwrap_or(crate::runtime::STEPS))
}

// A request is in flight.
pub(crate) fn deadline_active() -> bool {
    HOST.with_borrow(|host| host.deadline.is_some())
}

// Execution must keep polling, so work cannot be folded past the clock.
pub(crate) fn timed() -> bool {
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

// The calling thread counts towards the worker budget. Each extra thread
// builds its own interpreter once. Only the listener crosses request boundaries.
pub fn run<T, E, F: Fn() -> Result<T, E>>(
    execute: impl Fn() -> Result<T, E>,
    make_worker: impl Fn() -> F + Sync,
    error_code: fn(&E) -> &str,
) -> Result<T, E> {
    let serve = HOST.with_borrow(|host| host.serve);
    if serve {
        crate::runtime::serving();
    }
    if !parallel() {
        if serve {
            crate::memory::workers(1);
        }
        let result = worker(execute, error_code);
        crate::ahead::close();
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
                assets: host.assets.clone(),
                listen: host.listen,
                listener: host.listener.clone(),
                start,
                serve: true,
                announce_http: host.announce_http,
                public: host.public,
                workers: host.workers,
                sockets: host.sockets.clone(),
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
        HOST.with_borrow_mut(|host| {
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
            unavailable(&result, error_code);
        }
        result
    });
    crate::ahead::close();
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
        let failed = result.is_err();
        let handled = HOST.with_borrow_mut(|host| {
            if !host.serve || host.deadline.take().is_none() {
                return false;
            }
            let stream = host.stream.take();
            let short = crate::memory::waited();
            if failed && let Some(connection) = stream.filter(|c| c.http) {
                self::failed(&connection.socket, short);
            }
            host.finish(failed);
            true
        });
        // Between requests the process can be out of memory for a moment. A
        // program that starts is worth another try, one that never did is not.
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
        let told = std::mem::replace(&mut waiting, !handled) && !handled;
        // The report of the test says it.
        #[cfg(feature = "testing")]
        let told = told || HOST.with_borrow(|host| host.private);
        if let Err(error) = result
            && !told
        {
            crate::runtime::report(format_args!("Request failed: {}", error_code(&error)));
        }
    }
}

pub fn configure(flags: &[String]) -> Result<(), String> {
    configure_host(flags, false)
}

/// The rights a person gives to the tests of one file. Nobody is there to ask.
#[cfg(feature = "testing")]
pub fn configure_test(flags: &[String]) -> Result<(), String> {
    configure_host(flags, false)?;
    HOST.with_borrow_mut(|host| host.ask = false);
    Ok(())
}

/// The rights a person gave on the command line of a debugger. Nobody is there
/// to ask, one worker can pause, and nobody else may reach it. `given` takes
/// the place of the process's variables, for the names that may be read.
#[cfg(feature = "debug")]
pub(crate) fn configure_debug(
    flags: &[String],
    serve: bool,
    given: BTreeMap<String, Option<String>>,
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

/// What a person who starts a service needs to know. It is no log.
fn announce(line: std::fmt::Arguments) {
    #[cfg(feature = "debug")]
    if crate::runtime::told("console", &format!("{line}\n")) {
        return;
    }
    let _ = writeln!(io::stderr(), "{line}");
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
        host.listen = Some(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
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
pub fn configure_serve(flags: &[String]) -> Result<(), String> {
    configure_host(flags, true)
}

// A failed configuration must revoke all rights and close any old sockets.
fn configure_host(flags: &[String], serve_command: bool) -> Result<(), String> {
    HOST.set(Host::default());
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
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or(DENIED)?;
        match flag.as_str() {
            "--deadline" if host.until.is_none() => {
                let seconds = budget(value, MAX_RUN_SECONDS)?;
                host.until = Some(Instant::now() + Duration::from_secs(seconds));
            }
            "--steps" if host.steps.is_none() => {
                let steps = budget(value, MAX_RUN_STEPS)?;
                host.steps = Some(usize::try_from(steps).map_err(|_| DENIED)?);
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
            "--memory" if host.memory.is_none() => host.memory = Some(value.clone()),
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
            "--connect" if host.connect.is_none() => {
                host.connect = Some(crate::connect::grant(value)?)
            }
            "--service" if host.provider.is_none() => {
                host.provider = Some(crate::process::grant(value)?)
            }
            "--exec" if host.exec.is_none() => host.exec = Some(crate::process::grant(value)?),
            "--read-env"
                if host.env.len() < MAX_ENV && env_name(value) && !host.env.contains(value) =>
            {
                host.env.push(value.clone())
            }
            "--read" if host.read.is_none() => host.read = Some(root(value)?),
            "--write" if host.write.is_none() => host.write = Some(root(value)?),
            "--edit" if host.edit.is_none() => host.edit = Some(root(value)?),
            "--public" if host.assets.is_none() => host.assets = Some(root(value)?),
            "--port" if serve_command && host.listen.is_none() => {
                let port = value
                    .parse::<u16>()
                    .ok()
                    .filter(|p| p.to_string() == *value)
                    .ok_or(DENIED)?;
                host.listen = Some(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
            }
            "--listen" | "--listen-public" if host.listen.is_none() => {
                let addr = match value.parse::<SocketAddrV4>() {
                    Ok(addr) => addr,
                    Err(_) if flag == "--listen-public" => named(value)?,
                    Err(_) => return Err(DENIED.into()),
                };
                let ip = *addr.ip();
                if (flag == "--listen" && ip != Ipv4Addr::LOCALHOST)
                    || !(unicast(ip) || flag == "--listen-public" && ip.is_unspecified())
                {
                    return Err(DENIED.into());
                }
                host.listen = Some(addr);
                host.public = flag == "--listen-public";
            }
            _ => return Err(DENIED.into()),
        }
    }
    // A file created in one folder and changed in another would be two files.
    if let Some(edit) = &host.edit {
        if host.write.get_or_insert_with(|| edit.clone()) != edit {
            return Err(DENIED.into());
        }
        // Replacing a granted program would grant every other one.
        let mut programs = host.exec.iter().chain(&host.provider);
        if programs.any(|program| program.starts_with(edit)) {
            return Err(DENIED.into());
        }
    }
    // A writable public folder would publish whatever the program stores.
    if let (Some(public), Some(write)) = (&host.assets, &host.write)
        && (public.starts_with(write) || write.starts_with(public))
    {
        return Err(DENIED.into());
    }
    if serve_command {
        host.listen
            .get_or_insert(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8000));
    }
    // Socket limits belong to a service.
    if !host.serve
        && (host.socket_idle.is_some()
            || host.socket_head.is_some()
            || host.socket_per_ip.is_some())
    {
        return Err(DENIED.into());
    }
    host.sockets
        .configure(host.socket_idle, host.socket_head, host.socket_per_ip);
    // Run budgets are for trusted workers. Request handling keeps its own.
    if (host.serve && host.listen.is_none())
        || (host.workers.is_some() && !host.serve)
        || (host.until.is_some() && (host.serve || host.listen.is_some()))
        // More work needs a clock that ends it.
        || (host.steps.is_some() && host.until.is_none())
    {
        return Err(DENIED.into());
    }
    // A service that cannot fit says so now, not at some request.
    if host.serve || host.memory.is_some() {
        crate::memory::configure(host.memory.as_deref())?;
    }
    host.ask = !host.serve && host.listen.is_none() && std::env::var_os(FRAMES.0).is_none();
    HOST.set(host);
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

fn unicast(ip: Ipv4Addr) -> bool {
    !(ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast())
}

/// Resolves `NAME:PORT` to the one address of this machine that the name points at.
fn named(value: &str) -> Result<SocketAddrV4, String> {
    let mut local: Vec<SocketAddrV4> = value
        .to_socket_addrs()
        .map_err(|_| DENIED)?
        .filter_map(|addr| match addr {
            std::net::SocketAddr::V4(addr) => Some(addr),
            _ => None,
        })
        .filter(|addr| unicast(*addr.ip()) && std::net::UdpSocket::bind((*addr.ip(), 0)).is_ok())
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
    /// The operations in `AHEAD`, on the caller and on a helper alike.
    fn read(&mut self, name: &str, args: &[Val], deadline: Instant) -> Checked<Reply> {
        match (name, args) {
            ("hostRead", [Val::Str(file)]) => {
                let file = open_text(&self.read, file, deadline)?;
                read_string(file, None, deadline).map(|(text, _)| Reply::Text(text))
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

pub fn call(name: &str, stack: &mut Vec<Val>) -> Result<Val, String> {
    let count = match name {
        "hostService" | "hostServiceRead" | "hostRedisRead" | "hostRead" | "hostReceive"
        | "hostReceiveBytes" | "hostByteLength" | "hostSend" | "hostFileInfo" | "hostSocket" => 1,
        "hostSendFile" => 3,
        "hostExchange" | "hostWrite" | "hostProcess" => 2,
        "hostEnv" | "hostStat" | "hostCreateFolder" | "hostAsk" | "hostAskHidden"
        | "hostPrintError" => 1,
        "hostList" | "hostCopy" | "hostReplace" | "hostAppend" | "hostMove" | "hostDelete" => 2,
        "hostClock" | "hostTerminal" => 0,
        #[cfg(feature = "testing")]
        crate::test_app::CALL => 1,
        _ => return Err(DENIED.into()),
    };
    let start = stack.len().checked_sub(count).ok_or("KS_STACK")?;
    let args = stack.drain(start..);
    // Nothing hidden leaves the program: reveal it where it is sent.
    if args.as_slice().iter().any(Val::holds_hidden) {
        return Err("KS_HIDDEN".into());
    }
    if let ("hostAsk" | "hostAskHidden", [Val::Str(question)]) = (name, args.as_slice()) {
        return ask(question, name == "hostAskHidden").map_err(str::to_owned);
    }
    #[cfg(feature = "testing")]
    if name == crate::test_app::CALL {
        return match args.as_slice() {
            [Val::Str(request)] => crate::test_app::answer(request),
            _ => Err("KS_TYPE".into()),
        };
    }
    // Before the first receive, all workers must follow the same startup path.
    // In particular do not duplicate an effect for every idle worker.
    // Reading the clock or a granted variable is not an effect, and a line on
    // standard error is one that `echo` has too.
    if parallel()
        && !deadline_active()
        && !matches!(
            name,
            "hostReceive"
                | "hostByteLength"
                | "hostClock"
                | "hostEnv"
                | "hostTerminal"
                | "hostPrintError"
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
    if crate::ahead::helping() && name != "hostByteLength" {
        return Err(DENIED.into());
    }
    HOST.with_borrow_mut(|host| match (name, args.as_slice()) {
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
        ("hostProcess", [args, Val::Duration(limit)]) => {
            let path = host.exec.as_deref().ok_or(DENIED)?;
            // The program's own limit, inside any request or run deadline.
            let outer = host.deadline.into_iter().chain(host.until).min();
            let (deadline, own) = process_deadline(*limit, outer)?;
            crate::process::run(path, args, deadline).map_err(|code| match code {
                "KS_TIMEOUT" if own => "KS_PROCESS_TIMEOUT",
                code => code,
            })
        }
        ("hostProcess", _) => Err("KS_TYPE"),
        ("hostClock", []) => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .map(Val::Int)
            .ok_or("KS_IO"),
        // Read at the call, never at build time. Errors carry codes only.
        ("hostEnv", [Val::Str(name)]) => {
            if !host.env.iter().any(|n| n.as_str() == &**name) {
                return Err(DENIED);
            }
            #[cfg(feature = "debug")]
            if let Some(value) = host.given.get(&**name) {
                return Ok(value
                    .as_deref()
                    .map_or(Val::Null, |value| Val::Str(value.into())));
            }
            match std::env::var_os(&**name) {
                None => Ok(Val::Null),
                Some(value) if value.len() > MAX_ENV_BYTES => Err(LIMIT),
                Some(value) => value
                    .into_string()
                    .map(|v| Val::Str(v.into()))
                    .map_err(|_| "KS_UTF8"),
            }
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
        ("hostTerminal", []) => Ok(crate::asking::screen(host.ask)),
        ("hostPrintError", [Val::Str(text)]) => {
            crate::runtime::report(format_args!("{}", &**text));
            Ok(Val::Bool(true))
        }
        ("hostSocket", [Val::Map(request)]) => host.socket(request, deadline),
        ("hostReceive", [Val::Str(delimiter)]) => host.receive(delimiter, deadline),
        ("hostReceiveBytes", [Val::Int(size)]) => host.receive_bytes(*size, deadline),
        ("hostByteLength", [Val::Str(text)]) => Ok(Val::Int(text.len() as i64)),
        ("hostFileInfo", [Val::Str(file)]) => {
            let root = host.assets.as_deref().ok_or(DENIED)?;
            host.files.info(root, file, deadline)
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
            host.deliver(stream, head, Some(rest), deadline)?;
            Ok(Val::Bool(true))
        }
        ("hostSend", [Val::Str(text)]) => {
            host.listen.ok_or(DENIED)?;
            // What came before can have used up the time. Its client hears so.
            check(deadline)?;
            let stream = host.stream.take().ok_or("KS_STREAM")?;
            let bytes = payload(text)?;
            host.deliver(stream, bytes, None, deadline)?;
            Ok(Val::Bool(true))
        }
        (_, args) => {
            let folders = Folders {
                read: &host.read,
                write: &host.write,
                edit: &host.edit,
                public: &host.assets,
            };
            crate::disk::call(name, args, &folders, deadline)
        }
    })
    .map_err(String::from)
}

/// The folders this run was granted.
pub(crate) struct Folders<'a> {
    pub(crate) read: &'a Option<PathBuf>,
    pub(crate) write: &'a Option<PathBuf>,
    pub(crate) edit: &'a Option<PathBuf>,
    pub(crate) public: &'a Option<PathBuf>,
}

/// The time a person takes to answer is not the script's.
fn ask(question: &str, hidden: bool) -> Checked<Val> {
    if !HOST.with_borrow(|host| host.ask) {
        return Err("KS_ASK");
    }
    check_run()?;
    let asked = Instant::now();
    let answer = crate::asking::ask(question, hidden);
    HOST.with_borrow_mut(|host| {
        if let Some(until) = &mut host.until {
            *until += asked.elapsed();
        }
    });
    answer
}

/// The one way a script's file name becomes an open file to read.
pub(crate) fn open_text(
    root: &Option<PathBuf>,
    name: &str,
    deadline: Instant,
) -> Checked<fs::File> {
    let path = resolve(root, name, deadline)?;
    let meta = metadata(&path)?;
    if !regular(&meta) {
        return Err(DENIED);
    }
    if meta.len() > MAX_BYTES as u64 {
        return Err(LIMIT);
    }
    open(&path, fs::OpenOptions::new().read(true), &meta)
}

/// Opens the file that was checked, not one that took its place since.
pub(crate) fn open(
    path: &Path,
    options: &fs::OpenOptions,
    checked: &fs::Metadata,
) -> Checked<fs::File> {
    let file = options.open(path).map_err(|_| "KS_IO")?;
    let meta = file.metadata().map_err(|_| "KS_IO")?;
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino()) == (checked.dev(), checked.ino())
    };
    #[cfg(not(unix))]
    let same = meta.is_file() == checked.is_file();
    (same && regular(&meta)).then_some(file).ok_or(DENIED)
}

/// A file under one name. Another name could be outside the granted folder.
pub(crate) fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    let one = std::os::unix::fs::MetadataExt::nlink(meta) == 1;
    #[cfg(not(unix))]
    let one = true;
    meta.is_file() && one
}

/// What is at a path itself, never where a link leads. `KS_FILE_MISSING` when
/// the name is free.
pub(crate) fn metadata(path: &Path) -> Checked<fs::Metadata> {
    let meta = path.symlink_metadata().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => MISSING,
        _ => DENIED,
    })?;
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
    #[cfg(test)]
    CHECKED.get()(path);
    Ok(meta)
}

#[cfg(test)]
thread_local! {
    /// What a test does to a path between its check and its use.
    pub(crate) static CHECKED: std::cell::Cell<fn(&Path)> = const { std::cell::Cell::new(|_| {}) };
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

pub(crate) fn resolve(root: &Option<PathBuf>, name: &str, deadline: Instant) -> Checked<PathBuf> {
    let mut path = root.as_ref().ok_or(DENIED)?.clone();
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
        path.push(part);
        // A file has nothing below it, and a link is refused by `metadata`.
        if parts.peek().is_some() && !metadata(&path)?.is_dir() {
            return Err(MISSING);
        }
    }
    Ok(path)
}

/// Use one relative path grammar across platforms. Exclude Windows drive
/// names, alternate streams, device files and dot/space aliases.
pub(crate) fn plain(part: &str) -> bool {
    if part.is_empty() || part.ends_with(['.', ' ']) || part.contains(['/', '\\', ':', '\0']) {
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
    let mut sent = 0;
    while sent < bytes.len() {
        match stream.write(&bytes[sent..bytes.len().min(sent + FRAME)]) {
            Ok(0) => return Err("KS_IO"),
            Ok(n) => sent += n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err("KS_IO"),
        }
    }
    Ok(sent)
}

// Linux can join the tail of a reply and the FIN in one TCP segment.
#[cfg(all(target_os = "linux", feature = "host"))]
fn cork(stream: &TcpStream, on: bool) {
    let _ = socket2::SockRef::from(stream).set_tcp_cork(on);
}

#[cfg(not(all(target_os = "linux", feature = "host")))]
fn cork(_: &TcpStream, _: bool) {}

impl Host {
    /// Sends a reply and closes the connection. In a service this worker only
    /// sends what the client takes at once: the host does the rest, so a client
    /// that reads slowly holds nobody up.
    fn deliver(
        &mut self,
        connection: Connection,
        bytes: &[u8],
        mut rest: Option<crate::files::Rest>,
        deadline: Instant,
    ) -> Checked<()> {
        let Connection {
            socket: stream,
            claim,
            ..
        } = connection;
        if !self.sockets.attached() {
            send(TimedSocket(&stream, deadline), bytes, deadline)?;
            if let Some(rest) = &mut rest {
                let last = Instant::now() + crate::files::allowance(rest.left());
                let mut chunk = Vec::new();
                while rest.next(&mut chunk)? {
                    let until = last.min(Instant::now() + crate::files::STALL);
                    send(TimedSocket(&stream, until), &chunk, until)?;
                }
            }
            return end(&stream);
        }
        stream.set_nonblocking(true).map_err(|_| "KS_IO")?;
        cork(&stream, true);
        let mut left = bytes[push(&stream, bytes)?..].to_vec();
        // A large file is the host's after its first megabyte.
        for _ in 0..16 {
            if !left.is_empty() {
                break;
            }
            let Some(file) = &mut rest else {
                return end(&stream);
            };
            if !file.next(&mut left)? {
                return end(&stream);
            }
            let sent = push(&stream, &left)?;
            left.drain(..sent);
        }
        cork(&stream, false);
        // Without room it stays here until those furthest behind give way. When
        // all keep up this one is cut, so its worker serves others again.
        let until = Instant::now() + ROOM;
        let mut unsent = crate::sockets::Unsent {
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
                return end(&unsent.stream);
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
                if self.announce_http {
                    announce(format_args!("Serving http://{address}/"));
                    if self.public {
                        announce(format_args!("Warning  --listen-public exposes plain HTTP. Use a TLS reverse proxy for public HTTPS."));
                    }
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
        #[cfg(any(feature = "ide", feature = "testing"))]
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
                if let Some(crate::sockets::Next::Http(ready)) = sockets.next(turn()?, false) {
                    return self.accepted(ready, false);
                }
            }
        } else {
            retry(deadline, || listener.accept())?
        };
        self.admit(stream, peer, addr, delimiter, deadline, false)
    }

    // Work is in: the usual budget, no more.
    fn begin(&mut self) -> Instant {
        let until = Instant::now() + TIMEOUT;
        self.deadline = Some(until);
        crate::runtime::until(until);
        crate::memory::accepted(until);
        until
    }

    // A connection is in: apply the request deadline, refuse a remote peer on
    // a loopback listener and read the head.
    fn admit(
        &mut self,
        stream: TcpStream,
        peer: std::net::SocketAddr,
        addr: SocketAddrV4,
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
        let (value, remainder) = read_text(
            TimedSocket(&stream, deadline),
            Some(delimiter.as_bytes()),
            deadline,
        )?;
        let head = match (&value, replay) {
            (Val::Str(head), true) => Some(head.to_string()),
            _ => None,
        };
        self.stream = Some(Connection {
            socket: stream,
            remainder: Some(remainder),
            http: matches!(&value, Val::Str(head) if http(head)),
            claim: None,
            head: head.clone(),
            replay: head,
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
        #[cfg(any(feature = "ide", feature = "testing"))]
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
                    Some(crate::sockets::Next::Http(ready)) => break self.accepted(ready, true),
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
            match listener.accept() {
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

    // A connection whose request the host has already read. `next` gives the
    // head again to the library that asks for it.
    fn accepted(&mut self, ready: crate::sockets::Ready, next: bool) -> Checked<Val> {
        let crate::sockets::Ready {
            stream,
            head,
            remainder,
            claim,
            ..
        } = ready;
        stream.set_nonblocking(false).map_err(|_| "KS_IO")?;
        self.begin();
        let again = next.then(|| head.clone());
        self.stream = Some(Connection {
            socket: stream,
            remainder: Some(remainder),
            http: http(&head),
            head: again.clone(),
            replay: again,
            claim,
        });
        let head = Val::Str(head.into());
        Ok(if next {
            crate::sockets::http(head)
        } else {
            head
        })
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
        if let Some(id) = self.current.take() {
            self.sockets.release(id);
        }
    }

    // `hostSocket`: wait for work, upgrade the connection in hand, or act on
    // one socket by handle or exclusive name. Needs the listener grant.
    fn socket(&mut self, request: &BTreeMap<String, Val>, deadline: Instant) -> Checked<Val> {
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
                let result = self
                    .sockets
                    .upgrade(&connection.socket, remainder, head, request)?;
                // The host owns the connection now. Its first event waits
                // for this request to finish.
                if let Val::Map(m) = &result
                    && let Some(Val::Int(id)) = m.get("socket")
                {
                    self.stream = None;
                    self.current = Some(*id as u64);
                    self.upgraded = Some(*id as u64);
                }
                Ok(result)
            }
            other => self.sockets.command(other, request, deadline),
        }
    }

    fn receive_bytes(&mut self, size: i64, deadline: Instant) -> Checked<Val> {
        self.listen.ok_or(DENIED)?;
        let stream = self.stream.as_mut().ok_or("KS_STREAM")?;
        let pending = stream.remainder.take().ok_or("KS_STREAM")?;
        let size = usize::try_from(size).map_err(|_| LIMIT)?;
        if size > MAX_BYTES {
            return Err(LIMIT);
        }
        // The host has read the body, unless its length was not clear.
        if pending.len() == size {
            return Ok(String::from_utf8(pending).map_or(Val::Null, |text| Val::Str(text.into())));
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

pub(crate) fn check(deadline: Instant) -> Checked<()> {
    if Instant::now() >= deadline {
        return Err("KS_TIMEOUT");
    }
    #[cfg(feature = "debug")]
    if STOP.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(STOPPED);
    }
    // Every transfer and wait polls here, so a helper stops as early.
    if crate::ahead::stopped() {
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
    Ok((text, remainder))
}

// A close with unread input can reset the connection on macOS and discard
// a queued reply. Half-close first, then discard only bytes already available.
// Never wait for a peer to close or let a sender occupy a worker indefinitely.
pub(crate) fn end(mut stream: &TcpStream) -> Checked<()> {
    stream
        .shutdown(std::net::Shutdown::Write)
        .map_err(|_| "KS_IO")?;
    stream.set_nonblocking(true).map_err(|_| "KS_IO")?;
    let mut scratch = [0u8; 4096];
    for _ in 0..FRAME / scratch.len() {
        match stream.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    Ok(())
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
mod tests;

#[cfg(feature = "ide")]
pub(crate) fn managed(
    stopped: fn() -> bool,
    execute: impl FnMut() -> crate::Result<String>,
) -> crate::Result<String> {
    crate::runtime::serving();
    let result = serve_managed(stopped, execute);
    crate::ahead::close();
    crate::runtime::served();
    result
}

#[cfg(feature = "ide")]
fn serve_managed(
    stopped: fn() -> bool,
    mut execute: impl FnMut() -> crate::Result<String>,
) -> crate::Result<String> {
    let io_error = |_| crate::diagnostic("KS_IO", "Managed listener failed");
    let listener = HOST
        .with_borrow_mut(|h| {
            h.listener()
                .and_then(|l| l.try_clone().map_err(|_| "KS_IO"))
        })
        .map_err(|code| crate::diagnostic(code, "Cannot bind managed listener"))?;
    listener.set_nonblocking(true).map_err(io_error)?;
    while !stopped() {
        let pair = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(io_error(e)),
        };
        pair.0.set_nonblocking(false).map_err(io_error)?;
        HOST.with_borrow_mut(|h| h.pending = Some(pair));
        let result = execute();
        // As in `worker`: nothing of a failed block reaches the next request.
        crate::ahead::finish();
        let handled = HOST.with_borrow_mut(|h| {
            h.stream = None;
            h.pending = None;
            h.deadline.take().is_some()
        });
        if !handled {
            result?;
            return Err(crate::diagnostic(
                "KS_SERVE",
                "Entry did not receive the request",
            ));
        }
        if let Err(err) = result {
            crate::runtime::report(format_args!("Request failed: {}", err["code"]));
        }
    }
    Ok(String::new())
}
