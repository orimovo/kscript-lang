//! Assertions belong to the file that declares them.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-assertions-{}-{:?}",
            std::process::id(),
            std::thread::current().id(),
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, file: &str, source: &str) {
        fs::write(self.0.join(file), source).unwrap();
    }

    fn invoke(&self, command: &str, file: &str, error: &str) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([command, file])
            .output()
            .unwrap();
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.success(), error.is_empty(), "{data}");
        if error.is_empty() {
            return data;
        }
        let diagnostic = &data["diagnostics"][0];
        assert_eq!(diagnostic["code"], error, "{data}");
        diagnostic.clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn assertion_diagnostics_use_the_call_span_even_in_unused_code() {
    let project = Project::new();
    fs::create_dir(project.0.join("tests")).unwrap();
    for (file, source) in [
        ("tests/main.kscript", "// π\necho 1\nassert(true)"),
        ("case.TEST.kscript", "if false { assert(true) }"),
        ("case.test.extra.kscript", "fn testSetup() { assert(true) }"),
        ("test.kscript", "let unused = fn() { assert(true) }"),
        ("main.kscript", r#"echo "value {assert(true)}""#),
    ] {
        project.write(file, source);
        let start = source.find("assert").unwrap();
        for action in ["check", "run", "lock"] {
            let error = project.invoke(action, file, "KS_TEST_ONLY");
            assert_eq!(error["start"], start);
            assert_eq!(error["end"], start + "assert(true)".len());
        }
    }
    assert!(!project.0.join("kscript.lock").exists());
    project.write("main.kscript", "// assert(false)\necho 'assert(true)'");
    project.invoke("check", "main.kscript", "");
}

#[test]
fn files_cannot_lend_each_other_test_status() {
    let project = Project::new();
    project.write("helper.kscript", "export fn verify() { assert(true) }");
    project.write(
        "entry.test.kscript",
        "import './helper.kscript' as lib\nlib.verify()",
    );
    let err = project.invoke("check", "entry.test.kscript", "KS_TEST_ONLY");
    assert!(err["file"].as_str().unwrap().ends_with("helper.kscript"));
    project.write("helper.test.kscript", "export fn verify() { assert(true) }");
    let import = "import './helper.test.kscript' as lib";
    let source = format!("{import}\nlib.verify()");
    project.write("entry.kscript", &source);
    let err = project.invoke("check", "entry.kscript", "KS_TEST_ONLY");
    // At the quoted path.
    assert_eq!(err["start"], "import ".len());
    assert_eq!(err["end"], import.find(" as ").unwrap());
    project.write("entry.test.kscript", &source);
    project.invoke("run", "entry.test.kscript", "");
    // A case-insensitive file system opens a test module under another
    // spelling of its suffix. Production refuses each spelling on every host.
    project.write("plain.Test.kscript", "export fn value(): int => 1");
    let import = "import './plain.Test.kscript' as lib";
    project.write("entry.kscript", &format!("{import}\necho lib.value()"));
    let err = project.invoke("check", "entry.kscript", "KS_TEST_ONLY");
    assert_eq!(err["end"], import.find(" as ").unwrap());
    // Some file systems also fold characters outside ASCII. Where such a
    // spelling opens the test module, production refuses it as well.
    project.write("fold.test.kscript", "export fn value(): int => 1");
    let folded = "fold.te\u{17f}t.kscript";
    if project.0.join(folded).exists() {
        let source = format!("import './{folded}' as lib\necho lib.value()");
        project.write("entry.kscript", &source);
        project.invoke("check", "entry.kscript", "KS_TEST_ONLY");
    }
}

#[test]
fn test_files_keep_runtime_assertions_and_argument_checks() {
    let project = Project::new();
    for (source, error) in [
        ("assert(true)", ""),
        ("assert(false)", "KS_ASSERT"),
        ("assert()", "KS_ARGUMENT"),
        ("assert(true, false)", "KS_ARGUMENT"),
        ("assert(1)", "KS_TYPE"),
    ] {
        project.write("entry.test.kscript", source);
        project.invoke("run", "entry.test.kscript", error);
    }
}
