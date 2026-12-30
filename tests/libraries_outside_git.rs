//! `"commitLibraries": false`: git does not hold the installed libraries, and a
//! command brings back exactly the pinned bytes, or nothing.
#![cfg(all(feature = "ide", feature = "host"))]
use crate::support::{Catalogue, Package};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An installed catalogue with one version of two libraries, and the signed
/// index beside it that names its release.
fn catalogue(project: &Path, version: &str, tag: &str) -> PathBuf {
    let library = |name: &str| {
        Package::new(name, version).file(
            "src/index.kscript",
            &format!("export fn made(): string => \"{name} {version}\"\n"),
        )
    };
    let document = Catalogue::new()
        .add(library("kscript/probe"))
        .add(library("kscript/other"))
        .document()
        .to_string();
    let dir = project.join(format!("installed-{version}"));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kscript-libraries-v1.json");
    fs::write(&path, &document).unwrap();
    let index = json!({"tag": tag,
        "sha256": {"kscript-libraries-v1.json": format!("{:x}", Sha256::digest(&document))}});
    fs::write(dir.join("kscript-registry-v1.json"), index.to_string()).unwrap();
    path
}

const MAIN: &str = "import \"kscript/probe\" as probe\nimport \"kscript/other\" as other\n\
    echo probe.made() + \", \" + other.made()\n";

impl Project {
    /// A project as it is today: both libraries added and committed.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-outside-{}-{next}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir_all(root.join("app")).unwrap();
        let project = Self(root);
        project.write("kscript.json", "{\n  \"schemaVersion\": 1\n}\n");
        project.write("main.kscript", MAIN);
        catalogue(&project.0, "1.0.0", "catalog/7.1");
        catalogue(&project.0, "2.0.0", "catalog/8.1");
        project.ok("1.0.0", &["lib", "add", "kscript/probe"]);
        project.ok("1.0.0", &["lib", "add", "kscript/other"]);
        project
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.join("app").join(file)
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.path(file), text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).unwrap()
    }

    fn command(&self, release: &str, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        let installed = self.0.join(format!("installed-{release}"));
        command
            .current_dir(self.0.join("app"))
            .env_remove("KSCRIPT_ENV")
            .env_remove("CI")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env(
                "KSCRIPT_CATALOG",
                installed.join("kscript-libraries-v1.json"),
            )
            // No test downloads.
            .env("KSCRIPT_NO_DOWNLOADS", "1")
            .args(args)
            .arg("--json");
        command
    }

    fn run(&self, release: &str, args: &[&str]) -> Output {
        self.command(release, args).output().unwrap()
    }

    fn ok(&self, release: &str, args: &[&str]) -> Value {
        let out = self.run(release, args);
        assert!(out.status.success(), "{args:?} {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// The first diagnostic of a command that fails.
    fn fails(&self, release: &str, args: &[&str]) -> Value {
        let out = self.run(release, args);
        assert!(!out.status.success(), "{args:?} {out:?}");
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        reply["diagnostics"][0].clone()
    }

    fn switch_off(&self) {
        let text = self.read("kscript.json");
        self.write(
            "kscript.json",
            &text.replacen('{', "{\n  \"commitLibraries\": false,", 1),
        );
    }

    fn delete(&self) {
        for name in ["kscript-probe", "kscript-other"] {
            fs::remove_dir_all(self.path("libraries").join(name)).unwrap();
        }
    }

    fn there(&self, name: &str) -> bool {
        self.path("libraries").join(name).exists()
    }
}

#[test]
fn the_default_stays_as_it_was() {
    let project = Project::new();
    project.ok("1.0.0", &["lib", "get"]);
    assert!(!project.read("kscript.json").contains("catalog"));
    assert!(!project.path("libraries/.gitignore").exists());
    project.delete();
    // Nothing comes back by itself.
    project.fails("1.0.0", &["run", "main.kscript"]);
    assert!(!project.there("kscript-probe"));
}

#[test]
fn switching_off_names_the_release_ignores_the_folders_and_keeps_the_lock() {
    let project = Project::new();
    project.ok("1.0.0", &["lock", "main.kscript"]);
    let lock = project.read("kscript.lock");
    fs::create_dir_all(project.path("libraries/mine/src")).unwrap();
    project.write(".gitignore", "secret\n");
    project.switch_off();
    let out = project.run("1.0.0", &["lib", "get"]);
    assert!(out.status.success(), "{out:?}");
    let told = String::from_utf8(out.stderr).unwrap();
    assert!(
        told.contains("git rm -r --cached libraries/kscript-other libraries/kscript-probe"),
        "{told}"
    );
    let manifest = project.read("kscript.json");
    assert_eq!(
        manifest.matches("\"catalog\": \"catalog/7.1\"").count(),
        2,
        "{manifest}"
    );
    let ignored = project.read("libraries/.gitignore");
    for line in ["/kscript-other/", "/kscript-probe/"] {
        assert!(ignored.lines().any(|have| have == line), "{ignored}");
    }
    assert!(!ignored.contains("mine"));
    assert_eq!(project.read(".gitignore"), "secret\n");
    // The setting is part of the manifest and the release is not.
    let locked = project.fails("1.0.0", &["run", "main.kscript", "--locked"]);
    assert_eq!(locked["code"], "KS_LOCK_DRIFT");
    project.write("kscript.lock", &lock);
    project.ok("1.0.0", &["lock", "main.kscript"]);
    let after = project.read("kscript.lock");
    let text = manifest.replace(", \"catalog\": \"catalog/7.1\"", "");
    project.write("kscript.json", &text);
    project.ok("1.0.0", &["run", "main.kscript", "--locked"]);
    assert_eq!(project.read("kscript.lock"), after);

    // Back again: our file goes.
    let text = project
        .read("kscript.json")
        .replace("\n  \"commitLibraries\": false,", "");
    project.write("kscript.json", &text);
    project.ok("1.0.0", &["lib", "get"]);
    assert!(!project.path("libraries/.gitignore").exists());
}

#[test]
fn a_run_brings_back_the_pinned_bytes_and_changes_no_file_of_yours() {
    let project = Project::new();
    project.switch_off();
    project.ok("1.0.0", &["lib", "get"]);
    project.ok("1.0.0", &["lock", "main.kscript"]);
    let (manifest, lock) = (project.read("kscript.json"), project.read("kscript.lock"));
    for args in [
        &["run", "main.kscript", "--locked"][..],
        &["check", "main.kscript"],
        &["build", "main.kscript", "--out", "made", "--locked"],
    ] {
        project.delete();
        fs::remove_file(project.path("libraries/.gitignore")).unwrap();
        project.ok("1.0.0", args);
        assert!(
            project.there("kscript-probe") && project.there("kscript-other"),
            "{args:?}"
        );
        assert!(project.path("libraries/.gitignore").exists(), "{args:?}");
        assert!(!project.there(".change"));
    }
    assert_eq!(project.read("kscript.json"), manifest);
    assert_eq!(project.read("kscript.lock"), lock);
}

#[test]
fn a_release_that_is_not_installed_is_all_or_nothing() {
    let project = Project::new();
    project.switch_off();
    project.ok("1.0.0", &["lib", "get"]);
    project.delete();
    // A newer KScript is installed now, and this test cannot download.
    for args in [&["run", "main.kscript"][..], &["lib", "get"]] {
        let failed = project.fails("2.0.0", args);
        assert_eq!(failed["code"], "KS_CATALOG", "{failed}");
        assert_eq!(failed["release"], "catalog/7.1");
        assert!(!project.there("kscript-probe") && !project.there("kscript-other"));
        assert!(!project.there(".change"));
    }
}

#[test]
fn a_project_without_a_release_names_every_library_that_must_move() {
    let project = Project::new();
    project.switch_off();
    // The newer release has other bytes, so no release is known.
    let got = project.ok("2.0.0", &["lib", "get"]);
    assert_eq!(
        got["result"]["notDownloadable"],
        json!(["kscript/other", "kscript/probe"])
    );
    project.delete();
    let failed = project.fails("2.0.0", &["run", "main.kscript"]);
    assert_eq!(
        failed["packages"],
        json!(["kscript/other", "kscript/probe"])
    );
    assert!(
        failed["help"]
            .as_str()
            .unwrap()
            .contains("kscript lib update kscript/other kscript/probe"),
        "{failed}"
    );
    project.ok(
        "2.0.0",
        &["lib", "update", "kscript/other", "kscript/probe"],
    );
    let manifest = project.read("kscript.json");
    assert_eq!(
        manifest.matches("\"catalog\": \"catalog/8.1\"").count(),
        2,
        "{manifest}"
    );
    project.delete();
    project.ok("2.0.0", &["run", "main.kscript"]);
}

#[test]
fn ci_and_locked_write_no_release() {
    let project = Project::new();
    project.switch_off();
    let before = project.read("kscript.json");
    project.ok("1.0.0", &["lib", "get", "--locked"]);
    assert_eq!(project.read("kscript.json"), before);
    let out = project
        .command("1.0.0", &["lib", "get"])
        .env("CI", "true")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(project.read("kscript.json"), before);
}

#[test]
fn a_changed_library_is_never_written_over() {
    let project = Project::new();
    project.switch_off();
    project.ok("1.0.0", &["lib", "get"]);
    let source = "libraries/kscript-probe/src/index.kscript";
    project.write(source, "export fn made(): string => \"mine\"\n");
    let failed = project.fails("1.0.0", &["run", "main.kscript"]);
    assert_eq!(failed["code"], "KS_LOCK_DRIFT");
    let help = failed["help"].as_str().unwrap();
    assert!(help.contains("is lost with the folder"), "{help}");
    assert!(
        help.find("Copy").unwrap() < help.find("delete").unwrap(),
        "{help}"
    );
    project.run("1.0.0", &["lib", "get"]);
    assert!(project.read(source).contains("mine"));
}

#[test]
fn a_gitignore_of_yours_is_left_alone() {
    let project = Project::new();
    project.switch_off();
    project.write("libraries/.gitignore", "# mine\n/kscript-probe/\n");
    let out = project.run("1.0.0", &["lib", "get"]);
    let told = String::from_utf8(out.stderr).unwrap();
    assert!(told.contains("Add to it: /kscript-other/"), "{told}");
    assert_eq!(
        project.read("libraries/.gitignore"),
        "# mine\n/kscript-probe/\n"
    );
}

#[test]
fn two_commands_at_once_both_succeed() {
    let project = Project::new();
    project.switch_off();
    project.ok("1.0.0", &["lib", "get"]);
    for _ in 0..5 {
        project.delete();
        let spawn = || {
            project
                .command("1.0.0", &["check", "main.kscript"])
                .spawn()
                .unwrap()
        };
        for child in [spawn(), spawn(), spawn()] {
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{out:?}");
        }
        assert!(project.there("kscript-probe") && !project.there(".change"));
    }
}

#[test]
fn only_a_boolean_in_an_application_and_a_release_tag_in_a_pin() {
    let project = Project::new();
    let good = project.read("kscript.json");
    project.write(
        "kscript.json",
        &good.replacen('{', "{\"commitLibraries\": \"no\",", 1),
    );
    assert_eq!(
        project.fails("1.0.0", &["check", "main.kscript"])["code"],
        "KS_MANIFEST"
    );
    for tag in ["latest", "catalog/1", "catalog/01.1", "catalog/1.1/x"] {
        let next = good.replacen(
            "\"sourceSha256\"",
            &format!("\"catalog\": \"{tag}\", \"sourceSha256\""),
            1,
        );
        project.write("kscript.json", &next);
        let failed = project.fails("1.0.0", &["check", "main.kscript"]);
        assert_eq!(failed["code"], "KS_MANIFEST", "{tag}");
    }
}
