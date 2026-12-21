#![cfg(feature = "host")]
//! `hostClock` and `hostEnv`: delegated in the manifest, granted at run time,
//! and the value never reaches a tool's output or a built program.
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command, process::Output};

const CANARY: &str = "canary-7f3a9c41";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new(label: &str, grants: Value) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-clock-env-{}-{label}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("config")).unwrap();
        let project = Self(root);
        project.grant(grants);
        project.write(
            "config/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/config","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
        );
        project.library(
            r#"export fn token(): string? => hostEnv("APP_TOKEN")
export fn now(): int => hostClock()"#,
        );
        project.write(
            "main.kscript",
            r#"import "acme/config" as config
let token = config.token()
if token == null {
  echo "unset"
} else {
  echo token
}
echo config.now()
"#,
        );
        project
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    fn library(&self, source: &str) {
        self.write("config/index.kscript", source);
    }

    fn grant(&self, grants: Value) {
        let manifest = json!({"schemaVersion":1,"dependencies":{
            "acme/config":{"path":"config","host":grants}}});
        self.write("kscript.json", &manifest.to_string());
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env_remove("APP_TOKEN");
        command
    }

    fn cli(&self, args: &[&str]) -> Command {
        let mut command = self.command(env!("CARGO_BIN_EXE_kscript"));
        command.args(args);
        command
    }

    fn ok(&self, args: &[&str]) -> Output {
        let output = self.cli(args).env("APP_TOKEN", CANARY).output().unwrap();
        assert!(output.status.success(), "{args:?} {output:?}");
        output
    }

    fn code(&self, args: &[&str]) -> String {
        let output = self.cli(args).env("APP_TOKEN", CANARY).output().unwrap();
        failure(&output)
    }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

fn failure(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(!contains(&output.stdout, CANARY));
    assert!(!contains(&output.stderr, CANARY));
    match serde_json::from_slice::<Value>(&output.stdout) {
        Ok(result) => result["diagnostics"][0]["code"].as_str().unwrap().into(),
        Err(_) => String::from_utf8_lossy(&output.stderr)
            .split_whitespace()
            .next()
            .unwrap()
            .into(),
    }
}

fn lines(output: &Output, vm: bool) -> Vec<String> {
    let text = if vm {
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        result["result"]["output"].as_str().unwrap().to_owned()
    } else {
        String::from_utf8(output.stdout.clone()).unwrap()
    };
    text.lines().map(str::to_owned).collect()
}

fn now() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

#[test]
fn vm_and_standalone_read_the_clock_and_only_granted_variables() {
    let project = Project::new("run", json!(["clock", "env:APP_TOKEN"]));
    project.ok(&["lock", "main.kscript"]);
    let app = project
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let app = app.to_str().unwrap();
    project.ok(&["build", "main.kscript", "--out", app]);
    // The variable was set during the build. Nothing may keep its value.
    assert!(!contains(&fs::read(app).unwrap(), CANARY));
    for action in ["check", "explain", "emit-rust"] {
        let output = project.ok(&[action, "main.kscript"]);
        assert!(!contains(&output.stdout, CANARY), "{action}");
        assert!(!contains(&output.stderr, CANARY), "{action}");
    }
    for vm in [true, false] {
        let run = |flags: &[&str], value: Option<&str>| {
            let mut command = if vm {
                project.cli(&["run", "main.kscript"])
            } else {
                project.command(app)
            };
            if let Some(value) = value {
                command.env("APP_TOKEN", value);
            }
            command.args(flags).output().unwrap()
        };
        let granted = ["--read-env", "APP_TOKEN"];
        let before = now();
        let output = run(&granted, Some(CANARY));
        assert!(output.status.success(), "{output:?}");
        let output = lines(&output, vm);
        assert_eq!(output[0], CANARY);
        assert!((before..=now()).contains(&output[1].parse().unwrap()));

        let output = run(&granted, None);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(lines(&output, vm)[0], "unset");

        for denied in [
            &[][..],
            &["--read-env", "OTHER"],
            &["--read-env", "*"],
            &["--read-env", "APP_TOKEN", "--read-env", "APP_TOKEN"],
        ] {
            assert_eq!(
                failure(&run(denied, Some(CANARY))),
                "KS_GRANT",
                "{denied:?}"
            );
        }
        let large = "x".repeat(16 * 1024 + 1);
        assert_eq!(failure(&run(&granted, Some(&large))), "KS_VALUE_LIMIT");
        let edge = "x".repeat(16 * 1024);
        assert!(run(&granted, Some(&edge)).status.success());
    }
}

#[test]
fn check_rejects_what_the_manifest_does_not_delegate() {
    let project = Project::new("check", json!(["clock", "env:OTHER"]));
    // Locking compiles the graph, so an ungranted name is never locked.
    assert_eq!(project.code(&["lock", "main.kscript"]), "KS_GRANT");
    assert!(!project.0.join("kscript.lock").exists());
}

// A delegated host call is allowed, but never inside a `parallel` entry.
#[test]
fn a_parallel_entry_cannot_reach_a_delegated_host_operation() {
    let project = Project::new("parallel", json!(["clock", "env:APP_TOKEN"]));
    project.write(
        "main.kscript",
        "import \"acme/config\" as config\nlet r = parallel { at: config.now() }\n",
    );
    assert_eq!(project.code(&["lock", "main.kscript"]), "KS_PARALLEL");
}

#[test]
fn a_changed_delegation_needs_another_lock_review() {
    let project = Project::new("lock", json!(["clock", "env:APP_TOKEN"]));
    assert_eq!(
        project.code(&["check", "main.kscript", "--locked"]),
        "KS_LOCK_MISSING"
    );
    project.ok(&["lock", "main.kscript"]);
    project.ok(&["check", "main.kscript", "--locked"]);
    project.grant(json!(["clock", "env:APP_TOKEN", "env:OTHER"]));
    for args in [
        &["check", "main.kscript", "--locked"][..],
        &["check", "main.kscript"],
    ] {
        assert_eq!(project.code(args), "KS_LOCK_DRIFT", "{args:?}");
    }
}

#[test]
fn names_are_literal_and_callers_need_the_same_delegation() {
    let project = Project::new("names", json!(["clock", "env:APP_TOKEN"]));
    for (source, code) in [
        (
            r#"export fn token(): string? => hostEnv("OTHER")"#,
            "KS_GRANT",
        ),
        (
            r#"export fn token(): string? { let name = "APP_TOKEN"
return hostEnv(name) }"#,
            "KS_ARGUMENT",
        ),
    ] {
        project.library(&format!("{source}\nexport fn now(): int => hostClock()"));
        assert_eq!(project.code(&["lock", "main.kscript"]), code, "{source}");
    }
    project.library(
        r#"export fn token(): string? => hostEnv("APP_TOKEN")
export fn now(): int => hostClock()"#,
    );
    // A delegation without the clock cannot read it.
    project.grant(json!(["env:APP_TOKEN"]));
    assert_eq!(project.code(&["lock", "main.kscript"]), "KS_GRANT");
    for bad in ["env:*", "env:", "env:lower", "env"] {
        project.grant(json!(["clock", bad]));
        assert_eq!(
            project.code(&["check", "main.kscript"]),
            "KS_MANIFEST",
            "{bad}"
        );
    }
    // The application itself has no primitive. It goes through a package.
    project.grant(json!(["clock", "env:APP_TOKEN"]));
    project.write("main.kscript", r#"echo hostEnv("APP_TOKEN")"#);
    assert_eq!(project.code(&["check", "main.kscript"]), "KS_CALL");
}

#[test]
fn a_runtime_fault_does_not_quote_the_value() {
    let project = Project::new("fault", json!(["clock", "env:APP_TOKEN"]));
    project.write(
        "main.kscript",
        r#"import "acme/config" as config
let token = config.token()
if token != null {
  let address: email = token
  echo address
}
"#,
    );
    project.ok(&["lock", "main.kscript"]);
    assert_eq!(
        project.code(&["run", "main.kscript", "--read-env", "APP_TOKEN"]),
        "KS_EMAIL"
    );
}
