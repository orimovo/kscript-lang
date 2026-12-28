use serde_json::Value;
use std::{env, fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = env::temp_dir().join(format!(
            "ks-entry-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, file: &str, source: &str) {
        fs::write(self.0.join(file), source).unwrap();
    }

    fn invoke(&self, args: &[&str], error: Option<&str>) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let mut response: Value = serde_json::from_slice(&output.stdout).unwrap();
        if let Some(code) = error {
            assert_eq!(
                output.status.code(),
                Some(crate::support::stopped(args[0])),
                "{args:?} {response}"
            );
            assert_eq!(response["diagnostics"][0]["code"], code, "{response}");
            response["diagnostics"][0].take()
        } else {
            assert!(output.status.success(), "{args:?} {response}");
            response["result"].take()
        }
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_the_root_main_runs_after_all_statements_on_vm_and_standalone() {
    let app = Project::new();
    app.write(
        "sub.kscript",
        "fn main() { throw Unexpected 'Entry executed' }\nexport fn greeting(): string => 'ready'",
    );
    let source = "import './sub.kscript' as sub\nfn main() { echo sub.greeting() }\necho 'setup'";
    app.write("tool.kscript", source);
    app.invoke(&["lock", "tool.kscript"], None);
    app.invoke(&["check", "tool.kscript", "--locked"], None);
    let result = app.invoke(&["run", "tool.kscript", "--locked"], None);
    assert_eq!(result["output"], "setup\nready");
    let code = app.invoke(&["bytecode", "tool.kscript", "--locked"], None);
    let call = &code["bodies"][0]["instructions"][2];
    assert_eq!(call["op"], "Call(1, 0)");
    assert_eq!(call["start"], source.find("fn main").unwrap());
    assert_eq!(call["end"], source.find(" }").unwrap() + 2);

    let binary = format!("app{}", env::consts::EXE_SUFFIX);
    app.invoke(
        &["build", "tool.kscript", "--out", &binary, "--locked"],
        None,
    );
    let output = Command::new(app.0.join(binary)).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"setup\nready\n");
}

#[test]
fn imported_main_is_an_ordinary_function_and_top_level_scripts_still_work() {
    let app = Project::new();
    app.write("lib.kscript", "export fn main(x: int): int => x + 1");
    let source = "import './lib.kscript' as lib\necho lib.main(41)";
    app.write("app.kscript", source);
    assert_eq!(app.invoke(&["run", "app.kscript"], None)["output"], "42");
    let offset = source.find("main").unwrap();
    let completion = app.invoke(
        &["complete", "app.kscript", &(offset + 2).to_string()],
        None,
    );
    assert_eq!(completion["items"], serde_json::json!(["main"]));
    assert_eq!(completion["start"], offset);
    assert_eq!(completion["end"], offset + 4);
    app.write(
        "lib.kscript",
        "export fn main() { throw Unexpected 'Entry executed' }",
    );
    app.write("app.kscript", "import './lib.kscript' as lib\necho 7");
    assert_eq!(app.invoke(&["run", "app.kscript"], None)["output"], "7");
}

#[test]
fn invalid_entry_and_duplicate_calls_have_source_locations_before_execution() {
    let app = Project::new();
    for (source, label, code) in [
        ("fn main(args: map) {}", "args", "KS_SIGNATURE"),
        ("fn main(env: string) {}", "env", "KS_SIGNATURE"),
        ("// λ\nmain()\nfn main() {}", "main", "KS_ENTRY_CALL"),
        (
            "fn helper() { main() }\nfn main() {}\nhelper()",
            "main",
            "KS_ENTRY_CALL",
        ),
    ] {
        app.write("tool.kscript", source);
        for args in [
            &["check", "tool.kscript"][..],
            &["run", "tool.kscript"],
            &["build", "tool.kscript", "--out", "bad"],
        ] {
            let diagnostic = app.invoke(args, Some(code));
            let offset = source.find(label).unwrap();
            assert_eq!(diagnostic["start"], offset);
            assert_eq!(diagnostic["end"], offset + label.len());
        }
    }
    assert!(!app.0.join("bad").exists());
}

#[test]
fn checks_do_not_execute_main_or_enable_capturing_setup_variables() {
    let app = Project::new();
    app.write(
        "tool.kscript",
        "fn main() { throw Unexpected 'Entry executed' }",
    );
    app.invoke(&["check", "tool.kscript"], None);
    app.invoke(&["run", "tool.kscript"], Some("KS_THROW"));
    app.write("tool.kscript", "var hidden = 1\nfn main() { echo hidden }");
    app.invoke(&["check", "tool.kscript"], Some("KS_NAME"));
    app.write("tool.kscript", "fn main() {}\nfn main() {}");
    app.invoke(&["check", "tool.kscript"], Some("KS_DUPLICATE"));
    // A nested declaration is a local function, never the entry.
    app.write(
        "tool.kscript",
        "if true { fn main() { throw Unexpected 'Entry executed' } }",
    );
    app.invoke(&["check", "tool.kscript"], None);
    assert_eq!(app.invoke(&["run", "tool.kscript"], None)["output"], "");
}

#[cfg(feature = "testing")]
#[test]
fn test_suites_never_invoke_an_entry_implicitly() {
    let app = Project::new();
    app.write(
        "app.test.kscript",
        "fn main() { assert(false) }\nfn testOne() { echo 'test' }",
    );
    app.write("script.test.kscript", "fn main(x: int) {}\nassert(true)");
    let result = app.invoke(&["test"], None);
    assert_eq!(result["passed"], 2);
    assert_eq!(result["cases"][0]["output"], "test\n");
}
