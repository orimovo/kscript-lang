// Shared value and effect checks for both execution backends.
use crate::gc::Shared;
use crate::values::{JOIN_BYTES, MAX_BYTES, Text, TextOutput, Val, copy_fragment};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The stack of each thread that runs a program. A compiled function takes as
/// much of it as it has values, so counting calls alone does not bound it.
#[allow(dead_code)]
pub const STACK: usize = 16 * 1024 * 1024;

/// Where the stack is now.
#[allow(dead_code)]
#[inline(always)]
pub fn stack() -> usize {
    let here = 0_u8;
    std::ptr::from_ref(std::hint::black_box(&here)).addr()
}

pub const LIMIT: &str = "KS_RESOURCE_LIMIT";
/// The count for work that nobody waits for: tests, benchmarks, requests, jobs,
/// command plans, the compiler and the editor.
pub const STEPS: usize = 50_000_000;
/// No limit, with room for one more step and for a cost added to it.
const ENDLESS: usize = usize::MAX / 2;
/// Method operands already occupy a contiguous suffix of the value stack.
/// Draining drops exactly that suffix even when the method returns an error.
pub fn method(stack: &mut Vec<Val>, name: &str, count: usize) -> Result<Val, String> {
    let start = stack
        .len()
        .checked_sub(count)
        .and_then(|n| n.checked_sub(1))
        .ok_or("KS_STACK")?;
    let mut operands = stack.drain(start..);
    let receiver = operands.next().ok_or("KS_STACK")?;
    crate::domain::call(receiver, name, operands.as_slice())
}

/// `xs = xs->push(x)` replaces the variable the receiver came from. Let that
/// variable go first when it holds the same object, so the method can change
/// the object in place. Only for a method whose failure no program can catch:
/// a handler would find the variable empty.
pub fn release(stack: &[Val], count: usize, name: &str, local: &mut Val) {
    if crate::values::certain(stack, count, name)
        && stack[stack.len() - count - 1].same_object(local)
    {
        *local = Val::Null;
    }
}

/// The first value that a method is about to add and that the type of what it
/// changes refuses, as the failure that a handler takes. The value is
/// still whole here. The check of the result, which follows the method, ends
/// the program, as it may then be the only holder of it.
pub fn refused_addition(
    stack: &[Val],
    count: usize,
    name: &str,
    ty: &str,
    rules: &[crate::refinement::Rule],
) -> Result<Option<Val>, String> {
    let Some(last) = stack.last() else {
        return Ok(None);
    };
    let (rule, listed) = match crate::refinement::rule_id(ty.trim_end_matches('?')) {
        Some(id) => (rules.get(id), None),
        // A list of a built-in type has no rule of its own: `int[]`.
        None => (None, ty.trim_end_matches('?').strip_suffix("[]")),
    };
    let listed = rule.map_or(listed, |rule| rule.fields.get("#item").map(|item| &**item));
    let list = rule.is_none_or(|rule| matches!(rule.base, "list" | "set"));
    // What the field or the item under `key` has to be.
    let kind = |key: &str| listed.or_else(|| rule?.fields.get(key).map(|kind| &**kind));
    let mut added: Vec<(Option<&str>, &Val)> = Vec::new();
    match (list, name, count) {
        (true, "push" | "prepend", 1) | (true, "insert" | "replaceAt", 2) => {
            added.push((listed, last));
        }
        (false, "set", 2) => {
            let key = stack.len().checked_sub(2).map(|at| &stack[at]);
            let key = match key {
                Some(Val::Str(key)) => &**key,
                _ => "",
            };
            added.push((kind(key), last));
        }
        (false, "merge", 1) => {
            if let Val::Map(map) = last {
                added.extend(map.iter().map(|(key, value)| (kind(key), value)));
            }
        }
        _ => {}
    }
    for (kind, value) in added {
        if let Some(kind) = kind
            && let Err(failure) = boundary(value.clone(), &["$", kind].concat(), rules)?
        {
            return Ok(Some(failure));
        }
    }
    Ok(None)
}

pub fn boolean(v: &Val) -> Result<bool, String> {
    match v {
        Val::Bool(b) => Ok(*b),
        _ => Err("KS_EXPECT_BOOL".into()),
    }
}
pub fn local_field(value: &Val, key: &str, optional: bool, depth: usize) -> Result<Val, String> {
    // The unfused Load would have pushed the receiver before Field.
    if depth >= 65_536 {
        return Err(LIMIT.into());
    }
    if optional && matches!(value, Val::Null) {
        return Ok(Val::Null);
    }
    value.field(key)
}
/// An optional interface field is absent from a checked value, never
/// inserted, so the boundary keeps the input map unchanged.
pub fn optional_field(value: Val, key: &str) -> Result<Val, String> {
    match &value {
        // A null receiver arrives only through `?.`; the compiler refuses `.`.
        Val::Null => Ok(Val::Null),
        Val::Map(items) if !items.contains_key(key) => Ok(Val::Null),
        _ => value.field(key),
    }
}

/// What happens to the text a program prints.
#[derive(Clone, Copy, PartialEq)]
pub enum Printing {
    /// Whoever runs the program takes it. More than `MAX_BYTES` is an error.
    Held,
    /// It goes to standard output while the program runs.
    Live,
    /// The last `MAX_BYTES` are kept, for a result that is one document.
    #[allow(dead_code)]
    Last,
}

static PRINTING: Mutex<Printing> = Mutex::new(Printing::Held);

/// Decides for every run of this process, before the first.
pub fn printing(how: Printing) {
    *PRINTING.lock().unwrap_or_else(PoisonError::into_inner) = how;
}

/// Whether each execution has a budget although a person started it.
static BOUNDED: AtomicBool = AtomicBool::new(false);

/// Until this is dropped.
pub struct Bounded(bool);

impl Drop for Bounded {
    fn drop(&mut self) {
        BOUNDED.store(self.0, Ordering::Relaxed);
    }
}

static TASKED: AtomicBool = AtomicBool::new(false);
static FOLLOWS: AtomicBool = AtomicBool::new(false);
/// What `kscript schedule` sets for each round that it starts: `again` for one
/// that follows another of the same `once`.
pub const ROUND: &str = "KSCRIPT_SCHEDULE_ROUND";

/// Notes that the rounds from here on follow one in this process.
#[allow(dead_code)]
pub fn follow() {
    FOLLOWS.store(true, Ordering::Relaxed);
}

/// Whether this round follows another of the same `once`.
#[allow(dead_code)]
pub fn follows() -> bool {
    FOLLOWS.load(Ordering::Relaxed) || std::env::var_os(ROUND).is_some_and(|round| round == "again")
}

/// Notes that a scheduler's library ran a task, or forgets it, and says whether
/// one had run.
#[allow(dead_code)]
pub fn tasked(ran: bool) -> bool {
    TASKED.swap(ran, Ordering::Relaxed)
}

/// The job that a worker stopped because its time was over, as its library
/// named it, until the worker takes it to settle that attempt.
static EXPIRED: Mutex<String> = Mutex::new(String::new());

#[allow(dead_code)]
pub fn expire(task: &str) {
    task.clone_into(&mut EXPIRED.lock().unwrap_or_else(PoisonError::into_inner));
}

#[allow(dead_code)]
pub fn expired() -> Option<String> {
    let task = std::mem::take(&mut *EXPIRED.lock().unwrap_or_else(PoisonError::into_inner));
    (!task.is_empty()).then_some(task)
}

/// Gives each execution from here on a step budget: a job, a line of the shell
/// or one event of a window. Nobody can stop one of them and keep the others.
#[allow(dead_code)]
pub fn bounded() -> Bounded {
    Bounded(BOUNDED.swap(true, Ordering::Relaxed))
}

/// The steps of one execution. A program that a person started has no limit:
/// that person can stop it.
#[allow(dead_code)]
pub fn steps() -> usize {
    if BOUNDED.load(Ordering::Relaxed) {
        return STEPS;
    }
    match *PRINTING.lock().unwrap_or_else(PoisonError::into_inner) {
        Printing::Held => STEPS,
        _ => ENDLESS,
    }
}

/// Whether what a program prints goes out while it runs.
#[allow(dead_code)]
pub fn live() -> bool {
    *PRINTING.lock().unwrap_or_else(PoisonError::into_inner) == Printing::Live
}

/// Whether another program may write to the streams of this one, and that it
/// does. Not where they carry something else, such as a result as JSON, what
/// a debugger speaks, the calls to the window that opened an app, or what a
/// service prints without waiting for its reader.
#[allow(dead_code)]
pub fn lend() -> bool {
    #[cfg(feature = "debug")]
    if LISTENER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some()
    {
        return false;
    }
    #[cfg(feature = "own")]
    if crate::own::parent() {
        return false;
    }
    let own = live() && !LOG.lock().on;
    if own {
        PRINTED.store(true, Ordering::Relaxed);
    }
    own
}

/// How much is written at once, and for how long a line can wait for others.
const PIECE: usize = 8 * 1024;
const PAUSE: Duration = Duration::from_millis(50);

/// What a service printed and nobody took yet, and how long it waits for room.
const LOGGED: usize = 256 * 1024;
const STALLED: Duration = Duration::from_secs(1);

/// What a service writes to one stream. A thread does it, so a reader that is
/// gone, slow or stands still costs output and never a request.
struct Log {
    state: Mutex<Logged>,
    moved: Condvar,
    errors: bool,
}

struct Logged {
    on: bool,
    /// Its thread begins with the first text: many services print none.
    begun: bool,
    text: String,
    writing: bool,
    /// Nobody reads: what comes is dropped until all before it is written.
    stalled: bool,
    /// How long requests waited, up to when. Only what the reader takes makes
    /// up for it, so a slow one does not hold up each of them.
    waited: Duration,
    counted: Option<Instant>,
}

thread_local! {
    /// When the request that this thread answers has to end.
    static UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The request that this thread answers from here on waits no longer than this
/// for whoever reads its output.
#[allow(dead_code)]
pub fn until(end: Instant) {
    UNTIL.set(Some(end));
}

static LOG: Log = Log::new(false);
static ERRORS: Log = Log::new(true);

impl Log {
    const fn new(errors: bool) -> Self {
        Log {
            state: Mutex::new(Logged {
                on: false,
                begun: false,
                text: String::new(),
                writing: false,
                stalled: false,
                waited: Duration::ZERO,
                counted: None,
            }),
            moved: Condvar::new(),
            errors,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Logged> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when this process is no service.
    fn take(&'static self, text: &str) -> bool {
        let mut state = self.lock();
        if !state.on {
            return false;
        }
        if !state.begun {
            let writer = std::thread::Builder::new().name("kscript-output".into());
            state.begun = writer.spawn(|| self.write()).is_ok();
            // Without one it is dropped, and the next text tries again.
            if !state.begun {
                return true;
            }
        }
        // More than fits goes in parts, with room for the end of a cut line.
        let mut rest = text;
        while !rest.is_empty() {
            let (part, more) = rest.split_at(rest.floor_char_boundary(LOGGED - 1));
            state = self.room(state, part.len());
            if state.stalled {
                if rest.len() < text.len() {
                    state.add("\n");
                }
                break;
            }
            state.add(part);
            self.moved.notify_all();
            rest = more;
        }
        true
    }

    /// Waits until `size` more fit, or the reader has had its time.
    fn room<'a>(&self, state: MutexGuard<'a, Logged>, size: usize) -> MutexGuard<'a, Logged> {
        let full = |s: &mut Logged| !s.stalled && s.text.len() + size >= LOGGED;
        let from = Instant::now();
        let left = STALLED.saturating_sub(state.waited);
        let left = UNTIL.get().map_or(left, |until| {
            left.min(until.saturating_duration_since(from))
        });
        let (mut state, late) = self
            .moved
            .wait_timeout_while(state, left, full)
            .unwrap_or_else(PoisonError::into_inner);
        // Those that wait together count once.
        let now = Instant::now();
        let from = state.counted.map_or(from, |counted| counted.max(from));
        state.waited += now.saturating_duration_since(from);
        state.counted = Some(now);
        state.stalled |= late.timed_out();
        state
    }

    fn write(&self) {
        let mut state = self.lock();
        loop {
            state.writing = false;
            if state.text.is_empty() {
                state.stalled = false;
                self.moved.notify_all();
            }
            state = self
                .moved
                .wait_while(state, |s| s.text.is_empty())
                .unwrap_or_else(PoisonError::into_inner);
            let text = std::mem::take(&mut state.text);
            state.writing = true;
            self.moved.notify_all();
            drop(state);
            let _ = if self.errors {
                std::io::stderr().lock().write_all(text.as_bytes())
            } else {
                show(&text)
            };
            state = self.lock();
            // A reader of 4 MiB a second or more is never too slow.
            let earned = STALLED / (16 * LOGGED) as u32 * text.len() as u32;
            state.waited = state.waited.saturating_sub(earned);
        }
    }
}

impl Logged {
    /// The writer frees this, so it is not the memory of whoever prints.
    fn add(&mut self, text: &str) {
        crate::memory::aside(|| self.text.push_str(text));
    }
}

/// From here on this process is a service.
#[allow(dead_code)]
pub fn serving() {
    LOG.lock().on = true;
    ERRORS.lock().on = true;
}

/// Whether this process is a service, which nobody reads the output of.
pub fn logged() -> bool {
    LOG.lock().on
}

/// Waits a moment for what a service printed, before the process ends.
#[allow(dead_code)]
pub fn served() {
    for log in [&LOG, &ERRORS] {
        let left = |s: &mut Logged| !s.stalled && (s.writing || !s.text.is_empty());
        let _ = log.moved.wait_timeout_while(log.lock(), STALLED, left);
    }
}

/// Whether the output of this service is stuck, so that nothing more goes out
/// and a write would wait.
#[allow(dead_code)]
pub fn stuck() -> bool {
    let state = LOG.lock();
    state.on && (state.stalled || state.writing)
}

/// Whether a program of this process has printed something. What went wrong is
/// then no part of its output.
#[allow(dead_code)]
pub fn printed() -> bool {
    PRINTED.load(Ordering::Relaxed)
}

static PRINTED: AtomicBool = AtomicBool::new(false);

/// Writes what the program says where a person reads it.
fn show(text: &str) -> std::io::Result<()> {
    #[cfg(feature = "own")]
    if crate::own::parent() {
        return std::io::stderr().lock().write_all(text.as_bytes());
    }
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes()).and_then(|()| out.flush())
}

/// Takes a kind of output and its text.
#[cfg(feature = "debug")]
pub type Listener = Box<dyn Fn(&'static str, &str) + Send>;
#[cfg(feature = "debug")]
static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

/// A debugger speaks its protocol on the standard streams, so all that a
/// program and its host print goes to the debugger instead.
#[cfg(feature = "debug")]
pub fn listen(listener: Listener) {
    *LISTENER.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener);
}

#[cfg(feature = "debug")]
pub fn told(kind: &'static str, text: &str) -> bool {
    let listener = LISTENER.lock().unwrap_or_else(PoisonError::into_inner);
    listener.as_ref().inspect(|to| to(kind, text)).is_some()
}

/// Says what to send in when KScript itself fails. What the fault said is left
/// out, since it can hold a value of the program.
pub fn watch_crashes() {
    std::panic::set_hook(Box::new(|info| {
        // Output that cannot be written is no fault of KScript.
        let said = info.payload().downcast_ref::<String>();
        if let Some(said) = said.filter(|said| said.starts_with("failed printing to std")) {
            // Whoever read it has gone, as `head` does: nothing is told. The
            // numbers are those of a broken pipe, on Unix and on Windows.
            let gone: &[&str] = match cfg!(windows) {
                true => &["(os error 109)", "(os error 232)"],
                false => &["(os error 32)"],
            };
            if !gone.iter().any(|end| said.ends_with(end)) {
                let _ = writeln!(std::io::stderr(), "error[KS_IO]: {said}");
            }
            try_remove_scratch();
            std::process::exit(3);
        }
        let at = info.location();
        let at = at.map_or_else(String::new, |at| format!("{}:{}", at.file(), at.line()));
        let kept = keep_crash(&std::env::temp_dir(), &at);
        let kept = kept.map_or_else(String::new, |file| format!("\n  report: {file}"));
        // Straight to standard error: `report` takes locks that whoever failed
        // may hold.
        let _ = writeln!(
            std::io::stderr(),
            "error[KS_CRASH]: KScript itself failed at {at}. This is not a mistake in your program.{kept}"
        );
    }));
}

/// Writes the report into a new file of its owner alone, and gives its path.
fn keep_crash(folder: &std::path::Path, at: &str) -> Option<String> {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let name = format!(
        "kscript-crash-{}-{}.txt",
        std::process::id(),
        since.map_or(0, |since| since.as_nanos())
    );
    let path = folder.join(name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let text = format!(
        "KS_CRASH\nKScript {} on {} {}\nfailed at {at}\n",
        option_env!("CARGO_PKG_VERSION").unwrap_or("of a built program"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    std::io::Write::write_all(&mut options.open(&path).ok()?, text.as_bytes()).ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// Folders of the run's own, which go when it ends.
static SCRATCH: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Has `folder` removed when the run ends.
#[allow(dead_code)]
pub fn scratch(folder: std::path::PathBuf) {
    if let Ok(mut folders) = SCRATCH.lock() {
        folders.push(folder);
    }
}

/// Removes `folder` before the run ends.
#[allow(dead_code)]
pub fn unscratch(folder: &std::path::Path) {
    if let Ok(mut folders) = SCRATCH.lock() {
        folders.retain(|held| held != folder);
    }
    let _ = std::fs::remove_dir_all(folder);
}

/// What the host has to do as a run ends, such as send what waits.
pub static AT_END: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Called as a run ends, before anything of it is taken away.
pub fn at_end() {
    if let Some(end) = AT_END.get() {
        end();
    }
}

/// Ends the folders of the run. Called where a command or a built program ends;
/// one that a signal stops leaves them for the system's own cleaning.
pub fn remove_scratch() {
    let folders = SCRATCH.lock().map(|mut held| std::mem::take(&mut *held));
    remove_all(folders.unwrap_or_default());
}

/// As `remove_scratch`, from where a lock may be held already.
fn try_remove_scratch() {
    let folders = SCRATCH
        .try_lock()
        .map(|mut held| std::mem::take(&mut *held));
    remove_all(folders.unwrap_or_default());
}

fn remove_all(folders: Vec<std::path::PathBuf>) {
    for folder in folders {
        // It follows no link out of the folder.
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// A line for whoever runs the service. Nobody has to read it.
#[allow(dead_code)]
pub fn report(line: std::fmt::Arguments) {
    let line = format!("{line}\n");
    #[cfg(feature = "debug")]
    if told("stderr", &line) {
        return;
    }
    if !ERRORS.take(&line) {
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
}

/// The last line of a program that stops. A service does not wait for ever for
/// whoever reads its log.
#[allow(dead_code)]
pub fn last(line: std::fmt::Arguments) {
    report(line);
    served();
}

/// Ends a program that cannot start with the options it got. Of one that can be
/// a service only its words say whether it is.
#[allow(dead_code)]
pub fn refuse(serves: bool, status: i32, line: std::fmt::Arguments) -> ! {
    if serves && std::env::args_os().any(|word| word == "--serve") {
        serving();
    }
    last(line);
    remove_scratch();
    std::process::exit(status)
}

pub struct Output {
    pub text: String,
    how: Printing,
    /// When it was last written. The first line does not wait for others: a
    /// long piece of work may follow it.
    at: Option<Instant>,
    /// The bytes that are no longer in `text`.
    omitted: usize,
}

impl Output {
    pub fn held() -> Self {
        Output {
            text: String::new(),
            how: Printing::Held,
            at: None,
            omitted: 0,
        }
    }

    /// As this process prints. Not for work done ahead, which may be undone.
    pub fn new() -> Self {
        Output {
            how: *PRINTING.lock().unwrap_or_else(PoisonError::into_inner),
            ..Output::held()
        }
    }

    /// As a person reads it, line by line, also when the process holds it.
    #[cfg(feature = "debug")]
    pub fn live() -> Self {
        Output {
            how: Printing::Live,
            ..Output::held()
        }
    }

    pub fn echo(&mut self, v: Val) -> Result<(), String> {
        let text = v.masked_text()?;
        if self.how == Printing::Held && self.text.len() + text.len() + 1 > MAX_BYTES {
            return Err(LIMIT.into());
        }
        self.text.push_str(&text);
        self.text.push('\n');
        match self.how {
            Printing::Live
                if self.text.len() >= PIECE || self.at.is_none_or(|at| at.elapsed() >= PAUSE) =>
            {
                self.send()
            }
            // Not for each line, which would move all of it every time.
            Printing::Last if self.text.len() > 2 * MAX_BYTES => {
                self.cut();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Asked now and then: a line does not wait for the work after it.
    pub fn late(&mut self) -> Result<(), String> {
        match self.at {
            Some(at) if !self.text.is_empty() && at.elapsed() >= PAUSE => self.send(),
            _ => Ok(()),
        }
    }

    /// Writes what waits, before the program itself waits or ends.
    pub fn send(&mut self) -> Result<(), String> {
        if self.how != Printing::Live || self.text.is_empty() {
            return Ok(());
        }
        PRINTED.store(true, Ordering::Relaxed);
        let taken = LOG.take(&self.text);
        #[cfg(feature = "debug")]
        let taken = taken || told("stdout", &self.text);
        let sent = if taken { Ok(()) } else { show(&self.text) };
        self.text.clear();
        self.at = Some(Instant::now());
        sent.map_err(|_| "KS_IO".into())
    }

    /// Keeps the last `MAX_BYTES`, from the start of a line if there is one.
    fn cut(&mut self) {
        let from = self.text.len().saturating_sub(MAX_BYTES);
        if from > 0 {
            let from = self.text.ceil_char_boundary(from);
            // It can be the start of a line already.
            let rest = &self.text.as_bytes()[from - 1..self.text.len() - 1];
            let line = rest.iter().position(|byte| *byte == b'\n');
            let from = line.map_or(from, |at| from + at);
            self.text.drain(..from);
            self.omitted += from;
        }
    }

    /// The text to hand over and how much of it is missing.
    pub fn end(mut self) -> (String, usize) {
        if self.how == Printing::Last {
            self.cut();
        }
        (self.text, self.omitted)
    }
}
pub fn list(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let v = Val::List(Shared::new(stack.split_off(stack.len() - n)));
    v.check_text_limits()?;
    Ok(v)
}
pub fn map(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let mut items = crate::values::Entries::new();
    let at = stack.len().checked_sub(n * 2).ok_or("KS_STACK")?;
    // Each key stands before its value, in the order written.
    let mut written = stack.drain(at..);
    while let (Some(key), Some(value)) = (written.next(), written.next()) {
        let Val::Str(key) = key else {
            return Err("KS_KEY".into());
        };
        items.insert(key.to_string(), value);
    }
    drop(written);
    let v = Val::Map(Shared::new(items));
    v.check_text_limits()?;
    Ok(v)
}
pub fn map_as(stack: &mut Vec<Val>, n: usize, shape: u32) -> Result<Val, String> {
    Ok(match map(stack, n)? {
        Val::Map(items) => Val::Map(items.with_shape(shape)),
        other => other,
    })
}
// Render short joins into a stack buffer. Spill once on larger output.
// No fragment is split across buffers or UTF-8 code points.
struct JoinBuffer {
    bytes: [u8; JOIN_BYTES],
    len: usize,
    spill: String,
}

impl JoinBuffer {
    // A signed 64-bit decimal, including the sign, fits in 20 bytes.
    // Keep the spill path on the ordinary bounded formatter.
    fn push_integer(&mut self, n: i64) -> bool {
        let mut digits = [0; 20];
        let mut start = digits.len();
        let mut value = n.unsigned_abs();
        loop {
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        if n < 0 {
            start -= 1;
            digits[start] = b'-';
        }
        self.push_short(&digits[start..])
    }

    fn push_short(&mut self, s: &[u8]) -> bool {
        let end = self.len + s.len();
        if end > self.bytes.len() || !self.spill.is_empty() {
            return false;
        }
        copy_fragment(&mut self.bytes[self.len..end], s);
        self.len = end;
        true
    }

    fn text(&self) -> &str {
        if self.spill.is_empty() {
            std::str::from_utf8(&self.bytes[..self.len]).expect("whole UTF-8 fragments")
        } else {
            &self.spill
        }
    }
}

impl TextOutput for JoinBuffer {
    fn push_checked(&mut self, s: &str) -> Result<(), &'static str> {
        if !self.spill.is_empty() {
            return self.spill.push_checked(s);
        }
        if self.push_short(s.as_bytes()) {
            return Ok(());
        }
        self.spill = self.text().to_owned();
        self.spill.push_checked(s)
    }
}

pub fn join(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let start = stack.len().checked_sub(n).ok_or("KS_STACK")?;
    let operands = stack.drain(start..);
    let mut result = JoinBuffer {
        bytes: [0; JOIN_BYTES],
        len: 0,
        spill: String::new(),
    };
    for v in operands.as_slice() {
        let appended = match v {
            Val::Str(s) | Val::Handle(s) | Val::Email(s) | Val::Path(s) | Val::Uuid(s) => {
                result.push_short(s.as_bytes())
            }
            Val::Int(n) => result.push_integer(*n),
            _ => false,
        };
        if !appended {
            v.append_text(&mut result, LIMIT)?;
        }
    }
    Ok(Val::Str(Text::joined(result.text())))
}
/// A checked conversion to a declared type. `hidden T` checks `T` and covers
/// the result, so only this spelling converts a hidden value.
pub fn cast(value: Val, ty: &str, rules: &[crate::refinement::Rule]) -> Result<Val, String> {
    cast_in(value, ty, rules, false)
}
/// `cast` of what a picked method gave. A failure says which method ran.
pub fn cast_own(
    value: Val,
    ty: &str,
    rules: &[crate::refinement::Rule],
    words: &str,
) -> Result<Val, String> {
    cast(value, ty, rules).inspect_err(|code| crate::problems::picked(code, words))
}
// `decode` reads a tagged enum's wire shape wherever the type nests one.
/// A limit or a deadline ends the run. It says nothing about the value.
pub fn stops(code: &str) -> bool {
    code.ends_with("LIMIT") || code == "KS_TIMEOUT"
}
pub fn cast_in(
    value: Val,
    ty: &str,
    rules: &[crate::refinement::Rule],
    decode: bool,
) -> Result<Val, String> {
    if value == Val::Null && ty.ends_with('?') {
        return Ok(value);
    }
    if let Some(inner) = ty.strip_prefix("hidden ") {
        return cast_in(value.reveal(), inner, rules, decode).map(Val::hide);
    }
    let plain = ty.trim_end_matches('?');
    let item = plain.strip_suffix("[]");
    match (crate::refinement::rule_id(ty), item) {
        (Some(id), _) if decode => rules[id].decode(value, ty.ends_with('?'), rules),
        (Some(id), _) => rules[id].check(value, ty.ends_with('?'), false, rules),
        // A `hidden` list of a declared type names its items here.
        (_, Some(item)) if crate::refinement::rule_id(item).is_some() => {
            crate::refinement::Rule::list(item, value, rules, 0, decode)
        }
        _ if crate::refinement::rule_id(crate::refinement::innermost(plain)).is_some() => {
            crate::refinement::Rule::kind(plain, value, rules, 0, decode)
        }
        _ => value.coerce(plain),
    }
}
pub fn choice(value: Val, expected: &str) -> Result<Val, String> {
    if matches!(value, Val::Null | Val::Bool(false)) {
        Ok(Val::Null)
    } else {
        value.coerce(expected)
    }
}
/// The `Parse` instruction. A record a model library bound is checked against
/// its declaration: one that breaks a refinement, enum or native text type
/// answers as null, so the reject hook runs. A wrong shape or type stays
/// fatal, because that is a defect in the library.
pub fn parse_op(value: Val, ty: &str, rules: &[crate::refinement::Rule]) -> Result<Val, String> {
    // The inputs of a component action: their check follows.
    if let Some(ty) = ty.strip_prefix('&') {
        return Ok(crate::form::inputs(value, ty, rules));
    }
    if let (Val::Map(_), Some(id)) = (&value, crate::refinement::rule_id(ty)) {
        return match rules[id].check(value, false, false, rules) {
            Err(code)
                if matches!(
                    code.as_str(),
                    "KS_REFINEMENT" | "KS_ENUM" | "KS_EMAIL" | "KS_UUID"
                ) =>
            {
                Ok(Val::Null)
            }
            other => other,
        };
    }
    Ok(parse(value, ty, rules))
}
/// Convert handler parameter text to its declared type. Unlike a cast,
/// absent or invalid text yields null so the block's reject hook answers.
#[inline(never)]
pub fn parse(value: Val, ty: &str, rules: &[crate::refinement::Rule]) -> Val {
    if let Some(inner) = ty.strip_prefix("hidden ") {
        return parse(value.reveal(), inner, rules).hide();
    }
    let Val::Str(text) = value else {
        return Val::Null;
    };
    let rule = crate::refinement::rule_id(ty).map(|id| &rules[id]);
    let base = rule.map_or(ty, |r| r.base);
    let parsed = scalar(&text, base).unwrap_or_else(|| Val::Str(text).coerce(base).ok());
    parsed
        .and_then(|v| {
            rule.map_or(Some(v.clone()), |r| {
                crate::refinement::dropped(r.check(v, false, false, rules))
            })
        })
        .unwrap_or(Val::Null)
}
/// The number or bool that a text is, or nothing for any other type.
pub fn scalar(text: &str, base: &str) -> Option<Option<Val>> {
    Some(match base {
        // Canonical decimal only, so `+7` and `007` cannot alias `7`.
        "int" => text
            .parse()
            .ok()
            .filter(|_| {
                let digits = text.strip_prefix('-').unwrap_or(text);
                !text.starts_with('+') && (!digits.starts_with('0') || text == "0")
            })
            .map(Val::Int),
        "float" => text
            .parse()
            .ok()
            .filter(|n: &f64| n.is_finite())
            .map(Val::Float),
        "bool" => ["false", "true"]
            .iter()
            .position(|b| *b == text)
            .map(|i| Val::Bool(i == 1)),
        _ => return None,
    })
}
pub fn group(locals: &mut [Val], slots: &[usize], required: bool) -> Result<(), String> {
    let mut active = 0;
    for slot in slots {
        let val = &mut locals[*slot];
        if matches!(val, Val::Null | Val::Bool(false)) {
            *val = Val::Null
        } else {
            active += 1
        }
    }
    if active > 1 {
        return Err("KS_GROUP_CONFLICT".into());
    }
    if required && active == 0 {
        return Err("KS_MISSING".into());
    }
    Ok(())
}
pub fn advance(locals: &mut [Val], counter: usize, bound: usize) -> Result<bool, String> {
    let (Val::Int(i), Val::Int(stop)) = (&locals[counter], &locals[bound]) else {
        return Err("KS_TYPE".into());
    };
    if i == stop {
        return Ok(false);
    }
    locals[counter] = Val::Int(if i < stop { i + 1 } else { i - 1 });
    Ok(true)
}

fn exception(value: Val) -> Result<Val, &'static str> {
    // `throw "text"` is an exception of the plainest kind.
    if matches!(value, Val::Str(_)) {
        return Ok(Val::Map(Shared::new(crate::values::entries([
            ("type".into(), Val::Str("Error".into())),
            ("message".into(), value),
        ]))));
    }
    if text_of(&value, "type")?.is_none() || text_of(&value, "message")?.is_none() {
        return Err("KS_THROW");
    }
    Ok(value)
}

/// One text of an exception. `Val::field` also knows the fields of every other
/// type, and a program that only throws would carry them all.
fn text_of<'a>(value: &'a Val, key: &str) -> Result<Option<&'a Text>, &'static str> {
    let Val::Map(fields) = value else {
        return Ok(None);
    };
    match fields.get(key).ok_or("KS_THROW")? {
        Val::Str(text) => Ok(Some(text)),
        _ => Ok(None),
    }
}

/// One instruction of one function.
pub type Place = (usize, usize);

/// How much of a thrown message a person is told.
const MESSAGE: usize = 1000;

/// How many calls can be inside each other.
pub const FRAMES: usize = 1000;

/// How many callers an exception remembers, so deep recursion costs no more.
const CALLERS: usize = 256;

/// A failure on its way out.
struct Thrown {
    /// What a handler gets, unless nothing made it yet.
    value: Option<Val>,
    /// Where it happened, once it has a value, and each caller, the nearest
    /// first.
    places: Vec<Place>,
    /// No handler has it.
    live: bool,
}

thread_local! {
    static THROWN: RefCell<Option<Thrown>> = const { RefCell::new(None) };
    /// Whether `THROWN` was used. Asking this costs a run no allocation.
    static RAISED: Cell<bool> = const { Cell::new(false) };
    /// How deep the last caller was that generated Rust noted.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// The last failure that a service answers for.
    static FAILED: RefCell<Option<Failed>> = const { RefCell::new(None) };
}

/// Runs `f` and leaves the caller's exception, failure and steps as they were:
/// what a `check:` of a type throws stays inside it.
pub(crate) fn aside<T>(f: impl FnOnce() -> T) -> T {
    let owed = crate::regex::owe(0);
    let thrown = THROWN.take();
    let raised = RAISED.replace(false);
    let depth = DEPTH.replace(0);
    let failed = FAILED.take();
    let out = crate::problems::aside(f);
    crate::regex::owe(owed);
    THROWN.set(thrown);
    RAISED.set(raised);
    DEPTH.set(depth);
    FAILED.set(failed);
    out
}

/// What a service knows of a failure. The message is for its developer alone.
#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub struct Failed {
    pub kind: String,
    pub message: String,
    /// The error itself says that a visitor may read it.
    pub exposed: bool,
    pub places: Vec<Place>,
}

/// The failure that a service answers for, once.
#[allow(dead_code)]
pub fn failed() -> Option<Failed> {
    FAILED.take()
}

/// Keeps an exception for the log of a service. Its type is free text too.
fn keep(value: &Val, exposed: bool, places: Vec<Place>) {
    let text = |key| text_of(value, key).ok().flatten().map(|text| &**text);
    let name = |text: &&str| {
        let letter = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
        text.len() <= 64 && text.chars().all(letter)
    };
    // A failed check says more by its code.
    let code = text("code").filter(|_| text("type") == Some("Type"));
    let kind = code.or(text("type")).filter(name).unwrap_or("Error");
    // A value that does not fit its type ends a request without a handler as a
    // fatal failure did: by its code, with no message.
    let refused = crate::faults::code_of(value).is_some_and(|code| crate::faults::unfit(&code));
    let message = match refused {
        true => String::new(),
        false => shown(text("message").unwrap_or_default(), MESSAGE),
    };
    FAILED.set(Some(Failed {
        kind: kind.to_owned(),
        message,
        exposed,
        places,
    }));
}

/// Keeps a failure of a request with where it happened and each caller. What
/// `uncaught` kept of a thrown error stays.
#[allow(dead_code)]
pub fn fatal(code: &str, places: &[Place]) {
    if code == "KS_THROW" && FAILED.with_borrow(Option::is_some) {
        return;
    }
    FAILED.set(Some(Failed {
        kind: code.to_owned(),
        message: String::new(),
        exposed: false,
        places: places.to_vec(),
    }));
}

fn begin(value: Option<Val>, places: impl Iterator<Item = Place>) {
    RAISED.set(true);
    DEPTH.set(usize::MAX);
    THROWN.set(Some(Thrown {
        value,
        places: places.take(CALLERS).collect(),
        live: true,
    }));
}

/// Remembers where a failure happened that the runtime made a value of.
pub fn first(value: &Val, places: impl Iterator<Item = Place>) {
    begin(Some(value.clone()), places);
}

/// What `throw` raises, and the code that ends the run if nothing catches it.
/// An exception that a handler passes on keeps its place.
pub fn raise(
    value: Val,
    places: impl Iterator<Item = Place>,
) -> Result<(Val, String), &'static str> {
    let value = exception(value)?;
    let again = THROWN.with_borrow_mut(|thrown| match thrown {
        Some(thrown) if thrown.value.as_ref().is_some_and(|v| v.same_object(&value)) => {
            thrown.live = true;
            true
        }
        _ => false,
    });
    if !again {
        first(&value, places);
    }
    let code = crate::faults::code_of(&value);
    Ok((value, code.unwrap_or_else(|| "KS_THROW".into())))
}

/// Where the failure came from that a handler took just now. The VM noted the
/// callers of the handler too, `beyond` of them, which generated Rust does not.
#[allow(dead_code)]
pub fn came(beyond: usize, table: &str) -> Val {
    THROWN.with_borrow(|thrown| {
        let places = thrown.as_ref().map_or(&[][..], |thrown| &thrown.places);
        let within = places.len().saturating_sub(beyond);
        crate::faults::came(&places[..within], table)
    })
}

/// Whether a limit of one call may be handed to a `catch` now. A stop of the
/// whole run comes first, and its code ends the run. Gives the steps that are
/// done and not yet counted.
#[cold]
pub fn may_catch() -> Result<usize, &'static str> {
    crate::memory::check()?;
    crate::room::late()?;
    crate::check_deadline()?;
    Ok(crate::room::worked() + crate::regex::spent())
}

/// A handler has the failure now. What fails next is another one.
pub fn handled() {
    crate::memory::taken();
    THROWN.with_borrow_mut(|thrown| {
        if let Some(thrown) = thrown {
            thrown.live = false;
        }
    });
}

/// Notes a caller that a failure leaves. The VM knows them all at once.
/// One that a handler passes on from another function has left some already.
#[allow(dead_code)]
#[cold]
pub fn called(code: String, place: Place, depth: usize) -> String {
    let new = THROWN.with_borrow(|thrown| !thrown.as_ref().is_some_and(|t| t.live));
    if new {
        begin(None, std::iter::empty());
    }
    THROWN.with_borrow_mut(|thrown| {
        if let Some(Thrown { places, .. }) = thrown
            && depth < DEPTH.get()
            && places.len() < CALLERS
        {
            DEPTH.set(depth);
            places.push(place);
        }
    });
    code
}

/// What the failure that ended a run with `code` says, and where it happened
/// and each caller. Without a value the VM alone knows this, and generated Rust
/// noted the callers of `at`. A service says nothing: what it threw is kept for
/// its log, since a visitor may have written the message.
pub fn uncaught(code: &str, at: Option<Place>) -> (Option<String>, Vec<Place>) {
    let thrown = match RAISED.replace(false) {
        true => THROWN.take().filter(|thrown| thrown.live),
        false => None,
    };
    let Some(Thrown { value, places, .. }) = thrown else {
        return (None, at.into_iter().collect());
    };
    let Some(value) = value else {
        return (None, at.into_iter().chain(places).collect());
    };
    if logged() {
        if code == "KS_THROW" {
            keep(&value, false, places.clone());
        }
        return (None, places);
    }
    let message = match text_of(&value, "message") {
        Ok(Some(text)) if code == "KS_THROW" => Some(shown(text, MESSAGE)),
        _ => None,
    };
    (message, places)
}

/// The places alone, for a program that makes no value of a failure.
#[allow(dead_code)]
pub fn stood(at: Place) -> Vec<Place> {
    let mut places = vec![at];
    if RAISED.replace(false)
        && let Some(thrown) = THROWN.take()
        && thrown.live
    {
        places.extend(thrown.places);
    }
    places
}

/// Runs what a debugger asks while an exception of the program is on its way.
#[cfg(feature = "debug")]
pub(crate) fn beside<T>(ask: impl FnOnce() -> T) -> T {
    let (thrown, raised, depth) = (THROWN.take(), RAISED.get(), DEPTH.get());
    let answer = ask();
    THROWN.set(thrown);
    RAISED.set(raised);
    DEPTH.set(depth);
    answer
}

/// Turns the direction of a text around, or marks it, and shows nothing.
pub fn turns(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// What the failure that ended a run found wrong, unless a service ran it.
pub fn problems(code: &str) -> crate::problems::Listed {
    let found = crate::problems::take(code);
    if LOG.lock().on {
        Default::default()
    } else {
        found
    }
}

/// One bounded line that a terminal shows and never obeys.
pub fn shown(text: &str, most: usize) -> String {
    let mut line: String = text
        .chars()
        .take(most)
        .map(|c| match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => ' ',
            c if c.is_control() || turns(c) => '\u{fffd}',
            c => c,
        })
        .collect();
    if text.chars().nth(most).is_some() {
        line.push('…');
    }
    line
}

/// The exit code that `main` chose.
static EXIT: AtomicU8 = AtomicU8::new(0);

/// Takes what `main` returned, when it returns an `int`. A service runs its
/// program for each request, so there it is no exit code.
pub fn exit(result: Option<Val>) -> Result<(), String> {
    let code = match result {
        Some(Val::Int(code)) if !LOG.lock().on => u8::try_from(code).map_err(|_| "KS_EXIT")?,
        _ => 0,
    };
    EXIT.store(code, Ordering::Relaxed);
    Ok(())
}

pub fn exit_code() -> u8 {
    EXIT.load(Ordering::Relaxed)
}

pub fn type_error() -> Val {
    Val::Map(Shared::new(crate::values::entries([
        ("type".into(), Val::Str("Type".into())),
        ("message".into(), Val::Str("Invalid value type".into())),
    ])))
}

// A typed binding with an attached `catch`. A value failure becomes a `Type`
// failure naming the first failing declared field and its declared type.
// Both come from declarations, never from the input. Limits stay fatal.
/// The `code` a failed boundary reports, for a failure no `catch` handles.
pub fn failure_code(failure: &Val) -> String {
    match failure {
        Val::Map(fields) => match fields.get("code") {
            Some(Val::Str(code)) => code.to_string(),
            _ => "KS_TYPE".into(),
        },
        _ => "KS_TYPE".into(),
    }
}
pub fn boundary(
    value: Val,
    ty: &str,
    rules: &[crate::refinement::Rule],
) -> Result<Result<Val, Val>, String> {
    // A leading `]` comes before a write that data names: the name, or each
    // key of the map, is one of the struct's fields, listed on their lines.
    if let Some(fields) = ty.strip_prefix(']') {
        let field = |name: &str| fields.split('\n').any(|f| f == name);
        let found = match &value {
            Val::Str(name) => field(name),
            Val::Map(map) => map.keys().all(|key| field(key)),
            _ => true,
        };
        if found {
            return Ok(Ok(value));
        }
        // The name is data, so the failure does not repeat it.
        let code = "KS_FIELD";
        let failure = crate::refinement::Failure {
            path: String::new(),
            expected: String::new(),
            code: code.into(),
            fields: vec![],
            rule: "",
            message: String::new(),
        };
        return Ok(Err(type_failure(code, &[failure])));
    }
    // `=` and `+` name a `json` mapping's table: read by its keys, or write.
    if let Some(table) = ty.strip_prefix('+') {
        return crate::mapped::written(value, table, rules).map(Ok);
    }
    if let Some(table) = ty.strip_prefix('=') {
        return crate::mapped::read(value, table, rules);
    }
    // A leading `&` reads a form: see `form`.
    if let Some(ty) = ty.strip_prefix('&') {
        return filled(value, ty, rules);
    }
    // `?` plans the `ask` lines of a body and `!` adds their answers: see
    // `form`. Neither fails.
    if let Some(spec) = ty.strip_prefix('?') {
        return crate::form::planned(value, spec, rules).map(Ok);
    }
    if let Some(spec) = ty.strip_prefix('!') {
        return crate::form::answered(value, spec, rules).map(Ok);
    }
    if let Some(ty) = ty.strip_prefix('^') {
        return Ok(Ok(answer(value, ty, rules)));
    }
    // `*` and `$` are the checks `Refine` and `Cast` where a handler can take
    // the failure. They check as those do. What stops a run, and what keeps a
    // value from being seen, stays fatal. `@` names the field of a constructor.
    let checked = ty.strip_prefix('*').map(|ty| (true, ty));
    if let Some((rule, ty)) = checked.or_else(|| ty.strip_prefix('$').map(|ty| (false, ty))) {
        let (ty, at) = match ty.split_once('@') {
            Some((ty, at)) => (ty, Some(at)),
            None => (ty, None),
        };
        let kept = value.clone();
        let checked = match crate::refinement::rule_id(ty.trim_end_matches('?')) {
            Some(id) if rule => {
                crate::refinement::refine(rules, id, value, ty.ends_with('?'), false)
            }
            _ => cast(value, ty, rules),
        };
        return match checked {
            Ok(value) => Ok(Ok(value)),
            Err(code) if stops(&code) => Err(code),
            Err(code) if matches!(code.as_str(), "KS_HIDDEN" | "KS_PRIVATE" | "KS_CHECK") => {
                Err(code)
            }
            Err(code) => {
                let mut failures = crate::refinement::locate(kept, ty, rules, false);
                if let Some(at) = at {
                    for failure in &mut failures {
                        // The place in a list or a map follows the name as it is.
                        let dot = match failure.path.chars().next() {
                            Some('[') | None => "",
                            Some(_) => ".",
                        };
                        failure.path = [at, dot, &failure.path].concat();
                    }
                }
                Ok(Err(crate::faults::keeps_code(type_failure(
                    &code, &failures,
                ))))
            }
        };
    }
    // `>` is a list that is compared with a set: made one where its items are
    // the set's, and left as it is otherwise, so that it never fails.
    if let Some(ty) = ty.strip_prefix('>') {
        let made = boundary(value.clone(), ty, rules)?;
        return Ok(Ok(made.unwrap_or(value)));
    }
    // `|` asks whether the value is one the type takes. It never fails: a
    // library asks this of a value that it read from storage.
    if let Some(ty) = ty.strip_prefix('|') {
        return Ok(Ok(Val::Bool(boundary(value, ty, rules)?.is_ok())));
    }
    // A leading `~` marks decoded request text: each field of the interface
    // is converted from text to its declared scalar type first (F22).
    // A leading `%` is an explicit decode (`Enum.decode`). `~` also decodes,
    // so a typed body reads its nested tagged enums from their wire shape.
    let (ty, text, decode) = match (ty.strip_prefix('~'), ty.strip_prefix('%')) {
        (Some(t), _) => (t, true, true),
        (_, Some(t)) => (t, false, true),
        _ => (ty, false, false),
    };
    let value = match text {
        true => texts(value, ty, rules),
        false => value,
    };
    let nullable = ty.ends_with('?');
    let checked = if nullable && value == Val::Null {
        Ok(Val::Null)
    } else {
        cast_in(value.clone(), ty, rules, decode)
    };
    match checked {
        Ok(v) => Ok(Ok(v)),
        Err(code) if stops(&code) => Err(code),
        Err(code) => {
            let failures = crate::refinement::locate(value, ty, rules, decode);
            Ok(Err(type_failure(&code, &failures)))
        }
    }
}

/// `^#4` marks a thrown failure as the declared error it was checked as. `^`
/// writes the status that the mark allows as `#answer`, or null. The mark is no
/// part of the data, so no failure can claim one.
fn answer(value: Val, ty: &str, rules: &[crate::refinement::Rule]) -> Val {
    if ty.is_empty() && LOG.lock().on {
        let places = THROWN.with_borrow(|thrown| {
            let same = thrown.as_ref().filter(|thrown| {
                let last = thrown.value.as_ref();
                last.is_some_and(|last| last.same_object(&value))
            });
            same.map(|thrown| thrown.places.clone())
        });
        let exposed = matches!(&value, Val::Map(failure) if failure.mark() > 1
            && rules.get(failure.mark() as usize - 2).is_some_and(|rule| rule.one_of));
        keep(&value, exposed, places.unwrap_or_default());
    }
    let made = crate::faults::code_of(&value).is_some();
    let Val::Map(mut failure) = value else {
        return value;
    };
    if let Some(id) = crate::refinement::rule_id(ty) {
        return Val::Map(failure.with_mark(id as u32 + 2));
    }
    let id = failure.mark().checked_sub(2);
    let rule = id
        .and_then(|id| rules.get(id as usize))
        .filter(|r| r.base == "map");
    let answer = rule.and_then(|rule| {
        let fields = [
            ("status", Val::Int(rule.min?)),
            ("exposed", Val::Bool(rule.one_of)),
        ];
        Some(Val::Map(Shared::new(crate::values::entries(
            fields.map(|(key, value)| (key.to_owned(), value)),
        ))))
    });
    let fields = failure.make_mut();
    // Not even that a hidden field is null may be sent.
    if let Some(rule) = rule {
        let covered = |field: &str| {
            let kind = rule.fields.get(field);
            kind.is_some_and(|kind| kind.starts_with("hidden "))
        };
        fields.retain(|field, _| !covered(field));
    }
    fields.insert("#answer".into(), answer.unwrap_or(Val::Null));
    // A write takes the mark off. A refused value keeps its own, so that a
    // hook that passes it on ends with its code and says nothing of it.
    let refused = fields.get("code");
    let refused = matches!(refused, Some(Val::Str(code)) if crate::faults::unfit(code));
    match refused && made {
        true => crate::faults::keeps_code(Val::Map(failure)),
        false => Val::Map(failure),
    }
}

/// Each field of a decoded request that is text, as its declared scalar type.
pub fn texts(value: Val, ty: &str, rules: &[crate::refinement::Rule]) -> Val {
    // A union body is converted as the struct its literal field names.
    let shape = match (&value, crate::refinement::rule_id(ty)) {
        (Val::Map(fields), Some(id)) if rules[id].base == "union" => rules[id]
            .member(fields, 0, rules)
            .ok()
            .and_then(crate::refinement::rule_id),
        (_, id) => id,
    };
    let (Val::Map(fields), Some(id)) = (&value, shape) else {
        return value;
    };
    // Undeclared fields are dropped, so a spread never carries `role=admin`.
    let converted = |(k, v): (&String, &Val)| {
        let parsed = rules[id]
            .fields
            .get(k.as_str())
            .filter(|_| matches!(v, Val::Str(_)));
        let parsed = parsed.map(|t| parse(v.clone(), t.trim_end_matches('?'), rules));
        (
            k.clone(),
            parsed
                .filter(|p| *p != Val::Null)
                .unwrap_or_else(|| v.clone()),
        )
    };
    let declared = fields
        .iter()
        .filter(|(k, _)| rules[id].fields.contains_key(k.as_str()));
    Val::Map(Shared::new(crate::values::entries(declared.map(converted))))
}

/// The fields of a form as `ty`. A failure also names the fields that a page
/// may show again.
fn filled(
    value: Val,
    ty: &str,
    rules: &[crate::refinement::Rule],
) -> Result<Result<Val, Val>, String> {
    let read = crate::form::read(value, ty, rules);
    let code = match cast_in(read.clone(), ty, rules, true) {
        Ok(value) => return Ok(Ok(value)),
        Err(code) if stops(&code) => return Err(code),
        Err(code) => code,
    };
    let mut failures = crate::refinement::locate(read.clone(), ty, rules, true);
    crate::form::unfilled(&mut failures, &read);
    let code = match code == "KS_PRIVATE" {
        true => &code,
        false => &failures[0].code,
    };
    let mut failure = type_failure(code, &failures);
    if let Val::Map(fields) = &mut failure {
        let names = crate::form::showable(ty, rules);
        let names = names.iter().map(|name| Val::Str(name.as_str().into()));
        let names = Val::List(Shared::new(names.collect()));
        fields.make_mut().insert("showable".into(), names);
    }
    Ok(Err(failure))
}

fn failure_record(failure: &crate::refinement::Failure) -> crate::values::Entries {
    let mut record: crate::values::Entries = [
        ("code", &failure.code),
        ("path", &failure.path),
        ("expected", &failure.expected),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), Val::Str(value.as_str().into())))
    .collect();
    for (key, value) in [("rule", failure.rule), ("message", &*failure.message)] {
        if !value.is_empty() {
            record.insert(key.into(), Val::Str(value.into()));
        }
    }
    if !failure.fields.is_empty() {
        let names = failure.fields.iter().map(|f| Val::Str(f.as_str().into()));
        record.insert("fields".into(), Val::List(Shared::new(names.collect())));
    }
    record
}

/// A `Type` failure. `code`, `path` and `expected` name the first field.
pub fn type_failure(code: &str, failures: &[crate::refinement::Failure]) -> Val {
    let all = failures
        .iter()
        .map(|f| Val::Map(Shared::new(failure_record(f))));
    let mut error = failure_record(&failures[0]);
    let text = |v: &str| Val::Str(v.into());
    error.insert("type".into(), text("Type"));
    // A currency has two ways to fail, and the failure says which it was.
    let said = crate::values::currency_said().filter(|_| code == "KS_CURRENCY");
    error.insert("message".into(), text(said.unwrap_or("Invalid value type")));
    error.insert("code".into(), text(code));
    error.insert("errors".into(), Val::List(Shared::new(all.collect())));
    Val::Map(Shared::new(error))
}

/// `failure` listing `more` fields after its own, up to the usual bound.
pub fn with_failures(failure: Val, more: &[crate::refinement::Failure]) -> Val {
    let Val::Map(fields) = &failure else {
        return failure;
    };
    let mut fields = (**fields).clone();
    if let Some(Val::List(all)) = fields.get("errors") {
        let more = more
            .iter()
            .map(|f| Val::Map(Shared::new(failure_record(f))));
        let all = all
            .iter()
            .cloned()
            .chain(more)
            .take(crate::refinement::MAX_FAILURES)
            .collect();
        fields.insert("errors".into(), Val::List(Shared::new(all)));
    }
    Val::Map(Shared::new(fields))
}

// Methods are private metadata on a map handle. Reading, rendering and
// serialising fields cannot expose captures or manufacture an entry point.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Default)]
pub struct Methods(Option<Rc<BTreeMap<usize, Rc<Callback>>>>);

impl Methods {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

#[cfg(feature = "parallel-exec")]
impl MethodScope {
    pub(crate) fn live(&self) -> usize {
        self.0.get()
    }
    pub(crate) fn set_live(&self, live: usize) {
        self.0.set(live);
    }
}

impl std::fmt::Debug for Methods {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Methods")
    }
}
impl PartialEq for Methods {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

// The live slot counter doubles as an identity unique to this execution.
// An export called from another VM must never interpret stale body IDs.
#[derive(Default)]
pub(crate) struct MethodScope(Rc<Cell<usize>>);

pub(crate) struct Callback {
    scope: Rc<Cell<usize>>,
    pub body: usize,
    arity: usize,
    // The rule of the parameters and result it was declared with.
    signature: usize,
    captures: Vec<(usize, Val)>,
}
impl Drop for Callback {
    fn drop(&mut self) {
        self.scope.set(self.scope.get() - (1 + self.captures.len()));
    }
}
impl Callback {
    pub(crate) fn holds_hidden(&self, depth: usize) -> bool {
        self.captures.iter().any(|(_, v)| v.hidden_within(depth))
    }

    // Whether it may enter a slot typed `expected`: the same parameters. The
    // result is checked at each call, except a sealed one, which only the
    // function's own declaration proves.
    pub fn accepts(
        &self,
        expected: &crate::refinement::Rule,
        rules: &[crate::refinement::Rule],
    ) -> bool {
        let Some(own) = rules.get(self.signature) else {
            return false;
        };
        let result = crate::refinement::RESULT;
        own.fields.len() == expected.fields.len()
            && own.fields.iter().all(|(key, kind)| {
                (key == result && !expected.one_of) || expected.fields.get(key) == Some(kind)
            })
    }

    // Same execution, body and captured values. Capture nesting is bounded.
    pub fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.scope, &other.scope)
            && self.body == other.body
            && self.captures == other.captures
    }

    pub fn restore(&self, frame: &mut [Val]) -> Result<(), String> {
        for (slot, value) in &self.captures {
            *frame.get_mut(*slot).ok_or("KS_STACK")? = value.clone();
        }
        Ok(())
    }
}

impl MethodScope {
    pub fn attach(
        &self,
        receiver: &mut Val,
        id: usize,
        body: usize,
        locals: &[Val],
        layout: &[usize],
    ) -> Result<usize, String> {
        let Val::Map(map) = receiver else {
            return Err("KS_TYPE".into());
        };
        let (callback, cost) = self.capture(body, 0, 0, locals, layout)?;
        Rc::make_mut(map.metadata.0.get_or_insert_with(Rc::default)).insert(id, Rc::new(callback));
        Ok(cost)
    }

    // Copy the captured slots, given as (source, destination) pairs. Also
    // return the number of values checked, which the caller charges as steps.
    fn capture(
        &self,
        body: usize,
        arity: usize,
        signature: usize,
        locals: &[Val],
        layout: &[usize],
    ) -> Result<(Callback, usize), String> {
        let live = self.0.get() + 1 + layout.len() / 2;
        if live > 65_536 || !layout.len().is_multiple_of(2) {
            return Err(LIMIT.into());
        }
        let mut captures = Vec::with_capacity(layout.len() / 2);
        let held = || {
            layout
                .chunks_exact(2)
                .filter_map(|pair| locals.get(pair[0]))
        };
        // Every value within a list or a map takes a byte or more of its text.
        // What functions within them hold is not part of that.
        let most = 65_536 + held().map(crate::room::heft).sum::<usize>();
        let mut remaining = most;
        for pair in layout.chunks_exact(2) {
            let value = locals.get(pair[0]).ok_or("KS_STACK")?;
            check_capture(value, 1, &mut remaining)?;
            captures.push((pair[1], value.clone()));
        }
        self.0.set(live);
        let callback = Callback {
            scope: self.0.clone(),
            body,
            arity,
            signature,
            captures,
        };
        Ok((callback, most - remaining))
    }

    // A function value, such as `fn(x) => x + n`, copies its captures now.
    pub fn closure(
        &self,
        body: usize,
        signature: usize,
        rule: &crate::refinement::Rule,
        locals: &[Val],
        layout: &[usize],
    ) -> Result<(Val, usize), String> {
        let arity = rule.fields.len().checked_sub(1).ok_or("KS_INSTRUCTION")?;
        let (callback, cost) = self.capture(body, arity, signature, locals, layout)?;
        Ok((
            Val::Function(crate::values::FunctionValue(Rc::new(callback))),
            cost,
        ))
    }

    // The function sits below its `count` arguments. A value from another
    // execution never runs, since its body IDs belong to a different program.
    pub fn function(&self, stack: &[Val], count: usize) -> Result<Rc<Callback>, String> {
        let at = stack.len().checked_sub(count + 1).ok_or("KS_STACK")?;
        let Val::Function(f) = &stack[at] else {
            return Err("KS_TYPE".into());
        };
        if !Rc::ptr_eq(&self.0, &f.0.scope) && !theirs() {
            return Err("KS_CALL".into());
        }
        if f.0.arity != count {
            return Err("KS_ARGUMENT".into());
        }
        Ok(f.0.clone())
    }

    pub fn resolve(
        &self,
        stack: &[Val],
        count: usize,
        id: usize,
        required: bool,
    ) -> Result<Option<Rc<Callback>>, String> {
        let Some(Val::Map(map)) = stack.get(stack.len().checked_sub(count).ok_or("KS_STACK")?)
        else {
            return Err("KS_TYPE".into());
        };
        match map.metadata.0.as_ref().and_then(|methods| methods.get(&id)) {
            Some(m) if Rc::ptr_eq(&self.0, &m.scope) => Ok(Some(m.clone())),
            None if !required => Ok(None),
            _ => Err("KS_BLOCK_METHOD".into()),
        }
    }
}

/// `test.replace` of a test: the functions that a case put in place of others,
/// and what each was called with. Only a test build has it.
#[cfg(feature = "testing")]
pub(crate) mod replaced {
    use super::Callback;
    use crate::values::Val;
    use std::{cell::Cell, cell::RefCell, rc::Rc};

    struct One {
        body: usize,
        with: Rc<Callback>,
        calls: Vec<Val>,
    }

    /// The most calls of one function that are kept.
    const CALLS: usize = 1000;

    thread_local! {
        static ANY: Cell<bool> = const { Cell::new(false) };
        static TABLE: RefCell<Vec<One>> = const { RefCell::new(Vec::new()) };
        static OWN: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
        static WRAPS: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
    }

    /// A case starts with nothing replaced, in this program.
    pub(crate) fn start(own: &[bool], wraps: &[(usize, usize)]) {
        ANY.set(false);
        TABLE.take();
        OWN.replace(own.to_vec());
        WRAPS.replace(wraps.to_vec());
    }

    /// The declared function behind a value of it.
    fn declared(body: usize) -> Option<usize> {
        WRAPS.with_borrow(|wraps| wraps.iter().find(|(wrap, _)| *wrap == body).map(|w| w.1))
    }

    #[inline]
    pub(crate) fn any() -> bool {
        ANY.get()
    }

    /// What runs in place of `body`, and keeps the arguments of this call.
    pub(crate) fn find(body: usize, args: &[Val]) -> Option<Rc<Callback>> {
        TABLE.with_borrow_mut(|table| {
            let one = table.iter_mut().find(|one| one.body == body)?;
            if one.calls.len() < CALLS {
                let args = args.to_vec();
                one.calls.push(Val::List(crate::gc::Shared::new(args)));
            }
            Some(one.with.clone())
        })
    }

    /// Only a function that the application declares: one of a package could
    /// hand its rights other arguments than it was written to.
    pub(crate) fn set(target: &Val, with: &Val) -> Result<(), &'static str> {
        let (Val::Function(target), Val::Function(with)) = (target, with) else {
            return Err("KS_TYPE");
        };
        let (target, with) = (&target.0, &with.0);
        let body = declared(target.body).ok_or("KS_ARGUMENT")?;
        let own = OWN.with_borrow(|own| own.get(body) == Some(&true));
        if !own || target.arity != with.arity {
            return Err("KS_ARGUMENT");
        }
        // The same declared types: what the replacement gives back is then
        // checked as the function's own would be.
        if target.signature != with.signature {
            return Err("KS_TYPE");
        }
        TABLE.with_borrow_mut(|table| {
            table.retain(|one| one.body != body);
            table.push(One {
                body,
                with: with.clone(),
                calls: Vec::new(),
            });
        });
        ANY.set(true);
        Ok(())
    }

    /// The arguments of each call of a replaced function so far.
    pub(crate) fn calls(target: &Val) -> Result<Val, &'static str> {
        let Val::Function(target) = target else {
            return Err("KS_TYPE");
        };
        TABLE.with_borrow(|table| {
            let body = declared(target.0.body);
            let one = table.iter().find(|one| Some(one.body) == body);
            let one = one.ok_or("KS_ARGUMENT")?;
            Ok(Val::List(crate::gc::Shared::new(one.calls.clone())))
        })
    }
}

#[cfg(feature = "debug")]
thread_local! {
    static THEIRS: Cell<bool> = const { Cell::new(false) };
}

/// While this lives, function values of the paused program run in the one
/// that works out a person's question.
#[cfg(feature = "debug")]
pub(crate) struct Theirs(bool);

#[cfg(feature = "debug")]
impl Theirs {
    pub(crate) fn new(on: bool) -> Self {
        Self(THEIRS.replace(on))
    }
}

#[cfg(feature = "debug")]
impl Drop for Theirs {
    fn drop(&mut self) {
        THEIRS.set(self.0);
    }
}

fn theirs() -> bool {
    #[cfg(feature = "debug")]
    return THEIRS.get();
    #[cfg(not(feature = "debug"))]
    false
}

// Hidden capture edges are invisible to normal collection rendering limits.
// Bound their nesting too, including lists and maps between callbacks.
const HELD: &str = "A function holds too much";
fn check_capture(value: &Val, depth: usize, remaining: &mut usize) -> Result<(), String> {
    let held = || crate::memory::marked(HELD).to_owned();
    if depth > 64 || *remaining == 0 {
        return Err(held());
    }
    *remaining -= 1;
    let visit = |v, budget: &mut usize| check_capture(v, depth + 1, budget);
    match value {
        Val::List(items) => items.iter().try_for_each(|v| visit(v, remaining))?,
        Val::Map(fields) => {
            fields.values().try_for_each(|v| visit(v, remaining))?;
            if let Some(methods) = &fields.metadata.0 {
                *remaining = remaining.checked_sub(methods.len()).ok_or_else(held)?;
                for method in methods.values() {
                    for (_, v) in &method.captures {
                        visit(v, remaining)?;
                    }
                }
            }
        }
        Val::Hidden(v) => visit(v, remaining)?,
        Val::Function(f) => {
            f.0.captures
                .iter()
                .try_for_each(|(_, v)| visit(v, remaining))?
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Val::{Int, List, Money, Null, Str};

    static FULL: Log = Log::new(false);

    #[test]
    fn a_service_keeps_no_more_output_than_its_limit() {
        {
            let mut state = FULL.lock();
            // Its writer is busy for good.
            (state.on, state.begun, state.writing) = (true, true, true);
        }
        assert!(FULL.take(&"é".repeat(LOGGED)));
        let state = FULL.lock();
        assert!(state.stalled && state.text.len() <= LOGGED);
        assert!(state.text.ends_with("é\n"));
        assert!(state.waited >= STALLED);
        drop(state);
        // The next one does not wait again, nor when the first is written.
        FULL.lock().stalled = false;
        let started = Instant::now();
        assert!(FULL.take("more"));
        assert!(FULL.take(&"x".repeat(LOGGED)));
        assert!(started.elapsed() < STALLED / 2);
        assert!(FULL.lock().text.len() <= LOGGED);
    }

    #[test]
    fn integer_text_is_canonical() {
        for text in ["+7", "007", "-07", "-0", "", "1e3"] {
            assert_eq!(parse(Str(text.into()), "int", &[]), Null, "{text}");
        }
        for (text, n) in [("7", 7), ("0", 0), ("-7", -7), ("-10", -10)] {
            assert_eq!(parse(Str(text.into()), "int", &[]), Int(n), "{text}");
        }
    }

    #[test]
    fn method_drops_only_its_own_operands() {
        let mut stack = vec![Int(42), Str("a|b".into()), Str("|".into())];
        assert_eq!(method(&mut stack, "after", 1), Ok(Str("b".into())));
        assert_eq!(stack, [Int(42)]);
        stack.extend([Str("a".into()), Null]);
        assert_eq!(method(&mut stack, "after", 1), Err("KS_ARGUMENT".into()));
        assert_eq!(stack, [Int(42)]);
        assert_eq!(
            method(&mut stack, "abs", usize::MAX),
            Err("KS_STACK".into())
        );
        assert_eq!(method(&mut stack, "abs", 0), Ok(Int(42)));
        assert!(stack.is_empty());
    }

    #[test]
    fn join_spills_only_between_complete_utf8_fragments() {
        for n in [0, 18, 19, 124, 125, 128, 129, 1024] {
            let prefix = "x".repeat(n);
            let mut stack = vec![Str(prefix.clone().into()), Str("🦀".into()), Int(42)];
            assert_eq!(join(&mut stack, 3), Ok(Str(format!("{prefix}🦀42").into())));
        }
    }

    #[test]
    fn join_preserves_operands_below_the_stack_slice() {
        let mut stack = vec![Int(42)];
        assert_eq!(join(&mut stack, usize::MAX), Err("KS_STACK".into()));
        assert_eq!(join(&mut stack, 0), Ok(Str("".into())));
        stack.extend([Str("".into()), Int(i64::MIN), Str("".into())]);
        assert_eq!(join(&mut stack, 3), Ok(Str(i64::MIN.to_string().into())));
        assert_eq!(stack, [Int(42)]);
    }

    #[test]
    fn joined_integers_match_the_formatter_before_and_after_spill() {
        for n in [i64::MIN, -100, -9, -1, 0, 9, 10, 100, i64::MAX] {
            let digits = n.to_string();
            for len in [
                0,
                JOIN_BYTES - digits.len(),
                JOIN_BYTES - digits.len() + 1,
                JOIN_BYTES + 1,
            ] {
                let prefix = "x".repeat(len);
                let mut stack = vec![Str(prefix.as_str().into()), Int(n)];
                assert_eq!(
                    join(&mut stack, 2),
                    Ok(Str(format!("{prefix}{digits}").into()))
                );
            }
        }
    }

    #[test]
    fn join_checks_each_operand_before_reporting_aggregate_overflow() {
        let full = Str("🦀".repeat(MAX_BYTES / 2).into());
        let mut nested = Null;
        for _ in 0..64 {
            nested = List(Shared::new(vec![nested]));
        }
        let mut stack = vec![full.clone(), nested.clone()];
        assert_eq!(join(&mut stack, 2), Err(LIMIT.into()));

        // The opening bracket already exceeds the join limit. Errors later in
        // this operand must still take precedence, including malformed values
        // that cannot be produced by the language's list constructor.
        for (item, error) in [
            (nested, "KS_VALUE_LIMIT"),
            (full.clone(), "KS_RESOURCE_LIMIT"),
            (Money("BAD".into(), 1), "KS_CURRENCY"),
        ] {
            let mut stack = vec![Int(7), full.clone(), List(Shared::new(vec![item]))];
            assert_eq!(join(&mut stack, 2), Err(error.into()));
            assert_eq!(stack, [Int(7)]);
        }
        let mut stack = vec![full, Int(1), Money("BAD".into(), 1)];
        assert_eq!(join(&mut stack, 3), Err(LIMIT.into()));
    }
}

#[cfg(test)]
mod crash_tests {
    #[test]
    fn a_crash_report_holds_the_version_and_the_place_and_no_more() {
        let folder = std::env::temp_dir().join(format!("ks-crash-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = super::keep_crash(&folder, "src/vm.rs:7").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert_eq!(lines[0], "KS_CRASH");
        assert!(lines[1].starts_with(concat!("KScript ", env!("CARGO_PKG_VERSION"), " on ")));
        assert_eq!(lines[2], "failed at src/vm.rs:7");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
