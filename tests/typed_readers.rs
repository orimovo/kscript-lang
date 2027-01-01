//! A function value with a result type of its own: whoever calls it can catch
//! a result that is not of that type. A question of `kscript/terminal` asks
//! again that way.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

pub struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const LIBRARY: &str = r#"
/// The first text that `read` accepts, as `terminal.askAs` does it.
export fn first<T>(texts: list<string>, read: fn(string): T): T {
    for text in texts {
        try {
            return read(text)
        } catch Type => echo "no {text}"
    }
    throw Nothing "Nothing fits"
}
"#;

const TYPES: &str = r#"import "./first.kscript" as own
type Age with [int] { min: 18 }
type Title with [string] { min: 2 }
struct Guest { name: Title, age: Age }
"#;

impl Script {
    fn new(source: &str) -> Self {
        Self::with(&[("first.kscript", LIBRARY)], &format!("{TYPES}{source}"))
    }

    /// A script and the files beside it.
    pub fn with(files: &[(&str, &str)], source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-reader-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        for (name, text) in files.iter().chain(&[("main.kscript", source)]) {
            fs::write(dir.join(name), text).unwrap();
        }
        Script(dir)
    }

    pub fn cli(&self, action: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut document: Value = serde_json::from_slice(&output.stdout).unwrap();
        match status {
            0 => document["result"].take(),
            _ => document["diagnostics"][0].take(),
        }
    }

    /// The same lines, or the same code, on the VM and as a program.
    pub fn both(&self, expected: Result<&[&str], &str>) -> Value {
        let status = if expected.is_ok() { 0 } else { 3 };
        let vm = self.cli("run", &[], status);
        let app = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.cli("build", &["--out", app.to_str().unwrap()], 0);
        let native = Command::new(app).output().unwrap();
        assert_eq!(native.status.code(), Some(status), "{native:?}");
        match expected {
            Ok(lines) => {
                assert_eq!(vm["output"], lines.join("\n"));
                let native = String::from_utf8(native.stdout).unwrap();
                assert_eq!(native.lines().collect::<Vec<_>>(), lines);
            }
            Err(code) => {
                assert_eq!(vm["code"], code, "{vm}");
                let stderr = String::from_utf8(native.stderr).unwrap();
                assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
            }
        }
        vm
    }
}

#[test]
fn a_caller_catches_a_result_that_breaks_the_written_type() {
    Script::new(
        r#"echo own.first(["ten", "12", "21"], fn(text): Age => text->toInt())
echo own.first(["", "x@", "me@example.com"], fn(text): email => text)
let names = ["Joan"]
let guest = own.first(["1,2", "44,2", "44,33"], fn(text): Guest {
    let parts = text->split(",")
    if parts[1] == "2" => return {name: names[0], age: parts[1]->toInt()}
    return {name: names[0], age: parts[1]->toInt()}
})
echo guest.age
echo own.first(["12"], fn(text): Age? => null) == null"#,
    )
    .both(Ok(&[
        "no ten",
        "no 12",
        "21",
        "no ",
        "no x@",
        "me@example.com",
        "no 1,2",
        "no 44,2",
        "33",
        "true",
    ]));
}

#[test]
fn the_failure_says_what_was_wrong() {
    Script::new(
        r#"let read = fn(text: string): Age => text->toInt()
fn told(read: fn(string): Age): string {
    try { return "{read("12")}" } catch Type as failure {
        return "{failure->get("code")} {failure->get("expected")} {failure->get("errors")->length()}"
    }
}
echo told(read)"#
            .replace("->length()", ".length")
            .as_str(),
    )
    .both(Ok(&["KS_REFINEMENT Age 1"]));
}

#[test]
fn nobody_catching_it_ends_the_script_with_the_same_code_and_place() {
    let source = r#"fn call(read: fn(string): any): any => read("12")
echo call(fn(text): Age => text->toInt())"#;
    let script = Script::new(source);
    let failure = script.both(Err("KS_REFINEMENT"));
    let whole = format!("{TYPES}{source}");
    let start = whole.rfind("text->toInt()").unwrap();
    assert_eq!(failure["start"], start, "{failure}");
}

// The result is checked once the function has ended, so its own `try` is not
// a place to catch it, and what `finally` does still happens.
#[test]
fn a_try_inside_the_function_does_not_take_its_result() {
    Script::new(
        r#"echo own.first(["12", "x", "30"], fn(text): Age {
    try {
        return text->toInt()
    } catch Type {
        return 19
    } finally {
        echo "tried {text}"
    }
})"#,
    )
    .both(Ok(&["tried 12", "no 12", "tried x", "19"]));
}

// Turned on purpose on 1 January 2027 (ruling on A-118): what the data of a run
// gives back is caught, wherever the function was written and however it was
// passed. Until then a named function and a type from the slot stayed fatal.
#[test]
fn a_named_function_and_a_type_from_the_slot_are_caught_by_the_caller() {
    for source in [
        r#"fn readAge(text: string): Age => text->toInt()
fn call(read: fn(string): Age): string {
    try { return "{read("12")}" } catch Type => return "caught"
}
echo call(readAge)"#,
        r#"fn call(read: fn(string): Age): string {
    try { return "{read("12")}" } catch Type => return "caught"
}
echo call(fn(text) => text->toInt())"#,
    ] {
        Script::new(source).both(Ok(&["caught"]));
    }
    // A caller with a `catch` of its own goes on to the next.
    Script::new(
        r#"fn readAge(text: string): Age => text->toInt()
echo own.first(["12", "21"], readAge)"#,
    )
    .both(Ok(&["no 12", "21"]));
    // Nobody catches it: the same code as before.
    for source in [
        r#"fn readAge(text: string): Age => text->toInt()
echo readAge("12")"#,
        r#"fn call(read: fn(string): Age): Age => read("12")
echo call(fn(text) => text->toInt())"#,
    ] {
        Script::new(source).both(Err("KS_REFINEMENT"));
    }
}

// The check belongs to the call: no `try` inside the function sees it, wherever
// the function is written and however it is called.
#[test]
fn no_try_of_the_function_takes_its_own_result_and_every_caller_can() {
    Script::new(
        r#"fn give(): any => 12
fn mine(): Age { try { return give() } catch => return 20 }
fn typed(): Age { try { return give() } catch Type { return 20 } }
fn held(): Age { try { let x = give()
    return x } catch => return 20 }
fn fin(): Age { try { return give() } finally { echo "finally" } }
fn good(): Age { try { return 30 } catch => return 20 }
fn named(x: int): Age => give()
struct Box { n: int = 0
    fn get(): Age { try { return give() } catch => return 20 } }
for f in [mine, typed, held, fin] {
    try { echo f() } catch Type { echo "caller" }
}
echo good()
try { echo Box()->get() } catch Type { echo "method" }
try { echo named(1) } catch Type { echo "direct" }
try { echo [1]->map(named) } catch Type { echo "passed" }
try { echo [1]->map(fn(x): Age => give()) } catch Type { echo "callback" }
try { echo [1]->sortBy(fn(x): Age { return give() }) } catch Type { echo "sortBy" }
let h = fn(): Age => give()
try { echo h() } catch Type { echo "let" }
let g = fn(): Age { try { return give() } catch => return 20 }
try { echo g() } catch Type { echo "let with try" }"#,
    )
    .both(Ok(&[
        "caller",
        "caller",
        "caller",
        "finally",
        "caller",
        "30",
        "method",
        "direct",
        "passed",
        "callback",
        "sortBy",
        "let",
        "let with try",
    ]));
    // Nobody catches it: the function's `try` does not, and the code is as before.
    Script::new("fn give(): any => 12\nfn mine(): Age { try { return give() } catch => return 20 }\necho mine()")
        .both(Err("KS_REFINEMENT"));
}

// A mistake that can be seen without running is still found while compiling.
#[test]
fn a_record_written_in_the_function_is_still_checked_while_compiling() {
    for (record, code) in [
        ("{name: 3, age: 20}", "KS_TYPE"),
        ("{name: \"ab\", age: 3}", "KS_REFINEMENT"),
        ("{name: text, age: text}", "KS_TYPE"),
        ("{name: text}", "KS_FIELD"),
        ("{name: text, age: 20, size: 1}", "KS_FIELD"),
    ] {
        let source = format!("echo own.first([\"x\"], fn(text: string): Guest => {record}).name");
        let failure = Script::new(&source).cli("check", &[], 1);
        assert_eq!(failure["code"], code, "{record}: {failure}");
    }
}

// Such a record is built field by field, as a direct `return` of it is: the
// type of the field gives its value a meaning. A wrong field stays fatal there.
#[test]
fn a_record_may_need_the_types_of_its_fields() {
    let types = r#"enum Size { small, big }
struct Account { name: string, code: private set string, used: private int = 0 }
struct Login { name: string, pin: hidden string }
struct Cup { size: Size }
struct Tray { cups: list<Cup>, cup: Cup }
struct Step { name: string, run: fn(int): int }
fn call<T>(read: fn(string): T): T => read("x")
let pin: hidden string = "1234"
"#;
    Script::with(
        &[],
        &format!(
            r#"{types}echo call(fn(text): Account => {{name: text, code: "c{{text}}"}}).code
echo call(fn(text): Account? {{
    try {{ return {{name: text, code: text}} }} finally {{ echo "after" }}
}})?.name
let login = call(fn(text): Login => {{name: text, pin: pin}})
echo login
echo login.pin->reveal()
echo call(fn(text): Cup => {{size: small}}).size
echo call(fn(text): Tray => {{cups: [], cup: {{size: big}}}}).cup.size
echo call(fn(text): Step => {{name: text, run: fn(n) => n + 1}}).run(3)"#
        ),
    )
    .both(Ok(&[
        "cx",
        "after",
        "x",
        "{name: x, pin: <hidden>}",
        "1234",
        "small",
        "big",
        "4",
    ]));
}
