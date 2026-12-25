// A bad index, a missing key, a division by zero and an overflow can be caught,
// as `Index` and `Math`. Limits stay fatal. The VM and standalone agree.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-faults-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Script(dir)
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut message: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            message["result"].take()
        } else {
            message["diagnostics"][0].take()
        }
    }

    /// As `parity`, and the same output from native code.
    fn everywhere(&self, expected: &[&str]) {
        self.parity(Ok(expected));
        let binary = self
            .0
            .join(format!("native{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap(), "--native"], 0);
        let native = Command::new(binary).output().unwrap();
        assert!(native.status.success(), "{native:?}");
        assert_eq!(
            native.stdout,
            format!("{}\n", expected.join("\n")).as_bytes()
        );
    }

    /// The VM and the standalone executable agree on output, or on the code of
    /// the failure and the line it began on.
    fn parity(&self, expected: Result<&[&str], (&str, u64)>) {
        self.invoke("check", &[], 0);
        let status = if expected.is_ok() { 0 } else { 3 };
        let vm = self.invoke("run", &[], status);
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        let native = Command::new(binary).output().unwrap();
        assert_eq!(native.status.code(), Some(status), "{native:?}");
        match expected {
            Ok(lines) => {
                let text = lines.join("\n");
                assert_eq!(vm["output"], text.as_str());
                assert_eq!(native.stdout, format!("{text}\n").as_bytes());
            }
            Err((code, line)) => {
                assert_eq!(vm["code"], code, "{vm}");
                assert_eq!(vm["span"]["line"], line, "{vm}");
                let stderr = String::from_utf8(native.stderr).unwrap();
                assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
            }
        }
    }
}

#[test]
fn each_fault_is_caught_by_its_type() {
    Script::new(
        r#"fn zero(): int => 0
fn empty(): list<int> => []
fn most(): int => 9223372036854775807
echo (1 / zero()) catch Math => err.code
echo (1 % zero()) catch Math => err.code
echo (most() + 1) catch Math => err.code
echo (most() * 2) catch Math => err.code
echo (-most() - 2) catch Math => err.code
echo [most(), 1]->sum() catch Math => err.code
echo empty()[0] catch Index => err.code
let row = {a: 1}
echo row.b catch Index => err.code
echo row["b"] catch Index => err.code
var xs = empty()
try { echo xs->pop() } catch Index as e { echo e.type }
try { xs[5] = 1 } catch Index as e { echo e.code }
var m = {a: {n: 1}}
try { m["x"]["n"] = 1 } catch Index as e { echo e.code }
echo "{xs.length} {m.a.n}"
"#,
    )
    .parity(Ok(&[
        "KS_DIV_ZERO",
        "KS_DIV_ZERO",
        "KS_OVERFLOW",
        "KS_OVERFLOW",
        "KS_OVERFLOW",
        "KS_OVERFLOW",
        "KS_INDEX",
        "KS_KEY",
        "KS_KEY",
        "Index",
        "KS_INDEX",
        "KS_KEY",
        "0 1",
    ]));
}

#[test]
fn one_bad_row_does_not_end_the_program() {
    Script::new(
        r#"fn share(total: int, people: int): int {
    try { return total->divFloor(people) } finally { echo "done {people}" }
}
var sum = 0
for people in [2, 0, 5] {
    try {
        sum += share(10, people)
    } catch err {
        echo "skipped: {err.type} {err.code}"
    }
}
echo sum
fn safe(n: int): int => share(10, n)
catch Math => -1
echo safe(0)
"#,
    )
    .parity(Ok(&[
        "done 2",
        "done 0",
        "skipped: Math KS_DIV_ZERO",
        "done 5",
        "7",
        "done 0",
        "-1",
    ]));
}

#[test]
fn a_fault_that_is_passed_on_keeps_its_code_and_place() {
    // Another type's handler, a `finally` and a bare `throw` pass it on.
    for body in [
        "try {\n    echo row[\"b\"]\n} catch NotFound { echo 1 }",
        "try {\n    echo row[\"b\"]\n} finally { echo 1 }",
        "try {\n    echo row[\"b\"]\n} catch Type { echo 1 }",
        "try {\n    echo row[\"b\"]\n} catch err { throw }",
    ] {
        Script::new(&format!("let row = {{a: 1}}\n{body}\n")).parity(Err(("KS_KEY", 3)));
    }
    Script::new("fn zero(): int => 0\nfn half(): int {\n    return 1->divFloor(zero())\n}\ntry {\n    echo half()\n} finally { echo 1 }\n")
        .parity(Err(("KS_DIV_ZERO", 3)));
    // A fault nobody stands around reports as before, also after one was caught.
    Script::new("fn zero(): int => 0\necho (1 / zero()) catch => 0\necho 2\necho 1 / zero()\n")
        .parity(Err(("KS_DIV_ZERO", 4)));
}

#[test]
fn limits_stay_fatal() {
    Script::new("fn down(n: int): int => down(n + 1)\necho down(0) catch => 5\n")
        .parity(Err(("KS_RESOURCE_LIMIT", 1)));
    Script::new("echo \"x\"->repeat(2000000) catch => \"caught\"\n")
        .parity(Err(("KS_VALUE_LIMIT", 1)));
}

#[test]
fn the_names_of_faults_are_taken() {
    for name in ["Math", "Index"] {
        let script = Script::new(&format!("error {name} {{ id: int }}\n"));
        assert_eq!(script.invoke("check", &[], 3)["code"], "KS_DUPLICATE");
    }
}

#[test]
fn an_error_has_its_own_message_and_field_values() {
    Script::new(
        r#"error OutOfStock(status: 409, message: "Out of stock") { left: int = 0, sku: string }
error Gone(message: "Gone")
error Late { minutes: int = 5 }
fn take(sku: string) {
    throw OutOfStock { sku: sku }
}
fn gone() {
    throw Gone
}
try { take("a1") } catch OutOfStock as e { echo "{e.message} {e.left} {e.sku}" }
try { take("b2") } catch OutOfStock as e { echo e.sku }
try { throw OutOfStock "Only 2" { left: 2, sku: "c3" } } catch OutOfStock as e { echo "{e.message} {e.left}" }
try { gone() } catch Gone as e { echo e.message }
try { throw Late(message: "now") } catch Late as e { echo "{e.minutes} {e.message}" }
"#,
    )
    .parity(Ok(&["Out of stock 0 a1", "b2", "Only 2 2", "Gone", "5 now"]));
    for (source, code) in [
        // A message is needed where the declaration has none, or there is none.
        ("error Late { minutes: int = 5 }\nthrow Late\n", "KS_FIELD"),
        ("throw Unknown\n", "KS_SYNTAX"),
        // Also a field without a value of its own.
        (
            "error Gone(message: \"x\") { id: int }\nthrow Gone\n",
            "KS_FIELD",
        ),
        (
            "error Late { minutes: int = \"five\" }\nthrow Late \"x\"\n",
            "KS_TYPE",
        ),
        (
            "fn n(): int => 1\nerror Late { minutes: int = n() }\n",
            "KS_CONST",
        ),
        (
            "error Late(message: \"a\", message: \"b\")\n",
            "KS_DUPLICATE",
        ),
        ("error Late(exposed, message: \"a\")\n", "KS_MISSING"),
    ] {
        assert_eq!(
            Script::new(source).invoke("check", &[], 3)["code"],
            code,
            "{source}"
        );
    }
}

#[test]
fn a_catch_of_a_parent_takes_its_children() {
    Script::new(
        r#"error Storage { path: string = "?" }
error Missing extends Storage { retries: int = 1 }
error Gone extends Missing
error Full extends IO { left: int }
fn fail(n: int) {
    if n == 0 => throw Storage "s" { path: "a" }
    if n == 1 => throw Missing "m"
    if n == 2 => throw Gone "g" { path: "c" }
    throw Full "f" { left: 2 }
}
for n in 0..3 {
    try { fail(n) } catch Storage as e { echo "{e.type} {e.path}" }
}
try { fail(2) } catch Missing as e { echo "{e.type} {e.retries}" }
try {
    try { fail(1) } catch Storage { throw }
} catch Missing as e { echo "{e.retries}" }
try { fail(3) } catch IO as e { echo "{e.type} {e.left}" }
try {
    try { fail(0) } catch Missing { echo "no" }
} catch err { echo "passed {err.type}" }
echo fail(2) catch Storage => "short"
try { fail(1) } catch Gone { echo "no" } catch Missing { echo "child first" } catch Storage { echo "no" }
"#,
    )
    .parity(Ok(&[
        "Storage a",
        "Missing ?",
        "Gone c",
        "Gone 1",
        "1",
        "Full 2",
        "passed Storage",
        "short",
        "child first",
    ]));
    for (source, code) in [
        (
            "error A {}\nerror B extends A\ntry { throw B \"b\" } catch A { echo 1 } catch B { echo 2 }\n",
            "KS_UNREACHABLE",
        ),
        ("error A extends B\nerror B extends A\n", "KS_TYPE"),
        ("error A extends A\n", "KS_TYPE"),
        ("error A extends Nothing\n", "KS_TYPE"),
        ("error A extends Forbidden\n", "KS_TYPE"),
        ("struct S { a: int }\nerror A extends S\n", "KS_TYPE"),
        (
            "error A { n: int }\nerror B extends A { n: string }\n",
            "KS_DUPLICATE",
        ),
    ] {
        assert_eq!(
            Script::new(source).invoke("check", &[], 3)["code"],
            code,
            "{source}"
        );
    }
}

#[test]
fn a_child_answers_with_its_parents_status() {
    let program = Script::new(
        r#"error Missing extends NotFound { id: int }
error Deleted extends Missing
error Taken(status: 409, exposed) { seat: string }
error Held extends Taken { until: int }
error Late(status: 503) extends Taken { seat: string }
error Plain extends IO
echo 1
"#,
    );
    let described = program.invoke("describe", &[], 0);
    let of = |name: &str| {
        let types = described["types"].as_array().unwrap();
        let found = types.iter().find(|t| t["name"] == name).unwrap();
        (found["status"].as_i64(), found["exposed"].as_bool())
    };
    assert_eq!(of("Missing").0, Some(404));
    assert_eq!(of("Deleted").0, Some(404));
    assert_eq!(of("Held"), (Some(409), Some(true)));
    assert_eq!(of("Late").0, Some(503));
    assert_eq!(of("Plain").0, None);
    // What an exposed parent sends, a child sends too.
    let hidden = "error Taken(status: 409, exposed) { seat: string }\nerror Held extends Taken { by: any }\n";
    assert_eq!(
        Script::new(hidden).invoke("check", &[], 3)["code"],
        "KS_EXPOSE"
    );
}

#[test]
fn a_child_caught_by_its_parent_is_checked_as_itself() {
    Script::new(
        r#"error Storage { at: duration }
error Missing extends Storage { seen: duration }
fn give(kind: string) {
    let sent: map = {type: kind, message: "m", at: "2s", seen: "3s"}
    throw sent
}
for kind in ["Storage", "Missing"] {
    try { give(kind) } catch Storage as e { echo "{e.at + 1s} {e->has('seen')}" }
}
try {
    try { give("Missing") } catch Storage { throw }
} catch Missing as e { echo e.seen + 1s }
"#,
    )
    .parity(Ok(&["3s false", "3s true", "4s"]));
}

#[test]
fn a_catch_takes_the_declared_error_not_its_name() {
    let script = Script::new(
        r#"import './jobs.kscript' as jobs
error GiveUp {}
error Stopped extends GiveUp
fn name(action: int): string {
    try {
        if action == 0 => jobs.fail()
        if action == 1 => throw GiveUp "mine"
        if action == 2 => throw Stopped "stopped"
        if action == 3 => jobs.lost()
        throw {type: "GiveUp", message: "sent"}
    } catch GiveUp as e {
        return "own {e.message}"
    } catch err {
        return "other {err.message}"
    }
}
for action in 0..5 { echo name(action) }
echo jobs.run(fn() { throw GiveUp "mine" })
echo jobs.run(fn() => jobs.fail())
echo jobs.run(fn() { throw Stopped "stopped" })
"#,
    );
    fs::write(
        script.0.join("jobs.kscript"),
        r#"export error GiveUp {}
export error Lost extends GiveUp
export fn fail() { throw GiveUp "theirs" }
export fn lost() { throw Lost "lost" }
export fn run(work: any): string {
    try { work() } catch GiveUp as e { return "job gave up: {e.message}" }
    catch err { return "not the job's: {err.message}" }
    return "done"
}
"#,
    )
    .unwrap();
    script.everywhere(&[
        "other theirs",
        "own mine",
        "own stopped",
        "other lost",
        // Nothing but the name says what a map that no declaration made is.
        "own sent",
        "not the job's: mine",
        "job gave up: theirs",
        "not the job's: stopped",
    ]);
}

#[test]
fn an_imported_error_and_its_children_are_taken_by_the_import() {
    let script = Script::new(
        r#"import './jobs.kscript' as jobs
error Lost {}
for n in 0..2 {
    try { jobs.lost() } catch jobs.GiveUp as e { echo "{e.type} {e.at}" }
}
try { jobs.lost() } catch Lost { echo "no" } catch err { echo "not mine" }
try { throw Lost "x" } catch jobs.GiveUp { echo "no" } catch err { echo "mine" }
try { jobs.lost() } catch Lost { echo "no" } catch jobs.Lost as e { echo "theirs {e.at}" }
"#,
    );
    fs::write(
        script.0.join("jobs.kscript"),
        r#"export error GiveUp { at: int = 1 }
export error Lost extends GiveUp
export fn lost() { throw Lost "lost" { at: 7 } }
"#,
    )
    .unwrap();
    script.everywhere(&["Lost 7", "Lost 7", "not mine", "mine", "theirs 7"]);
}
