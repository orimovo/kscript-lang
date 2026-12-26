#![cfg(feature = "host")]
//! Asking the person who runs a script: who may, where it is refused, and what
//! becomes of the answer. A package delegated the raw operations stands in for
//! `kscript/terminal`.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

const LIBRARY: &str = r#"
export fn ask(question: string): string? => hostAsk(question)
export fn secret(question: string): hidden string? => hostAskHidden(question)
export fn warn(text: string): bool => hostPrintError(text)
export fn screen(): map => hostTerminal()
export fn key(): string? => hostKey()
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new(label: &str, main: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-ask-{}-{label}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("form")).unwrap();
        let project = Self(root);
        project.write("form/index.kscript", LIBRARY);
        project.write(
            "form/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/form","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
        );
        project.grant(json!(["ask"]));
        project.write(
            "main.kscript",
            &format!("import \"acme/form\" as form\n{main}\n"),
        );
        project
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    fn grant(&self, grants: Value) {
        let manifest = json!({"schemaVersion":1,"dependencies":{
            "acme/form":{"path":"form","host":grants}}});
        self.write("kscript.json", &manifest.to_string());
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env_remove("NO_COLOR");
        command
    }

    fn cli(&self, args: &[&str]) -> Output {
        let mut command = self.command(env!("CARGO_BIN_EXE_kscript"));
        command.args(args).output().unwrap()
    }

    fn lock(&self) {
        let output = self.cli(&["lock", "main.kscript"]);
        assert!(output.status.success(), "{output:?}");
    }

    /// The script on the VM and as a program of its own.
    fn both(&self) -> [Vec<String>; 2] {
        self.lock();
        let app = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let app = app.to_str().unwrap().to_owned();
        let output = self.cli(&["build", "main.kscript", "--out", &app]);
        assert!(output.status.success(), "{output:?}");
        let vm = [env!("CARGO_BIN_EXE_kscript"), "main.kscript"];
        [vm.map(str::to_owned).to_vec(), vec![app]]
    }

    fn piped(&self, command: &[String], flags: &[&str], input: &[u8]) -> Output {
        let mut child = self
            .command(&command[0])
            .args(&command[1..])
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // It can end without reading all of it.
        let _ = child.stdin.take().unwrap().write_all(input);
        child.wait_with_output().unwrap()
    }
}

fn code(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    match serde_json::from_slice::<Value>(&output.stdout) {
        Ok(result) => result["diagnostics"][0]["code"].as_str().unwrap().into(),
        Err(_) => String::from_utf8_lossy(&output.stderr)
            .split_whitespace()
            .find(|word| word.starts_with("KS_"))
            .unwrap()
            .into(),
    }
}

/// What `echo` printed, whether or not the result is a document.
fn printed(output: &Output) -> Vec<String> {
    assert!(output.status.success(), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).unwrap();
    text.lines().map(str::to_owned).collect()
}

#[test]
fn a_script_reads_what_is_piped_to_it_without_a_flag() {
    let project = Project::new(
        "piped",
        r#"echo form.ask("Name? ")
echo form.ask("Next? ")
echo form.secret("Password? ")
echo (form.secret("Again? ") ?? "")->reveal()
echo form.ask("Last? ")
echo form.ask("More? ") == null
echo form.ask("Still? ") == null
form.warn("done")"#,
    );
    for command in project.both() {
        let input = "Joan\r\n  two words\t\npw-1\npw-2\nno new line";
        let output = project.piped(&command, &[], input.as_bytes());
        assert_eq!(
            printed(&output),
            [
                "Joan",
                "  two words\t",
                "<hidden>",
                "pw-2",
                "no new line",
                "true",
                "true"
            ]
        );
        // The questions stay out of what the script prints.
        let shown = String::from_utf8(output.stderr).unwrap();
        for question in ["Name? ", "Password? ", "Still? ", "done\n"] {
            assert!(shown.contains(question), "{shown:?}");
        }
        assert!(!shown.contains("pw-1"));
    }
}

#[test]
fn an_answer_is_bounded_text_without_control_characters() {
    let project = Project::new("untrusted", r#"echo (form.ask("? ") ?? "none")->toJson()"#);
    let commands = project.both();
    for command in &commands {
        for (input, expected) in [
            // An arrow key, a coloured word, a bell, a delete and a C1 control.
            (
                "a\x1b[Db\x1b[1;31mc\x1bOPd\x07\x7f\u{9b}e\tf\n",
                json!("abcde\tf"),
            ),
            ("\x1b[\n", json!("")),
            ("\0\n", json!("")),
        ] {
            let output = project.piped(command, &[], input.as_bytes());
            let answer: Value = serde_json::from_str(&printed(&output)[0]).unwrap();
            assert_eq!(answer, expected, "{input:?}");
        }
        assert_eq!(code(&project.piped(command, &[], b"\xff\xfe\n")), "KS_UTF8");
        let long = vec![b'a'; 1 << 20];
        assert_eq!(code(&project.piped(command, &[], &long)), "KS_VALUE_LIMIT");
    }
}

#[test]
fn waiting_does_not_use_up_the_deadline() {
    let project = Project::new(
        "deadline",
        r#"echo form.ask("? ")
while true { }"#,
    );
    for command in project.both() {
        let mut child = project
            .command(&command[0])
            .args(&command[1..])
            .args(["--deadline", "1", "--steps", "4000000000"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Longer than the deadline, which then still ends the endless loop.
        std::thread::sleep(std::time::Duration::from_millis(1500));
        child.stdin.take().unwrap().write_all(b"late\n").unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert!(output.stdout.starts_with(b"late\n"), "{output:?}");
        let shown = [output.stdout, output.stderr].concat();
        assert!(String::from_utf8_lossy(&shown).contains("KS_TIMEOUT"));
    }
}

/// What is piped in is not a key, and stays to be read as lines.
#[test]
fn a_key_is_only_what_a_person_presses() {
    let main = "echo form.key() ?? \"none\"\necho form.ask(\"\")";
    let project = Project::new("piped-key", main);
    for command in project.both() {
        let output = project.piped(&command, &[], b"Joan\n");
        let lines = printed(&output);
        assert_eq!(lines[0], "none", "{output:?}");
        assert!(lines.contains(&"Joan".to_owned()), "{output:?}");
        let listen = ["--listen", "127.0.0.1:0"];
        let flags = [&["--serve"][..], &listen].concat();
        let output = project.piped(&command, &flags, b"y");
        assert_eq!(code(&output), "KS_ASK");
    }
}

#[test]
fn a_service_a_worker_and_a_provider_cannot_ask() {
    let project = Project::new("service", r#"echo form.ask("? ")"#);
    let commands = project.both();
    let listen = ["--listen", "127.0.0.1:0"];
    let serve = [&["--serve"][..], &listen].concat();
    let workers = [&serve[..], &["--workers", "2"]].concat();
    for command in &commands {
        for flags in [&listen[..], &serve, &workers] {
            let output = project.piped(command, flags, b"Joan\n");
            assert_eq!(code(&output), "KS_ASK", "{flags:?}");
        }
    }
    // What a `--service` program reads there are frames, not answers.
    let output = project
        .command(&commands[1][0])
        .env("KSCRIPT_STDIN", "frames")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(code(&output), "KS_ASK");
}

#[cfg(feature = "testing")]
#[test]
fn a_test_cannot_ask() {
    let project = Project::new("tests", "echo 1");
    let test = |file: &str, body: &str| {
        project.write(file, &format!("import \"acme/form\" as form\n{body}\n"));
        let lock = project.cli(&["lock", file, "--env", "dev"]);
        assert!(lock.status.success(), "{lock:?}");
        project.cli(&["test", file])
    };
    let output = test("asks.test.kscript", r#"assert(form.ask("? ") == null)"#);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("KS_ASK"));
    let output = test("looks.test.kscript", "assert(not form.screen().output)");
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_parallel_block_cannot_ask() {
    for (label, call) in [
        ("parallel", r#"form.ask("? ")"#),
        ("parallel-key", "form.key()"),
    ] {
        let main = format!("let r = parallel {{ a: {call} }}");
        let project = Project::new(label, &main);
        assert_eq!(code(&project.cli(&["lock", "main.kscript"])), "KS_PARALLEL");
    }
}

#[test]
fn a_package_asks_only_with_the_right() {
    let project = Project::new("right", r#"echo form.ask("? ")"#);
    for grants in [
        json!(["read", "write", "edit", "exec", "clock"]),
        json!(["service"]),
    ] {
        project.grant(grants);
        assert_eq!(code(&project.cli(&["lock", "main.kscript"])), "KS_GRANT");
    }
    // Neither the application nor a package without the right has the call.
    for library in ["hostAsk(\"? \")", "hostAskHidden(\"? \")", "hostKey()"] {
        project.write(
            "form/index.kscript",
            &format!("export fn ask(q: string): any => {library}\n"),
        );
        project.grant(json!(["read"]));
        assert_eq!(code(&project.cli(&["lock", "main.kscript"])), "KS_GRANT");
        project.write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/form":{"path":"form"}}}"#,
        );
        assert_eq!(code(&project.cli(&["lock", "main.kscript"])), "KS_CALL");
        project.write("bare.kscript", &format!("echo {library}\n"));
        assert_eq!(code(&project.cli(&["check", "bare.kscript"])), "KS_CALL");
    }
    // Adding the right to a locked package needs another look.
    project.write("form/index.kscript", LIBRARY);
    project.grant(json!(["ask"]));
    project.lock();
    project.grant(json!(["ask", "read"]));
    assert_eq!(
        code(&project.cli(&["check", "main.kscript"])),
        "KS_LOCK_DRIFT"
    );
}

#[test]
fn the_terminal_is_described_without_a_right_to_ask() {
    let project = Project::new(
        "screen",
        r#"let s = form.screen()
echo [s.input, s.output, s.error, s.colour, s.width, s.live]->toJson()"#,
    );
    project.write(
        "form/index.kscript",
        "export fn screen(): map => hostTerminal()\nexport fn n(): int => hostByteLength(\"\")\n",
    );
    project.grant(json!(["clock"]));
    for command in project.both() {
        let seen = |variables: &[(&str, &str)]| {
            let mut run = project.command(&command[0]);
            run.args(&command[1..]).stdin(Stdio::null());
            run.env("TERM", "xterm");
            run.envs(variables.iter().copied());
            let output = printed(&run.output().unwrap());
            serde_json::from_str::<Value>(&output[0]).unwrap()
        };
        assert_eq!(seen(&[]), json!([false, false, false, true, null, false]));
        // An empty value is as good as none (no-color.org).
        assert_eq!(seen(&[("NO_COLOR", "")])[3], true);
        assert_eq!(seen(&[("NO_COLOR", "0")])[3], false);
        assert_eq!(seen(&[("TERM", "dumb")])[3], false);
    }
}

/// Real typing, which needs a pseudo-terminal. The macOS and Linux runners
/// have Python; Windows has no such module.
#[cfg(unix)]
mod person {
    use super::*;

    fn types(project: &Project, command: &[String], plan: Value) -> Value {
        let mut plan = plan;
        plan["command"] = json!(command);
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/person.py");
        let mut python = project.command("python3");
        let output = python
            .env("TERM", "xterm")
            .arg("-B")
            .arg(script)
            .arg(plan.to_string())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    #[test]
    fn a_password_is_not_shown_and_typing_shows_again() {
        let project = Project::new(
            "password",
            r#"let name = form.ask("Name? ")
let secret = form.secret("Password? ")
if secret != null { echo "for {name}: {secret->reveal().length}" }
echo secret
echo form.ask("Next? ")"#,
        );
        for command in project.both() {
            let steps = json!([
                ["Name? ", "Joan\n"],
                ["Password? ", "pw-3x\n"],
                ["Next? ", "ok\n"]
            ]);
            let seen = types(&project, &command, json!({ "steps": steps }));
            assert_eq!(seen["code"], 0, "{seen}");
            assert_eq!(seen["visible"], json!([true, false, true]), "{seen}");
            assert_eq!(seen["after"], true, "{seen}");
            let shown = seen["shown"].as_str().unwrap();
            assert!(!shown.contains("pw-3x"), "{seen}");
            // The answer after a question starts on a line of its own.
            assert!(
                shown.contains("Password? \r\nfor Joan: 5\r\n<hidden>\r\n"),
                "{seen}"
            );
        }
    }

    #[test]
    fn typing_shows_again_however_a_password_ends() {
        let project = Project::new("restore", r#"echo form.secret("Password? ") == null"#);
        for command in project.both() {
            for (plan, code) in [
                // Ctrl-C, Ctrl-\, Ctrl-D, Ctrl-Z and then a line.
                (json!({"steps":[["Password? ", "pw\u{3}"]]}), -2),
                (json!({"steps":[["Password? ", "pw\u{1c}"]]}), -3),
                (json!({"steps":[["Password? ", "\u{4}"]]}), 0),
                (json!({"steps":[["Password? ", "\u{1a}pw\n"]]}), 0),
                (
                    json!({"steps":[["Password? ", "pw"]],"signal":"SIGTERM"}),
                    -15,
                ),
                (
                    json!({"steps":[["Password? ", "pw"]],"signal":"SIGHUP"}),
                    -1,
                ),
            ] {
                let seen = types(&project, &command, plan.clone());
                assert_eq!(seen["code"], code, "{plan} {seen}");
                assert_eq!(seen["visible"], json!([false]), "{plan} {seen}");
                assert_eq!(seen["after"], true, "{plan} {seen}");
                assert!(
                    !seen["shown"].as_str().unwrap().contains("pw"),
                    "{plan} {seen}"
                );
            }
        }
    }

    #[test]
    fn a_person_ends_a_question_with_ctrl_c_or_ctrl_d() {
        let project = Project::new(
            "end",
            r#"echo form.ask("? ") == null
let s = form.screen()
echo [s.input, s.output, s.error, s.colour, s.width, s.live]->toJson()"#,
        );
        for command in project.both() {
            let seen = types(&project, &command, json!({"steps":[["? ", "\u{3}"]]}));
            assert_eq!(seen["code"], -2, "{seen}");
            let plan = json!({"steps":[["? ", "\u{4}"]], "columns": 97});
            let seen = types(&project, &command, plan);
            assert_eq!(seen["code"], 0, "{seen}");
            let shown = seen["shown"].as_str().unwrap();
            assert!(
                shown.contains("true\r\n[true,true,true,true,97,true]"),
                "{seen}"
            );
        }
    }

    #[test]
    fn each_key_arrives_as_it_is_pressed_and_typing_shows_again() {
        let project = Project::new(
            "key",
            "echo \"go\"\nvar keys: list = []\nfor _ in 0..5 { keys->push(form.key()) }\necho keys->toJson()",
        );
        for command in project.both() {
            // No Enter is needed, and an arrow is one key.
            let plan = json!({"steps": [["go", "y \u{1b}[A\u{e9}\r"]]});
            let seen = types(&project, &command, plan);
            let shown = seen["shown"].as_str().unwrap();
            let keys = r#"["y","space","up","é","enter"]"#;
            assert!(shown.contains(keys), "{seen}");
            assert_eq!(seen["after"], json!(true), "{seen}");
            // Ctrl-C ends the program, and the terminal shows typing after it.
            let plan = json!({"steps": [["go", ""]], "signal": "SIGINT"});
            let seen = types(&project, &command, plan);
            assert_eq!(seen["after"], json!(true), "{seen}");
        }
    }

    #[test]
    fn a_line_is_drawn_again_only_where_the_terminal_can() {
        let project = Project::new("live", "echo [form.screen().live]->toJson()");
        for command in project.both() {
            let plan = json!({"steps": []});
            let seen = types(&project, &command, plan.clone());
            assert!(seen["shown"].as_str().unwrap().contains("[true]"), "{seen}");
            let mut dumb = command.clone();
            dumb.splice(0..0, ["env", "TERM=dumb"].map(str::to_owned));
            let seen = types(&project, &dumb, plan);
            assert!(
                seen["shown"].as_str().unwrap().contains("[false]"),
                "{seen}"
            );
        }
    }

    /// Its services and its last steps are still to come, so Ctrl-C must end
    /// the question and not the process.
    #[cfg(feature = "ide")]
    #[test]
    fn ctrl_c_at_a_question_lets_a_named_environment_clean_up() {
        use std::os::unix::fs::PermissionsExt;
        crate::support::needs_released_catalogue!();
        let project = Project::new(
            "managed",
            "form.ask(\"Name? \")\nform.secret(\"Password? \")",
        );
        let added = project.cli(&["lib", "add", "kscript/run"]);
        assert!(added.status.success(), "{added:?}");
        project.write(
            "environments.kscript",
            r#"import "kscript/run" as environment
environment local(default) {
    fn build(setup: Setup) {
        return setup->steps(before: ["record begin"], after: ["record end"])
    }
}"#,
        );
        project.write("record", "#!/bin/sh\necho \"$1\" >>trace\n");
        let step = project.0.join("record");
        fs::set_permissions(&step, fs::Permissions::from_mode(0o700)).unwrap();
        let locked = project.cli(&["deploy", "--lock"]);
        assert!(locked.status.success(), "{locked:?}");
        project.lock();
        let run = [env!("CARGO_BIN_EXE_kscript"), "run", "--step-exec"];
        let mut command = run.map(str::to_owned).to_vec();
        command.push(step.to_str().unwrap().into());
        for (steps, visible) in [
            (json!([["Name? ", "\u{3}"]]), json!([true])),
            (
                json!([["Name? ", "Joan\n"], ["Password? ", "pw\u{3}"]]),
                json!([true, false]),
            ),
        ] {
            project.write("trace", "");
            let seen = types(&project, &command, json!({ "steps": steps }));
            assert_eq!(seen["code"], 3, "{seen}");
            assert_eq!(seen["visible"], visible, "{seen}");
            assert_eq!(seen["after"], true, "{seen}");
            assert!(seen["shown"].as_str().unwrap().contains("KS_CANCELLED"));
            let trace = fs::read_to_string(project.0.join("trace")).unwrap();
            assert_eq!(trace, "begin\nend\n", "{seen}");
        }
    }
}
