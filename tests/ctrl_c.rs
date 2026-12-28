//! `finally` when Ctrl+C stops a script (parity row 17-008).
#![cfg(unix)]
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const KSCRIPT: &str = env!("CARGO_BIN_EXE_kscript");

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, source: &str) -> Self {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-stop-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Self(dir)
    }

    /// The script, then what `build` and `build --native` make of it.
    fn ways(&self) -> Vec<Command> {
        let mut script = Command::new(KSCRIPT);
        script.arg("main.kscript").current_dir(&self.0);
        let mut ways = vec![script];
        for (name, flags) in [("built", &[][..]), ("native", &["--native"])] {
            let made = Command::new(KSCRIPT)
                .args(["build", "main.kscript", "--out", name])
                .args(flags)
                .current_dir(&self.0)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
            ways.push(Command::new(self.0.join(name)));
        }
        ways
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn interrupt(child: &Child) {
    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
}

/// Starts the program, sends Ctrl+C after its first line, and again after each
/// further line that `again` names. Gives the exit code, the other lines and
/// how long it took from the first signal.
fn stopped(mut command: Command, again: Option<&str>) -> (Option<i32>, Vec<String>, Duration) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "start");
    // The program is then inside its `try`.
    std::thread::sleep(Duration::from_millis(300));
    let since = Instant::now();
    interrupt(&child);
    let mut shown = vec![];
    for line in lines {
        let line = line.unwrap();
        if again == Some(line.as_str()) {
            interrupt(&child);
        }
        shown.push(line);
    }
    let status = child.wait().unwrap();
    let mut said = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(said.is_empty(), "{said}");
    (status.code(), shown, since.elapsed())
}

const LOOP: &str = r#"fn work() {
    var n = 0
    while true { n += 1 }
}
try {
    try {
        echo "start"
        work()
    } catch {
        echo "caught"
    } finally {
        echo "tidied"
    }
} catch Math {
    echo "math"
} finally {
    echo "outer"
}
echo "after"
"#;

#[test]
fn each_finally_runs_and_no_catch_does() {
    let folder = Folder::new("loop", LOOP);
    for way in folder.ways() {
        let (code, shown, _) = stopped(way, None);
        assert_eq!(
            (code, shown),
            (Some(130), vec!["tidied".into(), "outer".into()])
        );
    }
}

const HANG: &str = r#"try {
    echo "start"
    while true { }
} finally {
    echo "tidying"
    while true { }
}
"#;

#[test]
fn a_finally_has_five_seconds_and_a_second_signal_ends_at_once() {
    let folder = Folder::new("hang", HANG);
    for way in folder.ways() {
        let (code, shown, took) = stopped(way, None);
        assert_eq!((code, shown), (Some(130), vec!["tidying".into()]));
        assert!(took >= Duration::from_secs(4), "{took:?}");
    }
    let mut script = Command::new(KSCRIPT);
    script.arg("main.kscript").current_dir(&folder.0);
    let (code, _, took) = stopped(script, Some("tidying"));
    assert_eq!(code, Some(130));
    assert!(took < Duration::from_secs(4), "{took:?}");
}

#[test]
fn a_program_without_a_finally_ends_by_the_signal() {
    let folder = Folder::new("plain", "echo \"start\"\nwhile true { }\n");
    for way in folder.ways() {
        let (code, shown, _) = stopped(way, None);
        assert_eq!((code, shown), (None, vec![]));
    }
}

#[cfg(feature = "host")]
fn answered(name: &str, mut command: Command) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    out.read_line(&mut first).unwrap();
    assert_eq!(first, "start\n", "{name}");
    std::thread::sleep(Duration::from_millis(300));
    interrupt(&child);
    std::thread::sleep(Duration::from_millis(300));
    // The end of the input answers the question of `finally`.
    drop(child.stdin.take());
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    let ran = child.wait_with_output().unwrap();
    assert_eq!(ran.status.code(), Some(130), "{name}: {rest} {ran:?}");
    assert!(rest.contains("nothing"), "{name}: {rest:?} {ran:?}");
}

/// A wait ends for Ctrl+C, and `finally` still has the rights of the script.
#[cfg(feature = "host")]
#[test]
fn a_wait_ends_and_finally_keeps_its_rights() {
    for (name, wait) in [("ask", "form.ask(\"? \")"), ("sleep", "form.nap(10m)")] {
        let source = format!(
            "import \"acme/form\" as form\ntry {{\n    echo \"start\"\n    {wait}\n}} finally {{\n    echo form.ask(\"end \") ?? \"nothing\"\n}}\n"
        );
        let folder = Folder::new(name, &source);
        fs::create_dir(folder.0.join("form")).unwrap();
        fs::write(
            folder.0.join("form/index.kscript"),
            "export fn ask(question: string): string? => hostAsk(question)\nexport fn nap(time: duration): bool => hostSleep(time)\n",
        )
        .unwrap();
        fs::write(
            folder.0.join("form/kscript.json"),
            r#"{"schemaVersion":1,"name":"acme/form","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
        )
        .unwrap();
        fs::write(
            folder.0.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{"acme/form":{"path":"form","host":["ask"]}}}"#,
        )
        .unwrap();
        for args in [
            &["lock", "main.kscript"][..],
            &["build", "main.kscript", "--out", "built"],
        ] {
            let made = Command::new(KSCRIPT)
                .args(args)
                .current_dir(&folder.0)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        let mut script = Command::new(KSCRIPT);
        script.arg("main.kscript").current_dir(&folder.0);
        for command in [script, Command::new(folder.0.join("built"))] {
            answered(name, command);
        }
    }
}

/// A program that says it started, and seven seconds later that it lived on.
#[cfg(feature = "host")]
const OUTLIVES: &str = r#"fn main() {
    let file = std::env::args().nth(1).unwrap();
    std::fs::write(format!("{file}.started"), "").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(7));
    std::fs::write(format!("{file}.lived"), "").unwrap();
}"#;

/// A project whose script starts `OUTLIVES` through a package.
#[cfg(feature = "host")]
fn starting(name: &str, body: &str) -> (Folder, Vec<(&'static str, Command)>) {
    let folder = Folder::new(name, &format!("import \"acme/run\" as run\n{body}"));
    let dir = &folder.0;
    fs::write(dir.join("helper.rs"), OUTLIVES).unwrap();
    let helper = dir.join("helper");
    let made = Command::new("rustc")
        .arg(dir.join("helper.rs"))
        .arg("-o")
        .arg(&helper)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    fs::create_dir(dir.join("run")).unwrap();
    fs::write(
        dir.join("run/index.kscript"),
        "export fn start(file: string): map => hostProcess([file], 30s)\n",
    )
    .unwrap();
    fs::write(
        dir.join("run/kscript.json"),
        r#"{"schemaVersion":1,"name":"acme/run","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("kscript.json"),
        r#"{"schemaVersion":1,"dependencies":{"acme/run":{"path":"run","host":["exec"]}}}"#,
    )
    .unwrap();
    let kscript = |args: &[&str]| {
        let made = Command::new(KSCRIPT)
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    };
    kscript(&["lock", "main.kscript"]);
    kscript(&["build", "main.kscript", "--out", "built"]);
    kscript(&["build", "main.kscript", "--out", "native", "--native"]);
    let mut script = Command::new(KSCRIPT);
    script.arg("main.kscript");
    let mut ways = vec![("script", script)];
    ways.push(("built", Command::new(dir.join("built"))));
    ways.push(("native", Command::new(dir.join("native"))));
    for (_, way) in &mut ways {
        way.current_dir(dir).arg("--exec").arg(&helper);
    }
    (folder, ways)
}

/// Starts the program in a group of its own, waits until `ready`, sends one
/// Ctrl+C to the `whole` group or to the script alone, and waits for the end.
#[cfg(feature = "host")]
fn signalled(mut command: Command, ready: impl Fn(&str) -> bool, whole: bool) -> (i32, String) {
    use std::os::unix::process::CommandExt;
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut said = String::new();
    while !ready(&said) {
        assert_ne!(out.read_line(&mut said).unwrap(), 0, "{said}");
    }
    let target = match whole {
        true => format!("-{}", child.id()),
        false => child.id().to_string(),
    };
    let sent = Command::new("kill")
        .args(["-INT", "--", &target])
        .status()
        .unwrap();
    assert!(sent.success());
    out.read_to_string(&mut said).unwrap();
    (child.wait().unwrap().code().unwrap_or(-1), said)
}

#[cfg(feature = "host")]
#[test]
fn a_program_that_finally_starts_ends_within_the_time_of_the_stop() {
    let body =
        "try {\n    echo \"start\"\n    while true { }\n} finally {\n    run.start(\"late\")\n}\n";
    let (folder, ways) = starting("late", body);
    for (name, way) in ways {
        let since = Instant::now();
        let (code, said) = signalled(way, |said| said.contains("start"), true);
        assert_eq!(code, 130, "{name}: {said}");
        assert!(folder.0.join("late.started").exists(), "{name}");
        std::thread::sleep(Duration::from_secs(8).saturating_sub(since.elapsed()));
        assert!(!folder.0.join("late.lived").exists(), "{name}");
        fs::remove_file(folder.0.join("late.started")).unwrap();
    }
}

#[cfg(feature = "host")]
#[test]
fn a_signal_to_the_script_alone_ends_its_wait_for_a_program() {
    let body = "try {\n    echo \"start\"\n    run.start(\"first\")\n} finally {\n    echo \"tidied\"\n}\n";
    let (folder, ways) = starting("alone", body);
    let started = folder.0.join("first.started");
    for (name, way) in ways {
        let since = Instant::now();
        let ready = |said: &str| {
            while !said.is_empty() && !started.exists() {
                std::thread::sleep(Duration::from_millis(10));
            }
            !said.is_empty()
        };
        let (code, said) = signalled(way, ready, false);
        assert_eq!(code, 130, "{name}: {said}");
        assert!(said.contains("tidied"), "{name}: {said}");
        std::thread::sleep(Duration::from_secs(8).saturating_sub(since.elapsed()));
        assert!(!folder.0.join("first.lived").exists(), "{name}");
        fs::remove_file(&started).unwrap();
    }
}

#[cfg(feature = "host")]
#[test]
fn a_second_signal_leaves_no_program_behind() {
    let body =
        "try {\n    echo \"start\"\n    while true { }\n} finally {\n    run.start(\"late\")\n}\n";
    let (folder, ways) = starting("twice", body);
    let started = folder.0.join("late.started");
    for (name, mut way) in ways {
        let since = Instant::now();
        let mut child = way.stdout(Stdio::piped()).spawn().unwrap();
        let mut said = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut said)
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        interrupt(&child);
        while !started.exists() {
            assert!(since.elapsed() < Duration::from_secs(5), "{name}");
            std::thread::sleep(Duration::from_millis(10));
        }
        interrupt(&child);
        assert_eq!(child.wait().unwrap().code(), Some(130), "{name}");
        std::thread::sleep(Duration::from_secs(8));
        assert!(!folder.0.join("late.lived").exists(), "{name}");
        fs::remove_file(&started).unwrap();
    }
}
