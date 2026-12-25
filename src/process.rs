// Shared by the VM and standalone programs using the reviewed process adapter.
use crate::{
    gc::Shared,
    system::{metadata, regular, resolve, root},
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

/// How many programs one run can be granted.
pub const MAX_PROGRAMS: usize = 8;
const MAX_VARIABLES: usize = 64;
/// Names and values of all variables together.
const MAX_VARIABLE_BYTES: usize = 16 * 1024;

/// The programs of `--exec`, each with the name a script calls it by.
pub type Programs = Vec<(String, PathBuf)>;

/// `--exec NAME=/absolute/file`, or a file that gives its own name.
pub fn named(value: &str) -> Checked<(String, PathBuf)> {
    let own = |path: PathBuf| {
        let name = path.file_name().and_then(|name| name.to_str());
        let name = named_by(name.ok_or(DENIED)?, std::env::consts::EXE_SUFFIX);
        Ok((name.to_owned(), path))
    };
    if Path::new(value).is_absolute() {
        return own(grant(value)?);
    }
    let (name, path) = value.split_once('=').ok_or(DENIED)?;
    let plain = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.');
    if name.is_empty() || !name.bytes().all(plain) {
        return Err(DENIED);
    }
    Ok((name.to_owned(), grant(path)?))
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
    let path = chosen(programs, text("program")?)?;
    let folder = match text("folder")? {
        None => path.parent().ok_or(DENIED)?.to_path_buf(),
        Some(name) => {
            let folder = match name {
                "" => root.clone().ok_or(DENIED)?,
                _ => resolve(root, name, deadline)?,
            };
            let meta = metadata(&folder)?;
            if !meta.is_dir() {
                return Err(if regular(&meta) {
                    "KS_FILE_MISSING"
                } else {
                    DENIED
                });
            }
            folder
        }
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
    finish(command, deadline, input, show)
}

// The executable and its containing directories must stay trusted and
// stationary, as with a read grant. Never search PATH or invoke a shell.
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
        ACTIVE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 8).then_some(n + 1)
            })
            .map_err(|_| LIMIT)?;
        Ok(Arc::new(Self))
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Starts a program. macOS cannot make a pipe and keep it from other programs
/// in one step, so one that starts at that moment would hold the pipe open and
/// the first caller would wait for a stranger. There the starts take turns.
/// `spawn` returns once the program runs, so none waits for another to end.
pub(crate) fn start(command: &mut Command) -> std::io::Result<Child> {
    #[cfg(target_vendor = "apple")]
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[cfg(target_vendor = "apple")]
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    command.spawn()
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
    input: Option<String>,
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
                let result = match stdin.write_all(input.as_bytes()) {
                    // It has read as much as it wanted.
                    Err(error) if error.kind() != ErrorKind::BrokenPipe => Err("KS_IO"),
                    _ => Ok(String::new()),
                };
                drop(stdin);
                drop(hold);
                let _ = tx.send(result.map(|value| (2, value)));
            })
            .map_err(|_| "KS_IO")?;
        count += 1;
    }
    drop(sender);
    let mut output = [Val::Str("".into()), Val::Str("".into())];
    for _ in 0..count {
        let (index, text) = receiver
            .recv_timeout(remaining(deadline)?)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => "KS_TIMEOUT",
                mpsc::RecvTimeoutError::Disconnected => "KS_IO",
            })??;
        // A reading thread made it.
        crate::memory::received(text.capacity());
        if index < 2 {
            output[index] = Val::Str(text.into());
        }
    }
    // The child can also close both streams and keep running.
    let waits = Instant::now();
    let status = loop {
        let budget = remaining(deadline)?;
        if let Some(status) = child.try_wait().map_err(|_| "KS_IO")? {
            break status;
        }
        let pause = if waits.elapsed() < Duration::from_secs(1) {
            1
        } else {
            20
        };
        thread::sleep(budget.min(Duration::from_millis(pause)));
    };
    let [output, errors] = output;
    Ok(Val::Map(Shared::new(BTreeMap::from([
        ("code".into(), Val::Int(status.code().unwrap_or(-1).into())),
        ("output".into(), output),
        ("errors".into(), errors),
    ]))))
}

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
    mut command: Command,
    deadline: Instant,
    input: Option<String>,
    show: bool,
) -> Checked<Val> {
    if input.as_ref().is_some_and(|s| s.len() > MAX_BYTES) {
        return Err(LIMIT);
    }
    let permit = Permit::acquire()?;
    remaining(deadline)?;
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
    let mut child = start(&mut command).map_err(|_| "KS_IO")?;
    let result = collect(&mut child, deadline, &permit, input);
    if result.is_err() {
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
