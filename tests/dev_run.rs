//! The developer switches: `run --watch`, `--timings` and `--trace`, and
//! `serve --with-scheduler`. `--with-worker` is in worker.rs.
#![cfg(all(feature = "host", feature = "ide", feature = "debug"))]
use crate::edit_files::Project;
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const PROGRAM: &str = r#"import "acme/files" as files
fn twice(n: int): int => n * 2
fn main() {
    echo twice(1) + twice(2) + files.text("seed").length
}
"#;

/// Ends a command that does not end by itself.
struct Stop(Child);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn project(name: &str, file: &str, source: &str) -> Project {
    let project = Project::new(&format!("dev-{name}"));
    project.write("seed", "abc");
    project.write(file, source);
    project.ok(&["lock", file]);
    project
}

fn command(project: &Project, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command
        .current_dir(&project.0)
        .env_remove("KSCRIPT_ENV")
        .args(args);
    command
}

fn run(project: &Project, args: &[&str]) -> Output {
    command(project, args).output().unwrap()
}

fn until(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn lines(stream: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let _ = tell.send(line);
        }
    });
    told
}

fn wait_for(told: &mpsc::Receiver<String>, part: &str) -> String {
    let wait = Duration::from_secs(30);
    std::iter::from_fn(|| told.recv_timeout(wait).ok())
        .find(|line| line.contains(part))
        .unwrap_or_else(|| panic!("never said {part}"))
}

/// Parity rows 14-111, 14-112, 14-113 and 15-011.
#[test]
fn a_timed_run_with_rights_says_each_phase_and_writes_a_trace() {
    let project = project("trace", "main.kscript", PROGRAM);
    let root = project.0.to_str().unwrap();
    let out = run(
        &project,
        &[
            "run",
            "main.kscript",
            "--timings",
            "--trace",
            "run.json",
            "--read",
            root,
        ],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains('9'));
    let said = String::from_utf8_lossy(&out.stderr);
    for phase in ["load ", "compile ", "run "] {
        assert!(said.contains(phase), "{said}");
    }
    assert!(said.lines().any(|line| line.ends_with("twice")), "{said}");
    let trace = fs::read_to_string(project.0.join("run.json")).unwrap();
    let trace: Value = serde_json::from_str(&trace).unwrap();
    let mut open = Vec::new();
    let mut calls = 0;
    let mut time = 0.0;
    for event in trace["traceEvents"].as_array().unwrap() {
        let name = event["name"].as_str().unwrap();
        match event["ph"].as_str().unwrap() {
            "X" => continue,
            "B" => open.push(name),
            "E" => assert_eq!(open.pop(), Some(name), "{trace}"),
            other => panic!("{other}"),
        }
        calls += usize::from(name == "twice" && event["ph"] == "B");
        let at = event["ts"].as_f64().unwrap();
        assert!(at >= time, "{trace}");
        time = at;
    }
    assert_eq!((calls, open.len()), (2, 0), "{trace}");

    let out = run(&project, &["check", "main.kscript", "--timings"]);
    assert!(out.status.success(), "{out:?}");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("main.kscript: load "), "{said}");
    assert!(said.contains(" compile "), "{said}");
}

#[test]
fn a_trace_is_never_written_over_a_source_or_a_manifest() {
    let project = project("over", "main.kscript", PROGRAM);
    for file in ["main.kscript", "kscript.json"] {
        let before = fs::read_to_string(project.0.join(file)).unwrap();
        let out = run(&project, &["run", "main.kscript", "--trace", file]);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert_eq!(fs::read_to_string(project.0.join(file)).unwrap(), before);
    }
}

/// A script cannot declare a parameter that a switch would take from it.
#[test]
fn no_parameter_has_the_name_of_a_switch() {
    let project = Project::new("dev-names");
    for name in ["watch", "trace", "withWorker", "withScheduler"] {
        project.write(
            "main.kscript",
            &format!("fn main({name}: bool = false) {{}}\n"),
        );
        let out = run(&project, &["check", "main.kscript", "--json"]);
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("KS_SIGNATURE"),
            "{name}: {out:?}"
        );
    }
}

/// Parity row 05-041.
#[test]
fn a_watched_run_runs_again_after_a_save() {
    let project = project("watch", "main.kscript", "echo \"one\"\n");
    let mut child = command(&project, &["run", "main.kscript", "--watch"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let printed = lines(child.stdout.take().unwrap());
    let said = lines(child.stderr.take().unwrap());
    let _stop = Stop(child);
    wait_for(&printed, "one");
    wait_for(&said, "Waiting for a saved file");
    project.write("main.kscript", "echo \"second\"\n");
    wait_for(&printed, "second");

    let out = run(
        &project,
        &["run", "main.kscript", "--watch", "--env", "prod"],
    );
    assert_eq!(out.status.code(), Some(3), "{out:?}");
}

/// Parity row 14-113: a running site.
#[test]
fn a_developed_site_says_how_long_each_request_took() {
    let project = Project::new("dev-timed-site");
    web(&project);
    project.ok(&["lock", "main.kscript"]);
    let mut child = command(
        &project,
        &["serve", "main.kscript", "--listen", "127.0.0.1:0", "--dev"],
    )
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    let said = lines(child.stderr.take().unwrap());
    let _stop = Stop(child);
    let line = wait_for(&said, "127.0.0.1:");
    let port = line.split("127.0.0.1:").nth(1).unwrap();
    let port = port.split(|c: char| !c.is_ascii_digit()).next().unwrap();
    let mut client = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    let request = format!("GET /slow HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    client.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    let _ = client.read_to_string(&mut reply);
    let line = wait_for(&said, "GET /slow 200 ");
    assert!(line.ends_with(" ms"), "{line}");
}

/// `acme/web` listens and answers every request.
pub(crate) fn web(project: &Project) {
    let folder = project.0.join("web");
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("kscript.json"),
        r#"{"schemaVersion":1,"name":"acme/web","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    )
    .unwrap();
    fs::write(
        folder.join("index.kscript"),
        "export fn next(): string => hostReceive(\"\\r\\n\\r\\n\")\n\
         export fn reply(text: string): bool => hostSend(text)\n",
    )
    .unwrap();
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/web":{"path":"web","host":["listen"]},
        "acme/files":{"path":"files","host":["read","write","edit"]}}}"#,
    );
    project.write(
        "main.kscript",
        "import \"acme/web\" { next, reply }\nlet _ = next()\n\
         let sent = reply(\"HTTP/1.1 200 OK\\r\\nContent-Length: 2\\r\\nConnection: close\\r\\n\\r\\nok\")\n",
    );
}

/// Parity rows 10-081 and 15-085. The scheduler has the rights of the site,
/// sees a saved file, and ends with the site.
#[test]
fn serve_keeps_the_scheduler_beside_the_site() {
    let project = Project::new("dev-scheduler");
    web(&project);
    let schedule = |letter: &str| {
        format!(
            "import \"acme/files\" as files\nfn main(words?: list<string>): int {{\n    let kept = files.append(\"rounds\", \"{letter}\")\n    return 0\n}}\n"
        )
    };
    project.write("schedule.kscript", &schedule("a"));
    project.write("rounds", "");
    project.ok(&["lock", "main.kscript"]);
    project.ok(&["lock", "schedule.kscript"]);
    let root = project.0.to_str().unwrap();
    let args = [
        "serve",
        "main.kscript",
        "--listen",
        "127.0.0.1:0",
        "--with-scheduler",
        "--read",
        root,
        "--edit",
        root,
    ];
    let mut child = command(&project, &args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let said = lines(child.stderr.take().unwrap());
    let stop = Stop(child);
    let rounds = || fs::read_to_string(project.0.join("rounds")).unwrap();
    until(|| rounds() == "a");
    wait_for(&said, "kscript schedule ended");
    project.write("schedule.kscript", &schedule("b"));
    until(|| rounds() == "ab");
    // A round that never ends by itself shows that nothing outlives the site.
    project.write(
        "schedule.kscript",
        "import \"acme/files\" as files\nfn main(words?: list<string>): int {\n    let kept = files.append(\"rounds\", \"x\")\n    return 75\n}\n",
    );
    until(|| rounds().len() > 4);
    drop(stop);
    std::thread::sleep(Duration::from_secs(8));
    let after = rounds();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(rounds(), after);

    let mut locked = args.to_vec();
    locked.push("--locked");
    let out = run(&project, &locked);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("--locked"));

    let mut args = args.to_vec();
    args.extend(["--env", "prod"]);
    let out = run(&project, &args);
    assert_eq!(out.status.code(), Some(3), "{out:?}");
}

/// A trace takes the place of an earlier trace and of nothing else.
#[test]
fn a_trace_replaces_only_a_trace() {
    let project = project("replace", "main.kscript", PROGRAM);
    let root = project.0.to_str().unwrap();
    let traced = |file: &str| {
        let args = ["run", "main.kscript", "--trace", file, "--read", root];
        run(&project, &args)
    };
    let first = traced("run.json");
    assert!(first.status.success(), "{first:?}");
    let again = traced("run.json");
    assert!(again.status.success(), "{again:?}");
    for (file, text) in [("data.json", "{\"a\":1}"), ("empty.json", "")] {
        project.write(file, text);
        let out = traced(file);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert_eq!(fs::read_to_string(project.0.join(file)).unwrap(), text);
    }
    #[cfg(unix)]
    {
        let link = project.0.join("link.json");
        std::os::unix::fs::symlink("run.json", &link).unwrap();
        let before = fs::read_to_string(project.0.join("run.json")).unwrap();
        let out = traced("link.json");
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(link.symlink_metadata().unwrap().is_symlink());
        let after = fs::read_to_string(project.0.join("run.json")).unwrap();
        assert_eq!(after, before);
    }
}

/// `child.kill` is SIGKILL, which the watcher cannot act on. Its program ends
/// all the same: only then is the error stream that both hold closed.
#[test]
fn a_killed_watcher_leaves_no_program_behind() {
    let project = Project::new("dev-killed");
    web(&project);
    project.ok(&["lock", "main.kscript"]);
    let args = ["run", "main.kscript", "--listen", "127.0.0.1:0", "--watch"];
    let mut child = command(&project, &args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let said = lines(child.stderr.take().unwrap());
    let mut stop = Stop(child);
    wait_for(&said, "127.0.0.1:");
    stop.0.kill().unwrap();
    stop.0.wait().unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        match said.recv_timeout(Duration::from_millis(100)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            _ => assert!(Instant::now() < end, "the program still runs"),
        }
    }
}

/// Ctrl+C at a terminal reaches the watcher and its program. The `finally` of
/// the program has its time, and a second Ctrl+C ends both at once.
#[cfg(unix)]
#[test]
fn ctrl_c_under_watch_lets_finally_finish() {
    use std::os::unix::process::CommandExt;
    let project = Project::new("dev-tidy");
    fs::create_dir(project.0.join("form")).unwrap();
    project.write(
        "form/index.kscript",
        "export fn nap(time: duration): bool => hostSleep(time)\n",
    );
    project.write(
        "form/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/form","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    );
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/form":{"path":"form"}}}"#,
    );
    project.write(
        "main.kscript",
        "import \"acme/form\" as form\ntry {\n    echo \"start\"\n    form.nap(10m)\n} finally {\n    echo \"tidying\"\n    form.nap(2s)\n    echo \"tidied\"\n}\n",
    );
    project.ok(&["lock", "main.kscript"]);
    for twice in [false, true] {
        let mut child = command(&project, &["main.kscript", "--watch"])
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let printed = lines(child.stdout.take().unwrap());
        let group = format!("-{}", child.id());
        let interrupt = || {
            let sent = Command::new("kill")
                .args(["-INT", "--", &group])
                .status()
                .unwrap();
            assert!(sent.success());
        };
        let mut stop = Stop(child);
        wait_for(&printed, "start");
        std::thread::sleep(Duration::from_millis(300));
        let since = Instant::now();
        interrupt();
        wait_for(&printed, "tidying");
        if twice {
            interrupt();
        } else {
            wait_for(&printed, "tidied");
        }
        let status = stop.0.wait().unwrap();
        assert_eq!(status.code(), Some(130), "{status:?}");
        let took = since.elapsed();
        assert_eq!(took < Duration::from_millis(1900), twice, "{took:?}");
    }
}
