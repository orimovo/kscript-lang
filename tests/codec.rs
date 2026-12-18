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
fn the_built_in_never_serializes_past_a_types_own_to_json() {
    let value = "let u: User = {name: 'ann', secret: 'hidden'}\n";
    for (label, body) in [
        ("list", "echo [u]->toJson()\n"),
        ("map", "let m: map = {u: u}\necho m->toJson()\n"),
        ("any", "let a: any = u\necho a->toJson()\n"),
        (
            "record",
            "interface Box { item: User }\nlet b: Box = {item: u}\necho b->toJson()\n",
        ),
        (
            "parameter",
            "fn show(v: map): string => v->toJson()\necho show({u: u})\n",
        ),
        (
            "structural",
            "interface Other { name: string\n secret: string }\nfn show(o: Other): string => o->toJson()\necho show(u)\n",
        ),
        (
            "closure",
            "let show = fn(v: any) => v->toJson()\nlet a: any = u\necho show(a)\n",
        ),
        ("literal", "echo {ok: true}->toJson()\n"),
        ("parsed", "echo '{}'->parseJson()->toJson()\n"),
    ] {
        let (codes, reply) = check(label, &[("main.kscript", format!("{USER}{value}{body}"))]);
        assert_eq!(codes, ["KS_TO_JSON"], "{label}: {reply}");
        assert!(reply.contains("User declares"), "{label}: {reply}");
    }
}

#[test]
fn a_dependencys_type_counts_even_when_not_imported_here() {
    let lib = format!("export {USER}");
    let mid = "import './lib.kscript' as lib\n\nexport fn get(): lib.User => {name: 'ann', secret: 'hidden'}\n";
    let (codes, reply) = check(
        "far",
        &[
            ("lib.kscript", lib),
            ("mid.kscript", mid.to_owned()),
            (
                "main.kscript",
                "import './mid.kscript' as mid\n\necho mid.get()->toJson()\n".to_owned(),
            ),
        ],
    );
    assert_eq!(codes, ["KS_TO_JSON"], "{reply}");
}

#[test]
fn a_self_extension_on_a_type_counts() {
    let source = "interface User { name: string\n secret: string }\nfn toJson(self: User): string => self.name\nlet a: any = {name: 'ann'}\necho a->toJson()\n";
    let (codes, reply) = check("extension", &[("main.kscript", source.to_owned())]);
    assert_eq!(codes, ["KS_TO_JSON"], "{reply}");
}

#[test]
#[cfg(feature = "host")]
fn a_component_member_counts() {
    let lib = "export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\nexport interface Comp { members: int }\nexport fn block(name: string): Comp => {members: 0}\nexport fn field(self: Comp, name: string, type: FieldType): Comp => self\nexport fn member(self: Comp, name: string): Comp => self\n";
    let main = "import './comp.kscript' as component\ncomponent Counter {\n    count: int = 0\n    secret: string\n    fn toJson() => {}\n}\nlet s: Counter = {count: 1, secret: 'hidden'}\necho s->toJson()\n";
    let (codes, reply) = check(
        "member",
        &[
            ("comp.kscript", lib.to_owned()),
            ("main.kscript", main.to_owned()),
        ],
    );
    assert_eq!(codes, ["KS_TO_JSON"], "{reply}");
}

#[test]
fn a_block_method_hook_counts() {
    for hook in ["optionalToJson", "requiredToJson"] {
        let lib = format!(
            "export interface Model {{ name: string\n secret: string }}\nexport fn block(name: string): Model => {{name: name, secret: 'hidden'}}\nexport fn {hook}(self: Model): string => self.name\n"
        );
        let main = "import './lib.kscript' as m\n\nm User { fn toJson() => 'safe' }\nlet a: any = User\necho a->toJson()\n";
        let (codes, reply) = check(
            hook,
            &[("lib.kscript", lib), ("main.kscript", main.to_owned())],
        );
        assert_eq!(codes, ["KS_TO_JSON"], "{hook}: {reply}");
    }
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
