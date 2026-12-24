// Shared by the VM and standalone programs using the reviewed process adapter.
use crate::{
    gc::Shared,
    system::{metadata, root},
    values::{MAX_BYTES, Val},
};
use std::{
    collections::BTreeMap,
    io::Read,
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
    let streams: [Box<dyn Read + Send>; 2] = [
        Box::new(child.stdout.take().ok_or("KS_IO")?),
        Box::new(child.stderr.take().ok_or("KS_IO")?),
    ];
    let (sender, receiver) = mpsc::channel();
    for (index, stream) in streams.into_iter().enumerate() {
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
    let count = if let Some(input) = input {
        use std::io::Write;
        let mut stdin = child.stdin.take().ok_or("KS_IO")?;
        crate::memory::sent(input.capacity());
        let tx = sender.clone();
        let hold = Arc::clone(permit);
        thread::Builder::new()
            .spawn(move || {
                let result = stdin
                    .write_all(input.as_bytes())
                    .map(|_| String::new())
                    .map_err(|_| "KS_IO");
                drop(stdin);
                drop(hold);
                let _ = tx.send(result.map(|value| (2, value)));
            })
            .map_err(|_| "KS_IO")?;
        3
    } else {
        2
    };
    drop(sender);
    let mut output = [Val::Null, Val::Null];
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
    let status = loop {
        let budget = remaining(deadline)?;
        if let Some(status) = child.try_wait().map_err(|_| "KS_IO")? {
            break status;
        }
        thread::sleep(budget.min(Duration::from_millis(1)));
    };
    let [output, errors] = output;
    Ok(Val::Map(Shared::new(BTreeMap::from([
        ("code".into(), Val::Int(status.code().unwrap_or(-1).into())),
        ("output".into(), output),
        ("errors".into(), errors),
    ]))))
}

pub fn run(path: &Path, args: &Val, deadline: Instant) -> Checked<Val> {
    invoke(path, args, deadline, None, BTreeMap::new())
}

pub(crate) fn invoke(
    path: &Path,
    args: &Val,
    deadline: Instant,
    input: Option<String>,
    variables: BTreeMap<&str, std::ffi::OsString>,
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
    variables: BTreeMap<&str, std::ffi::OsString>,
) -> Checked<Val> {
    if input.as_ref().is_some_and(|s| s.len() > MAX_BYTES) {
        return Err(LIMIT);
    }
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
    let permit = Permit::acquire()?;
    remaining(deadline)?;
    command
        .current_dir(directory)
        .env_clear()
        .envs(variables)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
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
