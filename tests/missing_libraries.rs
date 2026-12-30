//! A library that is not in its folder: one error names every such library and
//! the command that brings them back.
#![cfg(feature = "ide")]
use crate::support::{Catalogue, Package};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf, PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-missing-{}-{next}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir_all(&root).unwrap();
        let library = |name: &str| {
            Package::new(name, "1.0.0").file("src/index.kscript", "export fn made(): int => 1\n")
        };
        let catalogue = Catalogue::new()
            .add(library("kscript/probe"))
            .add(library("kscript/other"))
            .build();
        fs::write(root.join("kscript.json"), "{\"schemaVersion\":1}\n").unwrap();
        fs::write(
            root.join("main.kscript"),
            "import \"kscript/probe\" as probe\necho probe.made()\n",
        )
        .unwrap();
        let project = Self(root, catalogue);
        project.ok(&["lib", "add", "kscript/probe"]);
        project.ok(&["lib", "add", "kscript/other"]);
        project
    }

    fn reply(&self, args: &[&str]) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("KSCRIPT_CATALOG", &self.1)
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn ok(&self, args: &[&str]) {
        let reply = self.reply(args);
        assert_eq!(reply["diagnostics"], Value::Null, "{args:?} {reply}");
    }

    fn lose(&self, name: &str) {
        fs::remove_dir_all(self.0.join("libraries").join(name)).unwrap();
    }
}

#[test]
fn one_error_names_every_missing_library_and_the_command_that_brings_them_back() {
    let project = Project::new();
    project.lose("kscript-probe");
    project.lose("kscript-other");
    for args in [&["run", "main.kscript"], &["check", "main.kscript"]] {
        let failed = project.reply(args)["diagnostics"][0].clone();
        assert_eq!(failed["code"], "KS_LIBRARY_MISSING", "{failed}");
        assert_eq!(
            failed["packages"],
            json!(["kscript/other", "kscript/probe"])
        );
        let help = failed["help"].as_str().unwrap();
        let command = "kscript lib update kscript/other kscript/probe";
        assert!(help.contains(command), "{help}");
    }
    project.ok(&["lib", "update", "kscript/other", "kscript/probe"]);
    project.ok(&["run", "main.kscript"]);
}

#[test]
fn a_library_of_your_own_comes_back_from_git() {
    let project = Project::new();
    let own = project.0.join("libraries/mine");
    Package::new("acme/mine", "1.0.0")
        .file("src/index.kscript", "export fn made(): int => 2\n")
        .write_to(&own);
    project.ok(&["lib", "add", "./libraries/mine"]);
    fs::write(
        project.0.join("main.kscript"),
        "import \"acme/mine\" as mine\necho mine.made()\n",
    )
    .unwrap();
    fs::remove_dir_all(&own).unwrap();
    let failed = project.reply(&["run", "main.kscript"])["diagnostics"][0].clone();
    assert_eq!(failed["packages"], json!(["acme/mine"]), "{failed}");
    let help = failed["help"].as_str().unwrap();
    assert!(
        help.contains("libraries/mine") && !help.contains("lib update"),
        "{help}"
    );
}
