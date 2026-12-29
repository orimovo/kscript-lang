//! What `kscript/test` and `kscript/client` ask of the runner while a test
//! runs: a script run or checked, and a client that answers by itself. Nothing
//! here gives a test a right it does not have.
use super::{guard, spawn};
use crate::json::json;
use crate::{Result, codes, compiler, doc, modules, releases, runtime, system, values::Val, words};
use serde_json::Value;
use std::{
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// How long a script that a test started may run.
const LONGEST: Duration = Duration::from_secs(60);
/// The most that it may print on one of its streams.
const MOST: usize = 1 << 20;
/// The most calls that a fake client remembers.
const CALLS: usize = 1000;
/// The most bytes that it holds for one request, as the provider does.
const HELD: usize = 64 << 20;

/// The test file that runs now.
struct File {
    folder: PathBuf,
    /// Its project, or without one its folder. For a test of a library, the
    /// folder of that library.
    root: PathBuf,
    grants: Vec<String>,
    locked: bool,
    /// A test of a library. A script that it starts gets none of the grants.
    library: bool,
}

struct Stub {
    url: String,
    method: String,
    status: i64,
    body: String,
    headers: Vec<String>,
}

#[derive(Default)]
struct Fake {
    replies: Option<Vec<Stub>>,
    sent: Vec<(String, String, String, Vec<String>)>,
    /// What had no reply, for the report of the case.
    missed: Vec<String>,
    /// The reply of each request that was started and not waited for.
    started: Vec<usize>,
    /// The body that is sent in pieces.
    held: Vec<u8>,
}

static FILE: Mutex<Option<File>> = Mutex::new(None);
/// What this case built, and the private folder that holds it.
static BUILT: Mutex<Option<Built>> = Mutex::new(None);
/// A program that a test starts may download. Not in `File`: a script is
/// started while that one is held.
static DOWNLOADS: AtomicBool = AtomicBool::new(false);
/// One for the whole process: the program of the project runs beside the test.
static FAKE: Mutex<Option<Fake>> = Mutex::new(None);
static ENVIRONMENT: Mutex<String> = Mutex::new(String::new());

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn environment(name: &str) {
    *lock(&ENVIRONMENT) = name.to_owned();
}

/// The tests of one file may ask for what is here.
pub(super) fn offer(
    test: &Path,
    root: &Path,
    grants: &[String],
    locked: bool,
    library: bool,
    downloads: bool,
) {
    let folder = test.parent().unwrap_or(test);
    // A test file named without a folder is in this one.
    let folder = match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    };
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    *lock(&FILE) = Some(File {
        folder,
        root: root.to_owned(),
        grants: grants.to_vec(),
        locked,
        library,
    });
    DOWNLOADS.store(downloads, Ordering::Relaxed);
}

pub(super) fn withdraw() {
    system::drop_clock_file();
    super::servers::end();
    crate::process::end_all();
    *lock(&FILE) = None;
    *lock(&BUILT) = None;
}

/// Whether a test runs in this process.
pub(crate) fn running() -> bool {
    lock(&FILE).is_some()
}

/// A case starts with no fake, and keeps none of the one before.
pub(super) fn next_case() {
    super::servers::end();
    crate::process::end_all();
    *lock(&FAKE) = None;
    *lock(&BUILT) = None;
}

/// The calls of this case that no reply of the fake was for.
pub(super) fn missed() -> Vec<Value> {
    let mut fake = lock(&FAKE);
    let missed = fake.as_mut().map(|fake| std::mem::take(&mut fake.missed));
    let line = |request: String| json!({"request":request});
    missed.unwrap_or_default().into_iter().map(line).collect()
}

fn text(value: &str) -> Val {
    Val::Str(value.into())
}

fn record<const N: usize>(fields: [(&str, Val); N]) -> Val {
    let fields: crate::values::Entries = fields
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    Val::Map(crate::gc::Shared::new(fields))
}

fn list(values: Vec<Val>) -> Val {
    Val::List(crate::gc::Shared::new(values))
}

fn string(value: Option<&Val>) -> std::result::Result<&str, String> {
    match value {
        Some(Val::Str(value)) => Ok(value),
        _ => Err("KS_TYPE".into()),
    }
}

fn strings(value: &Val) -> std::result::Result<Vec<String>, String> {
    let Val::List(values) = value else {
        return Err("KS_TYPE".into());
    };
    values
        .iter()
        .map(|value| string(Some(value)).map(str::to_owned))
        .collect()
}

/// Headers as the client sends them: one name, then its value.
fn pairs(flat: &[String]) -> Val {
    let pair = |pair: &[String]| list(pair.iter().map(|part| text(part)).collect());
    list(flat.chunks_exact(2).map(pair).collect())
}

/// A call of `kscript/test` or `kscript/client` that only a test may make.
pub(crate) fn call(name: &str, args: &[Val]) -> std::result::Result<Val, String> {
    if !running() {
        return Err("KS_TEST_ONLY".into());
    }
    match (name, args) {
        ("hostTestRun", [file, input, words]) => {
            run(string(Some(file))?, string(Some(input))?, strings(words)?)
        }
        ("hostTestCheck", [file]) => check(string(Some(file))?),
        ("hostTestBuild", [file]) => build(string(Some(file))?),
        ("hostTestExec", [built, input, words]) => {
            exec(string(Some(built))?, string(Some(input))?, strings(words)?)
        }
        ("hostTestCli", [words, input, how]) => cli(strings(words)?, string(Some(input))?, how),
        ("hostTestFake", [Val::List(replies)]) => {
            let replies = replies
                .iter()
                .map(stub)
                .collect::<std::result::Result<_, _>>()?;
            lock(&FAKE).get_or_insert_default().replies = Some(replies);
            Ok(Val::Bool(true))
        }
        ("hostTestReplace", [target, with]) => {
            crate::runtime::replaced::set(target, with)?;
            Ok(Val::Bool(true))
        }
        ("hostTestCalls", [target]) => Ok(crate::runtime::replaced::calls(target)?),
        ("hostTestListen", [Val::Bool(mail), replies]) => {
            Ok(super::servers::listen(*mail, strings(replies)?)?)
        }
        ("hostTestHeard", []) => Ok(super::servers::heard()),
        ("hostTestServer", [file]) => super::servers::site(string(Some(file))?),
        ("hostTestSocket", [Val::Map(request)]) => Ok(super::servers::socket(request)?),
        ("hostTestSent", []) => {
            let fake = lock(&FAKE);
            let sent = fake.iter().flat_map(|fake| &fake.sent);
            let sent = sent.map(|(method, url, body, headers)| {
                record([
                    ("method", text(method)),
                    ("url", text(url)),
                    ("body", text(body)),
                    ("headers", pairs(headers)),
                ])
            });
            Ok(list(sent.collect()))
        }
        _ => Err("KS_TYPE".into()),
    }
}

fn stub(value: &Val) -> std::result::Result<Stub, String> {
    let Val::Map(fields) = value else {
        return Err("KS_TYPE".into());
    };
    let Some(Val::Int(status)) = fields.get("status") else {
        return Err("KS_TYPE".into());
    };
    let Some(Val::List(headers)) = fields.get("headers") else {
        return Err("KS_TYPE".into());
    };
    let mut flat = Vec::new();
    for header in headers.iter() {
        let header = strings(header)?;
        let [name, value] = &header[..] else {
            return Err("KS_TYPE".into());
        };
        // As the provider gives them: the client looks them up in lower case.
        flat.extend([name.to_lowercase(), value.clone()]);
    }
    Ok(Stub {
        url: string(fields.get("url"))?.to_owned(),
        method: string(fields.get("method"))?.to_owned(),
        status: *status,
        body: string(fields.get("body"))?.to_owned(),
        headers: flat,
    })
}

/// The values of a reply of the provider and its bytes, or a code.
type Answer = std::result::Result<(Vec<String>, Vec<u8>), String>;

/// The answer of the fake to a call of the provider, or nothing when there is
/// no fake and the call goes its usual way. With a fake no web call of the
/// client reaches a provider.
pub(crate) fn faked(name: &str, args: &[Val]) -> Option<Answer> {
    if !matches!(
        name,
        "hostService"
            | "hostServiceRead"
            | "hostServiceBytes"
            | "hostServiceSave"
            | "hostServiceReplace"
    ) {
        return None;
    }
    let Some(Val::List(fields)) = args.first() else {
        return None;
    };
    let operation = string(fields.first()).ok()?;
    // Reading a value out of JSON makes no call.
    if !operation.starts_with("http.") || operation == "http.jsonString" {
        return None;
    }
    let mut fake = lock(&FAKE);
    let fake = fake.as_mut().filter(|fake| fake.replies.is_some())?;
    let data = match args.get(1) {
        Some(Val::Bytes(data)) => Some(&data[..]),
        _ => None,
    };
    Some(fake.answer(operation, fields, data))
}

impl Fake {
    fn answer(&mut self, operation: &str, fields: &[Val], data: Option<&[u8]>) -> Answer {
        let field = |at: usize| string(fields.get(at));
        let replies = self.replies.as_deref().unwrap_or_default();
        let at = match operation {
            "http.request" | "http.requestBytes" | "http.start" | "http.startHeld" => {
                let (method, url) = (field(1)?, field(2)?);
                if self.sent.len() >= CALLS {
                    return Err("KS_VALUE_LIMIT".into());
                }
                let body = match data {
                    _ if operation == "http.startHeld" => std::mem::take(&mut self.held),
                    Some(data) => data.to_vec(),
                    None => field(5)?.as_bytes().to_vec(),
                };
                let body = String::from_utf8_lossy(&body).into_owned();
                let headers = fields.iter().skip(6).map(|value| string(Some(value)));
                let headers = headers
                    .map(|value| value.map(str::to_owned))
                    .collect::<std::result::Result<_, _>>()?;
                self.sent
                    .push((method.to_owned(), url.to_owned(), body, headers));
                let of = |stub: &Stub| {
                    stub.url == url && (stub.method.is_empty() || stub.method == method)
                };
                let Some(at) = replies.iter().position(of) else {
                    self.missed.push(format!("{method} {url}"));
                    return Err("KS_TEST_FAKE".into());
                };
                if matches!(operation, "http.start" | "http.startHeld") {
                    self.started.push(at);
                    let task = format!("{:064x}", self.started.len());
                    return Ok((vec!["running".to_owned(), task], Vec::new()));
                }
                at
            }
            "http.wait" => usize::from_str_radix(field(1)?, 16)
                .ok()
                .and_then(|task| self.started.get(task.checked_sub(1)?).copied())
                .ok_or("KS_TEST_FAKE")?,
            "http.add" => {
                let data = data.unwrap_or_default();
                if self.held.len() + data.len() > HELD {
                    return Err("KS_VALUE_LIMIT".into());
                }
                self.held.extend_from_slice(data);
                return Ok((Vec::new(), Vec::new()));
            }
            "http.drop" => {
                self.held = Vec::new();
                return Ok((Vec::new(), Vec::new()));
            }
            // A test does not wait between two tries.
            "http.pause" => return Ok((Vec::new(), Vec::new())),
            // A download writes a file, which no fake does.
            _ => return Err("KS_TEST_FAKE".into()),
        };
        let stub = replies.get(at).ok_or("KS_TEST_FAKE")?;
        let mut values = vec![stub.status.to_string(), stub.body.clone()];
        values.extend(stub.headers.iter().cloned());
        Ok((values, stub.body.clone().into_bytes()))
    }
}

/// A KScript file of the project that the test is in. No link leads out of it.
fn inside(file: &str) -> std::result::Result<PathBuf, String> {
    let test = lock(&FILE);
    let test = test.as_ref().ok_or("KS_TEST_ONLY")?;
    let path = test.folder.join(file).canonicalize().ok();
    path.filter(|path| {
        path.starts_with(&test.root)
            && path.extension().is_some_and(|end| end == "kscript")
            && path.is_file()
    })
    .ok_or_else(|| "KS_TEST_FILE".into())
}

/// Reads a stream to its end, and keeps the start of it.
fn kept(mut stream: impl Read + Send + 'static) -> thread::JoinHandle<Option<String>> {
    thread::spawn(move || {
        let mut text = Vec::new();
        let limit = MOST as u64 + 1;
        (&mut stream).take(limit).read_to_end(&mut text).ok()?;
        std::io::copy(&mut stream, &mut std::io::sink()).ok()?;
        (text.len() <= MOST).then(|| String::from_utf8_lossy(&text).into_owned())
    })
}

/// This program again, to do for a test what `said` tells it with one file.
/// A process of its own reads nothing into this one.
fn again(said: &str, path: &Path) -> std::result::Result<Command, String> {
    let mut command = crate::this_program(false).map_err(|_| "KS_TEST_PROCESS")?;
    command.arg("test").arg(path).env(spawn::PARENT, said);
    restrict(&mut command);
    Ok(command)
}

/// What every program that a test starts gets, whatever started it.
fn restrict(command: &mut Command) {
    let environment = lock(&ENVIRONMENT).clone();
    if !environment.is_empty() && environment != "prod" {
        command.env("KSCRIPT_ENV", environment);
    }
    if !DOWNLOADS.load(Ordering::Relaxed) {
        command.env(releases::NO_DOWNLOADS, "1");
    }
}

/// A program of `process.run` under a guard, and what to write to the guard.
/// The program gets the variables of `command` and no other of this process.
pub(crate) fn guarded(
    command: &Command,
    input: Option<Vec<u8>>,
) -> std::result::Result<(Command, Vec<u8>), &'static str> {
    let mut guard = crate::this_program(true).map_err(|_| "KS_IO")?;
    guard.arg(command.get_program()).args(command.get_args());
    for (name, value) in command.get_envs() {
        if let Some(value) = value {
            guard.env(name, value);
        }
    }
    if let Some(at) = command.get_current_dir() {
        guard.current_dir(at);
    }
    guard::own_root(&mut guard);
    guard
        .env(guard::GUARD, guard::PLAIN)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok((guard, guard::framed_bytes(&input.unwrap_or_default())))
}

/// Says that the program under this guard is one of `process.start`.
pub(crate) fn started(guard: &mut Command) {
    guard.env(guard::GUARD, guard::STARTED);
}

/// The `--listen` address of the run.
pub(super) fn listen_address() -> std::result::Result<String, &'static str> {
    let test = lock(&FILE);
    let test = test.as_ref().ok_or("KS_TEST_ONLY")?;
    let mut pairs = test.grants.chunks_exact(2);
    let found = pairs.find(|pair| pair[0] == "--listen");
    let found = found.filter(|_| !test.library);
    found.map(|pair| pair[1].clone()).ok_or("KS_GRANT")
}

/// `serve` of a file of the project, under a guard, with the rights of the run.
pub(super) fn serve_command(
    file: &str,
    address: std::net::SocketAddr,
) -> std::result::Result<Command, String> {
    let path = inside(file)?;
    let (folder, locked) = {
        let test = lock(&FILE);
        let test = test.as_ref().ok_or("KS_TEST_ONLY")?;
        (test.folder.clone(), test.locked)
    };
    let home = {
        let mut built = lock(&BUILT);
        scratch(&mut built)?.folder.join("home")
    };
    let mut command = crate::this_program(false).map_err(|_| "KS_TEST_PROCESS")?;
    command.current_dir(folder).arg("serve").arg(path);
    let mut rights = rights()?;
    if let Some(at) = rights.iter().position(|flag| flag == "--listen") {
        rights.drain(at..at + 2);
    }
    command.args(rights);
    command.args(["--listen", &address.to_string()]);
    if locked {
        command.arg("--locked");
    }
    restrict(&mut command);
    homed(&mut command, &home);
    command.env(CHILD, "1").env("KSCRIPT_ENV", development());
    if let Some(at) = system::held_time() {
        command.env(system::HELD_TIME, at.to_string());
    }
    Ok(guard::over(&command, None).map_err(|_| "KS_TEST_PROCESS")?)
}

/// The exit code of that process and what it printed, within the limits.
fn finished(
    mut command: Command,
    given: String,
) -> std::result::Result<(i32, String, String), String> {
    // A program that a case starts while it holds the clock sees that time.
    if let Some(at) = system::held_time() {
        command.env(system::HELD_TIME, at.to_string());
    }
    let folder = lock(&BUILT).as_ref().map(|built| built.folder.clone());
    let guard = guard::over(&command, folder).map_err(|_| "KS_TEST_PROCESS")?;
    finished_within(guard, guard::framed(&given), true, LONGEST)
}

fn finished_within(
    mut command: Command,
    given: Vec<u8>,
    held: bool,
    longest: Duration,
) -> std::result::Result<(i32, String, String), String> {
    let failed = |_| "KS_TEST_PROCESS".to_owned();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    // A guard takes the closing of this pipe for the end of the run.
    let stdin = child.stdin.take().map(|stdin| Arc::new(Mutex::new(stdin)));
    if let Some(writer) = stdin.clone() {
        // A script that reads none of it closes the pipe.
        thread::spawn(move || lock(&writer).write_all(&given));
    }
    let mut open = if held { stdin } else { None };
    let output = child.stdout.take().map(kept);
    let errors = child.stderr.take().map(kept);
    let until = Instant::now() + longest;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break status;
        }
        if Instant::now() >= until {
            // A guard ends the program and its group when the pipe closes.
            if open.take().is_some() {
                let patience = Instant::now() + Duration::from_secs(10);
                while Instant::now() < patience && child.try_wait().map_err(failed)?.is_none() {
                    thread::sleep(Duration::from_millis(5));
                }
            }
            guard::stop(&mut child);
            return Err("KS_TIMEOUT".into());
        }
        thread::sleep(Duration::from_millis(5));
    };
    let read = |stream: Option<thread::JoinHandle<Option<String>>>| {
        let text = stream.and_then(|stream| stream.join().ok()).flatten();
        text.ok_or("KS_VALUE_LIMIT")
    };
    Ok((status.code().unwrap_or(3), read(output)?, read(errors)?))
}

/// The first word of the line with which a script of a library's test stops.
const UNPASSED: &str = "KS_TEST_RIGHTS:";

/// Stops that script, which asked for what only a flag gives. It is a process
/// of its own, and going on without would only fail somewhere else.
fn unpassed(flag: &str) -> ! {
    eprintln!("{UNPASSED} A script of a library test gets no flags, and it needs {flag}");
    std::process::exit(3)
}

/// Runs a script in a process of its own, with the rights of the test, or with
/// none for a test of a library. Its words and its input go to it as input: no
/// flag is read from them.
fn run(file: &str, input: &str, words: Vec<String>) -> std::result::Result<Val, String> {
    let path = inside(file)?;
    let (command, library) = {
        let test = lock(&FILE);
        let test = test.as_ref().ok_or("KS_TEST_ONLY")?;
        let said = if test.library { "sample" } else { "script" };
        let mut command = again(said, &path)?;
        if test.locked {
            command.arg("--locked");
        }
        if test.library {
            // Only the names that may be read, to say which one it needs.
            let pairs = test.grants.chunks_exact(2);
            command.args(pairs.filter(|pair| pair[0] == "--read-env").map(|p| &p[1]));
        } else {
            // Before the grants: the folder of `--app-data` stays last.
            command.args(system::test_has_computer().then_some("--read-computer"));
            command.args(&test.grants);
        }
        (command, test.library)
    };
    let words = json!(words).to_string();
    let (code, output, errors) = finished(command, format!("{words}\n{input}"))?;
    if library && code == 3 && errors.lines().any(|line| line.starts_with(UNPASSED)) {
        return Err("KS_TEST_RIGHTS".into());
    }
    Ok(record([
        ("code", Val::Int(code.into())),
        ("output", Val::Str(output.into())),
        ("errors", Val::Str(errors.into())),
    ]))
}

/// One mistake, as the report of a command gives it.
fn mistake(mut error: Value) -> Val {
    codes::enrich(&mut error);
    let field = |name: &str| text(error[name].as_str().unwrap_or_default());
    record([
        ("code", field("code")),
        ("message", field("message")),
        ("file", field("file")),
        (
            "line",
            Val::Int(error["span"]["line"].as_i64().unwrap_or(0)),
        ),
    ])
}

/// What `kscript check` finds wrong in a file. Nothing of it runs. Its project
/// may be another one, so a process of its own reads it.
fn check(file: &str) -> std::result::Result<Val, String> {
    let command = again("check", &inside(file)?)?;
    let (code, found, _) = finished(command, String::new())?;
    let found: Vec<Value> = serde_json::from_str(&found).map_err(|_| "KS_TEST_PROCESS")?;
    if code != 0 {
        return Err("KS_TEST_PROCESS".into());
    }
    Ok(list(found.into_iter().map(mistake).collect()))
}

/// The programs that a case built. Each is named by its number, never by a
/// path, and the folder goes with the case.
struct Built {
    folder: PathBuf,
    programs: usize,
}

impl Drop for Built {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Removes what was built, also when the run is stopped.
pub(crate) fn abandon() {
    *lock(&BUILT) = None;
}

/// A private folder of this case. No right of the run may reach into it: a
/// test that could replace a built program would run whatever it wrote.
fn scratch(built: &mut Option<Built>) -> std::result::Result<&mut Built, String> {
    if built.is_none() {
        let failed = |_| "KS_TEST_PROCESS".to_owned();
        let temp = std::env::temp_dir().canonicalize().map_err(failed)?;
        let mut random = [0; 16];
        system::entropy(&mut random).ok_or("KS_TEST_PROCESS")?;
        let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let folder = temp.join(format!("kscript-built-{name}"));
        if written().iter().any(|root| folder.starts_with(root)) {
            return Err("KS_GRANT".into());
        }
        // Only Unix sets a mode. The folder of temporary files of Windows is per user.
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&folder).map_err(failed)?;
        std::fs::create_dir(folder.join("home")).map_err(failed)?;
        *built = Some(Built {
            folder,
            programs: 0,
        });
    }
    built.as_mut().ok_or_else(|| "KS_TEST_PROCESS".into())
}

/// The folder of one right of the run. `--app-data` has a path only.
fn granted(flag: &str, value: &str) -> Option<PathBuf> {
    match flag {
        "--app-data" => Path::new(value).canonicalize().ok(),
        _ => crate::system::flag_folder(value),
    }
}

/// The folders that this run may write in.
fn written() -> Vec<PathBuf> {
    let test = lock(&FILE);
    let pairs = test.iter().flat_map(|test| test.grants.chunks_exact(2));
    pairs
        .filter(|pair| matches!(pair[0].as_str(), "--write" | "--edit" | "--app-data"))
        .filter_map(|pair| granted(&pair[0], &pair[1]))
        .collect()
}

/// The rights of the run as flags of a program. A test of a library has none.
fn rights() -> std::result::Result<Vec<String>, String> {
    let test = lock(&FILE);
    let test = test.as_ref().ok_or("KS_TEST_ONLY")?;
    if test.library {
        return Ok(Vec::new());
    }
    // A program that was built would use the person's own folders.
    let pairs = test.grants.chunks_exact(2);
    let mut rights: Vec<String> = pairs
        .filter(|pair| pair[0] != "--app-data")
        .flatten()
        .cloned()
        .collect();
    // It has no value, so it is not among the pairs.
    rights.extend(system::test_has_computer().then(|| "--read-computer".to_owned()));
    Ok(rights)
}

/// A home of its own, so that a program finds no settings of the person.
fn homed(command: &mut Command, home: &Path) {
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CONFIG_HOME", home)
        .env("KSCRIPT_HOME", home.join(".kscript"));
}

fn ran(code: i32, output: String, errors: String, built: &str) -> Val {
    record([
        ("code", Val::Int(code.into())),
        ("output", Val::Str(output.into())),
        ("errors", Val::Str(errors.into())),
        ("built", text(built)),
    ])
}

/// Builds a script of this project. `built` is empty when that failed.
fn build(file: &str) -> std::result::Result<Val, String> {
    let path = inside(file)?;
    let locked = lock(&FILE).as_ref().is_some_and(|test| test.locked);
    let (home, out, number) = {
        let mut built = lock(&BUILT);
        let built = scratch(&mut built)?;
        built.programs += 1;
        let number = built.programs;
        let name = format!("program{number}{}", std::env::consts::EXE_SUFFIX);
        (built.folder.join("home"), built.folder.join(name), number)
    };
    // The script needs its lock as for `kscript build`: a test writes none.
    let mut command = crate::this_program(false).map_err(|_| "KS_TEST_PROCESS")?;
    command.arg("build").arg(&path).arg("--out").arg(&out);
    if locked {
        command.arg("--locked");
    }
    command.arg("--json");
    restrict(&mut command);
    homed(&mut command, &home);
    command.env(CHILD, "1").env("KSCRIPT_ENV", development());
    let (code, output, errors) = finished(command, String::new())?;
    let id = if code == 0 {
        number.to_string()
    } else {
        String::new()
    };
    Ok(ran(code, output, errors, &id))
}

/// Runs a program that this case built, with the rights of the run.
fn exec(built: &str, input: &str, words: Vec<String>) -> std::result::Result<Val, String> {
    let (program, home) = {
        let held = lock(&BUILT);
        let held = held.as_ref().ok_or("KS_ARGUMENT")?;
        let number: usize = built.parse().map_err(|_| "KS_ARGUMENT")?;
        if number == 0 || number > held.programs {
            return Err("KS_ARGUMENT".into());
        }
        let name = format!("program{number}{}", std::env::consts::EXE_SUFFIX);
        (held.folder.join(name), held.folder.join("home"))
    };
    if !program.is_file() {
        return Err("KS_ARGUMENT".into());
    }
    let mut command = Command::new(&program);
    let folder = lock(&FILE).as_ref().map(|test| test.folder.clone());
    command.current_dir(folder.ok_or("KS_TEST_ONLY")?);
    // After `--` every word is a word of the script and none is a flag.
    command.args(rights()?).arg("--").args(words);
    restrict(&mut command);
    homed(&mut command, &home);
    command.env("KSCRIPT_ENV", development());
    let (code, output, errors) = finished(command, input.to_owned())?;
    Ok(ran(code, output, errors, built))
}

/// A command that a test may give to a child of this program: the flags that
/// it may have, and whether it writes in the folder that it runs in.
struct Allowed {
    name: &'static str,
    writes: bool,
    flags: &'static [&'static str],
}

const fn allowed(name: &'static str, writes: bool, flags: &'static [&'static str]) -> Allowed {
    Allowed {
        name,
        writes,
        flags,
    }
}

/// A flag that is not listed here is refused.
const COMMANDS: [Allowed; 9] = [
    allowed(
        "check",
        false,
        &["--warnings-as-errors", "--locked", "--json"],
    ),
    allowed("tree", false, &["--why", "--locked", "--json"]),
    allowed("explain", false, &["--locked", "--json"]),
    allowed("describe", false, &["--json"]),
    allowed("run", false, &["--locked", "--gc-stats", "--json"]),
    allowed("lock", true, &["--json"]),
    allowed("fmt", true, &["--check", "--stdout", "--json"]),
    allowed(
        "make",
        true,
        &[
            "--add",
            "--all",
            "--api",
            "--cache",
            "--component",
            "--controller",
            "--database",
            "--defaults",
            "--deploy",
            "--desktop",
            "--docker",
            "--dry-run",
            "--for",
            "--fullstack",
            "--functions",
            "--issues",
            "--json",
            "--list",
            "--method",
            "--migration",
            "--model",
            "--name",
            "--passkeys",
            "--policy",
            "--port",
            "--resource",
            "--sample",
            "--seeder",
            "--status",
            "--to",
            "--values",
            "--view",
            "--web",
        ],
    ),
    allowed(
        "lib",
        true,
        &[
            "--allow",
            "--anyway",
            "--dry-run",
            "--json",
            "--locked",
            "--omit",
        ],
    ),
];

/// The commands that take `--locked`, so that a locked run passes it on.
const LOCKABLE: [&str; 4] = ["check", "tree", "explain", "run"];

/// The environments that a program of a test may name. None of them is
/// production, and the child refuses one that takes from production.
const ENVIRONMENTS: [&str; 3] = ["dev", "local", "ci"];

/// Set for a child of this program that a test started with its own words. It
/// runs in no production environment and takes no listener by itself.
pub(crate) const CHILD: &str = "KSCRIPT_TEST_CHILD";

/// The environment of the run, or the one for development.
fn development() -> String {
    let environment = lock(&ENVIRONMENT).clone();
    match ENVIRONMENTS.contains(&environment.as_str()) {
        true => environment,
        false => "dev".to_owned(),
    }
}

/// Whether a word names no place outside the folder that the command runs in.
fn stays(word: &str) -> bool {
    let value = word.split_once('=').map_or(word, |(_, value)| value);
    [word, value].iter().all(|text| {
        let path = Path::new(text);
        !path.has_root()
            && !text.starts_with('~')
            && !path.components().any(|part| {
                matches!(
                    part,
                    std::path::Component::ParentDir | std::path::Component::Prefix(_)
                )
            })
    })
}

/// The folders whose files the run may change: `--edit`, and the folder that
/// the runner made for `--app-data`. `--write` only adds files.
fn editable() -> Vec<PathBuf> {
    let test = lock(&FILE);
    let pairs = test.iter().flat_map(|test| test.grants.chunks_exact(2));
    pairs
        .filter(|pair| matches!(pair[0].as_str(), "--edit" | "--app-data"))
        .filter_map(|pair| granted(&pair[0], &pair[1]))
        .collect()
}

fn within(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}

fn has_project(folder: &Path) -> bool {
    ["kscript.json", "kscript.lock", "kscript.dev.lock"]
        .iter()
        .any(|file| folder.join(file).exists())
}

/// Whether the manifest of this folder is that of a library.
pub(super) fn is_library(folder: &Path) -> bool {
    let manifest = std::fs::read(folder.join("kscript.json")).unwrap_or_default();
    serde_json::from_slice::<Value>(&manifest).is_ok_and(|m| m["kind"] == "library")
}

/// Every word that names something that is there stays where the command may
/// be: a script of the project for one that only reads, and a folder that the
/// run may change for one that writes, with the whole project that it finds.
fn placed(
    command: &Allowed,
    words: &[String],
    folder: &Path,
    root: &Path,
) -> std::result::Result<(), String> {
    let changed = editable();
    let held = |from: &Path| {
        // For a library's test the compiler goes on to a project above the
        // library, so then every one above has to be in reach.
        let library = from.ancestors().any(is_library);
        let mut found = from.ancestors().filter(|folder| has_project(folder));
        match library {
            true => found.all(|project| within(project, &changed)),
            false => found.next().is_none_or(|project| within(project, &changed)),
        }
    };
    if command.writes && !(within(folder, &changed) && held(folder)) {
        return Err("KS_GRANT".into());
    }
    let read = [root.to_owned()];
    if !(command.writes || folder.starts_with(root) || within(folder, &changed)) {
        return Err("KS_GRANT".into());
    }
    for word in words.iter().skip(1) {
        let value = match word.split_once('=') {
            Some((_, value)) => value,
            None if word.starts_with('-') => continue,
            None => word,
        };
        let path = folder.join(value);
        if value.is_empty() || path.symlink_metadata().is_err() {
            continue;
        }
        let path = path.canonicalize().map_err(|_| "KS_TEST_FILE")?;
        if command.writes {
            let parent = path.parent().unwrap_or(&path);
            if !(within(&path, &changed) && held(parent)) {
                return Err("KS_GRANT".into());
            }
        } else if !((within(&path, &read) || within(&path, &changed))
            && path.extension().is_some_and(|end| end == "kscript")
            && path.is_file())
        {
            return Err("KS_TEST_FILE".into());
        }
    }
    Ok(())
}

/// Runs a command of this program for a test. It gets no flag that gives a
/// right: `run` gets the rights of the test run, and every other command none.
fn cli(words: Vec<String>, input: &str, how: &Val) -> std::result::Result<Val, String> {
    let Val::Map(how) = how else {
        return Err("KS_TYPE".into());
    };
    let name = words.first().ok_or("KS_ARGUMENT")?;
    let command = COMMANDS.iter().find(|command| command.name == name);
    let command = command.ok_or("KS_ARGUMENT")?;
    let end = words.iter().position(|word| word == "--");
    let (own, rest) = words.split_at(end.unwrap_or(words.len()));
    // Only a script has words of its own after `--`.
    if command.name != "run" && !rest.is_empty() {
        return Err("KS_ARGUMENT".into());
    }
    let refused = |word: &String| {
        let flag = word.split_once('=').map_or(word.as_str(), |(flag, _)| flag);
        word.starts_with('-') && !command.flags.contains(&flag) || !stays(word)
    };
    if own.iter().any(refused) {
        return Err("KS_ARGUMENT".into());
    }
    let (test_folder, root, locked) = {
        let test = lock(&FILE);
        let test = test.as_ref().ok_or("KS_TEST_ONLY")?;
        (test.folder.clone(), test.root.clone(), test.locked)
    };
    let folder = match how.get("folder") {
        None | Some(Val::Null) => test_folder.clone(),
        value => {
            let named = test_folder.join(string(value)?);
            named.canonicalize().map_err(|_| "KS_FILE_MISSING")?
        }
    };
    if !folder.is_dir() {
        return Err("KS_GRANT".into());
    }
    placed(command, own, &folder, &root)?;
    let home = {
        let mut built = lock(&BUILT);
        scratch(&mut built)?.folder.join("home")
    };
    let mut child = crate::this_program(false).map_err(|_| "KS_TEST_PROCESS")?;
    child.current_dir(&folder);
    let mut own = own.to_vec();
    let json = own.last().is_some_and(|word| word == "--json");
    if json {
        own.pop();
    }
    let locked = locked && LOCKABLE.contains(&command.name) && !own.iter().any(|w| w == "--locked");
    child.args(&own);
    if command.name == "run" {
        child.args(rights()?);
    }
    if locked {
        child.arg("--locked");
    }
    if json {
        child.arg("--json");
    }
    child.args(rest);
    restrict(&mut child);
    homed(&mut child, &home);
    child.env(CHILD, "1").env("KSCRIPT_ENV", development());
    match how.get("env") {
        None | Some(Val::Null) => {}
        Some(Val::Map(variables)) => {
            for (name, value) in variables.iter() {
                let value = string(Some(value))?;
                match name.as_str() {
                    "KSCRIPT_ENV" if ENVIRONMENTS.contains(&value) => child.env(name, value),
                    "KSCRIPT_CATALOG" => child.env(name, catalogue(&folder, value)?),
                    _ => return Err("KS_ARGUMENT".into()),
                };
            }
        }
        _ => return Err("KS_TYPE".into()),
    }
    let (code, output, errors) = finished(child, input.to_owned())?;
    Ok(ran(code, output, errors, ""))
}

#[cfg(all(test, unix))]
mod limits {
    use super::{LONGEST, MOST, finished_within};
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn the_limits_are_a_minute_and_a_mebibyte() {
        assert_eq!(LONGEST, Duration::from_secs(60));
        assert_eq!(MOST, 1 << 20);
        let all = shell("head -c 2000000 /dev/zero");
        let found = finished_within(all, Vec::new(), false, LONGEST);
        assert_eq!(found, Err("KS_VALUE_LIMIT".to_owned()));
    }

    #[test]
    fn a_folder_with_a_name_is_guarded_as_one_without() {
        let folder = std::env::temp_dir().canonicalize().unwrap();
        let named = format!("out={}", folder.display());
        let here = std::path::Path::new("/project/a.test.kscript");
        for flag in ["--write", "--edit"] {
            let grants = [flag.to_owned(), named.clone()];
            super::offer(here, here, &grants, false, false, false);
            let (written, editable) = (super::written(), super::editable());
            super::withdraw();
            assert_eq!(written, std::slice::from_ref(&folder), "{flag}");
            assert_eq!(editable.contains(&folder), flag == "--edit", "{flag}");
        }
    }

    #[test]
    fn a_built_program_gets_no_data_folder_of_the_run() {
        let grants = ["--app-data", "/data", "--read", "/notes"].map(String::from);
        let here = std::path::Path::new("/project/a.test.kscript");
        super::offer(here, here, &grants, false, false, false);
        let given = super::rights();
        super::offer(here, here, &grants, false, true, false);
        let library = super::rights();
        super::withdraw();
        assert_eq!(given, Ok(vec!["--read".to_owned(), "/notes".to_owned()]));
        assert_eq!(library, Ok(Vec::new()));
    }

    #[test]
    fn what_a_program_started_ends_with_it() {
        let name = format!("ks-limit-{}", std::process::id());
        let file = std::env::temp_dir().join(name);
        let script = format!("sleep 30 & echo $! > '{}'; wait", file.display());
        let started = Instant::now();
        let found = finished_within(shell(&script), Vec::new(), false, Duration::from_secs(1));
        assert_eq!(found, Err("KS_TIMEOUT".to_owned()));
        assert!(started.elapsed() < Duration::from_secs(20));
        let id = std::fs::read_to_string(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        // Gone, or ended and not yet collected.
        let gone = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            let listed = Command::new("/bin/ps")
                .args(["-o", "stat=", "-p", id.trim()])
                .output()
                .unwrap();
            let state = String::from_utf8_lossy(&listed.stdout);
            state.trim().is_empty() || state.trim().starts_with('Z')
        });
        assert!(gone, "{id}");
    }
}

/// A catalogue of the test's own: only from the folder that the runner made.
fn catalogue(folder: &Path, value: &str) -> std::result::Result<PathBuf, String> {
    let made: Vec<PathBuf> = {
        let test = lock(&FILE);
        let pairs = test.iter().flat_map(|test| test.grants.chunks_exact(2));
        pairs
            .filter(|pair| pair[0] == "--app-data")
            .filter_map(|pair| Path::new(&pair[1]).canonicalize().ok())
            .collect()
    };
    let path = folder.join(value).canonicalize().ok();
    path.filter(|path| within(path, &made))
        .ok_or_else(|| "KS_ARGUMENT".into())
}

/// In the process that `test.check` started: the mistakes of the file.
pub(super) fn checked(args: &[String]) -> Result<ExitCode> {
    let [file] = args else {
        return Err(crate::usage());
    };
    let path = Path::new(file);
    let found = modules::load(path, true).and_then(|graph| {
        compiler::compile(&graph)?;
        match modules::mistakes::joined(doc::errors(&graph[0], &graph)) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    });
    let found = match found {
        Ok(()) => Vec::new(),
        Err(first) => {
            let all = modules::mistakes::program(first, path, true);
            modules::mistakes::split(all).0
        }
    };
    println!("{}", Value::Array(found));
    Ok(ExitCode::SUCCESS)
}

/// In the process that `test.run` started: the script, with the access that
/// the test run was given and no other. For a test of a library it has none,
/// and the arguments after the file are the names that the run may read. The
/// first line of the input holds its words.
pub(super) fn script(args: &[String], library: bool) -> Result<ExitCode> {
    let [file, flags @ ..] = args else {
        return Err(crate::usage());
    };
    let (flags, strict) = match flags {
        [locked, flags @ ..] if locked == "--locked" => (flags, true),
        _ => (flags, false),
    };
    let stopped = |error: Value, status: u8| {
        let mut error = error;
        codes::enrich(&mut error);
        let said = |name: &str| error[name].as_str().unwrap_or_default().to_owned();
        let place = match error["span"]["line"].as_i64() {
            Some(line) => format!(" at {}:{line}", said("file")),
            None => String::new(),
        };
        eprintln!("{}: {}{place}", said("code"), said("message"));
        Ok(ExitCode::from(status))
    };
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|_| json!({"code":"KS_INPUT"}))?;
    let words: Vec<String> = serde_json::from_str(&line).map_err(|_| json!({"code":"KS_INPUT"}))?;
    words::give(words);
    let path = Path::new(file);
    let flags = if library {
        system::withhold(flags.to_vec(), unpassed);
        &[]
    } else {
        flags
    };
    let prepared = system::configure_test(flags)
        .map_err(|code| json!({"code":code}))
        .and_then(|()| {
            let all = |first| modules::mistakes::program(first, path, true);
            let graph = modules::load(path, true).map_err(all)?;
            // Its own lock, as `kscript FILE` asks for it: the script is a
            // program, which may reach packages that no test imports.
            modules::lock_auto(&graph, strict)?;
            compiler::compile(&graph).map_err(all)
        });
    let code = match prepared {
        Ok(code) => code,
        Err(error) => return stopped(error, 3),
    };
    // A person gave the words and the input: the test.
    system::may_ask();
    if let Err(problem) = words::check::<{ words::ANYTHING }>(&code.program.rules) {
        return stopped(crate::misfit(problem), 2);
    }
    runtime::printing(runtime::Printing::Live);
    // The test started it, so it has the steps of a test.
    let _steps = runtime::bounded();
    let mut output = runtime::Output::new();
    let result = code.program.run_to(
        &mut output,
        #[cfg(feature = "debug")]
        None,
    );
    crate::ahead::finish();
    let _ = output.send();
    match result {
        Ok(_) => Ok(ExitCode::from(runtime::exit_code())),
        Err(fault) => {
            let report = code.report(fault);
            // Changing a file has a code of its own.
            if library && matches!(report["code"].as_str(), Some("KS_GRANT" | "KS_EDIT")) {
                unpassed("a right of the command line");
            }
            stopped(report, 3)
        }
    }
}
