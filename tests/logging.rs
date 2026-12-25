//! What a program logs: one line for each entry on standard error, never a
//! hidden value, and nothing at all in a test. The library `kscript/log` is
//! these three calls.
#![cfg(feature = "host")]
use crate::support::program::{Program, rejects};
use serde_json::{Value, json};
use std::process::{Command, Output};

const LIBRARY: &str = r#"export fn write(level: string, message: string, name: string?, fields: map = {}) { hostLog(level, message, name, fields) }
export fn enabled(level: string): bool => hostLogs(level)
"#;
const ENTRIES: &str = "export fn entries(): list => hostLogged()\n";

fn program(source: &str) -> Program {
    Program::new(&format!("import \"./log.kscript\" as log\n{source}")).file("log.kscript", LIBRARY)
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
                json!({"level": "warn", "message": "first\nsecond \u{1b}[31m\u{85}", "name": "db",
                    "account": {"name": "Ann", "key": "<hidden>"}}),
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
        // The time of the place, then the entry.
        let rest: Vec<&str> = lines
            .iter()
            .map(|line| &line["09:12:03 ".len()..])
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
fn a_field_cannot_stand_in_for_what_the_logger_writes() {
    for name in ["time", "level", "message", "name", "cut"] {
        // Also for a level that nobody reads now.
        let fault = format!("log.write(\"debug\", \"m\", null, {{{name}: 1}})");
        program(&fault).stops("KS_ARGUMENT");
    }
}

#[test]
fn a_test_reads_its_entries_and_nothing_is_written() {
    let test = r#"import "./log.kscript" as log
import "./entries.kscript" as read
fn testEntries() {
    assert(read.entries() == [])
    log.write("debug", "kept", "db", {took: 2s, key: "s3cret"})
    let all = read.entries()
    assert(all.length == 1 and all[0]["level"] == "debug" and all[0]["message"] == "kept")
    assert(all[0]["name"] == "db" and all[0]["fields"]["took"] == 2s)
}
fn testEachCaseStartsEmpty() { assert(read.entries().length == 0) }
"#;
    let project = program("echo 1")
        .file("entries.kscript", ENTRIES)
        .file("log.test.kscript", test);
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
    let source = "import \"./entries.kscript\" as read\necho read.entries().length";
    let project = Program::new(source).file("entries.kscript", ENTRIES);
    assert_eq!(project.invoke("check", &[], 3)["code"], "KS_TEST_ONLY");
    // The calls belong to a library, not to a script.
    rejects("hostLog(\"info\", \"m\", null, {})", "KS_CALL", "hostLog");
}
