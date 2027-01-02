//! A library's own program: `kscript/desktop` shows windows with one. It waits
//! for a person, so the run has no fixed number of steps between two events.
//! Rules: docs/processes.md, "A library's own program".
#![cfg(all(feature = "host", unix))]
use crate::support::Catalogue;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Output},
    sync::OnceLock,
};

/// Speaks the frames and does what a request names.
const PROGRAM: &str = r#"#!/usr/bin/env python3
import json, os, shutil, struct, subprocess, sys, time
data = sys.stdin.buffer
def text(raw): return struct.pack("<I", len(raw)) + raw
while True:
    size = data.read(4)
    if len(size) < 4: sys.exit()
    rest, fields = data.read(struct.unpack("<I", size)[0]), []
    while rest:
        n = struct.unpack("<I", rest[:4])[0]
        fields.append(rest[4:4 + n].decode()); rest = rest[4 + n:]
    code, values = "", fields[1:]
    if fields[0] == "after": time.sleep(float(fields[1]))
    if fields[0] == "end": sys.exit()
    if fields[0] == "refuse": code, values = fields[1], []
    if fields[0] == "environment": values = sorted(os.environ)
    if fields[0] == "app.pack":
        asked = json.loads(fields[1])
        path = asked["out"] + "-" + asked["target"]
        shutil.copyfile(asked["program"], path); os.chmod(path, 0o700)
        if sys.platform == "darwin": subprocess.run(["/usr/bin/codesign", "-f", "-s", "-", path], check=True, capture_output=True)
        wrong = "wrong" in (asked["app"] or {})
        values = ["refused", "wrong"] if wrong else ["done", path, asked["main"], str(asked["service"])]
    if fields[0] == "answer-end": pass
    body = b"".join(text(part.encode()) for part in [code, *values])
    sys.stdout.buffer.write(text(body)); sys.stdout.buffer.flush()
    if fields[0] == "answer-end": sys.exit()
"#;

/// What the package offers here, in place of windows.
const LIBRARY: &str = "
export fn ask(fields: list<string>): any => hostOwn(fields)
export fn wait(fields: list<string>): any => hostOwnWait(fields)
export fn guard(call: function): any => hostGuard(call)
export fn later(fields: list<string>): any => hostGuard(fn() => hostOwn(fields)).value
export fn within(call: function): any => hostGuard(fn() => hostGuard(call))
export fn free(call: function): any => call()
";

const FILES: &str = "
export fn read(name: string): string => hostRead(name)
export fn write(name: string, text: string) { hostReplace(name, text) }
export fn list(): any => hostList(\"\", false)
";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One file for all runs: macOS looks at a new program before its first start.
fn program() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-own-program-{}", std::process::id()));
        fs::write(&path, PROGRAM).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path.to_str().unwrap().to_owned()
    })
}

fn given() -> String {
    format!("desktop={}", program())
}

impl Project {
    fn new(label: &str, main: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-own-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("data")).unwrap();
        let project = Self(root);
        project.library("desk", "kscript/desktop", LIBRARY);
        project.library("files", "acme/files", FILES);
        project.manifest(json!({
            "kscript/desktop": {"path": "desk"},
            "acme/files": {"path": "files", "host": ["read", "edit"]},
        }));
        project.put(
            "main.kscript",
            &format!(
                "import \"kscript/desktop\" as desk\nimport \"acme/files\" as files\n{main}\n"
            ),
        );
        project.put("data/note.txt", "hello");
        project.catalogue(json!({}));
        project
    }

    fn catalogue(&self, programs: Value) {
        let text = fs::read_to_string(Catalogue::new().build()).unwrap();
        let mut data: Value = serde_json::from_str(&text).unwrap();
        data["programs"] = programs;
        self.put("kscript-libraries-v1.json", &data.to_string());
    }

    fn library(&self, dir: &str, name: &str, source: &str) {
        let manifest = json!({
            "schemaVersion": 1, "kind": "library", "name": name, "version": "1.0.0",
            "exports": {".": "index.kscript"},
        });
        self.put(&format!("{dir}/kscript.json"), &manifest.to_string());
        self.put(&format!("{dir}/index.kscript"), source);
    }

    fn manifest(&self, dependencies: Value) {
        let manifest = json!({"schemaVersion": 1, "dependencies": dependencies});
        self.put("kscript.json", &manifest.to_string());
    }

    fn put(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn start(&self, program: &str, args: &[&str]) -> Output {
        self.command(program).args(args).output().unwrap()
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("DISPLAY", ":99")
            .env("KSCRIPT_CATALOG", self.0.join("kscript-libraries-v1.json"))
            .env("APP_TOKEN", "not for a window");
        command
    }

    fn cli(&self, args: &[&str]) -> Output {
        self.start(env!("CARGO_BIN_EXE_kscript"), args)
    }

    /// The code that a check refuses the program with, and the whole report.
    fn refusal(&self) -> (String, String) {
        let output = self.cli(&["lock", "main.kscript"]);
        assert!(!output.status.success(), "{output:?}");
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        let first = &data["diagnostics"][0];
        (first["code"].as_str().unwrap().into(), first.to_string())
    }

    /// The same program run three ways: by the command, and built both ways.
    fn ways(&self, args: &[&str], check: impl Fn(&str, &Output)) {
        let output = self.cli(&["lock", "main.kscript"]);
        assert!(output.status.success(), "{output:?}");
        let output = self.cli(&[&["main.kscript"], args].concat());
        check("command", &output);
        for how in ["--native", "--fast"] {
            if how == "--fast" && !cfg!(feature = "fast-build") {
                continue;
            }
            let app = self.0.join(format!("app{how}"));
            let app = app.to_str().unwrap();
            let _ = fs::remove_file(app);
            let mut build = vec!["build", "main.kscript", "--out", app, how];
            if how == "--fast" && cfg!(fast_musl) {
                build.extend(["--target", "x86_64-unknown-linux-musl"]);
            }
            let built = self.cli(&build);
            assert!(built.status.success(), "{how}: {built:?}");
            check(how, &self.start(app, args));
        }
    }

    fn prints(&self, args: &[&str], lines: &[&str]) {
        self.ways(args, |how, output| {
            assert!(output.status.success(), "{how}: {output:?}");
            let text = String::from_utf8_lossy(&output.stdout);
            assert_eq!(text.lines().collect::<Vec<_>>(), lines, "{how}: {output:?}");
        });
    }

    fn stops(&self, args: &[&str], code: &str) {
        self.ways(args, |how, output| {
            assert!(!output.status.success(), "{how}: {output:?}");
            assert!(told(output).contains(code), "{how}: {output:?}");
        });
    }
}

/// The command reports on standard output, and a built program does not.
fn told(output: &Output) -> String {
    let both = [&output.stdout[..], &output.stderr].concat();
    String::from_utf8(both).unwrap()
}

const COUNT: &str = "fn count(to: int): int {
    var n = 0
    while n < to { n = n + 1 }
    return n
}
";

#[test]
fn a_wait_starts_a_new_budget_of_steps() {
    // Seven rounds use more steps than one budget holds.
    let main = format!(
        "{COUNT}var total = 0
for round in 1..8 {{
    desk.wait([\"after\", \"0\"])
    total = total + count(2000)
}}
echo total"
    );
    let project = Project::new("budget", &main);
    let service = given();
    let flags = [
        "--service",
        &service,
        "--steps",
        "20000",
        "--deadline",
        "60",
    ];
    let lines = ["14000"];
    project.prints(&flags, &lines);
    // An ordinary call to the program renews nothing.
    let plain = Project::new("plain", &main.replace("desk.wait", "desk.ask"));
    plain.stops(&flags, "KS_STEP_LIMIT");
}

#[test]
fn a_wait_has_no_time_limit_but_that_of_the_run() {
    let project = Project::new("long", "echo desk.wait([\"after\", \"5.5\"]).ok");
    let service = given();
    project.prints(&["--service", &service], &["true"]);
    project.stops(&["--service", &service, "--deadline", "2"], "KS_TIMEOUT");
}

#[test]
fn the_program_answers_with_values_or_a_code() {
    let project = Project::new(
        "answers",
        "let reply = desk.ask([\"say\", \"a\\nb\", \"\u{96ea}\"])
echo reply.ok
echo reply.values->toJson()
let no = desk.later([\"refuse\", \"input\"])
echo no.ok
echo no.code",
    );
    let service = given();
    project.prints(
        &["--service", &service],
        &["true", r#"["a\nb","雪"]"#, "false", "input"],
    );
}

#[test]
fn a_guarded_call_gives_its_value_or_its_failure() {
    let project = Project::new(
        "guard",
        &format!(
            "{COUNT}
struct Two {{ a: int, b: string }}
let kept = [1, 2, 3]
fn broken(n: int): int {{
    if n == 0 => throw Broken \"nothing left\"
    return broken(n - 1)
}}
let fine = desk.guard(fn() => Two(a: kept.length, b: \"x\"))
echo fine.ok
echo fine.value.b
echo fine.value.a
let thrown = desk.guard(fn() => broken(3))
echo thrown.ok
echo thrown.message
let divided = desk.guard(fn() => 1 / (kept.length - 3))
echo divided.ok
echo divided.code
let long = desk.guard(fn() => count(1000000))
echo long.ok
echo long.code
let inner = desk.within(fn() => broken(0))
echo inner.ok
echo inner.value.ok
echo inner.value.message
let made = desk.guard(fn() => fn(n: int): int => n + kept.length)
let add = made.value
echo add(4)
// What was printed before a failure stays, and an open block is left.
desk.guard(fn() {{
    echo \"before\"
    try {{ return broken(0) }} finally {{ echo \"finally\" }}
}})
let caught = desk.free(fn() => broken(0)) catch Broken => 7
echo caught
echo kept.length"
        ),
    );
    let lines = [
        "true",
        "x",
        "3",
        "false",
        "nothing left",
        "false",
        "KS_DIV_ZERO",
        "false",
        "KS_STEP_LIMIT",
        "true",
        "false",
        "nothing left",
        "7",
        "before",
        "finally",
        "7",
        "3",
    ];
    // Each guarded call has steps of its own.
    project.prints(&["--steps", "20000", "--deadline", "60"], &lines);
}

#[test]
fn a_handler_has_a_budget_although_a_person_started_the_run() {
    let main = "let made = desk.guard(fn() {
    var i = 0
    while true { i = (i + 1) % 9 }
    return i
})
echo made.ok
echo made.code";
    let project = Project::new("endless", main);
    // Without the budget the deadline would end the whole run.
    project.prints(&["--deadline", "60"], &["false", "KS_STEP_LIMIT"]);
}

/// The terminal lists what a handler refused, as it does at the end of a run.
/// The window has the message only, and the next failure nothing of this one.
#[test]
fn a_failed_handler_tells_its_problems_once_and_never_a_value() {
    let project = Project::new(
        "problems",
        r#"fn save(card: hidden string, pin: hidden string?) {
    throw Validation "The order is not valid" {
        value: "s3cret",
        errors: [
            {path: "items[0].price", code: "KS_TYPE", expected: "float", value: "s3cret"},
            {path: "code", code: "KS_PRIVATE", expected: "s3cretType"},
            {path: "card", code: "KS_TYPE", message: card},
            {path: "pin", code: "KS_TYPE", message: pin},
            {path: "all", code: "KS_TYPE", value: [card, {card: card}]},
        ]
    }
}
let refused = desk.guard(fn() => save("s3cret", null))
echo refused->toJson()
desk.guard(fn() => files.read("a"))
desk.guard(fn() { throw Other "gone" })
let caught = desk.guard(fn() => desk.free(fn() => save("s3cret", null)) catch => 5)
echo caught.value
echo [1][2 + 1]"#,
    );
    project.ways(&[], |how, output| {
        let said = String::from_utf8_lossy(&output.stdout);
        let answer: Value = serde_json::from_str(said.lines().next().unwrap()).unwrap();
        let message = "The order is not valid";
        let expected = json!({"ok": false, "code": "KS_THROW", "message": message});
        assert_eq!(answer, expected, "{how}");
        assert_eq!(said.lines().nth(1), Some("5"), "{how}: {output:?}");
        assert!(!told(output).contains("s3cret"), "{how}: {output:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        // Once, although three more failures come after it.
        for path in ["items[0].price: ", "code: ", "card: ", "pin: ", "all: "] {
            let listed = text
                .lines()
                .filter(|line| line.trim_start_matches([' ', '=']).starts_with(path));
            assert_eq!(listed.count(), 1, "{how} {path}: {text}");
        }
        assert!(told(output).contains("KS_INDEX"), "{how}: {output:?}");
    });
}

/// A pattern that takes too long costs the handler that used it, and nothing
/// of the next one.
#[test]
fn a_handler_does_not_pay_for_the_pattern_of_another() {
    let project = Project::new(
        "patterns",
        r#"fn slow(): bool => "a"->repeat(600000)->matches(/(?:.*a){200}b/)
fn quick(): bool => "ab"->matches(/ab/)
echo desk.guard(slow).code
echo desk.guard(quick).value
echo "ab"->matches(/ab/)"#,
    );
    // The pattern had done more than all of these steps when it was stopped.
    let flags = ["--steps", "1000000", "--deadline", "60"];
    project.prints(&flags, &["KS_RESOURCE_LIMIT", "true", "true"]);
}

/// What the shell and the project keep secret is no text for a window.
#[test]
fn a_hidden_value_never_reaches_the_program() {
    let service = given();
    for value in [
        "desk.ask([\"say\", card])",
        "desk.ask([\"say\", \"a {card}\"])",
        "desk.ask([\"say\", none])",
        "desk.ask(cards)",
        "desk.wait([\"say\", card])",
        "desk.ask([\"say\", order.card])",
    ] {
        let main = format!(
            "struct Order {{ card: hidden string }}
let card: hidden string = \"s3cret\"
let none: hidden string? = null
let cards: list<any> = [\"say\", card]
let order = Order(card: \"s3cret\")
let sent = desk.guard(fn() => {value})
echo sent.ok
echo sent.code
echo desk.ask([\"say\", order->toJson()]).values[0]"
        );
        let project = Project::new("hidden", &main);
        if !project.cli(&["lock", "main.kscript"]).status.success() {
            assert!(!project.refusal().1.contains("s3cret"), "{value}");
            continue;
        }
        project.ways(&["--service", &service], |how, output| {
            assert!(output.status.success(), "{value} {how}: {output:?}");
            let lines = [&b"false\nKS_HIDDEN\n{}\n"[..], b"false\nKS_TYPE\n{}\n"];
            // No text at all is refused by its type.
            let refused = lines[usize::from(value.contains("none"))];
            assert_eq!(output.stdout, refused, "{value} {how}: {output:?}");
            assert!(
                !told(output).contains("s3cret"),
                "{value} {how}: {output:?}"
            );
        });
    }
}

#[test]
fn some_failures_still_end_the_program() {
    let service = given();
    let forever = "fn forever(): int { while true { }\n return 1 }\n";
    for (label, main, args, code) in [
        (
            "memory",
            "fn hold(x: any) { return fn() => x }
desk.guard(fn() {
    var kept: list = []
    for i in 0..9000 { kept[i] = hold(\"{'a'->repeat(100000)}{i}\") }
    return kept.length
})
echo 1",
            &["--memory", "64MB"][..],
            "KS_MEMORY",
        ),
        (
            "deadline",
            &format!("{forever}desk.guard(fn() => forever())\necho 1"),
            &["--deadline", "1", "--steps", "4000000000"],
            "KS_TIMEOUT",
        ),
        (
            "gone",
            "desk.ask([\"say\"])\ndesk.guard(fn() => desk.ask([\"end\"]))\necho 1",
            &["--service", &service],
            "KS_SERVICE",
        ),
        // The window was closed while its handler still ran.
        (
            "closed",
            "desk.ask([\"answer-end\"])\ndesk.guard(fn() {\n var n = 0\n while true { files.list() }\n return 1 })\necho 1",
            &["--service", &service, "--read", "data"],
            "KS_SERVICE",
        ),
    ] {
        let project = Project::new(label, main);
        project.ways(args, |how, output| {
            assert!(!output.status.success(), "{label} {how}: {output:?}");
            assert!(told(output).contains(code), "{label} {how}: {output:?}");
            assert_ne!(output.stdout, b"1\n", "{label} {how}");
        });
    }
}

#[test]
fn guarded_calls_end_somewhere() {
    let project = Project::new(
        "nested",
        "fn deeper(n: int): any {
    let next = desk.guard(fn() => deeper(n + 1))
    return next.ok ? next.value : n
}
echo deeper(1)",
    );
    project.prints(&[], &["32"]);
}

#[test]
fn a_window_and_another_provider_work_side_by_side() {
    let project = Project::new(
        "beside",
        "import \"acme/data\" as data
let first = desk.ask([\"say\", \"window\"])
let second = data.query(\"rows\")
let third = desk.ask([\"say\", \"window again\"])
echo first.values[0]
echo second
echo third.values[0]",
    );
    // As a database library has them: a function that uses the right, and
    // values that are functions and do not.
    project.library(
        "data",
        "acme/data",
        "fn first(read: function, reply: any): any => read(reply)
export fn query(text: string): string => first(fn(reply) => reply.values[0], hostService([\"say\", text]))
",
    );
    project.manifest(json!({
        "kscript/desktop": {"path": "desk"},
        "acme/files": {"path": "files", "host": ["read", "edit"]},
        "acme/data": {"path": "data", "host": ["service"]},
    }));
    let service = given();
    project.prints(
        &["--service", program(), "--service", &service],
        &["window", "rows", "window again"],
    );
    project.stops(&["--service", &service], "KS_GRANT");
    project.stops(&["--service", &service, "--service", &service], "KS_GRANT");
}

/// The window has functions of its own that ask its program. A library that
/// calls functions, such as one for lists, needs no right because of them.
#[test]
fn a_library_that_calls_functions_works_beside_a_window() {
    let project = Project::new(
        "folds",
        "import \"acme/folds\" as folds
echo folds.sum([1, 2, 3], fn(n) => n * 2)
echo desk.later([\"say\", \"window\"]).values[0]",
    );
    project.library(
        "folds",
        "acme/folds",
        "export fn sum(all: list<int>, each: function): int {
    var total = 0
    for n in all { total += each(n) }
    return total
}
",
    );
    project.manifest(json!({
        "kscript/desktop": {"path": "desk"},
        "acme/files": {"path": "files", "host": ["read", "edit"]},
        "acme/folds": {"path": "folds"},
    }));
    project.prints(&["--service", &given()], &["12", "window"]);
}

#[test]
fn a_handler_of_the_application_keeps_its_rights() {
    let project = Project::new(
        "handler",
        "fn save(): int {
    files.write(\"note.txt\", \"changed\")
    return 1
}
echo desk.free(save)
echo desk.guard(fn() => files.read(\"note.txt\")).value",
    );
    project.prints(&["--edit", "data", "--read", "data"], &["1", "changed"]);
    // The person did not give it to this run.
    project.stops(&["--read", "data"], "KS_EDIT");
    let failed = Project::new(
        "refused",
        "let reply = desk.guard(fn() => files.read(\"a\"))
echo reply.ok
echo reply.code",
    );
    failed.ways(&[], |how, output| {
        assert!(output.status.success(), "{how}: {output:?}");
        assert_eq!(output.stdout, b"false\nKS_GRANT\n", "{how}: {output:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.contains("KS_GRANT"), "{how}: {output:?}");
        // The command names the flag and the line.
        let named = text.contains("--read FOLDER") && text.contains("main.kscript:3");
        assert_eq!(named, how == "command", "{how}: {output:?}");
    });
}

/// Each call that lacks a right names every option it needs.
#[test]
fn a_refused_call_names_its_options() {
    let project = Project::new("named", "desk.guard(fn() => files.act())");
    for (call, options) in [
        (
            "hostReadLines(\"a\", 0, null, null)",
            &["--read FOLDER"][..],
        ),
        (
            "hostCopy(\"a\", \"b\")",
            &["--read FOLDER", "--write FOLDER"],
        ),
    ] {
        let source = format!("export fn act(): any => {call}\n");
        project.library("files", "acme/files", &source);
        project.manifest(json!({
            "kscript/desktop": {"path": "desk"},
            "acme/files": {"path": "files", "host": ["read", "write", "edit"]},
        }));
        let lock = project.cli(&["lock", "main.kscript"]);
        assert!(lock.status.success(), "{call}: {lock:?}");
        let output = project.cli(&["main.kscript"]);
        assert!(output.status.success(), "{call}: {output:?}");
        let text = told(&output);
        for option in ["--read FOLDER", "--write FOLDER"] {
            let named = options.contains(&option);
            assert_eq!(text.contains(option), named, "{call} {option}: {text}");
        }
    }
}

#[test]
fn only_an_applications_functions_keep_them() {
    // A function that another package made never does. One that the application
    // names is its own choice, as if it wrote the call.
    let named = Project::new("named", "echo desk.free(files.list).length");
    named.prints(&["--read", "data"], &["3"]);
    for main in [
        "echo desk.free(files.lister())",
        "echo desk.guard(files.lister())",
    ] {
        let project = Project::new("package", main);
        project.library(
            "files",
            "acme/files",
            "export fn lister(): function => fn() => hostList(\"\", false)\n",
        );
        assert_eq!(project.refusal().0, "KS_GRANT", "{main}");
    }
    // Another package gets the same only when the manifest says so.
    let main = "import \"acme/other\" as other
fn save(): int {
    files.write(\"note.txt\", \"changed\")
    return 1
}
echo other.run(save)";
    let project = Project::new("delegated", main);
    project.library(
        "other",
        "acme/other",
        "export fn run(call: function): any => call()\n",
    );
    let with = |entry: Value| {
        project.manifest(json!({
            "kscript/desktop": {"path": "desk"},
            "acme/files": {"path": "files", "host": ["read", "edit"]},
            "acme/other": entry,
        }));
    };
    with(json!({"path": "other"}));
    let (code, report) = project.refusal();
    assert_eq!(code, "KS_GRANT");
    // What to add, ready to copy.
    assert!(report.contains(r#"\"handlers\": true"#), "{report}");
    with(json!({"path": "other", "handlers": "yes"}));
    assert_eq!(project.refusal().0, "KS_MANIFEST");
    with(json!({"path": "other", "handlers": true}));
    project.prints(&["--edit", "data"], &["1"]);
    if cfg!(feature = "ide") {
        let why = project.cli(&["lib", "why", "acme/other"]);
        assert!(why.status.success(), "{why:?}");
        let text = String::from_utf8_lossy(&why.stdout);
        assert!(text.contains("handlers"), "{text}");
    }
    // A package the application did not choose cannot give it on.
    project.put(
        "other/kscript.json",
        &json!({
            "schemaVersion": 1, "kind": "library", "name": "acme/other", "version": "1.0.0",
            "exports": {".": "index.kscript"},
            "dependencies": {"acme/files": {"path": "../files", "handlers": true}},
        })
        .to_string(),
    );
    assert_eq!(project.refusal().0, "KS_MANIFEST");
}

#[test]
fn only_its_owner_calls_the_program() {
    for call in [
        "hostOwn([\"say\"])",
        "hostOwnWait([\"say\"])",
        "hostGuard(fn() => 1)",
    ] {
        let project = Project::new("owner", &format!("echo {call}"));
        assert_eq!(project.refusal().0, "KS_CALL", "{call}");
        project.put(
            "main.kscript",
            "import \"acme/files\" as files\necho files.go()",
        );
        project.put(
            "files/index.kscript",
            &format!("export fn go(): any => {call}\n"),
        );
        assert_eq!(project.refusal().0, "KS_CALL", "{call}");
    }
    // Another package cannot open a window in the application's name.
    let main = "import \"acme/other\" as other\necho other.open()";
    let project = Project::new("asks", main);
    project.library(
        "other",
        "acme/other",
        "import \"kscript/desktop\" as desk\nexport fn open(): bool => desk.ask([\"say\"]).ok\n",
    );
    project.put(
        "other/kscript.json",
        &json!({
            "schemaVersion": 1, "kind": "library", "name": "acme/other", "version": "1.0.0",
            "exports": {".": "index.kscript"},
            "dependencies": {"kscript/desktop": {"shared": true}},
        })
        .to_string(),
    );
    for asks in [false, true] {
        project.manifest(json!({
            "kscript/desktop": {"path": "desk"},
            "acme/files": {"path": "files", "host": ["read", "edit"]},
            "acme/other": if asks { json!({"path": "other", "host": ["ask"]}) } else { json!({"path": "other"}) },
        }));
        if asks {
            project.prints(&["--service", &given()], &["true"]);
        } else {
            assert_eq!(project.refusal().0, "KS_GRANT");
        }
    }
}

/// What the window library may do hangs on the application's choice, not on its
/// name: a library can bring a package that is called the same.
#[test]
fn a_library_brings_no_window_library_of_its_own() {
    let main = "import \"acme/other\" as other
fn save(): int {
    files.write(\"note.txt\", \"changed\")
    return 1
}
echo other.run(save)";
    let project = Project::new("brought", main);
    let with = |entries: Value| {
        let mut all = json!({
            "acme/files": {"path": "files", "host": ["read", "edit"]},
            "acme/other": {"path": "other"},
        });
        let entries = entries.as_object().unwrap().clone();
        all.as_object_mut().unwrap().extend(entries);
        project.manifest(all);
    };
    let main = project.0.join("main.kscript");
    let text = fs::read_to_string(&main).unwrap();
    fs::write(&main, text.split_once('\n').unwrap().1).unwrap();
    project.library(
        "other",
        "acme/other",
        "import \"kscript/desktop\" as desk\nexport fn run(call: function): any => desk.run(call)\n",
    );
    project.put(
        "other/kscript.json",
        &json!({
            "schemaVersion": 1, "kind": "library", "name": "acme/other", "version": "1.0.0",
            "exports": {".": "index.kscript"},
            "dependencies": {"kscript/desktop": {"path": "desk"}},
        })
        .to_string(),
    );
    for (source, code) in [
        ("call()", "KS_GRANT"),
        ("hostGuard(call).value", "KS_CALL"),
        ("hostOwn([\"say\"]).ok", "KS_CALL"),
        ("hostOwnWait([\"say\"]).ok", "KS_CALL"),
    ] {
        let source = format!("export fn run(call: function): any => {source}\n");
        project.library("other/desk", "kscript/desktop", &source);
        for entries in [json!({}), json!({"kscript/desktop": {"path": "desk"}})] {
            with(entries);
            assert_eq!(project.refusal().0, code, "{source}");
        }
    }
    // The same folder, once the application names it.
    project.library(
        "other/desk",
        "kscript/desktop",
        "export fn run(call: function): any => hostGuard(call).value\n",
    );
    with(json!({"kscript/desktop": {"path": "other/desk"}}));
    // Without handlers this library hands the function on to nobody.
    assert_eq!(project.refusal().0, "KS_GRANT");
    with(json!({
        "kscript/desktop": {"path": "other/desk"},
        "acme/other": {"path": "other", "handlers": true},
    }));
    project.prints(&["--edit", "data"], &["1"]);
}

#[test]
fn a_program_is_told_only_what_a_screen_needs() {
    let project = Project::new(
        "environment",
        "echo desk.ask([\"environment\"]).values->join(\" \")",
    );
    let service = given();
    project.ways(&["--service", &service], |how, output| {
        assert!(output.status.success(), "{how}: {output:?}");
        let text = String::from_utf8_lossy(&output.stdout);
        let has = |name: &str| text.split_whitespace().any(|known| known == name);
        assert!(!has("APP_TOKEN") && !has("KSCRIPT_HOME"), "{how}: {text}");
        assert_eq!(has("DISPLAY"), cfg!(target_os = "linux"), "{how}: {text}");
    });
}

#[test]
fn a_service_has_no_window() {
    let project = Project::new("served", "echo desk.wait([\"say\"]).ok");
    let service = given();
    let workers = ["--service", &service, "--workers", "2"];
    project.ways(&workers, |how, output| {
        assert!(!output.status.success(), "{how}: {output:?}");
        assert!(told(output).contains("KS_GRANT"), "{how}: {output:?}");
    });
    // Nor steps without an end: each guarded call would bring new ones.
    let project = Project::new("guarded", "echo desk.guard(fn() => 1).ok");
    project.prints(&[], &["true"]);
    for how in ["--native", "--fast"] {
        let app = project.0.join(format!("app{how}"));
        if app.exists() {
            let serve = ["--serve", "--listen", "127.0.0.1:0"];
            let output = project.start(app.to_str().unwrap(), &serve);
            assert!(told(&output).contains("KS_GRANT"), "{how}: {output:?}");
        }
    }
    for call in ["ask([\"say\"])", "wait([\"say\"])", "guard(fn() => 1)"] {
        let main = format!("let r = parallel {{ a: desk.{call}, b: 1 }}\necho 1");
        let project = Project::new("parallel", &main);
        assert_eq!(project.refusal().0, "KS_PARALLEL", "{call}");
    }
}

#[test]
fn a_command_without_the_program_says_how_to_give_it() {
    let project = Project::new("missing", "echo desk.ask([\"say\"]).ok");
    project.cli(&["lock", "main.kscript"]);
    let output = project.cli(&["main.kscript"]);
    assert!(!output.status.success(), "{output:?}");
    let text = told(&output);
    assert!(text.contains("KS_WINDOW"), "{output:?}");
    assert!(text.contains("--service desktop="), "{output:?}");
    // Only a program that can call it is asked for one.
    let unused = Project::new("unused", "echo 1");
    unused.prints(&[], &["1"]);
}

fn system() -> &'static str {
    match std::env::consts::OS {
        "macos" if cfg!(target_arch = "aarch64") => "macos-arm64",
        "macos" => "macos-x64",
        _ if cfg!(target_arch = "aarch64") => "linux-arm64",
        _ => "linux-x64",
    }
}

/// The `programs` of a catalogue whose window program is `PROGRAM`.
fn listed() -> Value {
    let hash = format!("{:x}", Sha256::digest(PROGRAM));
    let file = json!({
        "name": "kscript-desktop", "tag": "catalog/1.1", "size": PROGRAM.len(), "sha256": hash,
    });
    json!({"desktop": {system(): file}})
}

#[test]
fn a_command_finds_the_program_of_its_library_release() {
    let project = Project::new("found", "echo desk.ask([\"say\"]).ok");
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    let (system, hash) = (system(), format!("{:x}", Sha256::digest(PROGRAM)));
    project.catalogue(listed());
    // A production run gets nothing from the network, however it became one.
    // What is fetched is told first, with the system it is for.
    let refused = |output: Output| {
        assert!(told(&output).contains("KS_WINDOW"), "{output:?}");
        assert!(told(&output).contains("--service desktop="), "{output:?}");
        let fetched = String::from_utf8_lossy(&output.stderr);
        assert!(!fetched.contains(system), "{fetched}");
    };
    let production = ["main.kscript", "--env", "prod"];
    refused(project.cli(&production));
    let manifest = project.0.join("kscript.json");
    let plain = fs::read_to_string(&manifest).unwrap();
    let mut named: Value = serde_json::from_str(&plain).unwrap();
    named["environments"] = json!({"production": {}, "live": {}});
    fs::write(&manifest, named.to_string()).unwrap();
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    refused(project.cli(&["main.kscript", "--env", "production"]));
    // Without the developer tools, a command cannot see what "live" is.
    let names = ["prod", "production", "live"];
    let known = if cfg!(feature = "ide") { 2 } else { 3 };
    for name in &names[..known] {
        let mut shell = project.command(env!("CARGO_BIN_EXE_kscript"));
        shell.env("KSCRIPT_ENV", name).arg("main.kscript");
        refused(shell.output().unwrap());
        project.put(".env", &format!("KSCRIPT_ENV={name}\n"));
        refused(project.cli(&["main.kscript"]));
        fs::remove_file(project.0.join(".env")).unwrap();
    }
    fs::write(&manifest, plain).unwrap();
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    // It is there, so nothing else has to be typed.
    let place = format!("home/programs/{hash}/KScript");
    project.put(&place, PROGRAM);
    let place = project.0.join(place);
    fs::set_permissions(&place, fs::Permissions::from_mode(0o700)).unwrap();
    for args in [&["main.kscript"][..], &["run", "main.kscript"], &production] {
        let output = project.cli(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
    // Another file in its place is never started.
    let marker = project.0.join("started");
    let other = format!("#!/bin/sh\ntouch '{}'\n", marker.display());
    fs::write(&place, other).unwrap();
    let output = project.cli(&["main.kscript"]);
    assert!(told(&output).contains("KS_CATALOG"), "{output:?}");
    assert!(!marker.exists());
}

/// A project can call its production anything. Such a run fetches nothing
/// either, however the name was chosen.
#[test]
#[cfg(feature = "ide")]
fn a_production_of_the_project_fetches_no_program() {
    crate::support::needs_released_catalogue!();
    let project = Project::new("live", "echo desk.ask([\"say\"]).ok");
    let released = fs::read_to_string(std::env::var("KSCRIPT_CATALOG").unwrap()).unwrap();
    let mut catalogue: Value = serde_json::from_str(&released).unwrap();
    catalogue["programs"] = listed();
    project.put("kscript-libraries-v1.json", &catalogue.to_string());
    let done = |args: &[&str]| {
        let output = project.cli(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
    };
    done(&["lib", "add", "kscript/run"]);
    let environments = "import \"kscript/run\" as environment
environment local(default) { fn build(setup: Setup) => setup->run(as: script) }
environment production { fn build(setup: Setup) => setup->run(as: script) }
environment live(extends: production) { fn build(setup: Setup) => setup }
environment later(extends: live) { fn build(setup: Setup) => setup }";
    project.put("environments.kscript", environments);
    done(&["deploy", "--lock"]);
    done(&["lock", "main.kscript"]);
    let refused = |args: &[&str], variable: Option<&str>| {
        let mut command = project.command(env!("CARGO_BIN_EXE_kscript"));
        command.envs(variable.map(|name| ("KSCRIPT_ENV", name)));
        let output = command.arg("main.kscript").args(args).output().unwrap();
        let ways = format!("{args:?} {variable:?}: {output:?}");
        assert!(told(&output).contains("KS_WINDOW"), "{ways}");
        assert!(!told(&output).contains(system()), "{ways}");
    };
    for name in ["production", "live", "later"] {
        refused(&["--env", name], None);
        refused(&[], Some(name));
        // The shell of a production host cannot be talked into another one.
        refused(&["--env", "local"], Some(name));
        project.put(".env", &format!("KSCRIPT_ENV={name}\n"));
        refused(&[], None);
        fs::remove_file(project.0.join(".env")).unwrap();
    }
    // Its file is here, or it is the default.
    project.put(".env.live", "");
    refused(&[], None);
    fs::remove_file(project.0.join(".env.live")).unwrap();
    let marked = environments
        .replace("local(default)", "local")
        .replace("live(", "live(default, ");
    project.put("environments.kscript", &marked);
    done(&["deploy", "--lock"]);
    refused(&[], None);
}

/// Answers the calls of a packaged program, as the window program that started
/// it does. The rest is what it said and how it ended.
#[cfg(feature = "fast-build")]
fn opened(program: &str, folder: &std::path::Path) -> (Vec<String>, Output) {
    use std::io::{Read, Write};
    let mut child = Command::new(program)
        .current_dir(folder)
        .args(["--service", "desktop=-"])
        .env("KSCRIPT_STDIN", "frames")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let mut calls = vec![];
    let mut size = [0; 4];
    while output.read_exact(&mut size).is_ok() {
        let mut call = vec![0; u32::from_le_bytes(size) as usize];
        output.read_exact(&mut call).unwrap();
        calls.push(String::from_utf8_lossy(&call[4..]).into_owned());
        // No code, and one value.
        let answer = [
            &12u32.to_le_bytes()[..],
            &[0; 4],
            &4u32.to_le_bytes(),
            b"good",
        ]
        .concat();
        input.write_all(&answer).unwrap();
        input.flush().unwrap();
    }
    (calls, child.wait_with_output().unwrap())
}

#[test]
#[cfg(feature = "fast-build")]
fn an_app_speaks_to_the_program_that_opened_it() {
    let project = Project::new("app", "echo desk.wait([\"open\"]).values");
    let service = given();
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    let out = project.0.join("made");
    let out = out.to_str().unwrap();
    let build = [
        "build",
        "main.kscript",
        "--app",
        "--service",
        &service,
        "--out",
        out,
    ];
    let output = project.cli(&build);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let app = &report["result"]["apps"][0];
    let path = app["path"].as_str().unwrap();
    assert!(app["notes"][0].as_str().unwrap().ends_with("main.kscript"));
    let (calls, output) = opened(path, &project.0);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(calls, ["open"]);
    // Its output carries the calls, so what it says is on the other one.
    assert_eq!(output.stderr, b"[good]\n", "{output:?}");
    // Nobody would answer in a terminal.
    let output = project.start(path, &["--service", "desktop=-"]);
    assert!(told(&output).contains("KS_GRANT"), "{output:?}");
    // The command starts programs and is started by none.
    let output = project.cli(&["main.kscript", "--service", "desktop=-"]);
    assert!(!output.status.success(), "{output:?}");
}

#[test]
#[cfg(feature = "fast-build")]
fn an_app_carries_the_files_of_build_and_names_them() {
    let project = Project::new("carries", "echo desk.wait([\"open\"]).values");
    let text = fs::read_to_string(project.0.join("kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&text).unwrap();
    manifest["build"] = json!({"files": ["pages"]});
    project.put("kscript.json", &manifest.to_string());
    project.put("pages/a.html", "carried-5e0c91d7");
    project.put("pages/.hidden", "unlisted-83ab26f4");
    project.put("other.txt", "unlisted-83ab26f4");
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    let (service, out) = (given(), project.0.join("made"));
    let build = ["build", "main.kscript", "--app", "--service", &service];
    let build = [&build[..], &["--out", out.to_str().unwrap()]].concat();
    let output = project.cli(&build);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let app = &report["result"]["apps"][0];
    for name in ["pages/a.html", "pages/.hidden"] {
        let notes = app["notes"].as_array().unwrap();
        assert!(notes.iter().any(|n| n.as_str().unwrap().contains(name)));
    }
    let path = app["path"].as_str().unwrap();
    let program = fs::read(path).unwrap();
    let holds = |text: &str| program.windows(text.len()).any(|w| w == text.as_bytes());
    assert!(holds("carried-5e0c91d7"));
    assert!(!holds("unlisted-83ab26f4"));
    assert_eq!(opened(path, &project.0).0, ["open"]);
    fs::remove_file(path).unwrap();
    project.put("pages/.env", "TOKEN=1");
    let output = project.cli(&build);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["diagnostics"][0]["reason"], "env", "{report}");
}

/// The settings that a window script declares. On the maker's machine `kscript
/// FILE` reads the `.env` files. The app has what is in kscript.json, for the
/// environment that its build names, and never a value of that machine.
#[test]
#[cfg(feature = "fast-build")]
fn an_app_has_the_settings_of_its_build_and_reads_no_env_file() {
    let project = Project::new(
        "settings",
        "import \"acme/settings\" as settings
settings App {
    color: string = \"none\"
    token: hidden string?
}
fn shown(): any => desk.ask([\"say\", App.color, settings.environment() ?? \"none\", App.token == null ? \"no token\" : \"a token\"])
echo desk.guard(shown).value.values",
    );
    project.library(
        "settings",
        "acme/settings",
        include_str!("support/stand_ins/settings.kscript"),
    );
    let service = given();
    let manifest = json!({
        "schemaVersion": 1,
        "dependencies": {
            "kscript/desktop": {"path": "desk"},
            "acme/files": {"path": "files", "host": ["read", "edit"]},
            "acme/settings": {"path": "settings", "host": ["settings"]},
        },
        "settings": {"color": "red"},
        "environments": {"staging": {"settings": {"color": "blue"}}, "production": {}},
    });
    project.put("kscript.json", &manifest.to_string());
    project.put(".env", "COLOR=green\nTOKEN=s3cret\n");
    project.put(".env.staging", "COLOR=yellow\n");
    // The same files stand where the app starts.
    project.put("data/.env", "COLOR=green\nTOKEN=s3cret\n");
    project.put("data/.env.staging", "COLOR=yellow\n");
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    let run = project.cli(&["main.kscript", "--service", &service]);
    assert_eq!(told(&run), "[yellow, staging, a token]\n", "{run:?}");
    for (environment, said) in [
        (&[][..], ["red", "none", "no token"]),
        (&["--env", "staging"], ["blue", "staging", "no token"]),
        (&["--env", "production"], ["red", "production", "no token"]),
    ] {
        let out = project.0.join(format!("made-{}", environment.len()));
        let out = out.to_str().unwrap();
        let build = [
            "build",
            "main.kscript",
            "--app",
            "--service",
            &service,
            "--out",
            out,
        ];
        let output = project.cli(&[&build[..], environment].concat());
        assert!(output.status.success(), "{environment:?}: {output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let path = report["result"]["apps"][0]["path"].as_str().unwrap();
        let program = fs::read(path).unwrap();
        for value in ["s3cret", "yellow", "green"] {
            let found = program.windows(value.len()).any(|w| w == value.as_bytes());
            assert!(!found, "{environment:?} {value}");
        }
        for folder in ["", "data"] {
            let (calls, output) = opened(path, &project.0.join(folder));
            assert!(output.status.success(), "{environment:?}: {output:?}");
            assert!(
                said.iter().all(|word| calls[0].contains(word)),
                "{environment:?} {calls:?}"
            );
        }
        fs::remove_file(path).unwrap();
    }
}

/// A command of a library answers with text and ends: nobody waits there for
/// a person in a window.
#[test]
#[cfg(feature = "ide")]
fn a_command_of_a_library_opens_no_window() {
    let project = Project::new("command", "");
    let service = given();
    for call in ["ask([\"say\"])", "wait([\"say\"])", "guard(fn() => 1)"] {
        project.library(
            "tool",
            "acme/tool",
            &format!(
                "import \"kscript/desktop\" as desk
export fn command(words: list<string>): map {{
    desk.{call}
    return {{text: \"opened\"}}
}}"
            ),
        );
        project.put(
            "tool/kscript.json",
            &json!({
                "schemaVersion": 1, "kind": "library", "name": "acme/tool", "version": "1.0.0",
                "exports": {".": "index.kscript"}, "commands": {"tool": {"program": "command"}},
                "dependencies": {"kscript/desktop": {"shared": true}},
            })
            .to_string(),
        );
        project.manifest(json!({
            "kscript/desktop": {"path": "desk"},
            "acme/files": {"path": "files", "host": ["read", "edit"]},
            "acme/tool": {"path": "tool", "host": ["ask"]},
        }));
        let lock = project.cli(&["lock", "main.kscript", "--env", "dev"]);
        assert!(lock.status.success(), "{call}: {lock:?}");
        let output = project.cli(&["tool", "show", "--service", &service]);
        assert!(!output.status.success(), "{output:?}");
        assert!(told(&output).contains("KS_GRANT"), "{call}: {output:?}");
    }
}

/// The window program was closed by force, or fell over, while a handler works.
#[test]
#[cfg(feature = "fast-build")]
fn an_app_ends_with_the_program_that_opened_it() {
    use std::io::Read;
    let project = Project::new(
        "alone",
        "desk.wait([\"open\"])\nwhile true { files.write(\"note.txt\", \"on\") }",
    );
    assert!(project.cli(&["lock", "main.kscript"]).status.success());
    let (service, out) = (given(), project.0.join("made"));
    let build = ["build", "main.kscript", "--app", "--service", &service];
    let output = project.cli(&[&build[..], &["--out", out.to_str().unwrap()]].concat());
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut child = Command::new(report["result"]["apps"][0]["path"].as_str().unwrap())
        .current_dir(&project.0)
        .args(["--service", "desktop=-", "--edit", "data"])
        .env("KSCRIPT_STDIN", "frames")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut call = [0; 4];
    child
        .stdout
        .as_mut()
        .unwrap()
        .read_exact(&mut call)
        .unwrap();
    std::io::Write::write_all(&mut input, &[4, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    let note = project.0.join("data/note.txt");
    while fs::read(&note).unwrap() != b"on" {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(child.try_wait().unwrap().is_none());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(told(&output).contains("KS_SERVICE"), "{output:?}");
}

#[test]
#[cfg(feature = "fast-build")]
fn an_app_is_refused_with_the_reason() {
    let project = Project::new("refused", "echo desk.wait([\"open\"])");
    let service = given();
    let refusal = |args: &[&str]| {
        project.cli(&["lock", "main.kscript"]);
        let output = project.cli(&[&["build", "main.kscript", "--app"], args].concat());
        assert!(!output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        report["diagnostics"][0]["code"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // Neither the library release nor `--parts` has the programs of a system.
    let target = if cfg!(target_os = "macos") {
        "linux-x64"
    } else {
        "macos-arm64"
    };
    let parts = project.0.to_str().unwrap();
    let args = ["--service", &service, "--parts", parts, "--target", target];
    // A production run fetches nothing, so what a release has plays no part.
    project.cli(&["lock", "main.kscript"]);
    let output = project
        .command(env!("CARGO_BIN_EXE_kscript"))
        .env("KSCRIPT_ENV", "prod")
        .args(["build", "main.kscript", "--app"])
        .args(args)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["diagnostics"][0]["code"], "KS_APP", "{report}");
    // A build that cannot get the runtime says why.
    let output = project
        .command(env!("CARGO_BIN_EXE_kscript"))
        .env("KSCRIPT_NO_DOWNLOADS", "1")
        .args(["build", "main.kscript", "--app"])
        .args(args)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let help = report["diagnostics"][0]["help"].as_str().unwrap();
    assert!(
        help.starts_with("KSCRIPT_NO_DOWNLOADS is set. "),
        "{report}"
    );
    let manifest = project.0.join("kscript.json");
    let text = fs::read_to_string(&manifest).unwrap();
    let mut data: Value = serde_json::from_str(&text).unwrap();
    data["app"] = json!({"wrong": 1});
    project.put("kscript.json", &data.to_string());
    assert_eq!(refusal(&["--service", &service]), "KS_APP");
    data["app"] = json!("Notes");
    project.put("kscript.json", &data.to_string());
    assert_eq!(refusal(&["--service", &service]), "KS_MANIFEST");
    data["app"] = Value::Null;
    data.as_object_mut().unwrap().remove("app");
    project.put("kscript.json", &data.to_string());
    project.put("main.kscript", "echo 1");
    assert_eq!(refusal(&["--service", &service]), "KS_APP");
    // A library is no app.
    let mut library: Value =
        serde_json::from_str(&fs::read_to_string(project.0.join("desk/kscript.json")).unwrap())
            .unwrap();
    library["app"] = json!({});
    project.put("desk/kscript.json", &library.to_string());
    project.put("main.kscript", "import \"kscript/desktop\" as desk\n");
    assert_eq!(project.refusal().0, "KS_MANIFEST");
}

#[test]
fn a_package_without_handlers_hands_no_function_on() {
    let project = Project::new("handover", "");
    project.library(
        "other",
        "acme/other",
        "export struct Button { run: function }
export fn press(call: function): any => call()
export fn all(calls: list<function>): int => calls.length
export fn button(one: Button): any => 1
export fn any(value: any): int => 1\n",
    );
    project.put(
        "relay/kscript.json",
        &json!({
            "schemaVersion": 1, "kind": "library", "name": "acme/relay", "version": "1.0.0",
            "exports": {".": "index.kscript"},
            "dependencies": {"acme/other": {"shared": true}},
        })
        .to_string(),
    );
    project.manifest(json!({
        "acme/relay": {"path": "relay"},
        "acme/other": {"path": "other", "handlers": true},
    }));
    project.put(
        "main.kscript",
        "import \"acme/relay\" as relay\nfn save(): int => 1\necho relay.send(save)\n",
    );
    let relay = |body: &str| {
        project.put(
            "relay/index.kscript",
            &format!(
                "import \"acme/other\" as other\nexport fn send(call: function): any {body}\n"
            ),
        );
    };
    for body in [
        "=> other.press(call)",
        "=> other.all([call])",
        "=> other.button({run: call})",
        "{ let held: list<function> = [call]\nreturn other.all(held) }",
        "=> [call]->map(other.press)",
        "=> [call]->filter(other.any)",
        "=> [call]->sortBy(other.press)",
        "{ let f = other.press\nreturn f(call) }",
    ] {
        relay(body);
        assert_eq!(project.refusal().0, "KS_GRANT", "{body}");
    }
    // A function written at the call is the package's own, and a value that
    // says nothing about holding one still passes.
    for body in ["=> other.press(fn() => 1)", "=> other.any([call])"] {
        relay(body);
        let output = project.cli(&["lock", "main.kscript"]);
        assert!(output.status.success(), "{body}: {output:?}");
    }
}
