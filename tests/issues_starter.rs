//! `kscript make app DIR --issues`: the files come from the installed library
//! catalogue, so a small one stands in for it here.
#![cfg(feature = "host")]

use crate::support;
use crate::support::{Catalogue, Package};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Work(PathBuf);
impl Work {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("issues-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    /// Runs `make app` against a catalogue with these starter files.
    fn make(&self, starter: &[(&str, Value)], args: &[&str]) -> Result<Value, String> {
        let library = Package::new("kscript/greeting", "0.1.0").file(
            "src/index.kscript",
            "export fn hello(): string => \"hello\"\n",
        );
        let mut data = Catalogue::new().add(library).document();
        for (name, text) in starter {
            data["files"][format!("_starter/issues/{name}")] = text.clone();
        }
        let catalogue = self.0.join("catalogue.json");
        fs::write(&catalogue, data.to_string()).unwrap();
        run(&self.0, &catalogue, &[&["make", "app"], args].concat())
    }

    /// What is in the folder besides the catalogue.
    fn entries(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count() - 1
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(dir: &Path, catalogue: &Path, args: &[&str]) -> Result<Value, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(dir)
        .env_remove("KSCRIPT_ENV")
        .env("KSCRIPT_CATALOG", catalogue)
        .args(args)
        .output()
        .unwrap();
    let mut data: Value = serde_json::from_slice(&output.stdout).unwrap();
    if output.status.success() {
        return Ok(data["result"].take());
    }
    Err(data["diagnostics"][0]["code"].as_str().unwrap().to_owned())
}

fn manifest(dependencies: Value) -> Value {
    json!({"schemaVersion": 1, "main": "main.kscript", "dependencies": dependencies,
        "http": {"referrerPolicy": ["same-origin"]}})
    .to_string()
    .into()
}

fn starter() -> Vec<(&'static str, Value)> {
    vec![
        (
            "kscript.json",
            manifest(json!({"kscript/greeting": {"path": "kscript-greeting", "service": true}})),
        ),
        (
            "main.kscript",
            "import \"kscript/greeting\" as greeting\necho greeting.hello()\n".into(),
        ),
        ("public/component.js", "export {};\n".into()),
    ]
}

#[test]
fn a_dry_run_lists_what_a_real_run_writes_and_writes_nothing() {
    let work = Work::new("listing");
    let listed = work
        .make(&starter(), &["tracker", "--issues", "--dry-run"])
        .unwrap();
    assert_eq!(work.entries(), 0);
    let made = work.make(&starter(), &["--issues", "tracker"]).unwrap();
    assert_eq!(listed["files"], made["files"]);
    assert_eq!(
        made["files"],
        json!([
            ".gitattributes",
            ".gitignore",
            ".vscode/extensions.json",
            "Makefile",
            "kscript-greeting/kscript.json",
            "kscript-greeting/src/index.kscript",
            "kscript.json",
            "kscript.lock",
            "main.kscript",
            "public/component.js"
        ])
    );
    let root = work.0.join("tracker");
    for file in made["files"].as_array().unwrap() {
        assert!(root.join(file.as_str().unwrap()).is_file(), "{file}");
    }
    // It names the grants the project needs and gives none.
    assert_eq!(made["grants"], json!(["--service", "--public"]));
    // It also shows what the manifest allows, which the new lock accepts.
    assert_eq!(made["delegated"]["service"], json!(["kscript/greeting"]));
    assert_eq!(made["delegated"]["listen"], json!([]));
    assert_eq!(made["http"], listed["http"]);
    assert_eq!(made["http"], json!({"referrerPolicy": ["same-origin"]}));
    let catalogue = work.0.join("catalogue.json");
    run(&root, &catalogue, &["check", "--locked"]).unwrap();

    // The same input gives the same project.
    let again = work.make(&starter(), &["second", "--issues"]).unwrap();
    assert_eq!(again["files"], made["files"]);
    for file in made["files"].as_array().unwrap() {
        let read = |dir: &str| fs::read(work.0.join(dir).join(file.as_str().unwrap())).unwrap();
        assert_eq!(read("tracker"), read("second"), "{file}");
    }
}

#[test]
fn an_existing_path_is_never_replaced() {
    let work = Work::new("existing");
    fs::create_dir(work.0.join("tracker")).unwrap();
    fs::write(work.0.join("tracker/kept.txt"), "kept").unwrap();
    for args in [
        &["tracker", "--issues"][..],
        &["tracker", "--issues", "--dry-run"],
    ] {
        assert_eq!(work.make(&starter(), args).unwrap_err(), "KS_CREATE");
    }
    let left = fs::read_dir(work.0.join("tracker")).unwrap().count();
    assert_eq!(left, 1);
}

#[test]
fn a_catalogue_cannot_choose_another_place_or_package() {
    let work = Work::new("hostile");
    // A catalogue without the starter.
    assert_eq!(
        work.make(&[], &["tracker", "--issues"]).unwrap_err(),
        "KS_CATALOG"
    );
    for name in [
        "../escape.js",
        "public/../../escape.js",
        "/escape.js",
        "public//x.js",
        "public\\x.js",
        ".env",
        "public/.hidden",
        "C:x",
        "x.",
        "kscript.lock",
        "kscript.dev.lock",
        "MAIN.kscript",
        "kscript-greeting/kscript.json",
        "",
    ] {
        let mut files = starter();
        files.push((name, "x".into()));
        for flags in [
            &["tracker", "--issues"][..],
            &["tracker", "--issues", "--dry-run"],
        ] {
            assert_eq!(
                work.make(&files, flags).unwrap_err(),
                "KS_CATALOG",
                "{name}"
            );
        }
        assert_eq!(work.entries(), 0, "{name}");
    }
    let mut files = starter();
    files.push(("notes.txt", json!(7)));
    assert_eq!(
        work.make(&files, &["tracker", "--issues"]).unwrap_err(),
        "KS_CATALOG"
    );
    for dependencies in [
        json!({"kscript/greeting": {"path": "../kscript-greeting"}}),
        json!({"kscript/greeting": {"path": "elsewhere"}}),
        json!({"acme/greeting": {"path": "kscript-greeting"}}),
        json!({"kscript/../greeting": {"path": "kscript-../greeting"}}),
        json!({"kscript/missing": {"path": "kscript-missing"}}),
        json!([]),
    ] {
        let mut files = starter();
        files[0].1 = manifest(dependencies.clone());
        assert_eq!(
            work.make(&files, &["tracker", "--issues"]).unwrap_err(),
            "KS_CATALOG",
            "{dependencies}"
        );
        assert_eq!(work.entries(), 0);
    }
    // A source that does not compile leaves nothing behind.
    let mut files = starter();
    files[1].1 = "echo missing\n".into();
    assert!(work.make(&files, &["tracker", "--issues"]).is_err());
    assert_eq!(work.entries(), 0);
}

#[test]
fn a_dry_run_has_a_starter_that_lists_its_files() {
    let work = Work::new("usage");
    for (args, code) in [
        (&["site", "--web", "--dry-run"][..], "KS_USAGE"),
        (&["site", "--dry-run"], "KS_USAGE"),
        (&["site", "--issues", "--web"], "KS_MAKE"),
    ] {
        assert_eq!(work.make(&starter(), args).unwrap_err(), code);
        assert_eq!(work.entries(), 0);
    }
    // The flags may stand in front of the directory.
    let shown = work.make(&starter(), &["--issues", "--dry-run", "site"]);
    assert_eq!(shown.unwrap()["dryRun"], true);
    assert_eq!(work.entries(), 0);
}

#[test]
fn the_released_issue_tracker_checks_and_tests_offline() {
    support::needs_released_catalogue!();
    let (path, data) = support::catalogue().unwrap();
    let work = Work::new("released");
    let made = run(&work.0, &path, &["make", "app", "tracker", "--issues"]).unwrap();
    // Its live components need no files of their own.
    let mut grants = vec!["--service"];
    grants.extend(
        data["files"]["_starter/issues/public/component.js"]
            .is_string()
            .then_some("--public"),
    );
    assert_eq!(made["grants"], json!(grants));
    let root = work.0.join("tracker");
    let none = work.0.join("none.json");
    run(&root, &none, &["check", "--locked"]).unwrap();
    if cfg!(feature = "testing") {
        assert_eq!(run(&root, &none, &["test"]).unwrap()["failed"], 0);
    }
}
