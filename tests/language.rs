use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);
impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ks-lang-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let s = Self(path);
        s.write("main.test.kscript", source);
        s
    }
    fn write(&self, name: &str, source: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap()
    }
    fn call(&self, action: &str, args: &[&str], code: i32) -> Value {
        invoke(&self.0.join("main.test.kscript"), action, args, code)
    }
    fn run(&self) -> Value {
        self.call("run", &[], 0)["output"].clone()
    }
    fn fails(&self, act: &str, code: &str) -> Value {
        let err = self.call(act, &[], if act == "check" { 1 } else { 3 });
        assert_eq!(err["code"], code, "{err}");
        err
    }
    fn native(&self, path: &Path, expected: &str, code: i32) {
        let dest = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let out = dest.to_str().unwrap();
        invoke(path, "build", &["--out", out], 0);
        let run = Command::new(&dest).current_dir(&self.0).output().unwrap();
        assert_eq!(run.status.code(), Some(code), "{run:?}");
        if code == 0 {
            assert_eq!(String::from_utf8(run.stdout).unwrap(), expected)
        } else {
            assert!(String::from_utf8(run.stderr).unwrap().contains(expected))
        }
        assert_eq!(
            invoke(path, "build", &["--out", out], 3)["code"],
            "KS_BUILD"
        );
    }
}
impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(path: &Path, action: &str, args: &[&str], code: i32) -> Value {
    let r = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg(action)
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(code), "{r:?}");
    let json: Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(json["schemaVersion"], 1);
    if code == 0 {
        json["result"].clone()
    } else {
        json["diagnostics"][0].clone()
    }
}
#[test]
fn typed_properties_and_offsets() {
    for eol in ["\n", "\r\n"] {
        let src = format!(
            "let address: email = \" Joan.Smith@Example.COM \"{eol}echo address.local{eol}echo address.domain"
        );
        let s = Script::new(&src);
        assert_eq!(s.run(), "Joan.Smith\nexample.com");
        let start = src.rfind("domain").unwrap();
        assert_eq!(
            s.call("complete", &[&(start + 2).to_string()], 0),
            json!({"start":start,"end":start+6,"items":["domain"]})
        );
        let comment = "// echo address.do";
        s.write("main.test.kscript", comment);
        assert_eq!(
            s.call("complete", &[&comment.len().to_string()], 0)["items"],
            json!([])
        );
    }
    for addr in [
        "email",
        "a@@b.com",
        "a..b@test.net",
        "a@b..net",
        "a@-b.org",
        "a@b.3",
        "a@b",
    ] {
        let src = format!("let x: email = \"{addr}\"\necho x.local");
        let e = Script::new(&src).fails("check", "KS_EMAIL");
        assert_eq!(e["start"], 15);
        assert_eq!(e["end"], 17 + addr.len());
    }
}

#[test]
fn native_and_vm_agree() {
    for (path, want) in [
        ("examples/shop/main.kscript", "example.com owes GBP67.50"),
        (
            "examples/language.kscript",
            "joan at example.com\n5m30s\nadd report\n55",
        ),
    ] {
        let path = Path::new(path);
        assert_eq!(invoke(path, "run", &[], 0)["output"], want);
        let generated = invoke(path, "emit-rust", &[], 0);
        let code = generated["source"].as_str().unwrap();
        assert!(!code.contains("enum Op") && !code.contains("mod vm"));
        Script::new("").native(path, &format!("{want}\n"), 0);
    }
}
#[test]
fn checked_failures() {
    for (source, code) in [
        ("echo 9223372036854775807 + (2 - 1)", "KS_OVERFLOW"),
        ("echo 1 / (1 - 1)", "KS_DIV_ZERO"),
        ("echo [1][1 + 0]", "KS_INDEX"),
        ("echo GBP1.50 + USD1.50", "KS_CURRENCY"),
        ("assert(false)", "KS_ASSERT"),
        ("fn loop() => loop()\nloop()", "KS_RESOURCE_LIMIT"),
        ("let input = \"bad\"\nlet addr: email = input", "KS_EMAIL"),
    ] {
        let s = Script::new(source);
        let err = s.fails("run", code);
        assert!(
            err["start"].as_u64().unwrap() < err["end"].as_u64().unwrap(),
            "{err}"
        );
        if code == "KS_OVERFLOW" {
            s.native(&s.0.join("main.test.kscript"), code, 3);
        }
    }
}

/// Parity row 01-123.
#[test]
fn a_function_that_never_ends_is_told_of_recursion() {
    let s = Script::new("fn down(n: int): int => down(n + 1)\necho down(0)\n");
    let err = s.fails("run", "KS_RESOURCE_LIMIT");
    assert_eq!(
        err["message"],
        "Too much recursion: at most 1000 calls can be inside each other"
    );
}

#[test]
fn a_thousand_calls_can_be_inside_each_other() {
    let s = Script::new(
        "fn down(n: int): int => n == 0 ? 0 : 1 + down(n - 1)\necho down(999)\necho [1]->map(fn(x) => down(900))\n",
    );
    assert_eq!(s.run(), "999\n[900]");
    s.native(&s.0.join("main.test.kscript"), "999\n[900]\n", 0);
}

#[test]
fn scope_ranges_and_short_circuit() {
    let s = Script::new(
        r#"
var n = 0
for i in 5..=1 by -1 {
    if i == 4 { continue }
    if i == 2 { break }
    n += i
}
for i in 9223372036854775807..=9223372036854775807 { n += 1 }
while n < 12 { n += 1 }
if true { let n = 7; echo n }
echo n
echo false and 1 / 0 == 0
echo true or 1 / 0 == 0
let mail: email? = null
echo mail?.domain ?? "anonymous"
"#,
    );
    assert_eq!(s.run(), "7\n12\nfalse\ntrue\nanonymous");
    s.native(
        &s.0.join("main.test.kscript"),
        "7\n12\nfalse\ntrue\nanonymous\n",
        0,
    );
    Script::new("let n = 0\nn += 1").fails("check", "KS_IMMUTABLE");
    Script::new("echo unknown").fails("check", "KS_NAME");
    Script::new("if true { let x = 2 }\necho x").fails("check", "KS_NAME");
}

#[test]
fn choice_groups_and_flags() {
    let decl = r#"fn file(add|remove: string, notify: bool = true): string {
    return notify ? "send" : "silent"
}
"#;
    let script = |tail: &str| Script::new(&format!("{decl}{tail}"));
    assert_eq!(script("echo file(add: \"x\", not notify)").run(), "silent");
    assert_eq!(script("echo file(remove: \"x\")").run(), "send");
    script("file()").fails("check", "KS_MISSING");
    script("file(add: \"x\", remove: \"y\")").fails("check", "KS_GROUP_CONFLICT");
    script("file(add: \"x\", notify, not notify)").fails("check", "KS_DUPLICATE");
    let tail = "echo file(add: \"x\", ";
    assert_eq!(
        script(tail).call("complete", &[&(decl.len() + tail.len()).to_string()], 0)["items"],
        json!(["notify"])
    );
    assert_eq!(
        Script::new("fn choose(a|b?: int) => a ?? b ?? 10\necho choose()").run(),
        "10"
    );
}

#[test]
fn package_boundary_and_content_lock() {
    let s = Script::new("import \"acme/math\" as math\necho math.answer()");
    s.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/math":{"path":"packages/math"}}}"#,
    );
    let manifest = "packages/math/kscript.json";
    let contents = r#"{"schemaVersion":1,"kind":"library","name":"acme/math","version":"1.0.0","exports":{".":"src/index.kscript"},"capabilities":[]}"#;
    s.write(manifest, contents);
    let lib = "packages/math/src/index.kscript";
    s.write(lib, "export fn answer() => 41\nfn hidden() => 0");
    assert_eq!(s.call("run", &["--locked"], 3)["code"], "KS_LOCK_MISSING");
    s.call("lock", &[], 0);
    assert_eq!(s.call("run", &["--locked"], 0)["output"], "41");
    let prefix = "import \"acme/math\" as math\necho math.";
    s.write("main.test.kscript", prefix);
    assert_eq!(
        s.call("complete", &[&prefix.len().to_string()], 0)["items"],
        json!(["answer()"])
    );
    s.write("main.test.kscript", &format!("{prefix}answer()"));
    s.write(lib, "export fn answer() => 42\nfn hidden() => 0");
    assert_eq!(s.call("run", &["--locked"], 3)["code"], "KS_LOCK_DRIFT");
    // An edit of an own library renews the lock of a run without it.
    assert_eq!(s.run(), "42");
    s.write("main.test.kscript", &format!("{prefix}hidden()"));
    s.fails("check", "KS_PRIVATE");
    s.write(lib, "echo 1");
    s.fails("check", "KS_MODULE_BODY");
    s.write(manifest, &contents.replace("[]", "[\"network\"]"));
    s.fails("check", "KS_MANIFEST");
}

#[test]
fn imported_signature_diagnostics_use_the_declaration_file() {
    let script = Script::new("import \"./lib.kscript\" as math\necho math.value()");
    for (declaration, code, location) in [
        (
            "export fn value(address: email = \"invalid\") => address.domain",
            "KS_EMAIL",
            "\"invalid\"",
        ),
        ("export fn value(x: bogus) => 1", "KS_TYPE", "x"),
        ("export fn value(x: int, x: int) => 1", "KS_DUPLICATE", "x"),
        ("export fn value(x: int = x) => 1", "KS_DEFAULT", "x"),
        (
            "export fn value(): bogus => 1",
            "KS_TYPE",
            "export fn value(): bogus => 1",
        ),
        (
            "export fn value() => 1\nfn value() => 2",
            "KS_DUPLICATE",
            "fn value() => 2",
        ),
    ] {
        let source = format!("{}{}", "\n".repeat(80), declaration);
        script.write("lib.kscript", &source);
        let diagnostic = script.fails("check", code);
        let start = source.rfind(location).unwrap();
        assert_eq!(
            diagnostic["file"],
            json!(script.0.join("lib.kscript").canonicalize().unwrap()),
            "{diagnostic}"
        );
        assert_eq!(diagnostic["start"], start, "{diagnostic}");
        assert_eq!(diagnostic["end"], start + location.len(), "{diagnostic}");
    }
}

#[test]
fn imported_default_instructions_use_the_call_site() {
    let main = "import \"./lib.kscript\" as math\necho math.value()";
    let script = Script::new(main);
    let source = format!(
        "{}export fn value(address: email = \"a@Example.COM\") => address.domain",
        "\n".repeat(80)
    );
    script.write("lib.kscript", &source);
    assert_eq!(script.run(), "example.com");
    let data = script.call("bytecode", &[], 0);
    let ops = data["bodies"][0]["instructions"].as_array().unwrap();
    for op in &ops[..3] {
        assert_eq!(op["start"], main.find("math.value()").unwrap(), "{op}");
        assert_eq!(op["end"], main.len(), "{op}");
    }
}

#[test]
fn imported_completion_skips_malformed_signatures_without_a_lock() {
    let prefix = "import \"./lib.kscript\" as math\necho math.";
    let script = Script::new(prefix);
    let items = || script.call("complete", &[&prefix.len().to_string()], 0)["items"].clone();
    script.write("lib.kscript", "export fn value() => 1");
    assert_eq!(items(), json!(["value()"]));
    script.write("lib.kscript", "export fn value(x: bogus) => x");
    assert_eq!(items(), json!([]));
    assert!(!script.0.join("kscript.lock").exists());
}

#[test]
fn imported_completion_checks_the_whole_graph_at_a_midword_caret() {
    let main = "import \"./lib.kscript\" as math\necho math.value(count: 1)\nimport \"./other.kscript\" as other";
    let script = Script::new(main);
    script.write("lib.kscript", "export fn value(count: int) => count");
    script.write("other.kscript", "export fn other() => 0");
    script.call("lock", &[], 0);
    for word in ["value", "count"] {
        let start = main.find(word).unwrap();
        let at = (start + 2).to_string();
        assert_eq!(
            script.call("complete", &[&at], 0),
            json!({"items":[word],"start":start,"end":start+word.len()})
        );
    }
}

#[test]
fn imported_completion_follows_app_edits_and_keeps_local_symbols() {
    let prefix = "import \"./lib.kscript\" as math\nfn local(limit: int) => limit\n";
    let script = Script::new(&format!("{prefix}echo math.value(1)"));
    let original = "export fn value(count: int) => count\nfn hidden() => 0";
    script.write("lib.kscript", original);
    script.call("lock", &[], 0);
    let lockfile = script.0.join("kscript.lock");
    let before = fs::read(&lockfile).unwrap();
    let complete = |tail: &str| {
        let text = format!("{prefix}{tail}");
        script.write("main.test.kscript", &text);
        script.call("complete", &[&text.len().to_string()], 0)["items"].clone()
    };
    assert_eq!(complete("echo math."), json!(["value()"]));
    assert_eq!(complete("echo math.value("), json!(["count: "]));
    script.write(
        "lib.kscript",
        "export fn value(total: int) => total\nexport fn added() => 0",
    );
    // The application's own module is live: its edit needs no lock refresh.
    assert_eq!(complete("echo math."), json!(["value()", "added()"]));
    assert_eq!(complete("echo math.value("), json!(["total: "]));
    assert_eq!(complete("echo local("), json!(["limit: "]));
    script.write("lib.kscript", "export fn broken(");
    assert_eq!(complete("echo local("), json!(["limit: "]));
    script.write("lib.kscript", original);
    assert_eq!(complete("echo math."), json!(["value()"]));
    assert_eq!(fs::read(lockfile).unwrap(), before);
}

#[test]
fn group_cardinality_uses_values_for_dynamic_arguments() {
    let s = Script::new(
        r#"fn pick(add|remove: string) => add ?? remove
let a: string? = null
let b: string? = "old"
echo pick(add: a, remove: b)"#,
    );
    assert_eq!(s.run(), "old");
    s.write(
        "main.test.kscript",
        r#"fn pick(add|remove: string) => add ?? remove
let a: string? = "new"
let b: string? = "old"
echo pick(add: a, remove: b)"#,
    );
    s.fails("run", "KS_GROUP_CONFLICT");
}

#[test]
fn typed_list_and_union_parameters() {
    let s = Script::new(
        r#"fn total(items: list<int>): int => items->sum()
fn show(value: int|string) => value->toString()
echo total([1, 2, 3])
echo show("four")
echo show(5)"#,
    );
    assert_eq!(s.run(), "6\nfour\n5");
    s.write(
        "main.test.kscript",
        r#"fn total(items: list<int>): int => items->sum()
echo total([1, "wrong"])"#,
    );
    s.fails("check", "KS_TYPE");
}

#[test]
fn limits_and_type_errors() {
    for (program, code) in [
        ("echo [1] + 2", "KS_OPERATOR"),
        ("echo 1 and true", "KS_TYPE"),
        ("echo not 1", "KS_TYPE"),
        ("fn f(a: int) => a\necho f(false)", "KS_TYPE"),
        (
            "let address: email? = null\necho address.domain",
            "KS_NULLABLE",
        ),
    ] {
        Script::new(program).fails("check", code);
    }
}

#[test]
fn inspect_real_instructions() {
    let s = Script::new("echo 2 + 3");
    let data = s.call("bytecode", &[], 0);
    let ops = data["bodies"][0]["instructions"].as_array().unwrap();
    let names: Vec<_> = ops.iter().map(|op| op["op"].as_str().unwrap()).collect();
    assert_eq!(names, ["Int(2)", "Int(3)", "AddInt", "Echo", "Halt"]);
    assert_eq!(ops[2]["start"], 5);
    assert_eq!(ops[2]["end"], 10);
}
#[test]
fn scaffold_new_library() {
    let s = Script::new("import \"acme/math\" as math\necho math.double(21)");
    let create = || {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(["make", "lib", "acme/math", "math"])
            .current_dir(&s.0)
            .output()
            .unwrap()
    };
    assert!(create().status.success());
    assert!(!create().status.success());
    s.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/math":{"path":"math"}}}"#,
    );
    s.call("lock", &[], 0);
    assert_eq!(s.run(), "42");
}

#[test]
fn flags_cannot_override_a_local_decision() {
    let decl = "fn authorize(permitted: bool) => permitted\nlet permitted = false\n";
    let script = |tail: &str| Script::new(&format!("{decl}{tail}"));
    assert_eq!(script("echo authorize(permitted)").run(), "false");
    assert_eq!(script("echo authorize(not permitted)").run(), "true");
    assert_eq!(
        script("echo authorize(permitted: permitted)").run(),
        "false"
    );
    let call = "fn publish(id: int, permitted: bool) => permitted\nlet permitted = false\n";
    Script::new(&format!("{call}echo publish(id: 1, permitted)")).fails("check", "KS_ARGUMENT");
    assert_eq!(
        Script::new(&format!("{call}echo publish(id: 1, permitted: permitted)")).run(),
        "false"
    );
    assert_eq!(
        Script::new("fn authorize(permitted: bool) => permitted\necho authorize(permitted)").run(),
        "true"
    );
}

#[test]
fn parenthesised_member_errors_point_at_the_name() {
    for (source, code, name) in [
        ("let s = \"a\"\necho (s.é)", "KS_FIELD", "é"),
        ("let s = \"a\"\necho ( s.size )", "KS_FIELD", "size"),
        ("enum Color { red }\necho (Color.blue)", "KS_ENUM", "blue"),
    ] {
        let err = Script::new(source).fails("check", code);
        let start = source.find(name).unwrap();
        assert_eq!(err["start"], start, "{err}");
        assert_eq!(err["end"], start + name.len(), "{err}");
    }
}

#[test]
fn literal_tabs_and_the_minimum_integer_are_values() {
    assert_eq!(Script::new("echo \"a\tb{1}\tc\"").run(), "a\tb1\tc");
    Script::new("echo \"a\\\tb\"").fails("check", "KS_SYNTAX");
    let min = "-9223372036854775808";
    assert_eq!(Script::new(&format!("echo {min}")).run(), min);
    assert_eq!(
        Script::new(&format!("let low: int = {min}\necho low + 1")).run(),
        "-9223372036854775807"
    );
    // A postfix call still binds to the unsigned magnitude. A power and a
    // bracket on the next line do not.
    Script::new(&format!("echo {min}->abs()")).fails("check", "KS_SYNTAX");
    assert_eq!(Script::new(&format!("echo {min} ** 1")).run(), min);
    assert_eq!(
        Script::new(&format!("let low = {min}\n(1 + 2)->toString()\necho low")).run(),
        min
    );
    Script::new("echo 9223372036854775808").fails("check", "KS_SYNTAX");
}

#[test]
fn a_binding_cannot_take_the_spelling_of_a_money_literal() {
    // An expression reads USD5 as money, so the binding could never be used.
    for source in [
        "let USD5 = 2\necho USD5",
        "var GBP1 = 3\necho 1",
        "fn f(USD1: int): int => 1\necho f(7)",
        "for EUR1 in 0..2 => echo 1",
        "fn JPY1(): int => 1\necho 1",
        "const CHF8 = 1\necho 1",
        "enum USD5 { a }\necho 1",
        "import './lib.kscript' as USD5\necho 1",
    ] {
        let s = Script::new(source);
        s.write("lib.kscript", "export const one = 1");
        s.fails("check", "KS_DUPLICATE");
    }
    assert_eq!(
        Script::new("echo USD5\nlet usd5 = 2\necho usd5").run(),
        "USD5.00\n2"
    );
    assert_eq!(Script::new("let m = {USD5: 1}\necho m.USD5").run(), "1");
    // A class field is read through its owner, like a map key.
    assert_eq!(
        Script::new("interface P { USD1: int }\nlet p = P(USD1: 2)\necho p.USD1").run(),
        "2"
    );
}

// The selection pipeline from the language chapter, function values and
// shorthand callbacks run the same on the interpreter and standalone output.
#[test]
fn list_callbacks_accept_function_values_and_shorthand() {
    let source = r#"
let users = [
    {name: "Ann", active: true, createdAt: 3},
    {name: "Bob", active: false, createdAt: 1},
    {name: "Cy", active: true, createdAt: 2},
]
let names = users
    ->filter(.active)
    ->sortBy(.createdAt, descending)
    ->map(.name)
echo names
echo users->sortBy(.createdAt)->map(.name)
echo users->sortBy(.name, not descending)->map(.name)
let top = 10
echo [1, 2, 3]->map(fn(x) => x * 2 + top)
fn double(x: int): int => x * 2
let twice = double
echo twice(4)
echo [1, 2]->map(double)
let short = fn(s: string) => s->trim()
echo ["a ", " b"]->map(short)
echo [" c"]->map(->trim()->upper())
let evens: list<int> = [1, 2, 3, 4]->filter(fn(n: int) => n % 2 == 0)
echo evens
echo []->map(.x)
"#;
    let expected = "[Ann, Cy]\n[Bob, Cy, Ann]\n[Ann, Bob, Cy]\n[12, 14, 16]\n8\n[2, 4]\n[a, b]\n[C]\n[2, 4]\n[]";
    let s = Script::new(source);
    assert_eq!(s.run(), expected);
    s.native(&s.0.join("main.test.kscript"), &format!("{expected}\n"), 0);
    for (source, code) in [
        ("echo [1]->map(5)", "KS_ARGUMENT"),
        ("echo [1]->map(fn(a, b) => a)", "KS_ARGUMENT"),
        (
            "fn pair(a: int, b: int): int => a\necho [1]->map(pair)",
            "KS_ARGUMENT",
        ),
        ("echo [1]->filter(fn(x): int => 1)", "KS_TYPE"),
        ("echo [1]->map(f: fn(x) => x)", "KS_LABEL"),
        ("echo [1]->sortBy(.a, upward)", "KS_NAME"),
        ("echo [1]->map()", "KS_METHOD"),
        ("echo {a: 1}->map(.a)", "KS_METHOD"),
    ] {
        Script::new(source).fails("check", code);
    }
    // Completion offers the callback methods and the sort option.
    for (source, items) in [
        ("let xs = [1]\necho xs->so", json!(["sortBy()"])),
        (
            "let xs = [1]\necho xs->sortBy(fn(x) => x, de",
            json!(["descending"]),
        ),
    ] {
        let s = Script::new(source);
        let at = source.len().to_string();
        assert_eq!(s.call("complete", &[&at], 0)["items"], items, "{source}");
    }
    // Keys must be comparable with each other. An untyped predicate is
    // checked when it returns.
    Script::new("echo [1, \"a\"]->sortBy(fn(x) => x)").fails("run", "KS_TYPE");
    Script::new("echo [1]->filter(fn(x) => 1)").fails("run", "KS_TYPE");
}

#[test]
fn function_values_work_wherever_an_expression_is_allowed() {
    let source = r#"
fn double(x: int): int => x * 2
fn twice(f: function, x: int): int => f(f(x))
fn adder(n: int): function {
    return fn(x: int) => x + n
}
let top = 10
let short = fn(s: string) => s->trim()
let fs = [double, fn(x) => x + top, adder(5), short]
echo fs->map(fn(f) => f->type())
echo fs[0](1)
echo fs[2](1)
var g = fn(x) => x * 3
echo g(2)
g = double
echo g(2)
echo twice(double, 3)
echo twice(fn(x) => x + 1, 3)
echo adder(2)(40)
let table = {up: fn(s: string) => s->upper(), trim: short}
echo table.up("hi")
echo table.trim("  x ")
echo [1, 2, 3]->map(adder(100))
let big = fn(x) => x > 1
var keep = big
echo [1, 2, 3]->filter(keep)->count(big)
echo [3, 1, 2]->sortBy(g, descending)
echo fn(x) => x
echo "${double}"
var n = 1
let late = fn() => n
var early = fn() => n
n = 2
echo early()
echo late()
echo [short == short, double == double, adder(1) == adder(1), adder(1) == adder(2)]
"#;
    let expected = "[function, function, function, function]\n2\n6\n6\n4\n12\n5\n42\nHI\nx\n[101, 102, 103]\n2\n[3, 2, 1]\n<function>\n<function>\n1\n2\n[true, true, true, false]";
    let s = Script::new(source);
    assert_eq!(s.run(), expected);
    s.native(&s.0.join("main.test.kscript"), &format!("{expected}\n"), 0);
    for (source, code) in [
        ("let n = 3\necho n(1)", "KS_CALL"),
        ("var g = fn(x) => x\necho g(x: 1)", "KS_LABEL"),
        (
            "fn opt(x: int, y: int = 2): int => x + y\nvar g = opt",
            "KS_SIGNATURE",
        ),
        ("var n = 1\nvar g = fn() => n = 2", "KS_SYNTAX"),
        (
            "var n = 1\nvar g = fn() {\n    n = 2\n    return n\n}",
            "KS_IMMUTABLE",
        ),
        ("let g: int = fn(x) => x", "KS_TYPE"),
    ] {
        Script::new(source).fails("check", code);
    }
    // A library export is a value, and a library can call the caller's function.
    let s = Script::new(
        "import \"./lib.kscript\" as lib\nlet fs = [lib.inc]\necho fs[0](1)\necho lib.apply(fn(x) => x * 10, 2)\necho lib.apply(lib.inc, 2)",
    );
    s.write(
        "lib.kscript",
        "export fn inc(x: int): int => x + 1\nexport fn apply(f: function, x: int) => f(x)\nfn hidden() => 0",
    );
    assert_eq!(s.run(), "2\n20\n3");
    s.native(&s.0.join("main.test.kscript"), "2\n20\n3\n", 0);
    s.write(
        "main.test.kscript",
        "import \"./lib.kscript\" as lib\nvar h = lib.hidden",
    );
    s.fails("check", "KS_PRIVATE");
    // The callee checks the argument count and types at run time. The first
    // cases also build natively; each native build is slow on Windows CI.
    for (i, (source, code)) in [
        ("var g = fn(x: int) => x\necho g(1, 2)", "KS_ARGUMENT"),
        ("var g = fn(x: int) => x\necho g(\"a\")", "KS_TYPE"),
        ("let xs: any = [1]\necho xs[0](1)", "KS_TYPE"),
        (
            "fn loop(f: function): int => f(f)\necho loop(loop)",
            "KS_RESOURCE_LIMIT",
        ),
        (
            "let f = fn(x) => x\necho [f, f]->sortBy(fn(x) => x)",
            "KS_TYPE",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let s = Script::new(source);
        assert_eq!(s.fails("run", code)["code"], code, "{source}");
        if i < 2 {
            s.native(&s.0.join("main.test.kscript"), code, 3);
        }
    }
}

#[test]
fn copying_what_a_function_keeps_counts_as_steps() {
    let source = "let big = (0..10000)->map(fn(i) => i)\nfor i in 0..6000 {\n    let g: any = fn() => big\n}";
    let error = Script::new(source).call("run", &["--steps", "50000000"], 3);
    assert_eq!(error["code"], "KS_STEP_LIMIT");
}

#[test]
fn if_is_an_expression_and_else_if_chains_stay_flat() {
    let source = r#"
let n = 7
let size = if n > 5 { "big" } else { "small" }
echo size
echo if n < 0 { -1 } else if n == 0 { 0 } else { 1 }
fn sign(x: int): int {
    if x < 0 {
        return -1
    } else if x == 0 {
        return 0
    } else {
        return 1
    }
}
echo sign(-4)
echo n > 5 ? "ternary" : "kept"
"#;
    assert_eq!(Script::new(source).run(), "big\n1\n-1\nternary");
    let err = Script::new("let x = if true { 1 }\necho x").fails("check", "KS_SYNTAX");
    assert_eq!(err["expected"], "else");
    // Each branch is a sibling, so a long chain never nests.
    let mut chain = String::from("let n = 199\nif n == 0 { echo 0 }");
    for i in 1..200 {
        chain.push_str(&format!(" else if n == {i} {{ echo {i} }}"));
    }
    chain.push_str(" else { echo -1 }");
    assert_eq!(Script::new(&chain).run(), "199");
}

#[test]
fn logical_operators_are_words() {
    assert_eq!(
        Script::new("echo true and not false or false").run(),
        "true"
    );
    for (source, symbol, word) in [
        ("echo true && false", "&&", "and"),
        ("echo true || false", "||", "or"),
        ("echo !true", "!", "not"),
    ] {
        let err = Script::new(source).fails("check", "KS_SYNTAX");
        let start = source.find(symbol).unwrap();
        assert_eq!(err["start"], start);
        assert_eq!(err["end"], start + symbol.len());
        assert_eq!(err["replacement"], word);
    }
    // Comparison operators keep their symbols.
    assert_eq!(Script::new("echo 1 != 2").run(), "true");
}

#[test]
fn string_escapes_include_braces_and_unicode_scalars() {
    assert_eq!(
        Script::new(r#"echo "a \{ b \} \u{e9}\u{1F600}A😀 {1 + 1}""#).run(),
        "a { b } é😀A😀 2"
    );
    for bad in [
        r#"echo "\x41""#,
        r#"echo "\u{}""#,
        r#"echo "\u{110000}""#,
        r#"echo "\u{1234567}""#,
        r#"echo "\ud83d""#,
    ] {
        let err = Script::new(bad).fails("check", "KS_SYNTAX");
        assert_eq!(err["start"], 5, "{bad}");
    }
    // An unclosed interpolation points at the brace that opened it.
    for source in [r#"echo "a {{ b""#, r#"echo "a { b""#] {
        let err = Script::new(source).fails("check", "KS_SYNTAX");
        assert_eq!(err["start"], source.find('{').unwrap(), "{source}");
    }
}

#[test]
fn for_iterates_lists_map_keys_text_and_entries() {
    let source = r#"
for c in "aé" { echo c }
for k in {b: 1, a: 2} { echo k }
for k, v in {b: 1, a: 2} { echo "{k}={v}" }
let data: any = {z: 0}
for k in data { echo k }
for x in [3, 4] { echo x }
for i in 3..0 { echo "never" }
for i in 3..=0 { echo "never" }
for i in 3..0 by -1 { echo i }
for i in 0..=6 by 3 { echo i }
var from = 2
for i in from..0 { echo "never" }
echo (3..0).length
"#;
    let expected = "a\né\nb\na\nb=1\na=2\nz\n3\n4\n3\n2\n1\n0\n3\n6\n0";
    let s = Script::new(source);
    assert_eq!(s.run(), expected);
    s.native(&s.0.join("main.test.kscript"), &format!("{expected}\n"), 0);
    for (source, code) in [
        ("for c in 5 { echo c }", "KS_TYPE"),
        ("for k, v in [1] { echo k }", "KS_TYPE"),
        ("for k, v in 0..2 { echo k }", "KS_TYPE"),
        ("for i in 0..3 by 0 { echo i }", "KS_ARGUMENT"),
        // A step from a variable was refused here until 1 January 2027 (ruling
        // on A-31): see `set_values::a_range_step_of_the_run_..`.
        ("for i in [1] by 1 { echo i }", "KS_ARGUMENT"),
    ] {
        Script::new(source).fails("check", code);
    }
    let dynamic: &str = "let value: any = 5\nfor x in value { echo x }";
    Script::new(dynamic).fails("run", "KS_TYPE");
}

#[test]
fn diagnostics_name_the_missing_arm_and_the_condition_type() {
    let source = "let x = 1\necho match x { 1 => \"a\" }";
    let err = Script::new(source).fails("check", "KS_SYNTAX");
    assert_eq!(err["expected"], "any");
    assert_eq!(err["start"], source.rfind('}').unwrap());
    for source in ["if 1 => echo 2", "while \"x\" { break }", "echo not 3"] {
        let err = Script::new(source).fails("check", "KS_TYPE");
        assert_eq!(err["expected"], "bool", "{source}");
        assert!(err["actual"].is_string(), "{source}");
    }
}

#[test]
fn function_arrows_stay_on_the_header_line() {
    for (source, token) in [
        ("fn f(x: int): int\n=> x", "=>"),
        ("fn f(x: int): int =>\nx", "x"),
    ] {
        let err = Script::new(source).fails("check", "KS_SYNTAX");
        assert_eq!(err["start"], source.rfind(token).unwrap(), "{source}");
    }
    assert_eq!(Script::new("fn f(x: int): int => x\necho f(2)").run(), "2");
}

#[test]
fn declared_functions_read_constants_and_nest() {
    let source = r#"
const limit = 5
const label: string = "cap"
fn cap(n: int): int => n > limit ? limit : n
fn describe(n: int): string {
    fn plus(m: int): int => m + 1
    let base = "{label} "
    fn tag(v: int): string => base + v->toString()
    return tag(plus(cap(n)))
}
echo describe(9)
echo limit
"#;
    let s = Script::new(source);
    assert_eq!(s.run(), "cap 6\n5");
    s.native(&s.0.join("main.test.kscript"), "cap 6\n5\n", 0);
    for (source, code) in [
        // Only values that are written out are shared. Others stay local.
        (
            "const xs = [1 + 2]\nfn f(): int => xs.length\necho f()",
            "KS_NAME",
        ),
        ("let n = 1\nfn f(): int => n\necho f()", "KS_NAME"),
        ("const n = 1\nconst n = 2", "KS_DUPLICATE"),
        ("const n = 1\nlet n = 2", "KS_DUPLICATE"),
        // A nested function can call itself, not one declared after it.
        (
            "fn f() {\n    fn g(n: int): int => h(n)\n    fn h(n: int): int => g(n)\n    echo g(1)\n}\nf()",
            "KS_CALL",
        ),
    ] {
        Script::new(source).fails("check", code);
    }
}

#[test]
fn catch_and_finally_are_reserved_words() {
    for source in ["let catch = 1", "var finally = 2", "fn f(catch: int) {}"] {
        Script::new(source).fails("check", "KS_SYNTAX");
    }
    let source = "fn f() {\n    try => return catch => echo 1\n    echo 2\n}\nf()\necho 3";
    assert_eq!(Script::new(source).run(), "3");
}

#[test]
fn only_known_currency_codes_read_as_money() {
    let source = "let MAX1 = 5\nvar UTF8 = 1\nconst ISO8601 = 2\nfor ROW1 in 0..1 => echo ROW1\nfn SHA1(): int => 3\necho MAX1 + UTF8 + ISO8601 + SHA1()";
    let s = Script::new(source);
    assert_eq!(s.run(), "0\n11");
    s.native(&s.0.join("main.test.kscript"), "0\n11\n", 0);
    let s =
        Script::new("enum SHA1 { a }\nimport './lib.kscript' as UTF8\necho SHA1.a\necho UTF8.one");
    s.write("lib.kscript", "export const one = 1");
    assert_eq!(s.run(), "a\n1");
    // A currency-shaped word with an unknown code is an ordinary name.
    Script::new("echo ABC5").fails("check", "KS_NAME");
    assert_eq!(Script::new("echo GBP5 + GBP1.50").run(), "GBP6.50");
}

#[cfg(feature = "lsp")]
fn check_warnings(source: &str) -> Vec<(String, String)> {
    let s = Script::new(source);
    let result = s.call("check", &[], 0);
    result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            assert_eq!(w["severity"], "warning", "{w}");
            let (start, end) = (w["start"].as_u64().unwrap(), w["end"].as_u64().unwrap());
            let word = &source[start as usize..end as usize];
            (w["code"].as_str().unwrap().to_owned(), word.to_owned())
        })
        .collect()
}

#[cfg(feature = "lsp")]
fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn types_in_documentation_examples_exist() {
    let types = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("describe")
        .output()
        .unwrap();
    let catalogue: Value = serde_json::from_slice(&types.stdout).unwrap();
    let known: Vec<&str> = catalogue["result"]["types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    let planned = ["url", "password", "color"];
    for name in planned {
        assert!(
            !known.contains(&name),
            "{name} is implemented; move it out of the planned table"
        );
    }
    for doc in ["docs/native-types.md", "docs/language.md", "docs/blocks.md"] {
        let text = fs::read_to_string(doc).unwrap();
        // The planned table names each unimplemented type.
        if doc.ends_with("native-types.md") {
            let table = &text[text.find("## Planned types").expect("planned table")..];
            for name in planned {
                assert!(table.contains(&format!("`{name}`")), "{name}");
            }
        }
        for block in text.split("```kscript").skip(1) {
            let code = &block[..block.find("```").unwrap()];
            for line in code.lines() {
                let line = line.trim();
                let mut annotations = vec![];
                for keyword in ["let ", "var ", "const "] {
                    if let Some(rest) = line.strip_prefix(keyword)
                        && let Some((_, ty)) = rest.split_once(':')
                        && rest
                            .split_once('=')
                            .is_none_or(|(left, _)| left.contains(':'))
                    {
                        annotations.push(ty);
                    }
                }
                if let Some(signature) = line.strip_prefix("fn ")
                    && let Some(params) = signature.split_once('(').map(|(_, p)| p)
                {
                    annotations.extend(
                        params
                            .split([',', '|', '('])
                            .filter_map(|p| p.split_once(':').map(|(_, t)| t)),
                    );
                }
                for ty in annotations {
                    let word: String = ty
                        .trim()
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
                        .collect();
                    // A qualified name such as http.Request belongs to a package.
                    // `fn` starts a function signature. `set` is written only
                    // with its item, as `set<int>`, so it is no type alone.
                    if word != "fn"
                        && word != "set"
                        && word.starts_with(|c: char| c.is_ascii_lowercase())
                        && !word.contains('.')
                    {
                        assert!(known.contains(&word.as_str()), "{doc}: {word} in {line}");
                    }
                }
            }
        }
    }
}

#[cfg(feature = "lsp")]
#[test]
fn a_lowercase_catch_word_naming_an_error_type_is_reported() {
    let source = "fn risky() { throw Custom \"x\" }\ntry { risky() } catch custom { echo custom.type }\ntry { risky() } catch Custom { echo 1 }\ntry { risky() } catch err { echo err.type }\necho risky() catch custom => 2\ntry { risky() } catch type { echo 3 }";
    assert_eq!(
        check_warnings(source),
        pairs(&[
            ("KS_CATCH", "custom"),
            ("KS_CATCH", "custom"),
            ("KS_CATCH", "type")
        ])
    );
    // A shared class handler is reported once, not once per method.
    assert_eq!(
        check_warnings(
            "fn risky(): int { throw Custom \"x\" }\ninterface Box {\n    fn a(): int => risky()\n    fn b(): int => risky()\n} catch custom => 0"
        ),
        pairs(&[("KS_CATCH", "custom")])
    );
    // A lowercase word binds every failure. A capitalised one filters.
    let s = Script::new(
        "fn risky() { throw Custom \"x\" }\ntry { risky() } catch custom { echo custom.type }\ntry { try { risky() } catch Other { echo 0 } } catch Custom { echo 1 }",
    );
    assert_eq!(s.run(), "Custom\n1");
    Script::new("throw custom \"x\"").fails("check", "KS_SYNTAX");
    assert!(
        check_warnings(
            "fn risky() { throw Custom \"x\" }\ntry { risky() } catch failure { echo 1 }"
        )
        .is_empty()
    );
}

#[test]
fn a_function_level_arrow_handler_returns_its_value() {
    let source = r#"fn risky(): int { throw Custom "x" }
fn f() => risky()
catch => 1
fn g(): int {
    return risky()
} catch Custom => 2
fn h() => risky()
catch Other => 3
catch => echo "logged"
interface Box {
    fn open(): int => risky()
} catch => 4
echo f()
echo g()
echo h() catch => 5
echo Box()->open()
try { risky() } catch { }
echo "done""#;
    let s = Script::new(source);
    let want = "1\n2\nlogged\nnull\n4\ndone";
    assert_eq!(s.run(), want);
    s.native(&s.0.join("main.test.kscript"), &format!("{want}\n"), 0);
    // The handler value must match a declared result.
    Script::new(
        "fn risky(): int { throw Custom \"x\" }\nfn f(): int => risky()\ncatch => \"text\"",
    )
    .fails("check", "KS_TYPE");
}

#[test]
fn only_throw_and_method_type_failures_are_catchable() {
    for (source, code) in [
        ("echo (1 / (1 - 1)) catch => 5", "KS_DIV_ZERO"),
        ("echo [1][5 + 0] catch => 5", "KS_INDEX"),
        (
            "echo (9223372036854775807 + (2 - 1)) catch => 5",
            "KS_OVERFLOW",
        ),
        ("echo (GBP1 + USD1) catch => 5", "KS_CURRENCY"),
        ("echo {a: 1}.b catch => 5", "KS_KEY"),
        ("echo (throw 5) catch => 5", "KS_THROW"),
    ] {
        Script::new(source).fails("run", code);
    }
    // Data causes it, so every `catch` takes it. Written amounts fail `check`.
    let two = "let a: money = \"GBP1\"\necho (a + USD1) catch => 5";
    assert_eq!(Script::new(two).run(), "5");
    Script::new("echo GBP1 - USD1").fails("check", "KS_CURRENCY");
    Script::new("echo GBP1 + \"EUR1\"").fails("check", "KS_CURRENCY");
    assert_eq!(Script::new("echo \"x\"->toInt() catch => 5").run(), "5");
    assert_eq!(
        Script::new("echo \"x\"->toInt() catch Type => err.type").run(),
        "Type"
    );
    // Every runtime code is fatal except a thrown failure. List them all.
    let doc = fs::read_to_string("docs/language.md").unwrap();
    let section = &doc[doc.find("### Fatal failures").unwrap()..];
    let section = &section[..section[4..].find("\n#").map_or(section.len(), |i| i + 4)];
    let mut sources = vec![
        "src/vm.rs",
        "src/runtime.rs",
        "src/values.rs",
        "src/domain.rs",
        "src/refinement.rs",
        "src/regex.rs",
        "src/form.rs",
        "src/version.rs",
        "src/native/scalar_text.rs",
        "src/system.rs",
        "src/process.rs",
        "src/service.rs",
        "src/host.rs",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    for entry in fs::read_dir("src/vm").unwrap() {
        sources.push(entry.unwrap().path().to_str().unwrap().to_owned());
    }
    for path in sources {
        let text = fs::read_to_string(&path).unwrap();
        for part in text.split("\"KS_").skip(1) {
            let code: String = part
                .chars()
                .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
                .collect();
            if part[code.len()..].starts_with('"') {
                assert!(
                    section.contains(&format!("`KS_{code}`")),
                    "KS_{code} from {path}"
                );
            }
        }
    }
}

#[cfg(feature = "lsp")]
#[test]
fn naming_rules_warn_and_a_lowercase_type_name_is_an_error() {
    let source = "import './lib.kscript' as my_lib\nlet first_name = 1\nfn f_snake(my_arg: int) => my_arg\nenum Colour { Red, blue }\ntype Bad_Name with [int] { min: 1 }\ninterface Person { first_name: string\nfn full_name() => this.first_name }\nfor Row in [1] => echo Row\nlet m = {user_id: 1}\necho m.user_id\nlet _ = f_snake(first_name)\necho my_lib.one\nconst MAX = 1\nenum Method { GET, HEAD, HTTP2 }";
    let s = Script::new(source);
    s.write("lib.kscript", "export const one = 1");
    // The source leaves names unused on purpose.
    s.write(
        "kscript.json",
        r#"{"schemaVersion":1,"check":{"KS_UNUSED":"off"}}"#,
    );
    let result = s.call("check", &[], 0);
    let words: Vec<_> = result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            assert_eq!(
                (&w["code"], &w["severity"]),
                (&json!("KS_NAMING"), &json!("warning"))
            );
            let (start, end) = (w["start"].as_u64().unwrap(), w["end"].as_u64().unwrap());
            &source[start as usize..end as usize]
        })
        .collect();
    assert_eq!(
        words,
        [
            "first_name",
            "f_snake",
            "my_arg",
            "Red",
            "Bad_Name",
            "full_name",
            "Row",
            "MAX"
        ]
    );
    // Warnings never stop a run.
    assert_eq!(s.run(), "1\n1\n1");
    for (source, word) in [
        ("interface user { name: string }", "user"),
        ("interface point { x: int }", "point"),
        ("enum colour { red }", "colour"),
        ("interface shape { area: int }", "shape"),
        ("type seats with [int] { min: 1 }", "seats"),
        ("export type count with [int] { min: 0 }", "count"),
    ] {
        let e = Script::new(source).fails("check", "KS_NAMING");
        let start = source.find(word).unwrap();
        assert_eq!(
            (e["start"].as_u64(), e["end"].as_u64()),
            (Some(start as u64), Some((start + word.len()) as u64))
        );
    }
    assert!(check_warnings("interface User { name: string }\nenum Mode { site, worker }\nlet user = User(name: \"a\")\necho user.name").is_empty());
}

#[test]
fn retired_record_spellings_name_the_replacement_at_the_keyword() {
    for (source, word) in [
        ("type Point { x: int }", "type"),
        ("class Point { x: int }", "class"),
        (
            "class Point { x: int\nfn double() => this.x * 2 } catch Network => 0",
            "class",
        ),
    ] {
        let e = Script::new(source).fails("check", "KS_RENAMED");
        let start = source.find(word).unwrap();
        assert_eq!(
            (e["start"].as_u64(), e["end"].as_u64()),
            (Some(start as u64), Some((start + word.len()) as u64))
        );
        assert_eq!(e["replacement"], "interface");
    }
}

#[test]
fn locals_count_live_slots_not_declarations() {
    let separate: String = (0..4097)
        .map(|i| format!("if true {{ let a{i} = {i} }}\n"))
        .collect();
    let s = Script::new(&format!("{separate}echo \"ok\""));
    // Native builds share this compiled program, so its slot count is the same.
    assert_eq!(s.run(), "ok");
    let body: String = (0..4097)
        .map(|i| format!("    if true {{ let a{i} = {i} }}\n"))
        .collect();
    assert_eq!(
        Script::new(&format!("fn f(): int {{\n{body}    return 1\n}}\necho f()")).run(),
        "1"
    );
    let live: String = (0..4097).map(|i| format!("let a{i} = {i}\n")).collect();
    Script::new(&live).fails("check", "KS_LIMIT");
    let inner: String = (0..4097).map(|i| format!("let a{i} = {i}\n")).collect();
    Script::new(&format!("if true {{\n{inner}}}")).fails("check", "KS_LIMIT");
}

/// Parity row 01-007.
#[test]
fn pretty_json_puts_one_item_on_a_line() {
    let s = Script::new(
        "struct A { name: string, tags: list<string> }\necho A(name: 'x, {', tags: [])->toJson(pretty: true)\necho [1, {}]->toJson(pretty: true)\necho [1]->toJson(pretty: false)\n",
    );
    let shown = "{\n  \"name\": \"x, {\",\n  \"tags\": []\n}\n[\n  1,\n  {}\n]\n[1]";
    assert_eq!(s.run(), shown);
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
    Script::new("echo [1]->toJson(pretty: 1)\n").fails("check", "KS_TYPE");
}

/// Parity row 02-095.
#[test]
fn a_struct_with_plus_minus_and_times_takes_the_operators() {
    let source = "struct Point {\n    x: int\n    y: int\n\n    fn plus(other: Point): Point => Point(x: this.x + other.x, y: this.y + other.y)\n    fn minus(other: Point): Point => Point(x: this.x - other.x, y: this.y - other.y)\n    fn times(by: int): Point => Point(x: this.x * by, y: this.y * by)\n}\nlet a = Point(x: 1, y: 2)\nvar b = a + a + a - Point(x: 1, y: 1)\nb += a\nb *= 2\necho b->toJson()\n";
    let s = Script::new(source);
    assert_eq!(s.run(), r#"{"x":6,"y":14}"#);
    s.native(&s.0.join("main.test.kscript"), "{\"x\":6,\"y\":14}\n", 0);
    // Without the method the operator stays refused, and it takes that type.
    Script::new("struct A { x: int }\necho A(x: 1) + A(x: 2)\n").fails("check", "KS_OPERATOR");
    Script::new("struct A {\n    x: int\n    fn plus(other: A): A => other\n}\necho A(x: 1) + 1\n")
        .fails("check", "KS_TYPE");
}

/// Parity row 01-127.
#[test]
fn a_contract_method_with_a_question_mark_may_be_left_out() {
    let source = "interface Shape {\n    fn area(): int\n    fn label?(): string\n}\nstruct Square {\n    side: int\n    fn area(): int => this.side * this.side\n}\nstruct Named {\n    fn area(): int => 1\n    fn label(): string => 'dot'\n}\nfn show(s: Shape) => echo \"{s->label() ?? 'shape'} {s->area()}\"\nshow(Square(side: 3))\nshow(Named())\n";
    let s = Script::new(source);
    assert_eq!(s.run(), "shape 9\ndot 1");
    s.native(&s.0.join("main.test.kscript"), "shape 9\ndot 1\n", 0);
    // The answer can be null, and a method without the mark is still needed.
    Script::new("interface S { fn label?(): string }\nstruct A { x: int }\nfn f(s: S): string => s->label()\necho f(A(x: 1))\n")
        .fails("check", "KS_NULLABLE");
    Script::new("interface S { fn label(): string }\nstruct A { x: int }\nfn f(s: S) => echo s->label()\nf(A(x: 1))\n")
        .fails("check", "KS_CONTRACT");
}

/// Parity row 14-131.
#[test]
fn only_a_catch_that_names_limit_takes_too_much_recursion() {
    let down = "fn down(n: int): int => down(n + 1)\n";
    let s = Script::new(&format!(
        "{down}echo down(0) catch Limit => -1\nfn twice(): int {{\n    for i in 0..3 {{ let x = down(0) catch Limit => i }}\n    return 1\n}}\necho twice()\ntry {{ echo down(0) }} catch Limit as e {{ echo \"{{e.type}} {{e.code}}\" }} finally {{ echo 'done' }}\n"
    ));
    let shown = "-1\n1\nLimit KS_RESOURCE_LIMIT\ndone";
    assert_eq!(s.run(), shown);
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
    // Not a bare catch, not one of a type, and no finally runs.
    for source in [
        format!("{down}echo down(0) catch => -1\n"),
        format!("{down}echo down(0) catch Type => -1\n"),
        format!("{down}echo down(0) catch Math => -1\n"),
        format!("{down}try {{ echo down(0) }} finally {{ echo 'no' }}\n"),
    ] {
        Script::new(&source).fails("run", "KS_RESOURCE_LIMIT");
    }
    // It does not buy more steps.
    let s = Script::new(&format!(
        "{down}while true {{ let x = down(0) catch Limit => 0 }}\n"
    ));
    let out = s.call("run", &["--steps", "1000000"], 3);
    assert_eq!(out["code"], "KS_STEP_LIMIT", "{out}");
    // A build without the host has neither flag.
    if !cfg!(feature = "host") {
        return;
    }
    let out = s.call("run", &["--deadline", "1"], 3);
    assert_eq!(out["code"], "KS_TIMEOUT", "{out}");
    // The memory of the whole run is another limit, which `Limit` never takes.
    let s = Script::new(
        "fn grow(): int {\n    var all = []\n    while true { all->push('x'->repeat(1000000)) }\n    return 0\n}\ntry { echo grow() catch Limit => -1 } finally { echo 'no' }\n",
    );
    let out = s.call("run", &["--memory", "16MB"], 3);
    assert_eq!(out["code"], "KS_MEMORY", "{out}");
}

/// Parity rows 01-055 and 01-061.
#[test]
fn a_struct_gives_its_json_schema() {
    let source = "type Age with [int] { min: 0, max: 150 }\nenum Role { admin, member }\nstruct Team { name: string }\nstruct User {\n    name: string\n    age: Age\n    role: Role\n    email?: email\n    teams: list<Team>\n}\necho User.schema->toJson()\n";
    let shown = r#"{"title":"User","type":"object","properties":{"name":{"type":"string"},"age":{"type":"integer","minimum":0,"maximum":150},"role":{"type":"string","enum":["admin","member"]},"email":{"type":"string","format":"email"},"teams":{"type":"array","items":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"],"additionalProperties":false}}},"required":["name","age","role","teams"],"additionalProperties":false}"#;
    let s = Script::new(source);
    assert_eq!(s.run(), shown);
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
}

/// The other limits of one call: a value too deep to check, and a pattern with
/// too much work.
#[test]
fn catch_limit_takes_a_check_too_deep_and_a_pattern_too_costly() {
    let chain = "struct Node { next: Node? }\nvar chain: any = null\nfor _i in 0..60 { chain = {next: chain} }\nfn deep(chain: any): string {\n    let _node: Node = chain\n    return 'checked'\n} catch Limit as e => e.message\n";
    let pattern = format!("{}b", "a?".repeat(200));
    let s = Script::new(&format!(
        "{chain}var text = 'a'\nfor _i in 0..21 {{ text = text + text }}\necho deep(chain)\nfn costs(text: string): string {{\n    return \"{{text->matches(/{pattern}/)}}\"\n}} catch Limit as e => e.message\necho costs(text)\n"
    ));
    let shown = "The value is nested too deeply to check\nThe pattern took too much work";
    assert_eq!(s.run(), shown);
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
    let bare = chain.replace(" catch Limit as e => e.message", "");
    for source in [
        format!("{bare}echo deep(chain) catch => 'bare'\n"),
        format!("{bare}echo deep(chain) catch Type => 'type'\n"),
    ] {
        Script::new(&source).fails("run", "KS_RESOURCE_LIMIT");
    }
    let s = Script::new(&format!("{chain}while true {{ let _x = deep(chain) }}\n"));
    let out = s.call("run", &["--steps", "100000"], 3);
    assert_eq!(out["code"], "KS_STEP_LIMIT", "{out}");
}

/// A limit of the whole run, or another limit with the same code, never passes
/// for a call too deep, also after one was caught.
#[test]
fn a_caught_limit_marks_no_later_failure() {
    let mut names: Vec<String> = (0..100).map(|i| format!("let a{i} = n + {i}\n")).collect();
    names.push("return wide(n + 1) + a0 + a99\n".to_owned());
    let source = format!(
        "fn down(n: int): int => down(n + 1)\nfn wide(n: int): int {{\n{}}}\nlet first = down(0) catch Limit => -1\necho first\necho wide(0) catch Limit => -2\n",
        names.concat()
    );
    let s = Script::new(&source);
    let error = s.fails("run", "KS_RESOURCE_LIMIT");
    assert_ne!(
        error["message"],
        "Too much recursion: at most 1000 calls can be inside each other"
    );
    s.native(&s.0.join("main.test.kscript"), "KS_RESOURCE_LIMIT", 3);
}

/// Parity row 02-102.
#[test]
fn a_value_of_a_written_type_needs_no_quotes_when_its_shape_is_clear() {
    let source = "let site: string = https://example.com/a?b=1&c=2#d // the site\nlet who: email = joan@example.com\nlet v: semver = 1.2.3-rc.1\nlet host: ip = 10.0.0.1\nlet net: cidr = 10.0.0.0/8\nlet day: date = 2026-12-28\nlet id: uuid? = 123e4567-e89b-12d3-a456-426614174000\nfn at(v: semver = 2.0.0): semver => v\nstruct S { v: semver }\nlet s = S(v: v)\nlet copy: semver = s.v\nlet note: string = // not a value\n    'x'\nlet sum: int = 10-2-1\necho \"{site} {who} {v} {host} {net} {day} {id} {at()} {copy} {note} {sum}\"\n";
    let shown = "https://example.com/a?b=1&c=2#d joan@example.com 1.2.3-rc.1 10.0.0.1 10.0.0.0/8 2026-12-28 123e4567-e89b-12d3-a456-426614174000 2.0.0 1.2.3-rc.1 x 7";
    let s = Script::new(source);
    assert_eq!(s.run(), shown);
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
    // Without a written type, and elsewhere, `//` starts a comment as before.
    Script::new("let site = https://example.com\n").fails("check", "KS_SYNTAX");
    assert_eq!(
        Script::new("let n: int = 6 // https://example.com\necho n // 2\n").run(),
        "6"
    );
}

/// Parity row 02-010.
#[test]
fn a_decimal_adds_and_compares_exactly() {
    let source = "let a: decimal = 0.1\nlet b: decimal = \"0.20\"\nlet c = a + b\necho \"{c} {c == 0.3} {a * 3} {1 - a} {b > a}\"\nlet d: decimal = 10\necho \"{d / 3} {(d / 3)->round(2)} {d % 3} {c->toFloat()}\"\nstruct Line { net: decimal }\nlet l = Line(net: -19.99)\nlet xs: list<decimal> = [0.1, 0.1, 0.1]\necho \"{l.net * 3} {xs->sum()} {l->toJson()} {0.1 + 0.2}\"\n";
    let shown = "0.3 true 0.3 0.9 true\n3.333333333333333333 3.33 1 0.3\n-59.97 0.3 {\"net\":\"-19.99\"} 0.3";
    let s = Script::new(source);
    assert_eq!(s.run(), shown);
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
    // A float that the program computed is not exact, so it takes no part.
    Script::new("let a: decimal = 1\nlet f = 0.5 + 1.0\necho a + f\n")
        .fails("check", "KS_OPERATOR");
    Script::new("let a: decimal = \"1,5\"\n").fails("check", "KS_DECIMAL");
    Script::new("let a: decimal = 1\nlet z: decimal = 0\necho a / z\n").fails("run", "KS_DIV_ZERO");
}

/// Structs that name each other are not written out without end.
#[test]
fn a_schema_of_structs_that_name_each_other_is_bounded() {
    let mut source = String::new();
    for i in 0..10 {
        source.push_str(&format!("struct S{i} {{\n"));
        for j in (0..10).filter(|&j| j != i) {
            source.push_str(&format!("    f{j}?: S{j}\n"));
        }
        source.push_str("}\n");
    }
    source.push_str("echo S0.schema->toJson().length < 200000\n");
    assert_eq!(Script::new(&source).run(), "true");
}

/// Parity row 02-098.
#[test]
fn an_email_or_uuid_takes_a_setting_where_it_is_used() {
    let source = "let work: email(domains: [\"example.com\", \"example.org\"]) = \"joan@Example.ORG\"\nlet id: uuid(version: 4)? = \"123e4567-e89b-42d3-a456-426614174000\"\nstruct User { mail: email(domains: [\"example.com\"]) }\nfn show(to: email(domains: [\"example.com\"])): string => to.domain\nlet u = User(mail: \"a@example.com\")\necho \"{work} {id} {u.mail.local} {show(u.mail)}\"\n";
    let shown = "joan@example.org 123e4567-e89b-42d3-a456-426614174000 a example.com";
    let s = Script::new(source);
    assert_eq!(s.run(), shown);
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
    Script::new("let a: email(domains: [\"example.com\"]) = \"a@other.com\"\n")
        .fails("check", "KS_REFINEMENT");
    Script::new("let a: uuid(version: 4) = \"123e4567-e89b-12d3-a456-426614174000\"\n")
        .fails("check", "KS_REFINEMENT");
    Script::new("fn f(t: string) {\n    let a: email(domains: [\"example.com\"]) = t\n    echo a\n}\nf('a@other.com')\n")
        .fails("run", "KS_REFINEMENT");
    Script::new("let a: uuid(domains: 4) = \"x\"\n").fails("check", "KS_SYNTAX");
}

#[test]
fn a_set_holds_each_item_once_and_two_of_the_same_items_are_equal() {
    let source = r#"var tags: set<string> = ["b", "a", "b"]
tags->add("c")
tags->add("a")
let other: set<string> = ["c", "b", "a"]
struct Post { numbers: set<int> }
let post: Post = {numbers: [3, 1, 3]}
var none: set<int> = []
none->add(2)
echo "{tags} {tags.length} {"a" in tags} {tags == other} {tags == ["a", "b", "c"]}"
echo "{tags->union(["z", "a"])} {tags->difference(["a"])} {tags->intersect(["c", "q"])}"
echo "{post.numbers} {none}"
"#;
    let shown = "[a, b, c] 3 true true true\n[a, b, c, z] [b, c] [c]\n[1, 3] [2]";
    let s = Script::new(source);
    assert_eq!(s.run(), shown);
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
    // Nothing that adds to a list changes a set.
    Script::new("var t: set<int> = []\nt->push(1)\n").fails("check", "KS_METHOD");
    Script::new("var t: set<int> = [1]\nt[0] = 2\n").fails("check", "KS_TYPE");
    Script::new("var t: set<int> = []\nt->add(\"a\")\n").fails("check", "KS_TYPE");
    Script::new("let t: set<int> = [\"a\"]\n").fails("check", "KS_TYPE");
    Script::new("let t: set<int> = []\nt->add(1)\n").fails("check", "KS_IMMUTABLE");
    // A struct is an item when its fields have an order (tests/set_values.rs).
    Script::new("struct A { x: map }\nlet t: set<A> = []\necho t\n").fails("check", "KS_TYPE");
}

#[test]
fn spawn_gives_a_value_that_only_await_reads() {
    let source = "fn double(n: int): int => n * 2\nlet a = spawn double(1)\nlet b = spawn double(2)\nlet c = spawn double(await a) + await b\necho await a + await b + await c\nlet spawn = 3\nlet await = 4\necho spawn + await\n";
    let s = Script::new(source);
    assert_eq!(s.run(), "14\n7");
    s.native(&s.0.join("main.test.kscript"), "14\n7\n", 0);
    let d = "fn d(n: int): int => n\n";
    for (rest, code) in [
        ("let a = spawn d(1)\necho a\n", "KS_PARALLEL"),
        ("let a = 1\necho await a\n", "KS_PARALLEL"),
        ("var a = spawn d(1)\n", "KS_PARALLEL"),
        ("echo spawn d(1)\n", "KS_PARALLEL"),
        (
            "var v = 1\nlet a = spawn d(v)\necho await a\n",
            "KS_PARALLEL",
        ),
        (
            "fn p(): int {\n    echo 1\n    return 1\n}\nlet a = spawn p()\necho await a\n",
            "KS_PARALLEL",
        ),
        ("let a: string = spawn d(1)\n", "KS_TYPE"),
        ("let a = spawn d(1)\nlet a = 2\n", "KS_DUPLICATE"),
    ] {
        Script::new(&format!("{d}{rest}")).fails("check", code);
    }
    // A failure of the work comes out where it is spawned.
    let s = Script::new(
        "fn f(n: int): float => 1 / n\nlet a = spawn f(0) catch Math => -1\necho await a\nlet b = spawn f(0)\necho 'not reached'\n",
    );
    s.fails("run", "KS_DIV_ZERO");
}

/// Parity row 01-028.
#[cfg(feature = "host")]
#[test]
fn wait_pauses_with_no_grant_and_the_deadline_ends_it() {
    let s = Script::new("fn nap() => wait(1ms)\nwait(20ms)\nnap()\necho 'done'\n");
    let started = std::time::Instant::now();
    assert_eq!(s.run(), "done");
    assert!(started.elapsed() >= std::time::Duration::from_millis(20));
    s.native(&s.0.join("main.test.kscript"), "done\n", 0);
    let out = Script::new("wait(1m)\n").call("run", &["--deadline", "1"], 3);
    assert_eq!(out["code"], "KS_TIMEOUT", "{out}");
    Script::new("wait(2)\n").fails("check", "KS_TYPE");
    Script::new("let a = parallel { a: wait(1ms) }\n").fails("check", "KS_PARALLEL");
    // A function of the file keeps the name.
    assert_eq!(
        Script::new("fn wait(n: int): int => n\necho wait(2)\n").run(),
        "2"
    );
}

/// Parity rows 14-111 and 15-011.
#[cfg(feature = "debug")]
#[test]
fn timings_name_each_function_with_its_calls() {
    let s = Script::new(
        "fn twice(n: int): int => n * 2\nfn both(): int => twice(1) + twice(2)\necho both()\n",
    );
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("run")
        .arg(s.0.join("main.test.kscript"))
        .arg("--timings")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("\"output\":\"6\""),
        "{out:?}"
    );
    let report = String::from_utf8_lossy(&out.stderr);
    let calls = |name: &str| {
        let line = report.lines().find(|line| line.ends_with(name));
        line.and_then(|line| line.split_whitespace().nth(2))
            .map(str::to_owned)
    };
    assert_eq!(calls("twice").as_deref(), Some("2"), "{report}");
    assert_eq!(calls("both").as_deref(), Some("1"), "{report}");
}

/// Parity rows 01-097 and 01-098.
#[cfg(feature = "host")]
#[test]
fn the_system_and_the_scripts_folder_need_no_grant() {
    let s = Script::new("fn here(): string => script.dir\necho \"{os.name} {here()}\"\n");
    let folder = s.0.canonicalize().unwrap();
    let folder = folder.to_str().unwrap().trim_start_matches(r"\\?\");
    let shown = format!("{} {folder}", std::env::consts::OS);
    assert_eq!(s.run(), shown);
    // A built program is in the folder that it was built into.
    s.native(&s.0.join("main.test.kscript"), &format!("{shown}\n"), 0);
    // A name of the file's own wins.
    assert_eq!(
        Script::new("let os = {name: 'mine'}\necho os.name\n").run(),
        "mine"
    );
    Script::new("echo os.arch\n").fails("check", "KS_NAME");
    // A package does not learn where the application is.
    let library = serde_json::json!({"schemaVersion": 1, "name": "acme/where", "kind": "library",
        "version": "1.0.0", "exports": {".": "index.kscript"}, "capabilities": [],
        "dependencies": {}});
    let p = crate::support::program::Program::new(
        "import \"acme/where\" as where\necho where.folder()\n",
    )
    .file(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/where":{"path":"where"}}}"#,
    )
    .file("where/kscript.json", &library.to_string())
    .file(
        "where/index.kscript",
        "export fn folder(): string => script.dir\n",
    );
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&p.0)
        .args(["check", "main.kscript", "--json"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("KS_GRANT"),
        "{out:?}"
    );
}

/// Parity row 01-097.
#[cfg(feature = "host")]
#[test]
fn the_computers_folder_and_names_need_a_grant() {
    let s = Script::new("echo os.temp != \"\" and os.machine != \"\"\necho os.user\n");
    s.fails("run", "KS_GRANT");
    let run = |program: &Path, args: &[&str]| {
        let mut command = Command::new(program);
        command
            .current_dir(&s.0)
            .env("USER", "ada")
            .env("USERNAME", "ada");
        command.args(args).output().unwrap()
    };
    let cli = Path::new(env!("CARGO_BIN_EXE_kscript"));
    let built = s.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let out = built.to_str().unwrap();
    invoke(&s.0.join("main.test.kscript"), "build", &["--out", out], 0);
    let shown = "true\nada\n";
    let given = run(cli, &["run", "main.test.kscript", "--read-computer"]);
    assert!(given.status.success(), "{given:?}");
    assert!(
        String::from_utf8_lossy(&given.stdout).contains("ada"),
        "{given:?}"
    );
    let given = run(&built, &["--read-computer"]);
    assert_eq!(String::from_utf8_lossy(&given.stdout), shown, "{given:?}");
    let refused = run(&built, &[]);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("KS_GRANT"));
    // A test file has it when the tests are given it, and so does a script
    // and a site that the test starts.
    s.write(
        "who.test.kscript",
        "fn testWho() { assert(os.user == \"ada\") }\n",
    );
    let tested = run(cli, &["test", "who.test.kscript", "--read-computer"]);
    assert!(tested.status.success(), "{tested:?}");
    let refused = run(cli, &["test", "who.test.kscript"]);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(String::from_utf8_lossy(&refused.stdout).contains("KS_GRANT"));
    // A name of the file's own wins.
    assert_eq!(
        Script::new("let os = {user: 'mine'}\necho os.user\n").run(),
        "mine"
    );
    // A package gets no such fact, whatever the run was given.
    for fact in ["temp", "user", "machine"] {
        let library = serde_json::json!({"schemaVersion": 1, "name": "acme/who", "kind": "library",
            "version": "1.0.0", "exports": {".": "index.kscript"}, "capabilities": [],
            "dependencies": {}});
        let p =
            crate::support::program::Program::new("import \"acme/who\" as who\necho who.asked()\n")
                .file(
                    "kscript.json",
                    r#"{"schemaVersion":1,"dependencies":{"acme/who":{"path":"who"}}}"#,
                )
                .file("who/kscript.json", &library.to_string())
                .file(
                    "who/index.kscript",
                    &format!("export fn asked(): string => os.{fact}\n"),
                );
        let out = Command::new(cli)
            .current_dir(&p.0)
            .args(["check", "main.kscript", "--json"])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("KS_GRANT"),
            "{out:?}"
        );
    }
}

#[test]
fn a_local_function_can_call_itself() {
    let source = "fn run(): int {\n    var base = 1\n    fn down(n: int): int => n == 0 ? base : down(n - 1)\n    fn walk(node: map): int {\n        var n = 1\n        for child in node[\"kids\"] { n += walk(child) }\n        return n\n    }\n    fn even(n: int): bool => n == 0 ? true : n == 1 ? false : even(n - 2)\n    echo down(3)\n    base = 7\n    echo down(3)\n    echo walk({kids: [{kids: []}, {kids: [{kids: []}]}]})\n    return [1, 2, 3, 4]->filter(even).length\n}\necho run()\n";
    let s = Script::new(source);
    assert_eq!(s.run(), "1\n7\n4\n2");
    s.native(&s.0.join("main.test.kscript"), "1\n7\n4\n2\n", 0);
}

#[test]
fn a_local_function_that_calls_itself_is_checked_like_any() {
    let inside = |body: &str| format!("fn run() {{\n    var total = 0\n    {body}\n}}\nrun()\n");
    for (body, code) in [
        ("fn f(n: int) => f(n)", "KS_SIGNATURE"),
        ("fn f(n: int): int => f(\"a\")\n    echo f(1)", "KS_TYPE"),
        ("fn f(n: int): int => f(n, 2)\n    echo f(1)", "KS_ARGUMENT"),
        // It may change `total` (tests/local_writes.rs), and is then no value.
        (
            "fn f(n: int): int {\n        total += n\n        return f(n - 1)\n    }\n    let held: list<function> = [f]",
            "KS_IMMUTABLE",
        ),
    ] {
        Script::new(&inside(body)).fails("check", code);
    }
    Script::new(&inside("fn f(n: int): int => f(n + 1)\n    echo f(1)"))
        .fails("run", "KS_RESOURCE_LIMIT");
}

#[test]
fn a_schema_lists_no_value_of_what_is_hidden() {
    let source = r#"type Secret with [string] { hidden: true, oneOf: ["tok1"] }
type Plain with [string] { oneOf: ["shown"] }
type Under with [Secret] { oneOf: ["tok5"] }
enum Kind { tokA, tokB }
struct Inner { kind: Kind, plain: Plain }
struct Kept {
    a: Secret
    many: list<Secret>
    own: hidden string with { oneOf: ["tok2"] }
    covered: hidden Plain
    kind: hidden Kind
    kinds: hidden list<Kind>
    plains: hidden list<Plain>
    set: hidden set<Plain>
    inside: hidden Inner
    under: Under
    open: Plain
}
echo Kept.schema->toJson()
"#;
    let s = Script::new(source);
    let out = s.run();
    let out = out.as_str().unwrap();
    assert!(!out.contains("tok"), "{out}");
    assert_eq!(out.matches(r#""enum":["shown"]"#).count(), 1, "{out}");
    s.native(&s.0.join("main.test.kscript"), &format!("{out}\n"), 0);
}
