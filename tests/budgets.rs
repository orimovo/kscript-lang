#![cfg(feature = "host")]
//! Operator budgets for trusted workers: `--deadline` and `--steps`, and nothing by default.
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    time::{Duration, Instant},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new(label: &str, source: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-budgets-{}-{label}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("main.kscript"), source).unwrap();
        Self(root)
    }

    fn run(&self, flags: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(["run", "main.kscript"])
            .args(flags)
            .output()
            .unwrap()
    }
}

fn reports(output: &Output, code: &str) -> bool {
    [&output.stdout, &output.stderr]
        .iter()
        .any(|bytes| String::from_utf8_lossy(bytes).contains(code))
}

// Each iteration copies a large list, so the clock runs out long before the
// steps do, on a slow or a fast build.
const SLOW: &str = "let items = 0..10000
var total = 0
for i in 0..1000000 {
    total = total + items->replaceAt(0, i)->first()
}
echo total
";

#[test]
fn a_run_deadline_stops_a_busy_program() {
    let project = Project::new("busy", SLOW);
    let started = Instant::now();
    let output = project.run(&["--deadline", "1"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(reports(&output, "KS_TIMEOUT"), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(60));
}

#[test]
fn a_run_deadline_leaves_a_quick_program_alone() {
    let project = Project::new("quick", "echo 1 + 2\n");
    let output = project.run(&["--deadline", "900"]);
    assert!(output.status.success(), "{output:?}");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["result"]["output"], "3");
}

// About sixty million steps: over the default budget.
const LONG: &str = "var total = 0
for i in 0..12000000 {
    total = total + 1
}
echo total
";

#[test]
fn the_step_budget_is_raised_or_lowered_only_by_the_operator() {
    let project = Project::new("steps", LONG);
    let output = project.run(&[]);
    assert!(reports(&output, "KS_STEP_LIMIT"), "{output:?}");
    let output = project.run(&["--steps", "1000", "--deadline", "900"]);
    assert!(reports(&output, "KS_STEP_LIMIT"), "{output:?}");
    let output = project.run(&["--steps", "200000000", "--deadline", "900"]);
    assert!(output.status.success(), "{output:?}");
}

// Ten steps an iteration, one of them the extra charge of a field read on a
// local. For some step budgets that charge is the only one to land on a
// multiple of the polling interval, which must not skip the poll.
const SKIPPING: &str = "let items = 0..10000
let m = { a: 1 }
var t = 0
var u = 0
for i in 0..100000000 {
    t = items->replaceAt(0, m.a)->first()
    u = -(t + 1)
}
echo t + u
";

#[test]
fn the_deadline_is_polled_whatever_the_step_budget() {
    let project = Project::new("skipping", SKIPPING);
    for offset in 0..16u64 {
        let steps = (4_000_000_000 - offset).to_string();
        let output = project.run(&["--deadline", "1", "--steps", &steps]);
        assert!(reports(&output, "KS_TIMEOUT"), "{steps} {output:?}");
    }
}

#[test]
fn a_bad_or_request_time_deadline_is_refused_before_execution() {
    let project = Project::new("refused", "echo 'zq9marker'\n");
    let refused: &[&[&str]] = &[
        &["--deadline", "0"],
        &["--deadline", "901"],
        &["--deadline", "01"],
        &["--deadline", "1.5"],
        &["--deadline"],
        &["--deadline", "5", "--deadline", "5"],
        &["--deadline", "5", "--listen", "127.0.0.1:0"],
        &["--serve", "--listen", "127.0.0.1:0", "--deadline", "5"],
        &["--steps", "100"],
        &["--steps", "0", "--deadline", "5"],
        &["--steps", "4000000001", "--deadline", "5"],
        &["--steps", "1e6", "--deadline", "5"],
        &["--steps", "9", "--steps", "9", "--deadline", "5"],
        &["--steps", "9", "--deadline", "5", "--listen", "127.0.0.1:0"],
    ];
    for flags in refused {
        let output = project.run(flags);
        assert!(!output.status.success(), "{flags:?} {output:?}");
        assert!(reports(&output, "KS_GRANT"), "{flags:?} {output:?}");
        assert!(!reports(&output, "zq9marker"), "{flags:?} {output:?}");
    }
}

// A built program reads run budgets when it has host calls, here the clock.
#[test]
fn a_built_program_honours_the_run_deadline() {
    let source = format!("import \"acme/config\" as config\nlet started = config.now()\n{SLOW}");
    let project = Project::new("built", &source);
    fs::create_dir(project.0.join("config")).unwrap();
    let write = |file: &str, contents: &str| fs::write(project.0.join(file), contents).unwrap();
    write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/config":{"path":"config","host":["clock"]}}}"#,
    );
    write(
        "config/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/config","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    );
    write(
        "config/index.kscript",
        "export fn now(): int => hostClock()",
    );
    let app = project
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let cli = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?} {output:?}");
    };
    cli(&["lock", "main.kscript"]);
    cli(&["build", "main.kscript", "--out", app.to_str().unwrap()]);
    let output = Command::new(&app)
        .args(["--steps", "10", "--deadline", "900"])
        .output()
        .unwrap();
    assert!(reports(&output, "KS_STEP_LIMIT"), "{output:?}");
    let output = Command::new(&app)
        .args(["--deadline", "1"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(reports(&output, "KS_TIMEOUT"), "{output:?}");
}
