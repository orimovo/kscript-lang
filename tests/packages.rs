use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const WHY: &[&str] = &["--why", "acme/pricing"];
const ENTRY: &str = "shop/vendor/index.kscript";
const HELPER: &str = "shop/vendor/helper.kscript";
const MANIFEST: &str = "shop/vendor/kscript.json";

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-packages-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(root.join("shop/vendor")).unwrap();
        let write = |path: &str, data: &str| fs::write(root.join(path), data).unwrap();
        write(
            "kscript.json",
            r#"{"schemaVersion":1,"name":"acme/app","dependencies":{"acme/shop":{"path":"shop"},"acme/unused":{"path":"unused"}}}"#,
        );
        // Source order favours zeta. A depth-first walk by alias favours
        // alpha. The shortest path with an alphabetical tie-break uses beta.
        write(
            "main.kscript",
            r#"import "./last.kscript" as zeta
import "./long.kscript" as alpha
import "./first.kscript" as beta
throw Unexpected 'Entry executed'"#,
        );
        write("long.kscript", r#"import "./first.kscript" as first"#);
        for path in ["first.kscript", "last.kscript"] {
            write(path, r#"import "acme/shop" as shop"#);
        }
        write(
            "shop/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/shop","kind":"library","version":"1.0.0","exports":{".":"index.kscript"},"dependencies":{"acme/pricing":{"path":"vendor"}}}"#,
        );
        write("shop/index.kscript", r#"import "acme/pricing" as rates"#);
        write(
            MANIFEST,
            r#"{"schemaVersion":1,"name":"acme/pricing","kind":"library","version":"1.2.3","exports":{".":"index.kscript"}}"#,
        );
        write(
            ENTRY,
            "import \"./helper.kscript\" as helper\nexport fn total() => helper.value()",
        );
        write(HELPER, "export fn value() => 42");
        Self(root)
    }

    fn invoke(&self, command: &str, args: &[&str], status: i32) -> Vec<u8> {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .args([command, "main.kscript"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        out.stdout
    }

    fn lock(&self) -> Value {
        serde_json::from_slice::<Value>(&self.invoke("lock", &[], 0)).unwrap()["result"].take()
    }

    fn fails(&self, args: &[&str], expected: &str) {
        let err: Value = serde_json::from_slice(&self.invoke("tree", args, 3)).unwrap();
        assert_eq!(err["diagnostics"][0]["code"], expected, "{err}");
        assert!(err.get("result").is_none());
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn locked_explanation_is_reproducible_across_checkouts() {
    let project = Project::new();
    let lock = project.lock();
    let files = &lock["files"];
    let bytes = project.invoke("tree", WHY, 0);
    let other = Project::new();
    fs::copy(project.0.join("kscript.lock"), other.0.join("kscript.lock")).unwrap();
    assert_eq!(
        bytes,
        other.invoke("tree", &["--why", "acme/pricing", "--locked", "--json"], 0)
    );
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        answer,
        json!({"schemaVersion":1, "result":{
            "package":"acme/pricing", "version":"1.2.3", "origin":"local",
            "entry":ENTRY, "effectiveGrants":[],
            "manifestSha256":files[ENTRY]["manifest"]["sha256"],
            "sourceSha256":{(ENTRY):files[ENTRY]["sha256"], (HELPER):files[HELPER]["sha256"]},
            "chain":[
                {"from":"main.kscript","alias":"beta","to":"first.kscript","package":"acme/app"},
                {"from":"first.kscript","alias":"shop","to":"shop/index.kscript","package":"acme/shop"},
                {"from":"shop/index.kscript","alias":"rates","to":ENTRY,"package":"acme/pricing"}
            ]
        }})
    );
}

#[test]
fn explanation_checks_the_entire_graph_and_never_refreshes_the_lock() {
    let project = Project::new();
    project.fails(WHY, "KS_LOCK_MISSING");
    let path = project.0.join("kscript.lock");
    assert!(!path.exists());
    let mut data = project.lock();
    let lock = fs::read_to_string(&path).unwrap();
    for (name, before, after) in [
        (HELPER, "42", "43"),
        (MANIFEST, "1.2.3", "1.2.4"),
        ("last.kscript", "as shop", "as changed"),
        ("main.kscript", "as beta", "as another"),
    ] {
        let file = project.0.join(name);
        let original = fs::read_to_string(&file).unwrap();
        fs::write(&file, original.replace(before, after)).unwrap();
        project.fails(WHY, "KS_LOCK_DRIFT");
        assert_eq!(fs::read_to_string(&path).unwrap(), lock);
        fs::write(&file, original).unwrap();
    }
    data["files"][HELPER]["sha256"] = json!("0".repeat(64));
    let tampered = format!("{data:#}\n");
    fs::write(&path, &tampered).unwrap();
    project.fails(WHY, "KS_LOCK_DRIFT");
    assert_eq!(fs::read_to_string(path).unwrap(), tampered);
}

#[cfg(unix)]
#[test]
fn explanation_rejects_a_link_even_to_a_matching_lockfile() {
    let project = Project::new();
    project.lock();
    let path = project.0.join("kscript.lock");
    fs::rename(&path, project.0.join("original.lock")).unwrap();
    std::os::unix::fs::symlink("original.lock", &path).unwrap();
    project.fails(WHY, "KS_IMPORT_PATH");
}

#[test]
fn only_qualified_reachable_dependencies_can_be_explained() {
    let project = Project::new();
    project.lock();
    for name in ["acme/app", "acme/unused", "acme/missing"] {
        project.fails(&["--why", name], "KS_PACKAGE_NOT_FOUND");
    }
    for alias in ["rates", "std/math", "../shop"] {
        project.fails(&["--why", alias], "KS_PACKAGE_ID");
    }
}
