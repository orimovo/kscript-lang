//! A value checked against an interface holds only its declared fields, on the
//! VM and in standalone builds. Extra keys never reach JSON.
use std::{
    fs,
    process::{Command, Output},
};

const TYPES: &str = r#"interface Pub { name: string }
interface User { name: string, password: string }
interface Box { item: Pub, items: list<Pub>, spare?: Pub }
let user: User = {name: 'ann', password: 's3cret'}
let body = '{"name":"ann","password":"s3cret","admin":true}'
let bare = '{"name":"ann"}'
"#;

fn kscript(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Run on the VM and as a standalone program. Every `assert` must hold.
fn passes(label: &str, body: &str) {
    let dir = std::env::temp_dir().join(format!("ks-fields-{}-{label}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = format!("{TYPES}{body}\n");
    fs::write(dir.join("main.test.kscript"), source).unwrap();
    let vm = kscript(&dir, &["run", "main.test.kscript"]);
    assert!(vm.status.success(), "{label}: {vm:?}");
    let binary = format!("app{}", std::env::consts::EXE_SUFFIX);
    let build = kscript(&dir, &["build", "main.test.kscript", "--out", &binary]);
    assert!(build.status.success(), "{label}: {build:?}");
    let native = Command::new(dir.join(&binary)).output().unwrap();
    assert!(native.status.success(), "{label}: {native:?}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn narrowing_copies_declared_fields_only() {
    passes(
        "narrow",
        r#"
let only = '{"name":"ann"}'
let p: Pub = user
assert(p->toJson() == only)
assert(p->withHidden()->toJson() == only)
assert(not p->has('password'))
assert(user.password == 's3cret')
var v: Pub = p
v = user
assert(v->toJson() == only)
let a: any = user
let q: Pub = a
assert(q->toJson() == only)
fn result(u: User): Pub => u
assert(result(user)->toJson() == only)
fn param(p: Pub): string => p->toJson()
assert(param(user) == only)
let f = fn(p: Pub) => p->toJson()
assert(f(user) == only)
let l: list<Pub> = [user]
assert(l->toJson() == '[' + only + ']')
var w: list<Pub> = [p]
w[0] = user
assert(w->toJson() == '[' + only + ']')
let b: Box = {item: user, items: [user], spare: user}
assert(b->toJson() == '{"item":' + only + ',"items":[' + only + '],"spare":' + only + '}')
"#,
    );
}

// A literal with an unknown key is refused (tests/records.rs). The same data
// already bound to a name still narrows.
#[test]
fn wider_values_copy_declared_fields_only() {
    passes(
        "wider",
        r#"
let only = '{"name":"ann"}'
let wide = {name: 'ann', password: 's3cret'}
let p: Pub = wide
assert(p->toJson() == only)
var v: Pub = p
v = wide
assert(v->toJson() == only)
let box = {item: wide, items: [{name: 'ann', x: 1}], extra: 1}
let b: Box = box
assert(b->toJson() == '{"item":' + only + ',"items":[' + only + ']}')
fn give(given: map): Pub => given
assert(give(wide)->toJson() == only)
fn fallback(given: Pub?): string {
    let shown = given ?? {name: 'ann'}
    return shown->toJson()
}
assert(fallback(null) == only)
assert(fallback(user) == only)
"#,
    );
}

#[test]
fn parsed_json_drops_unknown_keys() {
    passes(
        "parse",
        r#"
let only = '{"name":"ann"}'
let p: Pub = body->parseJson()
assert(p->toJson() == only)
let c: Pub = body->parseJson() catch Type => {name: 'refused'}
assert(c->toJson() == only)
let l: list<Pub> = ('[' + body + ']')->parseJson()
assert(l->toJson() == '[' + only + ']')
let untyped = body->parseJson()
assert(untyped.admin)
"#,
    );
}

// Dropping extras never excuses a missing or wrong declared field.
#[test]
fn invalid_inputs_are_still_refused() {
    passes(
        "invalid",
        r#"
fn check(text: string): string {
    let u: User = text->parseJson() catch Type => return "{err.code} {err.path}"
    return u.name
}
assert(check(bare) == 'KS_FIELD password')
"#,
    );
    passes(
        "wrong",
        r#"
fn check(text: string): string {
    let p: Pub = text->parseJson() catch Type => return "{err.code} {err.path}"
    return p.name
}
assert(check('{"other":1}') == 'KS_FIELD name')
assert(check('{"name":1,"other":1}') == 'KS_TYPE name')
"#,
    );
}

// Checking a literal never makes a sealed field be checked a second time,
// which would refuse it.
#[test]
fn a_literal_keeps_a_sealed_field() {
    let dir = std::env::temp_dir().join(format!("ks-fields-{}-sealed", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("lib.kscript"),
        "export sealed type Html with [string] {}\nexport fn rule(): Html => '<hr>'\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.test.kscript"),
        "import './lib.kscript' as lib
interface Card { body: lib.Html }
let c: Card = {body: lib.rule()}
echo c.body
",
    )
    .unwrap();
    let vm = kscript(&dir, &["run", "main.test.kscript"]);
    assert!(vm.status.success(), "{vm:?}");
    let reply: serde_json::Value = serde_json::from_slice(&vm.stdout).unwrap();
    assert_eq!(reply["result"]["output"], "<hr>");
    fs::remove_dir_all(&dir).unwrap();
}
