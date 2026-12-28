//! The host writes marks in front of the frames that it sends to a service. A
//! frame that a program starts with one of them is refused.
#![cfg(all(unix, feature = "ide"))]

use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

// Answers each frame with nothing, and writes down that it was asked.
const PROVIDER: &str = r#"#!/bin/sh
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    echo frame >> frames
    printf '\004\000\000\000\000\000\000\000'
done
"#;

const TOOL: &str = r#"
export fn call(fields: list<string>): any => hostService(fields)
export fn read(fields: list<string>): any => hostServiceRead(fields)
export fn bytes(fields: list<string>): any => hostServiceBytes(fields, "x"->toBytes())
export fn save(fields: list<string>): any => hostServiceSave(fields, "new.bin", 5s)
export fn replace(fields: list<string>): any => hostServiceReplace(fields, "old.bin", 5s)
"#;

const CALLS: [&str; 5] = ["call", "read", "bytes", "save", "replace"];
const FLAGS: [&str; 4] = ["--write", "out", "--edit", "out"];

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("kscript-marks-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tool")).unwrap();
        fs::create_dir_all(root.join("sql")).unwrap();
        fs::create_dir_all(root.join("out")).unwrap();
        let project = Self(root.canonicalize().unwrap());
        for (folder, id, code) in [
            ("tool", "acme/tool", TOOL),
            ("sql", "kscript/sql", "export fn one(): int => 1\n"),
        ] {
            let manifest = json!({"schemaVersion": 1, "kind": "library", "name": id,
                "version": "1.0.0", "exports": {".": "index.kscript"}});
            project.put(&format!("{folder}/kscript.json"), &manifest.to_string());
            project.put(&format!("{folder}/index.kscript"), code);
        }
        let manifest = json!({"schemaVersion": 1, "dependencies": {
            "kscript/sql": {"path": "sql", "service": true, "databases": ["reports"]},
            "acme/tool": {"path": "tool", "host": ["service", "write", "edit"]}}});
        project.put("kscript.json", &manifest.to_string());
        project.put("out/old.bin", "old");
        project.put("provider", PROVIDER);
        let mode = fs::Permissions::from_mode(0o700);
        fs::set_permissions(project.0.join("provider"), mode).unwrap();
        // A Mac scans a new script before its first start.
        let warm = Command::new(project.0.join("provider"))
            .current_dir(&project.0)
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert!(warm.success());
        project.main("");
        let locked = project.kscript(&["lock", "main.kscript"]);
        assert!(locked.status.success(), "{locked:?}");
        project
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn main(&self, body: &str) {
        self.put(
            "main.kscript",
            &format!("import \"kscript/sql\" as sql\nimport \"acme/tool\" as tool\n{body}\n"),
        );
    }

    fn kscript(&self, words: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(words)
            .current_dir(&self.0)
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            .output()
            .unwrap()
    }

    /// The flags of a run: the service by its full path, and two folders.
    fn flags(&self) -> Vec<String> {
        let service = self.0.join("provider").display().to_string();
        ["--service".to_owned(), service]
            .into_iter()
            .chain(FLAGS.map(str::to_owned))
            .collect()
    }

    fn refused(&self, call: &str, output: Output, what: &str) {
        // A read says that the frame is none.
        let code = if call == "read" {
            "KS_READ_ONLY"
        } else {
            "KS_GRANT"
        };
        let said = [&output.stdout[..], &output.stderr[..]].concat();
        let said = String::from_utf8_lossy(&said);
        assert!(!output.status.success(), "{what}: {said}");
        assert!(said.contains(code), "{what}: {said}");
        assert!(!self.0.join("frames").exists(), "{what}: {said}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn frames() -> Vec<String> {
    let mut all = Vec::new();
    for mark in ["read", "held", "within", "stream"] {
        // A listed database and one that is not.
        for name in ["reports", "secret"] {
            all.push(format!(
                r#""{mark}", "sql.on", "{name}", "sql.query", "SELECT 1", "0""#
            ));
        }
        all.push(format!(r#""{mark}", "sql.query", "SELECT 1", "0""#));
    }
    all
}

#[test]
fn no_service_call_takes_a_mark_that_a_program_writes() {
    let project = Project::new("calls");
    for call in CALLS {
        for frame in frames() {
            let body = format!("tool.{call}([{frame}])");
            project.main(&body);
            let flags = project.flags();
            let mut words = vec!["run", "main.kscript"];
            words.extend(flags.iter().map(String::as_str));
            project.refused(call, project.kscript(&words), &body);
        }
    }
    // The same call without a mark reaches the service.
    project.main(r#"tool.call(["sql.on", "reports", "sql.query", "SELECT 1", "0"])"#);
    let flags = project.flags();
    let mut words = vec!["run", "main.kscript"];
    words.extend(flags.iter().map(String::as_str));
    let output = project.kscript(&words);
    assert!(output.status.success(), "{output:?}");
    assert!(project.0.join("frames").exists());
}

#[test]
fn a_built_program_refuses_them_too() {
    let project = Project::new("built");
    for (at, call) in CALLS.into_iter().enumerate() {
        let body = format!(r#"tool.{call}(["read", "sql.on", "secret", "sql.query"])"#);
        project.main(&body);
        let name = format!("app{at}");
        let built = project.kscript(&["build", "main.kscript", "--out", &name]);
        assert!(built.status.success(), "{built:?}");
        let output = Command::new(project.0.join(&name))
            .args(project.flags())
            .current_dir(&project.0)
            .output()
            .unwrap();
        project.refused(call, output, &body);
    }
}
