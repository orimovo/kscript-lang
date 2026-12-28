//! What a program logs: one line for each entry on standard error, never a
//! hidden value, and nothing at all in a test. The library `kscript/log` is
//! these three calls.
#![cfg(feature = "host")]
use crate::support::program::{Program, rejects};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Output},
};

const LIBRARY: &str = r#"export fn write(level: string, message: string, name: string?, fields: map = {}) { hostLog(level, message, name, fields) }
export fn enabled(level: string): bool => hostLogs(level)
"#;
const ENTRIES: &str = "export fn entries(): list => hostLogged()\n";

/// Two libraries with no right at all.
fn libraries(program: Program) -> Program {
    let library = |name: &str| {
        json!({"schemaVersion": 1, "name": format!("acme/{name}"), "kind": "library",
            "version": "1.0.0", "exports": {".": "index.kscript"}, "capabilities": [],
            "dependencies": {}})
        .to_string()
    };
    let own = json!({"schemaVersion": 1, "dependencies": {
        "acme/log": {"path": "log"}, "acme/entries": {"path": "entries"}}});
    program
        .file("kscript.json", &own.to_string())
        .file("log/kscript.json", &library("log"))
        .file("log/index.kscript", LIBRARY)
        .file("entries/kscript.json", &library("entries"))
        .file("entries/index.kscript", ENTRIES)
}

fn program(source: &str) -> Program {
    libraries(Program::new(&format!(
        "import \"acme/log\" as log\n{source}"
    )))
}

/// The run and the built program, with these options.
fn both(program: &Program, args: &[&str]) -> [Output; 2] {
    let binary = program
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    if !binary.exists() {
        program.invoke("build", &["--out", binary.to_str().unwrap()], 0);
    }
    let run = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("run")
        .arg(program.0.join("main.kscript"))
        .args(args)
        .output()
        .unwrap();
    [run, Command::new(binary).args(args).output().unwrap()]
}

fn lines(output: &Output) -> Vec<String> {
    let text = String::from_utf8(output.stderr.clone()).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// Entries as JSON, without the time, which has to be a real one.
fn entries(output: &Output) -> Vec<Value> {
    let read = |line: String| {
        assert!(line.starts_with("{\"time\":\"20"), "{line}");
        let mut entry: Value = serde_json::from_str(&line).unwrap();
        let time = entry.as_object_mut().unwrap().remove("time").unwrap();
        assert_eq!(
            time.as_str().unwrap().len(),
            "2026-12-24T09:12:03.120Z".len()
        );
        entry
    };
    lines(output).into_iter().map(read).collect()
}

#[test]
fn each_entry_is_one_json_object_on_standard_error() {
    let program = program(
        r#"struct Account { name: string, key: hidden string }
let mail: email = "ann@example.com"
log.write("info", "book saved", null, {id: 4, took: 12ms, price: GBP19.50, who: mail, tags: ["a", "b"]})
log.write("warn", "first\nsecond \u{1b}[31m\u{85}", "db", {account: Account(name: "Ann", key: "s3cret")})
log.write("info", "file read", null, {body: "abc"->toBytes(), took: 0ms, all: ["d"->toBytes()], waited: 90m})
log.write("debug", "not written", null)
echo log.enabled("debug")
echo log.enabled("error")
"#,
    );
    for output in both(&program, &[]) {
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(!output.stderr.windows(6).any(|part| part == b"s3cret"));
        assert!(!output.stderr.contains(&0x1b));
        let printed = String::from_utf8(output.stdout.clone()).unwrap();
        assert!(
            printed.contains("false") && printed.contains("true"),
            "{printed}"
        );
        assert_eq!(
            entries(&output),
            [
                json!({"level": "info", "message": "book saved", "id": 4, "took": "12ms",
                    "price": "GBP19.50", "who": "ann@example.com", "tags": ["a", "b"]}),
                json!({"level": "warn", "message": "first\nsecond \u{1b}[31m\u{85}", "logger": "db",
                    "account": {"name": "Ann", "key": "<hidden>"}}),
                json!({"level": "info", "message": "file read", "body": "bytes (3)", "took": "0s",
                    "all": ["bytes (1)"], "waited": "90m"}),
            ]
        );
    }
}

#[test]
fn the_person_who_starts_a_program_chooses_the_level_and_the_format() {
    let program = program(
        r#"for level in ["debug", "info", "warn", "error"] { log.write(level, level, null, {n: 1}) }"#,
    );
    let count = |args: &[&str]| both(&program, args).map(|output| lines(&output).len());
    assert_eq!(count(&["--log-level", "debug"]), [4, 4]);
    assert_eq!(count(&[]), [3, 3]);
    assert_eq!(count(&["--log-level", "error"]), [1, 1]);
    for output in both(&program, &["--log-format", "text", "--log-level", "warn"]) {
        let lines = lines(&output);
        // The time in UTC, then the entry.
        let rest: Vec<&str> = lines
            .iter()
            .map(|line| &line["09:12:03Z ".len()..])
            .collect();
        assert_eq!(rest, ["WARN  warn n=1", "ERROR error n=1"]);
    }
    for args in [
        &["--log-level", "loud"][..],
        &["--log-format", "xml"],
        &["--log-format", "json", "--log-format", "json"],
        &["--log-level"],
    ] {
        for output in both(&program, args) {
            assert!(!output.status.success(), "{args:?} {output:?}");
        }
    }
}

#[test]
fn a_field_with_a_name_of_the_logger_never_stops_the_program() {
    let program = program(
        r#"struct Account { message: string, key: hidden string }
let key: hidden string = "s3cret"
let none: hidden string? = null
let account = Account(message: "Ann", key: key)
log.write("info", "signed up", "shop", {name: "Ann", time: 1, level: key, logger: account, cut: [account, none]})
try { throw Conflict "row 7" } catch err { log.write("error", "not saved", null, {type: err.type, message: err.message}) }
log.write("warn", "taken", null, {message: key, message_: 2, message__: none})
log.write("debug", "below", null, {message: 1})
echo "done"
"#,
    );
    let kept = json!({"message": "Ann", "key": "<hidden>"});
    for output in both(&program, &[]) {
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(!output.stderr.windows(6).any(|part| part == b"s3cret"));
        let mut entries = entries(&output);
        // A hidden null may be null or covered, as everywhere else.
        for (entry, path) in [(0, "/cut_/1"), (2, "/message__")] {
            let none = entries[entry].pointer_mut(path).unwrap().take();
            assert!(none.is_null() || none == "<hidden>", "{none}");
        }
        assert_eq!(
            entries,
            [
                json!({"level": "info", "message": "signed up", "logger": "shop", "name": "Ann",
                    "time_": 1, "level_": "<hidden>", "logger_": kept, "cut_": [kept, null]}),
                json!({"level": "error", "message": "not saved", "type": "Conflict",
                    "message_": "row 7"}),
                json!({"level": "warn", "message": "taken", "message___": "<hidden>",
                    "message_": 2, "message__": null}),
            ]
        );
    }
    for output in both(&program, &["--log-format", "text"]) {
        assert!(!output.stderr.windows(6).any(|part| part == b"s3cret"));
        let lines = lines(&output);
        assert!(lines[0].contains(" name=Ann") && lines[0].contains(" level_=<hidden>"));
        assert!(lines[1].contains(" message_=\"row 7\""), "{lines:?}");
    }
}

#[test]
fn a_test_can_log_more_than_it_keeps() {
    let test = r#"import "acme/log" as log
import "acme/entries" as read
fn testLarge() {
    log.write("info", "large", "db", {text: "a"->repeat(3000000)})
    log.write("info", "m"->repeat(3000000), null, {name: "Ann", message: "x"})
    log.write("info", "named", null, {name: "Ann", message: "x"})
    let all = read.entries()
    assert(all.length == 3 and all[0]["fields"] == {cut: true} and all[0]["logger"] == "db")
    assert(all[1]["fields"] == {cut: true} and all[1]["message"].length < 20000)
    assert(all[2]["fields"] == {name: "Ann", message_: "x"})
}
fn testMany() {
    for i in 0..10001 { log.write("info", "many", null) }
    assert(true)
}
fn testManyAreNotRead() {
    for i in 0..10001 { log.write("info", "many", null) }
    echo read.entries()
}
"#;
    let project = program("echo 1").file("log.test.kscript", test);
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["test", "log.test.kscript", "--json"])
        .current_dir(&project.0)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let read: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    let cases = read["result"]["cases"].as_array().expect(&text);
    let passed: Vec<_> = cases.iter().map(|case| &case["passed"]).collect();
    assert_eq!(passed, [true, true, false], "{text}");
}

const WEB: &str = r#"export fn head(): string => hostReceive("\r\n\r\n")
export fn reply(text: string) {
    hostSend("HTTP/1.1 200 OK\r\nContent-Length: {text.length}\r\nConnection: close\r\n\r\n{text}")
}
"#;
const SITE: &str = r#"import "acme/web" as web
import "./books.kscript" as books
let path = web.head()->split(" ")[1]
if path->startsWith("/index") { books.find([]) }
if path->startsWith("/throw") { throw OutOfStock "s3cret {path}" }
if path->startsWith("/odd") { throw {type: "s3cret {path}", message: "m"} }
if path->startsWith("/late") {
    web.reply("ok")
    books.find([])
}
web.reply("ok")
"#;
const BOOKS: &str = "export fn find(xs: list<int>): int {\n    return first(xs)\n}\nfn first(xs: list<int>): int => xs[4]\n";

struct Server(std::process::Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The fields that `route` has when the server knows it belong to `kscript/http`.
#[test]
fn a_failed_request_is_one_line_that_says_where() {
    use std::io::{BufRead, BufReader, Read, Write};
    let project = json!({"schemaVersion": 1, "dependencies":
        {"acme/web": {"path": "web", "host": ["listen"]}}});
    let manifest = json!({"schemaVersion": 1, "name": "acme/web", "kind": "library",
        "version": "1.0.0", "exports": {".": "index.kscript"}});
    let program = Program::new(SITE)
        .file("kscript.json", &project.to_string())
        .file("web/kscript.json", &manifest.to_string())
        .file("web/index.kscript", WEB)
        .file("books.kscript", BOOKS);
    program.run(&["lock", "main.kscript"]);
    let mut starts = vec![vec![
        env!("CARGO_BIN_EXE_kscript").to_owned(),
        "run".into(),
        "main.kscript".into(),
    ]];
    for flags in [&[][..], &["--native"], &["--no-places"]] {
        let name = format!("app{}{}", flags.concat(), std::env::consts::EXE_SUFFIX);
        let app = program.0.join(name).to_str().unwrap().to_owned();
        let made = program.run(&[&["build", "main.kscript", "--out", &app], flags].concat());
        assert!(made["result"].is_object(), "{made}");
        starts.push(vec![app]);
    }
    for (n, start) in starts.iter().enumerate() {
        let child = Command::new(&start[0])
            .args(&start[1..])
            .current_dir(&program.0)
            .args(["--serve", "--listen", "127.0.0.1:0"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Server(child);
        let mut log = BufReader::new(server.0.stderr.take().unwrap()).lines();
        let first = log.next().unwrap().unwrap();
        let address = first.strip_prefix("LISTENING ").expect(&first).to_owned();
        let mut ask = |request: &str| {
            let mut stream = std::net::TcpStream::connect(&address).unwrap();
            write!(stream, "{request} HTTP/1.1\r\nHost: local\r\n\r\n").unwrap();
            let mut text = String::new();
            stream.read_to_string(&mut text).unwrap();
            let line = log.next().unwrap().unwrap();
            assert!(!line.contains("s3cret") && !line.contains('?'), "{line}");
            let mut line: Value = serde_json::from_str(&line).unwrap();
            let fields = line.as_object_mut().unwrap();
            assert!(fields.remove("time").is_some());
            assert!(fields.remove("ms").unwrap().as_i64().unwrap() < 5000);
            (text, line)
        };
        let line = |own: Value, at: &str, calls: &[&str]| {
            let mut line = json!({"level": "error", "message": "request failed", "logger": "http"});
            let fields = line.as_object_mut().unwrap();
            fields.extend(own.as_object().unwrap().clone());
            // Built with --no-places.
            if n < 3 {
                fields.insert("at".into(), at.into());
                if !calls.is_empty() {
                    fields.insert("calls".into(), calls.into());
                }
            }
            line
        };
        let (answer, found) = ask("GET /index?token=s3cret");
        assert!(answer.starts_with("HTTP/1.1 500") && !answer.contains("books"));
        let own = json!({"method": "GET", "status": 500, "error": "KS_INDEX"});
        assert_eq!(
            found,
            line(
                own,
                "books.kscript:4",
                &["books.kscript:2", "main.kscript:4"]
            )
        );
        let own = json!({"method": "POST", "status": 500, "error": "OutOfStock"});
        assert_eq!(
            ask("POST /throw?s3cret").1,
            line(own, "main.kscript:5", &[])
        );
        // Not every client sends a method, and a program can make up a type.
        let own = json!({"status": 500, "error": "Error"});
        assert_eq!(ask("s3cret /odd").1, line(own, "main.kscript:6", &[]));
        // The visitor had an answer before it failed.
        let (answer, found) = ask("GET /late");
        assert!(answer.starts_with("HTTP/1.1 200"));
        let own = json!({"method": "GET", "error": "KS_INDEX"});
        assert_eq!(
            found,
            line(
                own,
                "books.kscript:4",
                &["books.kscript:2", "main.kscript:9"]
            )
        );
    }
}

#[test]
fn a_test_reads_its_entries_and_nothing_is_written() {
    let test = r#"import "acme/log" as log
import "acme/entries" as read
fn testEntries() {
    assert(read.entries() == [])
    log.write("debug", "kept", "db", {took: 2s, key: "s3cret"})
    let all = read.entries()
    assert(all.length == 1 and all[0]["level"] == "debug" and all[0]["message"] == "kept")
    assert(all[0]["logger"] == "db" and all[0]["fields"]["took"] == 2s)
}
fn testEachCaseStartsEmpty() { assert(read.entries().length == 0) }
"#;
    let project = program("echo 1").file("log.test.kscript", test);
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["test", "log.test.kscript"])
        .current_dir(&project.0)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn only_a_test_reads_the_entries() {
    let source = "import \"acme/entries\" as read\necho read.entries().length";
    let project = libraries(Program::new(source));
    assert_eq!(project.invoke("check", &[], 1)["code"], "KS_TEST_ONLY");
    // The calls belong to a library, not to a script.
    rejects("hostLog(\"info\", \"m\", null, {})", "KS_CALL", "hostLog");
}

/// The host names its own lines, and no program or library can write one.
#[test]
fn a_line_of_the_host_cannot_be_forged() {
    let program = program(
        r#"
for name in ["http", "HTTP", " http ", "schedule", "db"] { log.write("error", "request failed", name) }
log.write("info", "slow query", null)
log.write("info", "request failed status=500", null)
log.write("info", "[http] request failed", null)
log.write("info", "a \"quoted\" word", "http] request failed [x")
"#,
    );
    for output in both(&program, &["--log-format", "json"]) {
        let names: Vec<_> = entries(&output)
            .into_iter()
            .map(|mut entry| entry["logger"].take())
            .take(5)
            .collect();
        assert_eq!(names, ["http_", "HTTP_", " http _", "schedule_", "db"]);
    }
    for output in both(&program, &["--log-format", "text"]) {
        // Behind the time and the level.
        let lines: Vec<_> = lines(&output)
            .into_iter()
            .map(|line| {
                line.split_once(' ').unwrap().1.trim_start()[5..]
                    .trim()
                    .to_owned()
            })
            .collect();
        assert_eq!(
            lines,
            [
                "[http_] request failed",
                "[HTTP_] request failed",
                "[\" http _\"] request failed",
                "[schedule_] request failed",
                "[db] request failed",
                "slow query",
                "\"request failed status=500\"",
                "\"[http] request failed\"",
                "[\"http] request failed [x\"] \"a \\\"quoted\\\" word\"",
            ]
        );
    }
}

/// A mark that nobody sees would make one name look like another.
#[test]
fn a_mark_that_shows_nothing_is_escaped() {
    let marks: String = ('\u{200b}'..='\u{200f}')
        .chain('\u{2060}'..='\u{2064}')
        .chain(['\u{61c}', '\u{feff}'])
        .collect();
    let program = program(&format!(
        "log.write(\"error\", \"a{marks}\", \"http{marks}\", {{\"b{marks}\": \"c{marks}\"}})"
    ));
    for format in ["json", "text"] {
        for output in both(&program, &["--log-format", format]) {
            let line = lines(&output).remove(0);
            assert!(!line.contains(|c| marks.contains(c)), "{line:?}");
            for mark in marks.chars() {
                let escaped = format!("\\u{:04x}", u32::from(mark));
                assert_eq!(line.matches(&escaped).count(), 4, "{line}");
            }
        }
    }
}

/// Parity row 01-078.
#[test]
fn a_log_file_takes_the_lines_in_place_of_standard_error() {
    let program = program(r#"log.write("info", "kept", null, {n: 1})"#);
    let file = program.0.join("app.log");
    for output in both(&program, &["--log-file", file.to_str().unwrap()]) {
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
    // Each run adds to it, and a file holds JSON.
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(
        text.lines()
            .all(|line| line.starts_with('{') && line.contains(r#""message":"kept""#))
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }
    // A file that cannot be opened stops the start.
    let nowhere = program.0.join("none/app.log");
    for output in both(&program, &["--log-file", nowhere.to_str().unwrap()]) {
        assert!(!output.status.success(), "{output:?}");
    }
}

// kscript.json can say how much a run writes and in which shape, also for one
// environment. A flag wins, a built program takes flags only, and no key names
// a place to write to.
#[test]
fn kscript_json_sets_the_level_and_the_format_of_a_run() {
    let program = program(
        r#"for level in ["debug", "info", "warn", "error"] { log.write(level, level, null, {n: 1}) }"#,
    );
    let manifest = |log: Value, environments: Value| {
        let text = fs::read_to_string(program.0.join("kscript.json")).unwrap();
        let mut manifest: Value = serde_json::from_str(&text).unwrap();
        manifest["log"] = log;
        manifest["environments"] = environments;
        fs::write(program.0.join("kscript.json"), manifest.to_string()).unwrap();
    };
    manifest(
        json!({"level": "error"}),
        json!({"staging": {"log": {"level": "debug"}}, "quiet": {}}),
    );
    let count = |args: &[&str]| {
        let [run, built] = both(&program, args);
        assert_eq!(run.status.code(), Some(0), "{run:?}");
        [lines(&run).len(), lines(&built).len()]
    };
    assert_eq!(count(&[]), [1, 3]);
    assert_eq!(count(&["--log-level", "warn"]), [2, 2]);
    let run = |environment: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(["run"])
            .arg(program.0.join("main.kscript"))
            .args(["--env", environment])
            .output()
            .unwrap();
        lines(&output).len()
    };
    assert_eq!(run("staging"), 4);
    assert_eq!(run("quiet"), 1);
    for refused in [
        json!({"file": "run.log"}),
        json!({"level": "loud"}),
        json!({"format": "xml"}),
        json!("debug"),
    ] {
        for (log, environments) in [
            (refused.clone(), json!({})),
            (json!({}), json!({"staging": {"log": refused}})),
        ] {
            manifest(log, environments);
            let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
                .arg("check")
                .arg(program.0.join("main.kscript"))
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(text.contains("KS_MANIFEST"), "{text}");
        }
    }
    assert!(!program.0.join("run.log").exists());
}
