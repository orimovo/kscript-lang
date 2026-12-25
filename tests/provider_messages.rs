//! What a provider writes to its errors is for the person who runs a developer
//! command, never for CI, production or a program that runs.
#![cfg(all(unix, feature = "ide"))]

use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

// Says what the host told it, then answers each frame with one value.
const PROVIDER: &str = r#"#!/bin/sh
echo "told=${KSCRIPT_DEVELOPING:-no}" >&2
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    printf '\011\000\000\000\000\000\000\000\001\000\000\000v'
done
"#;

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("kscript-messages-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tool")).unwrap();
        let put = |name: &str, text: String| fs::write(root.join(name), text).unwrap();
        let manifest = json!({"schemaVersion": 1,
            "dependencies": {"acme/tool": {"path": "tool", "host": ["service"]}}});
        put("kscript.json", manifest.to_string());
        let tool = json!({"schemaVersion": 1, "kind": "library", "name": "acme/tool",
            "version": "1.0.0", "exports": {".": "index.kscript"},
            "commands": {"tool": {"program": "command"}}});
        put("tool/kscript.json", tool.to_string());
        put(
            "tool/index.kscript",
            "export fn ask(): any => hostService([\"sql.query\"])\n\
             export fn command(words: list<string>): map {\n    let reply = ask()\n    \
             return {text: \"done\"}\n}\n"
                .to_owned(),
        );
        put(
            "main.kscript",
            "import \"acme/tool\" as tool\nlet reply = tool.ask()\necho 1\n".to_owned(),
        );
        put("provider", PROVIDER.to_owned());
        fs::set_permissions(root.join("provider"), fs::Permissions::from_mode(0o700)).unwrap();
        Self(root.canonicalize().unwrap())
    }

    /// Whether it succeeded, and what the provider and the CLI said.
    fn run(&self, args: &[&str], shell: &[(&str, &str)]) -> (bool, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command.args(args).current_dir(&self.0);
        if args[0] != "lock" {
            command.arg("--service").arg(self.0.join("provider"));
        }
        let output = command
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            // The host decides this, not the shell.
            .env("KSCRIPT_DEVELOPING", "1")
            .envs(shell.iter().copied())
            .output()
            .unwrap();
        let said = [output.stdout, output.stderr].concat();
        (
            output.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_a_developer_command_shows_what_the_provider_says() {
    let project = Project::new();
    for flags in [&[][..], &["--env", "dev"]] {
        let (done, said) = project.run(&[&["lock", "main.kscript"], flags].concat(), &[]);
        assert!(done, "{said}");
    }
    let command = ["tool", "go"];
    let (done, said) = project.run(&command, &[]);
    assert!(done && said.contains("told=1"), "{said}");

    for shell in [("CI", "true"), ("KSCRIPT_ENV", "ci")] {
        let (done, said) = project.run(&command, &[shell]);
        assert!(done && !said.contains("told="), "{shell:?}: {said}");
    }
    // Production refuses the command, before any provider starts.
    let (done, said) = project.run(&command, &[("KSCRIPT_ENV", "prod")]);
    assert!(!done && !said.contains("told="), "{said}");
    // A program that runs is not a developer command.
    let (done, said) = project.run(&["run", "main.kscript"], &[]);
    assert!(done && !said.contains("told="), "{said}");
}
