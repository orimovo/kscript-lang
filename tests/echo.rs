//! What a program prints goes out while it runs, so a long run is not bound by
//! how much it prints (docs/language.md, "Output"). A JSON result is one
//! document and keeps the end of it.
use std::{
    fs,
    io::Read,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const LINES: usize = 40_000;
const LINE: usize = 100;

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command.env_remove("KSCRIPT_ENV");
    command
}

impl Project {
    fn new(label: &str, source: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-echo-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("main.kscript"), source).unwrap();
        Self(root)
    }

    fn cli(&self, args: &[&str]) -> Output {
        cli().current_dir(&self.0).args(args).output().unwrap()
    }

    /// The program run as a script, then as each kind of standalone build.
    fn ways(&self) -> Vec<Command> {
        let mut script = cli();
        script.arg(self.0.join("main.kscript"));
        let kinds: &[&[&str]] = if cfg!(feature = "fast-build") {
            &[&["--native"], &["--fast"]]
        } else {
            &[&[]]
        };
        let build = |(i, kind): (usize, &&[&str])| {
            let name = format!("app{i}{}", std::env::consts::EXE_SUFFIX);
            let args = [&["build", "main.kscript", "--out", &name], *kind].concat();
            let output = self.cli(&args);
            assert!(output.status.success(), "{output:?}");
            Command::new(self.0.join(name))
        };
        let builds = kinds.iter().enumerate().map(build);
        std::iter::once(script).chain(builds).collect()
    }
}

fn long(label: &str) -> Project {
    // Four times what one text can hold, each line with its number.
    Project::new(
        label,
        &format!(
            "let rest = 'x'->repeat({})\nfor i in 0..{LINES} {{ echo \"{{100000 + i}}{{rest}}\" }}",
            LINE - 7
        ),
    )
}

#[test]
fn a_program_can_print_more_than_one_text_holds() {
    for mut way in long("built").ways() {
        let output = way.output().unwrap();
        assert!(output.status.success(), "{way:?}");
        assert_eq!(output.stdout.len(), LINES * LINE, "{way:?}");
        let numbers = output.stdout.chunks(LINE).map(|line| {
            assert_eq!(line[LINE - 1], b'\n');
            std::str::from_utf8(&line[..6])
                .unwrap()
                .parse::<usize>()
                .unwrap()
        });
        assert!(numbers.eq(100_000..100_000 + LINES), "{way:?}");
    }
}

#[test]
fn a_json_result_keeps_the_end_and_counts_the_rest() {
    let result = |project: &Project| {
        let output = project.cli(&["run", "main.kscript"]);
        assert!(output.status.success());
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        answer["result"].clone()
    };
    let long = result(&long("json"));
    let kept = long["output"].as_str().unwrap();
    let omitted = long["omittedBytes"].as_u64().unwrap() as usize;
    assert!(kept.len() <= 1 << 20 && kept.len() > (1 << 20) - 2 * LINE);
    // The last line break is not part of a result.
    assert_eq!(omitted + kept.len() + 1, LINES * LINE);
    assert!(kept.lines().all(|line| line.len() == LINE - 1));
    assert!(kept.ends_with('x'));
    // The cut falls on the start of a line.
    let even = "let line = 'x'->repeat(1023)\nfor i in 0..1100 { echo line }";
    let even = result(&Project::new("even", even));
    assert_eq!(even["output"].as_str().unwrap().len(), (1 << 20) - 1);
    assert_eq!(even["omittedBytes"], (1100 << 10) - (1 << 20));
    let short = result(&Project::new("short", "echo 1\necho 2"));
    assert_eq!(short, serde_json::json!({"output": "1\n2"}));
}

#[test]
fn what_was_printed_before_a_failure_is_there() {
    let project = Project::new("failure", "let items = [1]\necho 'zq9'\necho items[0 + 5]");
    for mut way in project.ways() {
        let output = way.output().unwrap();
        assert!(!output.status.success(), "{way:?}");
        assert!(output.stdout.starts_with(b"zq9\n"), "{way:?} {output:?}");
    }
}

#[test]
fn a_program_stops_when_nobody_can_read_it() {
    let project = Project::new("closed", "for i in 0..2000000 { echo i }");
    for mut way in project.ways() {
        let mut child = way
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut some = [0; 10];
        child.stdout.take().unwrap().read_exact(&mut some).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{way:?} {output:?}");
    }
}

#[cfg(all(unix, feature = "host"))]
#[test]
fn a_line_arrives_before_the_program_waits() {
    use std::io::{BufRead, BufReader};
    let project = Project::new(
        "waits",
        "import \"acme/lib\" { run }\necho 'zq9'\nlet _ = run([\"4\"])\necho 'end'",
    );
    let lib = project.0.join("lib");
    fs::create_dir(&lib).unwrap();
    let write = |path: &std::path::Path, text: &str| fs::write(path, text).unwrap();
    write(
        &lib.join("kscript.json"),
        r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    );
    write(
        &lib.join("index.kscript"),
        "export fn run(args: list<string>): map => hostProcess(args)",
    );
    write(
        &project.0.join("kscript.json"),
        r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib","host":["exec"]}}}"#,
    );
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    let sleep = fs::canonicalize("/bin/sleep").unwrap();
    // The script has no flags of its own here. Both builds run the same code.
    for mut way in project.ways().into_iter().skip(1) {
        let mut child = way
            .arg("--exec")
            .arg(&sleep)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), "zq9");
        assert!(child.try_wait().unwrap().is_none(), "{way:?}");
        assert_eq!(lines.next().unwrap().unwrap(), "end");
        assert!(child.wait().unwrap().success(), "{way:?}");
    }
}

/// The cut falls inside a character of several bytes.
#[test]
fn a_cut_keeps_whole_characters() {
    for count in [15, 30, 90] {
        let source = format!("for i in 0..{count} {{ echo 'é'->repeat(40000 + i) }}");
        let project = Project::new(&format!("wide{count}"), &source);
        let printed: usize = (0..count).map(|i| 2 * (40_000 + i) + 1).sum();
        for way in project.ways() {
            assert_eq!({ way }.output().unwrap().stdout.len(), printed);
        }
        let output = project.cli(&["run", "main.kscript"]);
        assert!(output.status.success());
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let kept = answer["result"]["output"].as_str().unwrap();
        let omitted = answer["result"]["omittedBytes"].as_u64().unwrap() as usize;
        assert!(kept.len() <= 1 << 20 && kept.len() > (1 << 20) - 90_000);
        assert_eq!(omitted + kept.len() + 1, printed);
        assert!(kept.lines().all(|line| line.len() >= 80_000));
    }
}

#[cfg(feature = "host")]
struct Service {
    child: std::process::Child,
    address: String,
}

#[cfg(feature = "host")]
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(feature = "host")]
impl Service {
    fn start(mut command: Command) -> Self {
        use std::io::{BufRead, BufReader};
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
        let address = log.by_ref().map_while(Result::ok);
        let address = address
            .filter_map(|line| {
                let at = line.find("127.0.0.1:")?;
                let port = &line[at + 10..];
                let end = port.find(|c: char| !c.is_ascii_digit());
                Some(format!("127.0.0.1:{}", &port[..end.unwrap_or(port.len())]))
            })
            .next()
            .unwrap();
        // The rest of the log is read too.
        std::thread::spawn(move || log.for_each(drop));
        Service { child, address }
    }

    fn answers(&self) -> bool {
        use std::io::Write;
        let mut client = std::net::TcpStream::connect(&self.address).unwrap();
        client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        let mut reply = Vec::new();
        let _ = client.read_to_end(&mut reply);
        reply.starts_with(b"HTTP/1.1 200")
    }
}

/// A service that runs `source` for each request before it answers.
#[cfg(feature = "host")]
fn service(label: &str, source: &str) -> Project {
    let project = Project::new(
        label,
        &format!(
            "import \"acme/lib\" {{ receive, reply }}\nlet _ = receive()\n{source}\nlet sent = reply(\"HTTP/1.1 200 OK\\r\\nConnection: close\\r\\n\\r\\n\")"
        ),
    );
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/memory");
    fs::create_dir(project.0.join("lib")).unwrap();
    for file in ["kscript.json", "lib/kscript.json", "lib/index.kscript"] {
        fs::copy(from.join(file), project.0.join(file)).unwrap();
    }
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    project
}

#[cfg(feature = "host")]
fn services(project: &Project) -> Vec<Command> {
    services_at(project, "127.0.0.1:0")
}

/// `kscript serve`, then each kind of standalone build.
#[cfg(feature = "host")]
fn services_at(project: &Project, address: &str) -> Vec<Command> {
    let mut serve = cli();
    serve
        .current_dir(&project.0)
        .args(["serve", "main.kscript", "--listen", address]);
    let builds = project.ways().into_iter().skip(1).map(|mut way| {
        way.args(["--listen", address, "--serve"]);
        way
    });
    std::iter::once(serve).chain(builds).collect()
}

#[cfg(feature = "host")]
#[test]
fn a_service_prints_while_it_serves() {
    // More than one text holds, in characters of several bytes.
    let source = "echo 'zq9'\nfor i in 0..30 { echo 'é'->repeat(40000) }";
    for way in services(&service("serve", source)) {
        let mut service = Service::start(way);
        let mut out = service.child.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut printed = vec![0; 2 * (4 + 30 * 80_001)];
            out.read_exact(&mut printed).map(|()| printed)
        });
        assert!(service.answers() && service.answers());
        let printed = reader.join().unwrap().unwrap();
        assert!(printed.starts_with("zq9\né".as_bytes()));
        assert!(String::from_utf8(printed).is_ok());
    }
}

#[cfg(feature = "host")]
#[test]
fn a_service_keeps_the_end_of_long_output_for_json() {
    for count in [15, 30] {
        let source = format!("for i in 0..{count} {{ echo 'é'->repeat(40000) }}");
        let project = service(&format!("last{count}"), &source);
        let mut way = services(&project).remove(0);
        way.arg("--json");
        let service = Service::start(way);
        assert!((0..3).all(|_| service.answers()));
    }
}

#[cfg(feature = "host")]
#[test]
fn a_slow_reader_holds_up_no_request() {
    // In one request, and over many.
    let much = service("slow-one", "for i in 0..30 { echo 'x'->repeat(80000) }");
    let many = service("slow-many", "for i in 0..5 { echo 'x'->repeat(80000) }");
    let ways = services(&much).into_iter().map(|way| (way, 1));
    for (way, count) in ways.chain(services(&many).into_iter().map(|way| (way, 20))) {
        let mut service = Service::start(way);
        let mut out = service.child.stdout.take().unwrap();
        // It never stands still for a second.
        std::thread::spawn(move || {
            let mut some = vec![0; 80_000];
            while out.read_exact(&mut some).is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(240));
            }
        });
        let started = std::time::Instant::now();
        assert!((0..count).all(|_| service.answers()));
        assert!(started.elapsed() < std::time::Duration::from_secs(4));
    }
}

/// Workers share what waits for the reader. None of it is any request's memory.
#[cfg(feature = "host")]
#[test]
fn workers_that_print_together_keep_their_memory_and_their_lines() {
    let source = "let line = 'x'->repeat(80000)\nfor i in 0..120 { echo line }";
    for mut way in services(&service("together", source)) {
        way.args(["--memory", "40MB", "--workers", "4"]);
        let mut service = Service::start(way);
        let mut out = service.child.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut printed = vec![0; 8 * 120 * 80_001];
            out.read_exact(&mut printed).map(|()| printed)
        });
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| assert!(service.answers() && service.answers()));
            }
        });
        let printed = reader.join().unwrap().unwrap();
        let lines = printed.split(|byte| *byte == b'\n');
        assert!(
            lines
                .filter(|line| !line.is_empty())
                .all(|line| line.len() == 80_000)
        );
    }
}

/// Stop the work as soon as the lines arrive. Drain the pipe after stopping:
/// if everything came out at the end, the final number will be there too.
fn printed_early(way: &mut Command, expected: &[u8]) {
    for attempt in 0..2 {
        let mut child = way.stdout(Stdio::piped()).spawn().unwrap();
        let mut out = child.stdout.take().unwrap();
        let (ready, read) = std::sync::mpsc::channel();
        let mut lines = vec![0; expected.len()];
        let reader = std::thread::spawn(move || {
            let _ = ready.send(out.read_exact(&mut lines));
            out.read_to_end(&mut lines).unwrap();
            lines
        });
        // Only a guard against a stuck child. The final number decides the test.
        let result = read.recv_timeout(std::time::Duration::from_secs(10));
        let running = child.try_wait().unwrap().is_none();
        let _ = child.kill();
        let status = child.wait().unwrap();
        let printed = reader.join().unwrap();
        assert!(matches!(result, Ok(Ok(()))), "{way:?}: {result:?}");
        // A busy runner may schedule the reader only after the child exits.
        if attempt == 0 && status.success() && printed.len() > expected.len() {
            continue;
        }
        assert_eq!(printed, expected, "{way:?}");
        assert!(
            running && !status.success(),
            "{way:?} exited early: {status}"
        );
        return;
    }
}

/// A line that says what comes next is there while that runs.
#[test]
fn the_first_line_does_not_wait_for_long_work() {
    // Few steps, and long even when compiled.
    let source = "echo 'zq9'\nvar n = 0\nlet text = 'ab'->repeat(400000)\n\
                  for i in 0..400 { n = n + text->replace('a', 'c').length }\necho n";
    let project = Project::new("first", source);
    for mut way in project.ways() {
        printed_early(&mut way, b"zq9\n");
    }
}

/// Neither does one that was printed right after another.
#[test]
fn a_later_line_does_not_wait_for_long_work() {
    let source = "echo 'zq9'\necho 'zq8'\nvar n = 0\nlet text = 'ab'->repeat(400000)\n\
                  for i in 0..400 { n = n + text->replace('a', 'c').length\n\
                  for j in 0..2000 { n = n + j % 3 } }\necho n";
    let project = Project::new("later", source);
    for mut way in project.ways() {
        printed_early(&mut way, b"zq9\nzq8\n");
    }
}

/// What went wrong is no part of what a program prints.
#[test]
fn a_failure_is_not_mixed_into_the_output() {
    let project = Project::new("apart", "let items = [1]\necho 'zq9'\necho items[0 + 5]");
    let output = project.cli(&["main.kscript"]);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(output.stdout, b"zq9\n");
    let report: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["code"], "KS_INDEX");
    // With nothing printed it is a document of its own, as with `--json`.
    fs::write(
        project.0.join("silent.kscript"),
        "let items = [1]\necho items[0 + 5]",
    )
    .unwrap();
    for args in [
        &["main.kscript", "--json"][..],
        &["silent.kscript"],
        &["missing.kscript"],
    ] {
        let output = project.cli(args);
        assert!(!output.status.success());
        assert!(serde_json::from_slice::<serde_json::Value>(&output.stdout).is_ok());
    }
}

/// The writer frees it, so a run that prints on and on keeps its room.
#[cfg(feature = "host")]
#[test]
fn what_a_service_printed_is_not_the_requests_memory() {
    let source = "let line = 'x'->repeat(80000)\nfor i in 0..240 { echo line }";
    for mut way in services(&service("printed", source)) {
        way.args(["--memory", "16MB"]);
        let mut service = Service::start(way);
        let mut out = service.child.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut printed = vec![0; 240 * 80_001];
            out.read_exact(&mut printed)
        });
        assert!(service.answers());
        reader.join().unwrap().unwrap();
    }
}

/// Each request fails, which is a line on standard error.
#[cfg(feature = "host")]
#[test]
fn a_service_goes_on_when_nobody_reads_its_log() {
    use std::io::{BufRead, BufReader, Write};
    let project = service("log", "let none: list<int> = []\necho none[3]");
    for mut way in services(&project) {
        let (log, full) = std::io::pipe().unwrap();
        let child = way.stdout(Stdio::null()).stderr(full.try_clone().unwrap());
        let child = child.spawn().unwrap();
        drop(way);
        let mut line = String::new();
        let mut log = BufReader::new(log);
        log.read_line(&mut line).unwrap();
        let address = line.trim().rsplit(' ').next().unwrap().to_owned();
        let service = Service { child, address };
        // It fills what the system holds, and then waits as the service would.
        let mut other = full;
        let filler = std::thread::spawn(move || other.write_all(&vec![b'.'; 4 << 20]));
        std::thread::sleep(std::time::Duration::from_millis(300));
        for _ in 0..5 {
            let mut client = std::net::TcpStream::connect(&service.address).unwrap();
            let limit = std::time::Duration::from_secs(3);
            client.set_read_timeout(Some(limit)).unwrap();
            client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
            let mut reply = Vec::new();
            let _ = client.read_to_end(&mut reply);
            assert!(reply.starts_with(b"HTTP/1.1 500"));
        }
        drop(log);
        assert!(filler.join().unwrap().is_err());
    }
}

/// Others can have filled it before the service writes its first line.
#[cfg(all(feature = "host", unix))]
#[test]
fn a_service_starts_when_nobody_reads_its_log() {
    use std::io::Write;
    let project = service("started", "let none: list<int> = []\necho none[3]");
    // It cannot say where it listens. The system gives none of these ports to
    // whoever asks for any.
    let address = (std::process::id()..)
        .map(|n| format!("127.0.0.1:{}", 20_000 + n % 12_000))
        .find(|address| std::net::TcpListener::bind(address).is_ok())
        .unwrap();
    for mut way in services_at(&project, &address) {
        let (_log, full) = full_log();
        let child = way.stdout(Stdio::null()).stderr(full);
        let child = child.spawn().unwrap();
        let address = address.clone();
        let mut service = Service { child, address };
        let mut client = loop {
            if let Ok(client) = std::net::TcpStream::connect(&service.address) {
                break client;
            }
            assert!(service.child.try_wait().unwrap().is_none());
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        // Only a service that stands still takes this long.
        let limit = std::time::Duration::from_secs(60);
        client.set_read_timeout(Some(limit)).unwrap();
        client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        let mut reply = Vec::new();
        client.read_to_end(&mut reply).unwrap();
        assert!(reply.starts_with(b"HTTP/1.1 500"));
    }
}

/// A pipe that others have filled, and its reader.
#[cfg(all(feature = "host", unix))]
fn full_log() -> (std::os::unix::net::UnixStream, std::os::fd::OwnedFd) {
    use std::{io::Write, os::unix::net::UnixStream};
    let (log, mut full) = UnixStream::pair().unwrap();
    full.set_nonblocking(true).unwrap();
    for size in [4096, 1] {
        while full.write(&vec![b'.'; size]).is_ok() {}
    }
    full.set_nonblocking(false).unwrap();
    (log, full.into())
}

/// Its port is taken, or its options are wrong.
#[cfg(all(feature = "host", unix))]
#[test]
fn a_service_that_cannot_start_ends_when_nobody_reads_its_log() {
    let project = service("refused", "");
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();
    // `kscript serve` has other options and codes.
    for way in services_at(&project, &address).split_off(1) {
        for (first, last, status) in [
            (&[][..], &[][..], 3),
            (&["--gc-stats"], &[], 3),
            (&[], &["--memory", "1MB"], 3),
            (&[], &["no-such-word"], 2),
        ] {
            let (_log, full) = full_log();
            let mut service = Command::new(way.get_program());
            service.args(first).args(way.get_args()).args(last);
            let child = service.stdout(Stdio::null()).stderr(full).spawn().unwrap();
            drop(service);
            let address = address.clone();
            let mut service = Service { child, address };
            let started = std::time::Instant::now();
            let ended = loop {
                if let Some(ended) = service.child.try_wait().unwrap() {
                    break ended;
                }
                // Only a service that stands still takes this long.
                assert!(
                    started.elapsed().as_secs() < 60,
                    "{way:?} {first:?} {last:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            assert_eq!(ended.code(), Some(status), "{way:?} {first:?} {last:?}");
        }
    }
}

/// Only a service leaves without its reader. The word alone makes none.
#[cfg(all(feature = "host", unix))]
#[test]
fn a_program_that_is_no_service_waits_for_its_reader() {
    use std::io::Read;
    let project = Project::new("no-service", "echo 1\n");
    for way in project.ways().split_off(1) {
        let start = |log: Stdio| {
            let mut program = Command::new(way.get_program());
            program.args(["--serve", "no-such-word"]);
            program.stdout(Stdio::null()).stderr(log).spawn().unwrap()
        };
        let (mut log, full) = full_log();
        let mut child = start(full.into());
        // A service would be gone after one second.
        std::thread::sleep(std::time::Duration::from_secs(3));
        let mut told = Vec::new();
        log.read_to_end(&mut told).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(2), "{way:?}");
        assert_ne!(told.last(), Some(&b'.'), "{way:?}");
        // Nobody is there at all.
        let (reader, closed) = std::os::unix::net::UnixStream::pair().unwrap();
        drop(reader);
        let mut child = start(std::os::fd::OwnedFd::from(closed).into());
        assert_eq!(child.wait().unwrap().code(), Some(2), "{way:?}");
    }
}

#[cfg(feature = "host")]
#[test]
fn a_service_that_cannot_start_says_why_after_all_it_printed() {
    let project = service("why", "");
    let source = fs::read_to_string(project.0.join("main.kscript")).unwrap();
    let (import, rest) = source.split_once('\n').unwrap();
    let lines = "for i in 0..2000 { echo 'x'->repeat(99) }";
    let source = format!("{import}\n{lines}\n{rest}");
    fs::write(project.0.join("main.kscript"), source).unwrap();
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();
    for mut way in services_at(&project, &address).split_off(1) {
        let output = way.output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{way:?}");
        assert_eq!(output.stdout.len(), 2000 * 100, "{way:?}");
        assert!(output.stderr.starts_with(b"KS_IO"), "{way:?}");
        assert!(output.stderr.ends_with(b"\n"), "{way:?}");
    }
}

#[cfg(feature = "host")]
#[test]
fn a_service_goes_on_when_nobody_reads_what_it_prints() {
    let source = "for i in 0..10 { echo 'x'->repeat(80000) }";
    let open = service("open", source);
    let closed = service("closed-service", source);
    let ways = services(&open).into_iter().map(|way| (way, false));
    let ways = ways.chain(services(&closed).into_iter().map(|way| (way, true)));
    for (way, gone) in ways {
        let mut service = Service::start(way);
        // Open and full, or closed.
        let unread = service.child.stdout.take().filter(|_| !gone);
        let started = std::time::Instant::now();
        assert!((0..20).all(|_| service.answers()));
        assert!(started.elapsed() < std::time::Duration::from_secs(4));
        drop(unread);
        assert!(service.answers());
    }
}
