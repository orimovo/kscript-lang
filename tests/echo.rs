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

#[cfg(feature = "host")]
#[test]
fn a_service_prints_while_it_serves() {
    use std::io::{BufRead, BufReader, Write};
    let project = Project::new(
        "serve",
        "import \"acme/lib\" { receive, reply }\nlet _ = receive()\necho 'zq9'\nlet sent = reply(\"HTTP/1.1 200 OK\\r\\nConnection: close\\r\\n\\r\\n\")",
    );
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/memory");
    fs::create_dir(project.0.join("lib")).unwrap();
    for file in ["kscript.json", "lib/kscript.json", "lib/index.kscript"] {
        fs::copy(from.join(file), project.0.join(file)).unwrap();
    }
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    let mut child = cli()
        .current_dir(&project.0)
        .args(["serve", "main.kscript", "--listen", "127.0.0.1:0"])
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
    let mut client = std::net::TcpStream::connect(address).unwrap();
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let mut line = String::new();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let read = out.read_line(&mut line);
    let _ = child.kill();
    child.wait().unwrap();
    read.unwrap();
    assert_eq!(line, "zq9\n");
}
