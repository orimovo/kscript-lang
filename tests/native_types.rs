use crate::support::program::stood;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-native-types-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let script = Self(dir);
        fs::write(script.0.join("main.test.kscript"), source).unwrap();
        script
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.test.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            json["result"].take()
        } else {
            json["diagnostics"][0].take()
        }
    }

    fn native(&self) -> std::process::Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }
}

#[test]
fn uuid_normalization_and_text_operations_match_on_both_backends() {
    let script = Script::new(
        r#"
type Key with [string] { min: 36, max: 36 }
fn parse(raw: string): uuid => raw
fn show(id: uuid): string => id
let id: uuid = ' {3F2A8C1E-9B7D-4C2A-8E1F-0A9B8C7D6E5F} '
let raw = 'UrN:Uuid:3F2A8C1E9B7D4C2A8E1F0A9B8C7D6E5F'
let copy = parse(raw)
let key: Key = copy
let ids: list<uuid> = ['00000000000000000000000000000000', 'FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF']
let absent: uuid? = null
assert(id === copy)
assert(id == raw and raw == id and id !== raw)
assert(id != 'oops' and 'oops' != id)
assert(ids[0] < id and id < ids[1] and id <= raw and raw >= id)
assert(key === id->toString() and show(id) === key)
assert(id->startsWith('3f') and id->includes('-4c2a-') and id->endsWith('5f'))
assert(id->split('-')[1] == '9b7d')
assert(id->upper() === '3F2A8C1E-9B7D-4C2A-8E1F-0A9B8C7D6E5F')
echo "{key} {id.version} {copy.version} {ids[0].version} {ids[1].version} {absent?.version}"
"#,
    );
    let expected = "3f2a8c1e-9b7d-4c2a-8e1f-0a9b8c7d6e5f 4 4 0 15 null";
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    let native = script.native();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    assert!(native.stderr.is_empty());
}

#[test]
fn invalid_uuid_literals_highlight_the_exact_value() {
    for (text, code) in [
        ("", "KS_UUID"),
        ("3F2-8C1E-9B7D-4C2A-8E1F-0A9B8C7D6E5F", "KS_UUID"),
        ("3f2a8c1e9-b7d-4c2a-8e1f-0a9b8c7d6e5f", "KS_UUID"),
        ("3f2a8c1e-9b7d-4c2a-8e1f-0a9b8c7d6e5g", "KS_UUID"),
        ("3f2a8cé-9b7d-4c2a-8e1f-0a9b8c7d6e5f", "KS_UUID"),
        ("{3F2A8C1E9B7D4C2A8E1F0A9B8C7D6E5F}", "KS_UUID"),
        ("3f2a8c1e-9b7d-0c2a-8e1f-0a9b8c7d6e5f", "KS_UUID_VERSION"),
        ("3f2a8c1e-9b7d-9c2a-8e1f-0a9b8c7d6e5f", "KS_UUID_VERSION"),
        ("ffffffff-ffff-ffff-ffff-fffffffffffe", "KS_UUID_VERSION"),
        ("3f2a8c1e-9b7d-4c2a-7e1f-0a9b8c7d6e5f", "KS_UUID_VARIANT"),
        ("3f2a8c1e-9b7d-4c2a-ce1f-0a9b8c7d6e5f", "KS_UUID_VARIANT"),
    ] {
        let prefix = "// 🧭\nlet id: uuid = ";
        let source = format!("{prefix}'{text}'");
        let error = Script::new(&source).invoke("check", &[], 3);
        assert_eq!(error["code"], code, "{text}: {error}");
        assert_eq!(error["start"], prefix.len());
        assert_eq!(error["end"], source.len());
    }
}

#[test]
fn invalid_dynamic_uuid_fails_at_the_same_cast_on_both_backends() {
    let script = Script::new("let raw = '3F2A8C1E9B7D4C2A0E1F0A9B8C7D6E5F'\nlet id: uuid = raw");
    let bytecode = script.invoke("bytecode", &[], 0);
    let cast = bytecode["bodies"][0]["instructions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["op"].as_str().unwrap().starts_with("Cast("))
        .unwrap();
    let error = script.invoke("run", &[], 3);
    assert_eq!(error["code"], "KS_UUID_VARIANT");
    assert_eq!(error["start"], cast["start"]);
    assert_eq!(error["end"], cast["end"]);
    let native = script.native();
    assert_eq!(native.status.code(), Some(3));
    assert!(native.stdout.is_empty());
    let stderr = String::from_utf8(native.stderr).unwrap();
    assert!(stderr.starts_with(&stood(&error)), "{stderr}");
}

#[test]
fn uuid_members_use_the_same_catalogue_for_checking_and_completion() {
    let prefix = "let id: uuid = '00000000-0000-0000-0000-000000000000'\necho id";
    for (tail, items) in [
        (".ve", json!(["version"])),
        (".ti", json!([])),
        ("->up", json!(["upper()"])),
        ("->lo", json!([])),
    ] {
        let source = format!("{prefix}{tail}XX");
        let result = Script::new(&source).invoke("complete", &[&(source.len() - 2).to_string()], 0);
        assert_eq!(
            result,
            json!({"start":source.len()-4,"end":source.len(),"items":items})
        );
    }
    for (tail, code) in [
        (".timestamp", "KS_FIELD"),
        ("->lower()", "KS_METHOD"),
        (" + 1", "KS_OPERATOR"),
    ] {
        let error = Script::new(&format!("{prefix}{tail}")).invoke("check", &[], 3);
        assert_eq!(error["code"], code);
    }
}
