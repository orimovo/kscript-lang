//! `log.send`: the function of the application that kscript.json names gets each
//! error line, apart from the work that logged it.
#![cfg(feature = "host")]
use crate::support::program::Program;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const LOG: &str = r#"export fn write(level: string, message: string, name: string?, fields: map = {}) { hostLog(level, message, name, fields) }
"#;
const FILES: &str = "export fn add(name: string, text: string) { hostAppend(name, text) }\n";
const HEAD: &str = r#"import "acme/log" as log
import "acme/files" as files

export fn report(line: string): bool {
    files.add("got.jsonl", line + "\n")
    log.write("error", "from the function itself", null)
    return true
}
"#;

fn library(name: &str) -> String {
    json!({"schemaVersion": 1, "name": format!("acme/{name}"), "kind": "library",
        "version": "1.0.0", "exports": {".": "index.kscript"}, "dependencies": {}})
    .to_string()
}

fn program(log: Value, source: &str) -> Program {
    let mut own = json!({"schemaVersion": 1, "dependencies": {
        "acme/log": {"path": "log"},
        "acme/files": {"path": "files", "host": ["edit"]}}});
    if !log.is_null() {
        own["log"] = log;
    }
    let program = Program::new(&format!("{HEAD}{source}"))
        .file("kscript.json", &own.to_string())
        .file("log/kscript.json", &library("log"))
        .file("log/index.kscript", LOG)
        .file("files/kscript.json", &library("files"))
        .file("files/index.kscript", FILES);
    program.run(&["lock", "main.kscript"]);
    program
}

fn got(program: &Program) -> Vec<Value> {
    let text = fs::read_to_string(program.0.join("got.jsonl")).unwrap_or_default();
    let lines = text.lines();
    lines
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn run(program: &Program, flags: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&program.0)
        .args(["run", "main.kscript"])
        .args(flags)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

const ENTRIES: &str = r#"
let key: hidden string = "s3cret"
log.write("warn", "not sent", null)
log.write("error", "not saved", null, {id: 4, key: key})
"#;

#[test]
fn each_error_line_is_given_once_and_hides_what_is_hidden() {
    let program = program(json!({"send": "report"}), ENTRIES);
    let written = run(&program, &["--edit", "."]);
    assert!(written.contains("from the function itself"), "{written}");
    let got = got(&program);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["message"], "not saved");
    assert_eq!(got[0]["key"], "<hidden>");
}

#[test]
fn only_the_application_names_the_function() {
    let program = program(Value::Null, ENTRIES);
    run(&program, &["--edit", "."]);
    assert!(got(&program).is_empty());
    // A library cannot name one.
    let mut own: Value = serde_json::from_str(&library("log")).unwrap();
    own["log"] = json!({"send": "report"});
    let program = program.file("log/kscript.json", &own.to_string());
    let refused = program.invoke("check", &[], 1);
    assert_eq!(refused["code"], "KS_MANIFEST", "{refused}");
}

#[test]
fn the_function_has_the_rights_of_the_run_and_no_more() {
    let program = program(json!({"send": "report"}), ENTRIES);
    let written = run(&program, &[]);
    assert!(
        written.contains("The log.send function failed"),
        "{written}"
    );
    assert!(got(&program).is_empty());
}

/// The function runs on a thread of its own, with the rights of the run.
#[test]
fn the_function_may_read_the_computer_when_the_run_may() {
    let named = HEAD.replace("line + \"\\n\"", "\"{os.user != null}\\n\"");
    let made =
        program(json!({"send": "report"}), "").file("main.kscript", &format!("{named}{ENTRIES}"));
    made.run(&["lock", "main.kscript"]);
    let written = run(&made, &["--edit", ".", "--read-computer"]);
    assert!(
        !written.contains("The log.send function failed"),
        "{written}"
    );
    let text = fs::read_to_string(made.0.join("got.jsonl")).unwrap();
    assert_eq!(text, "true\n");
}

#[test]
fn a_minute_takes_sixty_lines() {
    let source = "for i in 0..90 { log.write(\"error\", \"many\", null) }\n";
    let program = program(json!({"send": "report"}), source);
    run(&program, &["--edit", "."]);
    // Sixty, or more when the run crosses into a new minute.
    let count = got(&program).len();
    assert!((60..=90).contains(&count), "{count}");
}

#[test]
fn check_wants_one_line_in() {
    let wrong = HEAD.replace("line: string)", "line: string, more: string)");
    let wrong = wrong.replace("line + \"\\n\"", "more");
    let made = program(json!({"send": "report"}), "").file("main.kscript", &wrong);
    made.run(&["lock", "main.kscript"]);
    let refused = made.invoke("check", &[], 1);
    assert_eq!(refused["code"], "KS_SIGNATURE", "{refused}");
    // Another script of the project has no such function, and runs.
    let other = program(json!({"send": "elsewhere"}), "echo 1\n");
    assert_eq!(other.invoke("run", &[], 0)["output"], "1");
}

/// A program built either way sends its lines as a run does.
#[test]
fn a_built_program_gives_its_lines_too() {
    let program = program(json!({"send": "report"}), ENTRIES);
    for flags in [&[][..], &["--native"]] {
        let name = format!("app{}{}", flags.concat(), std::env::consts::EXE_SUFFIX);
        let app = program.0.join(name).to_str().unwrap().to_owned();
        let made = program.run(&[&["build", "main.kscript", "--out", &app], flags].concat());
        assert!(made["result"].is_object(), "{made}");
        let _ = fs::remove_file(program.0.join("got.jsonl"));
        let output = Command::new(app)
            .current_dir(&program.0)
            .args(["--edit", "."])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let got = got(&program);
        assert_eq!(got.len(), 1, "{flags:?} {got:?} {output:?}");
        assert_eq!(got[0]["message"], "not saved");
    }
}

#[test]
fn the_function_ends_with_the_deadline_of_the_run() {
    let endless = HEAD.replace("    files.add(", "    while true {}\n    files.add(");
    let made =
        program(json!({"send": "report"}), "").file("main.kscript", &format!("{endless}{ENTRIES}"));
    made.run(&["lock", "main.kscript"]);
    let began = Instant::now();
    let written = run(&made, &["--edit", ".", "--deadline", "2"]);
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    let told = "The log.send function failed: KS_TIMEOUT";
    assert!(written.contains(told), "{written}");
    for flags in [&[][..], &["--native"]] {
        let name = format!("end{}{}", flags.concat(), std::env::consts::EXE_SUFFIX);
        let app = made.0.join(name).to_str().unwrap().to_owned();
        let built = made.run(&[&["build", "main.kscript", "--out", &app], flags].concat());
        assert!(built["result"].is_object(), "{built}");
        let output = Command::new(app)
            .current_dir(&made.0)
            .args(["--edit", ".", "--deadline", "2"])
            .output()
            .unwrap();
        let written = String::from_utf8(output.stderr).unwrap();
        assert!(written.contains(told), "{flags:?} {written}");
    }
}

#[test]
fn the_function_writes_to_a_folder_that_has_a_name() {
    let named = HEAD.replace("\"got.jsonl\"", "\"out:got.jsonl\"");
    let made =
        program(json!({"send": "report"}), "").file("main.kscript", &format!("{named}{ENTRIES}"));
    made.run(&["lock", "main.kscript"]);
    fs::create_dir(made.0.join("kept")).unwrap();
    let written = run(&made, &["--edit", "out=kept"]);
    assert!(
        !written.contains("The log.send function failed"),
        "{written}"
    );
    let text = fs::read_to_string(made.0.join("kept/got.jsonl")).unwrap();
    assert!(text.contains("not saved"), "{text}");
}

#[test]
fn an_environment_can_name_another_function_or_the_first_one() {
    let other = r#"
export fn elsewhere(line: string): bool {
    files.add("other.jsonl", line + "\n")
    return true
}
"#;
    let made = program(json!({"send": "report"}), "")
        .file("main.kscript", &format!("{HEAD}{other}{ENTRIES}"));
    let text = fs::read_to_string(made.0.join("kscript.json")).unwrap();
    let mut own: Value = serde_json::from_str(&text).unwrap();
    own["environments"] = json!({"staging": {"log": {"send": "elsewhere"}}, "quiet": {}});
    let made = made.file("kscript.json", &own.to_string());
    made.run(&["lock", "main.kscript"]);
    run(&made, &["--edit", ".", "--env", "staging"]);
    assert!(got(&made).is_empty(), "{:?}", got(&made));
    let there = fs::read_to_string(made.0.join("other.jsonl")).unwrap();
    assert!(there.contains("not saved"), "{there}");
    run(&made, &["--edit", ".", "--env", "quiet"]);
    assert_eq!(got(&made).len(), 1);
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_failed_request_is_given_and_its_answer_does_not_wait() {
    // The function takes long for each line, and a request still answers.
    let site = r#"import "acme/files" as files
import "acme/web" as web

export fn report(line: string): bool {
    var turns = 0
    while turns < 1000000 { turns += 1 }
    files.add("got.jsonl", line + "\n")
    return true
}
let head = web.head()
let list = [1]
web.reply("{list[5]} {head}")
"#;
    let web = r#"export fn head(): string => hostReceive("\r\n\r\n")
export fn reply(text: string) {
    hostSend("HTTP/1.1 200 OK\r\nContent-Length: {text.length}\r\nConnection: close\r\n\r\n{text}")
}
"#;
    let own = json!({"schemaVersion": 1, "log": {"send": "report"}, "dependencies": {
        "acme/web": {"path": "web", "host": ["listen"]},
        "acme/files": {"path": "files", "host": ["edit"]}}});
    let program = Program::new(site)
        .file("kscript.json", &own.to_string())
        .file("web/kscript.json", &library("web"))
        .file("web/index.kscript", web)
        .file("files/kscript.json", &library("files"))
        .file("files/index.kscript", FILES);
    program.run(&["lock", "main.kscript"]);
    let child = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&program.0)
        .args([
            "serve",
            "main.kscript",
            "--listen",
            "127.0.0.1:0",
            "--edit",
            ".",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let mut log = BufReader::new(server.0.stderr.take().unwrap()).lines();
    let address = loop {
        let Some(line) = log.next() else {
            let mut said = String::new();
            server
                .0
                .stdout
                .take()
                .unwrap()
                .read_to_string(&mut said)
                .unwrap();
            panic!("the server did not start: {said}");
        };
        let line = line.unwrap();
        if let Some(address) = line.strip_prefix("LISTENING ") {
            break address.to_owned();
        }
    };
    let began = Instant::now();
    for _ in 0..2 {
        let mut stream = std::net::TcpStream::connect(&address).unwrap();
        write!(stream, "GET /a HTTP/1.1\r\nHost: local\r\n\r\n").unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        assert!(text.starts_with("HTTP/1.1 500"), "{text}");
    }
    let answered = began.elapsed();
    let until = Instant::now() + Duration::from_secs(60);
    while got(&program).is_empty() {
        assert!(Instant::now() < until, "no line came");
        std::thread::sleep(Duration::from_millis(50));
    }
    let took = began.elapsed();
    assert!(answered < took, "{answered:?} {took:?}");
    let line = &got(&program)[0];
    assert_eq!(
        (&line["message"], &line["error"]),
        (&json!("request failed"), &json!("KS_INDEX"))
    );
}

/// Parity row 17-008: the stop is for the script, also while the function runs.
#[cfg(unix)]
#[test]
fn ctrl_c_reaches_the_script_while_the_function_runs() {
    let source = r#"
export fn slow(line: string): bool {
    try {
        files.add("busy", "yes")
        while true { }
    } finally {
        files.add("swept", "yes")
    }
    return true
}
try {
    log.write("error", "not saved", null)
    files.nap(1m)
} finally {
    files.add("tidied", "yes")
}
"#;
    let nap = "export fn nap(time: duration): bool => hostSleep(time)\n";
    let program = program(json!({"send": "slow"}), source)
        .file("files/index.kscript", &format!("{FILES}{nap}"));
    program.run(&["lock", "main.kscript"]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&program.0)
        .args(["main.kscript", "--edit", "."])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let since = Instant::now();
    while !program.0.join("busy").exists() {
        assert!(since.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(10));
    }
    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert!(program.0.join("tidied").exists());
}

/// A program that the function starts is its own: the end of a script that has
/// a `finally` kills none, without a Ctrl+C.
#[cfg(unix)]
#[test]
fn a_program_of_the_function_outlives_a_script_with_finally() {
    let source = r#"
export fn sent(line: string): bool {
    let done = runner.start("sleep 2; echo kept")
    files.add("told", "{done.code} {done.output}")
    return true
}
try {
    log.write("error", "not saved", null)
    files.nap(500ms)
} finally {
    echo "tidied"
}
"#;
    let nap = "export fn nap(time: duration): bool => hostSleep(time)\n";
    // `--exec` names the program, not a link to it, and the list its arguments.
    let shell = fs::canonicalize("/bin/sh").unwrap();
    let shell = shell.to_str().unwrap();
    let start = "export fn start(line: string): map => hostProcess([\"-c\", line], 30s)\n";
    let program = program(json!({"send": "sent"}), "")
        .file(
            "main.kscript",
            &format!("import \"acme/runner\" as runner\n{HEAD}{source}"),
        )
        .file("files/index.kscript", &format!("{FILES}{nap}"))
        .file("runner/kscript.json", &library("runner"))
        .file("runner/index.kscript", start);
    let text = fs::read_to_string(program.0.join("kscript.json")).unwrap();
    let mut own: Value = serde_json::from_str(&text).unwrap();
    own["dependencies"]["acme/runner"] = json!({"path": "runner", "host": ["exec"]});
    let program = program.file("kscript.json", &own.to_string());
    program.run(&["lock", "main.kscript"]);
    let flags = ["--edit", ".", "--exec", shell];
    for how in [None, Some(&[][..]), Some(&["--native"])] {
        let _ = fs::remove_file(program.0.join("told"));
        let mut command = match how {
            None => {
                let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
                command.arg("main.kscript");
                command
            }
            Some(how) => {
                let name = format!("app{}", how.len());
                let app = program.0.join(name);
                let build = ["build", "main.kscript", "--out", app.to_str().unwrap()];
                let made = program.run(&[&build[..], how].concat());
                assert!(made["result"].is_object(), "{made}");
                Command::new(app)
            }
        };
        let output = command
            .current_dir(&program.0)
            .args(flags)
            .output()
            .unwrap();
        assert!(output.status.success(), "{how:?} {output:?}");
        let told = fs::read_to_string(program.0.join("told")).unwrap_or_default();
        assert_eq!(told.trim(), "0 kept", "{how:?} {output:?}");
    }
}

/// A script waits ten seconds for its waiting lines as it ends. A program that
/// the function runs then ends with it, and no other one starts.
#[cfg(unix)]
#[test]
fn a_script_that_stops_waiting_leaves_no_program_of_the_function_behind() {
    let source = r#"
export fn sent(line: string): bool {
    let done = runner.start("echo >> DIR/began; sleep 4; echo >> DIR/lived")
    return done.code == 0
}
log.write("error", "one", null)
log.write("error", "two", null)
log.write("error", "three", null)
"#;
    let start = "export fn start(line: string): map => hostProcess([\"-c\", line], 30s)\n";
    let ways: [(&str, Option<&[&str]>); 3] = [
        ("run", None),
        ("fast", Some(&[])),
        ("native", Some(&["--native"])),
    ];
    let shell = fs::canonicalize("/bin/sh").unwrap();
    let shell = shell.to_str().unwrap();
    std::thread::scope(|scope| {
        for (name, how) in ways {
            scope.spawn(move || {
                let program = program(json!({"send": "sent"}), "")
                    .file(
                        "main.kscript",
                        &format!("import \"acme/runner\" as runner\n{HEAD}{source}"),
                    )
                    .file("runner/kscript.json", &library("runner"))
                    .file("runner/index.kscript", start);
                let text = fs::read_to_string(program.0.join("kscript.json")).unwrap();
                let mut own: Value = serde_json::from_str(&text).unwrap();
                own["dependencies"]["acme/runner"] = json!({"path": "runner", "host": ["exec"]});
                let program = program.file("kscript.json", &own.to_string());
                // A program does not begin in this folder.
                let main = fs::read_to_string(program.0.join("main.kscript")).unwrap();
                let main = main.replace("DIR", program.0.to_str().unwrap());
                let program = program.file("main.kscript", &main);
                program.run(&["lock", "main.kscript"]);
                let mut command = match how {
                    None => {
                        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
                        command.arg("main.kscript");
                        command
                    }
                    Some(how) => {
                        let app = program.0.join("app");
                        let build = ["build", "main.kscript", "--out", app.to_str().unwrap()];
                        let made = program.run(&[&build[..], how].concat());
                        assert!(made["result"].is_object(), "{made}");
                        Command::new(app)
                    }
                };
                let flags = ["--edit", ".", "--exec", shell];
                let output = command
                    .current_dir(&program.0)
                    .args(flags)
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{name} {output:?}");
                // Longer than any program that is left could still run.
                std::thread::sleep(Duration::from_secs(5));
                let count = |file: &str| {
                    let text = fs::read_to_string(program.0.join(file)).unwrap_or_default();
                    text.lines().count()
                };
                let (began, lived) = (count("began"), count("lived"));
                assert_eq!((began, lived), (3, 2), "{name} {output:?}");
            });
        }
    });
}

/// The same on Windows, where a program of its own stands for the shell.
#[cfg(windows)]
#[test]
fn on_windows_a_script_that_stops_waiting_leaves_no_program_of_the_function() {
    let source = r#"
export fn sent(line: string): bool {
    let done = runner.start("DIR")
    return done.code == 0
}
log.write("error", "one", null)
log.write("error", "two", null)
log.write("error", "three", null)
"#;
    let start = "export fn start(folder: string): map => hostProcess([folder], 30s)\n";
    let program = program(json!({"send": "sent"}), "")
        .file(
            "main.kscript",
            &format!("import \"acme/runner\" as runner\n{HEAD}{source}"),
        )
        .file("runner/kscript.json", &library("runner"))
        .file("runner/index.kscript", start)
        .file(
            "waits.rs",
            r#"use std::io::Write;
fn main() {
    let folder = std::env::args().nth(1).unwrap();
    let add = |name: &str| {
        let path = format!("{folder}/{name}");
        let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
        writeln!(file.unwrap()).unwrap();
    };
    add("began");
    std::thread::sleep(std::time::Duration::from_secs(4));
    add("lived");
}"#,
        );
    let text = fs::read_to_string(program.0.join("kscript.json")).unwrap();
    let mut own: Value = serde_json::from_str(&text).unwrap();
    own["dependencies"]["acme/runner"] = json!({"path": "runner", "host": ["exec"]});
    let program = program.file("kscript.json", &own.to_string());
    let folder = program.0.to_str().unwrap().replace('\\', "/");
    let main = fs::read_to_string(program.0.join("main.kscript")).unwrap();
    let program = program.file("main.kscript", &main.replace("DIR", &folder));
    // Outside the project: a program in a folder that a run may change is
    // refused.
    let outside = Program::new("");
    let helper = outside.0.join("waits.exe");
    let made = Command::new("rustc")
        .arg(program.0.join("waits.rs"))
        .arg("-o")
        .arg(&helper)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    program.run(&["lock", "main.kscript"]);
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("main.kscript")
        .current_dir(&program.0)
        .args(["--edit", ".", "--exec"])
        .arg(&helper)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    // Longer than any program that is left could still run.
    std::thread::sleep(Duration::from_secs(5));
    let count = |file: &str| {
        let text = fs::read_to_string(program.0.join(file)).unwrap_or_default();
        text.lines().count()
    };
    assert_eq!((count("began"), count("lived")), (3, 2), "{output:?}");
}
