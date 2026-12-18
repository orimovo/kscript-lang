#![cfg(feature = "host")]
//! The generator matches the C# one bit for bit, on the VM and standalone.
use std::{fs, process::Command};

/// Runs the source on the VM and as a standalone program, expecting `ok`.
fn parity(name: &str, source: &str) {
    let dir = std::env::temp_dir().join(format!("ks-random-{}-{name}", std::process::id()));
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

#[test]
fn matches_the_csharp_vectors() {
    // Pinned by KScript.Tests/PackageTests.cs, from JavaScript's sfc32.
    parity(
        "vectors",
        r#"let start = '000102030405060708090a0b0c0d0e0f'->randomGenerator()
let a = start->randomNext()
let b = a.next->randomNext()
let c = b.next->randomNext()
assert(a.value == 1700192633)
assert(b.value == 4113955211)
assert(c.value == 2246991127)
let d = c.next->randomFloat()
assert(d.value > 0.932252493221312 and d.value < 0.932252493221314)
let e = d.next->randomInt(1, 100)
assert(e.value == 49)
let f = e.next->randomInt(-5, 5)
assert(f.value == -4)
let g = f.next->randomPick([10, 20, 30])
assert(g.value == 30)
let h = g.next->randomShuffle([1, 2, 3, 4, 5])
assert(h.value->toJson() == '[1,5,4,2,3]')
assert(start->randomNext().value == 1700192633)"#,
    );
}

#[test]
fn bad_input_is_a_catchable_error() {
    let mut source = String::new();
    source.push_str("let rng = '000102030405060708090a0b0c0d0e0f'->randomGenerator()\n");
    let bad = [
        "'abc'->randomGenerator()",
        "'00112233'->randomGenerator()",
        "'zz0102030405060708090a0b0c0d0e0f'->randomGenerator()",
        "'+00102030405060708090a0b0c0d0e0f'->randomGenerator()",
        "'000102030405060708090a0b0c0d0e0f'->randomNext()",
        "rng->randomInt(5, 1)",
        "rng->randomInt(0, 9007199254740993)",
        "rng->randomPick([])",
        "1000.0->exp()",
    ];
    for (i, call) in bad.iter().enumerate() {
        source.push_str(&format!(
            "let r{i} = {call} catch Type => 'refused'\nassert(r{i} == 'refused')\n"
        ));
    }
    parity("refused", &source);
}

#[test]
fn extra_maths() {
    parity(
        "maths",
        "assert(3->max(9) == 9)\nassert(3->min(9) == 3)\nassert(2.5->max(1.0) == 2.5)\nassert(0.0->exp() == 1.0)\nassert(1.0->atan2(1.0) > 0.785398163397448 and 1.0->atan2(1.0) < 0.785398163397449)",
    );
}
