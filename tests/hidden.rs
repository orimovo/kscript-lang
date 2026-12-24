//! `hidden` values are masked in output, omitted from JSON and refused
//! wherever they could be read back, on the VM and in standalone builds.
use std::{
    fs,
    process::{Command, Output},
};

const USER: &str = "type Token with [string] { hidden: true }
interface User {
    name: string
    password: hidden string
    token: Token
    pin?: hidden hidden int
}
let u: User = {name: 'ann', password: 's3cret-pw', token: 's3cret-tk', pin: 4711}
";

fn project(label: &str, source: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ks-hidden-{}-{label}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("main.test.kscript"), source).unwrap();
    dir
}

fn kscript(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// The VM output and the standalone program's output.
fn both(label: &str, source: &str) -> [String; 2] {
    let dir = project(label, source);
    let vm = kscript(&dir, &["run", "main.test.kscript"]);
    assert!(vm.status.success(), "{label}: {vm:?}");
    let reply: serde_json::Value = serde_json::from_slice(&vm.stdout).unwrap();
    let binary = format!("app{}", std::env::consts::EXE_SUFFIX);
    let build = kscript(&dir, &["build", "main.test.kscript", "--out", &binary]);
    assert!(build.status.success(), "{label}: {build:?}");
    let native = Command::new(dir.join(&binary)).output().unwrap();
    assert!(native.status.success(), "{label}: {native:?}");
    fs::remove_dir_all(&dir).unwrap();
    [
        reply["result"]["output"].as_str().unwrap().to_owned(),
        String::from_utf8(native.stdout).unwrap(),
    ]
}

fn passes(label: &str, body: &str) {
    for output in both(label, &format!("{USER}{body}\necho 'ok'\n")) {
        assert_eq!(output.trim_end().lines().last(), Some("ok"), "{output}");
    }
}

fn codes(output: &Output) -> Vec<String> {
    let text = if output.stdout.is_empty() {
        &output.stderr
    } else {
        &output.stdout
    };
    let reply: serde_json::Value = serde_json::from_slice(text).unwrap();
    reply["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d["code"].as_str().map(str::to_owned))
        .collect()
}

/// `--native` compiles generated Rust, with and without the JSON runtime.
#[test]
fn native_builds_agree() {
    for (label, body, expected) in [
        ("plain", "echo 'hi'", "hi"),
        ("masked", "echo u.password", "<hidden>"),
        (
            "shown",
            "echo u->withHidden([.password])->toJson()",
            r#"{"name":"ann","password":"s3cret-pw"}"#,
        ),
    ] {
        let dir = project(label, &format!("{USER}{body}\n"));
        let binary = format!("native{}", std::env::consts::EXE_SUFFIX);
        let build = kscript(
            &dir,
            &["build", "main.test.kscript", "--out", &binary, "--native"],
        );
        assert!(build.status.success(), "{label}: {build:?}");
        let output = Command::new(dir.join(&binary)).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), expected);
        fs::remove_dir_all(&dir).unwrap();
    }
}

// Standalone builds share the runtime with the VM but each takes a compile, so
// only one case per kind of refusal is built; CI runners time out otherwise.
const BUILT: &[&str] = &["equal", "order", "sort", "interpolate_map", "narrow"];

/// The program fails with `KS_HIDDEN` without the secret.
fn refused(label: &str, body: &str) {
    let dir = project(label, &format!("{USER}let a: any = u\n{body}\n"));
    let binary = format!("app{}", std::env::consts::EXE_SUFFIX);
    let vm = kscript(&dir, &["run", "main.test.kscript"]);
    let mut outputs = vec![vm];
    if BUILT.contains(&label) {
        let build = kscript(&dir, &["build", "main.test.kscript", "--out", &binary]);
        assert!(build.status.success(), "{label}: {build:?}");
        outputs.push(Command::new(dir.join(&binary)).output().unwrap());
    }
    for output in outputs {
        assert!(!output.status.success(), "{label}: {output:?}");
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(all.contains("KS_HIDDEN"), "{label}: {all}");
        assert!(!all.contains("s3cret"), "{label}: {all}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

/// `check` rejects the body with exactly this code.
fn rejected(label: &str, code: &str, body: &str) {
    let dir = project(label, &format!("{USER}{body}\n"));
    let output = kscript(&dir, &["check", "main.test.kscript", "--json"]);
    assert_eq!(codes(&output), [code], "{label}: {output:?}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn echo_masks_hidden_values() {
    for output in both(
        "mask",
        &format!("{USER}echo u\necho [u.password]\necho u.token\n"),
    ) {
        assert!(!output.contains("s3cret"), "{output}");
        assert!(!output.contains("4711"), "{output}");
        assert_eq!(output.matches("<hidden>").count(), 5, "{output}");
    }
}

#[test]
fn json_omits_hidden_values_however_typed() {
    passes(
        "omit",
        r#"
let a: any = u
let m: map = {u: u}
let l: list<User> = [u]
let nested: any = {deep: [{u: u}]}
assert(u->toJson() == '{"name":"ann"}')
assert(a->toJson() == '{"name":"ann"}')
assert(m->toJson() == '{"u":{"name":"ann"}}')
assert(l->toJson() == '[{"name":"ann"}]')
assert(nested->toJson() == '{"deep":[{"u":{"name":"ann"}}]}')
assert([u.password, u.token]->toJson() == '[null,null]')
assert({p: u.password, n: 1}->toJson() == '{"n":1}')
assert(u->set('other', u.password)->toJson() == '{"name":"ann"}')
assert({x: 0}->merge(u)->toJson() == '{"name":"ann","x":0}')
"#,
    );
}

#[test]
fn with_hidden_includes_every_hidden_value_for_one_output() {
    passes(
        "all",
        r#"
let all = '{"name":"ann","password":"s3cret-pw","pin":4711,"token":"s3cret-tk"}'
assert(u->withHidden()->toJson() == all)
let a: any = [u]
assert(a->withHidden()->toJson() == '[' + all + ']')
assert(u.password->withHidden()->toJson() == '"s3cret-pw"')
assert(u->toJson() == '{"name":"ann"}')
"#,
    );
}

#[test]
fn with_hidden_fields_includes_only_those_named() {
    passes(
        "named",
        r#"
let one = '{"name":"ann","password":"s3cret-pw"}'
assert(u->withHidden([.password])->toJson() == one)
assert(u->withHidden([.pin, .token])->toJson() == '{"name":"ann","pin":4711,"token":"s3cret-tk"}')
let l: list<User> = [u]
assert(l->withHidden([.password])->toJson() == '[' + one + ']')
let none: User? = null
assert(none->withHidden([.password])->toJson() == 'null')
assert(u->toJson() == '{"name":"ann"}')
"#,
    );
    for output in both(
        "after",
        &format!("{USER}let j = u->withHidden([.password])->toJson()\necho u\n"),
    ) {
        assert!(!output.contains("s3cret"), "{output}");
    }
}

#[test]
fn reveal_hide_and_tests_for_null() {
    passes(
        "reveal",
        r#"
assert(u.password->reveal() == 's3cret-pw')
assert(u.token->reveal() == 's3cret-tk')
assert(u.password->isHidden())
assert(u.password->type() == 'hidden')
assert(u.password != null)
assert(not u.name->isHidden())
assert(u.name->hide()->isHidden())
assert(u.name->hide()->hide()->reveal() == 'ann')
assert(null->hide() == null)
let again: hidden string = u.password
assert(again->reveal() == 's3cret-pw')
let parsed: User = '{"name":"b","password":"x","token":"y"}'->parseJson()
assert(parsed.password->isHidden() and parsed.token->isHidden())
assert(parsed.pin == null)
interface Plain { name: string, password: string }
let a: any = u
let plain: Plain = a
assert(plain.password->isHidden())
"#,
    );
}

#[test]
fn hidden_values_are_refused_wherever_they_could_be_read_back() {
    for (label, body) in [
        ("equal", "echo a.password == 's3cret-pw'"),
        ("identical", "echo a.password === a.password"),
        ("containers", "let l: list = [a.password]\necho l == ['x']"),
        ("maps", "let m: any = {p: a.password}\necho m != a"),
        ("order", "echo a.password < 'z'"),
        ("in", "echo 'x' in [a.password]"),
        (
            "contains",
            "let l: any = [a.password]\necho l->contains('x')",
        ),
        ("index", "echo ['x']->indexOf(a.password)"),
        ("unique", "let l: any = [a.password, 'x']\necho l->unique()"),
        (
            "sort",
            "let l: any = ['b', 'a']\necho l->sortBy(fn(x) => a.password)",
        ),
        ("concat", "echo 'x' + a.password"),
        ("concat_list", "echo 'x' + [a.password]"),
        ("interpolate", "echo \"is {a.password}\""),
        ("interpolate_map", "let m: map = {u: a}\necho \"is {m}\""),
        ("join", "let l: any = [a.password]\necho l->join(',')"),
        ("text", "echo a.password->toString()"),
        ("method", "echo a.password->upper()"),
        ("argument", "echo 's3cret'->contains(a.password)"),
        ("length", "echo a.password.length"),
        ("item", "echo a.password[0]"),
        ("narrow", "let s: string = a.password\necho s"),
        ("loop", "for c in a.password { echo c }"),
        ("json", "echo a.password->toJson()"),
        (
            "closures",
            "fn same(v: any): function => fn() => v\necho same(a.password) == same('s3cret-pw')",
        ),
    ] {
        refused(label, body);
    }
}

#[test]
fn static_misuse_is_a_compile_error() {
    for (label, code, body) in [
        ("s_equal", "KS_HIDDEN", "echo u.password == 'x'"),
        ("s_add", "KS_HIDDEN", "echo u.password + 'x'"),
        ("s_text", "KS_HIDDEN", "echo \"{u.password}\""),
        ("s_assign", "KS_HIDDEN", "let s: string = u.password"),
        ("s_method", "KS_HIDDEN", "echo u.password->upper()"),
        ("s_field", "KS_HIDDEN", "echo u.password.length"),
        ("s_alone", "KS_HIDDEN", "let v = u->withHidden()"),
        (
            "s_unknown",
            "KS_FIELD",
            "echo u->withHidden([.nope])->toJson()",
        ),
        (
            "s_method_name",
            "KS_FIELD",
            "echo u->withHidden([->trim()])->toJson()",
        ),
        (
            "s_string",
            "KS_FIELD",
            "echo u->withHidden(['password'])->toJson()",
        ),
        (
            "s_deep",
            "KS_FIELD",
            "echo u->withHidden([.name.length])->toJson()",
        ),
        (
            "s_twice",
            "KS_DUPLICATE",
            "echo u->withHidden([.pin, .pin])->toJson()",
        ),
        ("s_empty", "KS_ARGUMENT", "echo u->withHidden([])->toJson()"),
        (
            "s_shape",
            "KS_ARGUMENT",
            "echo u->withHidden(.pin)->toJson()",
        ),
        (
            "s_untyped",
            "KS_TYPE",
            "let a: any = u\necho a->withHidden([.pin])->toJson()",
        ),
        (
            "s_false",
            "KS_SYNTAX",
            "type T with [string] { hidden: false }",
        ),
    ] {
        rejected(label, code, body);
    }
}

#[test]
fn a_boundary_names_the_field_without_the_value() {
    passes(
        "boundary",
        r#"
let bad: any = {name: 'b', password: 7, token: 'y'}
let path = fn(v: any) => v
let r: User = path(bad) catch Type => u
assert(r.name == 'ann')
"#,
    );
}

#[test]
fn completion_offers_the_declared_fields_and_reveal() {
    for (label, tail, expected) in [
        ("c_field", "echo u->withHidden([.pa", "password"),
        ("c_next", "echo u->withHidden([.pin, .to", "token"),
        ("c_method", "echo u->with", "withHidden"),
        (
            "c_reveal",
            "let p: hidden string = 'x'\necho p->rev",
            "reveal",
        ),
    ] {
        let source = format!("{USER}{tail}");
        let dir = project(label, &source);
        let output = kscript(
            &dir,
            &["complete", "main.test.kscript", &source.len().to_string()],
        );
        let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let items = reply["result"]["items"].to_string();
        assert!(items.contains(expected), "{label}: {reply}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_block_field_can_be_hidden() {
    let lib = "export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, hidden?: bool }
export interface Model { marked: list<string> }
export fn block(name: string): Model => {marked: []}
export fn field(self: Model, name: string, type: FieldType): Model {
    if type.hidden == true {
        return {marked: self.marked->push(name)}
    }
    return self
}
";
    let dir = project(
        "model",
        "import './model.kscript' as model\nmodel Account {\n    name: string\n    password: hidden string\n}\necho Account.marked->toJson()\nlet a: Account = {name: 'ann', password: 's3cret-pw'}\necho a->toJson()\n",
    );
    fs::write(dir.join("model.kscript"), lib).unwrap();
    let output = kscript(&dir, &["run", "main.test.kscript"]);
    assert!(output.status.success(), "{output:?}");
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        reply["result"]["output"].as_str().map(str::trim_end),
        Some("[\"password\"]\n{\"name\":\"ann\"}"),
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn replacing_a_hidden_entry_keeps_it_hidden() {
    passes(
        "replace",
        "let a: any = u\n\
         assert(a->set('password', 'n3w-pw').password->isHidden())\n\
         assert(a->merge({password: 'n3w-pw'}).password->isHidden())\n\
         assert(not a->set('name', 'bo').name->isHidden())\n\
         assert(not a->set('password', 'n3w-pw')->toJson()->contains('n3w-pw'))",
    );
}

/// The items of a hidden list are of a declared type, checked as any other.
#[test]
fn a_hidden_list_of_a_declared_type_is_checked_and_covered() {
    passes(
        "list",
        "struct Pin { code: int }\n\
         struct Box { pins: hidden list<Pin>, old?: hidden list<Pin> }\n\
         fn raw(v: any): any => v\n\
         fn count(pins: hidden list<Pin>): int => pins->reveal().length\n\
         let made = Box(pins: [{code: 1}])\n\
         assert(made.pins->isHidden())\n\
         let box: Box = {pins: raw([{code: 1}]), old: [{code: 2}]}\n\
         assert(box.old->isHidden())\n\
         assert(box.pins->reveal()->map(fn(p) => p.code) == [1])\n\
         assert(count(raw([{code: 1}, {code: 2}])) == 2)\n\
         let typed: hidden list<Pin> = raw([{code: 3}]) catch Type => []\n\
         assert(typed->reveal().length == 1)\n\
         let wrong: hidden list<Pin> = raw([{code: 'x'}]) catch Type => []\n\
         assert(wrong->reveal().length == 0)",
    );
    for (label, value) in [("item", "[{code: 'x'}]"), ("shape", "3"), ("null", "null")] {
        let source = format!(
            "struct Pin {{ code: int }}\nfn raw(v: any): any => v\n\
             let pins: hidden list<Pin> = raw({value})\n"
        );
        let dir = project(label, &source);
        let output = kscript(&dir, &["run", "main.test.kscript"]);
        assert_eq!(output.status.code(), Some(3), "{label}: {output:?}");
        assert_eq!(codes(&output), ["KS_TYPE"], "{label}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn explain_never_lists_hidden_fields_or_values() {
    let dir = project(
        "explain",
        "type S with [string] { hidden: true\n oneOf: ['tk-one', 'tk-two'] }\n\
         interface User {\n  name: string\n  secretfield: hidden string\n  token: S\n}\n",
    );
    for command in ["explain", "describe"] {
        let output = kscript(&dir, &[command, "main.test.kscript"]);
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        for value in ["tk-one", "tk-two"] {
            assert!(!text.contains(value), "{command} {value}: {text}");
        }
        // Constructor parameters are inputs and stay listed; type fields do not.
        let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
        let types = reply["result"]["types"].to_string();
        assert!(types.contains("\"name\""), "{types}");
        assert!(!types.contains("secretfield"), "{command}: {types}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn index_writes_keep_values_hidden() {
    passes(
        "assign",
        "var m: map = {password: u.password, name: 'ann'}\n\
         m['password'] = 'n3w-pw'\n\
         m['name'] = 'bo'\n\
         assert(m['password']->isHidden() and not m['name']->isHidden())\n\
         var xs = [u.password]\n\
         xs[0] = 'n3w-pw'\n\
         xs[1] = 'open'\n\
         assert(xs[0]->isHidden() and not xs[1]->isHidden())\n\
         var ts: list<Token> = []\n\
         ts[0] = 'new-tk'\n\
         assert(ts[0]->isHidden())\n\
         echo 'done'",
    );
    let dir = project(
        "assign-into",
        &format!("{USER}var held: map = {{inner: u.password}}\nheld['inner']['x'] = 1\n"),
    );
    let output = kscript(&dir, &["run", "main.test.kscript"]);
    assert!(
        codes(&output).contains(&"KS_HIDDEN".to_owned()),
        "{output:?}"
    );
    fs::remove_dir_all(&dir).unwrap();
}

// `jsonAs` lets one entry stand for its record in JSON. A hidden one has no
// JSON of its own, and a private one has none even for `withHidden`.
#[test]
fn a_hidden_value_that_stands_for_its_record_has_no_json() {
    const VALUES: &str = "struct Vault { owner: string, key: private string }\n\
        let card: any = {id: 1, pin: 's3cret-pin'->hide()}->jsonAs('pin')\n\
        let vault: any = Vault(owner: 'ann', key: 's3cret-key')->jsonAs('key')\n";
    let mut modes = vec!["--native"];
    if cfg!(feature = "fast-build") {
        modes.push("--fast");
    }
    for (label, body, expected) in [
        ("as_alone", "echo card->toJson()", None),
        ("as_private", "echo vault->withHidden()->toJson()", None),
        (
            "as_inside",
            "echo [card, vault]->toJson()\necho {a: card, b: vault, n: 1}->toJson()\n\
             echo card->withHidden()->toJson()\necho [vault]->withHidden()->toJson()",
            Some("[null,null]\n{\"n\":1}\n\"s3cret-pin\"\n[null]"),
        ),
    ] {
        let dir = project(label, &format!("{VALUES}{body}\n"));
        let mut outputs = vec![kscript(&dir, &["run", "main.test.kscript"])];
        for mode in &modes {
            let binary = format!("app{mode}{}", std::env::consts::EXE_SUFFIX);
            let build = ["build", "main.test.kscript", "--out", &binary, mode];
            let build = kscript(&dir, &build);
            assert!(build.status.success(), "{label}: {build:?}");
            outputs.push(Command::new(dir.join(&binary)).output().unwrap());
        }
        for (backend, output) in outputs.into_iter().enumerate() {
            let out = String::from_utf8(output.stdout).unwrap();
            let err = String::from_utf8(output.stderr).unwrap();
            let Some(expected) = expected else {
                assert_eq!(output.status.code(), Some(3), "{label} {backend}: {out}");
                let code = if backend == 0 { &out } else { &err };
                assert!(code.contains("KS_HIDDEN"), "{label}: {out}{err}");
                assert!(!format!("{out}{err}").contains("s3cret"), "{out}{err}");
                continue;
            };
            assert!(output.status.success(), "{label} {backend}: {out}{err}");
            let text = if backend == 0 {
                let reply: serde_json::Value = serde_json::from_str(&out).unwrap();
                reply["result"]["output"].as_str().unwrap().to_owned()
            } else {
                out
            };
            assert_eq!(text.trim_end(), expected, "{label} {backend}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
