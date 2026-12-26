//! `kscript worker` and `--jobs now`. Both make the application call the
//! handler of its own job, so no library ever needs the rights of a handler.
//! Small packages stand in for `kscript/job`, `kscript/queue` and
//! `kscript/worker`, which have their own tests in kscript-libraries.
#![cfg(all(feature = "host", feature = "ide"))]
use crate::edit_files::Project;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};
#[cfg(unix)]
use std::{
    process::Child,
    time::{Duration, Instant},
};

const QUEUE: &str = r#"export struct Queue { name: string }
export interface Prepared { job: string, payload: string }
export interface Answer { ok: bool, code: string }
export fn block(name: string): Queue => Queue(name: name)
fn atOnce(): bool => false
export fn stores(): bool => not atOnce()
fn own(): list<map> => projectBlocks("kscript/queue")
export fn command(words: list<string>): map => {text: own()->map(fn(item: map): any => item.block.name)->join(",")}
"#;
const JOB: &str = r#"import "kscript/queue" as store
export struct Spec { name: string, queues: list<store.Queue> }
export struct FieldType { name: string, nullable: bool, refinement: string?, default: any }
export fn block(name: string, queues: list<store.Queue>): Spec => Spec(name: name, queues: queues)
export fn requiredHandle(self: Spec, item: Self): bool => true
export fn field(self: Spec, name: string, type: FieldType): Spec => self
export fn prepare(self: Spec, payload: Self): store.Prepared => {job: self.name, payload: payload->toJson()}
export fn dispatch(self: Spec, payload: Self): int {
    if not store.stores() { throw NoStore "Nothing keeps it" }
    return 7
}
export fn fieldsOf(self: Spec, payload: string): any => payload->parseJson()
export fn optionalFailed(self: Spec, item: Self) {}
export fn ran(ok: bool): int => ok ? 0 : throw Refused "It answered false"
export fn perform(self: Spec, data: map): bool => self->handle(data)
"#;
/// It has no store. `--queue Send:2` names the job of every turn, until its
/// handler throws `Enough`.
const WORKER: &str = r#"import "kscript/job" as kjob
import "kscript/queue" as store
export struct Turn { code: int, job: string, data: map }
export fn take(jobs: list<kjob.Spec>, command: string?, names: string?, log: string): Turn {
    if command == "list" {
        echo jobs->map(fn(spec: kjob.Spec): string => spec.name)->join(",") + " {names ?? "all"} {log}"
        return Turn(code: 0, job: "", data: {})
    }
    let words = (names ?? "Send:2")->split(":")
    return Turn(code: 75, job: words[0], data: {n: words[1]->toInt()})
}
export fn settle(turn: Turn, answer: store.Answer, log: string): int {
    if log == "json" { echo {at: 1, job: turn.job, ok: answer.ok, code: answer.code}->toJson() }
    else { echo "{turn.job} {answer.ok} {answer.code}" }
    if answer.code == "Enough" => return 0
    if answer.code == "refused" => return 1
    return answer.ok ? 75 : 76
}
export struct Ended { code: int, failed: bool }
export fn close(turn: Turn, answer: store.Answer, log: string): Ended {
    // `Enough` only ends the test's loop.
    return Ended(code: settle(turn, answer, log), failed: not answer.ok and answer.code != "Enough")
}
export fn hookThrew(turn: Turn, err: any, log: string) { echo "hook of {turn.job} threw {err.type}" }
export fn answered(ok: bool): store.Answer => {ok: ok, code: ""}
export fn threw(err: any): store.Answer => {ok: false, code: err.type}
export fn refused(): store.Answer => {ok: false, code: "refused"}
"#;
/// `done` gets a letter from each turn, and `most` has a letter for each that
/// does something.
const JOBS: &str = r#"import "kscript/job" as job
import "kscript/queue" as queue
import "acme/files" as files
type Count with [int] { min: 0 }
export queue Mail {}
export job Send(queues: [Mail]) {
    n: Count
    fn handle(item: Send): bool {
        let kept = files.append("done", "x")
        if files.text("done").length > files.text("most").length { throw Enough "enough" }
        if item.n == 4 { throw Broken "no {item.n}" }
        if item.n == 5 { var i = 0
            while true { i = (i + 1) % 9 } }
        echo "sent {item.n} {files.text("size")}"
        return item.n > 1
    }
}
"#;
const MAIN: &str = r#"import "kscript/job" as job
import "kscript/queue" as queue
import "./jobs.kscript" as jobs
queue Reading {}
job Resize(queues: [Reading, jobs.Mail]) {
    n: int
    fn handle(item: Resize): bool { echo "resized {item.n}"
        return jobs.Send->handle({n: item.n}) }
}
fn main(what?: string) {
    if what == "send" { echo jobs.Send->dispatch(n: 2) }
    if what == "both" { echo Resize->dispatch(n: 3) }
    if what == "no" { echo jobs.Send->dispatch(n: 1) }
    if what == "handle" { echo Resize->handle({n: 2}) }
    if what == null { echo "the program ran" }
}
"#;

struct Jobs(Project);

impl Jobs {
    fn new(name: &str) -> Self {
        let project = Project::new(&format!("jobs-{name}"));
        let library = |name: &str, source: &str, uses: Value| {
            let folder = project.0.join(name);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("index.kscript"), source).unwrap();
            let manifest = json!({"schemaVersion":1,"name":format!("kscript/{name}"),"kind":"library",
                "version":"1.0.0","exports":{".":"index.kscript"},"capabilities":[],"dependencies":uses});
            fs::write(folder.join("kscript.json"), manifest.to_string()).unwrap();
        };
        let shared = |names: &[&str]| {
            let uses = names
                .iter()
                .map(|name| (name.to_string(), json!({"shared":true})));
            Value::Object(uses.collect())
        };
        library("queue", QUEUE, json!({}));
        library("job", JOB, shared(&["kscript/queue"]));
        library("worker", WORKER, shared(&["kscript/queue", "kscript/job"]));
        let command = project.0.join("queue/kscript.json");
        let manifest = fs::read_to_string(&command).unwrap();
        let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
        manifest["commands"] = json!({"queue":{"program":"command"}});
        fs::write(command, manifest.to_string()).unwrap();
        let jobs = Self(project);
        jobs.manifest(&["queue", "job", "worker"]);
        jobs.0.write("size", "40x40");
        jobs.0.write("done", "");
        jobs.0.write("most", "xxxx");
        jobs.0.write("jobs.kscript", JOBS);
        jobs.0.write("main.kscript", MAIN);
        // Later changes to the project's own files renew these.
        for more in [
            &["main.kscript"][..],
            &["main.kscript", "--env", "dev"],
            &["--tests"],
        ] {
            jobs.0.ok(&[&["lock"], more].concat());
        }
        jobs
    }

    fn manifest(&self, names: &[&str]) {
        let mut uses = json!({"acme/files":{"path":"files","host":["read","write","edit"]}});
        for name in names {
            uses[format!("kscript/{name}")] = json!({"path":name});
        }
        let manifest = json!({"schemaVersion":1,"dependencies":uses});
        self.0.write("kscript.json", &manifest.to_string());
    }

    /// The CLI or a built program, which works for this many turns.
    fn command(&self, program: Option<&Path>, turns: usize, args: &[&str]) -> Command {
        self.0.write("done", "");
        self.0.write("most", &"x".repeat(turns));
        let root = self.0.0.to_str().unwrap();
        let mut command = match program {
            Some(program) => Command::new(program),
            None => {
                let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
                command.arg("worker");
                command
            }
        };
        command
            .current_dir(&self.0.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .args(["--read", root, "--edit", root])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn work(&self, program: Option<&Path>, turns: usize, args: &[&str]) -> (Option<i32>, String) {
        let output = self.command(program, turns, args).output().unwrap();
        (output.status.code(), text(&output))
    }

    fn code(&self, args: &[&str]) -> String {
        code(&self.0.cli(args))
    }

    fn turns(&self) -> usize {
        fs::read_to_string(self.0.0.join("done")).unwrap().len()
    }
}

fn text(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// The code of the first problem in either stream.
fn code(output: &Output) -> String {
    let found = [&output.stdout, &output.stderr]
        .into_iter()
        .find_map(|text| {
            let data: Value = serde_json::from_slice(text).ok()?;
            Some(data["diagnostics"][0]["code"].as_str()?.to_owned())
        });
    found.unwrap_or_else(|| panic!("{output:?}"))
}

#[cfg(unix)]
fn until(check: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `fn failed` of a job runs in the application, so it has its rights, once
/// for a job that is given up and not for one that is done.
#[test]
fn the_failed_function_of_a_job_runs_with_the_rights_of_the_application() {
    let jobs = Jobs::new("failed");
    jobs.0.write(
        "jobs.kscript",
        &JOBS.replace(
            "    fn handle(item: Send): bool {",
            "    fn failed(item: Send) {\n        if item.n == 1 { throw Hook \"no\" }\n        let kept = files.append(\"lost\", \"{item.n};\")\n        echo \"lost {item.n}\"\n    }\n    fn handle(item: Send): bool {",
        ),
    );
    jobs.0.write("lost", "");
    let lost = || fs::read_to_string(jobs.0.0.join("lost")).unwrap();
    let (_, text) = jobs.work(None, 1, &["once", "--queue", "Send:2"]);
    assert!(text.contains("Send true"), "{text}");
    assert_eq!(lost(), "");
    let (_, text) = jobs.work(None, 1, &["once", "--queue", "Send:4"]);
    assert!(text.contains("lost 4"), "{text}");
    assert_eq!(lost(), "4;");
    // A function that throws is told of, and the job stays as it was settled.
    let (_, text) = jobs.work(None, 1, &["once", "--queue", "Send:1"]);
    assert!(text.contains("Send false"), "{text}");
    assert!(text.contains("hook of Send threw Hook"), "{text}");
    // The line of the job is still the one thing on standard output.
    let output = jobs
        .command(None, 1, &["once", "--json", "--queue", "Send:4"])
        .output()
        .unwrap();
    // Every line of standard output is that of a job.
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let line: Value = serde_json::from_str(line).unwrap();
        assert_eq!(line["job"], "Send", "{output:?}");
    }
    assert_eq!(lost(), "4;4;");
}

/// The application file gives the handler its time, so no library gets to
/// limit a run. A library from before says no time, and none is given.
#[test]
fn a_handler_is_stopped_at_the_time_the_worker_library_gives() {
    let jobs = Jobs::new("time");
    jobs.0.write(
        "worker/index.kscript",
        &format!("{WORKER}export fn timeLimit(turn: Turn): duration => 100ms\n"),
    );
    jobs.0.ok(&["lock", "main.kscript"]);
    let name = format!("app{}", std::env::consts::EXE_SUFFIX);
    let built = jobs.0.0.join(name);
    jobs.0
        .ok(&["build", "worker", "--out", built.to_str().unwrap()]);
    for program in [None, Some(built.as_path())] {
        let output = jobs
            .command(program, 1, &["once", "--queue", "Send:5"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("KS_TIMEOUT"), "{output:?}");
    }
    // The next turn has its own time.
    let (_, text) = jobs.work(None, 1, &["once", "--queue", "Send:2"]);
    assert!(text.contains("Send true"), "{text}");
}

/// A listener names its event, so two of one name would run for each other.
#[test]
fn two_events_of_one_name_are_refused() {
    let jobs = Jobs::new("events");
    fs::create_dir(jobs.0.0.join("event")).unwrap();
    jobs.0.write(
        "event/index.kscript",
        r#"export struct Event { name: string }
export struct FieldType { name: string, nullable: bool, refinement: string?, default: any }
export fn block(name: string): Event => Event(name: name)
export fn field(self: Event, name: string, type: FieldType): Event => self
"#,
    );
    jobs.0.write(
        "event/kscript.json",
        &json!({"schemaVersion":1,"name":"kscript/event","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}})
        .to_string(),
    );
    jobs.manifest(&["queue", "job", "worker", "event"]);
    let event = "import \"kscript/event\" as event\nexport event Deleted { id: int }\n";
    jobs.0.write("orders.kscript", event);
    jobs.0.write("people.kscript", event);
    jobs.0.write(
        "main.kscript",
        "import \"./orders.kscript\" as orders\necho 1\n",
    );
    jobs.0.ok(&["lock", "main.kscript"]);
    jobs.0.ok(&["check", "main.kscript"]);
    jobs.0.write(
        "main.kscript",
        "import \"./orders.kscript\" as orders\nimport \"./people.kscript\" as people\necho 1\n",
    );
    let found = jobs.0.cli(&["check", "main.kscript", "--json"]);
    assert_eq!(code(&found), "KS_DUPLICATE");
}

/// A worker finds the jobs of a file by its import alone, so no warning calls
/// such an import unused and `check --fix` leaves it.
#[test]
fn an_import_that_only_brings_jobs_is_not_unused() {
    let jobs = Jobs::new("imports");
    jobs.0
        .write("all.kscript", "import \"./jobs.kscript\" as jobs\n");
    for main in [
        "import \"./jobs.kscript\" as jobs\necho 1\n",
        "import \"./all.kscript\" as all\necho 1\n",
        "import \"./jobs.kscript\" { Send }\necho 1\n",
    ] {
        jobs.0.write("main.kscript", main);
        jobs.0.ok(&["lock", "main.kscript"]);
        let output = jobs.0.cli(&["check", "main.kscript", "--fix", "--json"]);
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["result"]["diagnostics"], json!([]), "{main}");
        let kept = fs::read_to_string(jobs.0.0.join("main.kscript")).unwrap();
        assert_eq!(kept, main);
        let listed = jobs.work(None, 0, &["list"]);
        assert_eq!(listed, (Some(0), "Send all text\n".into()), "{main}");
    }
}

/// The application calls each handler, which reads a file that no library may
/// read. The main program itself does not run.
#[test]
fn a_worker_calls_the_handlers_with_the_rights_of_the_program() {
    let jobs = Jobs::new("work");
    let built = |name: &str, more: &[&str]| {
        let path = jobs
            .0
            .0
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let out = path.to_str().unwrap().to_owned();
        jobs.0
            .ok(&[&["build", "worker", "--out", &out], more].concat());
        path
    };
    let mut programs = vec![None, Some(built("native", &["--native"]))];
    if cfg!(feature = "fast-build") {
        programs.push(Some(built("fast", &["--fast"])));
    }
    for program in &programs {
        let program = program.as_deref();
        let work = |turns: usize, job: &str| jobs.work(program, turns, &["once", "--queue", job]);
        let sent = "sent 2 40x40\nSend true \n";
        let done = format!("{sent}{sent}Send false Enough\n");
        assert_eq!(work(2, "Send:2"), (Some(0), done));
        let done = "resized 3\nsent 3 40x40\nResize true \nresized 3\nResize false Enough\n";
        assert_eq!(work(1, "Resize:3"), (Some(0), done.into()));
        // One that answers false, one that throws, and one that its own record refuses.
        let done = "sent 1 40x40\nSend false \nSend false Enough\n";
        assert_eq!(work(1, "Send:1"), (Some(1), done.into()));
        let done = "Send false Broken\nSend false Broken\nSend false Enough\n";
        assert_eq!(work(2, "Send:4"), (Some(1), done.into()));
        assert_eq!(work(1, "Send:-1"), (Some(1), "Send false refused\n".into()));
        let listed = jobs.work(program, 0, &["list", "--queue", "Mail,Reading"]);
        assert_eq!(listed, (Some(0), "Resize,Send Mail,Reading text\n".into()));
        assert_eq!(jobs.turns(), 0);
        assert_eq!(jobs.work(program, 0, &["--nothing"]).0, Some(2));
        // Without its right the worker ends, and the job is not settled.
        let mut bare = match program {
            Some(program) => Command::new(program),
            None => Command::new(env!("CARGO_BIN_EXE_kscript")),
        };
        if program.is_none() {
            bare.arg("worker");
        }
        let output = bare.current_dir(&jobs.0.0).arg("once").output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert!(!text(&output).contains("Send"));
    }
}

#[test]
fn a_worker_goes_on_after_a_job_that_never_ends() {
    let jobs = Jobs::new("steps");
    let name = format!("app{}", std::env::consts::EXE_SUFFIX);
    let built = jobs.0.0.join(name);
    jobs.0
        .ok(&["build", "worker", "--out", built.to_str().unwrap()]);
    let output = jobs
        .command(Some(&built), 1, &["once", "--queue", "Send:5"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("KS_STEP_LIMIT"));
    let output = jobs
        .command(None, 1, &["once", "--queue", "Send:5", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let line: Value = serde_json::from_str(text(&output).trim()).unwrap();
    assert_eq!(
        (&line["job"], &line["code"]),
        (&json!("Send"), &json!("Enough"))
    );
    // Problems are kept out of the lines.
    assert!(String::from_utf8_lossy(&output.stderr).contains("KS_STEP_LIMIT"));
    let output = jobs.command(None, 1, &["once", "--json"]).output().unwrap();
    assert_eq!(text(&output).lines().count(), 2);
    assert!(String::from_utf8_lossy(&output.stderr).contains("sent 2"));
}

#[test]
fn a_project_without_work_is_told_why() {
    let jobs = Jobs::new("none");
    jobs.0.write("main.kscript", "echo 1\n");
    assert_eq!(jobs.code(&["worker", "once"]), "KS_WORKER");
    jobs.0.write("main.kscript", MAIN);
    jobs.manifest(&["queue", "job"]);
    jobs.0.ok(&["lock", "main.kscript"]);
    assert_eq!(jobs.code(&["worker", "once"]), "KS_WORKER");
    jobs.manifest(&["queue", "job", "worker"]);
    jobs.0.ok(&["lock", "main.kscript"]);
    // A stored job has only a name to find its handler by.
    jobs.0
        .write("main.kscript", &MAIN.replace("Resize", "Send"));
    assert_eq!(jobs.code(&["worker", "once"]), "KS_DUPLICATE");
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&jobs.0.0)
        .env("KSCRIPT_ENV", "prod")
        .args(["worker", "once"])
        .output()
        .unwrap();
    assert_eq!(code(&output), "KS_TOOL_ENVIRONMENT");
    // The same when it is named with the command, and dev has a lock of its own.
    let prod = jobs.code(&["worker", "once", "--env", "prod"]);
    assert_eq!(prod, "KS_TOOL_ENVIRONMENT");
}

#[test]
fn a_worker_takes_an_environment_and_lists_on_standard_output() {
    let jobs = Jobs::new("list");
    // Before the rights, and with another process that gets it too.
    for words in [&["--env", "dev"][..], &["--env", "dev", "--workers", "2"]] {
        assert_eq!(jobs.work(None, 1, words).0, Some(0));
    }
    let words = ["list", "--json"];
    let output = jobs.command(None, 0, &words).output().unwrap();
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(text(&output), "Resize,Send all json\n");
}

/// A `.env` file can name production as well. Then no command for development
/// goes on, and an environment of the project's own gets its worker.
#[test]
fn a_file_that_names_production_ends_what_is_for_development() {
    let jobs = Jobs::new("dotenv");
    // Also in a project that declares no environments.
    jobs.0.write(".env", "KSCRIPT_ENV=production\n");
    assert_eq!(jobs.code(&["worker", "once"]), "KS_TOOL_ENVIRONMENT");
    assert_eq!(jobs.code(&["queue"]), "KS_TOOL_ENVIRONMENT");
    fs::remove_file(jobs.0.0.join(".env")).unwrap();
    let manifest = fs::read_to_string(jobs.0.0.join("kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    manifest["environments"] = json!({"production":{},"staging":{}});
    jobs.0.write("kscript.json", &manifest.to_string());
    jobs.0.ok(&["lock", "main.kscript"]);
    for words in [
        &["--env", "staging"][..],
        &["--env", "staging", "--workers", "2"],
    ] {
        assert_eq!(jobs.work(None, 1, words).0, Some(0), "{words:?}");
    }
    jobs.0.write(".env", "KSCRIPT_ENV=production\n");
    assert_eq!(jobs.code(&["worker", "once"]), "KS_TOOL_ENVIRONMENT");
    assert_eq!(jobs.code(&["queue"]), "KS_TOOL_ENVIRONMENT");
    let now = ["run", "main.kscript", "send", "--jobs", "now"];
    assert_eq!(jobs.code(&now), "KS_JOBS_NOW");
    let named = [&now[..], &["--env", "production"]].concat();
    assert_eq!(jobs.code(&named), "KS_JOBS_NOW");
}

/// A handler reads the settings of the environment that a run of the main
/// program has. One with the name of production never takes the shortcuts.
#[test]
fn a_worker_has_the_settings_of_its_environment() {
    let jobs = Jobs::new("settings");
    fs::create_dir(jobs.0.0.join("settings")).unwrap();
    let library = include_str!("support/stand_ins/settings.kscript");
    jobs.0.write("settings/index.kscript", library);
    let manifest = json!({"schemaVersion":1,"name":"acme/settings","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}});
    jobs.0.write("settings/kscript.json", &manifest.to_string());
    let path = jobs.0.0.join("kscript.json");
    let mut manifest: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    manifest["dependencies"]["acme/settings"] = json!({"path":"settings","host":["settings"]});
    manifest["environments"] = json!({"staging":{},"production":{}});
    fs::write(&path, manifest.to_string()).unwrap();
    let main = MAIN.replace("resized {item.n}", "resized {App.port}");
    jobs.0.write(
        "main.kscript",
        &format!("import \"acme/settings\" as settings\nsettings App {{ port: int }}\n{main}"),
    );
    jobs.0.write(".env", "PORT=1\n");
    jobs.0.write(".env.staging", "PORT=2\n");
    jobs.0.ok(&["lock", "main.kscript"]);
    for (words, port) in [
        (&["--env", "none"][..], "1"),
        (&["--env", "staging"], "2"),
        (&["--env", "staging", "--workers", "2"], "2"),
        // Its file is the only one here.
        (&[], "2"),
    ] {
        let work = [words, &["--queue", "Resize:3"]].concat();
        let (status, text) = jobs.work(None, 1, &work);
        assert_eq!(status, Some(0), "{words:?} {text}");
        assert!(text.contains(&format!("resized {port}\n")), "{text}");
    }
    let now = ["run", "main.kscript", "both", "--jobs", "now"];
    let refused = |words: &[&str]| jobs.code(words);
    // A run at once has the environment too, and then stops at the file.
    let staging = [&now[..], &["--env", "staging"]].concat();
    assert_eq!(refused(&staging), "KS_EDIT");
    let production = |words: &[&str]| refused(&[words, &["--env", "production"]].concat());
    assert_eq!(production(&["worker", "once"]), "KS_TOOL_ENVIRONMENT");
    assert_eq!(production(&now), "KS_JOBS_NOW");
    jobs.0.write(".env", "KSCRIPT_ENV=production\n");
    assert_eq!(refused(&["worker", "once"]), "KS_TOOL_ENVIRONMENT");
    assert_eq!(refused(&now), "KS_JOBS_NOW");
    assert_eq!(refused(&["worker", "--env", "nobody"]), "KS_ENVIRONMENT");
}

/// Names of the program that the made worker uses itself.
#[test]
fn a_program_may_use_any_name() {
    let jobs = Jobs::new("names");
    let renamed = MAIN
        .replace("\"kscript/queue\" as queue", "\"kscript/queue\" as log")
        .replace("queue Reading", "log Reading");
    let own = "fn command(): int => 1\nfn kscriptWorker(): int => 2\n";
    jobs.0.write("main.kscript", &format!("{renamed}{own}"));
    assert_eq!(jobs.work(None, 1, &["once"]).0, Some(0));
}

/// The first signal lets the job that runs come to its end.
#[cfg(unix)]
#[test]
fn a_stop_ends_the_worker_and_its_processes() {
    let jobs = Jobs::new("stop");
    let stop = |child: Child, times: usize| {
        for _ in 0..times {
            let id = child.id().to_string();
            assert!(
                Command::new("kill")
                    .args(["-TERM", &id])
                    .status()
                    .unwrap()
                    .success()
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        let started = Instant::now();
        let output = child.wait_with_output().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(output.status.code(), Some(130), "{output:?}");
    };
    for workers in ["1", "3"] {
        let child = jobs
            .command(None, 100_000, &["--workers", workers])
            .spawn()
            .unwrap();
        until(|| jobs.turns() > 2);
        stop(child, 1);
        let turns = jobs.turns();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(jobs.turns(), turns, "a process goes on");
    }
    // The second one does not wait for a job that has a long way to go.
    let long = [
        "--queue",
        "Send:5",
        "--steps",
        "4000000000",
        "--deadline",
        "60",
    ];
    let child = jobs.command(None, 9, &long).spawn().unwrap();
    until(|| jobs.turns() > 0);
    std::thread::sleep(Duration::from_millis(200));
    stop(child, 2);
    for count in ["0", "17", "x"] {
        assert_eq!(jobs.work(None, 0, &["--workers", count]).0, Some(2));
    }
}

#[test]
fn a_job_runs_where_it_is_dispatched() {
    let jobs = Jobs::new("now");
    let root = jobs.0.0.to_str().unwrap().to_owned();
    let run = |what: &str, more: &[&str]| {
        let args = [
            &[
                "run",
                "main.kscript",
                what,
                "--read",
                &root,
                "--edit",
                &root,
            ],
            more,
        ]
        .concat();
        jobs.0.cli(&args)
    };
    let output = |what: &str, more: &[&str]| {
        let output = run(what, more);
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        data["result"]["output"].as_str().map(str::to_owned)
    };
    let now = ["--jobs", "now"];
    assert_eq!(output("send", &[]).unwrap(), "7");
    assert_eq!(output("send", &now).unwrap(), "sent 2 40x40\n0");
    // Also a handler that is not exported, and one that calls another.
    assert_eq!(output("both", &now).unwrap(), "resized 3\nsent 3 40x40\n0");
    assert_eq!(
        output("handle", &[]).unwrap(),
        "resized 2\nsent 2 40x40\ntrue"
    );
    assert_eq!(code(&run("no", &now)), "KS_THROW");
    // Without a right, whoever calls.
    let bare = ["run", "main.kscript"];
    for more in [&["handle"][..], &["send", "--jobs", "now"]] {
        assert_eq!(jobs.code(&[&bare[..], more].concat()), "KS_EDIT");
        let read = [&bare[..], more, &["--edit", &root]].concat();
        assert_eq!(jobs.code(&read), "KS_GRANT");
    }
    for args in [
        &["serve", "main.kscript"][..],
        &["build", "main.kscript", "--out", "x"],
        &["worker", "once"],
        &["queue"],
        &["check", "main.kscript"],
    ] {
        assert_eq!(jobs.code(&[args, &now].concat()), "KS_JOBS_NOW");
    }
    // Another value is refused, and no program has a parameter of that name.
    let output = jobs
        .0
        .cli(&["run", "main.kscript", "send", "--jobs", "later"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn a_test_runs_jobs_at_once() {
    let jobs = Jobs::new("test");
    jobs.0.write(
        "send.test.kscript",
        "import \"kscript/job\" as job\nimport \"./jobs.kscript\" as jobs\nfn testSends() { assert(jobs.Send->dispatch(n: 2) == 0) }\n",
    );
    let root = jobs.0.0.to_str().unwrap();
    let test = ["test", "send.test.kscript", "--read", root, "--edit", root];
    jobs.0.ok(&[&test[..], &["--jobs", "now"]].concat());
    assert_eq!(jobs.0.cli(&test).status.code(), Some(1));
}

/// A library that would call the handler still has too few rights, and no
/// library calls one of a job by hand.
#[test]
fn a_library_never_runs_a_handler() {
    let jobs = Jobs::new("library");
    let performed = "import \"kscript/job\" as job\nimport \"./jobs.kscript\" as jobs\n";
    let call = format!("{performed}echo job.perform(jobs.Send(), {{n: 2}})\n");
    jobs.0.write("main.kscript", &call);
    let root = jobs.0.0.to_str().unwrap();
    for more in [&[][..], &["--jobs", "now"]] {
        let args = [&["run", "main.kscript", "--read", root], more].concat();
        assert_eq!(jobs.code(&args), "KS_GRANT");
    }
    // A job that its file keeps to itself.
    let kept = JOBS.replace("export job", "job");
    jobs.0.write("jobs.kscript", &kept);
    let main = format!("{performed}echo jobs.Send->handle({{n: 2}})\n");
    jobs.0.write("main.kscript", &main);
    assert_ne!(
        jobs.0.cli(&["check", "main.kscript"]).status.code(),
        Some(0)
    );
}

/// `kscript queue`: a library sees the blocks of its own kind in its command,
/// also those of the main program, which name each other. In any other program
/// it sees none.
#[test]
fn a_command_sees_the_blocks_of_its_own_library() {
    let jobs = Jobs::new("own");
    let output = jobs.0.cli(&["queue", "--json"]);
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut names: Vec<_> = data["result"]["text"]
        .as_str()
        .unwrap()
        .split(',')
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Mail", "Reading"]);
    let source = format!("{MAIN}\nfn own(): any => queue.command([]).text\n");
    let source = source.replace("echo \"the program ran\"", "echo own()");
    jobs.0.write("main.kscript", &source);
    let output = jobs.0.cli(&["run", "main.kscript"]);
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["result"]["output"], "", "{output:?}");
}

/// A built worker ends as `kscript worker` does, and each of them ends by
/// itself after `--max-time`.
#[test]
fn a_worker_ends_after_its_job_when_it_is_asked_to() {
    let jobs = Jobs::new("ends");
    let name = format!("app{}", std::env::consts::EXE_SUFFIX);
    let built = jobs.0.0.join(name);
    jobs.0
        .ok(&["build", "worker", "--out", built.to_str().unwrap()]);
    for program in [None, Some(built.as_path())] {
        let started = Instant::now();
        let child = jobs.command(program, 100_000, &["--max-time", "1"]);
        let mut child = child;
        let output = child.output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(started.elapsed() >= Duration::from_secs(1));
        assert!(jobs.turns() > 0);
        for wrong in ["0", "x"] {
            assert_eq!(jobs.work(program, 0, &["--max-time", wrong]).0, Some(2));
        }
    }
    #[cfg(unix)]
    {
        let signal = |id: u32| {
            let sent = Command::new("kill")
                .args(["-TERM", &id.to_string()])
                .status();
            assert!(sent.unwrap().success());
            std::thread::sleep(Duration::from_millis(200));
        };
        let child = jobs.command(Some(&built), 100_000, &[]).spawn().unwrap();
        until(|| jobs.turns() > 2);
        signal(child.id());
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(130), "{output:?}");
        let turns = jobs.turns();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(jobs.turns(), turns, "a process goes on");
        // The second one does not wait for the job.
        let long = [
            "--queue",
            "Send:5",
            "--steps",
            "4000000000",
            "--deadline",
            "60",
        ];
        let child = jobs.command(Some(&built), 9, &long).spawn().unwrap();
        until(|| jobs.turns() > 0);
        std::thread::sleep(Duration::from_millis(200));
        signal(child.id());
        signal(child.id());
        let output = child.wait_with_output().unwrap();
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(output.status.signal(), Some(15), "{output:?}");
    }
}

/// `serve --with-worker` runs the jobs beside the server with the rights typed
/// for it, again from the files after a change, and ends them with the server.
#[cfg(unix)]
#[test]
fn a_server_can_run_the_worker_beside_it() {
    use std::io::{BufRead, BufReader};
    let jobs = Jobs::new("beside");
    fs::create_dir(jobs.0.0.join("web")).unwrap();
    jobs.0.write(
        "web/index.kscript",
        "export fn head(): string => hostReceive(\"\\r\\n\\r\\n\")\n",
    );
    jobs.0.write(
        "web/kscript.json",
        &json!({"schemaVersion":1,"kind":"library","name":"acme/web","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":{}})
        .to_string(),
    );
    let manifest = fs::read_to_string(jobs.0.0.join("kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    manifest["dependencies"]["acme/web"] = json!({"path":"web","host":["listen"]});
    jobs.0.write("kscript.json", &manifest.to_string());
    jobs.0.write(
        "web.kscript",
        "import \"acme/web\" as web\necho web.head()\n",
    );
    // A round of the scheduler leaves a letter and is followed by the next.
    jobs.0.write(
        "schedule.kscript",
        "import \"acme/files\" as files\nfn main(words?: list<string>): int {\n    let kept = files.append(\"rounds\", \"x\")\n    return 75\n}\n",
    );
    jobs.0.write("rounds", "");
    jobs.0.ok(&["lock", "schedule.kscript"]);
    jobs.0.ok(&["lock", "web.kscript"]);
    jobs.0.ok(&["lock", "main.kscript"]);
    jobs.0.write("done", "");
    jobs.0.write("most", &"x".repeat(1_000_000));
    let root = jobs.0.0.to_str().unwrap();
    let serve = |more: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(&jobs.0.0)
            .env_remove("KSCRIPT_ENV")
            .args(["serve", "web.kscript"])
            .args(["--listen", "127.0.0.1:0", "--read", root, "--edit", root])
            .args(more)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        command
    };
    // A server in use has its worker as a program of its own.
    let mut refused = serve(&["--with-worker", "--locked"]);
    let refused = refused.stdout(Stdio::piped()).output().unwrap();
    assert_eq!(code(&refused), "KS_TOOL_ENVIRONMENT");
    assert_eq!(jobs.turns(), 0);
    let mut server = serve(&["--with-worker", "--with-scheduler"])
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(server.stderr.take().unwrap());
    std::thread::spawn(move || {
        let mut line = String::new();
        while lines.read_line(&mut line).is_ok_and(|read| read > 0) {
            line.clear();
        }
    });
    let rounds = || fs::read_to_string(jobs.0.0.join("rounds")).unwrap().len();
    until(|| jobs.turns() > 2 && rounds() > 1);
    let changed = JOBS.replace("\"x\")", "\"y\")");
    jobs.0.write("jobs.kscript", &changed);
    until(|| {
        fs::read_to_string(jobs.0.0.join("done"))
            .unwrap()
            .contains('y')
    });
    server.kill().unwrap();
    server.wait().unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let done = (jobs.turns(), rounds());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((jobs.turns(), rounds()), done, "a process goes on");
}
