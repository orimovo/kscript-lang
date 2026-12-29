//! A process between the runner and each program that a test starts. It holds
//! one end of a pipe from the runner: when the runner is gone, however it was
//! stopped, the program and what it started end with it. The program has a
//! group of its own, so what a terminal sends to the runner's group reaches
//! only the runner and the guard, and the guard stays to end things.

use std::{
    ffi::OsString,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// Set for such a process. It names the folder of built programs, or nothing.
pub(crate) const GUARD: &str = "KSCRIPT_TEST_GUARD";

/// The runner's own `SystemRoot`, for the guard alone: the variables of a
/// program must not choose which `taskkill.exe` ends it.
const SYSTEM_ROOT: &str = "KSCRIPT_TEST_SYSTEM_ROOT";

/// Gives it to a guard, after the variables of its program.
pub(super) fn own_root(guard: &mut Command) {
    if let Some(root) = std::env::var_os("SystemRoot").filter(|_| cfg!(windows)) {
        guard.env(SYSTEM_ROOT, root);
    }
}

/// The same for a program of `process.run`: it gets only its own variables.
pub(super) const PLAIN: &str = "process";
/// One of `process.start`: what it leaves running ends with it too.
pub(super) const STARTED: &str = "started";

/// Whether this is a folder of built programs, the only thing a guard removes:
/// `kscript-built-` and 32 hex digits, directly among the temporary files.
fn built(folder: &Path) -> bool {
    let temp = std::env::temp_dir().canonicalize();
    let random = folder
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("kscript-built-"));
    temp.is_ok_and(|temp| folder.parent() == Some(temp.as_path()))
        && random.is_some_and(|r| r.len() == 32 && r.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The command that runs `command` under a guard.
pub(super) fn over(command: &Command, folder: Option<PathBuf>) -> std::io::Result<Command> {
    let mut guard = crate::this_program(false)?;
    guard.arg(command.get_program()).args(command.get_args());
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => guard.env(name, value),
            None => guard.env_remove(name),
        };
    }
    if let Some(at) = command.get_current_dir() {
        guard.current_dir(at);
    }
    guard.env(GUARD, folder.unwrap_or_default());
    own_root(&mut guard);
    Ok(guard)
}

/// What the runner writes to the guard: the input of the program, with its
/// length before it. The pipe then stays open.
pub(super) fn framed(input: &str) -> Vec<u8> {
    framed_bytes(input.as_bytes())
}

pub(super) fn framed_bytes(input: &[u8]) -> Vec<u8> {
    let mut all = (input.len() as u64).to_le_bytes().to_vec();
    all.extend_from_slice(input);
    all
}

/// The guard itself: its words are the program and its words.
pub(crate) fn watch_over(folder: OsString) -> ! {
    // A handler that does nothing, not an ignored signal: the program would
    // inherit that.
    let started = folder == STARTED;
    let plain = started || folder == PLAIN;
    let folder = if plain { OsString::new() } else { folder };
    if ctrlc::set_handler(|| {}).is_err() || !(folder.is_empty() || built(Path::new(&folder))) {
        std::process::exit(3);
    }
    let gone = Arc::new(AtomicBool::new(false));
    let remove = || {
        if !folder.is_empty() {
            let _ = std::fs::remove_dir_all(&folder);
        }
    };
    let mut words = std::env::args_os().skip(1);
    let mut pipe = std::io::stdin();
    let mut length = [0; 8];
    let read = pipe.read_exact(&mut length).ok().and_then(|()| {
        let mut given = vec![0; usize::try_from(u64::from_le_bytes(length)).ok()?];
        pipe.read_exact(&mut given).ok()?;
        Some(given)
    });
    let (Some(program), Some(given)) = (words.next(), read) else {
        remove();
        std::process::exit(130);
    };
    let mut command = Command::new(program);
    command
        .args(words)
        .env_remove(GUARD)
        .env_remove(SYSTEM_ROOT);
    command.stdin(Stdio::piped());
    if plain {
        // The guard was told which version to be. The program was not.
        command.env_remove("KSCRIPT_USE");
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    // CREATE_NEW_PROCESS_GROUP
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x200);
    let child = command.spawn();
    let Ok(mut child) = child else {
        std::process::exit(3);
    };
    if let Some(mut stdin) = child.stdin.take() {
        // A script that reads none of it closes the pipe.
        thread::spawn(move || stdin.write_all(&given));
    }
    let closed = gone.clone();
    thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        closed.store(true, Ordering::Relaxed);
    });
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            // A program that a signal ended has no code, and its caller is
            // told the same without the guard.
            #[cfg(unix)]
            if plain && status.code().is_none() {
                let _ = Command::new("/bin/kill")
                    .args(["-KILL", &std::process::id().to_string()])
                    .status();
            }
            #[cfg(unix)]
            if started {
                kill_group(child.id());
            }
            std::process::exit(status.code().unwrap_or(3));
        }
        if gone.load(Ordering::Relaxed) {
            stop(&mut child);
            remove();
            std::process::exit(130);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Ends a program and what it started. Each is stopped before its own are
/// looked for, so that none is started in between.
#[cfg(unix)]
pub(super) fn stop(child: &mut std::process::Child) {
    let signal = |name: &str, id: u32| {
        let _ = Command::new("/bin/kill")
            .args([name, &id.to_string()])
            .stderr(Stdio::null())
            .status();
    };
    let mut found = vec![child.id()];
    let mut next = 0;
    while next < found.len() {
        let id = found[next];
        signal("-STOP", id);
        for started in started_by(id) {
            if !found.contains(&started) {
                found.push(started);
            }
        }
        next += 1;
    }
    for id in found.into_iter().skip(1) {
        signal("-KILL", id);
    }
    // And its group, for one that had already lost its parent. Only a program
    // under a guard leads a group.
    kill_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
fn kill_group(leader: u32) {
    let _ = Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{leader}")])
        .stderr(Stdio::null())
        .status();
}

/// The programs that this one started.
#[cfg(target_os = "linux")]
fn started_by(parent: u32) -> Vec<u32> {
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    processes
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter(|id| {
            let stat = std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
            // The name is in brackets and may hold spaces.
            let after = stat.rsplit_once(')').map_or("", |(_, after)| after);
            after.split_whitespace().nth(1) == Some(&parent.to_string())
        })
        .collect()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn started_by(parent: u32) -> Vec<u32> {
    let listed = Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,ppid="])
        .output();
    let text = listed.map_or_else(|_| Vec::new(), |out| out.stdout);
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let id = words.next()?.parse().ok()?;
            (words.next()?.parse() == Ok(parent)).then_some(id)
        })
        .collect()
}

#[cfg(windows)]
pub(super) fn stop(child: &mut std::process::Child) {
    // In a guard, the variables are those of its program.
    let root = std::env::var_os(SYSTEM_ROOT).or_else(|| std::env::var_os("SystemRoot"));
    let root = root.map(PathBuf::from);
    if let Some(root) = root.filter(|root| root.is_absolute()) {
        let _ = Command::new(root.join(r"System32\taskkill.exe"))
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(not(any(unix, windows)))]
pub(super) fn stop(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}
