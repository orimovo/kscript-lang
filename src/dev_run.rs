//! Developer switches of `run` and `serve`: `run --watch` starts the program
//! again after each saved file, and `serve --with-worker` and
//! `--with-scheduler` keep those commands running beside the site. They are
//! taken out of the words before anything else reads them.
use crate::{Result, json::json, modules, test_runner};
use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Set for a process that `serve` started. It ends when `serve` is gone.
const WITH_PARENT: &str = "KSCRIPT_WITH_SERVE";
/// Set for the program of `run --watch`: a file that the watcher keeps locked
/// for as long as it lives, however it is stopped.
const WATCHER: &str = "KSCRIPT_WATCHER";
/// What a job that runs gets to finish when the site has ended, and a watched
/// program when its watcher has.
const GRACE: Duration = Duration::from_secs(5);
static WORKER: AtomicBool = AtomicBool::new(false);
static SCHEDULER: AtomicBool = AtomicBool::new(false);
/// What `serve` still has to start beside the site.
static PENDING: Mutex<Option<Beside>> = Mutex::new(None);

struct Beside {
    root: PathBuf,
    names: Vec<&'static str>,
    given: Vec<String>,
}

/// Takes `flag` out, unless it stands behind `--`, where words are the script's.
fn take(args: &mut Vec<String>, flag: &str) -> bool {
    let mut options = args.iter().take_while(|arg| *arg != "--");
    match options.position(|arg| arg == flag) {
        Some(at) => {
            args.remove(at);
            true
        }
        None => false,
    }
}

/// In a process that `serve` or `run --watch` started: ends it when that one
/// ends, however it was stopped.
pub(crate) fn end_with_starter() {
    if std::env::var_os(WITH_PARENT).is_some() {
        // Its input closes then.
        thread::spawn(|| {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            thread::sleep(GRACE);
            std::process::exit(130);
        });
    }
    // The program keeps its input, as it may ask its person, so it waits for
    // the lock of the watcher.
    if let Some(path) = std::env::var_os(WATCHER) {
        thread::spawn(move || {
            if let Ok(file) = std::fs::File::open(&path)
                && file.lock_shared().is_err()
            {
                return;
            }
            let _ = std::fs::remove_file(&path);
            // A Ctrl+C that ended the watcher may have its `finally` running.
            thread::sleep(GRACE);
            std::process::exit(130);
        });
    }
}

/// A new file that this process keeps locked until it ends.
fn held() -> Result<(PathBuf, std::fs::File)> {
    let failed = |_| json!({"code":"KS_IO","message":"--watch cannot make its file in the temporary folder."});
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let since = since.map_or(0, |since| since.as_nanos());
    let name = format!("kscript-watch-{}-{since}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let file = std::fs::File::create_new(&path).map_err(failed)?;
    file.lock().map_err(failed)?;
    Ok((path, file))
}

/// Takes the switches out of `args`. With `run --watch` it does the whole run
/// itself, and gives the exit status.
pub(crate) fn switches(args: &mut Vec<String>) -> Result<Option<ExitCode>> {
    let first = args.first().map(String::as_str).unwrap_or_default();
    if first == "serve" {
        WORKER.store(take(args, "--with-worker"), Ordering::Relaxed);
        SCHEDULER.store(take(args, "--with-scheduler"), Ordering::Relaxed);
        return Ok(None);
    }
    if !(first == "run" || first.ends_with(".kscript")) || !take(args, "--watch") {
        return Ok(None);
    }
    if modules::environment::heads_for_production(args)? {
        return Err(json!({"code":"KS_TOOL_ENVIRONMENT",
            "message":"--watch is for development."}));
    }
    let file = args.iter().find(|arg| arg.ends_with(".kscript"));
    let file = file.map_or(".", String::as_str);
    let (held, lock) = held()?;
    let command = || {
        let mut command = own()?;
        command.args(&*args).env(WATCHER, &held);
        Ok(command)
    };
    let ran = test_runner::watch_run(command, file).map(Some);
    drop(lock);
    let _ = std::fs::remove_file(&held);
    ran
}

fn own() -> Result<Command> {
    crate::this_program(false)
        .map_err(|_| json!({"code":"KS_IO","message":"Cannot start kscript again."}))
}

/// The options of `serve` that give a right or say what the project is, each
/// with its value. A worker and a scheduler get these and no other.
const GRANTS: [&str; 11] = [
    "--read",
    "--write",
    "--edit",
    "--read-env",
    "--connect",
    "--service",
    "--exec",
    "--memory",
    "--log-format",
    "--log-level",
    "--log-file",
];

fn grants(options: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let mut words = options.iter();
    while let Some(word) = words.next() {
        if GRANTS.contains(&word.as_str()) {
            found.push(word.clone());
            found.extend(words.next().cloned());
        } else if word == "--app-data" || word == "--read-computer" {
            found.push(word.clone());
        }
    }
    found
}

/// Notes what `serve` was asked to keep beside the site, with the rights that
/// `options` gives the site. `start` starts it.
pub(crate) fn beside(root: &Path, options: &[String], locked: bool) -> Result<()> {
    let mut names = Vec::new();
    if WORKER.load(Ordering::Relaxed) {
        names.push("worker");
    }
    if SCHEDULER.load(Ordering::Relaxed) {
        names.push("schedule");
    }
    if names.is_empty() {
        return Ok(());
    }
    if !modules::environment::developing(root) {
        return Err(json!({"code":"KS_TOOL_ENVIRONMENT",
            "message":"--with-worker and --with-scheduler are for development."}));
    }
    // A worker takes up changes and renews the lock, which `--locked` forbids.
    if locked {
        return Err(json!({"code":"KS_USAGE",
            "message":"--with-worker and --with-scheduler do not go with --locked."}));
    }
    // Both commands take their project from the folder they start in.
    let here = std::env::current_dir().and_then(|here| here.canonicalize());
    if here.ok() != root.canonicalize().ok() {
        return Err(json!({"code":"KS_USAGE",
            "message":"Start serve in the folder of the project to use --with-worker or --with-scheduler."}));
    }
    let mut given = grants(options);
    if let Some((name, _)) = modules::environment::chosen() {
        given.extend(["--env".to_owned(), name]);
    }
    let root = root.to_owned();
    *PENDING.lock().unwrap_or_else(PoisonError::into_inner) = Some(Beside { root, names, given });
    Ok(())
}

/// Starts it, once: after the services and the migrations of the environment
/// that the site runs in.
pub(crate) fn start() {
    let pending = PENDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    let Some(Beside { root, names, given }) = pending else {
        return;
    };
    for name in names {
        let given = given.clone();
        let roots = vec![root.clone()];
        let command = move || {
            let mut command = own()?;
            command.arg(name).args(&given).env(WITH_PARENT, "1");
            Ok(command)
        };
        // A worker takes up a saved change itself, between two jobs.
        let again = name != "worker";
        thread::spawn(move || test_runner::keep_beside(command, name, &roots, again));
    }
}
