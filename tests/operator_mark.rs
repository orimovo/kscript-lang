//! `kscript db migrate` tells the provider that the operator runs a migration.
//! The host says so and nothing else can: not the shell, not a program, not
//! another package's command. A unit test of `program_command` says which
//! commands of the database package do.
#![cfg(all(unix, feature = "ide"))]

use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
};

const MARK: &str = "KSCRIPT_OPERATOR_MIGRATION";

// Writes down the mark it was started with, and answers each frame with nothing.
const PROVIDER: &str = r#"#!/bin/sh
echo "${KSCRIPT_OPERATOR_MIGRATION-unset}" >> marks
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    printf '\004\000\000\000\000\000\000\000'
done
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("kscript-mark-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tool")).unwrap();
        let project = Self(root.canonicalize().unwrap());
        let manifest = json!({"schemaVersion": 1,
            "dependencies": {"acme/tool": {"path": "tool", "host": ["service"]}}});
        project.put("kscript.json", &manifest.to_string());
        let tool = json!({"schemaVersion": 1, "kind": "library", "name": "acme/tool",
            "version": "1.0.0", "exports": {".": "index.kscript"},
            "commands": {"db": {"program": "command"}}});
        project.put("tool/kscript.json", &tool.to_string());
        project.put(
            "tool/index.kscript",
            "export fn ask(): any => hostService([\"sql.query\"])\n\
             export fn command(words: list<string>): map {\n    ask()\n    \
             return {text: \"asked\"}\n}\n",
        );
        project.put("main.kscript", "import \"acme/tool\" as tool\ntool.ask()\n");
        project.put("provider", PROVIDER);
        fs::set_permissions(
            project.0.join("provider"),
            fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        // A Mac scans a new script before its first start, for seconds when
        // busy, and a call of a program waits five. So it starts once here.
        let warm = Command::new(project.0.join("provider"))
            .current_dir(&project.0)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(warm.status.success(), "{warm:?}");
        fs::remove_file(project.0.join("marks")).unwrap();
        for flags in [&[][..], &["--env", "dev"]] {
            project.run(&[&["lock", "main.kscript"], flags].concat());
        }
        project
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    /// Runs the command in a shell that claims the mark for itself.
    fn run(&self, words: &[&str]) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(words)
            .current_dir(&self.0)
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            .env(MARK, "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success(), "{words:?} {output:?}");
    }

    /// The mark of each provider that the command started.
    fn marks(&self, words: &[&str]) -> Vec<String> {
        let marks = self.0.join("marks");
        let _ = fs::remove_file(&marks);
        let provider = self.0.join("provider");
        self.run(&[words, &["--service", provider.to_str().unwrap()]].concat());
        let text = fs::read_to_string(marks).unwrap();
        text.lines().map(str::to_owned).collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn neither_the_shell_nor_another_package_marks_a_provider() {
    let project = Project::new("commands");
    // Another package may have a command of the same name.
    for words in [
        &["db", "migrate"][..],
        &["db", "rollback"],
        &["run", "main.kscript"],
    ] {
        assert_eq!(project.marks(words), ["unset"], "{words:?}");
    }
}

#[test]
fn a_built_program_marks_no_provider() {
    let project = Project::new("built");
    let built = project.0.join("built");
    project.run(&["build", "main.kscript", "--out", built.to_str().unwrap()]);
    let output = Command::new(built)
        .args(["--service", project.0.join("provider").to_str().unwrap()])
        .current_dir(&project.0)
        .env(MARK, "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let marks = fs::read_to_string(project.0.join("marks")).unwrap();
    assert_eq!(marks, "unset\n");
}
