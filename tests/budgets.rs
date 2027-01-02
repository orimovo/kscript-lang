#![cfg(feature = "host")]
//! Operator budgets for trusted workers: `--deadline` and `--steps`, and nothing by default.
use std::{
    fs,
    io::Write as _,
    path::PathBuf,
    process::{Command, Output, Stdio},
    thread,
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

// About sixty million steps: over the count of a test.
const LONG: &str = "var total = 0
for i in 0..12000000 {
    total = total + 1
}
echo total
";

#[test]
fn only_a_flag_limits_the_steps_of_a_run() {
    let project = Project::new("steps", LONG);
    let output = project.run(&[]);
    assert!(output.status.success(), "{output:?}");
    for flags in [
        &["--steps", "1000"][..],
        &["--steps", "1000", "--deadline", "900"],
    ] {
        let output = project.run(flags);
        assert!(reports(&output, "KS_STEP_LIMIT"), "{flags:?} {output:?}");
    }
    // It says which option is in the way.
    for flag in ["--steps", "--deadline"] {
        let source = if flag == "--steps" { LONG } else { SLOW };
        let output = Project::new(flag, source).run(&[flag, "1"]);
        let read: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let said = read["diagnostics"][0]["message"].as_str().unwrap();
        assert!(said.contains(flag), "{read}");
    }
    let output = project.run(&["--steps", "200000000", "--deadline", "90000"]);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_test_and_a_built_program_have_the_steps_that_are_said() {
    let project = Project::new("counted", "echo 1");
    fs::write(project.0.join("long.test.kscript"), LONG).unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    };
    let output = cli(&["test", "long.test.kscript"]);
    assert!(reports(&output, "KS_STEP_LIMIT"), "{output:?}");
    fs::write(project.0.join("main.kscript"), LONG).unwrap();
    let app = project
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let output = cli(&["build", "main.kscript", "--out", app.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    let output = Command::new(&app).output().unwrap();
    assert_eq!(output.stdout, b"12000000\n", "{output:?}");
    // It has no clock and counts no steps, so it does not act as if it did.
    for flags in [["--steps", "1000"], ["--deadline", "1"]] {
        let output = Command::new(&app).args(flags).output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(output.stderr.starts_with(b"KS_USAGE"), "{output:?}");
    }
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
    let refused: &[(&str, &[&str])] = &[
        ("KS_GRANT", &["--deadline", "0"]),
        ("KS_GRANT", &["--deadline", "01"]),
        ("KS_GRANT", &["--deadline", "1.5"]),
        ("KS_GRANT", &["--deadline", "18446744073709551615"]),
        ("KS_GRANT", &["--deadline"]),
        ("KS_GRANT", &["--deadline", "5", "--deadline", "5"]),
        ("KS_USAGE", &["--deadline", "5", "--listen", "127.0.0.1:0"]),
        (
            "KS_USAGE",
            &["--serve", "--listen", "127.0.0.1:0", "--deadline", "5"],
        ),
        ("KS_GRANT", &["--steps", "0"]),
        ("KS_GRANT", &["--steps", "18446744073709551615"]),
        ("KS_GRANT", &["--steps", "1e6"]),
        ("KS_GRANT", &["--steps", "9", "--steps", "9"]),
        ("KS_USAGE", &["--steps", "9", "--listen", "127.0.0.1:0"]),
    ];
    for (code, flags) in refused {
        let output = project.run(flags);
        assert!(!output.status.success(), "{flags:?} {output:?}");
        assert!(reports(&output, code), "{flags:?} {output:?}");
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
    let output = Command::new(&app).args(["--steps", "10"]).output().unwrap();
    assert!(reports(&output, "KS_STEP_LIMIT"), "{output:?}");
    assert!(reports(&output, "--steps"), "{output:?}");
    let output = Command::new(&app)
        .args(["--deadline", "1"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(reports(&output, "KS_TIMEOUT"), "{output:?}");
    assert!(reports(&output, "--deadline"), "{output:?}");
}

// Many checks, each far under the steps that one call has.
const CHECKED: &str = "fn small(s: string): bool {
    var n = 0
    while n < 2000 { n += 1 }
    return true
}
type Small with [string] { check: small }
var raw: list = []
for i in 0..200 { raw = raw->push('a') }
let sure: list<Small> = raw
echo sure.length
";

#[test]
fn the_steps_of_a_check_count_for_the_run() {
    let project = Project::new("checks", CHECKED);
    assert!(project.run(&[]).status.success());
    let output = project.run(&["--steps", "100000"]);
    assert!(reports(&output, "KS_STEP_LIMIT"), "{output:?}");
}

#[test]
fn a_built_program_counts_the_steps_of_a_check() {
    // Only a built program with host calls has a step limit to give.
    let source = format!("import \"acme/config\" as config\nlet started = config.now()\n{CHECKED}");
    let project = Project::new("checks-built", &source);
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
    let locked = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&project.0)
        .args(["lock", "main.kscript"])
        .output()
        .unwrap();
    assert!(locked.status.success(), "{locked:?}");
    for backend in ["--native", "--fast"] {
        let app = project
            .0
            .join(format!("app{backend}{}", std::env::consts::EXE_SUFFIX));
        let built = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .args(["build", "main.kscript", "--out"])
            .arg(&app)
            .arg(backend)
            .output()
            .unwrap();
        assert!(built.status.success(), "{backend} {built:?}");
        assert!(
            Command::new(&app).output().unwrap().status.success(),
            "{backend}"
        );
        let output = Command::new(&app)
            .args(["--steps", "100000"])
            .output()
            .unwrap();
        assert!(reports(&output, "KS_STEP_LIMIT"), "{backend} {output:?}");
    }
}

// Each call takes few steps and much time, so only a look at the clock before
// each call ends the list of them.
const HEAVY: &str = "fn heavy(s: string): bool {
    var n = 0
    while n < 2 {
        let big = s->upper()
        n += 1
    }
    return true
}
type Heavy with [string] { check: heavy }
let text = 'a'->repeat(1000000)
var raw: list = []
for i in 0..300 { raw = raw->push(text) }
try {
    let sure: list<Heavy> = raw
    echo sure.length
} catch err {
    echo 'caught'
}
";

#[test]
fn a_deadline_ends_a_list_of_checks_and_is_no_wrong_value() {
    let project = Project::new("heavy-checks", HEAVY);
    let started = Instant::now();
    let output = project.run(&["--deadline", "1"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(reports(&output, "KS_TIMEOUT"), "{output:?}");
    assert!(!reports(&output, "caught"), "{output:?}");
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
}

// Another package could take the time of a task away.
#[test]
fn only_a_delegated_package_says_which_task_runs() {
    let project = Project::new("unnamed", "import \"acme/tasks\" as tasks\ntasks.over()");
    fs::create_dir(project.0.join("tasks")).unwrap();
    let write = |file: &str, contents: &str| fs::write(project.0.join(file), contents).unwrap();
    write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/tasks":{"path":"tasks"}}}"#,
    );
    write(
        "tasks/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/tasks","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    );
    write(
        "tasks/index.kscript",
        "export fn over() { hostRunning(\"\", 0s) }",
    );
    assert!(reports(&project.run(&[]), "KS_CALL"));
}

// A scheduler's library says which task runs and how long it has, so the run is
// held to that and the log names the task and the setting that gives it more.
#[test]
fn a_task_of_a_scheduler_has_its_own_time_and_is_named() {
    let project = Project::new("named", "");
    fs::create_dir(project.0.join("tasks")).unwrap();
    let write = |file: &str, contents: &str| fs::write(project.0.join(file), contents).unwrap();
    write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/tasks":{"path":"tasks","host":["ask"]}}}"#,
    );
    write(
        "tasks/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/tasks","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    );
    write(
        "tasks/index.kscript",
        "export fn running(task: string, limit: duration) { hostRunning(task, limit) }\n\
         export fn over() { hostRunning(\"\", 0s) }\n\
         export fn question(): string? => hostAsk(\"Name?\")\n",
    );
    // The body, the steps, and when the question is answered, if it ever is.
    let endless = "var n = 0\nwhile true { n = (n + 1) % 1000 }";
    let question = "echo tasks.question()";
    let cases = [
        (
            "steps",
            ("1h", endless),
            Some("10000"),
            None,
            Some("--steps"),
        ),
        ("time", ("1s", endless), None, None, Some("lease")),
        ("question", ("1s", question), None, None, Some("lease")),
        ("longer", ("30s", question), None, Some(2), None),
        (
            "after",
            ("1s", "tasks.over()\necho tasks.question()"),
            None,
            Some(2),
            None,
        ),
    ];
    for (name, (limit, body), steps, answered, setting) in cases {
        write(
            "main.kscript",
            &format!(
                "import \"acme/tasks\" as tasks\ntasks.running(\"nightly\", {limit})\n{body}\n"
            ),
        );
        let cli = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_kscript"))
                .current_dir(&project.0)
                .env_remove("KSCRIPT_ENV")
                .args(args)
                .output()
                .unwrap()
        };
        assert!(cli(&["lock", "main.kscript"]).status.success());
        let mut programs = vec![vec![
            env!("CARGO_BIN_EXE_kscript").to_owned(),
            "run".to_owned(),
            "main.kscript".to_owned(),
        ]];
        for backend in ["--native", "--fast"] {
            let app = project
                .0
                .join(format!("{name}{backend}{}", std::env::consts::EXE_SUFFIX));
            let app = app.to_str().unwrap();
            let built = cli(&["build", "main.kscript", "--out", app, backend]);
            assert!(built.status.success(), "{name} {backend} {built:?}");
            programs.push(vec![app.to_owned()]);
        }
        let check = |program: Vec<String>| {
            let mut command = Command::new(&program[0]);
            command.current_dir(&project.0).env_remove("KSCRIPT_ENV");
            command.args(&program[1..]);
            if let Some(steps) = steps {
                command.args(["--steps", steps]);
            }
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            // Kept open, so a question has no end of input to read.
            let mut input = child.stdin.take().unwrap();
            if let Some(seconds) = answered {
                thread::sleep(Duration::from_secs(seconds));
                input.write_all(b"Ada\n").unwrap();
            }
            let started = Instant::now();
            while child.try_wait().unwrap().is_none() {
                if started.elapsed() > Duration::from_secs(60) {
                    child.kill().unwrap();
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let output = child.wait_with_output().unwrap();
            drop(input);
            let said = String::from_utf8_lossy(&output.stderr);
            let named: Vec<(String, String)> = said
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter(|line| line["logger"] == "schedule")
                .map(|line| {
                    let field = |name: &str| line[name].as_str().unwrap_or_default().to_owned();
                    (field("task"), field("setting"))
                })
                .collect();
            let expected: Vec<(String, String)> = setting
                .map(|setting| ("nightly".to_owned(), setting.to_owned()))
                .into_iter()
                .collect();
            assert_eq!(named, expected, "{name} {program:?} {output:?}");
            assert_eq!(
                output.status.success(),
                setting.is_none(),
                "{name} {program:?} {output:?}"
            );
        };
        // Keep CPU-bound loops serial. Each waiting process has its own
        // pipes, and all three must finish before the project is rewritten.
        if body == endless {
            programs.into_iter().for_each(check);
        } else {
            thread::scope(|scope| {
                for program in programs {
                    scope.spawn(|| check(program));
                }
            });
        }
    }
}

// `3s` is refused as before, and the answer says what the flag takes.
#[test]
fn a_bad_budget_value_says_what_the_flag_takes() {
    let project = Project::new("worded", "echo 'zq9marker'\n");
    for (flags, says) in [
        (["--deadline", "3s"], "--deadline takes whole seconds"),
        (["--steps", "1e6"], "--steps takes a whole number"),
    ] {
        let output = project.run(&flags);
        assert!(reports(&output, "KS_GRANT"), "{output:?}");
        assert!(reports(&output, says), "{output:?}");
        assert!(!reports(&output, "zq9marker"), "{output:?}");
    }
}

/// A loop of plain instructions with a search of `items` numbers in each round.
fn mixed(items: usize) -> String {
    format!(
        "let list = 0..{items}
var s = 0
var n = 0
while n < 200 {{
    n += 1
    var j = 0
    while j < 150 {{
        j += 1
        s = s + j % 7
    }}
    if list->contains(-1) {{ s += 1 }}
}}
echo s
"
    )
}

/// The smallest `--steps` with which `ends` says that the program ends.
fn least(ends: impl Fn(&str) -> bool) -> u64 {
    let (mut low, mut high) = (0, 1 << 24);
    while high - low > 500 {
        let middle = (low + high) / 2;
        match ends(&middle.to_string()) {
            true => high = middle,
            false => low = middle,
        }
    }
    high
}

// The steps a run needs are its instructions and what its built-ins take, and
// a limit of that many is enough, interpreted and built.
#[test]
fn a_limit_of_what_a_run_takes_is_enough() {
    // 200 searches of 8,000 numbers take 200,000 steps, of 8 nearly none, and
    // the longer list takes a step an item to make.
    let work = 200 * (8000 / 8 - 1) + (8000 - 8);
    let within = |short: u64, long: u64, how: &str| {
        let wanted = short + work;
        assert!(
            long.abs_diff(wanted) < wanted / 100,
            "{how}: {long} for {wanted}"
        );
    };
    let [short, long] = [8, 8000].map(|items| {
        let project = Project::new(&format!("mixed-{items}"), &mixed(items));
        least(|steps| project.run(&["--steps", steps]).status.success())
    });
    within(short, long, "run");
    // A built program reads the limit when it has host calls, here the clock.
    let [short, long] = [8, 8000].map(|items| {
        let source = format!(
            "import \"acme/config\" as config\nlet started = config.now()\n{}",
            mixed(items)
        );
        let project = Project::new(&format!("mixed-built-{items}"), &source);
        fs::create_dir(project.0.join("config")).unwrap();
        let write =
            |file: &str, contents: &str| fs::write(project.0.join(file), contents).unwrap();
        write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/config":{"path":"config","host":["clock"]}}}"#,
        );
        write(
            "config/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/config","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
        );
        write("config/index.kscript", "export fn now(): int => hostClock()");
        let app = project
            .0
            .join(format!("app{}", std::env::consts::EXE_SUFFIX));
        for args in [
            vec!["lock", "main.kscript"],
            vec!["build", "main.kscript", "--out", app.to_str().unwrap()],
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
                .current_dir(&project.0)
                .env_remove("KSCRIPT_ENV")
                .args(&args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?} {output:?}");
        }
        least(|steps| {
            Command::new(&app)
                .args(["--steps", steps])
                .output()
                .unwrap()
                .status
                .success()
        })
    });
    within(short, long, "built");
}
