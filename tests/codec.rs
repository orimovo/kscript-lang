#![cfg(feature = "host")]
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
