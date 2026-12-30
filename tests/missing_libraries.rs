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

#[cfg(unix)]
#[test]
fn a_linked_folder_on_the_way_is_still_refused_as_a_link() {
    let project = Project::new();
    let libraries = project.0.join("libraries");
    fs::rename(&libraries, project.0.join("elsewhere")).unwrap();
    fs::create_dir(project.0.join("empty")).unwrap();
    std::os::unix::fs::symlink(project.0.join("empty"), &libraries).unwrap();
    let failed = project.reply(&["run", "main.kscript"])["diagnostics"][0].clone();
    assert_eq!(failed["code"], "KS_IMPORT_PATH", "{failed}");
}

#[test]
fn the_help_quotes_your_paths_and_names_a_few() {
    let project = Project::new();
    let mut manifest = json!({"schemaVersion":1,"dependencies":{}});
    let odd = "own/a \u{202e}; rm -rf";
    manifest["dependencies"]["acme/odd"] = json!({"path":odd});
    let mut main = "import \"acme/odd\" as odd\n".to_owned();
    for at in 0..8 {
        manifest["dependencies"][format!("acme/gone{at}")] = json!({"path":format!("own/{at}")});
        main.push_str(&format!("import \"acme/gone{at}\" as gone{at}\n"));
    }
    fs::remove_file(project.0.join("kscript.libs.lock")).unwrap();
    fs::write(project.0.join("kscript.json"), manifest.to_string()).unwrap();
    fs::write(project.0.join("main.kscript"), main).unwrap();
    let failed = project.reply(&["run", "main.kscript"])["diagnostics"][0].clone();
    assert_eq!(failed["packages"].as_array().unwrap().len(), 9, "{failed}");
    let help = failed["help"].as_str().unwrap();
    assert!(!help.contains('\u{202e}'), "{help}");
    assert!(
        help.contains("\"own/0\"") && help.contains("and 6 more"),
        "{help}"
    );
}

#[cfg(feature = "host")]
#[test]
fn offline_is_a_word_of_the_command_and_lib_get_takes_locked() {
    let project = Project::new();
    for args in [
        &["run", "main.kscript", "--offline"][..],
        &["--offline", "check", "main.kscript"],
        &["lib", "get", "--offline", "--locked"],
    ] {
        project.ok(args);
    }
    let lock = project.0.join("kscript.libs.lock");
    fs::remove_file(&lock).unwrap();
    project.ok(&["lib", "get", "--locked"]);
    assert!(!lock.exists());
}
