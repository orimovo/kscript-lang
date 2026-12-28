// One grant, one private child per active server worker. No socket, argv
// secrets, ambient environment or automatic replay of failed operations.
use crate::{
    system::Reply,
    values::{MAX_BYTES, Val},
};
use std::{
    ffi::OsString,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

type Checked<T> = Result<T, &'static str>;
/// An error with whether the provider is still in step and can be kept.
type Kept<T> = Result<T, (&'static str, bool)>;
const IO: &str = "KS_SERVICE";
const LIMIT: &str = "KS_VALUE_LIMIT";
const TIMEOUT: &str = "KS_TIMEOUT";
const MAX_FIELDS: usize = 8192;
/// Sent before the operation of a read. A provider that does not know it
/// finds no operation of this name and refuses, so an old one never runs a
/// read without its own check that nothing is written. It is a request, not a
/// proof: an ordinary call can send the same fields.
const READ: &str = "read";
/// Before the mark, if the provider lists it: an id and the time left, so that
/// the read can be stopped without stopping the provider.
const WITHIN: &str = "within";
/// Before `sql.begin`: this host sends `done` when the run or request ends,
/// however it ends. A provider begins no transaction without it.
const HELD: &str = "held";
/// Before a line, among the features, that whoever runs a site should see when
/// it starts, such as a setting of the provider that lowers a protection.
const SAY: &str = "say:";
/// Listed by a provider that takes and returns bytes behind the text fields.
const BYTES: &str = "bytes";
/// Listed by one that gives a large answer in parts. An id and the time left
/// come first, as above. The host asks for each part with `next` and the id. A
/// reply that ends with bytes has more behind it, one without is the last.
const STREAM: &str = "stream";
/// On the length of a field: it holds bytes, and is the last one.
const MARK: u32 = 1 << 31;
/// A frame that ends with bytes holds a full value and the fields beside it.
/// Any other keeps to `MAX_BYTES`, which is all an older provider reads.
const MAX_FRAME: usize = MAX_BYTES + 64 * 1024;
/// A code of its own for a provider that lacks what was asked of it. Nothing
/// was sent then.
const LACKS: &str = "unavailable";
/// A provider gives up on a silent origin after five seconds and says so.
const PART: Duration = Duration::from_secs(8);
/// Time to acknowledge a cancel, past the deadline. Then the provider goes.
const GRACE: Duration = Duration::from_millis(500);
/// How often a helper thread looks for a stop while it waits for a reply.
const POLL: Duration = Duration::from_millis(5);
/// Provider processes at once, one for each worker and what is over.
const MAX_ACTIVE: usize = 32;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// Those of helper threads, counted in `ACTIVE` too.
static HELPING: AtomicUsize = AtomicUsize::new(0);
/// Whether it belongs to a helper thread. `None` counts nowhere: the one that a
/// site asks for its start lines, so that it never takes the place a worker
/// still has to start.
struct Permit(Option<bool>);
impl Permit {
    /// A helper leaves a place for every worker, so reading ahead never takes
    /// the process a worker still has to start.
    fn take(helper: Option<usize>) -> Checked<Self> {
        let add = |count: &AtomicUsize, limit: usize| {
            count
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < limit).then_some(n + 1)
                })
                .is_ok()
        };
        if let Some(workers) = helper
            && !add(&HELPING, MAX_ACTIVE.saturating_sub(workers))
        {
            return Err(LIMIT);
        }
        if !add(&ACTIVE, MAX_ACTIVE) {
            if helper.is_some() {
                HELPING.fetch_sub(1, Ordering::Relaxed);
            }
            return Err(LIMIT);
        }
        Ok(Permit(Some(helper.is_some())))
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        let Some(helper) = self.0 else { return };
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
        if helper {
            HELPING.fetch_sub(1, Ordering::Relaxed);
        }
    }
}
struct Channel {
    child: Option<Child>,
    /// The thread that reads. It ends with the program at the other end.
    reader: thread::JoinHandle<()>,
    permit: Arc<Permit>,
    requests: mpsc::Sender<Vec<u8>>,
    responses: mpsc::Receiver<Vec<u8>>,
    /// What the provider can do. Asked before the first use of any of it.
    known: Option<Known>,
    /// The last read. A cancel names it, so a late one matches no other.
    id: u64,
    /// The run began a transaction, so the provider is told when it ends.
    held: bool,
    /// Started with `OPERATOR`, so it goes when the mark does.
    marked: bool,
}
/// What a provider lists as its features.
#[derive(Clone, Copy)]
struct Known {
    stops: bool,
    bytes: bool,
    streams: bool,
}
impl Drop for Channel {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            crate::process::terminate(child, Arc::clone(&self.permit));
        }
    }
}

/// Tells a provider that a person reads the notes it puts beside a reply.
const DEVELOPING: &str = "KSCRIPT_DEVELOPING";
static SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Tells a provider how many web workers serve, so it can leave one of them
/// free. Absent when no site is served.
const WORKERS: &str = "KSCRIPT_SERVE_WORKERS";
static SERVING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn serving(workers: usize) {
    SERVING.store(workers, Ordering::Relaxed);
}

/// What `allowPlainHttp` of the application lists. Only the host says it: no
/// environment of a program or a shell reaches a provider.
const PLAIN: &str = "KSCRIPT_ALLOW_PLAIN_HTTP";
static PLAIN_HTTP: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Said once when a program starts, before its first provider.
pub(crate) fn allow_plain(listed: Option<String>) {
    *PLAIN_HTTP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = listed;
}

/// The key of a provider's settings that names variables of the person who
/// runs it, such as `REDIS_URL` of a platform that hands an address over so.
const PASSED: &str = "passVariables";
const SETTINGS: &str = "kscript-services.json";
const MOST_PASSED: usize = 8;
static REFUSED_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the settings beside `program` name, with the values that this process
/// has. A provider starts with no other variable of its caller. `.env` files
/// and the settings of a project set nothing here.
fn passed(program: &Path) -> Vec<(OsString, OsString)> {
    let names = match names(program) {
        Ok(names) => names,
        Err(why) => {
            if !REFUSED_SAID.swap(true, Ordering::Relaxed) {
                crate::runtime::report(format_args!("Warning: {PASSED} is not followed: {why}."));
            }
            return Vec::new();
        }
    };
    names
        .into_iter()
        .filter_map(|name| Some((OsString::from(&name), std::env::var_os(&name)?)))
        .collect()
}

/// An error says why a list that is there counts for nothing. What is wrong
/// with the file itself is for the provider to say.
fn names(program: &Path) -> Result<Vec<String>, &'static str> {
    // The provider reads the file beside the program that a link leads to.
    let Ok(program) = std::fs::canonicalize(program) else {
        return Ok(Vec::new());
    };
    let settings = program.with_file_name(SETTINGS);
    let Ok(named) = std::fs::symlink_metadata(&settings) else {
        return Ok(Vec::new());
    };
    if !named.is_file() || named.len() > 65536 {
        return Ok(Vec::new());
    }
    // Who owns it and may open it is asked of the file that is read, not of
    // whatever has its name a moment later.
    let Ok(file) = std::fs::File::open(&settings) else {
        return Ok(Vec::new());
    };
    let Ok(meta) = file.metadata() else {
        return Ok(Vec::new());
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (meta.dev(), meta.ino()) != (named.dev(), named.ino()) {
            return Ok(Vec::new());
        }
    }
    let mut text = String::new();
    let read = file.take(65537).read_to_string(&mut text);
    let found = match read {
        Ok(_) => listed(&text),
        Err(_) => return Ok(Vec::new()),
    };
    if matches!(found, Ok(None)) {
        return Ok(Vec::new());
    }
    // Whoever wrote a project or a package does not choose what leaves the
    // shell of the person who runs it.
    if program
        .ancestors()
        .skip(1)
        .any(|folder| folder.join("kscript.json").exists())
    {
        return Err("the service stands in a project or a package");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o077 != 0 || meta.nlink() != 1 || user() != Some(meta.uid()) {
            return Err("others may open or link the settings file, or it is not yours");
        }
    }
    #[cfg(not(unix))]
    let _ = meta;
    let wrong = "give up to 8 names such as REDIS_URL, once";
    match found {
        Ok(Some(names)) if names.len() <= MOST_PASSED && names.iter().all(|n| passable(n)) => {
            Ok(names.into_iter().map(str::to_owned).collect())
        }
        _ => Err(wrong),
    }
}

/// The user that this process acts as: the one a new pipe of it belongs to.
/// It writes nothing and needs no unsafe call.
#[cfg(unix)]
fn user() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    let (end, _other) = std::io::pipe().ok()?;
    let end = std::fs::File::from(std::os::fd::OwnedFd::from(end));
    end.metadata().ok().map(|meta| meta.uid())
}

/// The strings of the list that `PASSED` has in the outer object of `text`,
/// and `None` without the key. Nothing else is read here: the provider checks
/// the file as a whole. A built program has no JSON reader unless it asks.
fn listed(text: &str) -> Result<Option<Vec<&str>>, ()> {
    // Strings without their quotes, and every other character but space.
    let mut parts = Vec::new();
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        if c == '"' {
            let end = loop {
                match chars.next() {
                    Some((end, '"')) => break end,
                    Some((_, '\\')) => {
                        chars.next();
                    }
                    Some(_) => {}
                    None => return Ok(None),
                }
            };
            parts.push((true, &text[at + 1..end]));
        } else if !c.is_ascii_whitespace() {
            parts.push((false, &text[at..at + c.len_utf8()]));
        }
    }
    let mut depth = 0_i32;
    let mut found = None;
    for (i, &part) in parts.iter().enumerate() {
        match part {
            (false, "{" | "[") => depth += 1,
            (false, "}" | "]") => depth -= 1,
            (true, PASSED) if depth == 1 && parts.get(i + 1) == Some(&(false, ":")) => {
                if found.is_some() {
                    return Err(());
                }
                found = Some(strings(&parts[i + 2..]).ok_or(())?);
            }
            _ => {}
        }
    }
    Ok(found)
}

/// The list of strings that `parts` starts with.
fn strings<'a>(parts: &[(bool, &'a str)]) -> Option<Vec<&'a str>> {
    let mut rest = parts.strip_prefix(&[(false, "[")])?;
    let mut all = Vec::new();
    while !matches!(rest.first(), Some((false, "]"))) {
        if !all.is_empty() {
            rest = rest.strip_prefix(&[(false, ",")])?;
        }
        let [(true, one), after @ ..] = rest else {
            return None;
        };
        all.push(*one);
        rest = after;
    }
    Some(all)
}

/// Upper case, digits and `_`. What steers KScript or loads code is no setting
/// of a service.
fn passable(name: &str) -> bool {
    name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && !["KSCRIPT_", "LD_", "DYLD_"]
            .iter()
            .any(|start| name.starts_with(start))
        && !["BASH_ENV", "GCONV_PATH", "OPENSSL_CONF"].contains(&name)
}

/// Tells a provider that the operator runs a migration, so it may make what a
/// program may not. A frame cannot say it, and no environment of a program or
/// a shell reaches a provider.
const OPERATOR: &str = "KSCRIPT_OPERATOR_MIGRATION";
static MIGRATES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// What changes the tables. The mark ends with the first of these that is
/// answered, and with anything else that is no `sql.status`.
const CHANGES: [&str; 4] = ["sql.apply", "sql.change", "sql.migrate", "sql.rollback"];
/// The next provider is started with `OPERATOR`, for one change of the tables.
/// Only the developer command that runs migrations says this.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn operator_migrates() {
    MIGRATES.store(true, Ordering::Relaxed);
}
/// The mark of a note: a field of a reply that is for that person and is no
/// value of it.
const NOTE: u32 = 1 << 30;

/// Notes of providers are shown from now on. A database can quote a row in
/// one, so only a developer command that somebody watches says this.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn show_notes() {
    SHOWN.store(true, Ordering::Relaxed);
}

/// One clean line of a note, if anybody is there to read it. A provider gets a
/// few of them and no more, whatever it sends.
#[cfg(all(feature = "host", feature = "ide"))]
fn say(note: &[u8]) {
    static SAID: AtomicUsize = AtomicUsize::new(0);
    if !SHOWN.load(Ordering::Relaxed) || SAID.fetch_add(1, Ordering::Relaxed) >= 8 {
        return;
    }
    let text = String::from_utf8_lossy(&note[..note.len().min(2000)]);
    let text: String = text.chars().take(500).collect();
    eprintln!("The provider says: {}", crate::terminal::clean(&text));
}

/// A program that runs shows no note.
#[cfg(not(all(feature = "host", feature = "ide")))]
fn say(_: &[u8]) {}

/// Set by a worker, built or not: Ctrl-C lets a running job finish, and the terminal
/// sends it to every program of the group, so the provider gets its own.
#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub(crate) static APART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg_attr(not(feature = "host"), allow(dead_code))]
fn apart(command: &mut Command) {
    if !APART.load(Ordering::Relaxed) {
        return;
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x200);
}

fn receive(output: &mut impl Read) -> Option<Vec<u8>> {
    let mut header = [0; 4];
    output.read_exact(&mut header).ok()?;
    let size = u32::from_le_bytes(header) as usize;
    if !(4..=MAX_FRAME).contains(&size) {
        return None;
    }
    let mut response = vec![0; size];
    output.read_exact(&mut response).ok()?;
    Some(response)
}

impl Channel {
    fn start(
        path: &Path,
        helper: Option<usize>,
        environment: Vec<(OsString, OsString)>,
        marked: bool,
    ) -> Checked<Self> {
        let permit = Permit::take(helper)?;
        Self::spawn(path, permit, environment, marked)
    }

    fn spawn(
        path: &Path,
        permit: Permit,
        environment: Vec<(OsString, OsString)>,
        marked: bool,
    ) -> Checked<Self> {
        let permit = Arc::new(permit);
        let mut command = Command::new(path);
        command
            .current_dir(path.parent().ok_or(IO)?)
            .env_clear()
            .envs(environment)
            .envs([crate::system::FRAMES])
            .env_remove(DEVELOPING)
            .env_remove(OPERATOR)
            .env_remove(WORKERS)
            .env_remove(PLAIN)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if SHOWN.load(Ordering::Relaxed) {
            command.env(DEVELOPING, "1");
        }
        let plain = PLAIN_HTTP
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(listed) = plain {
            for entry in listed.lines() {
                crate::runtime::report(format_args!(
                    "Warning: allowPlainHttp lets {entry} be asked without TLS. Anybody on the way can read and change what is sent."
                ));
            }
            command.env(PLAIN, listed);
        }
        if marked {
            command.env(OPERATOR, "1");
        }
        let workers = SERVING.load(Ordering::Relaxed);
        if workers > 0 {
            command.env(WORKERS, workers.to_string());
        }
        // A provider that a test build made reads the held time there.
        #[cfg(feature = "testing")]
        if let Some(file) = crate::system::clock_file() {
            command.env("KSCRIPT_TEST_CLOCK_FILE", file);
        }
        apart(&mut command);
        let mut child = crate::process::start(&mut command).map_err(|_| IO)?;
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let mut channel = Self::over(input, output, Some(child), permit)?;
        channel.marked = marked;
        Ok(channel)
    }

    /// Without a child the other end is the program that started this one.
    fn over(
        mut input: impl Write + Send + 'static,
        mut output: impl Read + Send + 'static,
        child: Option<Child>,
        permit: Arc<Permit>,
    ) -> Checked<Self> {
        let (requests, rx) = mpsc::channel::<Vec<u8>>();
        let (sent, expected) = mpsc::channel();
        let (tx, responses) = mpsc::channel();
        let held = Arc::clone(&permit);
        // One reply is read for each frame sent, never one more. Nobody can ask
        // the system whether a parent still runs, so there it reads on: the end
        // of the stream tells.
        let on = cfg!(feature = "own") && child.is_none();
        let reader = thread::Builder::new()
            .spawn(move || {
                let _permit = held;
                while on || expected.recv().is_ok() {
                    let Some(response) = receive(&mut output) else {
                        break;
                    };
                    if on && expected.recv().is_err() || tx.send(response).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| IO)?;
        let channel = Self {
            child,
            reader,
            permit: Arc::clone(&permit),
            requests,
            responses,
            known: None,
            id: 0,
            held: false,
            marked: false,
        };
        // At most one outstanding request, and a cancel behind it. A child
        // that never drains its stdin or stalls midway through a reply cannot
        // block the caller.
        thread::Builder::new()
            .spawn(move || {
                let _permit = permit;
                for request in rx {
                    if input
                        .write_all(&request)
                        .and_then(|()| input.flush())
                        .is_err()
                        || sent.send(()).is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|_| IO)?;
        Ok(channel)
    }

    fn ended(&mut self) -> bool {
        match &mut self.child {
            Some(child) => !matches!(child.try_wait(), Ok(None)),
            None => self.reader.is_finished(),
        }
    }

    // The writing thread frees it.
    fn send(&self, request: Vec<u8>) -> Checked<()> {
        crate::memory::sent(request.capacity());
        self.requests.send(request).map_err(|_| IO)
    }

    fn exchange(&self, request: Vec<u8>, deadline: Instant) -> Checked<Reply> {
        if deadline <= Instant::now() {
            return Err(TIMEOUT);
        }
        self.send(request)?;
        self.reply(deadline)
    }

    fn reply(&self, deadline: Instant) -> Checked<Reply> {
        let reply = crate::system::receive(&self.responses, deadline)?.ok_or(IO)?;
        // The reading thread made it.
        crate::memory::received(reply.capacity());
        decode(&reply)
    }

    /// As `reply`. A helper thread that is told to stop gives up early, which
    /// its caller handles as a deadline.
    fn answer(&self, deadline: Instant) -> Checked<Reply> {
        if !crate::ahead::helping() {
            return self.reply(deadline);
        }
        loop {
            if crate::ahead::stopped() {
                return Err(TIMEOUT);
            }
            let next = deadline.min(Instant::now() + POLL);
            match self.reply(next) {
                Err(TIMEOUT) if next < deadline => {}
                other => return other,
            }
        }
    }

    /// Learns what the provider can do. An older one knows no such operation
    /// and says so.
    fn features(&mut self, deadline: Instant) -> Checked<Known> {
        if let Some(known) = self.known {
            return Ok(known);
        }
        self.send(frame(&["features"], &[], None)?)?;
        let reply = self.answer(deadline)?;
        let known = Known {
            stops: lists(&reply, WITHIN),
            bytes: lists(&reply, BYTES),
            streams: lists(&reply, STREAM),
        };
        self.known = Some(known);
        Ok(known)
    }

    /// Sends a read once. The error is final: nothing is sent again. The flag
    /// says whether the provider is still in step and can be kept.
    fn read(&mut self, fields: &[u8], deadline: Instant) -> Kept<Reply> {
        let lost = |code| (code, false);
        if !self.features(deadline).map_err(lost)?.stops {
            let request = frame(&[READ], fields, None).map_err(lost)?;
            if deadline <= Instant::now() {
                return Err(lost(TIMEOUT));
            }
            self.send(request).map_err(lost)?;
            return self.answer(deadline).map_err(lost);
        }
        let (id, left) = self.next(deadline);
        // Nothing was sent, so the provider is still in step.
        let request =
            frame(&[WITHIN, &id, &left, READ], fields, None).map_err(|code| (code, true))?;
        if deadline <= Instant::now() {
            return Err((TIMEOUT, true));
        }
        self.send(request).map_err(lost)?;
        match self.answer(deadline) {
            Err(TIMEOUT) => Err((TIMEOUT, self.cancel(&id))),
            other => other.map_err(lost),
        }
    }

    /// A new id, and the milliseconds left. Rounded up: the provider must not
    /// end what the host still awaits.
    fn next(&mut self, deadline: Instant) -> (String, String) {
        self.id += 1;
        let left = deadline.saturating_duration_since(Instant::now());
        (self.id.to_string(), (left.as_millis() + 1).to_string())
    }

    /// An answer in parts, each given to `keep` before the next is asked for.
    /// True if it had any and all of them were kept. The flag of an error is
    /// that of `read`.
    fn stream(
        &mut self,
        fields: &[u8],
        deadline: Instant,
        keep: &mut dyn FnMut(&[u8]) -> Checked<()>,
    ) -> Kept<(Reply, bool)> {
        let lost = |code| (code, false);
        let (id, left) = self.next(deadline);
        let request = frame(&[STREAM, &id, &left], fields, None).map_err(|code| (code, true))?;
        self.send(request).map_err(lost)?;
        // The origin has all the time there is to begin its answer.
        let (reply, mut part) = self.part(&id, deadline)?;
        let begun = part.is_some();
        while let Some(data) = part {
            if let Err(code) = keep(&data).and_then(|()| crate::system::check(deadline)) {
                return Err((code, self.stop(&id)));
            }
            let request = frame(&["next", &id], &[], None).map_err(lost)?;
            self.send(request).map_err(lost)?;
            let (next, more) = self.part(&id, deadline.min(Instant::now() + PART))?;
            if matches!(&next, Reply::Provider(code, _, _) if !code.is_empty()) {
                return Ok((next, false));
            }
            part = more;
        }
        Ok((reply, begun))
    }

    /// One reply, and the bytes behind it.
    fn part(&self, id: &str, until: Instant) -> Kept<(Reply, Option<Vec<u8>>)> {
        match self.reply(until) {
            Ok(Reply::Provider(code, values, part)) => {
                Ok((Reply::Provider(code, values, None), part))
            }
            Ok(_) => Err((IO, false)),
            Err(TIMEOUT) => Err((TIMEOUT, self.cancel(id))),
            Err(code) => Err((code, false)),
        }
    }

    /// True once a cancel of parts nobody waits for is answered.
    fn stop(&self, id: &str) -> bool {
        let until = Instant::now() + GRACE;
        frame(&["cancel", id], &[], None)
            .and_then(|request| self.exchange(request, until))
            .is_ok()
    }

    /// True once both the read and the cancel are answered, whatever they say.
    fn cancel(&self, id: &str) -> bool {
        let until = Instant::now() + GRACE;
        frame(&["cancel", id], &[], None)
            .and_then(|request| self.exchange(request, until))
            .and_then(|_| self.reply(until))
            .is_ok()
    }
}

/// What the provider says about itself when a site starts: at most 8 lines of
/// 200 characters of printable ASCII, so nothing can draw on a terminal. `None`
/// if it gave no answer, which is not the same as nothing to say. A provider
/// that knows no `features` answers with a code, and has nothing to say.
pub(crate) fn notices(path: &Path) -> Option<Vec<String>> {
    notices_within(path, Duration::from_secs(30))
}

fn notices_within(path: &Path, time: Duration) -> Option<Vec<String>> {
    let asked = || -> Checked<Reply> {
        let channel = Channel::spawn(path, Permit(None), Vec::new(), false)?;
        // It may ignore the end of its input, so a stop of the site ends it.
        let child = channel.child.as_ref();
        let _tied = child.map(|child| crate::meter::orphan::tie(child.id()));
        channel.send(frame(&["features"], &[], None)?)?;
        channel.answer(Instant::now() + time)
    };
    let Ok(Reply::Provider(_, values, _)) = asked() else {
        return None;
    };
    let lines = values.iter().filter_map(|value| value.strip_prefix(SAY));
    let lines = lines.take(8);
    Some(
        lines
            .map(|line| printable(&line.chars().take(200).collect::<String>()))
            .collect(),
    )
}

/// Text for one line of a log, whatever it came from.
pub(crate) fn printable(text: &str) -> String {
    let plain = |c: char| match c {
        ' '..='~' => c,
        _ => '?',
    };
    text.chars().map(plain).collect()
}

/// The size, the leading fields, then fields already encoded and bytes.
fn frame(first: &[&str], fields: &[u8], data: Option<&[u8]>) -> Checked<Vec<u8>> {
    let mut request = vec![0; 4];
    for text in first {
        put(&mut request, text);
    }
    request.extend_from_slice(fields);
    if let Some(data) = data {
        request.extend_from_slice(&(data.len() as u32 | MARK).to_le_bytes());
        request.extend_from_slice(data);
    }
    let size = request.len() - 4;
    if size > data.map_or(MAX_BYTES, |_| MAX_FRAME) {
        return Err(LIMIT);
    }
    request[..4].copy_from_slice(&(size as u32).to_le_bytes());
    Ok(request)
}

fn put(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}

fn lists(reply: &Reply, feature: &str) -> bool {
    matches!(reply, Reply::Provider(_, values, _) if values.iter().any(|value| value == feature))
}

/// The next field, and whether it holds bytes.
fn part<'a>(bytes: &mut &'a [u8]) -> Checked<(&'a [u8], bool)> {
    let (prefix, rest) = bytes.split_first_chunk::<4>().ok_or(IO)?;
    let size = u32::from_le_bytes(*prefix);
    let (field, tail) = rest.split_at_checked((size & !MARK) as usize).ok_or(IO)?;
    *bytes = tail;
    Ok((field, size & MARK != 0))
}

fn field<'a>(bytes: &mut &'a [u8]) -> Checked<&'a str> {
    match part(bytes)? {
        (text, false) => std::str::from_utf8(text).map_err(|_| IO),
        _ => Err(IO),
    }
}

fn decode(mut bytes: &[u8]) -> Checked<Reply> {
    let size = bytes.len();
    let code = field(&mut bytes)?;
    if code.len() > 64
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || (!code.is_empty() && !bytes.is_empty())
    {
        return Err(IO);
    }
    let mut values = vec![];
    while !bytes.is_empty() {
        if let Some((prefix, rest)) = bytes.split_first_chunk::<4>()
            && u32::from_le_bytes(*prefix) & (MARK | NOTE) == NOTE
        {
            let size = (u32::from_le_bytes(*prefix) & !NOTE) as usize;
            let (note, tail) = rest.split_at_checked(size).ok_or(IO)?;
            say(note);
            bytes = tail;
            continue;
        }
        if values.len() == MAX_FIELDS {
            return Err(LIMIT);
        }
        match part(&mut bytes)? {
            (text, false) => {
                let text = std::str::from_utf8(text).map_err(|_| IO)?;
                values.push(text.to_owned());
            }
            (data, true) if bytes.is_empty() && data.len() <= MAX_BYTES => {
                return Ok(Reply::Provider(code.into(), values, Some(data.to_vec())));
            }
            _ => return Err(IO),
        }
    }
    // Only bytes make a frame larger than that.
    if size > MAX_BYTES {
        return Err(IO);
    }
    Ok(Reply::Provider(code.to_owned(), values, None))
}

// The provider operations that only read, by exact name. The host cannot tell
// whether SQL text writes: the provider must run a marked query read-only.
fn reads(fields: &[Val]) -> bool {
    let text = |index: usize| match fields.get(index) {
        Some(Val::Str(text)) => &**text,
        _ => "",
    };
    match text(0) {
        "sql.query" | "http.wait" => true,
        // A listed database, which `allowed` asks of every frame.
        "sql.on" => text(2) == "sql.query",
        "http.request" | "http.requestBytes" | "http.start" => matches!(text(1), "GET" | "HEAD"),
        _ => false,
    }
}

/// Whether a call opens a transaction, also when the program writes the mark.
fn begins(fields: &[Val]) -> bool {
    matches!(fields.first(), Some(Val::Str(op)) if matches!(&**op, "sql.begin" | HELD))
}

/// Whether a program may send this frame. `sql.on` reaches only a database
/// that the application lists, and the host refuses its own words.
fn allowed(args: &Val, databases: &str) -> Checked<()> {
    let Val::List(fields) = args else {
        return Ok(());
    };
    let text = |at: usize| match fields.get(at) {
        Some(Val::Str(text)) => Some(&**text),
        _ => None,
    };
    match text(0) {
        Some("within" | "stream") => Err("KS_GRANT"),
        Some("sql.on") => match text(1) {
            Some(name)
                if databases
                    .split(',')
                    .any(|listed| listed == name && !name.is_empty()) =>
            {
                Ok(())
            }
            _ => Err("KS_GRANT"),
        },
        _ => Ok(()),
    }
}

/// The text fields of a call, with room for `beside` others in the frame.
fn encode(args: &Val, beside: usize) -> Checked<(&[Val], Vec<u8>)> {
    let Val::List(fields) = args else {
        return Err("KS_TYPE");
    };
    Ok((fields, texts(fields, beside)?))
}

fn texts(fields: &[Val], beside: usize) -> Checked<Vec<u8>> {
    if fields.is_empty() || fields.len() + beside > MAX_FIELDS {
        return Err(LIMIT);
    }
    let mut encoded = Vec::new();
    for value in fields.iter() {
        let Val::Str(s) = value else {
            return Err("KS_TYPE");
        };
        if encoded.len() + 4 + s.len() > MAX_BYTES {
            return Err(LIMIT);
        }
        put(&mut encoded, s);
    }
    Ok(encoded)
}

fn lacking() -> Reply {
    Reply::Provider(LACKS.into(), vec![], None)
}

#[derive(Default)]
pub struct Service {
    channel: Option<Channel>,
    /// For a helper thread: the workers of the process, and the provider the
    /// channel leads to.
    helper: Option<(usize, PathBuf)>,
    /// A test has a mark of its own.
    mark: Option<&'static std::sync::atomic::AtomicBool>,
    /// The further databases that the program lists, with commas between.
    databases: String,
}
impl Service {
    fn mark(&self) -> &'static std::sync::atomic::AtomicBool {
        self.mark.unwrap_or(&MIGRATES)
    }

    pub fn list(&mut self, databases: &str) {
        if self.databases != databases {
            databases.clone_into(&mut self.databases);
        }
    }

    pub fn help(&mut self, workers: usize) {
        let path = self.helper.take().map(|(_, path)| path);
        self.helper = Some((workers, path.unwrap_or_default()));
    }

    /// The run or request is over. What it left open must not become part of
    /// the next one, so a provider that does not answer goes.
    pub fn done(&mut self) {
        let Some(channel) = self.channel.as_mut().filter(|channel| channel.held) else {
            return;
        };
        channel.held = false;
        let told = frame(&["done"], &[], None)
            .and_then(|request| channel.exchange(request, Instant::now() + GRACE));
        if told.is_err() {
            self.channel = None;
        }
    }

    /// Whether a helper thread has a provider that answers. Asked before it
    /// claims a read, so one that cannot start is never the block's answer.
    /// What is not a read starts nothing: `call` refuses it.
    pub fn ready(&mut self, path: &Path, args: &[Val], deadline: Instant) -> bool {
        if !matches!(args, [Val::List(fields)] if reads(fields)) {
            return true;
        }
        let Some((workers, open)) = &mut self.helper else {
            return true;
        };
        if open != path {
            self.channel = None;
            *open = path.to_owned();
        }
        // It may have ended since the last block.
        if self.channel.as_mut().is_some_and(Channel::ended) {
            self.channel = None;
        }
        if self.channel.is_none() {
            self.channel = Channel::start(path, Some(*workers), passed(path), false).ok();
        }
        let answers = self
            .channel
            .as_mut()
            .is_some_and(|channel| channel.features(deadline).is_ok());
        if !answers {
            self.channel = None;
        }
        answers
    }

    /// With `read`, only an operation known to read is sent, marked as one.
    pub fn call(
        &mut self,
        path: &Path,
        args: &Val,
        read: bool,
        deadline: Instant,
    ) -> Checked<Reply> {
        // The provider counts the fields in front of a read too.
        if read && matches!(args, Val::List(fields) if !reads(fields)) {
            return Err("KS_READ_ONLY");
        }
        let op = match args {
            Val::List(fields) => {
                let text = |at: usize| match fields.get(at) {
                    Some(Val::Str(text)) => Some(&**text),
                    _ => None,
                };
                // Behind the name of a further database.
                match text(0) {
                    Some("sql.on") => text(2),
                    op => op,
                }
            }
            _ => None,
        };
        let changes = op.is_some_and(|op| CHANGES.contains(&op));
        // Such as the first row that a seeder saves.
        if !changes && op != Some("sql.status") {
            self.mark().store(false, Ordering::Relaxed);
        }
        allowed(args, &self.databases)?;
        let begins = matches!(args, Val::List(fields) if begins(fields));
        let (fields, encoded) = encode(args, if read { 4 } else { usize::from(begins) })?;
        let bytes = matches!(fields.first(), Some(Val::Str(op)) if &**op == "http.requestBytes");
        let reply = self.with(path, deadline, |channel| {
            if bytes
                && !channel
                    .features(deadline)
                    .map_err(|code| (code, false))?
                    .bytes
            {
                return Ok(lacking());
            }
            if read {
                return channel.read(&encoded, deadline);
            }
            let mark: &[&str] = if begins { &[HELD] } else { &[] };
            channel.held |= begins;
            frame(mark, &encoded, None)
                .and_then(|request| channel.exchange(request, deadline))
                .map_err(|code| (code, false))
        });
        if changes && self.mark().swap(false, Ordering::Relaxed) {
            self.channel = None;
        }
        reply
    }

    /// A call that ends with bytes. A provider that does not know them gets
    /// nothing.
    pub fn call_bytes(
        &mut self,
        path: &Path,
        args: &Val,
        data: &[u8],
        deadline: Instant,
    ) -> Checked<Reply> {
        allowed(args, &self.databases)?;
        let (fields, encoded) = encode(args, 1)?;
        self.mark().store(false, Ordering::Relaxed);
        self.with(path, deadline, |channel| {
            let lost = |code| (code, false);
            channel.held |= begins(fields);
            if !channel.features(deadline).map_err(lost)?.bytes {
                return Ok(lacking());
            }
            let request = frame(&[], &encoded, Some(data)).map_err(|code| (code, true))?;
            channel.exchange(request, deadline).map_err(lost)
        })
    }

    /// Gives the parts of a large answer to `keep`. True if it had any and
    /// all of them were kept.
    pub fn fetch(
        &mut self,
        path: &Path,
        args: &Val,
        deadline: Instant,
        keep: &mut dyn FnMut(&[u8]) -> Checked<()>,
    ) -> Checked<(Reply, bool)> {
        allowed(args, &self.databases)?;
        let (_, encoded) = encode(args, 3)?;
        self.mark().store(false, Ordering::Relaxed);
        self.with(path, deadline, |channel| {
            if !channel
                .features(deadline)
                .map_err(|code| (code, false))?
                .streams
            {
                return Ok((lacking(), false));
            }
            channel.stream(&encoded, deadline, keep)
        })
    }

    /// A call of a library's own program: see `own.rs`. Without a path that is
    /// the one that started this program. The last field can hold
    /// bytes. What is too large is not sent, and the program goes on.
    #[allow(dead_code)]
    pub fn own(
        &mut self,
        path: Option<&Path>,
        environment: fn() -> Vec<(OsString, OsString)>,
        args: &Val,
        deadline: Instant,
    ) -> Checked<Reply> {
        let Val::List(fields) = args else {
            return Err("KS_TYPE");
        };
        let (fields, data) = match &fields[..] {
            [fields @ .., Val::Bytes(data)] => (fields, Some(&data[..])),
            fields => (fields, None),
        };
        let request = frame(&[], &texts(fields, 1)?, data)?;
        if self.channel.is_none() {
            self.channel = Some(match path {
                Some(path) => Channel::start(path, None, environment(), false)?,
                #[cfg(feature = "own")]
                None => {
                    let permit = Arc::new(Permit::take(None)?);
                    Channel::over(std::io::stdout(), std::io::stdin(), None, permit)?
                }
                #[cfg(not(feature = "own"))]
                None => return Err(IO),
            });
        }
        let answer = self.channel.as_ref().unwrap().exchange(request, deadline);
        answer.inspect_err(|_| self.channel = None)
    }

    /// Whether the program it led to is not running any more.
    #[allow(dead_code)]
    pub fn ended(&mut self) -> bool {
        self.channel.as_mut().is_none_or(Channel::ended)
    }

    /// Runs one exchange, and ends a provider that is no longer in step.
    fn with<T>(
        &mut self,
        path: &Path,
        deadline: Instant,
        run: impl FnOnce(&mut Channel) -> Kept<T>,
    ) -> Checked<T> {
        if deadline <= Instant::now() {
            return Err(TIMEOUT);
        }
        let marked = self.mark().load(Ordering::Relaxed);
        if self.channel.as_ref().is_some_and(|c| c.marked && !marked) {
            self.channel = None;
        }
        if self.channel.is_none() {
            let helper = self.helper.as_ref().map(|(workers, _)| *workers);
            let marked = marked && helper.is_none();
            self.channel = Some(Channel::start(path, helper, passed(path), marked)?);
        }
        let channel = self.channel.as_mut().unwrap();
        run(channel).map_err(|(code, keep)| {
            if !keep {
                self.channel = None;
            }
            code
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::Shared;
    use std::io::Cursor;

    #[test]
    fn malformed_or_oversized_replies_fail_closed() {
        for bytes in [
            vec![],
            vec![3, 0, 0, 0],
            vec![0xff; 4],
            vec![5, 0, 0, 0, 0, 0, 0, 0],
        ] {
            assert!(receive(&mut Cursor::new(bytes)).is_none());
        }
        for bytes in [
            vec![0, 0, 0, 0, 1],
            vec![0, 0, 0, 0, 1, 0, 0, 0, 0xff],
            vec![1, 0, 0, 0, b' '],
            vec![1, 0, 0, 0, b'e', 0, 0, 0, 0],
        ] {
            assert!(matches!(decode(&bytes), Err(IO)));
        }
        // Bytes only at the end, whole, and never beside an error.
        for bytes in [
            &[1, 0, 0, 128, 9][..],
            &[0, 0, 0, 0, 1, 0, 0, 128, 9, 0, 0, 0, 0],
            &[0, 0, 0, 0, 2, 0, 0, 128, 9],
            &[1, 0, 0, 0, b'e', 1, 0, 0, 128, 9],
        ] {
            assert!(matches!(decode(bytes), Err(IO)));
        }
        let full = |size: usize, mark: u32| {
            let head = [0, size as u32 | mark].map(u32::to_le_bytes).concat();
            decode(&[head, vec![b'a'; size]].concat())
        };
        assert!(full(MAX_BYTES - 8, 0).is_ok());
        assert!(matches!(full(MAX_BYTES - 7, 0), Err(IO)));
        assert!(matches!(
            full(MAX_BYTES, MARK),
            Ok(Reply::Provider(_, _, Some(data))) if data.len() == MAX_BYTES
        ));
        assert!(matches!(full(MAX_BYTES + 1, MARK), Err(IO)));
        assert!(matches!(decode(&vec![0; (MAX_FIELDS + 2) * 4]), Err(LIMIT)));
        assert!(decode(&[0; 8]).is_ok());
        assert!(decode(&[1, 0, 0, 0, b'e']).is_ok());
    }

    #[test]
    fn only_listed_operations_are_reads() {
        let fields = |all: &[&str]| {
            all.iter()
                .map(|s| Val::Str((*s).into()))
                .collect::<Vec<_>>()
        };
        for read in [
            &["sql.query", "SELECT 1", "0"][..],
            &["sql.on", "reports", "sql.query", "SELECT 1", "0"],
            &["http.request", "GET", "https://a.test"],
            &["http.request", "HEAD", "https://a.test"],
            &["http.requestBytes", "GET", "https://a.test"],
            &["http.start", "GET", "https://a.test"],
            &["http.wait", "x", "0"],
        ] {
            assert!(reads(&fields(read)), "{read:?}");
        }
        for other in [
            &[][..],
            &[""],
            &["read"],
            &["read", "sql.query"],
            &["SQL.QUERY"],
            &[" sql.query"],
            &["sql.query "],
            &["sql.query\0"],
            &["sql.execute"],
            &["sql.on", "reports", "sql.execute"],
            &["sql.on", "reports", "sql.executeReturning"],
            &["sql.on", "sql.query"],
            &["sql.transaction"],
            &["sql.migrate"],
            &["http.request"],
            &["http.request", "get"],
            &["http.request", "POST", "GET"],
            &["http.request", "DELETE"],
            &["http.request", "OPTIONS"],
            &["http.jsonString"],
            &["http.requestBytes", "POST"],
            &["http.start", "POST"],
            &["http.download", "GET"],
            &["stream", "1", "9", "http.download"],
            &["auth.user"],
            &["queue.claim"],
        ] {
            assert!(!reads(&fields(other)), "{other:?}");
        }
        assert!(!reads(&[Val::Null, Val::Str("sql.query".into())]));
    }

    #[cfg(unix)]
    #[test]
    fn a_provider_is_marked_for_one_change_of_the_tables() {
        const SAYS: &str = r#"#!/bin/sh
echo "${KSCRIPT_OPERATOR_MIGRATION-unset}" >> starts
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    printf '\004\000\000\000\000\000\000\000'
done
"#;
        static OWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let provider = Stoppable::with("mark", SAYS);
        let path = provider.0.join("provider");
        let deadline = || Instant::now() + Duration::from_secs(30);
        // The marks of the providers that these operations started.
        let marks = |operations: &[&str]| {
            OWN.store(true, Ordering::Relaxed);
            let _ = std::fs::remove_file(provider.0.join("starts"));
            let mut service = Service {
                mark: Some(&OWN),
                ..Default::default()
            };
            for op in operations {
                let args = Val::List(Shared::new(vec![Val::Str((*op).into())]));
                assert!(service.call(&path, &args, false, deadline()).is_ok());
            }
            let starts = std::fs::read_to_string(provider.0.join("starts")).unwrap();
            starts.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        assert_eq!(marks(&["sql.status", "sql.status", "sql.apply"]), "1");
        // What comes after the change, such as a seeder, has no mark.
        for change in CHANGES {
            assert_eq!(
                marks(&["sql.status", change, change]),
                "1 unset",
                "{change}"
            );
        }
        // Nor has a seeder when nothing had to change.
        assert_eq!(
            marks(&["sql.status", "sql.execute", "sql.apply"]),
            "1 unset"
        );
        assert_eq!(marks(&["sql.query"]), "unset");

        // Not even a list of the host's own can carry it.
        let _ = std::fs::remove_file(provider.0.join("starts"));
        let claim = vec![(OPERATOR.into(), "1".into())];
        let channel = Channel::start(&path, None, claim, false).unwrap();
        let request = frame(&["done"], &[], None).unwrap();
        assert!(channel.exchange(request, deadline()).is_ok());
        let starts = std::fs::read_to_string(provider.0.join("starts")).unwrap();
        assert_eq!(starts, "unset\n");
    }

    // Nothing starts: the path does not exist, so an attempt would be KS_SERVICE.
    #[test]
    fn an_operation_that_is_not_a_read_never_reaches_the_provider() {
        let mut service = Service::default();
        let mut call = |field: Val, read| {
            let args = Val::List(Shared::new(vec![field]));
            let deadline = Instant::now() + Duration::from_secs(30);
            service.call(Path::new("/missing/provider"), &args, read, deadline)
        };
        let text = |s: &str| Val::Str(s.into());
        assert!(matches!(
            call(text("sql.execute"), true),
            Err("KS_READ_ONLY")
        ));
        assert!(matches!(call(Val::Null, true), Err("KS_READ_ONLY")));
        assert!(matches!(call(text("sql.query"), true), Err(IO)));
        assert!(matches!(call(text("sql.execute"), false), Err(IO)));
    }

    /// Keeps the frames it gets. Never answers a field `slow` before a cancel,
    /// and then as `MODE` says.
    #[cfg(unix)]
    const STOPPABLE: &str = r#"#!/bin/sh
echo start >> starts
empty() { printf '\004\000\000\000\000\000\000\000'; }
failed() { printf '\015\000\000\000\011\000\000\000cancelled'; }
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" of=last 2>/dev/null
    cat last >> frames
    case "$(tr -d '\000-\037' < last)" in
    features)
        if [ MODE = old ]; then
            printf '\015\000\000\000\011\000\000\000operation'
        else
            printf '\016\000\000\000\000\000\000\000\006\000\000\000within'
        fi ;;
    cancel*)
        case MODE in
        both) failed; empty ;;
        one) failed ;;
        broken) failed; printf '\001\000\000\000x' ;;
        esac ;;
    *slow*) ;;
    done) [ -e silent ] || empty ;;
    *) empty ;;
    esac
done
"#;

    #[cfg(unix)]
    struct Stoppable(std::path::PathBuf);
    #[cfg(unix)]
    impl Drop for Stoppable {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[cfg(unix)]
    impl Stoppable {
        fn new(mode: &str) -> Self {
            Self::with(mode, &STOPPABLE.replace("MODE", mode))
        }

        fn with(mode: &str, script: &str) -> Self {
            use std::{fs, os::unix::fs::PermissionsExt};
            let name = format!("service-stop-{mode}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            fs::create_dir(&root).unwrap();
            let path = root.join("provider");
            fs::write(&path, script).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            Self(root)
        }

        fn read(&self, service: &mut Service, text: &str, budget: Duration) -> Checked<Reply> {
            let fields = ["sql.query", text].map(|s| Val::Str(s.into()));
            let args = Val::List(Shared::new(fields.to_vec()));
            let deadline = Instant::now() + budget;
            service.call(&self.0.join("provider"), &args, true, deadline)
        }

        fn starts(&self) -> usize {
            let starts = std::fs::read_to_string(self.0.join("starts")).unwrap();
            starts.lines().count()
        }

        /// The fields of every frame, with the time left out.
        fn frames(&self) -> Vec<String> {
            let bytes = std::fs::read(self.0.join("frames")).unwrap();
            let (mut rest, mut all) = (&bytes[..], vec![]);
            while !rest.is_empty() {
                all.push(field(&mut rest).unwrap().to_owned());
            }
            for index in 0..all.len() {
                if all[index] == WITHIN {
                    let left: u64 = all[index + 2].parse().unwrap();
                    assert!((1..=30_001).contains(&left), "{left}");
                    all[index + 2] = "ms".into();
                }
            }
            all
        }
    }

    #[cfg(unix)]
    const PATIENT: Duration = Duration::from_secs(30);
    #[cfg(unix)]
    const SHORT: Duration = Duration::from_millis(500);

    #[cfg(unix)]
    #[test]
    fn a_stopped_read_keeps_the_provider_and_is_not_sent_again() {
        let provider = Stoppable::new("both");
        let mut service = Service::default();
        assert!(provider.read(&mut service, "fast", PATIENT).is_ok());
        let slow = provider.read(&mut service, "slow", SHORT);
        assert!(matches!(slow, Err(TIMEOUT)));
        assert!(service.channel.is_some());
        // The answers to the stopped read are not taken for this one's.
        assert!(matches!(
            provider.read(&mut service, "after", PATIENT),
            Ok(Reply::Provider(code, ..)) if code.is_empty()
        ));
        assert_eq!(provider.starts(), 1);
        assert_eq!(
            provider.frames().join(" "),
            "features within 1 ms read sql.query fast within 2 ms read sql.query slow \
             cancel 2 within 3 ms read sql.query after"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_run_that_began_a_transaction_says_when_it_is_over() {
        let provider = Stoppable::new("held");
        let mut service = Service::default();
        let write = |service: &mut Service, fields: &[&str]| {
            let fields = fields.iter().map(|s| Val::Str((*s).into())).collect();
            let args = Val::List(Shared::new(fields));
            let path = provider.0.join("provider");
            service.call(&path, &args, false, Instant::now() + PATIENT)
        };
        // Nothing to end, and nothing starts for it.
        service.done();
        assert!(service.channel.is_none());
        assert!(write(&mut service, &["sql.execute", "one"]).is_ok());
        service.done();
        assert!(write(&mut service, &["sql.begin", "5000"]).is_ok());
        assert!(write(&mut service, &["sql.execute", "two"]).is_ok());
        service.done();
        service.done();
        // The mark is the host's own word.
        assert!(write(&mut service, &["held", "sql.begin"]).is_ok());
        service.done();
        assert_eq!(
            provider.frames().join(" "),
            "sql.execute one held sql.begin 5000 sql.execute two done held held sql.begin done"
        );
        assert_eq!(provider.starts(), 1);
        // One that does not answer is stopped, and its transaction with it.
        assert!(write(&mut service, &["sql.begin", "5000"]).is_ok());
        std::fs::write(provider.0.join("silent"), "").unwrap();
        service.done();
        assert!(service.channel.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn an_unacknowledged_cancel_stops_the_provider() {
        for mode in ["none", "one", "broken"] {
            let provider = Stoppable::new(mode);
            let mut service = Service::default();
            assert!(provider.read(&mut service, "fast", PATIENT).is_ok());
            let start = Instant::now();
            let slow = provider.read(&mut service, "slow", SHORT);
            assert!(matches!(slow, Err(TIMEOUT)), "{mode}");
            assert!(start.elapsed() < SHORT + GRACE + Duration::from_secs(2));
            assert!(service.channel.is_none(), "{mode}");
            assert!(provider.read(&mut service, "after", PATIENT).is_ok());
            assert_eq!(provider.starts(), 2, "{mode}");
            // A new process has its own ids and is asked again.
            assert_eq!(
                provider.frames().join(" "),
                "features within 1 ms read sql.query fast within 2 ms read sql.query slow \
                 cancel 2 features within 1 ms read sql.query after",
                "{mode}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_replaces_a_provider_that_ended_and_starts_none_for_a_write() {
        // The name is also its folder, and this one is no mode of the script.
        let provider = Stoppable::new("ended");
        let path = provider.0.join("provider");
        let args = |op: &str| [Val::List(Shared::new(vec![Val::Str(op.into())]))];
        let deadline = Instant::now() + PATIENT;
        let mut service = Service::default();
        service.help(1);
        assert!(service.ready(&path, &args("sql.execute"), deadline));
        assert!(service.channel.is_none());
        for starts in 1..=2 {
            assert!(service.ready(&path, &args("sql.query"), deadline));
            assert!(provider.read(&mut service, "fast", PATIENT).is_ok());
            assert_eq!(provider.starts(), starts);
            let child = service.channel.as_mut().and_then(|c| c.child.as_mut());
            let child = child.unwrap();
            child.kill().unwrap();
            child.wait().unwrap();
        }
        // Each worker's own provider comes first.
        let mut full = Service::default();
        full.help(MAX_ACTIVE);
        assert!(!full.ready(&path, &args("sql.query"), deadline));
    }

    // A program that a provider leaves behind on its pipe keeps the place, so
    // a failing provider cannot fill the machine. Its end gives the place back.
    #[cfg(unix)]
    #[test]
    fn what_providers_leave_behind_counts_towards_the_limit() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let name = format!("service-places-{}", std::process::id());
        let root = Stoppable(std::env::temp_dir().join(name));
        let (hold, provider) = (root.0.join("hold"), root.0.join("provider"));
        fs::create_dir_all(&hold).unwrap();
        // It answers its first request only, after the other program started
        // with both pipes.
        fs::write(
            &provider,
            "#!/bin/sh\necho > hold/$$\nexec 3<&0\nwhile [ -e hold ]; do sleep 0.05; done &\n\
             read -r ignored\nprintf '\\004\\0\\0\\0\\0\\0\\0\\0'\nread -r ignored\n",
        )
        .unwrap();
        fs::set_permissions(&provider, fs::Permissions::from_mode(0o700)).unwrap();
        let args = Val::List(Shared::new(vec![Val::Str("x\n".into())]));
        // Starts one and drops it with a request that it does not answer.
        let start = || {
            let mut service = Service::default();
            service.call(&provider, &args, false, Instant::now() + PATIENT)?;
            service.channel.unwrap().send(frame(&["x"], &[], None)?)
        };
        let started = || fs::read_dir(&hold).unwrap().count();
        while start() != Err(LIMIT) {
            assert!(started() <= 32);
        }
        // Under `cargo test` the tests beside this one take a few places too.
        assert!(started() > 24);
        fs::remove_dir_all(&hold).unwrap();
        let end = Instant::now() + PATIENT;
        while start() == Err(LIMIT) {
            assert!(Instant::now() < end);
            thread::sleep(POLL);
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_older_provider_gets_only_the_mark_and_is_stopped_at_the_deadline() {
        let provider = Stoppable::new("old");
        let mut service = Service::default();
        for text in ["one", "two"] {
            assert!(provider.read(&mut service, text, PATIENT).is_ok());
        }
        let slow = provider.read(&mut service, "slow", SHORT);
        assert!(matches!(slow, Err(TIMEOUT)));
        assert!(service.channel.is_none());
        assert_eq!(
            provider.frames().join(" "),
            "features read sql.query one read sql.query two read sql.query slow"
        );
    }

    /// Gives a file in two parts and then the end, or as the address says.
    #[cfg(unix)]
    const PARTS: &str = r#"#!/bin/sh
echo start >> starts
next=0
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" of=last 2>/dev/null
    text=$(tr -d '\000-\037\200-\377' < last)
    echo "$text" >> seen
    case "$text" in
    features) printf '\027\000\000\000\000\000\000\000\005\000\000\000bytes\006\000\000\000stream' ;;
    stream*missing) printf '\017\000\000\000\000\000\000\000\003\000\000\000404\000\000\000\000' ;;
    stream*)
        next=0 path=$text
        printf '\026\000\000\000\000\000\000\000\003\000\000\000200\000\000\000\000\003\000\000\200a\377c' ;;
    next*)
        next=$((next + 1))
        case "$path$next" in
        *broken1) printf '\013\000\000\000\007\000\000\000network' ;;
        *1) printf '\012\000\000\000\000\000\000\000\002\000\000\200de' ;;
        *) printf '\004\000\000\000\000\000\000\000' ;;
        esac ;;
    *) printf '\011\000\000\000\000\000\000\000\001\000\000\200\377' ;;
    esac
done
"#;

    #[cfg(unix)]
    #[test]
    fn a_provider_says_its_notices_when_a_site_starts() {
        // `features` of 42 bytes: no error, "bytes" and "say:minimum\n8".
        let script = "#!/bin/sh\ndd bs=1 count=16 >/dev/null 2>&1\nprintf '\\037\\000\\000\\000\\000\\000\\000\\000\\005\\000\\000\\000bytes\\016\\000\\000\\000say:minimum\\n8!'\n";
        let provider = Stoppable::with("say", script);
        let said = notices(&provider.0.join("provider"));
        assert_eq!(said, Some(vec!["minimum?8!".to_owned()]));
        // No answer at all: no program, one that ends and one that is late.
        assert_eq!(notices(&provider.0.join("missing")), None);
        let ends = Stoppable::with("say-ends", "#!/bin/sh\nexit 1\n");
        assert_eq!(notices(&ends.0.join("provider")), None);
        // A late one is ended, also if it never looks at its input.
        let late = Stoppable::with("say-late", "#!/bin/sh\necho $$ > pid\nexec sleep 60\n");
        let short = Duration::from_secs(2);
        assert_eq!(notices_within(&late.0.join("provider"), short), None);
        let pid = std::fs::read_to_string(late.0.join("pid")).unwrap();
        let runs = || {
            let mut ask = Command::new("kill");
            ask.args(["-0", pid.trim()]).stderr(Stdio::null());
            ask.status().unwrap().success()
        };
        let until = Instant::now() + PATIENT;
        while runs() && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!runs());
    }

    #[cfg(unix)]
    #[test]
    fn a_large_answer_is_kept_part_by_part() {
        let provider = Stoppable::with("parts", PARTS);
        let path = provider.0.join("provider");
        let mut service = Service::default();
        let mut fetch = |name: &str, room: usize| {
            let fields = ["http.download", name].map(|s| Val::Str(s.into()));
            let args = Val::List(Shared::new(fields.to_vec()));
            let mut kept = Vec::new();
            let deadline = Instant::now() + PATIENT;
            let result = service.fetch(&path, &args, deadline, &mut |part| {
                if kept.len() + part.len() > room {
                    return Err("KS_IO");
                }
                kept.extend_from_slice(part);
                Ok(())
            });
            let result = result.map(|(reply, all)| match reply {
                Reply::Provider(code, values, None) => (code, values, all),
                _ => panic!("no bytes are left"),
            });
            (result, kept)
        };
        let values = |status: &str| vec![status.to_owned(), String::new()];
        let whole = Ok((String::new(), values("200"), true));
        assert_eq!(fetch("good", 9), (whole.clone(), b"a\xffcde".to_vec()));
        let missing = Ok((String::new(), values("404"), false));
        assert_eq!(fetch("missing", 9), (missing, vec![]));
        // An end that is no end keeps nothing of what came before.
        let (broken, _) = fetch("broken", 9);
        assert_eq!(broken, Ok(("network".into(), vec![], false)));
        // A full disk stops the other side, and the provider goes on.
        assert_eq!(fetch("good", 4).0, Err("KS_IO"));
        assert_eq!(fetch("good", 9), (whole, b"a\xffcde".to_vec()));
        assert_eq!(provider.starts(), 1);
        let seen = std::fs::read_to_string(provider.0.join("seen")).unwrap();
        let after: Vec<_> = seen.lines().skip_while(|line| *line != "cancel4").collect();
        assert_eq!(after.len(), 4, "{seen}");
    }

    #[cfg(unix)]
    #[test]
    fn a_provider_without_bytes_is_never_sent_any() {
        let old = Stoppable::with("older", &STOPPABLE.replace("MODE", "old"));
        let new = Stoppable::with("bytes", PARTS);
        let text = |s: &str| Val::Str(s.into());
        let args = |fields: &[Val]| Val::List(Shared::new(fields.to_vec()));
        let post = args(&[text("http.requestBytes"), text("POST")]);
        let get = args(&[text("http.requestBytes"), text("GET")]);
        let deadline = Instant::now() + PATIENT;
        let mut service = Service::default();
        let path = old.0.join("provider");
        let lacking = |reply| matches!(reply, Ok(Reply::Provider(code, _, None)) if code == LACKS);
        assert!(lacking(service.call_bytes(&path, &post, b"x", deadline)));
        assert!(lacking(service.call(&path, &post, false, deadline)));
        assert!(lacking(service.call(&path, &get, true, deadline)));
        let mut keep = |_: &[u8]| -> Checked<()> { panic!("nothing to keep") };
        let fetched = service.fetch(&path, &get, deadline, &mut keep);
        assert!(matches!(fetched, Ok((_, false))));
        assert_eq!(old.frames().join(" "), "features");

        let mut service = Service::default();
        let path = new.0.join("provider");
        for data in [vec![0xff; 3], vec![0; MAX_BYTES]] {
            let reply = service.call_bytes(&path, &post, &data, deadline);
            assert!(matches!(reply, Ok(Reply::Provider(_, _, Some(back))) if back == [0xff]));
        }
    }

    #[cfg(unix)]
    #[test]
    fn timeout_discards_channel_without_replay() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let root = std::env::temp_dir().join(format!("service-timeout-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let provider = root.join("provider");
        let log = root.join("starts");
        fs::write(
            &provider,
            r#"#!/bin/sh
if [ ! -e starts ]; then
    echo first > starts
    printf '\004\000\000\000\000\000\000\000'
    read -r ignored
else
    echo next >> starts
    printf '\004\000\000\000\000\000\000\000'
    read -r ignored
fi
"#,
        )
        .unwrap();
        fs::set_permissions(&provider, fs::Permissions::from_mode(0o700)).unwrap();
        let mut service = Service::default();
        let args = Val::List(Shared::new(vec![Val::Str("check".into())]));
        // Only the unanswered call has a short deadline. Answering once first
        // proves the child is running, so process startup cannot race it.
        let patient = || Instant::now() + Duration::from_secs(30);
        assert!(service.call(&provider, &args, false, patient()).is_ok());
        let start = Instant::now();
        assert!(matches!(
            service.call(&provider, &args, false, start + Duration::from_millis(500)),
            Err(TIMEOUT)
        ));
        assert!(start.elapsed() < Duration::from_secs(3));
        assert!(service.channel.is_none());
        assert_eq!(fs::read_to_string(&log).unwrap(), "first\n");
        assert!(service.call(&provider, &args, false, patient()).is_ok());
        assert_eq!(fs::read_to_string(&log).unwrap(), "first\nnext\n");
        fs::remove_dir_all(root).unwrap();
    }
}
