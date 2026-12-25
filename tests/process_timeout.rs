//! `hostProcess(args, timeout)`: the program's own time limit, 5s unless set,
//! inside whatever request or run deadline already applies.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{env::consts::EXE_SUFFIX, fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-timeout-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        fs::create_dir(project.0.join("runner")).unwrap();
        project.write(
            "runner/kscript.json",
            &json!({"schemaVersion":1,"kind":"library","name":"acme/runner","version":"1.0.0",
                "exports":{".":"index.kscript"},"dependencies":{}})
            .to_string(),
        );
        project.write(
            "runner/index.kscript",
            "export fn unset(args: list<string>): map => hostProcess(args)\n\
             export fn within(args: list<string>, timeout: duration): map => hostProcess(args, timeout)",
        );
        project.write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/runner":{"path":"runner","host":["exec"]}}}"#,
        );
        // Sleeps for the milliseconds in its first argument.
        project.write(
            "sleep.rs",
            "fn main() { let ms = std::env::args().nth(1).map_or(0, |a| a.parse().unwrap()); \
             std::thread::sleep(std::time::Duration::from_millis(ms)); }",
        );
        let build = Command::new("rustc")
            .current_dir(&project.0)
            .args(["--edition=2024", "sleep.rs", "-o"])
            .arg(project.helper())
            .output()
            .unwrap();
        assert!(build.status.success(), "{build:?}");
        // A new executable can start slowly. Do not spend a limit on that.
        assert!(Command::new(project.helper()).status().unwrap().success());
        project
    }
    fn helper(&self) -> PathBuf {
        self.0.join(format!("sleeper{EXE_SUFFIX}"))
    }
    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }
    fn cli(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
    /// The error code of running `call`, or `None` when it succeeds.
    fn run(&self, call: &str, flags: &[&str]) -> Option<String> {
        let source = format!("import \"acme/runner\" as runner\necho runner.{call}.code");
        self.write("main.kscript", &source);
        let (status, data) = self.cli(&["lock", "main.kscript"]);
        assert_eq!(status, Some(0), "{data}");
        let helper = self.helper();
        let mut args = vec!["run", "main.kscript", "--exec", helper.to_str().unwrap()];
        args.extend(flags);
        let (status, data) = self.cli(&args);
        if status == Some(0) {
            assert_eq!(data["result"]["output"], "0", "{call}: {data}");
            return None;
        }
        Some(data["diagnostics"][0]["code"].as_str().unwrap().to_owned())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_program_has_its_own_time_limit() {
    let p = Project::new("limit");
    for (call, expected) in [
        ("unset(['0'])", None),
        ("unset(['8000'])", Some("KS_PROCESS_TIMEOUT")),
        ("within(['3000'], 100ms)", Some("KS_PROCESS_TIMEOUT")),
        // Longer than the default, so the parameter raises the limit.
        ("within(['6000'], 30s)", None),
        ("within(['0'], 15m)", None),
        ("within(['0'], 0ms)", Some("KS_VALUE_LIMIT")),
        ("within(['0'], 901s)", Some("KS_VALUE_LIMIT")),
    ] {
        assert_eq!(p.run(call, &[]).as_deref(), expected, "{call}");
    }
}

/// A package that may run a program gets none of the variables, folders and
/// input that `kscript/process` gives for the application.
#[test]
fn a_package_does_not_say_how_a_program_runs() {
    let p = Project::new("how");
    p.write(
        "runner/index.kscript",
        "export fn code(): map => hostProcess([], 5s, {keep: [\"PATH\"]})",
    );
    p.write("main.kscript", "import \"acme/runner\" as r\necho r.code()");
    let (status, data) = p.cli(&["lock", "main.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_ARGUMENT", "{data}");
}

#[test]
fn a_run_deadline_still_bounds_the_program() {
    let p = Project::new("deadline");
    let code = p.run("within(['8000'], 30s)", &["--deadline", "1"]);
    assert_eq!(code.as_deref(), Some("KS_TIMEOUT"));
}

#[test]
fn a_standalone_program_keeps_the_limit() {
    let p = Project::new("standalone");
    p.write(
        "main.kscript",
        "import \"acme/runner\" as runner\necho runner.within(['3000'], 100ms).code",
    );
    let (status, data) = p.cli(&["lock", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let app = p.0.join(format!("app{EXE_SUFFIX}"));
    let (status, data) = p.cli(&["build", "main.kscript", "--out", app.to_str().unwrap()]);
    assert_eq!(status, Some(0), "{data}");
    let output = Command::new(app)
        .arg("--exec")
        .arg(p.helper())
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        error.split_whitespace().next(),
        Some("KS_PROCESS_TIMEOUT"),
        "{output:?}"
    );
}
