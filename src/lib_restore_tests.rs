//! The restore with a release that only this test has. No test downloads.
use super::*;
use std::{cell::Cell, sync::atomic::AtomicUsize};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const TAG: &str = "catalog/3.1";

fn source(name: &str) -> String {
    format!("export fn made(): string => \"{name}\"\n")
}

fn library(name: &str) -> String {
    json!({"schemaVersion":1,"name":format!("kscript/{name}"),"kind":"library",
        "version":"1.0.0","exports":{".":"src/index.kscript"}})
    .to_string()
}

/// The catalogue of a release that holds both libraries.
fn release() -> Value {
    let mut files = json!({});
    for name in ["restore-a", "restore-b"] {
        files[format!("kscript-{name}/kscript.json")] = json!(library(name));
        files[format!("kscript-{name}/src/index.kscript")] = json!(source(name));
    }
    json!({"schemaVersion":1,"files":files})
}

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-restore-{}-{next}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir_all(&root).unwrap();
        let mut dependencies = json!({});
        for name in ["restore-a", "restore-b"] {
            dependencies[format!("kscript/{name}")] = json!({
                "path": format!("libraries/kscript-{name}"),
                "pin": {"version":"1.0.0","sourceSha256":digest(&source(name)),
                    "manifestSha256":digest(&library(name)),"catalog":TAG}
            });
        }
        let manifest =
            json!({"schemaVersion":1,"commitLibraries":false,"dependencies":dependencies});
        fs::write(root.join(MANIFEST), canonical(&manifest)).unwrap();
        Self(root)
    }

    fn restore(&self, fetch: Fetch) -> Result<()> {
        download(&self.0, &Labels::new(), fetch)
    }

    fn nothing_arrived(&self) -> bool {
        !self.0.join("libraries").exists()
    }
}

fn canonical(data: &Value) -> String {
    format!("{data:#}\n")
}

#[test]
fn a_release_is_read_once_and_a_complete_folder_reads_nothing() {
    let project = Project::new();
    let asked = Cell::new(0);
    let fetch = |tag: &str| {
        assert_eq!(tag, TAG);
        asked.set(asked.get() + 1);
        Ok(release())
    };
    let manifest = fs::read_to_string(project.0.join(MANIFEST)).unwrap();
    project.restore(&fetch).unwrap();
    project.restore(&fetch).unwrap();
    assert_eq!(asked.get(), 1);
    let entry = "libraries/kscript-restore-b/src/index.kscript";
    assert_eq!(
        fs::read_to_string(project.0.join(entry)).unwrap(),
        source("restore-b")
    );
    assert_eq!(
        fs::read_to_string(project.0.join(MANIFEST)).unwrap(),
        manifest
    );
    assert!(!project.0.join("libraries/.change").exists());
}

#[test]
fn other_bytes_for_one_library_bring_none() {
    for (key, value) in [
        (
            "kscript-restore-b/src/index.kscript",
            json!("export fn made(): string => \"x\"\n"),
        ),
        (
            "kscript-restore-b/kscript.json",
            json!(library("restore-a")),
        ),
        ("kscript-restore-b/src/index.kscript", Value::Null),
    ] {
        let project = Project::new();
        let mut other = release();
        other["files"][key] = value;
        let failed = project.restore(&|_| Ok(other.clone())).unwrap_err();
        assert_eq!(failed["code"], "KS_LOCK_DRIFT", "{key}");
        assert_eq!(failed["package"], "kscript/restore-b");
        assert!(project.nothing_arrived(), "{key}");
    }
}

#[test]
fn a_download_that_fails_leaves_nothing() {
    let project = Project::new();
    let failed = project
        .restore(&|_| Err(error("KS_CATALOG_SIGNATURE", "no")))
        .unwrap_err();
    assert_eq!(failed["code"], "KS_CATALOG_SIGNATURE");
    assert_eq!(failed["release"], TAG);
    assert!(project.nothing_arrived());
}

#[test]
fn what_stands_in_a_folder_stays() {
    let project = Project::new();
    let mine = project.0.join("libraries/kscript-restore-a");
    fs::create_dir_all(&mine).unwrap();
    fs::write(mine.join("note"), "mine").unwrap();
    project.restore(&|_| Ok(release())).unwrap();
    assert_eq!(fs::read_to_string(mine.join("note")).unwrap(), "mine");
    assert!(project.0.join("libraries/kscript-restore-b").is_dir());
    assert!(!mine.join("kscript.json").exists());
}

#[test]
fn a_folder_that_kscript_did_not_install_to_is_not_downloaded() {
    let project = Project::new();
    let path = project.0.join(MANIFEST);
    let text = fs::read_to_string(&path).unwrap();
    let text = text.replace("libraries/kscript-restore-", "vendor/");
    fs::write(&path, text).unwrap();
    project.restore(&|_| panic!("nothing to download")).unwrap();
    assert!(project.nothing_arrived() && !project.0.join("vendor").exists());
}
