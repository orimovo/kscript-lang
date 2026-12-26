//! `bytes` (plan step 26) behaves the same on the VM and in standalone builds,
//! and never turns into text on its own.
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn script(name: &str, source: &str) -> (Dir, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ks-bytes-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let path = dir.join("main.test.kscript");
    fs::write(&path, source).unwrap();
    (Dir(dir), path)
}

fn kscript(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .output()
        .unwrap()
}

/// Runs the source on the VM and as a standalone program, expecting `ok`.
fn parity(name: &str, source: &str) {
    let (dir, path) = script(name, &format!("{source}\necho 'ok'\n"));
    let vm = kscript(&["run".as_ref(), path.as_ref()]);
    assert!(vm.status.success(), "{vm:?}");
    let binary = dir.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let build = kscript(&[
        "build".as_ref(),
        path.as_ref(),
        "--out".as_ref(),
        binary.as_ref(),
    ]);
    assert!(build.status.success(), "{build:?}");
    let native = Command::new(&binary).output().unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), "ok");
}

#[test]
fn every_byte_value_survives_each_operation() {
    // 0..=255, as standard base64.
    let all: Vec<u8> = (0..=255).collect();
    let text = base64(&all);
    parity(
        "all",
        &format!(
            r#"
let text = '{text}'
let body: bytes = text->fromBase64() ?? ''->toBytes()
assert(body.length == 256)
assert(body->type() == 'bytes')
assert(body->toBase64() == text)
assert(body->slice(0, 7)->join(body->slice(7)) == body)
assert(body->slice(-1).length == 1)
assert(body->slice(9, 3).length == 0)
assert(body->slice(0, 255) != body)
assert(body->utf8Text() == null)
let word = 'héllo'->toBytes()
assert(word.length == 6)
assert(word->utf8Text() == 'héllo')
assert(word->slice(0, 2)->utf8Text() == null)
assert(word != 'héllo')
let parts: list<bytes> = [word, body]
assert(parts[1] == body)
assert(''->toBytes()->toBase64() == '')
"#
        ),
    );
}

#[test]
fn base64_has_one_spelling() {
    let source = [
        "YQ", "YR==", "YQ===", "Y===", "YQ==YQ==", "-_8=", "YW J", "====",
    ]
    .iter()
    .map(|bad| format!("assert('{bad}'->fromBase64() == null)\n"))
    .collect::<String>();
    parity("canonical", &source);
}

#[test]
fn checking_refuses_bytes_as_text() {
    for (name, line) in [
        ("assign", "let s: string = b"),
        ("argument", "fn f(s: string) => s\nf(b)"),
        ("concat", "let s = 'a' + b"),
        ("interpolate", "let s = \"a{b}\""),
        ("echo", "echo b"),
        ("json", "let s = b->toJson()"),
        ("method", "let s = b->upper()"),
        ("from_text", "let c: bytes = 'a'"),
        ("list_join", "let l: list<bytes> = [b]\nlet s = l->join()"),
    ] {
        let (_dir, path) = script(name, &format!("let b = 'x'->toBytes()\n{line}\n"));
        let checked = kscript(&["check".as_ref(), path.as_ref()]);
        assert!(!checked.status.success(), "{name}: {checked:?}");
    }
}

#[test]
fn untyped_values_refuse_bytes_at_run_time() {
    // Behind `any` the checker cannot see, so each boundary refuses.
    for (name, line) in [
        ("cast", "let s: string = v"),
        ("concat", "let s = 'a' + v"),
        ("interpolate", "let s = \"a{v}\""),
        ("log", "echo v"),
        ("json", "let s = [v]->toJson()"),
        ("join", "let s = [v]->join()"),
        (
            "size",
            "var b = 'x'->toBytes()\nfor i in 0..32 { b = b->join(b) }",
        ),
    ] {
        let (_dir, path) = script(
            &format!("rt-{name}"),
            &format!("fn pass(v: any): any => v\nlet v = pass('x'->toBytes())\n{line}\n"),
        );
        let run = kscript(&["run".as_ref(), path.as_ref()]);
        assert!(!run.status.success(), "{name}: {run:?}");
    }
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut word = [0; 4];
        word[1..1 + chunk.len()].copy_from_slice(chunk);
        let word = u32::from_be_bytes(word);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(SET[(word >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}
