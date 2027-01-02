use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const MAIN: &str = "main.kscript";
const MANIFEST: &str = "kscript.json";
const SELECTION: &str = "kscript.libs.lock";
const APP: &str = r#"{
    "schemaVersion":1,
    "dependencies":{
        "acme/math":{"path":"libs/math"},
        "acme/jobs":{"path":"libs/jobs","labels":["batch","uk-only"]},
        "acme/test":{"path":"libs/test","labels":["ci"]},
        "kscript/fmt":{"version":"0.1.0"},
        "kscript/mcp":{"version":"0.1.0"}
    },
    "devDependencies":{"acme/debug":{"path":"libs/debug"}}
}"#;

struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-labels-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.write(MANIFEST, APP);
        p.write(MAIN, "import \"acme/math\" as math\necho math.answer()");
        p.library("libs/math", "acme/math");
        p
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn library(&self, path: &str, id: &str) {
        self.write(
            &format!("{path}/kscript.json"),
            &json!({
                "schemaVersion":1,"kind":"library","name":id,"version":"1.0.0",
                "exports":{".":"index.kscript"}
            })
            .to_string(),
        );
        self.write(&format!("{path}/index.kscript"), "export fn answer() => 42");
    }

    fn invoke(&self, args: &[&str], code: Option<&str>) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env("KSCRIPT_HOME", self.0.join(".kscript"))
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        if let Some(code) = code {
            assert!(!output.status.success(), "{args:?} {response}");
            assert_eq!(
                response["diagnostics"][0]["code"], code,
                "{args:?} {response}"
            );
            response["diagnostics"][0].clone()
        } else {
            assert!(output.status.success(), "{args:?} {response}");
            response["result"].clone()
        }
    }

    fn get(&self) -> Value {
        self.invoke(&["lib", "get", "--omit=local,batch", "--omit=ci"], None)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn selection_skips_missing_paths_and_survives_new_processes_without_changing_graph_locks() {
    let p = Project::new();
    p.invoke(&["lock", MAIN], None);
    p.invoke(&["lock", MAIN, "--env", "dev"], None);
    let locks =
        || ["kscript.lock", "kscript.dev.lock"].map(|name| fs::read(p.0.join(name)).unwrap());
    let old = locks();
    let selection = p.get();
    assert_eq!(selection["omit"], json!(["batch", "ci", "local"]));
    assert_eq!(selection["selected"], json!(["acme/math"]));
    assert_eq!(
        selection["omitted"],
        json!([
            "acme/debug",
            "acme/jobs",
            "acme/test",
            "kscript/fmt",
            "kscript/mcp"
        ])
    );
    assert_eq!(p.invoke(&["run", MAIN, "--locked"], None)["output"], "42");
    assert_eq!(
        p.invoke(&["run", MAIN, "--env", "dev", "--locked"], None)["output"],
        "42"
    );
    for name in ["jobs", "test", "debug"] {
        p.library(&format!("libs/{name}"), &format!("acme/{name}"));
        let import = format!(r#"import "acme/{name}" as x"#);
        p.write(MAIN, &format!("{import}\necho x.answer()"));
        let diag = p.invoke(&["run", MAIN, "--env", "dev"], Some("KS_IMPORT"));
        // At the quoted path.
        assert_eq!(diag["start"], import.find('"').unwrap());
        assert_eq!(diag["end"], import.len() - " as x".len());
        p.write(
            MAIN,
            &format!(r#"import "./libs/{name}/index.kscript" as x"#),
        );
        p.invoke(&["run", MAIN], Some("KS_IMPORT_PATH"));
    }
    assert_eq!(p.invoke(&["lib", "get"], None)["omitted"], json!([]));
    assert_eq!(locks(), old);
}

#[test]
fn custom_labels_do_not_promote_tools_or_limit_production_when_selected() {
    let p = Project::new();
    for name in ["jobs", "test", "debug"] {
        p.library(&format!("libs/{name}"), &format!("acme/{name}"));
    }
    let manifest = APP.replace(
        r#""version":"0.1.0""#,
        r#""version":"0.1.0","labels":["editor"]"#,
    );
    p.write(MANIFEST, &manifest);
    assert_eq!(
        p.invoke(&["lib", "get", "--omit=editor"], None)["omitted"],
        json!(["kscript/fmt", "kscript/mcp"])
    );
    p.invoke(&["mcp", "--env", "dev"], Some("KS_MCP_DEPENDENCY"));
    p.invoke(&["fmt", MAIN, "--env", "ci"], Some("KS_FMT_OMITTED"));
    p.write(MAIN, "import \"acme/jobs\" as jobs\necho jobs.answer()");
    assert_eq!(p.invoke(&["run", MAIN], None)["output"], "42");
    for name in ["debug", "test"] {
        p.write(
            MAIN,
            &format!("import \"acme/{name}\" as x\necho x.answer()"),
        );
        p.invoke(&["run", MAIN], Some("KS_IMPORT"));
        assert_eq!(
            p.invoke(&["run", MAIN, "--env", "dev"], None)["output"],
            "42"
        );
    }
    assert_eq!(
        p.invoke(&["lib", "get", "--omit=dev"], None)["omitted"],
        json!(["acme/debug"])
    );
    for name in ["fmt", "mcp"] {
        p.write(MAIN, &format!(r#"import "kscript/{name}" as tool"#));
        p.invoke(&["run", MAIN, "--env", "dev"], Some("KS_IMPORT"));
    }
    p.write(MANIFEST, r#"{"schemaVersion":1}"#);
    p.invoke(&["lib", "get", "--omit=ci"], None);
    p.invoke(&["fmt", MAIN, "--env", "dev"], Some("KS_FMT_OMITTED"));
}

#[test]
fn excluded_packages_cannot_be_reintroduced_transitively_or_via_relative_imports() {
    let p = Project::new();
    let initial = p.get();
    let lock = fs::read(p.0.join(SELECTION)).unwrap();
    let path = "libs/math/kscript.json";
    let mut math: Value = serde_json::from_slice(&fs::read(p.0.join(path)).unwrap()).unwrap();
    math["dependencies"] = json!({"acme/jobs":{"path":"vendor"}});
    p.write(path, &math.to_string());
    assert_eq!(p.get(), initial);
    p.library("libs/math/vendor", "acme/jobs");
    p.write(
        "libs/math/index.kscript",
        "import \"./helper.kscript\" as helper\nexport fn answer() => helper.value()",
    );
    for (spec, code) in [
        ("acme/jobs", "KS_IMPORT"),
        ("./vendor/index.kscript", "KS_IMPORT_PATH"),
    ] {
        p.write(
            "libs/math/helper.kscript",
            &format!("import \"{spec}\" as jobs\nexport fn value() => jobs.answer()"),
        );
        let err = p.invoke(&["lib", "get", "--omit=dev,ci,uk-only"], Some(code));
        assert!(err["file"].as_str().unwrap().ends_with("helper.kscript"));
        // At the quoted path.
        assert_eq!(err["start"], "import ".len());
        p.invoke(&["run", MAIN, "--env", "dev"], Some(code));
        assert_eq!(fs::read(p.0.join(SELECTION)).unwrap(), lock);
    }
    p.write("libs/math/index.kscript", "echo 42");
    p.invoke(
        &["lib", "get", "--omit=dev,ci,batch"],
        Some("KS_MODULE_BODY"),
    );
    assert_eq!(fs::read(p.0.join(SELECTION)).unwrap(), lock);
}

#[test]
fn malformed_labels_missing_sources_and_stale_manifests_do_not_reset_selection() {
    let p = Project::new();
    let initial = p.get();
    let lock = fs::read(p.0.join(SELECTION)).unwrap();
    for value in ["", "dev,", "dev,,ci", "Bad", "-warn", "a/", "a b"] {
        p.invoke(
            &["lib", "get", &format!("--omit={value}")],
            Some("KS_LABEL"),
        );
    }
    p.invoke(&["lib", "get"], Some("KS_LIBRARY_MISSING"));
    for labels in [
        r#""batch""#,
        r#"["batch","batch"]"#,
        r#"[""]"#,
        r#"["a/b"]"#,
        "[1]",
        "null",
    ] {
        p.write(MANIFEST, &APP.replace(r#"["batch","uk-only"]"#, labels));
        p.invoke(&["lib", "get", "--omit=dev,ci,batch"], Some("KS_MANIFEST"));
    }
    for invalid in [
        APP.replace("0.1.0", "0.2.0"),
        APP.replace("acme/jobs", "kscript/fmt"),
        APP.replace("acme/debug", "kscript/fmt"),
    ] {
        p.write(MANIFEST, &invalid);
        p.invoke(&["lib", "get", "--omit=dev,ci,batch"], Some("KS_MANIFEST"));
    }
    p.write(MANIFEST, &format!("{APP}\n"));
    p.invoke(&["run", MAIN], Some("KS_LOCK_DRIFT"));
    p.invoke(&["fmt", MAIN, "--env", "dev"], Some("KS_LOCK_DRIFT"));
    assert_eq!(fs::read(p.0.join(SELECTION)).unwrap(), lock);
    assert_ne!(p.get()["manifestSha256"], initial["manifestSha256"]);
    p.invoke(&["run", MAIN], None);
}

#[test]
fn restore_never_replaces_an_unrelated_or_corrupt_selection_file() {
    let p = Project::new();
    p.get();
    let valid = fs::read_to_string(p.0.join(SELECTION)).unwrap();
    for invalid in [
        "important".to_owned(),
        valid.replace("batch", "bad label"),
        valid.replacen('{', r#"{"omit":[],"#, 1),
        valid.replacen('{', r#"{"other":true,"#, 1),
    ] {
        p.write(SELECTION, &invalid);
        p.invoke(&["lib", "get", "--omit=dev,ci,batch"], Some("KS_LOCK"));
        p.invoke(&["run", MAIN], Some("KS_LOCK"));
        assert_eq!(fs::read_to_string(p.0.join(SELECTION)).unwrap(), invalid);
    }
}

#[cfg(unix)]
#[test]
fn links_in_omitted_packages_are_skipped_and_lock_links_are_rejected() {
    use std::os::unix::fs::symlink;
    let p = Project::new();
    symlink("math", p.0.join("libs/jobs")).unwrap();
    p.get();
    p.invoke(&["lib", "get", "--omit=dev,ci"], Some("KS_IMPORT_PATH"));
    fs::rename(p.0.join(SELECTION), p.0.join("reviewed")).unwrap();
    symlink("reviewed", p.0.join(SELECTION)).unwrap();
    p.invoke(&["run", MAIN], Some("KS_IMPORT_PATH"));
    p.invoke(
        &["lib", "get", "--omit=dev,ci,batch"],
        Some("KS_IMPORT_PATH"),
    );
    assert!(p.0.join(SELECTION).is_symlink());

    let global = Project::new();
    symlink(&p.0, global.0.join(".kscript")).unwrap();
    fs::remove_file(p.0.join(SELECTION)).unwrap();
    global.invoke(
        &["lib", "get", "--global", "--omit=dev,ci,batch"],
        Some("KS_IMPORT_PATH"),
    );
    assert!(!p.0.join(SELECTION).exists());
}

#[test]
fn conflicting_transitive_selections_cannot_publish_an_ambiguous_identity() {
    let p = Project::new();
    p.get();
    let lock = fs::read(p.0.join(SELECTION)).unwrap();
    let path = "libs/math/kscript.json";
    let mut math: Value = serde_json::from_slice(&fs::read(p.0.join(path)).unwrap()).unwrap();
    math["dependencies"] = json!({"acme/jobs":{"path":"vendor","labels":["editor"]}});
    p.write(path, &math.to_string());
    p.library("libs/jobs", "acme/jobs");
    p.invoke(
        &["lib", "get", "--omit=dev,ci,editor"],
        Some("KS_PACKAGE_CONFLICT"),
    );
    assert_eq!(fs::read(p.0.join(SELECTION)).unwrap(), lock);
}
