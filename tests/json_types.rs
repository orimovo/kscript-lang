//! A type on the fence line of a `json` block (parity row 14-108).
use std::{fs, path::PathBuf, process::Command};

use serde_json::Value;

const TYPES: &str = r#"struct Owner { login: string }
struct Repo { name: string, stars: int with { min: 0 }, owner?: Owner }
struct Page<T> { items: list<T> }
enum State { open, closed }
"#;

fn script(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks-json-types-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("main.kscript");
    fs::write(&script, source).unwrap();
    script
}

fn kscript(args: &[&str], script: &PathBuf) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .arg(script)
        .output()
        .unwrap()
}

#[test]
fn a_typed_block_is_the_value_of_its_type() {
    let source = TYPES.to_owned()
        + r#"let repo = ```json Repo
{"name": "k", "stars": 1, "owner": {"login": "a"}, "extra": true}
```
echo repo.name + " {repo.stars + 1} {repo}"
for one in ```json list<Repo>
[{"name": "a", "stars": 2}]
``` {
    echo one.stars
}
let page = ```json Page<Repo>
{"items": [{"name": "b", "stars": 3}]}
```
echo page.items[0].name
echo ```json int?
null
```
"#;
    let script = script("value", &source);
    let binary = script.with_file_name(format!("app{}", std::env::consts::EXE_SUFFIX));
    let vm = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg(&script)
        .output()
        .unwrap();
    assert!(vm.status.success(), "{vm:?}");
    let shown = String::from_utf8(vm.stdout).unwrap();
    assert!(shown.starts_with("k 2 {"), "{shown}");
    assert!(shown.ends_with("2\nb\nnull\n"), "{shown}");
    assert!(!shown.contains("extra"), "{shown}");
    let build = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("build")
        .arg(&script)
        .arg("--out")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let native = Command::new(&binary).output().unwrap();
    assert_eq!(String::from_utf8(native.stdout).unwrap(), shown);
    fs::remove_dir_all(script.parent().unwrap()).unwrap();
}

#[test]
fn check_reports_a_block_that_does_not_fit_its_type() {
    // The type, the block, the code, a part of the message and the text at
    // the start of the span.
    let cases = [
        (
            "Repo",
            r#"{"name": "k", "stars": -1}"#,
            "KS_REFINEMENT",
            "stars breaks",
            "Repo",
        ),
        (
            "Repo",
            r#"{"name": "k"}"#,
            "KS_FIELD",
            "stars is missing",
            "Repo",
        ),
        (
            "Repo",
            r#"{"name": "k", "stars": 1, "owner": {"login": 1}}"#,
            "KS_TYPE",
            "owner.login must be string",
            "Repo",
        ),
        (
            "list<Repo>",
            r#"{}"#,
            "KS_TYPE",
            "does not fit list<Repo>",
            "list<Repo>",
        ),
        (
            "Page<Owner>",
            r#"{"items": [{}]}"#,
            "KS_FIELD",
            "items[0].login is missing",
            "Page<Owner>",
        ),
        (
            "State",
            r#""shut""#,
            "KS_ENUM",
            "does not fit State",
            "State",
        ),
        (
            "Repo",
            r#"{"name": "k",, "stars": 1}"#,
            "KS_BAD_JSON",
            "not JSON",
            ", \"stars\"",
        ),
        ("Nope", "1", "KS_TYPE", "Unknown or private type", "Nope"),
        ("Page", "1", "KS_TYPE", "needs its type arguments", "Page"),
        (
            "set<int>",
            "[1]",
            "KS_TYPE",
            "JSON holds no set",
            "set<int>",
        ),
        ("Repo extra", "1", "KS_SYNTAX", "", "extra"),
    ];
    for (i, (written, body, code, message, at)) in cases.into_iter().enumerate() {
        let source = format!("{TYPES}let x = ```json {written}\n{body}\n```\necho x\n");
        let script = script(&format!("bad{i}"), &source);
        let out = kscript(&["check"], &script);
        let found: Value = serde_json::from_slice(&out.stdout).unwrap();
        let first = &found["diagnostics"][0];
        assert_eq!(first["code"], code, "{written} {body}: {first}");
        assert!(
            first["message"].as_str().unwrap().contains(message),
            "{first}"
        );
        let start = first["start"].as_u64().unwrap() as usize;
        assert!(source[start..].starts_with(at), "{written} {body}: {first}");
        fs::remove_dir_all(script.parent().unwrap()).unwrap();
    }
}

#[test]
fn a_typed_block_is_no_constant_and_no_other_label_takes_a_type() {
    for (i, source) in [
        "const R = ```json int\n1\n```\necho R\n",
        "fn f(x: int = ```json int\n1\n```) => x\necho f()\n",
        "echo ```yaml int\n1\n```\n",
        "echo ```json \n1\n```\n",
    ]
    .into_iter()
    .enumerate()
    {
        let script = script(&format!("const{i}"), source);
        let out = kscript(&["check"], &script);
        assert!(!out.status.success(), "{source}: {out:?}");
        fs::remove_dir_all(script.parent().unwrap()).unwrap();
    }
}

#[test]
fn a_check_of_a_type_runs_when_the_program_does() {
    let source = r#"fn allowed(t: string): bool => t != "no"
struct Name { text: string with { check: allowed }, n: int }
let x = ```json Name
{"text": "no", "n": 1}
```
echo x
"#;
    let script = script("hook", source);
    let out = kscript(&["check"], &script);
    assert!(out.status.success(), "{out:?}");
    let ran = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg(&script)
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(3), "{ran:?}");
    fs::write(&script, source.replace("\"n\": 1", "\"n\": \"x\"")).unwrap();
    let out = kscript(&["check"], &script);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("n must be int"),
        "{out:?}"
    );
    fs::remove_dir_all(script.parent().unwrap()).unwrap();
}
