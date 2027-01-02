use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const APP: &str = r#"{
    "schemaVersion":1,
    "dependencies":{"acme/math":{"path":"libs/math"}},
    "devDependencies":{"acme/probe":{"path":"libs/probe"},"kscript/mcp":{"version":"0.1.0"}}
}"#;
const MATH: &str = r#"{"schemaVersion":1,"name":"acme/math","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#;
const PROD: &str = "import \"acme/math\" as math\necho math.answer()";
const DEV: &str = "import \"acme/probe\" as probe\necho probe.message()";
const MAIN: &str = "main.kscript";
const PROBE: &str = "libs/probe/index.kscript";

struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-environments-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        project.write("kscript.json", APP);
        project.write(MAIN, PROD);
        project.write("libs/math/kscript.json", MATH);
        project.write("libs/math/index.kscript", "export fn answer() => 42");
        project
    }

    fn write(&self, name: &str, source: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn add_probe(&self) {
        self.write("libs/probe/kscript.json", &MATH.replace("math", "probe"));
        self.write(PROBE, r#"export fn message() => "development only""#);
    }

    fn invoke(&self, env: Option<&str>, args: &[&str], status: i32) -> Value {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.current_dir(&self.0)
            .args(args)
            .env_remove("KSCRIPT_ENV");
        if let Some(env) = env {
            cmd.env("KSCRIPT_ENV", env);
        }
        let out = cmd.output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(if status == 3 {
                crate::support::stopped(args[0])
            } else {
                status
            }),
            "{out:?}"
        );
        let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
        if status == 0 {
            answer["result"].clone()
        } else {
            answer["diagnostics"][0].clone()
        }
    }

    fn fails(&self, args: &[&str], expected: &str) -> Value {
        let err = self.invoke(None, args, 3);
        assert_eq!(err["code"], expected, "{err}");
        err
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn production_skips_dev_sources_and_explicit_dev_resolves_both_scopes() {
    let p = Project::new();
    assert_eq!(p.invoke(None, &["run", MAIN], 0)["output"], "42");
    p.add_probe();
    let emitted = p.invoke(None, &["emit-rust", MAIN], 0);
    assert!(
        !emitted["source"]
            .as_str()
            .unwrap()
            .contains("development only")
    );

    p.write(MAIN, &format!("{DEV}\n{PROD}"));
    for action in ["run", "check", "tree", "lock", "emit-rust", "build"] {
        let err = p.fails(&[action, MAIN], "KS_IMPORT");
        // At the quoted path.
        assert_eq!(err["start"], "import ".len());
        assert_eq!(err["end"], DEV.find(" as ").unwrap());
    }
    let output = "development only\n42";
    assert_eq!(
        p.invoke(None, &["run", MAIN, "--env", "dev"], 0)["output"],
        output
    );
    assert_eq!(p.invoke(Some("dev"), &["run", MAIN], 0)["output"], output);
    assert_eq!(
        p.invoke(Some("dev"), &["run", MAIN, "--env", "prod"], 3)["code"],
        "KS_IMPORT"
    );
    assert_eq!(
        p.invoke(Some("dev"), &["emit-rust", MAIN], 3)["code"],
        "KS_IMPORT"
    );
    let emitted = p.invoke(None, &["emit-rust", MAIN, "--env", "dev"], 0);
    assert!(
        emitted["source"]
            .as_str()
            .unwrap()
            .contains("development only")
    );
}

#[test]
fn lockfiles_are_independent_and_cannot_substitute_for_each_other() {
    let p = Project::new();
    p.add_probe();
    crate::support::installed(&p.0);
    let prod_path = p.0.join("kscript.lock");
    let dev_path = p.0.join("kscript.dev.lock");
    let prod = p.invoke(None, &["lock", MAIN], 0);
    assert!(!dev_path.exists());
    assert!(!prod.to_string().contains("probe"));
    p.fails(
        &["run", MAIN, "--locked", "--env", "dev"],
        "KS_LOCK_MISSING",
    );
    fs::copy(&prod_path, &dev_path).unwrap();
    p.fails(&["run", MAIN, "--env", "dev", "--locked"], "KS_LOCK_DRIFT");
    let dev = p.invoke(None, &["lock", MAIN, "--env", "dev"], 0);
    assert_eq!(dev["environment"], "dev");
    assert_eq!(dev["files"], prod["files"]);
    let original = fs::read(&prod_path).unwrap();

    p.add_probe();
    p.write(MAIN, DEV);
    p.invoke(Some("dev"), &["lock", MAIN], 0);
    assert_eq!(fs::read(&prod_path).unwrap(), original);
    let why = [
        "tree",
        MAIN,
        "--why",
        "acme/probe",
        "--env",
        "dev",
        "--locked",
    ];
    assert_eq!(p.invoke(None, &why, 0)["entry"], PROBE);
    p.invoke(None, &["run", MAIN, "--locked", "--env", "dev"], 0);
    p.write(PROBE, r#"export fn message() => "changed""#);
    p.fails(&["run", MAIN, "--env", "dev"], "KS_LOCK_DRIFT");
    p.fails(&why, "KS_LOCK_DRIFT");
    p.write(MAIN, PROD);
    assert_eq!(
        p.invoke(None, &["run", MAIN, "--locked"], 0)["output"],
        "42"
    );
    p.write("kscript.json", &APP.replace("libs/probe", "other"));
    p.fails(&["run", MAIN, "--locked"], "KS_LOCK_DRIFT");
}

#[test]
fn completion_respects_the_selected_lock_and_import_scope() {
    let p = Project::new();
    p.add_probe();
    crate::support::installed(&p.0);
    p.write(MAIN, DEV);
    p.invoke(None, &["lock", MAIN, "--env", "dev"], 0);
    let prefix = DEV.strip_suffix("message()").unwrap();
    p.write(MAIN, prefix);
    let offset = prefix.len().to_string();
    let args = ["complete", MAIN, &offset, "--env", "dev"];
    assert_eq!(
        p.invoke(None, &["complete", MAIN, &offset], 0)["items"],
        json!([])
    );
    assert_eq!(p.invoke(None, &args, 0)["items"], json!(["message()"]));
    p.write(PROBE, "export fn changed() => 99");
    assert_eq!(p.invoke(None, &args, 0)["items"], json!([]));
}

#[test]
fn dev_packages_cannot_be_reached_via_relative_paths_or_libraries() {
    let p = Project::new();
    p.write(PROBE, "export fn message() => 42");
    p.write(MAIN, r#"import "./libs/probe/index.kscript" as probe"#);
    p.fails(&["run", MAIN], "KS_IMPORT_PATH");
    p.fails(&["run", MAIN, "--env", "dev"], "KS_IMPORT_PATH");

    p.write(MAIN, PROD);
    p.write(
        "libs/math/kscript.json",
        &MATH.replace("1,", r#"1,"devDependencies":{},"#),
    );
    p.fails(&["run", MAIN], "KS_MANIFEST");
    p.fails(&["run", MAIN, "--env", "dev"], "KS_MANIFEST");
    // A tool that ships with the command is for the application alone.
    p.write(
        "libs/math/kscript.json",
        &MATH.replace(
            "1,",
            r#"1,"dependencies":{"kscript/mcp":{"version":"0.1.0"}},"#,
        ),
    );
    p.fails(&["run", MAIN], "KS_MANIFEST");
    let nested = MATH.replace(
        "1,",
        r#"1,"dependencies":{"acme/probe":{"path":"vendor"}},"#,
    );
    p.write("libs/math/kscript.json", &nested);
    p.write(
        "libs/math/index.kscript",
        "import \"acme/probe\" as probe\nexport fn answer() => probe.message()",
    );
    p.write(
        "libs/math/vendor/kscript.json",
        &MATH.replace("math", "probe"),
    );
    p.write(
        "libs/math/vendor/index.kscript",
        "export fn message() => 99",
    );
    p.fails(&["run", MAIN], "KS_IMPORT");
    p.write(
        "kscript.json",
        &APP.replace("libs/probe", "libs/math/vendor"),
    );
    p.fails(&["run", MAIN], "KS_IMPORT_PATH");
}

#[test]
fn no_hook_tool_import_or_shadowing_across_scopes() {
    let p = Project::new();
    for manifest in [
        APP.replace("acme/probe", "acme/math"),
        APP.replace("libs/probe\"", r#"libs/probe","hooks":{}"#),
        APP.replace("0.1.0", "latest"),
        APP.replace("kscript/mcp", "acme/other"),
        APP.replace("acme/math", "kscript/mcp"),
        APP.replace("acme/probe", "kscript/mcp"),
    ] {
        p.write("kscript.json", &manifest);
        p.fails(&["run", MAIN], "KS_MANIFEST");
        p.fails(&["run", MAIN, "--env", "dev"], "KS_MANIFEST");
    }
    p.write("kscript.json", APP);
    p.write(MAIN, r#"import "kscript/mcp" as mcp"#);
    p.fails(&["run", MAIN, "--env", "dev"], "KS_IMPORT");
}
