//! Code of an assistant never runs in the server. Checks and formatting use a
//! worker, so a hang cannot take the server down. A run is the CLI itself
//! with no grant, in an empty folder.
use crate::{Result, catalogue::Catalogue, codes, compiler, diagnostic, failure, modules};
use crate::{doc, naming, syntax, system, values::MAX_BYTES};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub(super) const WORK: &str = "--work";
/// The name that unsaved code has in its folder and in a diagnostic.
const CODE: &str = "code.kscript";
const RUN_CODE: usize = 64 * 1024;
const RUN_OUTPUT: usize = 64 * 1024;
const RUN_SECONDS: u64 = 5;
/// The program ends itself after RUN_SECONDS. This also covers its start.
const GRACE: Duration = Duration::from_secs(5);
const WORK_TIME: Duration = Duration::from_secs(20);
/// A batch can ask for many runs. No ask of a message starts after this.
const MESSAGE_TIME: Duration = Duration::from_secs(15);

fn broken() -> Value {
    failure("KS_MCP_IO")
}

fn timeout() -> Value {
    diagnostic("KS_TIMEOUT", "The code took too long")
}

pub(super) fn random() -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    #[cfg(unix)]
    let seed = {
        let mut seed = [0; 32];
        let source = fs::File::open("/dev/urandom");
        source
            .and_then(|mut f| f.read_exact(&mut seed))
            .map_err(|_| broken())?;
        seed
    };
    // The standard library takes 128 bits from the system for each new thread.
    #[cfg(not(unix))]
    let seed = {
        use std::hash::{BuildHasher, RandomState};
        let mut seed = Vec::new();
        for _ in 0..4 {
            let part = thread::spawn(|| {
                let state = RandomState::new();
                [state.hash_one(1), state.hash_one(2)]
            });
            for word in part.join().map_err(|_| broken())? {
                seed.extend(word.to_le_bytes());
            }
        }
        seed
    };
    Ok(Sha256::digest(seed).into())
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A folder of our own with a project that has only the libraries it imports.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    /// `delegate` is for a check: it compiles what a project could allow, and runs nothing.
    fn new(catalogue: &Catalogue, code: &str, delegate: bool) -> Result<Self> {
        let io = |_| broken();
        let name = format!("kscript-mcp-{}", hex(&random()?[..16]));
        let folder = Self(env::temp_dir().canonicalize().map_err(io)?.join(name));
        #[allow(unused_mut)]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&folder.0).map_err(io)?;
        let mut dependencies = json!({});
        for name in libraries(catalogue, code) {
            let package = name.replacen('/', "-", 1);
            let prefix = format!("{package}/");
            for (key, text) in catalogue.under(&prefix) {
                let (true, Some(text)) = (key.split('/').all(system::plain), text.as_str()) else {
                    continue;
                };
                let file = folder.0.join("libraries").join(key);
                fs::create_dir_all(file.parent().ok_or_else(broken)?).map_err(io)?;
                fs::write(file, text).map_err(io)?;
            }
            dependencies[&name] = json!({"path":format!("libraries/{package}")});
            if delegate {
                dependencies[&name]["service"] = json!(true);
                dependencies[&name]["listen"] = json!(true);
            }
        }
        let manifest = json!({"schemaVersion":1,"main":CODE,"dependencies":dependencies});
        fs::write(folder.0.join("kscript.json"), manifest.to_string()).map_err(io)?;
        fs::write(folder.0.join(CODE), code).map_err(io)?;
        Ok(folder)
    }
}

/// What the code imports from the catalogue, and what that needs in turn.
fn libraries(catalogue: &Catalogue, code: &str) -> BTreeSet<String> {
    let mut wanted = syntax::parse_source(code, true)
        .unwrap_or_default()
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            syntax::S::Import { path, .. } | syntax::S::Reexport { path, .. } => Some(path.clone()),
            _ => None,
        })
        .map(|path| path.split('/').take(2).collect::<Vec<_>>().join("/"))
        .collect::<Vec<_>>();
    let mut found = BTreeSet::new();
    while let Some(name) = wanted.pop() {
        if found.contains(&name) {
            continue;
        }
        let Ok((raw, _)) = catalogue.package(&name) else {
            continue;
        };
        let manifest = serde_json::from_str::<Value>(raw).unwrap_or(Value::Null);
        let needs = manifest["dependencies"].as_object();
        wanted.extend(needs.into_iter().flatten().map(|(name, _)| name.clone()));
        found.insert(name);
    }
    found
}

struct Ended {
    status: Option<ExitStatus>,
    out: Vec<u8>,
    err: Vec<u8>,
    cut: bool,
}

/// Reads all, so the program never waits for us, and keeps `limit` bytes.
fn drain(
    mut from: impl Read + Send + 'static,
    limit: usize,
) -> thread::JoinHandle<(Vec<u8>, bool)> {
    thread::spawn(move || {
        let (mut kept, mut cut) = (Vec::new(), false);
        let mut chunk = [0; 8192];
        while let Ok(n) = from.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let room = n.min(limit - kept.len());
            kept.extend_from_slice(&chunk[..room]);
            cut |= room < n;
        }
        (kept, cut)
    })
}

fn finish(
    command: &mut Command,
    input: Option<&[u8]>,
    limit: usize,
    time: Duration,
) -> Result<Ended> {
    let io = |_| broken();
    let until = Instant::now() + time;
    let stdin = input.map_or_else(Stdio::null, |_| Stdio::piped());
    let mut child = command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(io)?;
    let out = child.stdout.take().map(|s| drain(s, limit));
    let err = child.stderr.take().map(|s| drain(s, limit));
    if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
        // It fails when the worker has ended, which shows below.
        let _ = stdin.write_all(input);
    }
    let status = loop {
        match child.try_wait().map_err(io)? {
            Some(status) => break Some(status),
            None if Instant::now() >= until => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    };
    let done = |h: Option<thread::JoinHandle<_>>| h.and_then(|h| h.join().ok()).unwrap_or_default();
    let ((out, a), (err, b)) = (done(out), done(err));
    Ok(Ended {
        status,
        out,
        err,
        cut: a || b,
    })
}

fn own() -> Result<Command> {
    Ok(Command::new(env::current_exe().map_err(|_| broken())?))
}

pub(super) fn until() -> Instant {
    Instant::now() + MESSAGE_TIME
}

/// Does the asks of one message in turn, and adds their answers.
pub(super) fn perform(
    catalogue: &Catalogue,
    project: bool,
    asks: Vec<Value>,
    until: Instant,
    answers: &mut Vec<Value>,
) {
    for ask in asks {
        let value = if Instant::now() < until {
            one(catalogue, project, &ask)
        } else {
            Err(timeout())
        };
        answers.push(super::answered(ask, value));
    }
}

/// One ask of the library: `check`, `format` or `run`.
fn one(catalogue: &Catalogue, project: bool, ask: &Value) -> Result<Value> {
    if ask["op"] == "run" {
        return run(catalogue, ask["code"].as_str().ok_or_else(crate::usage)?);
    }
    if ask["code"].is_string() == ask["file"].is_string() {
        return Err(crate::usage());
    }
    if ask["file"].is_string() && !project {
        return Err(denied());
    }
    let mut command = own()?;
    let folder = match ask["code"].as_str() {
        Some(code) if !project && ask["op"] == "check" => Some(Folder::new(catalogue, code, true)?),
        _ => None,
    };
    if let Some(folder) = &folder {
        command.current_dir(&folder.0);
    }
    command.args(["mcp", WORK, "--env", "local"]);
    let ended = finish(
        &mut command,
        Some(ask.to_string().as_bytes()),
        MAX_BYTES,
        WORK_TIME,
    )?;
    if ended.status.is_none() {
        return Err(timeout());
    }
    let mut reply: Value = serde_json::from_slice(&ended.out).map_err(|_| broken())?;
    if reply["error"].is_object() {
        return Err(reply["error"].take());
    }
    Ok(reply["value"].take())
}

/// Gives the place back when a run ends in any way.
struct Running;
static RUNNING: AtomicBool = AtomicBool::new(false);

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::Release);
    }
}

fn run(catalogue: &Catalogue, code: &str) -> Result<Value> {
    if code.len() > RUN_CODE {
        return Err(failure("KS_LIMIT"));
    }
    if RUNNING.swap(true, Ordering::AcqRel) {
        return Ok(json!({"busy":true}));
    }
    let _running = Running;
    let folder = Folder::new(catalogue, code, false)?;
    let mut command = own()?;
    command
        .current_dir(&folder.0)
        .env_clear()
        .envs([system::FRAMES])
        // The clock ends a loop, not the smaller step count of a plain run.
        .args([CODE, "--steps", "4000000000", "--memory", "64MB"])
        .args(["--deadline", &RUN_SECONDS.to_string()]);
    // Windows starts no program without the first. The second finds libraries.
    for name in ["SystemRoot", "KSCRIPT_CATALOG"] {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
    let time = Duration::from_secs(RUN_SECONDS) + GRACE;
    let mut ended = finish(&mut command, None, RUN_OUTPUT, time)?;
    // The report comes last on stderr, or alone when nothing was printed.
    let report = |bytes: &[u8]| {
        let line = bytes.trim_ascii_end().rsplit(|b| *b == b'\n').next()?;
        let report = serde_json::from_slice::<Value>(line).ok()?;
        report["diagnostics"].get(0).cloned()
    };
    let mut problem = None;
    match ended.status {
        None => problem = Some(enriched(timeout())),
        Some(status) if !status.success() => {
            problem = report(&ended.err);
            if problem.is_none() && ended.err.trim_ascii().is_empty() {
                problem = report(&ended.out);
                if problem.is_some() {
                    ended.out.clear();
                }
            }
        }
        _ => {}
    }
    if let Some(problem) = &mut problem {
        relative(problem, &folder.0);
        no_grant(problem);
    }
    Ok(json!({
        "output": String::from_utf8_lossy(&ended.out),
        "cut": ended.cut,
        "exitCode": ended.status.and_then(|s| s.code()),
        "diagnostic": problem,
    }))
}

/// The usual help says which grant to add to the project. Nothing a project
/// allows reaches a run, so an assistant would open it for nothing.
fn no_grant(problem: &mut Value) {
    if problem["code"] == "KS_GRANT"
        && let Some(problem) = problem.as_object_mut()
    {
        problem.remove("allow");
        problem.insert(
            "help".into(),
            json!("run_code never has this right, whatever kscript.json says. Change no settings for it. Use check_code, or ask the person to run the script."),
        );
    }
}

fn enriched(mut error: Value) -> Value {
    codes::enrich(&mut error);
    error
}

/// Names files as the assistant knows them, never where a folder of ours is.
fn relative(problem: &mut Value, root: &Path) {
    places(problem, &mut |place| {
        let path = place["file"].as_str().map(Path::new);
        if let Some(path) = path.and_then(|p| p.strip_prefix(root).ok()) {
            place["file"] = json!(path.to_string_lossy().replace('\\', "/"));
        }
    });
}

fn places(problem: &mut Value, change: &mut dyn FnMut(&mut Value)) {
    change(problem);
    if let Some(site) = problem.get_mut("callSite") {
        change(site);
    }
    for key in ["calls", "related"] {
        let all = problem.get_mut(key).and_then(Value::as_array_mut);
        all.into_iter().flatten().for_each(&mut *change);
    }
}

fn denied() -> Value {
    let mut error = diagnostic(
        "KS_GRANT",
        "Only a .kscript file of the project can be read",
    );
    error["help"] =
        json!("Name a file below the project folder, such as models/user.kscript, or pass code.");
    error
}

/// The worker: one ask on stdin, one answer on stdout. Nothing is written.
pub(super) fn work() -> Result<ExitCode> {
    let mut ask = String::new();
    io::stdin()
        .lock()
        .take(2 * MAX_BYTES as u64)
        .read_to_string(&mut ask)
        .map_err(|_| broken())?;
    let ask: Value = serde_json::from_str(&ask).map_err(|_| crate::usage())?;
    let reply = match answer(&ask) {
        Ok(value) => json!({"value":value}),
        Err(error) => json!({"error":error}),
    };
    let mut out = io::stdout().lock();
    write!(out, "{reply}").map_err(|_| broken())?;
    Ok(ExitCode::SUCCESS)
}

fn answer(ask: &Value) -> Result<Value> {
    let root = Path::new(".").canonicalize().map_err(|_| broken())?;
    let (name, source) = match (ask["code"].as_str(), ask["file"].as_str()) {
        (Some(code), None) => (CODE, code.to_owned()),
        (None, Some(name)) => (name, text(&root, name)?),
        _ => return Err(crate::usage()),
    };
    match ask["op"].as_str() {
        Some("check") => {
            let path = root.join(name);
            let found = match check(&path, &source) {
                Ok(found) => json!({"ok":true,"diagnostics":found}),
                Err(error) => json!({"ok":false,"diagnostics":[error]}),
            };
            Ok(shown(found, &root, &path, &source))
        }
        Some("format") => {
            modules::check_fmt(&crate::tool_root()?)?;
            match syntax::format(&source) {
                Ok(text) => Ok(json!({"ok":true,"changed":text != source,"text":text})),
                Err(mut error) => {
                    let path = root.join(name);
                    error["file"] = json!(path.to_string_lossy());
                    let found = json!({"ok":false,"diagnostics":[error]});
                    Ok(shown(found, &root, &path, &source))
                }
            }
        }
        _ => Err(crate::usage()),
    }
}

/// The same answer for every refused name, whether or not a file is there.
fn text(root: &Path, name: &str) -> Result<String> {
    if !name.ends_with(".kscript") {
        return Err(denied());
    }
    let until = Instant::now() + WORK_TIME;
    let file = system::open_text(&Some(root.to_owned()), name, until).map_err(|_| denied())?;
    let mut text = String::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| denied())?;
    if text.len() > MAX_BYTES {
        return Err(denied());
    }
    Ok(text)
}

fn check(path: &Path, source: &str) -> Result<Vec<Value>> {
    let dir = path.parent().ok_or_else(broken)?;
    let name = path.file_name().and_then(|n| n.to_str());
    let graph = modules::load_text(dir, name.ok_or_else(broken)?, source)?;
    let compiled = compiler::compile(&graph)?;
    if let Some(error) = doc::errors(&graph[0], &graph).into_iter().next() {
        return Err(error);
    }
    let mut found = naming::warnings(&graph);
    found.extend(compiled.notes.iter().cloned());
    found.extend(doc::warnings(&graph));
    Ok(found)
}

fn shown(mut found: Value, root: &Path, path: &Path, source: &str) -> Value {
    for problem in found["diagnostics"].as_array_mut().into_iter().flatten() {
        codes::enrich(problem);
        // The code itself is in no file, so its lines are counted here.
        places(problem, &mut |place| {
            if place["file"].as_str().map(Path::new) == Some(path)
                && let Some(start) = place["start"].as_u64()
            {
                let end = place["end"].as_u64().unwrap_or(start);
                place["span"] = codes::span_in(source, start as usize, end as usize);
            }
        });
        relative(problem, root);
    }
    found
}
