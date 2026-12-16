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
        let err = self.call(act, &[], 3);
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
        ("examples/shop/main.kscript", "example.com owes GBP 67.50"),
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
        ("echo 9223372036854775807 + 1", "KS_OVERFLOW"),
        ("echo 1 / 0", "KS_DIV_ZERO"),
        ("echo [1][1]", "KS_INDEX"),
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

#[test]
fn scope_ranges_and_short_circuit() {
    let s = Script::new(
        r#"
var n = 0
for i in 5..=1 {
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
    s.fails("run", "KS_LOCK_DRIFT");
    s.call("lock", &[], 0);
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
        (
            "export fn value(x: int = 1 + 1) => x",
            "KS_DEFAULT",
            "1 + 1",
        ),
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
fn imported_completion_checks_lock_without_hiding_local_symbols() {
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
    assert_eq!(complete("echo math."), json!([]));
    assert_eq!(complete("echo math.value("), json!([]));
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
        r#"fn total(items: int[]): int => items->sum()
fn show(value: int|string) => value->toString()
echo total([1, 2, 3])
echo show("four")
echo show(5)"#,
    );
    assert_eq!(s.run(), "6\nfour\n5");
    s.write(
        "main.test.kscript",
        r#"fn total(items: int[]): int => items->sum()
echo total([1, "wrong"])"#,
    );
    s.fails("check", "KS_TYPE");
}

#[test]
fn limits_and_type_errors() {
    for (program, code) in [
        ("echo [1] + [2]", "KS_OPERATOR"),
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
        Script::new(&format!("let low = {min}\n(1 + 2)->abs()\necho low")).run(),
        min
    );
    Script::new("echo 9223372036854775808").fails("check", "KS_SYNTAX");
}

#[test]
fn a_binding_cannot_take_the_spelling_of_a_money_literal() {
    // An expression reads USD5 as money, so the binding could never be used.
    for source in [
        "let USD5 = 2\necho USD5",
        "var MAX1 = 3\necho 1",
        "fn f(USD1: int): int => 1\necho f(7)",
        "for ROW1 in 0..2 => echo 1",
        "fn SHA1(): int => 1\necho 1",
        "const UTF8 = 1\necho 1",
    ] {
        Script::new(source).fails("check", "KS_DUPLICATE");
    }
    assert_eq!(
        Script::new("echo USD5\nlet usd5 = 2\necho usd5").run(),
        "USD 5.00\n2"
    );
    assert_eq!(Script::new("let m = {USD5: 1}\necho m.USD5").run(), "1");
    // A class field is read through its owner, like a map key.
    assert_eq!(
        Script::new("class P { USD1: int }\nlet p = P(USD1: 2)\necho p.USD1").run(),
        "2"
    );
}
