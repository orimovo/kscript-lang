//! Developer switches of `run` and `serve`: `run --watch` starts the program
//! again after each saved file, and `serve --with-worker` and
//! `--with-scheduler` keep those commands running beside the site. They are
//! taken out of the words before anything else reads them.
use crate::{Result, json::json, modules, test_runner};
use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

/// Set for a process that `serve` started. It ends when `serve` is gone.
const WITH_PARENT: &str = "KSCRIPT_WITH_SERVE";
/// What a job that runs gets to finish when the site has ended.
const GRACE: Duration = Duration::from_secs(5);
static WORKER: AtomicBool = AtomicBool::new(false);
static SCHEDULER: AtomicBool = AtomicBool::new(false);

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

/// In a process that `serve` started: ends it when that one ends, however it
/// was stopped. Its input closes then.
pub(crate) fn end_with_serve() {
    if std::env::var_os(WITH_PARENT).is_none() {
        return;
    }
    thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        thread::sleep(GRACE);
        std::process::exit(130);
    });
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
    let command = || {
        let mut command = own()?;
        command.args(&*args);
        Ok(command)
    };
    test_runner::watch_run(command, file).map(Some)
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

/// Starts what `serve` was asked to keep beside it, with the rights that
/// `options` gives the site.
pub(crate) fn beside(root: &Path, options: &[String]) -> Result<()> {
    let mut asked = Vec::new();
    if WORKER.load(Ordering::Relaxed) {
        asked.push("worker");
    }
    if SCHEDULER.load(Ordering::Relaxed) {
        asked.push("schedule");
    }
    if asked.is_empty() {
        return Ok(());
    }
    if !modules::environment::developing(root) {
        return Err(json!({"code":"KS_TOOL_ENVIRONMENT",
            "message":"--with-worker and --with-scheduler are for development."}));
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
    let roots: Vec<PathBuf> = vec![root.to_owned()];
    for name in asked {
        let given = given.clone();
        let roots = roots.clone();
        let command = move || {
            let mut command = own()?;
            command.arg(name).args(&given).env(WITH_PARENT, "1");
            Ok(command)
        };
        thread::spawn(move || test_runner::keep_beside(command, name, &roots));
    }
    Ok(())
}
