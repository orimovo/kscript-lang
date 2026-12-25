//! `--watch` and `--parallel` start this program again. A new process sees the
//! files as they are now and shares nothing with another one.

use crate::{Result, json::json};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};

/// The same program with the same settings, to run `args` of `kscript test`.
fn again(args: &[String], environment: &str, human: bool) -> Result<Command> {
    let program = std::env::current_exe().map_err(|_| json!({"code":"KS_TEST_PROCESS"}))?;
    let mut command = Command::new(program);
    command.arg("test").args(args);
    #[cfg(all(feature = "host", feature = "ide"))]
    if crate::modules::at_once() {
        // Before `--locked`, which stays last.
        let mut all: Vec<_> = args.to_vec();
        let at = all.len() - usize::from(all.last().is_some_and(|a| a == "--locked"));
        all.splice(at..at, ["--jobs".to_owned(), "now".to_owned()]);
        command = Command::new(command.get_program());
        command.arg("test").args(all);
    }
    if !human {
        command.arg("--json");
    }
    if environment != "prod" {
        command.env("KSCRIPT_ENV", environment);
    }
    Ok(command)
}

/// The report of one test file run by another process.
pub(super) fn one(args: &[String], environment: &str, exact: bool) -> Result<Vec<Value>> {
    let output = again(args, environment, false)?
        .env("KSCRIPT_TEST_WORKER", if exact { "exact" } else { "part" })
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| json!({"code":"KS_TEST_PROCESS"}))?;
    let mut report: Value =
        serde_json::from_slice(&output.stdout).map_err(|_| json!({"code":"KS_TEST_PROCESS"}))?;
    match report["result"]["cases"].take() {
        Value::Array(cases) => Ok(cases),
        _ => Err(report["diagnostics"][0].take()),
    }
}

/// Every KScript file and manifest under a folder, with when it was written.
fn seen(root: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_owned()];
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
            } else if name.ends_with(".kscript") || name == "kscript.json" {
                found.push((entry.path(), meta.len(), meta.modified().ok()));
            }
        }
    }
    found.sort();
    found
}

/// Runs, then again after each saved file, until the person stops it.
pub(super) fn watch(
    args: &[String],
    root: &Path,
    environment: &str,
    human: bool,
) -> Result<std::process::ExitCode> {
    loop {
        let before = seen(root);
        again(args, environment, human)?
            .status()
            .map_err(|_| json!({"code":"KS_TEST_PROCESS"}))?;
        if human {
            eprintln!("\nWaiting for a saved file. Ctrl+C stops.");
        }
        while seen(root) == before {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}
