//! What `kscript/test` and `kscript/client` ask of the runner while a test
//! runs: a script run or checked, and a client that answers by itself. Nothing
//! here gives a test a right it does not have.
use super::spawn;
use crate::json::json;
use crate::{Result, codes, compiler, doc, modules, runtime, system, values::Val, words};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{Mutex, MutexGuard, PoisonError},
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
pub(super) fn offer(test: &Path, root: &Path, grants: &[String], locked: bool, library: bool) {
    let folder = test.parent().unwrap_or(test).to_owned();
    *lock(&FILE) = Some(File {
        folder,
        root: root.to_owned(),
        grants: grants.to_vec(),
        locked,
        library,
    });
}

pub(super) fn withdraw() {
    *lock(&FILE) = None;
}

/// Whether a test runs in this process.
pub(crate) fn running() -> bool {
    lock(&FILE).is_some()
}

/// A case starts with no fake, and keeps none of the one before.
pub(super) fn next_case() {
    *lock(&FAKE) = None;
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
        ("hostTestFake", [Val::List(replies)]) => {
            let replies = replies
                .iter()
                .map(stub)
                .collect::<std::result::Result<_, _>>()?;
            lock(&FAKE).get_or_insert_default().replies = Some(replies);
            Ok(Val::Bool(true))
        }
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
    let program = std::env::current_exe().map_err(|_| "KS_TEST_PROCESS")?;
    let mut command = Command::new(program);
    command.arg("test").arg(path).env(spawn::PARENT, said);
    let environment = lock(&ENVIRONMENT).clone();
    if !environment.is_empty() && environment != "prod" {
        command.env("KSCRIPT_ENV", environment);
    }
    Ok(command)
}

/// The exit code of that process and what it printed, within the limits.
fn finished(
    mut command: Command,
    given: String,
) -> std::result::Result<(i32, String, String), String> {
    let failed = |_| "KS_TEST_PROCESS".to_owned();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        // A script that reads none of it closes the pipe.
        thread::spawn(move || stdin.write_all(given.as_bytes()));
    }
    let output = child.stdout.take().map(kept);
    let errors = child.stderr.take().map(kept);
    let until = Instant::now() + LONGEST;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break status;
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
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
