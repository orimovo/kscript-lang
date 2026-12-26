// `kscript schedule` finds the project's schedule.kscript, runs it as an
// ordinary run with the same words, and starts it again when its round is
// over. The files here end their rounds themselves: kscript/schedule, which
// does it in an application, has its own tests in kscript-libraries.
#![cfg(all(feature = "host", feature = "ide"))]
use crate::edit_files::Project;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

/// `acme/files` in it stands in for `kscript/io`.
struct Scheduled(Project);

impl Scheduled {
    fn new(name: &str, source: Option<&str>) -> Self {
        let project = Project::new(&format!("schedule-{name}"));
        fs::create_dir_all(project.0.join("deep/er")).unwrap();
        if let Some(source) = source {
            project.write("schedule.kscript", source);
            let mut lock = Command::new(env!("CARGO_BIN_EXE_kscript"));
            lock.current_dir(&project.0).env_remove("KSCRIPT_ENV");
            let lock = lock.args(["lock", "schedule.kscript"]).output().unwrap();
            assert!(lock.status.success(), "{lock:?}");
        }
        Self(project)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.0.join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(self.path("deep/er"))
            .env_remove("KSCRIPT_ENV")
            .arg("schedule")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Rounds that have begun. Each leaves a letter.
    fn rounds(&self) -> usize {
        fs::read_to_string(self.path("rounds")).unwrap().len()
    }

    /// Starts the command with the right to change files here.
    fn start(&self, more: &[&str]) -> Child {
        fs::write(self.path("rounds"), "").unwrap();
        let root = self.path("");
        let root = root.to_str().unwrap();
        self.command(&[&["--read", root, "--edit", root], more].concat())
            .spawn()
            .unwrap()
    }
}

/// A round leaves its letter, then goes on with `rest`, which knows how many
/// rounds there have been.
fn counting(rest: &str) -> String {
    format!(
        r#"import "acme/files" as files
fn main(words?: list<string>): int {{
    let kept = files.append("rounds", "x")
    let round = files.text("rounds").length
    {rest}
}}
"#
    )
}

fn text(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn words_options_and_the_exit_code_are_those_of_a_run() {
    let project = Scheduled::new(
        "words",
        Some(
            r#"fn main(words?: list<string>): int {
    let given = words ?? []
    echo given->join("|")
    return given.length
}"#,
        ),
    );
    let output = project.run(&["run", "clean-up"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(text(&output).trim(), "run|clean-up");
    let output = project.run(&[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let output = project.run(&["once", "--json"]);
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["result"]["output"], "once");
    assert_eq!(output.status.code(), Some(1));
    // An option of a run keeps its meaning, and is no word.
    let output = project.run(&["--read", "nowhere"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!text(&output).contains("--read|nowhere"));
}

#[test]
fn a_project_without_the_file_is_told_what_to_write() {
    let project = Scheduled::new("none", None);
    let output = project.run(&["--json"]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(error["diagnostics"][0]["code"], "KS_ENTRY");
    let made = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(project.path("deep"))
        .env_remove("KSCRIPT_ENV")
        .args(["make", "schedule"])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let source = fs::read_to_string(project.path("schedule.kscript")).unwrap();
    let message = error["diagnostics"][0]["message"].as_str().unwrap();
    assert!(message.ends_with(&source));
}

#[test]
fn make_writes_the_calendar_time_that_every_says() {
    let project = Scheduled::new("every", None);
    let make = |more: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(project.path("deep"))
            .env_remove("KSCRIPT_ENV")
            .args([&["make", "schedule"], more].concat())
            .output()
            .unwrap()
    };
    for wrong in [
        &["--every", "7m"][..],
        &["--every", "90m"],
        &["--every", "5s"],
        &["--every", "0m"],
        &["nightly", "--every", "1d"],
    ] {
        let output = make(wrong);
        let error: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(error["diagnostics"][0]["code"], "KS_MAKE", "{wrong:?}");
    }
    for (every, cron) in [
        ("5m", "*/5 * * * *"),
        ("1h", "0 * * * *"),
        ("2h", "0 */2 * * *"),
        ("1d", "0 0 * * *"),
    ] {
        let output = make(&["--every", every, "--dry-run"]);
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        let source = reply["result"]["preview"]["schedule.kscript"].as_str();
        assert!(
            source.is_some_and(|s| s.contains(cron)),
            "{every}: {output:?}"
        );
    }
}

#[test]
fn a_round_that_is_over_is_followed_by_the_next_from_the_file_as_it_is() {
    let changed = "import \"acme/files\" as files\necho files.text(\"rounds\")";
    let source = counting(&format!(
        "if round == 3 {{ let changed = files.replace(\"schedule.kscript\", {changed:?}) }}\n    return 75"
    ));
    let project = Scheduled::new("rounds", Some(&source));
    let output = project.start(&[]).wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(text(&output).trim(), "xxx");
}

#[test]
fn only_a_later_failure_is_tried_again() {
    let first = Scheduled::new("first", Some(&counting("return 1")));
    let output = first.start(&[]).wait_with_output().unwrap();
    assert_eq!((output.status.code(), first.rounds()), (Some(1), 1));

    let source = counting("return round == 1 ? 75 : (round == 2 ? 1 : 0)");
    let later = Scheduled::new("later", Some(&source));
    let started = Instant::now();
    let output = later.start(&[]).wait_with_output().unwrap();
    assert_eq!((output.status.code(), later.rounds()), (Some(0), 3));
    assert!(started.elapsed() >= Duration::from_secs(10));
}

/// A service manager tells only the command. Its round holds the same output,
/// so the output ends when both have ended.
#[cfg(unix)]
#[test]
fn a_stop_ends_the_round_as_well() {
    let long = "var n = 0\n    while true { n = (n + 1) % 1000 }\n    return n";
    let budget = ["--deadline", "60", "--steps", "4000000000"];
    for (name, source, options) in [
        ("running", counting(long), &budget[..]),
        ("waiting", counting("return round == 1 ? 75 : 1"), &[]),
    ] {
        for signal in ["-INT", "-TERM"] {
            let project = Scheduled::new(&format!("{name}{signal}"), Some(&source));
            let command = project.start(options);
            let until = Instant::now() + Duration::from_secs(20);
            let begun = if options.is_empty() { 2 } else { 1 };
            while project.rounds() < begun {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(200));
            let id = command.id().to_string();
            let sent = Command::new("kill").args([signal, &id]).status().unwrap();
            assert!(sent.success());
            let started = Instant::now();
            let output = command.wait_with_output().unwrap();
            assert_eq!(output.status.code(), Some(130), "{output:?}");
            assert!(started.elapsed() < Duration::from_secs(3));
            assert_eq!(project.rounds(), begun);
        }
    }
}

#[test]
fn a_round_that_runs_out_of_steps_is_followed_by_the_next() {
    // The first round never ends by itself, and no option bounds it.
    let source = counting("var n = 0\n    while round == 1 { n = (n + 1) % 1000 }\n    return n");
    for (name, word, code, rounds) in [
        ("loop", None, 0, 2),
        ("once", Some("once"), 1, 2),
        ("by-hand", Some("run"), 3, 1),
    ] {
        let project = Scheduled::new(&format!("steps-{name}"), Some(&source));
        let command = project.start(word.as_slice());
        let output = command.wait_with_output().unwrap();
        let seen = (output.status.code(), project.rounds());
        assert_eq!(seen, (Some(code), rounds), "{name} {output:?}");
    }
}

#[test]
fn a_built_schedule_has_a_step_budget() {
    let source = counting("var n = 0\n    while round > 0 { n = (n + 1) % 1000 }\n    return n");
    let project = Scheduled::new("built", Some(&source));
    let root = project.path("");
    let root = root.to_str().unwrap();
    for backend in [None, Some("--native")] {
        let name = backend.unwrap_or("default");
        let app = project.path(&format!("app{name}{}", std::env::consts::EXE_SUFFIX));
        let built = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0.0)
            .args(["build", "schedule.kscript", "--out"])
            .arg(&app)
            .args(backend)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        fs::write(project.path("rounds"), "").unwrap();
        let output = Command::new(&app)
            .current_dir(&project.0.0)
            .args(["--read", root, "--edit", root])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("KS_STEP_LIMIT"), "{backend:?} {output:?}");
    }
}

#[test]
fn a_task_of_once_that_failed_stays_failed_over_the_next_rounds() {
    let project = Scheduled::new("failed", Some(&counting("return round == 1 ? 76 : 0")));
    let output = project.start(&["once"]).wait_with_output().unwrap();
    assert_eq!(
        (output.status.code(), project.rounds()),
        (Some(1), 2),
        "{output:?}"
    );
}

// The next round follows in the same process only where the library named the
// task that it ran. Without that, whoever started the program starts it again.
#[test]
fn a_built_schedule_begins_its_next_round_itself() {
    let rounds = "return round < 3 ? 75 : (round == 3 ? 76 : 0)";
    let named = format!("files.running(\"nightly\")\n    {rounds}");
    for (label, source, code, count) in [("named", &*named, 1, 4), ("unnamed", rounds, 75, 1)] {
        let project = Scheduled::new(label, Some(&counting(source)));
        let root = project.path("");
        let root = root.to_str().unwrap();
        for backend in [None, Some("--native")] {
            let name = backend.unwrap_or("default");
            let app = project.path(&format!("app{name}{}", std::env::consts::EXE_SUFFIX));
            let built = Command::new(env!("CARGO_BIN_EXE_kscript"))
                .current_dir(&project.0.0)
                .args(["build", "schedule.kscript", "--out"])
                .arg(&app)
                .args(backend)
                .output()
                .unwrap();
            assert!(built.status.success(), "{built:?}");
            fs::write(project.path("rounds"), "").unwrap();
            let output = Command::new(&app)
                .current_dir(&project.0.0)
                .args(["--read", root, "--edit", root])
                .output()
                .unwrap();
            let seen = (output.status.code(), project.rounds());
            assert_eq!(seen, (Some(code), count), "{label} {backend:?} {output:?}");
        }
    }
}
