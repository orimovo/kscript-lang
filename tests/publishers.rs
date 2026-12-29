//! The command with a package from GitHub in the project. What the compiler
//! refuses is in `src/modules/publisher/tests.rs`.
#![cfg(all(feature = "host", feature = "ide"))]
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, process::Command};

const FOLDER: &str = "libraries/acme.slugs";
const ENTRY: &str = "/// @example wrong\n/// assert(1 == 2)\nexport fn make(): string => 'a-b'\n";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hex(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

impl Project {
    fn new(name: &str, commands: Option<Value>) -> Self {
        let name = format!("ks-publishers-{name}-{}", std::process::id());
        let project = Self(std::env::temp_dir().canonicalize().unwrap().join(name));
        let mut library = json!({"schemaVersion":1,"name":"acme/slugs","kind":"library",
            "version":"1.2.0","exports":{".":"src/index.kscript"}});
        if let Some(commands) = commands {
            library["commands"] = commands;
        }
        let library = library.to_string();
        let sha256 = hex(&(hex(&library) + &hex(ENTRY)));
        let line = json!({"version":"1.2.0","commit":"a".repeat(40),"sha256":sha256});
        project.put(&format!("{FOLDER}/kscript.json"), &library);
        project.put(&format!("{FOLDER}/src/index.kscript"), ENTRY);
        let app = json!({"schemaVersion":1,"dependencies":{"acme/slugs":line}});
        project.put("kscript.json", &app.to_string());
        project
    }

    fn put(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn run(&self, args: &[&str]) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    fn removed(&self) -> Value {
        let reply = self.run(&["lib", "remove", "acme/slugs"]);
        let reply: Value = serde_json::from_str(&reply).unwrap();
        reply["result"]["removed"][0].clone()
    }
}

#[test]
fn help_does_not_list_its_command() {
    let commands = json!({"slug":{"program":"make"}});
    let project = Project::new("help", Some(commands));
    assert!(!project.run(&["help"]).contains("acme/slugs"));
    // The project's own library with the same manifest is listed.
    let own = json!({"schemaVersion":1,"dependencies":{"acme/slugs":{"path":FOLDER}}});
    project.put("kscript.json", &own.to_string());
    assert!(project.run(&["help"]).contains("acme/slugs"));
}

// A folder without its line is the project's own: its examples would run with
// the project's tests, and `kscript fmt` would rewrite it.
#[test]
fn removing_it_takes_its_folder_too() {
    let project = Project::new("remove", None);
    let removed = project.removed();
    assert_eq!(removed["package"], "acme/slugs");
    assert!(removed.get("left").is_none(), "{removed}");
    assert!(!project.0.join(FOLDER).exists());
}

// `lib add` writes it too, and would not take a folder that is there.
#[test]
fn removing_it_takes_its_licence_too() {
    let project = Project::new("licence", None);
    project.put(&format!("{FOLDER}/LICENSE"), "Yours to use\n");
    assert!(project.removed().get("left").is_none());
    assert!(!project.0.join(FOLDER).exists());
}

#[test]
fn removing_it_leaves_and_names_a_folder_that_was_changed() {
    let project = Project::new("changed", None);
    project.put(&format!("{FOLDER}/src/index.kscript"), "echo 1\n");
    assert_eq!(project.removed()["left"], FOLDER);
    assert!(project.0.join(FOLDER).join("src/index.kscript").exists());

    // A file that is not the package's stays, and so does its folder.
    let project = Project::new("beside", None);
    project.put(&format!("{FOLDER}/notes.md"), "mine");
    assert_eq!(project.removed()["left"], FOLDER);
    assert!(project.0.join(FOLDER).join("notes.md").exists());
}
