// Shared by the VM and standalone programs using the reviewed process adapter.
use crate::{
    gc::Shared,
    system::{Place, entered, metadata, root},
    values::{MAX_BYTES, Val},
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::{ErrorKind, Read},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const DENIED: &str = "KS_GRANT";
const LIMIT: &str = "KS_VALUE_LIMIT";
pub const MAX_ARGS: usize = 64;
pub const MAX_ARG_BYTES: usize = 16 * 1024;
type Checked<T> = Result<T, &'static str>;

/// Set by `kscript run` and `serve`: what they start ends with them.
#[cfg(feature = "testing")]
static ENDS_WITH_RUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "testing")]
pub(crate) fn end_with_run() {
    ENDS_WITH_RUN.store(true, Ordering::Relaxed);
}

/// Set by a run that answers requests. It starts no program beside itself, as
/// one would outlive the request that started it.
#[cfg(feature = "testing")]
static SERVES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "testing")]
pub(crate) fn serves() {
    SERVES.store(true, Ordering::Relaxed);
}

/// Whether a program goes under a guard, which ends it when this process ends,
/// however that is: a signal leaves no time limit and no other way to.
#[cfg(feature = "testing")]
fn under_guard() -> bool {
    ENDS_WITH_RUN.load(Ordering::Relaxed) || crate::test_runner::calls::running()
}

/// How many programs one run can be granted.
pub const MAX_PROGRAMS: usize = 8;
const MAX_VARIABLES: usize = 64;
/// Names and values of all variables together.
const MAX_VARIABLE_BYTES: usize = 16 * 1024;

/// The programs of `--exec`, each with the name a script calls it by.
pub type Programs = Vec<(String, PathBuf)>;

/// `--exec [NAME=]FILE`. The file is an absolute path, or a name alone that
/// PATH finds. A file gives its own name, as it was typed.
pub fn named(value: &str) -> Checked<(String, PathBuf)> {
    let own = |file: &str| {
        let name = Path::new(file).file_name().and_then(|name| name.to_str());
        name.map(|name| named_by(name, std::env::consts::EXE_SUFFIX).to_owned())
    };
    let plain = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.');
    let split = value
        .split_once('=')
        .filter(|_| !Path::new(value).is_absolute());
    let (name, file) = match split {
        Some((name, file)) => (Some(name.to_owned()), file),
        None => (own(value), value),
    };
    let refused = |why: &str| {
        crate::runtime::report(format_args!("--exec {value}: {why}"));
        DENIED
    };
    let name = name.filter(|name| !name.is_empty() && (split.is_none() || name.bytes().all(plain)));
    let name = name.ok_or_else(|| refused("not a name of letters, digits, `-`, `_` and `.`"))?;
    let path = found(file).map_err(refused)?;
    if led_elsewhere(file) {
        let real = path.display();
        crate::runtime::report(format_args!("--exec {name} runs {real}"));
    }
    Ok((name, path))
}

/// Whether PATH or a link chose the file that runs. One that was named in full
/// and reached by no link is the one typed, however the system writes its path:
/// Windows puts `\\?\` before a canonical one and lengthens its short names.
fn led_elsewhere(file: &str) -> bool {
    let typed = Path::new(file);
    let link = |at: &Path| at.symlink_metadata().is_ok_and(|meta| meta.is_symlink());
    !typed.is_absolute() || typed.ancestors().any(link)
}

/// The file that runs for `file`: PATH is searched and links are followed once,
/// here. What starts later is this file.
fn found(file: &str) -> Result<PathBuf, &'static str> {
    let typed = Path::new(file);
    let path = if typed.is_absolute() {
        typed.to_owned()
    } else if file.contains(['/', '\\']) {
        return Err("a relative path. Give the absolute path, or the name alone");
    } else {
        searched(file).ok_or("no folder of PATH has a program of this name")?
    };
    // A separator or `.` at the end asks for a folder.
    if path
        .file_name()
        .and_then(|name| path.to_str()?.strip_suffix(name.to_str()?))
        .is_none()
    {
        return Err("not the path of a file");
    }
    let real = path.canonicalize().map_err(|_| "there is no such file")?;
    let meta = metadata(&real).map_err(|_| "this user may not look at it")?;
    if !meta.is_file() {
        return Err("not a file");
    }
    #[cfg(unix)]
    if std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 == 0 {
        return Err("it is not marked as a program");
    }
    let real = real.to_str().ok_or("its path is not UTF-8")?;
    grant(real).map_err(|_| match cfg!(windows) {
        true => "only a .exe file is started",
        false => "it cannot be started",
    })
}

/// The first file of this name in a folder of PATH. A folder that is not named
/// by an absolute path, and the one that is current, are passed over: what lies
/// in them is not what the person means by a name.
fn searched(name: &str) -> Option<PathBuf> {
    let file = match name.ends_with(std::env::consts::EXE_SUFFIX) {
        true => name.to_owned(),
        false => [name, std::env::consts::EXE_SUFFIX].concat(),
    };
    let here = std::env::current_dir().ok();
    let folders = std::env::var_os("PATH")?;
    std::env::split_paths(&folders)
        .filter(|folder| folder.is_absolute() && Some(folder) != here.as_ref())
        .map(|folder| folder.join(&file))
        .find(|path| path.is_file())
}

/// The name of a program's file without the ending of the system, in any case:
/// Windows starts `GIT.EXE` too.
fn named_by<'a>(file: &'a str, ending: &str) -> &'a str {
    let split = file.len().checked_sub(ending.len());
    match split.and_then(|at| file.split_at_checked(at)) {
        Some((name, end)) if !name.is_empty() && end.eq_ignore_ascii_case(ending) => name,
        _ => file,
    }
}

/// The one that a script names, or the only one there is.
fn chosen<'a>(programs: &'a Programs, name: Option<&str>) -> Checked<&'a Path> {
    let mut found = programs
        .iter()
        .filter(|(own, _)| name.is_none_or(|n| n == own));
    match (programs.is_empty(), found.next(), found.next()) {
        (true, ..) => Err(DENIED),
        (_, Some((_, path)), None) => Ok(path),
        _ => Err("KS_PROGRAM"),
    }
}

/// Variables that change which code a program loads, or that are this host's.
fn reserved(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let starts = ["LD_", "DYLD_", "__XPC_", "KSCRIPT_"];
    name == "GCONV_PATH" || starts.iter().any(|start| name.starts_with(start))
}

fn texts(value: &Val) -> Checked<Vec<&str>> {
    let Val::List(items) = value else {
        return Err("KS_TYPE");
    };
    let mut texts = Vec::new();
    for item in items.iter() {
        let Val::Str(text) = item else {
            return Err("KS_TYPE");
        };
        texts.push(&text[..]);
    }
    Ok(texts)
}

/// Runs a granted program as a script asks. `how` can hold `program`,
/// `folder` (below `root`), `env`, `keep`, `input` and `show`. `kept` looks up
/// a variable of this process that the caller may use.
pub fn run(
    programs: &Programs,
    root: &Option<PathBuf>,
    kept: impl Fn(&str) -> Checked<Option<OsString>>,
    args: &Val,
    how: &Val,
    deadline: Instant,
) -> Checked<Val> {
    let how = match how {
        Val::Null => None,
        Val::Map(how) => Some(how),
        _ => return Err("KS_TYPE"),
    };
    let part = |name: &str| how.and_then(|how| how.get(name)).unwrap_or(&Val::Null);
    let text = |name: &str| match part(name) {
        Val::Null => Ok(None),
        Val::Str(text) => Ok(Some(&**text)),
        _ => Err("KS_TYPE"),
    };
    // A program that was started before: wait for it, stop it or kill it.
    // Only the reviewed adapter can say how, so only it can name one.
    if let Some(end) = text("end")? {
        #[cfg(not(feature = "testing"))]
        return Err(not_here(end, deadline));
        #[cfg(feature = "testing")]
        let Val::Int(id) = part("id") else {
            return Err("KS_TYPE");
        };
        #[cfg(feature = "testing")]
        return background::end(*id, end, deadline);
    }
    let path = chosen(programs, text("program")?)?;
    let folder = match text("folder")? {
        None => Place::new(path.parent().ok_or(DENIED)?.to_path_buf()),
        Some(name) => entered(root, name, deadline)?,
    };
    let mut variables = BTreeMap::new();
    let mut set = |name, value| {
        variables
            .insert(name, value)
            .map_or(Ok(()), |_| Err("KS_ARGUMENT"))
    };
    match part("env") {
        Val::Null => {}
        Val::Map(env) => {
            for (name, value) in env.iter() {
                let Val::Str(value) = value else {
                    return Err("KS_TYPE");
                };
                set(name.as_str(), OsString::from(&**value))?;
            }
        }
        _ => return Err("KS_TYPE"),
    }
    if !matches!(part("keep"), Val::Null) {
        for name in texts(part("keep"))? {
            if reserved(name) {
                return Err("KS_ARGUMENT");
            }
            // One that is not set stays so.
            if let Some(value) = kept(name)? {
                set(name, value)?;
            }
        }
    }
    let odd = |(name, value): (&&str, &OsString)| {
        let nul = value.as_encoded_bytes().contains(&0);
        name.is_empty() || name.contains(['=', '\0']) || reserved(name) || nul
    };
    if variables.iter().any(odd) {
        return Err("KS_ARGUMENT");
    }
    let bytes = |(name, value): (&&str, &OsString)| name.len() + value.len();
    if variables.len() > MAX_VARIABLES
        || variables.iter().map(bytes).sum::<usize>() > MAX_VARIABLE_BYTES
    {
        return Err(LIMIT);
    }
    let input = text("input")?.map(str::to_owned);
    let show = match part("show") {
        Val::Null => false,
        Val::Bool(show) => *show && crate::runtime::lend(),
        _ => return Err("KS_TYPE"),
    };
    let command = command(&folder, path, args, variables)?;
    match part("start") {
        Val::Bool(true) if show => Err("KS_ARGUMENT"),
        Val::Bool(true) => {
            #[cfg(feature = "testing")]
            if under_guard() && !SERVES.load(Ordering::Relaxed) {
                return background::start(command, input);
            }
            let _ = (command, input);
            Err("KS_START")
        }
        _ => finish(command, deadline, input, show),
    }
}

#[cfg(feature = "testing")]
pub(crate) use background::end_all;
/// Nothing is ever started to run beside the script here.
#[cfg(not(feature = "testing"))]
pub(crate) fn end_all() {}

#[cfg(not(feature = "testing"))]
fn not_here(_: &str, _: Instant) -> &'static str {
    "KS_START"
}

/// Programs that run beside the script, for `process.start`. All end with the
/// run.
#[cfg(feature = "testing")]
mod background {
    use super::*;
    use std::{
        io::Write,
        sync::{Mutex, PoisonError},
    };

    /// A thread that reads a stream, and what it has read.
    type Stream = (thread::JoinHandle<()>, Arc<Mutex<Vec<u8>>>);

    struct Running {
        id: i64,
        child: Child,
        /// Under a guard of a test: the program ends when this closes.
        input: Option<std::process::ChildStdin>,
        guarded: bool,
        streams: Vec<Stream>,
        _permit: Arc<Permit>,
    }

    static RUNNING: Mutex<(i64, Vec<Running>)> = Mutex::new((0, Vec::new()));

    fn running() -> std::sync::MutexGuard<'static, (i64, Vec<Running>)> {
        RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads a stream as it fills, so that the program never waits. One byte
    /// past the limit is kept, which `end` then refuses.
    fn drain(
        mut stream: impl Read + Send + 'static,
    ) -> (thread::JoinHandle<()>, Arc<Mutex<Vec<u8>>>) {
        let held = Arc::new(Mutex::new(Vec::new()));
        let to = held.clone();
        let reading = thread::spawn(move || {
            let mut part = [0; 4096];
            while let Ok(count @ 1..) = stream.read(&mut part) {
                let mut held = to.lock().unwrap_or_else(PoisonError::into_inner);
                let room = (MAX_BYTES + 1).saturating_sub(held.len());
                held.extend_from_slice(&part[..count.min(room)]);
            }
        });
        (reading, held)
    }

    pub(super) fn start(command: Command, input: Option<String>) -> Checked<Val> {
        if input.as_ref().is_some_and(|input| input.len() > MAX_BYTES) {
            return Err(LIMIT);
        }
        let permit = Permit::acquire()?;
        let input = input.map(String::into_bytes);
        // Only the test of this module starts one without a guard.
        let (mut command, input, guarded) = match super::under_guard() {
            true => {
                let (mut guard, framed) = crate::test_runner::calls::guarded(&command, input)?;
                crate::test_runner::calls::started(&mut guard);
                (guard, Some(framed), true)
            }
            false => (command, input, false),
        };
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child =
            crate::system::starting(|| super::start(&mut command).map_err(|_| "KS_IO"))?;
        let mut streams = Vec::new();
        if let (Some(out), Some(errors)) = (child.stdout.take(), child.stderr.take()) {
            streams = vec![drain(out), drain(errors)];
        }
        let mut stdin = child.stdin.take();
        if let (Some(to), Some(input)) = (stdin.as_mut(), input) {
            // A guard reads all of it at once. Another program may read late,
            // so a thread of its own writes there.
            if guarded {
                to.write_all(&input).map_err(|_| "KS_IO")?;
            } else if let Some(mut to) = stdin.take() {
                thread::spawn(move || to.write_all(&input));
            }
        }
        let mut running = running();
        running.0 += 1;
        let id = running.0;
        running.1.push(Running {
            id,
            child,
            input: stdin,
            guarded,
            streams,
            _permit: permit,
        });
        Ok(Val::Map(Shared::new(crate::values::Entries::from([(
            "id".into(),
            Val::Int(id),
        )]))))
    }

    fn take(id: i64) -> Checked<Running> {
        let mut running = running();
        let at = running.1.iter().position(|one| one.id == id);
        at.map(|at| running.1.remove(at)).ok_or("KS_ARGUMENT")
    }

    /// Asks the program to end. A system without that signal ends it at once.
    fn ask(one: &mut Running) {
        // A guard ends its program when the input closes.
        if one.guarded {
            one.input = None;
            return;
        }
        #[cfg(unix)]
        let _ = Command::new("/bin/kill")
            .args(["-TERM", &one.child.id().to_string()])
            .stderr(Stdio::null())
            .status();
        #[cfg(not(unix))]
        let _ = one.child.kill();
    }

    fn ended(one: &mut Running, until: Instant) -> Checked<Option<std::process::ExitStatus>> {
        loop {
            if let Some(status) = one.child.try_wait().map_err(|_| "KS_IO")? {
                return Ok(Some(status));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// `wait`, `stop` or `kill`. Gives what `run` gives.
    pub(super) fn end(id: i64, how: &str, deadline: Instant) -> Checked<Val> {
        let mut one = take(id)?;
        match how {
            "wait" => {}
            "stop" => {
                ask(&mut one);
                let grace = Instant::now() + Duration::from_secs(5);
                if ended(&mut one, grace.min(deadline))?.is_none() {
                    let _ = one.child.kill();
                }
            }
            "kill" if one.guarded => ask(&mut one),
            "kill" => {
                let _ = one.child.kill();
            }
            _ => {
                running().1.push(one);
                return Err("KS_ARGUMENT");
            }
        }
        let Some(status) = ended(&mut one, deadline)? else {
            // It runs on, to be waited for again or killed.
            running().1.push(one);
            return Err("KS_TIMEOUT");
        };
        let mut texts = Vec::new();
        for (reading, held) in one.streams.drain(..) {
            // What it left running can hold a stream open.
            let until = Instant::now() + Duration::from_secs(1);
            while !reading.is_finished() && Instant::now() < until {
                thread::sleep(Duration::from_millis(2));
            }
            let bytes = held.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if bytes.len() > MAX_BYTES {
                return Err(LIMIT);
            }
            let text = String::from_utf8(bytes).map_err(|_| "KS_UTF8")?;
            texts.push(Val::Str(text.into()));
        }
        // A signal leaves no code.
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(&status).map(|n| 128 + n);
        #[cfg(not(unix))]
        let signal = None;
        let code = status.code().or(signal).unwrap_or(-1);
        let mut texts = texts.into_iter();
        Ok(Val::Map(Shared::new(crate::values::Entries::from([
            ("code".into(), Val::Int(code.into())),
            ("output".into(), texts.next().unwrap_or(Val::Str("".into()))),
            ("errors".into(), texts.next().unwrap_or(Val::Str("".into()))),
        ]))))
    }

    /// Ends every program that still runs.
    pub(crate) fn end_all() {
        let all = std::mem::take(&mut running().1);
        for mut one in all {
            one.input = None;
            if one.guarded {
                let _ = ended(&mut one, Instant::now() + Duration::from_secs(5));
            }
            let _ = one.child.kill();
            let _ = one.child.wait();
        }
    }
}

// The executable and its containing directories must stay trusted and
// stationary, as with a read grant. No shell, and PATH is searched only for
// `--exec`, once, by `named`.
pub fn grant(value: &str) -> Checked<PathBuf> {
    let path = Path::new(value);
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(DENIED);
    }
    let name = path.file_name().and_then(|s| s.to_str()).ok_or(DENIED)?;
    // Path::file_name strips trailing separators and "." components.
    if value.ends_with(['/', '\\']) || !value.ends_with(name) {
        return Err(DENIED);
    }
    let parent = path.parent().and_then(Path::to_str).ok_or(DENIED)?;
    let executable = root(parent)?.join(name);
    #[cfg(windows)]
    if name.contains(':')
        || !executable
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        // In particular, Windows dispatches .cmd and .bat through cmd.exe.
        return Err(DENIED);
    }
    let meta = metadata(&executable).map_err(|_| DENIED)?;
    if !meta.is_file() {
        return Err(DENIED);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return Err(DENIED);
        }
    }
    Ok(executable)
}

// A descendant can keep either pipe open after the granted process exits.
// Never join a blocked reader. Count the operation until both readers and
// any delayed reaper have actually finished, including across server requests.
struct Permit;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

impl Permit {
    fn acquire() -> Checked<Arc<Self>> {
        // Written out, not `fetch_update`: a built program is made with the
        // rustc its builder has, and a newer one calls that deprecated.
        let mut n = ACTIVE.load(Ordering::Relaxed);
        loop {
            if n >= 8 {
                Err(LIMIT)?;
            }
            match ACTIVE.compare_exchange_weak(n, n + 1, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => return Ok(Arc::new(Self)),
                Err(now) => n = now,
            }
        }
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Held on macOS while a program starts and while a connection is taken. It
/// cannot make a pipe or take a connection and keep it from other programs in
/// one step, so one that starts at that moment would hold it open, and whoever
/// waits for its end would wait for a stranger.
#[cfg(target_vendor = "apple")]
fn turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts a program. `spawn` returns once the program runs, so no start waits
/// for another program to end.
pub(crate) fn start(command: &mut Command) -> std::io::Result<Child> {
    #[cfg(target_vendor = "apple")]
    let _turn = turn();
    command.spawn()
}

/// `accept` of a listener that does not block: nothing waits while it has the
/// turn.
pub(crate) fn accept(
    listener: &std::net::TcpListener,
) -> std::io::Result<(std::net::TcpStream, std::net::SocketAddr)> {
    #[cfg(target_vendor = "apple")]
    let _turn = turn();
    listener.accept()
}

/// As `accept`, for a thread that waits for the next connection. It waits
/// without the turn.
pub(crate) fn accept_next(
    listener: &std::net::TcpListener,
) -> std::io::Result<(std::net::TcpStream, std::net::SocketAddr)> {
    #[cfg(target_vendor = "apple")]
    {
        use std::os::fd::AsRawFd;
        listener.set_nonblocking(true)?;
        loop {
            crate::meter::readable(listener.as_raw_fd());
            match accept(listener) {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                taken => {
                    // It has the mode of its listener.
                    let (stream, peer) = taken?;
                    stream.set_nonblocking(false)?;
                    return Ok((stream, peer));
                }
            }
        }
    }
    #[cfg(not(target_vendor = "apple"))]
    listener.accept()
}

fn read_stream(stream: impl Read) -> Checked<String> {
    let mut bytes = Vec::new();
    stream
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "KS_IO")?;
    if bytes.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    String::from_utf8(bytes).map_err(|_| "KS_UTF8")
}

fn remaining(deadline: Instant) -> Checked<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .ok_or("KS_TIMEOUT")
}

fn collect(
    child: &mut Child,
    deadline: Instant,
    permit: &Arc<Permit>,
    input: Option<Vec<u8>>,
    // Given under a guard: the input stays open until this sender is dropped,
    // as the guard reads its end as the runner being gone.
    held: Option<mpsc::Receiver<()>>,
) -> Checked<Val> {
    // Drain both streams concurrently. Waiting for one to close before
    // draining the other can deadlock a child writing more than a pipeful.
    // There are none for a program that writes to the terminal itself.
    type Stream = Box<dyn Read + Send>;
    let streams = [
        child.stdout.take().map(|stream| Box::new(stream) as Stream),
        child.stderr.take().map(|stream| Box::new(stream) as Stream),
    ];
    let (sender, receiver) = mpsc::channel();
    let mut count = 0;
    for (index, stream) in streams.into_iter().enumerate() {
        let Some(stream) = stream else { continue };
        count += 1;
        let sender = sender.clone();
        let permit = Arc::clone(permit);
        thread::Builder::new()
            .spawn(move || {
                let result = read_stream(stream);
                drop(permit);
                let _ = sender.send(result.map(|text| (index, text)));
            })
            .map_err(|_| "KS_IO")?;
    }
    // A child can fill either output pipe before reading a large input.
    // Account for all three transfers under the same process deadline.
    if let Some(input) = input {
        use std::io::Write;
        let mut stdin = child.stdin.take().ok_or("KS_IO")?;
        crate::memory::sent(input.capacity());
        let tx = sender.clone();
        let hold = Arc::clone(permit);
        thread::Builder::new()
            .spawn(move || {
                let result = match stdin.write_all(&input) {
                    // It has read as much as it wanted.
                    Err(error) if error.kind() != ErrorKind::BrokenPipe => Err("KS_IO"),
                    _ => Ok(String::new()),
                };
                let stdin = held.map(|held| (held, stdin));
                drop(hold);
                let _ = tx.send(result.map(|value| (2, value)));
                if let Some((held, stdin)) = stdin {
                    let _ = held.recv();
                    drop(stdin);
                }
            })
            .map_err(|_| "KS_IO")?;
        count += 1;
    }
    drop(sender);
    let mut output = [Val::Str("".into()), Val::Str("".into())];
    for _ in 0..count {
        let (index, text) = crate::system::receive(&receiver, deadline)?.ok_or("KS_IO")??;
        // A reading thread made it.
        crate::memory::received(text.capacity());
        if index < 2 {
            output[index] = Val::Str(text.into());
        }
    }
    // The child can also close both streams and keep running.
    let waits = Instant::now();
    let status = loop {
        remaining(deadline)?;
        if crate::system::over() {
            return Err("KS_TIMEOUT");
        }
        if let Some(status) = child.try_wait().map_err(|_| "KS_IO")? {
            break status;
        }
        let pause = if waits.elapsed() < Duration::from_secs(1) {
            1
        } else {
            20
        };
        thread::sleep(crate::system::pause(
            deadline,
            Duration::from_millis(pause),
        )?);
    };
    let [output, errors] = output;
    Ok(Val::Map(Shared::new(crate::values::Entries::from([
        ("code".into(), Val::Int(status.code().unwrap_or(-1).into())),
        ("output".into(), output),
        ("errors".into(), errors),
    ]))))
}

#[cfg(any(feature = "ide", all(test, unix)))]
pub(crate) fn invoke(
    path: &Path,
    args: &Val,
    deadline: Instant,
    input: Option<String>,
    variables: BTreeMap<&str, OsString>,
) -> Checked<Val> {
    invoke_in(
        path.parent().ok_or(DENIED)?,
        path,
        args,
        deadline,
        input,
        variables,
    )
}

#[cfg(any(feature = "ide", all(test, unix)))]
pub(crate) fn invoke_in(
    directory: &Path,
    path: &Path,
    args: &Val,
    deadline: Instant,
    input: Option<String>,
    variables: BTreeMap<&str, OsString>,
) -> Checked<Val> {
    let command = command(directory, path, args, variables)?;
    finish(command, deadline, input, false)
}

fn command(
    directory: &Path,
    path: &Path,
    args: &Val,
    variables: BTreeMap<&str, OsString>,
) -> Checked<Command> {
    let Val::List(items) = args else {
        return Err("KS_TYPE");
    };
    if items.len() > MAX_ARGS {
        return Err(LIMIT);
    }
    let mut command = Command::new(path);
    let mut budget = MAX_ARG_BYTES;
    for item in items.iter() {
        let Val::Str(text) = item else {
            return Err("KS_TYPE");
        };
        budget = budget.checked_sub(text.len()).ok_or(LIMIT)?;
        if text.contains('\0') {
            return Err("KS_ARGUMENT");
        }
        command.arg(&text[..]);
    }
    command.current_dir(directory).env_clear().envs(variables);
    Ok(command)
}

/// Starts it and waits for its end. With `show` it writes to the streams of
/// this process, and its texts are empty.
fn finish(
    #[cfg_attr(feature = "testing", allow(unused_mut))] mut command: Command,
    deadline: Instant,
    input: Option<String>,
    show: bool,
) -> Checked<Val> {
    if input.as_ref().is_some_and(|s| s.len() > MAX_BYTES) {
        return Err(LIMIT);
    }
    let permit = Permit::acquire()?;
    // After a Ctrl+C a program has what is left of the time of the stop.
    let deadline = crate::meter::tidy::ends().map_or(deadline, |end| deadline.min(end));
    remaining(deadline)?;
    let input = input.map(String::into_bytes);
    // A program ends with this process, however that is stopped. One that
    // writes to the terminal itself is left to the terminal.
    #[cfg(feature = "testing")]
    let (mut command, input, guarded) = match !show && under_guard() {
        true => {
            let (guard, framed) = crate::test_runner::calls::guarded(&command, input)?;
            (guard, Some(framed), true)
        }
        false => (command, input, false),
    };
    #[cfg(not(feature = "testing"))]
    let guarded = false;
    let (keep, held) = mpsc::channel();
    let held = guarded.then_some(held);
    let output = || {
        if show {
            Stdio::inherit()
        } else {
            Stdio::piped()
        }
    };
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(output())
        .stderr(output());
    let mut child = crate::system::starting(|| start(&mut command).map_err(|_| "KS_IO"))?;
    // A second Ctrl+C, and the end of the time of the first, kill it too. A
    // guard does that itself once this process is gone, and killing the guard
    // would leave its program running.
    let result = {
        let tie = !guarded && crate::meter::tidy::watching();
        let _tied = tie.then(|| crate::meter::orphan::started(child.id()));
        collect(&mut child, deadline, &permit, input, held)
    };
    drop(keep);
    if result.is_err() {
        // A guard ends its program once the input closes.
        if guarded {
            for _ in 0..500 {
                if !matches!(child.try_wait(), Ok(None)) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        terminate(child, permit);
    }
    result
}

pub(crate) fn terminate<T: Send + 'static>(mut child: Child, permit: T) {
    let _ = child.kill();
    if !matches!(child.try_wait(), Ok(Some(_))) {
        // Do not extend the caller's deadline waiting on kernel cleanup.
        let _ = thread::Builder::new().spawn(move || {
            let _ = child.wait();
            drop(permit);
        });
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, unix, feature = "testing"))]
#[test]
fn a_started_program_is_waited_for_stopped_and_ended_with_the_run() {
    let shell = |script: &str| {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    };
    let id = |started: Checked<Val>| match started {
        Ok(Val::Map(map)) => match map.get("id") {
            Some(Val::Int(id)) => *id,
            _ => panic!("no id"),
        },
        _ => panic!("not started"),
    };
    let soon = |time| Instant::now() + time;
    let field = |done: Checked<Val>, name: &str| match done {
        Ok(Val::Map(map)) => map.get(name).unwrap().text(),
        other => panic!("{:?}", other.err()),
    };
    let quick = id(background::start(
        shell("read x; echo $x; exit 3"),
        Some("hi\n".into()),
    ));
    let done = background::end(quick, "wait", soon(Duration::from_secs(10)));
    assert_eq!(field(done, "code"), "3");
    let long = id(background::start(shell("echo up; exec sleep 30"), None));
    let still = background::end(long, "wait", soon(Duration::from_millis(200)));
    assert!(matches!(still, Err("KS_TIMEOUT")));
    let stopped = background::end(long, "stop", soon(Duration::from_secs(10)));
    assert_eq!(field(stopped, "output"), "up\n");
    let gone = background::end(long, "kill", soon(Duration::from_secs(1)));
    assert!(matches!(gone, Err("KS_ARGUMENT")));
    let file = std::env::temp_dir().join(format!("ks-started-{}", std::process::id()));
    let script = format!("echo $$ > '{}'; exec sleep 30", file.display());
    id(background::start(shell(&script), None));
    let mut pid = String::new();
    while pid.trim().is_empty() {
        pid = std::fs::read_to_string(&file).unwrap_or_default();
        thread::sleep(Duration::from_millis(5));
    }
    end_all();
    let _ = std::fs::remove_file(&file);
    let alive = Command::new("/bin/kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(!alive.success());
}
