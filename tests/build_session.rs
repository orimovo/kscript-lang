use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn sessions_check_source_and_archive_before_reuse() {
    let tmp = std::env::temp_dir().join(format!("ks-build-session-{}", std::process::id()));
    fs::create_dir(&tmp).unwrap();
    let tmp = tmp.canonicalize().unwrap();
    let script = tmp.join("app.kscript");
    let write = |text: &str| fs::write(&script, text).unwrap();
    write("echo 3\necho 'one'");
    let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["build", "app.kscript", "--session", "--native"])
        .current_dir(&tmp)
        .env("TMPDIR", &tmp)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stream = BufReader::new(child.stdout.take().unwrap());
    let mut request = |name: &str| {
        let out = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        writeln!(child.stdin.as_mut().unwrap(), "{}", json!({"out":out})).unwrap();
        let mut response = String::new();
        stream.read_line(&mut response).unwrap();
        let data: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(data["schemaVersion"], 1);
        data
    };
    let verify = |value: Value, hit: bool, expected: &str| {
        let data = &value["result"];
        assert_eq!(data["reused"], hit, "{value}");
        let run = Command::new(tmp.join(data["executable"].as_str().unwrap()))
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        assert_eq!(run.stdout, expected.as_bytes());
    };
    let first = request("one");
    verify(first.clone(), false, "3\none\n");
    write("echo 7\necho '🦀 \"quoted\"'");
    assert_eq!(request("one")["diagnostics"][0]["code"], "KS_BUILD");
    verify(request("two"), true, "7\n🦀 \"quoted\"\n");
    write("echo undefined");
    assert!(request("bad")["diagnostics"][0]["code"].is_string());
    write("echo 9\necho 'three'");
    verify(request("three"), true, "9\nthree\n");
    // A damaged image cannot be used even when the emitted code matches.
    let archive = fs::read_dir(&tmp)
        .unwrap()
        .map(|f| f.unwrap().path().join("libkscript_image.rlib"))
        .find(|f| f.is_file())
        .unwrap();
    fs::write(&archive, b"damaged").unwrap();
    verify(request("repair"), false, "9\nthree\n");
    write("echo 9\necho 'three'\necho true");
    verify(request("structure"), false, "9\nthree\ntrue\n");
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert!(!fs::read_dir(&tmp).unwrap().any(|f| {
        f.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".kscript-build-")
    }));
    verify(first, false, "3\none\n");
    fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn session_policy_cannot_be_changed_by_requests() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["build", "examples/loop.kscript", "--session", "--locked"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = child.stdin.as_mut().unwrap();
    writeln!(input, "{}", json!({"out":"bad","env":"dev"})).unwrap();
    writeln!(input, "{}", json!({"out":"bad"})).unwrap();
    let output = child.wait_with_output().unwrap();
    let responses: Vec<_> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect();
    assert!(output.status.success());
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0]["diagnostics"][0]["code"], "KS_USAGE");
    assert_eq!(
        responses[1]["diagnostics"][0]["code"], "KS_LOCK_MISSING",
        "{responses:?}"
    );
}
