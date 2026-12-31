//! `--watch` and `--parallel` start this program again. A new process sees the
//! files as they are now and shares nothing with another one.

use crate::{Result, json::json};
use serde_json::Value;
#[cfg(feature = "ide")]
use std::time::Instant;
use std::{
    io::Read,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    time::{Duration, SystemTime},
};

/// The same program with the same settings, to run `args` of `kscript test`.
fn again(args: &[String], environment: &str, human: bool) -> Result<Command> {
    let own = || crate::this_program(false).map_err(|_| json!({"code":"KS_TEST_PROCESS"}));
    let mut command = own()?;
    command.arg("test").args(args);
    #[cfg(all(feature = "host", feature = "ide"))]
    if crate::modules::at_once() {
        // Before `--locked`, which stays last.
        let mut all: Vec<_> = args.to_vec();
        let at = all.len() - usize::from(all.last().is_some_and(|a| a == "--locked"));
        all.splice(at..at, ["--jobs".to_owned(), "now".to_owned()]);
        command = own()?;
        command.arg("test").args(all);
    }
    // `--offline` of this run, or lists that it could not fetch.
    #[cfg(all(feature = "host", feature = "ide"))]
    if !crate::modules::may_fetch() {
        command.arg("--offline");
    }
    if !human {
        command.arg("--json");
    }
    if environment != "prod" {
        command.env("KSCRIPT_ENV", environment);
    }
    Ok(command)
}

/// Set for a process that a run started. It says what `--filter` means to a
/// process of `--parallel`.
pub(super) const PARENT: &str = "KSCRIPT_TEST_WORKER";
/// Added to what it says when the file is inside a library.
pub(super) const LIBRARY: &str = " library";

/// Whether the run that started this process found its file inside a library.
pub(super) fn told_library() -> bool {
    std::env::var(PARENT).is_ok_and(|said| said.ends_with(LIBRARY))
}

/// A started process. Its input stays open as long as this one lives.
struct Started {
    child: Child,
    _input: Option<ChildStdin>,
}

impl Started {
    fn wait(mut self) -> std::io::Result<std::process::ExitStatus> {
        self.child.wait()
    }
}

fn start(command: &mut Command) -> Result<Started> {
    let mut child = command
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| json!({"code":"KS_TEST_PROCESS"}))?;
    // Taken, or waiting for the process would close it.
    let _input = child.stdin.take();
    Ok(Started { child, _input })
}

/// In a started process: ends it when the one that started it is gone, however
/// that one was stopped. Its input closes then.
pub(super) fn end_with_parent() {
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        #[cfg(feature = "host")]
        crate::test_data::abandon();
        std::process::exit(130);
    });
}

/// The report of one test file run by another process.
pub(super) fn one(
    args: &[String],
    environment: &str,
    exact: bool,
    library: bool,
) -> Result<Vec<Value>> {
    let mut command = again(args, environment, false)?;
    command
        .env(
            PARENT,
            format!(
                "{}{}",
                if exact { "exact" } else { "part" },
                if library { LIBRARY } else { "" }
            ),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut worker = start(&mut command)?;
    let failed = || json!({"code":"KS_TEST_PROCESS"});
    let mut answer = Vec::new();
    let mut out = worker.child.stdout.take().ok_or_else(failed)?;
    out.read_to_end(&mut answer).map_err(|_| failed())?;
    worker.wait().map_err(|_| failed())?;
    let mut report: Value = serde_json::from_slice(&answer).map_err(|_| failed())?;
    match report["result"]["cases"].take() {
        Value::Array(cases) => Ok(cases),
        _ => Err(report["diagnostics"][0].take()),
    }
}

/// Every KScript file and manifest under the folders, with when it was written.
fn seen(roots: &[PathBuf]) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let mut found = Vec::new();
    let mut folders = roots.to_vec();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || matches!(name.as_ref(), "target" | "node_modules") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() && found.len() + folders.len() < 100_000 {
                folders.push(entry.path());
            } else if [".kscript", ".ks.css", ".ks.scss", ".ks.sass"]
                .iter()
                .any(|end| name.ends_with(end))
                || name == "kscript.json"
            {
                found.push((entry.path(), meta.len(), meta.modified().ok()));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Runs, then again after each saved file, until the person stops it.
pub(super) fn watch(
    args: &[String],
    roots: &[PathBuf],
    environment: &str,
    human: bool,
) -> Result<std::process::ExitCode> {
    let command = || {
        let mut command = again(args, environment, human)?;
        command.env(PARENT, "watch");
        Ok(command)
    };
    rerun(command, roots, human)
}

/// Runs what `command` gives now, and again after each saved file below `roots`.
pub(super) fn rerun(
    command: impl Fn() -> Result<Command>,
    roots: &[PathBuf],
    human: bool,
) -> Result<std::process::ExitCode> {
    loop {
        let before = seen(roots);
        start(&mut command()?)?
            .wait()
            .map_err(|_| json!({"code":"KS_TEST_PROCESS"}))?;
        if human {
            eprintln!("\nWaiting for a saved file. Ctrl+C stops.");
        }
        while seen(roots) == before {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

/// How often `--watch` and the processes beside `serve` look at the files.
#[cfg(feature = "ide")]
const LOOK: Duration = Duration::from_millis(300);

/// What a stopped script has to finish (docs/language.md#ctrlc), and a little
/// for the time it takes to notice the signal.
#[cfg(feature = "ide")]
const STOP_TIME: Duration = Duration::from_millis(5500);

/// `run --watch`: runs what `command` gives, and starts it again after each
/// saved file below `roots`, also while it still runs.
#[cfg(feature = "ide")]
pub(super) fn restart(
    command: impl Fn() -> Result<Command>,
    roots: &[PathBuf],
    stops: impl Fn() -> usize,
) -> Result<std::process::ExitCode> {
    let failed = || json!({"code":"KS_TEST_PROCESS"});
    loop {
        let before = seen(roots);
        // It keeps this input: a script may ask its person.
        let mut child = command()?.spawn().map_err(|_| failed())?;
        let mut waiting = false;
        loop {
            if stops() > 0 {
                // Ctrl+C reached the program too, and its `finally` blocks run.
                // It has the time that a stopped script has, unless somebody
                // asks again.
                let until = Instant::now() + STOP_TIME;
                while stops() < 2
                    && Instant::now() < until
                    && child.try_wait().map_err(|_| failed())?.is_none()
                {
                    std::thread::sleep(LOOK / 10);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Ok(std::process::ExitCode::from(130));
            }
            if !waiting && child.try_wait().map_err(|_| failed())?.is_some() {
                waiting = true;
                eprintln!("\nWaiting for a saved file. Ctrl+C stops.");
            }
            if seen(roots) != before {
                break;
            }
            std::thread::sleep(LOOK);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Keeps one process of `serve` running. One that ended is started again after
/// a saved file, and with `again` one that runs is too.
#[cfg(feature = "ide")]
pub(super) fn keep(
    command: impl Fn() -> Result<Command>,
    name: &str,
    roots: &[PathBuf],
    again: bool,
) {
    loop {
        let mut before = seen(roots);
        // Its input stays open as long as this process lives.
        let started = command().and_then(|mut command| start(&mut command));
        let mut started = started.ok();
        if started.is_none() {
            eprintln!("NOTE Cannot start kscript {name}");
        }
        loop {
            if let Some(one) = &mut started
                && let Ok(Some(status)) = one.child.try_wait()
            {
                eprintln!("NOTE kscript {name} ended ({status}). It starts again after a save");
                started = None;
            }
            let now = seen(roots);
            if now != before {
                if again || started.is_none() {
                    break;
                }
                before = now;
            }
            std::thread::sleep(LOOK);
        }
        if let Some(mut one) = started {
            let _ = one.child.kill();
            let _ = one.child.wait();
        }
    }
}
