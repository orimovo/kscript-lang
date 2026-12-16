//! A block is an ordinary direct import and a named call on both backends.
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

const IMPORT: &str = "import './badge.kscript' as tag\n";
const BADGE: &str = "
export type Count with [int] { min: 1 }
export interface Badge { title: string, visible: bool }
export fn block(title: string, times: Count = 1, show: bool = true, (left: string | right: string)?): Badge {
    return {title: (left ?? '') + title->repeat(times) + (right ?? ''), visible: show}
}
export fn render(self: Badge): string => self.visible ? self.title : '-'";

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-block-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("badge.kscript", BADGE);
        p
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn main(&self, source: &str) {
        self.put("main.kscript", &format!("{IMPORT}{source}"));
    }
    fn invoke(&self, action: &str, args: &[&str], error: &str) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.kscript"])
            .args(args)
            .output()
            .unwrap();
        let mut data: Value = serde_json::from_slice(&output.stdout).unwrap();
        if !error.is_empty() {
            assert_eq!(output.status.code(), Some(3), "{data}");
            assert_eq!(data["diagnostics"][0]["code"], error, "{data}");
            return data["diagnostics"][0].take();
        }
        assert!(output.status.success(), "{data}");
        data["result"].take()
    }
    fn standalone(&self, name: &str) -> std::process::Output {
        let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        self.invoke("build", &["--out", &exe, "--locked"], "");
        Command::new(self.0.join(exe))
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
    fn complete(&self, source: &str) -> Value {
        let (before, after) = source.split_once('▏').unwrap();
        self.main(&format!("{before}{after}"));
        self.invoke(
            "complete",
            &[&(IMPORT.len() + before.len()).to_string()],
            "",
        )
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn typed_blocks_keep_call_order_defaults_receiver_and_dynamic_checks() {
    let p = Project::new();
    p.main(
        "
fn mark(text: string): string { echo text; return text }
let show = false
let first: tag.Badge = tag {
    right: mark('!'), // source order differs from parameter order
    title: mark('hi'), times: 2,
}
echo first->render()
echo tag { title: first.title, show: show }->render()
echo tag { title: tag { title: 'inside' }.title, left: '<' }.title
assert(tag { title: 'ok' } == tag.block(title: 'ok'))
if tag { title: 'ok' }.visible { echo 'visible' }
let environment = false
if environment {} else { echo 'else' }
while environment {}
let names = ['end']
for name in names { echo name }
",
    );
    p.invoke("lock", &[], "");
    let expected = "!\nhi\nhihi!\n-\n<inside\nvisible\nelse\nend";
    assert_eq!(p.invoke("run", &["--locked"], "")["output"], expected);
    let output = p.standalone("ok");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());

    p.main("fn invalid(): int => 0\necho tag { title: 'x', times: invalid() }");
    p.invoke("check", &["--locked"], "");
    p.invoke("run", &["--locked"], "KS_REFINEMENT");
    let output = p.standalone("bad");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("KS_REFINEMENT"));
}

#[test]
fn block_errors_point_at_the_original_source_and_require_a_public_direct_import() {
    let p = Project::new();
    for (expr, code, offending) in [
        ("tag { times: 2 }", "KS_MISSING", "tag { times: 2 }"),
        ("tag { title: 'é', show: 1 }", "KS_TYPE", "1"),
        ("tag { title: 'é', times: 0 }", "KS_REFINEMENT", "0"),
        (
            "tag { title: 'é', title: 'x' }",
            "KS_DUPLICATE",
            "title: 'x'",
        ),
        ("tag { title: 'é', xyz: 2 }", "KS_LABEL", "xyz: 2"),
        (
            "tag { title: 'é', left: 'a', right: 'b' }",
            "KS_GROUP_CONFLICT",
            "right: 'b'",
        ),
        ("tag { title: 'é', show }", "KS_SYNTAX", "show"),
        ("tag { title: 'é', 'bad' }", "KS_SYNTAX", "'bad'"),
        ("missing { title: 'x' }", "KS_IMPORT", "missing"),
    ] {
        let source = format!("{IMPORT}echo {expr}");
        p.put("main.kscript", &source);
        let diag = p.invoke("check", &[], code);
        let start = source.rfind(offending).unwrap();
        assert_eq!(diag["start"], start, "{diag}");
        assert_eq!(diag["end"], start + offending.len(), "{diag}");
    }
    p.main("echo tag { title: 'x' }");
    p.put("badge.kscript", "fn block(title: string): string => title");
    p.invoke("check", &[], "KS_PRIVATE");
    p.put(
        "badge.kscript",
        "export fn other(title: string): string => title",
    );
    p.invoke("check", &[], "KS_CALL");
}

#[test]
fn block_completion_uses_checked_signatures_and_named_values_only() {
    let p = Project::new();
    p.main("echo tag { title: 'x' }");
    p.invoke("lock", &[], "");
    let before = "echo tag { title: 'é', ti";
    let answer = p.complete(&format!("{before}▏po: 3 }}"));
    assert_eq!(answer["items"], json!(["times"]));
    assert_eq!(answer["start"], IMPORT.len() + before.len() - 2);
    assert_eq!(answer["end"], IMPORT.len() + before.len() + 2);
    for (source, expected) in [
        ("echo tag { ti▏", json!(["title: ", "times: "])),
        ("echo tag { title: 'hi', sh▏", json!(["show: "])),
        (
            "echo tag { title: 'hi', left: 'x', ▏",
            json!(["times: ", "show: "]),
        ),
        (
            "echo tag { title: tag { title: 'x' }.title, t▏",
            json!(["times: "]),
        ),
        (
            "let result = tag { title: 'hi' }\necho result.vi▏",
            json!(["visible"]),
        ),
        (
            "let result = tag { title: 'hi' }\necho result->ren▏",
            json!(["render()"]),
        ),
        ("echo tag { title: 'x', not sh▏", json!([])),
        ("echo tag { title: 'ti▏", json!([])),
        ("echo tag { //ti▏", json!([])),
        ("echo tag { title: { ti▏", json!([])),
        ("echo missing { ti▏", json!([])),
        ("echo tag { title: ti▏", json!([])),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
    p.put("badge.kscript", &format!("{BADGE}\n// changed"));
    assert_eq!(p.complete("echo tag { ti▏")["items"], json!([]));
}

#[cfg(feature = "host")]
#[test]
fn a_block_cannot_lend_a_dependencies_host_grant() {
    let p = Project::new();
    for name in ["reader", "wrapper"] {
        fs::create_dir(p.0.join(name)).unwrap();
        let deps = if name == "wrapper" {
            json!({"acme/reader":{"shared":true}})
        } else {
            json!({})
        };
        p.put(
            &format!("{name}/kscript.json"),
            &json!({
                "schemaVersion":1,"kind":"library","name":format!("acme/{name}"),"version":"1.0.0",
                "exports":{".":"index.kscript"},"dependencies":deps
            })
            .to_string(),
        );
    }
    p.put(
        "kscript.json",
        &json!({"schemaVersion":1,"dependencies":{
            "acme/reader":{"path":"reader","host":["read"]},
            "acme/wrapper":{"path":"wrapper"}
        }})
        .to_string(),
    );
    p.put(
        "reader/index.kscript",
        "export fn block(file: string): string => hostRead(file)",
    );
    p.put(
        "wrapper/index.kscript",
        "import 'acme/reader' as read\nexport fn get(): string => read { file: 'sample' }",
    );
    p.put(
        "main.kscript",
        "import 'acme/wrapper' as wrapper\necho wrapper.get()",
    );
    p.invoke("lock", &[], "KS_GRANT");
    p.put(
        "main.kscript",
        "import 'acme/reader' as read\necho read { file: 'sample' }",
    );
    p.invoke("lock", &[], "");
    p.invoke("run", &["--locked"], "KS_GRANT");
    assert!(!p.standalone("denied").status.success());
}
