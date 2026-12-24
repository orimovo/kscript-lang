//! What a project command hands back is JSON for whoever called it. A hidden
//! value is never part of it: alone it is refused, in a list it is `null` and
//! in a record it is left out.
#![cfg(feature = "ide")]
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

const UNSHOWN: &str = "s3cret-zq9";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    /// An application with the command `greet`, whose library answers with `welcome`.
    fn new(label: &str, welcome: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("ks-command-results-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("local/src")).unwrap();
        let project = Self(root);
        let manifest = json!({"name":"acme/greet","version":"1.0.0","kind":"library","schemaVersion":1,
            "exports":{".":"src/index.kscript"},
            "commands":{"greet":{"option":"--user","file":"team.kscript","export":"lookup","handler":"welcome"}}});
        project.write("local/kscript.json", &manifest.to_string());
        project.write(
            "local/src/index.kscript",
            &format!(
                "export interface Member {{ name: string, token: hidden string }}\n\
                 export fn welcome(key: string, user: Member): {welcome}\n"
            ),
        );
        project.write(
            "team.kscript",
            &format!(
                "import 'acme/greet' as team\n\
                 export fn lookup(name: string): team.Member => {{name: name, token: '{UNSHOWN}'}}\n"
            ),
        );
        let added = project.run(&["lib", "add", "./local"]);
        assert!(added.get("result").is_some(), "{added}");
        project
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    /// The whole answer of the CLI, which holds nothing of the hidden value.
    fn run(&self, args: &[&str]) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        for stream in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(stream).contains(UNSHOWN),
                "{output:?}"
            );
        }
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

#[test]
fn a_command_cannot_hand_back_a_hidden_value() {
    for (label, welcome) in [
        ("alone", "any => user.token"),
        ("typed", "hidden string => user.token"),
    ] {
        let reply = Project::new(label, welcome).run(&["greet", "--user", "joan"]);
        assert_eq!(reply["diagnostics"][0]["code"], "KS_HIDDEN", "{reply}");
        assert!(reply.get("result").is_none(), "{reply}");
    }
}

#[test]
fn a_hidden_value_inside_a_command_result_is_left_out() {
    let inside = "map => {hello: user.name, token: user.token, all: [user.token, 1]}";
    let reply = Project::new("inside", inside).run(&["greet", "--user", "joan"]);
    assert_eq!(
        reply["result"],
        json!({"hello": "joan", "all": [null, 1]}),
        "{reply}"
    );
    let whole = Project::new("whole", "any => user").run(&["greet", "--user", "joan"]);
    assert_eq!(whole["result"], json!({"name": "joan"}), "{whole}");
}
