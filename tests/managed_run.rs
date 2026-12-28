//! `kscript run` with sidecars and steps from the released library, and
//! programs that only write down how they were started.
#![cfg(all(unix, feature = "host"))]
use crate::support;
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Writes down what lies in each mounted file, and who may read it.
const DOCKER: &str = r#"
case "$1 $2" in
    "image inspect") [ ! -e "${0%/*}/missing" ];;
    "run "*)
        for word in "$@"; do
            case "$word" in type=bind,source=*)
                file=${word#type=bind,source=}; file=${file%%,target=*}
                printf '%s\t%s\t%s\t%s\n' "$word" "$(cat "$file")" "$(ls -l "$file" | cut -c1-10)" "$(ls -ld "${file%/*}" | cut -c1-10)" >>"${0%/*}/files";;
            esac
        done
        printf '%064d\n' 1;;
esac"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    /// `setup` is what the `local` environment returns.
    fn new(label: &str, setup: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-managed-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        for (name, extra) in [("docker", DOCKER), ("record", "")] {
            let path = project.0.join(name);
            // Words stay apart: a start is one line, its arguments have a tab between them.
            let script = format!(
                "#!/bin/sh\nset -e\n{{\n    printf '%s\\t%s\\t%s' {name} \"${{APP_MODE-}}\" \"${{APP_KEY-}}\"\n    printf '\\t%s' \"$@\"\n    echo\n}} >>'{}/trace'\n{extra}\n",
                project.0.display()
            );
            fs::write(&path, script).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        project.run(&["lib", "add", "kscript/run"]).unwrap();
        fs::write(project.0.join("main.kscript"), "echo 'done'\n").unwrap();
        fs::write(project.0.join(".env.local"), "APP_KEY=fixture\n").unwrap();
        fs::write(
            project.0.join("environments.kscript"),
            format!(
                "import \"kscript/run\" as environment\nenvironment local(default) {{\n    fn build(setup: Setup) {{\n        let image = \"registry.example.org/team/app@sha256:\" + \"a\"->repeat(64)\n        return {setup}\n    }}\n}}\n"
            ),
        )
        .unwrap();
        project.run(&["deploy", "--lock"]).unwrap();
        project
    }

    /// The result, or the code of the refusal.
    fn run(&self, args: &[&str]) -> Result<Value, String> {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .args(args)
            .output()
            .unwrap();
        let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        if output.status.success() {
            return Ok(reply["result"].take());
        }
        let code = reply["diagnostics"][0]["code"].as_str().unwrap();
        Err(code.to_owned())
    }

    fn managed(&self, program: (&str, &str), names: &[&str]) -> Result<Value, String> {
        let path = self.0.join(program.1);
        let mut args = vec!["run", program.0, path.to_str().unwrap()];
        for name in names {
            args.extend(["--pass-env", name]);
        }
        self.run(&args)
    }

    /// How each program was started: its name, the two variables, its arguments.
    fn trace(&self) -> Vec<Vec<String>> {
        let text = fs::read_to_string(self.0.join("trace")).unwrap_or_default();
        text.lines()
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect()
    }
}

// A value that the project file sets reaches a program only when the caller
// names it too: `LD_PRELOAD` would be such a name.
#[test]
fn a_step_gets_a_variable_of_the_setup_only_when_it_is_passed() {
    support::needs_released_catalogue!();
    let project = Project::new(
        "variables",
        "setup->env(set: {APP_MODE: \"careful\"}, require: [\"APP_KEY\"])->steps(before: [[\"record\", \"first\"]], after: [[\"record\", \"last\"]])",
    );
    let step = ("--step-exec", "record");
    for names in [
        &[][..],
        &["APP_KEY"],
        &["APP_MODE"],
        &["APP_KEY", "APP_MODE", "APP_OTHER"],
    ] {
        let result = project.managed(step, names);
        assert_eq!(result, Err("KS_GRANT".to_owned()), "{names:?}");
        assert!(project.trace().is_empty(), "{names:?}");
    }
    project.managed(step, &["APP_KEY", "APP_MODE"]).unwrap();
    assert_eq!(
        project.trace(),
        [
            ["record", "careful", "fixture", "first"],
            ["record", "careful", "fixture", "last"]
        ]
    );
}

#[test]
fn a_read_only_service_starts_with_a_read_only_file_system() {
    support::needs_released_catalogue!();
    let project = Project::new(
        "read-only",
        "setup->service(name: \"locked\", image: image, readOnly: true, command: [\"locked\"])->service(name: \"open\", image: image, readOnly: false, command: [\"open\"])->service(name: \"plain\", image: image, command: [\"plain\"])",
    );
    project.managed(("--docker", "docker"), &[]).unwrap();
    let trace = project.trace();
    let starts: Vec<_> = trace.iter().filter(|start| start[3] == "run").collect();
    assert_eq!(starts.len(), 3);
    for start in starts {
        // What comes after the image goes to the service, not to Docker.
        let image = start.iter().position(|word| word.contains("@sha256:"));
        let (options, service) = start.split_at(image.unwrap());
        let locked = options.iter().any(|word| word == "--read-only");
        assert_eq!(locked, service[1] == "locked", "{start:?}");
    }
}

/// A container that takes its password from a file.
fn with_secret(more: &str) -> String {
    format!(
        "setup->env(require: [\"APP_KEY\"])->set(\"services\", {{store: {{image: image, ports: [\"15432:5432\"], secretFiles: {{STORE_FILE: \"APP_KEY\"}}{more}}}}})"
    )
}

#[test]
fn a_secret_reaches_a_service_as_a_file_and_in_no_other_way() {
    support::needs_released_catalogue!();
    let project = Project::new(
        "secret",
        &with_secret(", user: \"70:70\", temp: [\"/run/store\"]"),
    );
    // Neither the grant for Docker nor the one for the value alone is enough.
    let docker = ("--docker", "docker");
    assert_eq!(project.managed(docker, &[]), Err("KS_GRANT".to_owned()));
    assert_eq!(
        project.run(&["run", "--pass-env", "APP_KEY"]),
        Err("KS_GRANT".to_owned())
    );
    assert!(project.trace().is_empty());

    let plan = project.run(&["run", "--plan"]).unwrap();
    assert_eq!(plan["passEnv"], serde_json::json!(["APP_KEY"]));
    assert_eq!(plan["pull"].as_array().unwrap().len(), 1);
    assert!(!plan.to_string().contains("fixture"));

    project.managed(docker, &["APP_KEY"]).unwrap();
    let trace = project.trace();
    assert!(!format!("{trace:?}").contains("fixture"), "{trace:?}");
    let start = trace.iter().find(|line| line[3] == "run").unwrap();
    let at = |word: &str| start.iter().position(|w| w == word);
    for word in ["--cap-drop", "no-new-privileges:true", "70:70", "never"] {
        assert!(at(word).is_some(), "{word} {start:?}");
    }
    assert_eq!(start[at("--tmpfs").unwrap() + 1], "/run/store");
    let files = fs::read_to_string(project.0.join("files")).unwrap();
    let fields: Vec<_> = files.trim_end().split('\t').collect();
    assert_eq!(fields[1..], ["fixture", "-r--r--r--", "drwx------"]);
    assert!(fields[0].ends_with("target=/run/secrets/APP_KEY,readonly"));
    // The file goes with the container.
    let source = fields[0].strip_prefix("type=bind,source=").unwrap();
    let source = PathBuf::from(source.split(',').next().unwrap());
    assert!(!source.exists() && !source.parent().unwrap().exists());
}

#[test]
fn an_image_is_fetched_once_and_only_when_it_is_missing() {
    support::needs_released_catalogue!();
    let project = Project::new("pull", &with_secret(""));
    let steps = || -> Vec<String> {
        let mut trace = project.trace();
        let _ = fs::remove_file(project.0.join("trace"));
        trace.iter_mut().map(|line| line.remove(3)).collect()
    };
    let docker = ("--docker", "docker");
    project.managed(docker, &["APP_KEY"]).unwrap();
    assert_eq!(steps(), ["image", "run", "stop"]);
    fs::write(project.0.join("missing"), "").unwrap();
    project.managed(docker, &["APP_KEY"]).unwrap();
    assert_eq!(steps(), ["image", "pull", "run", "stop"]);
}

#[test]
fn a_service_with_a_wrong_secret_user_or_folder_never_starts() {
    support::needs_released_catalogue!();
    for (label, more, code) in [
        ("root", ", user: \"0:0\"", "KS_ENVIRONMENT"),
        ("group", ", user: \"70:0\"", "KS_ENVIRONMENT"),
        ("climbs", ", temp: [\"/run/../etc\"]", "KS_ENVIRONMENT"),
        ("options", ", temp: [\"/run:exec\"]", "KS_ENVIRONMENT"),
        (
            "twice",
            ", variables: {STORE_FILE: \"/x\"}",
            "KS_ENVIRONMENT",
        ),
        ("old", ", required: [\"APP_KEY\"]", "KS_ENVIRONMENT"),
    ] {
        let project = Project::new(label, &with_secret(more));
        let result = project.managed(("--docker", "docker"), &["APP_KEY"]);
        assert_eq!(result, Err(code.to_owned()), "{label}");
        assert!(project.trace().is_empty(), "{label}");
    }
    // Two lines would be two settings for some programs.
    for value in ["", "\"one\\ntwo\""] {
        let project = Project::new("value", &with_secret(""));
        fs::write(project.0.join(".env.local"), format!("APP_KEY={value}\n")).unwrap();
        let result = project.managed(("--docker", "docker"), &["APP_KEY"]);
        assert!(result.is_err());
        assert!(project.trace().is_empty());
    }
}

// Nothing else ends a program without a step limit, and its services and steps
// must be tidied up.
#[test]
fn a_signal_ends_a_program_without_a_limit_and_its_last_steps_run() {
    support::needs_released_catalogue!();
    let project = Project::new(
        "stopped",
        "setup->steps(before: [[\"record\", \"first\"]], after: [[\"record\", \"last\"]])",
    );
    // Each kind of loop, and a handler that takes what it can.
    for source in [
        "var n = 0\nwhile true { n = (n + 1) % 1000 }\n",
        "while true { try { while true { let x = [1, 2] } } catch { echo 'taken' } }\n",
        "var x = [1]\nfor i in 0..26 { x = [x, x] }\nwhile true { let same = x == x }\n",
    ] {
        fs::write(project.0.join("main.kscript"), source).unwrap();
        for signal in ["INT", "TERM", "HUP"] {
            let _ = fs::remove_file(project.0.join("trace"));
            let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
                .current_dir(&project.0)
                .env_remove("KSCRIPT_ENV")
                .env("KSCRIPT_HOME", project.0.join("home"))
                .args(["run", "--step-exec"])
                .arg(project.0.join("record"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let begun = Instant::now();
            while project.trace().is_empty() && begun.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(300));
            assert!(child.try_wait().unwrap().is_none(), "{signal} {source}");
            let sent = Command::new("kill")
                .args(["-s", signal, &child.id().to_string()])
                .status()
                .unwrap();
            assert!(sent.success());
            let asked = Instant::now();
            let ended = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break Some(status);
                }
                if asked.elapsed() > Duration::from_secs(10) {
                    child.kill().unwrap();
                    child.wait().unwrap();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            assert!(
                ended.is_some_and(|status| !status.success()),
                "{signal} {source}"
            );
            let steps: Vec<_> = project
                .trace()
                .into_iter()
                .map(|mut step| step.pop())
                .collect();
            assert_eq!(
                steps,
                [Some("first".into()), Some("last".into())],
                "{signal} {source}"
            );
        }
    }
}

// The words of `run(args:)` reach `main` of the entry, and words that are typed
// with the file's name stand in their place.
#[test]
fn the_words_of_a_setup_reach_the_entry() {
    support::needs_released_catalogue!();
    let project = Project::new("words", "setup->run(args: [\"tea\", \"--times\", \"2\"])");
    fs::write(
        project.0.join("main.kscript"),
        "fn main(name: string, times: int = 1) {\n    echo \"{name} {times}\"\n}\n",
    )
    .unwrap();
    assert_eq!(project.run(&["run"]).unwrap()["output"], "tea 2");
    let typed = project.run(&["run", "main.kscript", "cake"]).unwrap();
    assert_eq!(typed["output"], "cake 1");
}

// A service or a script that says `restart:` is started again when it ends with
// an error, after a pause that grows. Ctrl+C and a limit end it for good.
#[test]
fn a_setup_that_says_restart_starts_the_program_again() {
    support::needs_released_catalogue!();
    // `signal` is sent after that many milliseconds, to a run that goes on.
    let run = |label: &str, setup: &str, source: &str, signal: Option<u64>| {
        let project = Project::new(label, setup);
        fs::write(project.0.join("main.kscript"), source).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", project.0.join("home"))
            .args(["run", "--steps", "1000000"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(after) = signal {
            std::thread::sleep(Duration::from_millis(after));
            assert!(
                child.try_wait().unwrap().is_none(),
                "{label} ended by itself"
            );
            Command::new("kill")
                .args(["-INT", &child.id().to_string()])
                .status()
                .unwrap();
        }
        let end = Instant::now() + Duration::from_secs(20);
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "{label} did not end");
            std::thread::sleep(Duration::from_millis(50));
        }
        let output = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&output.stderr).into_owned();
        (said.matches("Restarting in").count(), said)
    };
    let failing = "throw Error \"no\"\n";
    let on_failure = "setup->run(restart: \"on-failure\")";
    let (_, said) = run("again", on_failure, failing, Some(2000));
    assert!(said.contains("Restarting in 1 s"), "{said}");
    assert!(said.contains("Restarting in 2 s"), "{said}");
    let service = "setup->run(as: service, restart: \"always\")";
    let (times, said) = run("ever", service, "echo 'done'\n", Some(2000));
    assert!(times >= 2, "{said}");
    // A service that only has its default is left ended: nobody wrote `restart:`.
    assert_eq!(
        run("default", "setup->run(as: service)", failing, None).0,
        0
    );
    // A script that does not say it, one that ends well and one that a limit
    // stops are left ended.
    assert_eq!(run("once", "setup", failing, None).0, 0);
    assert_eq!(run("done", on_failure, "echo 'done'\n", None).0, 0);
    let grows = "var x = \"a\"\nwhile true { x = x + x }\n";
    assert_eq!(run("memory", on_failure, grows, None).0, 0);
    let endless = "var n = 0\nwhile true { n = (n + 1) % 1000 }\n";
    assert_eq!(run("limit", on_failure, endless, None).0, 0);
}

// The words of a project's file are words for `main`. A script that reads its
// rights from the command line never takes them from there.
#[test]
fn the_words_of_a_setup_grant_nothing() {
    support::needs_released_catalogue!();
    let project = Project::new("no-grant", "setup");
    let (source, taken) = (project.0.join("source"), project.0.join("taken"));
    fs::create_dir(&source).unwrap();
    fs::write(source.join("secret"), "kept").unwrap();
    let words = [
        "--read",
        source.to_str().unwrap(),
        "--write",
        taken.to_str().unwrap(),
    ];
    let file = project.0.join("environments.kscript");
    let setup = fs::read_to_string(&file).unwrap().replace(
        "return setup\n",
        &format!("return setup->run(args: {})\n", serde_json::json!(words)),
    );
    fs::write(&file, setup).unwrap();
    project.run(&["deploy", "--lock"]).unwrap();
    fs::write(
        project.0.join("main.kscript"),
        "folder->copy(to: destination, not recursive)\n",
    )
    .unwrap();
    assert_eq!(project.run(&["run"]), Err("KS_GRANT".to_owned()));
    assert!(!taken.exists());
    // Typed on the command line, the same words still grant.
    let mut typed = vec!["run", "main.kscript"];
    typed.extend(words);
    project.run(&typed).unwrap();
    assert!(taken.join("secret").exists());
    // Where the script takes no such word, the hint names the setup.
    fs::write(project.0.join("main.kscript"), "echo 'done'\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&project.0)
        .env_remove("KSCRIPT_ENV")
        .env("KSCRIPT_HOME", project.0.join("home"))
        .args(["run"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("run(args:)"));
}

// Each start has its own `temp:` folder, and a right that is missing is not
// asked for again.
#[test]
fn a_restarted_program_starts_anew_and_a_missing_right_ends_it() {
    support::needs_released_catalogue!();
    let project = Project::new("anew", "setup->run(restart: \"on-failure\")");
    project.run(&["lib", "add", "kscript/io"]).unwrap();
    let source = "import \"kscript/io\" as io\nif io.exists(\"temp:left\") { throw Error \"kept\" }\nio.writeText(\"temp:left\", \"x\")\nthrow Error \"fresh\"\n";
    fs::write(project.0.join("main.kscript"), source).unwrap();
    project.run(&["lock"]).unwrap();
    project.run(&["deploy", "--lock"]).unwrap();
    let start = |source: Option<&str>| {
        if let Some(source) = source {
            fs::write(project.0.join("main.kscript"), source).unwrap();
        }
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", project.0.join("home"))
            .arg("run")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut child = start(None);
    std::thread::sleep(Duration::from_millis(2000));
    assert!(child.try_wait().unwrap().is_none(), "it ended by itself");
    Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(said.matches("Restarting in").count() >= 1, "{said}");
    assert!(said.contains("fresh") && !said.contains("kept"), "{said}");
    let denied = start(Some(
        "import \"kscript/io\" as io\necho io.readText(\"main.kscript\")\n",
    ))
    .wait_with_output()
    .unwrap();
    let said = String::from_utf8_lossy(&denied.stderr).into_owned()
        + &String::from_utf8_lossy(&denied.stdout);
    assert!(
        said.contains("KS_GRANT") && !said.contains("Restarting"),
        "{said}"
    );
}

/// A container that is given files of the project and another start program.
fn with_files(files: &str) -> String {
    format!(
        "setup->set(\"services\", {{web: {{image: image, files: {files}, entrypoint: [\"/bin/web\", \"-c\"], command: [\"/etc/web.conf\"]}}}})"
    )
}

#[test]
fn a_service_gets_read_only_copies_of_project_files() {
    support::needs_released_catalogue!();
    let project = Project::new(
        "files",
        &with_files("{\"/etc/web.conf\": \"conf/web.conf\"}"),
    );
    fs::create_dir(project.0.join("conf")).unwrap();
    fs::write(project.0.join("conf/web.conf"), "fixture").unwrap();
    let plan = project.run(&["run", "--plan"]).unwrap();
    let copies = serde_json::json!({"web": {"/etc/web.conf": "conf/web.conf"}});
    assert_eq!(plan["copies"], copies);
    let entrypoints = serde_json::json!({"web": ["/bin/web", "-c"]});
    assert_eq!(plan["entrypoints"], entrypoints);
    let image = plan["images"]["web"].as_str().unwrap();
    assert!(image.contains("@sha256:"), "{plan}");

    project.managed(("--docker", "docker"), &[]).unwrap();
    let trace = project.trace();
    let start = trace.iter().find(|line| line[3] == "run").unwrap();
    let image = start
        .iter()
        .position(|word| word.contains("@sha256:"))
        .unwrap();
    assert_eq!(start[image + 1..], ["-c", "/etc/web.conf"]);
    let entry = start
        .iter()
        .position(|word| word == "--entrypoint")
        .unwrap();
    assert_eq!(start[entry + 1], "/bin/web");
    let files = fs::read_to_string(project.0.join("files")).unwrap();
    let fields: Vec<_> = files.trim_end().split('\t').collect();
    assert_eq!(fields[1..], ["fixture", "-r--r--r--", "drwx------"]);
    assert!(fields[0].ends_with("target=/etc/web.conf,readonly"));
}

#[test]
fn a_file_a_service_may_not_get_starts_nothing() {
    support::needs_released_catalogue!();
    let outside = Project::new("files-outside", "setup");
    fs::write(outside.0.join("other.conf"), "fixture").unwrap();
    let outside = outside.0.join("other.conf");
    let away = format!(
        "../{}/other.conf",
        outside
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
    );
    let names = [
        ".env",
        ".secrets",
        "conf/.env.production",
        ".kscript/kept",
        away.as_str(),
        "/etc/hostname",
        "conf",
        "linked.conf",
        "linked/web.conf",
        "twice.conf",
        "large.conf",
        "absent.conf",
    ];
    for (index, name) in names.into_iter().enumerate() {
        let files = format!("{{\"/etc/web.conf\": \"{name}\"}}");
        let project = Project::new(&format!("files-refused-{index}"), &with_files(&files));
        for folder in ["conf", ".kscript"] {
            fs::create_dir_all(project.0.join(folder)).unwrap();
        }
        for kept in [
            ".env",
            ".secrets",
            "conf/.env.production",
            ".kscript/kept",
            "conf/web.conf",
        ] {
            fs::write(project.0.join(kept), "A=fixture\n").unwrap();
        }
        fs::write(project.0.join("large.conf"), "x".repeat(65537)).unwrap();
        fs::hard_link(
            project.0.join("conf/web.conf"),
            project.0.join("twice.conf"),
        )
        .unwrap();
        std::os::unix::fs::symlink(&outside, project.0.join("linked.conf")).unwrap();
        std::os::unix::fs::symlink(project.0.join("conf"), project.0.join("linked")).unwrap();
        assert_eq!(
            project.managed(("--docker", "docker"), &[]),
            Err("KS_LAUNCH".to_owned()),
            "{name}"
        );
        assert!(project.trace().is_empty(), "{name}");
    }
}

// A setup written by hand gets no further than the plan with a name that a run
// refuses.
#[test]
fn the_plan_refuses_the_names_that_a_run_refuses() {
    support::needs_released_catalogue!();
    let cases = [
        ("/etc/web.conf", ".env", "KS_LAUNCH"),
        ("/etc/web.conf", "../web.conf", "KS_LAUNCH"),
        ("web.conf", "web.conf", "KS_ENVIRONMENT"),
        ("/run/secrets", "web.conf", "KS_ENVIRONMENT"),
        ("/run/secrets/x", "web.conf", "KS_ENVIRONMENT"),
        ("/var/run/secrets/x", "web.conf", "KS_ENVIRONMENT"),
    ];
    for (index, (target, source, code)) in cases.into_iter().enumerate() {
        let files = format!("{{\"{target}\": \"{source}\"}}");
        let project = Project::new(&format!("plan-names-{index}"), &with_files(&files));
        let plan = project.run(&["run", "--plan"]);
        assert_eq!(plan, Err(code.to_owned()), "{target} {source}");
        assert!(project.trace().is_empty(), "{target} {source}");
    }
}

/// `serve --with-scheduler` in an environment with services starts the
/// scheduler once they are up, not before.
#[cfg(all(feature = "ide", feature = "debug"))]
#[test]
fn the_scheduler_of_a_served_site_starts_after_its_services() {
    use std::io::{BufRead, BufReader};
    support::needs_released_catalogue!();
    let project = Project::new(
        "beside",
        "setup->run(as: site, port: 8080, entry: \"main.kscript\")->service(name: \"store\", image: image)",
    );
    let root = &project.0;
    let write = |file: &str, text: &str| fs::write(root.join(file), text).unwrap();
    // A service that takes long to start, and says when it has.
    write(
        "docker",
        "#!/bin/sh\ncase \"$1\" in run) sleep 3; touch \"${0%/*}/up\"; printf '%064d\\n' 1;; esac\n",
    );
    fs::create_dir(root.join("web")).unwrap();
    write(
        "web/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/web","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    );
    write(
        "web/index.kscript",
        "export fn next(): string => hostReceive(\"\\r\\n\\r\\n\")\n",
    );
    let manifest = fs::read_to_string(root.join("kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    manifest["dependencies"]["acme/web"] = serde_json::json!({"path":"web","host":["listen"]});
    write("kscript.json", &manifest.to_string());
    write(
        "main.kscript",
        "import \"acme/web\" { next }\nlet _ = next()\n",
    );
    write("schedule.kscript", "echo 'round'\n");
    project.run(&["lib", "get"]).unwrap();
    project.run(&["lock", "main.kscript"]).unwrap();
    project.run(&["lock", "schedule.kscript"]).unwrap();
    project.run(&["deploy", "--lock"]).unwrap();
    let docker = root.join("docker");
    let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(root)
        .env_remove("KSCRIPT_ENV")
        .env("KSCRIPT_HOME", root.join("home"))
        .args(["serve", "--listen", "127.0.0.1:0"])
        .args(["--with-scheduler", "--docker", docker.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    let log = BufReader::new(child.stderr.take().unwrap());
    std::thread::spawn(move || {
        for line in log.lines().map_while(Result::ok) {
            let _ = tell.send(line);
        }
    });
    let wait = Duration::from_secs(30);
    let mut said = Vec::new();
    let ended = std::iter::from_fn(|| told.recv_timeout(wait).ok()).any(|line| {
        let ended = line.contains("kscript schedule ended");
        said.push(line);
        ended
    });
    let up = root.join("up").exists();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(ended && up, "{said:?}");
}
