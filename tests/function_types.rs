// Plan step 03: `fn(T, U): R` function types.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?} {out:?}");
    let mut doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    if status == 0 {
        doc["result"].take()
    } else {
        doc["diagnostics"][0].take()
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-function-types-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str, source: &str) -> &Self {
        fs::write(self.0.join(name), source).unwrap();
        self
    }
    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let path = self.0.join("main.kscript");
        cli(&[&[action, path.to_str().unwrap()], args].concat(), status)
    }
    fn native(&self) -> Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }
}

fn output(script: &Script, expected: &str) {
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    let native = script.native();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), expected);
}

// The first `marked` in the source is where the diagnostic starts.
fn rejected(script: &Script, source: &str, action: &str, code: &str, marked: &str) {
    let error = script.invoke(action, &[], 3);
    assert_eq!(error["code"], code, "{source}\n{error}");
    let start = error["start"].as_u64().unwrap() as usize;
    assert_eq!(start, source.find(marked).unwrap(), "{source}\n{error}");
}

fn check_fails(source: &str, code: &str, marked: &str) {
    rejected(&Script::new(source), source, "check", code, marked);
}

// Passes `check`, then fails on both backends.
fn run_fails(source: &str, marked: &str) {
    let script = Script::new(source);
    script.invoke("check", &[], 0);
    rejected(&script, source, "run", "KS_TYPE", marked);
    let native = script.native();
    assert!(!native.status.success(), "{native:?}");
    assert!(
        String::from_utf8_lossy(&native.stderr).starts_with("KS_TYPE"),
        "{native:?}"
    );
}

#[test]
fn the_example_runs_on_both_backends() {
    let script = Script::new(include_str!("../examples/function-types.kscript"));
    output(&script, "true\nfalse\nfake 25\n42");
}

#[test]
fn typed_slots_accept_every_function_form() {
    let script = Script::new(
        r#"
interface Issue { closed: bool }
fn select(i: Issue, keep: fn(Issue): bool): bool => keep(i)
fn open(i: Issue): bool => not i.closed
let issue = Issue(closed: false)
let held = open
let dynamic: any = open
let n = 1
echo select(issue, fn(i: Issue) => not i.closed)
echo select(issue, fn(i) => i.closed)
echo select(issue, .closed)
echo select(issue, open)
echo select(issue, held)
echo select(issue, dynamic)
var add: fn(int): int = fn(x) => x + n
add = fn(x) => x + 2
echo add(1)
echo [1, 2]->map(add)
fn apply(f: fn(fn(int): int): int, g: fn(int): int): int => f(g)
echo apply(fn(g) => g(5), add)
fn maybe(f?: fn(): int?): int {
    if f == null { return 0 }
    return f() ?? 9
}
echo maybe()
echo maybe(fn() => null)
"#,
    );
    output(
        &script,
        "true\nfalse\nfalse\ntrue\ntrue\ntrue\n3\n[3, 4]\n7\n0\n9",
    );
}

#[test]
fn a_provider_with_the_wrong_signature_fails_at_the_value() {
    let pay = "interface P { charge: fn(int): string }\n";
    for (tail, marked) in [
        ("let p = P(charge: fn(amount: int) => amount)", "amount)"),
        (
            "let p = P(charge: fn(amount: string) => amount)",
            "fn(amount",
        ),
        ("let p = P(charge: fn() => 'x')", "fn()"),
        ("fn bad(a: int): int => a\nlet p = P(charge: bad)", "bad)"),
        ("let p: P = {charge: fn(a: int, b: int) => 'x'}", "fn(a"),
        ("let p = P(charge: 5)", "5)"),
    ] {
        check_fails(&format!("{pay}{tail}\n"), "KS_TYPE", marked);
    }
    let returned = "fn make(): fn(int): int => fn(s: string) => 1\n";
    check_fails(returned, "KS_TYPE", "fn(s");
    let passed = "fn a(f: fn(string)) => 1\nfn b(g: fn(int)) => a(g)\n";
    check_fails(passed, "KS_TYPE", "g)\n");
}

#[test]
fn calls_through_a_typed_slot_are_checked() {
    let head = "fn t(f: fn(int): string) => ";
    check_fails(&format!("{head}f('a')\n"), "KS_TYPE", "'a'");
    check_fails(&format!("{head}f(1, 2)\n"), "KS_ARGUMENT", "f(1");
    let typed = "fn t(f: fn(int): string): int => f(1)\n";
    check_fails(typed, "KS_TYPE", "f(1)");
    let nullable = "fn t(f: fn(int): string?): int => f(1)->length()\n";
    check_fails(nullable, "KS_NULLABLE", "f(1)");
}

#[test]
fn dynamic_values_are_checked_on_entry_and_at_each_call() {
    let t = "fn t(f: fn(int): string): string => f(1)\n";
    // Parameters on entry, at the value.
    run_fails(
        &format!("{t}let h: function = fn(a: string) => a\necho t(h)\n"),
        "h)\n",
    );
    run_fails(&format!("{t}let v: any = 5\necho t(v)\n"), "v)\n");
    // The result at the call.
    run_fails(
        &format!("{t}let h: function = fn(a: int) => a\necho t(h)\n"),
        "f(1)",
    );
    run_fails(
        "interface P { charge: fn(int): string }\n\
         let raw: any = {charge: fn(a: int) => a}\n\
         let p: P = raw\necho p.charge(1)\n",
        "p.charge(1)",
    );
    run_fails(
        "fn t(f: fn(int): int) => [1]->map(f)\n\
         let h: function = fn(a: string) => 1\necho t(h)\n",
        "h)\n",
    );
}

#[test]
fn a_signature_never_creates_a_sealed_value() {
    let lib = "export sealed type Secret with [string] {}\n\
               export fn mint(): Secret => 'k'\n\
               export fn take(f: fn(): Secret): Secret => f()\n";
    let main = |tail: &str| format!("import './lib.kscript' as lib\n{tail}\n");
    let with_lib = |source: &str| {
        let script = Script::new(source);
        script.file("lib.kscript", lib);
        script
    };
    output(&with_lib(&main("echo lib.take(lib.mint)")), "k");
    let forged = main("echo lib.take(fn() => 'forged')");
    rejected(
        &with_lib(&forged),
        &forged,
        "check",
        "KS_SEALED",
        "'forged'",
    );
    let dynamic = main("let h: any = fn() => 'forged'\necho lib.take(h)");
    rejected(&with_lib(&dynamic), &dynamic, "run", "KS_TYPE", "h)\n");
}

#[test]
fn unsupported_spellings_are_refused() {
    check_fails("fn t<T>(g: fn(T): int) => 1\n", "KS_SYNTAX", "=> 1");
    check_fails("fn t(g: list<fn(int): int>) => 1\n", "KS_SYNTAX", "fn(");
    check_fails("fn t(g: fn(Nope): int) => 1\n", "KS_TYPE", "g:");
}

#[test]
fn completion_knows_the_callback_types() {
    let head = "interface Issue { closed: bool }\n\
                interface P { make: fn(int): Issue }\n\
                fn select(i: Issue, keep: fn(Issue): bool): bool => keep(i)\n";
    for tail in [
        "echo select(Issue(closed: true), fn(i) => i.▏)",
        "let k: fn(Issue): bool = fn(i) => i.▏",
        "fn f(pick: fn(int): Issue) {\n    let got = pick(1)\n    echo got.▏\n}",
        "fn f(p: P) {\n    let got = p.make(1)\n    echo got.▏\n}",
    ] {
        let marked = format!("{head}{tail}");
        let (before, after) = marked.split_once('▏').unwrap();
        let script = Script::new(&format!("{before}{after}"));
        let items = script.invoke("complete", &[&before.len().to_string()], 0)["items"].take();
        assert_eq!(items, json!(["closed"]), "{tail}");
    }
}

#[test]
fn a_hidden_type_keeps_one_mark_in_a_signature() {
    let script = Script::new(
        "type S with [string] { hidden: true }\n\
         fn t(f: fn(hidden S): hidden S): string => 'ok'\n\
         echo t(fn(s) => s)\n",
    );
    output(&script, "ok");
}

// Interning is keyed, so thousands of distinct signatures stay quick to check.
#[test]
fn many_distinct_signatures_check_quickly() {
    let kinds = ["int", "string", "bool", "float"];
    let source: String = (0..4000usize)
        .map(|i| {
            let params: Vec<_> = (0..6).map(|p| kinds[(i >> (2 * p)) % 4]).collect();
            format!("fn f{i}(g: fn({})) => 1\n", params.join(", "))
        })
        .collect();
    let started = std::time::Instant::now();
    Script::new(&source).invoke("check", &[], 0);
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
}
