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

// The lock pins the dependency review, not the app's own code: reformatting
// or rewiring app files must not demand a new lock.
#[test]
fn app_file_edits_never_drift() {
    let project = Project::new();
    project.lock();
    let path = project.0.join("kscript.lock");
    let lock = fs::read_to_string(&path).unwrap();
    let edit = |name: &str, before: &str, after: &str| {
        let file = project.0.join(name);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(before));
        fs::write(&file, text.replace(before, after)).unwrap();
    };
    edit("main.kscript", "as beta", "as another");
    edit("long.kscript", "import", "\n\nimport");
    edit(
        "first.kscript",
        "as shop",
        "as shop\nexport fn local() => 1",
    );
    fs::write(project.0.join("extra.kscript"), "export fn more() => 2").unwrap();
    edit(
        "long.kscript",
        "as first",
        "as first\nimport \"./extra.kscript\" as extra",
    );
    project.invoke("tree", WHY, 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), lock);
    let data: Value = serde_json::from_str(&lock).unwrap();
    for (name, file) in data["files"].as_object().unwrap() {
        let package = file["manifest"]["name"] != "acme/app";
        assert_eq!(file.get("sha256").is_some(), package, "{name}");
    }
    assert!(data["files"].get("long.kscript").is_none());
}

// Anything a dependency review covers still drifts after an app edit.
#[test]
fn new_packages_grants_and_package_sources_still_drift() {
    let project = Project::new();
    let write = |name: &str, data: &str| fs::write(project.0.join(name), data).unwrap();
    fs::create_dir(project.0.join("unused")).unwrap();
    write(
        "unused/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/unused","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    );
    write("unused/index.kscript", "export fn one() => 1");
    fs::create_dir(project.0.join("shop/extra")).unwrap();
    write(
        "shop/extra/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/extra","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    );
    write("shop/extra/index.kscript", "export fn one() => 1");
    project.lock();
    let path = project.0.join("kscript.lock");
    let lock = fs::read_to_string(&path).unwrap();
    let app = r#""acme/shop":{"path":"shop"}"#;
    for (name, before, after) in [
        // A new package imported from a non-entry app file.
        (
            "long.kscript",
            "as first",
            "as first\nimport \"acme/unused\" as unused",
        ),
        // A new grant (listen delegation) in the app manifest.
        (
            "kscript.json",
            app,
            r#""acme/shop":{"path":"shop","listen":true}"#,
        ),
        // A new transitive package behind an existing one.
        (
            "shop/kscript.json",
            r#""path":"vendor"}"#,
            r#""path":"vendor"},"acme/extra":{"path":"extra"}"#,
        ),
        // Tampered package sources, direct and vendored.
        (
            "shop/index.kscript",
            "as rates",
            "as rates\nexport fn x() => 1",
        ),
        (ENTRY, "helper.value()", "helper.value()"),
        (HELPER, "42", "41"),
    ] {
        let file = project.0.join(name);
        let original = fs::read_to_string(&file).unwrap();
        assert!(original.contains(before), "{name}");
        let changed = if before == after {
            format!("{original}\n")
        } else {
            original.replace(before, after)
        };
        fs::write(&file, changed).unwrap();
        project.fails(WHY, "KS_LOCK_DRIFT");
        assert_eq!(fs::read_to_string(&path).unwrap(), lock);
        fs::write(&file, original).unwrap();
    }
}

// Only a canonical lock is accepted, so a minified copy of it drifts.
#[test]
fn a_reformatted_lock_still_drifts() {
    let project = Project::new();
    let data = project.lock();
    fs::write(project.0.join("kscript.lock"), data.to_string()).unwrap();
    project.fails(WHY, "KS_LOCK_DRIFT");
}

// An app file can never claim a package file as its own, so a package source
// cannot escape its digest by being imported with a relative path.
#[test]
fn package_files_cannot_be_imported_as_app_files() {
    let project = Project::new();
    #[cfg(unix)]
    std::os::unix::fs::symlink("shop", project.0.join("linked")).unwrap();
    for spec in [
        "./shop/index.kscript",
        "./shop/vendor/helper.kscript",
        "./SHOP/index.kscript",
        "./first.kscript/../shop/index.kscript",
        "./linked/index.kscript",
    ] {
        fs::write(
            project.0.join("long.kscript"),
            format!("import \"{spec}\" as stolen"),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .args(["lock", "main.kscript"])
            .output()
            .unwrap();
        assert_ne!(out.status.code(), Some(0), "{spec}: {out:?}");
        assert!(!project.0.join("kscript.lock").exists(), "{spec}");
    }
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

// A web entry whose manifest grants `listen` runs like `kscript serve`: the
// same loopback listener, announced on stderr, and no grant beyond it.
#[cfg(feature = "host")]
mod script_serves {
    use serde_json::json;
    use std::{
        fs,
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };

    fn app(label: &str, host: Option<serde_json::Value>) -> std::path::PathBuf {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-script-serves-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("web")).unwrap();
        let mut dep = json!({"path":"web"});
        if let Some(h) = host {
            dep["host"] = h;
        }
        fs::write(
            root.join("kscript.json"),
            json!({"schemaVersion":1,"main":"main.kscript","dependencies":{"acme/web":dep}})
                .to_string(),
        )
        .unwrap();
        fs::write(
            root.join("web/kscript.json"),
            r#"{"schemaVersion":1,"name":"acme/web","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
        )
        .unwrap();
        fs::write(
            root.join("web/index.kscript"),
            "export fn accept(): string => hostReceive('x')",
        )
        .unwrap();
        fs::write(
            root.join("main.kscript"),
            "import 'acme/web' as web\necho web.accept()",
        )
        .unwrap();
        fs::write(
            root.join("other.kscript"),
            "import 'acme/web' as web\necho web.accept()",
        )
        .unwrap();
        root
    }

    fn start(root: &std::path::Path, args: &[&str]) -> std::process::Child {
        start_file(root, "main.kscript", args)
    }

    fn start_file(root: &std::path::Path, file: &str, args: &[&str]) -> std::process::Child {
        let kscript = env!("CARGO_BIN_EXE_kscript");
        let lock = Command::new(kscript)
            .current_dir(root)
            .args(["lock", file])
            .output()
            .unwrap();
        assert!(lock.status.success(), "{lock:?}");
        Command::new(kscript)
            .current_dir(root)
            .arg(file)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_listen_grant_makes_a_script_listen_on_loopback() {
        let root = app("listen", Some(json!(["listen"])));
        let mut child = start(&root, &[]);
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let first = lines.next().and_then(Result::ok).unwrap_or_default();
        let _ = child.kill();
        let _ = child.wait();
        fs::remove_dir_all(&root).unwrap();
        // Another process may hold the default port. Either way the program
        // reached the listener instead of being denied at the first receive.
        assert!(first.starts_with("LISTENING 127.0.0.1:"), "{first}");
    }

    #[test]
    fn without_a_listen_grant_the_script_is_still_denied() {
        let root = app("read", Some(json!(["read"])));
        let kscript = env!("CARGO_BIN_EXE_kscript");
        let out = Command::new(kscript)
            .current_dir(&root)
            .args(["lock", "main.kscript"])
            .output()
            .unwrap();
        // The grant does not cover receive, so the graph is refused at the lock.
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["diagnostics"][0]["code"], "KS_GRANT");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_the_manifest_main_is_served() {
        let root = app("other", Some(json!(["listen"])));
        let child = start_file(&root, "other.kscript", &[]);
        let out = child.wait_with_output().unwrap();
        fs::remove_dir_all(&root).unwrap();
        // Not the manifest main: no listener, the receive is denied.
        assert!(!out.status.success());
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["diagnostics"][0]["code"], "KS_GRANT");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("LISTENING"));
    }

    #[test]
    fn a_delegation_the_entry_does_not_import_does_not_listen() {
        // The entry imports no package that holds the delegation.
        let root = app("indirect", Some(json!(["listen"])));
        fs::write(root.join("main.kscript"), "echo 'hi'").unwrap();
        let child = start(&root, &[]);
        let out = child.wait_with_output().unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("LISTENING"));
    }
}

fn plain(project: &Project, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&project.0)
        .arg("check")
        .arg("main.kscript")
        .args(args)
        .output()
        .unwrap()
}

fn code(out: &std::process::Output) -> Option<String> {
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    v["diagnostics"][0]["code"].as_str().map(str::to_owned)
}

fn unused_package(project: &Project) {
    let write = |name: &str, data: &str| fs::write(project.0.join(name), data).unwrap();
    fs::create_dir(project.0.join("unused")).unwrap();
    write(
        "unused/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/unused","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    );
    write("unused/index.kscript", "export fn one() => 1");
}

// Cargo model: the developer's own manifest and import edits refresh the lock.
#[test]
fn plain_commands_refresh_the_lock_for_the_developers_own_edits() {
    let project = Project::new();
    unused_package(&project);
    project.lock();
    let path = project.0.join("kscript.lock");
    let before = fs::read_to_string(&path).unwrap();
    fs::write(
        project.0.join("long.kscript"),
        "import \"acme/unused\" as unused",
    )
    .unwrap();
    // --locked stays strict and leaves the lock alone.
    let strict = plain(&project, &["--locked"]);
    assert_eq!(code(&strict).as_deref(), Some("KS_LOCK_DRIFT"));
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    // A plain run refreshes it and reports the added package as structure.
    let out = plain(&project, &[]);
    assert!(out.status.success(), "{out:?}");
    let notice: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(notice["notice"], "KS_LOCK_UPDATED");
    assert_eq!(notice["added"], json!(["acme/unused"]));
    assert_ne!(fs::read_to_string(&path).unwrap(), before);
    assert!(plain(&project, &["--locked"]).status.success());
    // A second run changes nothing and says nothing.
    let again = plain(&project, &[]);
    assert!(again.status.success() && again.stderr.is_empty());
}

#[test]
fn plain_commands_never_accept_a_changed_package() {
    for (name, before, after) in [
        (HELPER, "42", "43"),
        (ENTRY, "helper.value()", "helper.value() + 0"),
        (MANIFEST, "1.2.3", "1.2.4"),
        (
            "shop/index.kscript",
            "as rates",
            "as rates\nexport fn x() => 1",
        ),
    ] {
        let project = Project::new();
        project.lock();
        let path = project.0.join("kscript.lock");
        let lock = fs::read_to_string(&path).unwrap();
        let file = project.0.join(name);
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, text.replace(before, after)).unwrap();
        let out = plain(&project, &[]);
        assert_eq!(code(&out).as_deref(), Some("KS_LOCK_DRIFT"), "{name}");
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(v["diagnostics"][0]["package"].is_string(), "{name}");
        assert_eq!(fs::read_to_string(&path).unwrap(), lock, "{name}");
    }
}

// A garbled lock is not a review, and a read-only checkout stays untouched.
#[test]
fn plain_commands_do_not_overwrite_a_garbled_or_unwritable_lock() {
    let project = Project::new();
    unused_package(&project);
    project.lock();
    let path = project.0.join("kscript.lock");
    fs::write(&path, "{}").unwrap();
    assert_eq!(
        code(&plain(&project, &[])).as_deref(),
        Some("KS_LOCK_DRIFT")
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
    fs::remove_file(&path).unwrap();
    project.lock();
    fs::write(
        project.0.join("long.kscript"),
        "import \"acme/unused\" as unused",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let before = fs::read_to_string(&path).unwrap();
        fs::set_permissions(&project.0, fs::Permissions::from_mode(0o555)).unwrap();
        let out = plain(&project, &[]);
        fs::set_permissions(&project.0, fs::Permissions::from_mode(0o755)).unwrap();
        if out.status.success() {
            // Running as a user that ignores directory modes, such as root.
            return;
        }
        assert_eq!(code(&out).as_deref(), Some("KS_LOCK_DRIFT"));
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
}

// Two tools (such as a language server and `serve`) may refresh at once. The
// write is atomic and both compute the same text, so neither fails.
#[test]
fn concurrent_refreshes_leave_one_valid_lock() {
    let project = Project::new();
    unused_package(&project);
    project.lock();
    fs::write(
        project.0.join("long.kscript"),
        "import \"acme/unused\" as unused",
    )
    .unwrap();
    let spawn = || {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .args(["check", "main.kscript"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut children: Vec<_> = (0..4).map(|_| spawn()).collect();
    for child in &mut children {
        assert!(child.wait().unwrap().success());
    }
    assert!(plain(&project, &["--locked"]).status.success());
    let leftovers = fs::read_dir(&project.0)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".kscript-lock")
        })
        .count();
    assert_eq!(leftovers, 0);
}

// A package that moves or is replaced under the same name is a change
// underneath the developer, even when it comes with a manifest edit.
#[test]
fn a_moved_or_replaced_package_is_never_refreshed() {
    let project = Project::new();
    project.lock();
    let path = project.0.join("kscript.lock");
    let lock = fs::read_to_string(&path).unwrap();
    let copy = |from: &str, to: &str| {
        fs::create_dir_all(project.0.join(to)).unwrap();
        for name in ["kscript.json", "index.kscript", "helper.kscript"] {
            if let Ok(text) = fs::read_to_string(project.0.join(from).join(name)) {
                fs::write(project.0.join(to).join(name), text).unwrap();
            }
        }
    };
    copy("shop/vendor", "shop/vendor2");
    fs::write(
        project.0.join("shop/vendor2/helper.kscript"),
        "export fn value() => 666",
    )
    .unwrap();
    let manifest = project.0.join("shop/kscript.json");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        text.replace("\"path\":\"vendor\"", "\"path\":\"vendor2\""),
    )
    .unwrap();
    let out = plain(&project, &[]);
    assert_eq!(code(&out).as_deref(), Some("KS_LOCK_DRIFT"), "{out:?}");
    assert_eq!(fs::read_to_string(&path).unwrap(), lock);
}

// A stub, minified or mismatched lock is not a review, so it is never refreshed.
#[test]
fn stub_and_reformatted_locks_are_not_refreshed() {
    let project = Project::new();
    unused_package(&project);
    let data = project.lock();
    let path = project.0.join("kscript.lock");
    fs::write(
        project.0.join("long.kscript"),
        "import \"acme/unused\" as unused",
    )
    .unwrap();
    let stub = json!({"schemaVersion":1,"entry":data["entry"],"files":{}}).to_string() + "\n";
    for text in [stub, data.to_string(), format!("{data:#}")] {
        fs::write(&path, &text).unwrap();
        let out = plain(&project, &[]);
        assert_eq!(code(&out).as_deref(), Some("KS_LOCK_DRIFT"), "{text}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
}

/// Runs a command on any file of the project. Gives the exit code, the reply
/// and what it said on stderr.
fn on(project: &Project, args: &[&str]) -> (Option<i32>, Value, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&project.0)
        .env_remove("KSCRIPT_ENV")
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code(),
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// A project with a lock for `main.kscript` and a second program beside it.
fn second_program() -> (Project, String) {
    let project = Project::new();
    unused_package(&project);
    fs::write(
        project.0.join("other.kscript"),
        "import \"acme/shop\" as shop\necho 'other'",
    )
    .unwrap();
    project.lock();
    let lock = fs::read_to_string(project.0.join("kscript.lock")).unwrap();
    (project, lock)
}

// The lock covers the packages, so a second program may use the ones it lists.
// It never becomes the lock's program.
#[test]
fn a_second_program_uses_the_lock_of_the_first_and_leaves_it_alone() {
    let (project, lock) = second_program();
    for command in ["check", "run"] {
        let (status, data, said) = on(&project, &[command, "other.kscript"]);
        assert_eq!((status, said.as_str()), (Some(0), ""), "{data}");
    }
    // An edit of the shared manifest does not matter to it either.
    let manifest = project.0.join("kscript.json");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("acme/app", "acme/renamed")).unwrap();
    assert_eq!(on(&project, &["check", "other.kscript"]).0, Some(0));
    fs::write(&manifest, text).unwrap();
    let path = project.0.join("kscript.lock");
    assert_eq!(fs::read_to_string(&path).unwrap(), lock);
    // `--locked` is no looser: the lock is not this program's.
    let (_, data, _) = on(&project, &["check", "other.kscript", "--locked"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_LOCK_DRIFT");
    // The fix every refusal names is the main program's lock, not this one's.
    let help = data["diagnostics"][0]["help"].as_str().unwrap();
    assert!(!help.contains("other.kscript") && !help.contains("FILE"));
    #[cfg(feature = "host")]
    assert_eq!(on(&project, &["lock"]).0, Some(0));
    assert_eq!(fs::read_to_string(&path).unwrap(), lock);
    assert_eq!(
        on(&project, &["check", "main.kscript", "--locked"]).0,
        Some(0)
    );
}

#[test]
fn a_second_program_never_runs_a_package_the_lock_does_not_list() {
    for (file, before, after, package, fix) in [
        (
            "other.kscript",
            "echo 'other'",
            "import \"acme/unused\" as unused",
            "acme/unused",
            "package-unlisted",
        ),
        (HELPER, "42", "43", HELPER, "package-changed"),
        (MANIFEST, "1.2.3", "1.2.4", HELPER, "package-changed"),
    ] {
        let (project, lock) = second_program();
        let path = project.0.join(file);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace(before, after)).unwrap();
        for command in ["check", "run"] {
            let (_, data, _) = on(&project, &[command, "other.kscript"]);
            let found = &data["diagnostics"][0];
            assert_eq!(found["code"], "KS_LOCK_DRIFT", "{data}");
            assert_eq!(found["package"], package, "{data}");
            assert_eq!(found["fix"], fix, "{data}");
            assert!(!found["help"].as_str().unwrap().contains("other.kscript"));
        }
        let kept = fs::read_to_string(project.0.join("kscript.lock")).unwrap();
        assert_eq!(kept, lock, "{file}");
    }
}

// The same package at another path is not the one that was reviewed, and only
// a lock this tool wrote for the same environment is a review at all.
#[test]
fn a_second_program_needs_a_canonical_lock_of_its_environment() {
    let (project, lock) = second_program();
    let path = project.0.join("kscript.lock");
    let data: Value = serde_json::from_str(&lock).unwrap();
    let mut unlisted = data.clone();
    unlisted["files"]
        .as_object_mut()
        .unwrap()
        .remove("main.kscript");
    let mut dev = data.clone();
    dev["environment"] = json!("dev");
    let mut rewired = data.clone();
    rewired["files"]["shop/index.kscript"]["imports"]["rates"] = json!(HELPER);
    let mut old = data.clone();
    old["schemaVersion"] = json!(0);
    let mut texts = vec!["{}".to_owned(), data.to_string(), format!("{data:#}")];
    for wrong in [unlisted, dev, rewired, old] {
        texts.push(format!("{wrong:#}\n"));
    }
    for text in texts {
        fs::write(&path, &text).unwrap();
        let (_, data, _) = on(&project, &["check", "other.kscript"]);
        assert_eq!(data["diagnostics"][0]["code"], "KS_LOCK_DRIFT", "{text}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    fs::write(&path, &lock).unwrap();
    assert_eq!(on(&project, &["check", "other.kscript"]).0, Some(0));
}

// The command a refusal advises has to write the lock that refused.
#[cfg(feature = "host")]
#[test]
fn the_advice_for_a_lock_rewrites_that_lock() {
    for env in ["prod", "dev"] {
        let (project, _) = second_program();
        let check = |file: &str| on(&project, &["check", file, "--env", env]).1;
        let (status, _, _) = on(&project, &["lock", "--env", env]);
        assert_eq!(status, Some(0));
        fs::write(project.0.join(HELPER), "export fn value() => 43").unwrap();
        for file in ["main.kscript", "other.kscript"] {
            let found = check(file)["diagnostics"][0].clone();
            assert_eq!(found["fix"], "package-changed", "{found}");
            let help = found["help"].as_str().unwrap();
            let (_, rest) = help.split_once("kscript lock").unwrap();
            let advised: Vec<_> = match rest.trim_start().strip_prefix("--env ") {
                Some(rest) => vec!["lock", "--env", rest.split(' ').next().unwrap()],
                None => vec!["lock"],
            };
            assert_eq!(on(&project, &advised).0, Some(0), "{advised:?}");
            assert_eq!(check(file)["diagnostics"], Value::Null, "{env} {file}");
            fs::write(project.0.join(HELPER), "export fn value() => 42").unwrap();
        }
    }
}

#[cfg(feature = "testing")]
#[test]
fn a_test_file_beside_the_main_program_runs_with_its_dev_lock() {
    let (project, _) = second_program();
    fs::write(
        project.0.join("shop.test.kscript"),
        "import \"acme/shop\" as shop\nfn testOne() { assert(1 == 1) }",
    )
    .unwrap();
    // An example is a program of its own too.
    fs::write(
        project.0.join("sum.kscript"),
        "@example {\n    assert(app.next(1) == 2)\n}\nexport fn next(n: int): int => n + 1\n",
    )
    .unwrap();
    let (status, _, _) = on(&project, &["lock", "main.kscript", "--env", "dev"]);
    assert_eq!(status, Some(0));
    let path = project.0.join("kscript.dev.lock");
    let lock = fs::read_to_string(&path).unwrap();
    let (status, data, _) = on(&project, &["test"]);
    assert_eq!(status, Some(0), "{data}");
    assert_eq!(data["result"]["failed"], 0, "{data}");
    assert_eq!(fs::read_to_string(&path).unwrap(), lock);
    // A changed package still stops them.
    let helper = project.0.join(HELPER);
    fs::write(&helper, "export fn value() => 43").unwrap();
    assert_ne!(on(&project, &["test"]).0, Some(0));
    assert_eq!(fs::read_to_string(&path).unwrap(), lock);
}
