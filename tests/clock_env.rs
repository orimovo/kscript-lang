#![cfg(feature = "host")]
//! `hostEnv`: delegated in the manifest, granted at run time, and the value
//! never reaches a tool's output or a built program. `hostClock` and
//! `hostRandom` need no right in any package.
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
        crate::support::ended(args, &output);
        failure(&output)
    }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

fn failure(output: &Output) -> String {
    assert!(matches!(output.status.code(), Some(1 | 3)), "{output:?}");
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

// The library of these tests: the time, and `count` random bytes as text.
const FREE: &str = "export fn now(): int => hostClock()
export fn bytes(count: int): string => hostRandom(count)";

#[test]
fn every_package_reads_the_clock_and_random_bytes_without_a_right() {
    let project = Project::new("free", json!(["clock"]));
    // No "host" entry at all, and an old one for the clock changes nothing.
    let plain = r#"{"schemaVersion":1,"dependencies":{"acme/config":{"path":"config"}}}"#;
    let old = json!({"schemaVersion":1,"dependencies":{
        "acme/config":{"path":"config","host":["clock"]}}});
    project.library(FREE);
    project.write(
        "main.kscript",
        r#"import "acme/config" as config
echo config.now()
echo config.bytes(16)
echo config.bytes(16)
"#,
    );
    for manifest in [plain.to_owned(), old.to_string()] {
        project.write("kscript.json", &manifest);
        let _ = fs::remove_file(project.0.join("kscript.lock"));
        project.ok(&["lock", "main.kscript"]);
        let app = project
            .0
            .join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let app = app.to_str().unwrap();
        let _ = fs::remove_file(app);
        project.ok(&["build", "main.kscript", "--out", app]);
        for vm in [true, false] {
            let before = now();
            let output = if vm {
                project.ok(&["run", "main.kscript"])
            } else {
                project.command(app).output().unwrap()
            };
            assert!(output.status.success(), "{output:?}");
            let output = lines(&output, vm);
            assert!((before..=now()).contains(&output[0].parse().unwrap()));
            for drawn in &output[1..3] {
                assert_eq!(drawn.len(), 32);
                assert!(drawn.bytes().all(|b| b"0123456789abcdef".contains(&b)));
            }
            assert_ne!(output[1], output[2]);
        }
    }
    project.write("kscript.json", plain);
    for (count, ok) in [(-1, false), (0, false), (65536, true), (65537, false)] {
        project.write(
            "main.kscript",
            &format!("import \"acme/config\" as config\nlet drawn = config.bytes({count})\n"),
        );
        if ok {
            project.ok(&["run", "main.kscript"]);
        } else {
            let code = project.code(&["run", "main.kscript"]);
            assert_eq!(code, "KS_VALUE_LIMIT", "{count}");
        }
    }
    // The files of the application have no primitive. They go through a package.
    for call in ["hostClock()", "hostRandom(16)"] {
        project.write("main.kscript", &format!("echo {call}"));
        assert_eq!(
            project.code(&["check", "main.kscript"]),
            "KS_CALL",
            "{call}"
        );
    }
}

#[test]
fn random_bytes_cost_a_step_each() {
    let project = Project::new("cost", json!(["clock"]));
    project.library(FREE);
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/config":{"path":"config"}}}"#,
    );
    // 100 calls fit in the 50 million steps that are given, and 1,000 do not. One
    // step for each call would let both of them pass.
    for (calls, ok) in [(100, true), (1_000, false)] {
        project.write(
            "main.kscript",
            &format!(
                "import \"acme/config\" as config
var left = {calls}
while left > 0 {{
  let drawn = config.bytes(65536)
  left = left - 1
}}
"
            ),
        );
        let _ = fs::remove_file(project.0.join("kscript.lock"));
        project.ok(&["lock", "main.kscript"]);
        let app = project
            .0
            .join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let app = app.to_str().unwrap();
        let _ = fs::remove_file(app);
        project.ok(&["build", "main.kscript", "--out", app]);
        for vm in [true, false] {
            let output = if vm {
                project
                    .cli(&["run", "main.kscript", "--steps", "50000000"])
                    .output()
                    .unwrap()
            } else {
                project
                    .command(app)
                    .args(["--steps", "50000000"])
                    .output()
                    .unwrap()
            };
            if ok {
                assert!(output.status.success(), "{output:?}");
            } else {
                assert_eq!(failure(&output), "KS_STEP_LIMIT");
            }
        }
    }
}

#[test]
fn a_package_without_an_entry_gets_nothing_else() {
    let project = Project::new("nothing", json!(["clock"]));
    project.write(
        "main.kscript",
        "import \"acme/config\" as config\nlet x = config.f()\n",
    );
    let calls = [
        r#"hostEnv("HOME")"#,
        r#"hostRead("a")"#,
        r#"hostWrite("a", "b")"#,
        r#"hostDelete("a", false)"#,
        r#"hostExchange("a", "b")"#,
        r#"hostReceive("a")"#,
        r#"hostProcess(["a"], "")"#,
        r#"hostService(["a"])"#,
        r#"hostAsk("a")"#,
    ];
    for call in calls {
        project.library(&format!("export fn f(): any => {call}"));
        // Nothing was given, or only the clock of an older manifest.
        let plain = r#"{"schemaVersion":1,"dependencies":{"acme/config":{"path":"config"}}}"#;
        project.write("kscript.json", plain);
        assert_eq!(project.code(&["lock", "main.kscript"]), "KS_CALL", "{call}");
        project.grant(json!(["clock"]));
        assert_eq!(
            project.code(&["lock", "main.kscript"]),
            "KS_GRANT",
            "{call}"
        );
    }
}

#[cfg(feature = "testing")]
#[test]
fn a_test_holds_the_clock_until_its_case_ends() {
    let project = Project::new("held", json!(["clock"]));
    let manifest = |name: &str| {
        project.write(
            "kscript.json",
            &json!({"schemaVersion":1,"dependencies":{name:{"path":"config"}}}).to_string(),
        );
        project.write(
            "config/kscript.json",
            &json!({"schemaVersion":1,"name":name,"kind":"library","version":"1.0.0",
                "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}})
            .to_string(),
        );
        project.library(
            "export fn now(): int => hostClock()
export fn hold(at: int?) { hostSetClock(at) }",
        );
    };
    manifest("kscript/clock");
    project.write(
        "held.test.kscript",
        r#"import "kscript/clock" as clock
fn testHeld() {
    clock.hold(1000)
    assert(clock.now() == 1000)
    clock.hold(null)
    assert(clock.now() > 1000)
    clock.hold(2000)
    // 1970, whatever asks.
    assert(datetime.now()->toString() == "1970-01-01T00:00:02Z")
    assert(date.today().year == 1970)
    let later: date = "1970-01-02"
    assert(later->isFuture())
}
fn testTheNextCaseHasTheRealTime() {
    assert(clock.now() > 2000)
    assert(date.today().year > 1970)
}
"#,
    );
    let output = project.ok(&["test", "held.test.kscript"]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"]["passed"], 2, "{report}");
    project.write(
        "main.kscript",
        "import \"kscript/clock\" as clock\nclock.hold(1)\n",
    );
    assert_eq!(project.code(&["run", "main.kscript"]), "KS_TEST_ONLY");
    // Only the clock library can hold it.
    manifest("acme/config");
    project.write(
        "main.kscript",
        "import \"acme/config\" as config\necho config.now()\n",
    );
    assert_eq!(project.code(&["check", "main.kscript"]), "KS_CALL");
}
