//! `kscript serve --with-worker` and `--with-scheduler`: `kscript worker` and
//! `kscript schedule` of the project, each in a process of its own beside the
//! server, with the rights that were typed for it. Only while developing. A
//! saved file starts them again, and they end when the server does.
use crate::{Result, diagnostic};
use std::{
    env,
    path::Path,
    process::{Child, Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant, SystemTime},
};

/// Set for a process started here, and for those of `--workers`. It stops when
/// its input ends, which also happens when the process that started it is gone.
pub(crate) const HELPER: &str = "KSCRIPT_WORKER_HELPER";
/// The options of `serve` that the two take too: rights, settings and limits.
const SHARED: &str = "read write edit exec read-env pass-env service connect env docker memory steps deadline log-level log-format";
const LOOK: Duration = Duration::from_millis(500);
/// Most entries of the project that are looked at for a change.
const ENTRIES: usize = 10_000;

struct Beside {
    commands: Vec<&'static str>,
    options: Vec<String>,
}

static BESIDE: OnceLock<Beside> = OnceLock::new();

/// Takes the two switches out of the words of `kscript serve`.
pub(crate) fn take(args: &mut Vec<String>) {
    if args.first().is_none_or(|command| command != "serve") {
        return;
    }
    let mut commands = vec![];
    let script = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    let mut at = 0;
    args.retain(|arg| {
        at += 1;
        let command = match arg.as_str() {
            "--with-worker" => "worker",
            "--with-scheduler" => "schedule",
            _ => return true,
        };
        if at > script {
            return true;
        }
        if !commands.contains(&command) {
            commands.push(command);
        }
        false
    });
    if !commands.is_empty() {
        let options = shared(args);
        let _ = BESIDE.set(Beside { commands, options });
    }
}

fn shared(args: &[String]) -> Vec<String> {
    let mut options = vec![];
    let mut args = args.iter().take_while(|arg| *arg != "--").peekable();
    while let Some(arg) = args.next() {
        let Some(flag) = arg.strip_prefix("--") else {
            continue;
        };
        let (name, joined) = match flag.split_once('=') {
            Some((name, _)) => (name, true),
            None => (flag, false),
        };
        if SHARED.split(' ').any(|shared| shared == name) {
            options.push(arg.clone());
            if !joined {
                options.extend(args.next_if(|value| !value.starts_with('-')).cloned());
            }
        }
    }
    options
}

/// The count and the newest time of the sources and manifests of the project.
fn sources(root: &Path) -> (usize, Option<SystemTime>) {
    let (mut count, mut newest, mut seen) = (0, None, 0);
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > ENTRIES {
                return (count, newest);
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            // A link is not followed.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(entry.path());
            } else if name.ends_with(".kscript") || name.starts_with("kscript.") {
                count += 1;
                newest = newest.max(entry.metadata().and_then(|m| m.modified()).ok());
            }
        }
    }
    (count, newest)
}

fn spawn(command: &str, options: &[String]) -> Option<Child> {
    let program = env::current_exe().ok()?;
    let mut child = Command::new(program);
    child.arg(command).args(options);
    child.env(HELPER, "1").stdin(Stdio::piped()).spawn().ok()
}

fn follow(command: &str, options: &[String], root: &Path) {
    let mut seen = sources(root);
    let mut child = spawn(command, options);
    loop {
        thread::sleep(LOOK);
        let now = sources(root);
        if now == seen {
            // One that ended by itself has said why, and waits for a change.
            continue;
        }
        seen = now;
        if let Some(mut old) = child.take() {
            old.stdin = None;
            // It finishes its job first. One that does not is ended.
            let until = Instant::now() + Duration::from_secs(60);
            while matches!(old.try_wait(), Ok(None)) && Instant::now() < until {
                thread::sleep(LOOK);
            }
            let _ = old.kill();
            let _ = old.wait();
        }
        child = spawn(command, options);
    }
}

/// Starts what was asked for, once the server is about to answer.
pub(crate) fn start(developing: bool) -> Result<()> {
    let Some(beside) = BESIDE.get() else {
        return Ok(());
    };
    if !developing {
        return Err(diagnostic(
            "KS_TOOL_ENVIRONMENT",
            "--with-worker and --with-scheduler are for developing. A server runs its worker and scheduler as programs of their own",
        ));
    }
    let root =
        env::current_dir().map_err(|_| diagnostic("KS_INPUT", "Cannot read the project folder"))?;
    for command in &beside.commands {
        let root = root.clone();
        thread::spawn(move || follow(command, &beside.options, &root));
    }
    Ok(())
}
