//! JSON and base64url behave the same on the VM and in standalone builds.
use std::{fs, process::Command};

/// Runs the source on the VM and as a standalone program, expecting `ok`.
fn parity(name: &str, source: &str) {
    let dir = std::env::temp_dir().join(format!("ks-codec-{}-{name}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let script = dir.join("main.test.kscript");
    fs::write(&script, format!("{source}\necho 'ok'\n")).unwrap();
    let binary = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let kscript = env!("CARGO_BIN_EXE_kscript");
    let vm = Command::new(kscript)
        .arg("run")
        .arg(&script)
        .output()
        .unwrap();
    assert!(vm.status.success(), "{vm:?}");
    let build = Command::new(kscript)
        .arg("build")
        .arg(&script)
        .arg("--out")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let native = Command::new(&binary).output().unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), "ok");
    fs::remove_dir_all(&dir).unwrap();
}

/// One line per input: the call must end in a catchable `Type`.
fn refused(inputs: &[&str]) -> String {
    inputs
        .iter()
        .enumerate()
        .map(|(i, input)| {
            format!("let r{i} = {input}->parseJson() catch Type => 'refused'\nassert(r{i} == 'refused')\n")
        })
        .collect()
}

#[test]
fn json_round_trips_values() {
    parity(
        "round",
        r#"
let value = '{"b":[1,-2,2.5,1e3,true,false,null],"a":{"n":9223372036854775807,"m":-9223372036854775808}}'->parseJson()
assert(value.a.n == 9223372036854775807)
assert(value.b == [1,-2,2.5,1000.0,true,false,null])
assert(value->toJson()->parseJson() == value)
assert([2,1]->toJson() == '[2,1]')
assert(' "A\u00e9\ud83d\udc31\n\/" '->parseJson() == "Aé🐱\n/")
assert('A\t"\\'->toJson()->parseJson() == 'A\t"\\')
assert(''->toJson()->parseJson() == '')
let price: money = 'USD1.00'
assert(price->toJson() == [price]->toJson()->replace('[', '')->replace(']', ''))
let nothing = 'null'->parseJson()
assert(nothing->toJson() == 'null')
"#,
    );
}

#[test]
fn json_refuses_malformed_and_over_limit_input() {
    let mut source = refused(&[
        "''",
        "'1 2'",
        "'[1,]'",
        "'{\"a\":1,}'",
        "'{\"a\":1,\"a\":2}'",
        "'{a:1}'",
        "'01'",
        "'1.'",
        "'+1'",
        "'NaN'",
        "'1e400'",
        "'9223372036854775808'",
        "'\"\\\\ud800\"'",
        "'\"\\\\udc00\"'",
        "'\"\\\\x41\"'",
        "'\"open'",
        "'// 1'",
        "'/**/1'",
        "'['->repeat(70)",
        "'[' + '1,'->repeat(10000) + '1]'",
        "'['->repeat(49) + ']'->repeat(49)",
        // Each parses alone but exceeds the runtime's aggregate size cap.
        "'[' + '1e308,'->repeat(9999) + '1]'",
        "'[' + ('[' + '1,'->repeat(9999) + '1],')->repeat(20) + '1]'",
    ]);
    source.push_str("assert(('['->repeat(48) + ']'->repeat(48))->parseJson() != null)\n");
    source.push_str("assert(('[' + '1,'->repeat(9999) + '1]')->parseJson().length == 10000)\n");
    source.push_str("let deep = ('['->repeat(48) + ']'->repeat(48))->parseJson()\n");
    source.push_str("assert(deep->toJson().length == 96)\n");
    // A parsed value keeps room to be wrapped.
    source.push_str("assert([[deep]]->toJson().length == 100)\n");
    parity("refused", &source);
}

#[test]
fn base64url_is_strict_and_unpadded() {
    parity(
        "base64",
        r#"
assert(''->toBase64Url() == '')
assert('f'->toBase64Url() == 'Zg')
assert('fo'->toBase64Url() == 'Zm8')
assert('foo'->toBase64Url() == 'Zm9v')
assert('o12~~>>??'->toBase64Url()->fromBase64Url() == 'o12~~>>??')
assert('Zg'->fromBase64Url() == 'f')
for bad in ['Zg==', 'Z', 'Zh', 'Zm+v', 'Zm 9', '_w'] {
  assert(bad->fromBase64Url() == null)
}
"#,
    );
}

#[test]
fn an_imported_type_keeps_its_own_to_json() {
    let dir = std::env::temp_dir().join(format!("ks-codec-{}-own", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("lib.kscript"),
        "export interface User {\n    name: string\n    secret: string\n    fn toJson(): string => this.name\n}\n",
    )
    .unwrap();
    let script = dir.join("main.kscript");
    fs::write(
        &script,
        "import './lib.kscript' as lib\n\nlet u: lib.User = {name: 'ann', secret: 'hidden'}\necho u->toJson()\n",
    )
    .unwrap();
    let binary = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let kscript = env!("CARGO_BIN_EXE_kscript");
    let vm = Command::new(kscript)
        .arg("run")
        .arg(&script)
        .output()
        .unwrap();
    assert!(vm.status.success(), "{vm:?}");
    assert!(!String::from_utf8_lossy(&vm.stdout).contains("hidden"));
    let build = Command::new(kscript)
        .arg("build")
        .arg(&script)
        .arg("--out")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let native = Command::new(&binary).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), "ann");
    fs::remove_dir_all(&dir).unwrap();
}

const USER: &str = "interface User {\n    name: string\n    secret: string\n    fn toJson(): string => this.name\n}\n";

/// Checks the files and returns the diagnostic codes and messages.
fn check(label: &str, files: &[(&str, String)]) -> (Vec<String>, String) {
    let dir = std::env::temp_dir().join(format!("ks-codec-{}-{label}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (name, source) in files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["check", "main.kscript", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let list = reply["diagnostics"].as_array().cloned().unwrap_or_default();
    fs::remove_dir_all(&dir).unwrap();
    let codes = list
        .iter()
        .filter_map(|d| d["code"].as_str().map(str::to_owned))
        .collect();
    (codes, reply.to_string())
}

#[test]
fn own_methods_scalars_and_programs_without_one_still_work() {
    let own = format!(
        "{USER}let u: User = {{name: 'ann', secret: 'hidden'}}\necho u->toJson()\necho u.name->toJson()\necho 1->toJson()\n"
    );
    for (label, source) in [
        ("kept", own),
        (
            "none",
            "let a: any = [{ok: true}]\necho a->toJson()\n".to_owned(),
        ),
    ] {
        let (codes, reply) = check(label, &[("main.kscript", source)]);
        assert!(codes.is_empty(), "{label}: {reply}");
    }
}

// `jsonAs` is how a library says what one of its values looks like as JSON.
// It can only write less: hidden and private values stay out.
#[test]
fn json_as_writes_one_entry_or_nothing() {
    parity(
        "json-as",
        r#"
struct Relation { items: list<int>, loaded: bool }
let loaded = {items: [1, 2], loaded: true}->jsonAs("items")
let empty = {items: [], loaded: true}->jsonAs("items")
let unloaded = {items: [], loaded: false}->jsonAs(null)
assert(loaded.loaded and loaded.items == [1, 2])
assert(loaded == {items: [1, 2], loaded: true})

fn read(value: any): any => value->toJson()->parseJson()
assert(read({a: loaded, b: unloaded, c: empty}) == {a: [1, 2], c: []})
assert(read([loaded, unloaded]) == [[1, 2], null])
assert(read(unloaded) == null)

// Naming a field uncovers that field alone, never the entry it is written as,
// and the whole value's own mark still applies.
struct Named { a: any, b: int }
let covered: Named = {a: {items: "s"->hide(), loaded: true}->jsonAs("items"), b: 1}
assert(covered->withHidden([.a])->toJson()->parseJson() == {b: 1})
let outer: Named = {a: {items: ["x"->hide()], loaded: true}->jsonAs("items")->hide(), b: 1}
assert(outer->withHidden([.a])->toJson()->parseJson() == {a: [null], b: 1})
let whole: Named = {a: 1, b: 2}
let gone: Named = whole->jsonAs(null)
let only: Named = whole->jsonAs("a")
assert(gone->withHidden([.a])->toJson() == 'null')
assert(only->withHidden([.a])->toJson() == '1')

// A type check that drops the named entry drops the choice with it.
struct Trimmed { id: int }
let trimmed: Trimmed = {id: 1, view: 2}->jsonAs("view")
assert(read(trimmed) == {id: 1})
assert(read(trimmed->set("view", 3)->jsonAs("view")) == 3)
assert(read({a: {item: null, loaded: true}->jsonAs("item")}) == {a: null})

// A type check keeps the mark, and a write drops it.
let typed: Relation = loaded
let kept: Relation = unloaded
assert(read({a: typed, b: kept}) == {a: [1, 2]})
assert(read(loaded->set("loaded", true)) == {items: [1, 2], loaded: true})

// What is written still hides what it did before.
let row = {name: "a", token: "s"->hide()}
let wrapped = {items: [row], loaded: true}->jsonAs("items")
assert(read(wrapped) == [{name: "a"}])
assert(read({a: {items: "s"->hide(), loaded: true}->jsonAs("items")}) == {})
assert(wrapped->withHidden()->toJson()->parseJson() == [{name: "a", token: "s"}])
assert({a: unloaded}->withHidden()->toJson()->parseJson() == {})
struct Pair { a: any, b: any }
let pair: Pair = {a: wrapped, b: unloaded}
assert(pair->withHidden([.a, .b])->toJson()->parseJson() == {a: [{name: "a"}]})

// A private value chosen by name is still never written.
struct Vault {
    key: private string
    open: int
}
let vault = {items: Vault(key: "k", open: 1), loaded: true}->jsonAs("items")
assert(read(vault) == {open: 1})
assert(vault->withHidden()->toJson()->parseJson() == {open: 1})

fn refused(field: any): bool {
    let value = {items: [1]}->jsonAs(field) catch Type => return true
    return false
}
assert(refused("missing") and refused("") and refused(1))
"#,
    );
}
