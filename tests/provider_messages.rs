//! A provider's note beside a reply is for a person who sits at a developer
//! command. A pipe, CI, production and a program that runs never get it, and
//! nothing a provider prints is shown.
#![cfg(all(unix, feature = "ide"))]

use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
};

// Prints to its errors, and answers each frame with the value `v` and a note
// that holds what it was told, hostile characters and 5000 more.
const PROVIDER: &str = r#"#!/bin/sh
echo PRINTED >&2
le32() {
    for bits in 0 8 16 24; do printf "\\$(printf '%03o' $((($1 >> bits) & 255)))"; done
}
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    {
        printf 'told=%s \033[2J\r\342\200\256\342\200\250\342\201\246\nFORGED ' "${KSCRIPT_DEVELOPING:-no}"
        head -c 5000 /dev/zero | tr '\0' z
    } > note
    n=$(wc -c < note | tr -d ' ')
    le32 $((13 + n))
    le32 0
    le32 1
    printf v
    le32 $((n + 1073741824))
    cat note
done
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("kscript-note-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tool")).unwrap();
        let project = Self(root.canonicalize().unwrap());
        let manifest = json!({"schemaVersion": 1,
            "dependencies": {"acme/tool": {"path": "tool", "host": ["service"]}}});
        project.put("kscript.json", &manifest.to_string());
        let tool = json!({"schemaVersion": 1, "kind": "library", "name": "acme/tool",
            "version": "1.0.0", "exports": {".": "index.kscript"},
            "commands": {"tool": {"program": "command"}}});
        project.put("tool/kscript.json", &tool.to_string());
        project.put(
            "tool/index.kscript",
            "export fn ask(): any => hostService([\"sql.query\"])\n\
             export fn command(words: list<string>): map {\n    let reply = ask()\n    \
             return {text: \"values={reply.values.length}\"}\n}\n",
        );
        project.put(
            "main.kscript",
            "import \"acme/tool\" as tool\nlet reply = tool.ask()\necho reply.values.length\n",
        );
        project.put("provider", PROVIDER);
        let provider = project.0.join("provider");
        fs::set_permissions(provider, fs::Permissions::from_mode(0o700)).unwrap();
        for flags in [&[][..], &["--env", "dev"]] {
            let words = [&["lock", "main.kscript"], flags].concat();
            let output = project.command(&words, &[]).output().unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        project
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn command(&self, words: &[&str], shell: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command.args(words);
        self.surround(&mut command, shell);
        command
    }

    fn surround(&self, command: &mut Command, shell: &[(&str, &str)]) {
        command
            .current_dir(&self.0)
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            // The host decides this, not the shell.
            .env("KSCRIPT_DEVELOPING", "1")
            .envs(shell.iter().copied())
            .stdin(Stdio::null());
    }

    /// What reaches pipes, as in CI or a log.
    fn piped(&self, words: &[&str], shell: &[(&str, &str)]) -> String {
        let service = self.0.join("provider");
        let words = [words, &["--service", service.to_str().unwrap()]].concat();
        let output = self.command(&words, shell).output().unwrap();
        let said = [output.stdout, output.stderr].concat();
        String::from_utf8_lossy(&said).into_owned()
    }

    /// What a person at a terminal reads, or `None` without `script`.
    fn watched(&self, words: &[&str], shell: &[(&str, &str)]) -> Option<String> {
        let service = self.0.join("provider");
        let kscript = env!("CARGO_BIN_EXE_kscript");
        let words = [words, &["--service", service.to_str().unwrap()]].concat();
        let mut command = Command::new("script");
        if cfg!(target_os = "macos") {
            command.args(["-q", "/dev/null", kscript]).args(&words);
        } else {
            let line = format!("'{kscript}' '{}'", words.join("' '"));
            command.args(["-qec", &line, "/dev/null"]);
        }
        self.surround(&mut command, shell);
        let output = command.output().ok()?;
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const COMMAND: [&str; 2] = ["tool", "go"];

#[test]
fn a_pipe_and_a_program_that_runs_get_nothing() {
    let project = Project::new("piped");
    for (words, shell) in [
        (&COMMAND[..], &[][..]),
        (&COMMAND, &[("CI", "true")]),
        (&["run", "main.kscript"], &[]),
    ] {
        let said = project.piped(words, shell);
        // The note is no value of the reply.
        assert!(said.contains('1'), "{words:?}: {said}");
        for held in ["told=", "FORGED", "PRINTED"] {
            assert!(!said.contains(held), "{words:?} {shell:?}: {said}");
        }
    }
}

#[test]
fn a_person_at_a_terminal_reads_one_clean_line() {
    let project = Project::new("watched");
    let Some(said) = project.watched(&COMMAND, &[]) else {
        eprintln!("skipped: no script command");
        return;
    };
    assert!(said.contains("told=1"), "{said}");
    assert!(said.contains("values=1"), "{said}");
    assert!(!said.contains("PRINTED"), "{said}");
    for hostile in ['\u{1b}', '\u{202e}', '\u{2028}', '\u{2066}'] {
        assert!(!said.contains(hostile), "{hostile:?}: {said}");
    }
    // One line, which the provider cannot break, and not all it sent.
    let line = said.lines().find(|line| line.contains("told=1")).unwrap();
    assert!(line.contains("FORGED"), "{said}");
    let kept = said.matches('z').count();
    assert!((100..600).contains(&kept), "{kept}");
}

#[test]
fn ci_and_production_get_nothing_however_they_are_named() {
    let project = Project::new("named");
    if project.watched(&["--version"], &[]).is_none() {
        return;
    }
    let silent = |case: &str, shell: &[(&str, &str)]| {
        let said = project.watched(&COMMAND, shell).unwrap();
        assert!(!said.contains("told="), "{case}: {said}");
    };
    for (name, value) in [
        ("CI", "true"),
        ("CI", "false"),
        ("KSCRIPT_ENV", "ci"),
        ("KSCRIPT_ENV", "prod"),
    ] {
        silent(value, &[(name, value)]);
    }
    for line in ["KSCRIPT_ENV=ci\n", "KSCRIPT_ENV=CI\n", "KSCRIPT_ENV=prod\n"] {
        project.put(".env", line);
        silent(line, &[]);
    }
    fs::remove_file(project.0.join(".env")).unwrap();
    project.put(".env.ci", "");
    silent(".env.ci", &[]);
    fs::remove_file(project.0.join(".env.ci")).unwrap();
    for name in ["ci", "prod"] {
        let said = project
            .watched(&[&COMMAND[..], &["--env", name]].concat(), &[])
            .unwrap();
        assert!(!said.contains("told="), "--env {name}: {said}");
    }
    // The same project speaks again when nothing names either.
    assert!(project.watched(&COMMAND, &[]).unwrap().contains("told=1"));
}

#[test]
fn a_launch_setup_counts_as_what_it_extends() {
    crate::support::needs_released_catalogue!();
    let project = Project::new("setups");
    if project.watched(&["--version"], &[]).is_none() {
        return;
    }
    let run = |words: &[&str]| {
        let output = project.command(words, &[]).output().unwrap();
        assert!(output.status.success(), "{words:?}: {output:?}");
    };
    run(&["lib", "add", "kscript/run"]);
    // By its name, and as the setup that runs when nothing names one.
    for (parent, named, shown) in [
        ("production", true, false),
        ("ci", true, false),
        ("work", true, true),
        ("ci", false, false),
        ("work", false, true),
    ] {
        let (first, second) = match named {
            true => ("(default)", String::new()),
            false => ("", "default, ".to_owned()),
        };
        project.put(
            "environments.kscript",
            &format!(
                "import \"kscript/run\" as environment\n\n\
                 environment {parent}{first} {{\n    run(as: script, entry: \"main.kscript\")\n}}\n\n\
                 environment live({second}extends: {parent}) {{\n}}\n"
            ),
        );
        project.put(".env.live", "");
        run(&["deploy", "--lock"]);
        run(&["lock", "main.kscript"]);
        let shell: &[(&str, &str)] = match named {
            true => &[("KSCRIPT_ENV", "live")],
            false => &[],
        };
        let said = project.watched(&COMMAND, shell).unwrap();
        // A developer command does not run at all in production.
        assert_eq!(said.contains("values=1"), parent != "production", "{said}");
        assert_eq!(said.contains("told="), shown, "{parent} {named}: {said}");
    }
}

// `features`: no error, then one line for the start log.
const SAYS: &str = r#"#!/bin/sh
echo PRINTED >&2
dd bs=1 count=16 >/dev/null 2>&1
printf '\030\000\000\000\000\000\000\000\020\000\000\000say:minimum is 8'
cat >/dev/null
"#;

#[test]
fn a_site_that_starts_prints_what_its_provider_wants_said() {
    let project = Project::new("start");
    project.put("provider", SAYS);
    project.put("web.kscript", "import \"acme/web\" as web\nweb.receive()\n");
    fs::create_dir(project.0.join("web")).unwrap();
    let web = json!({"schemaVersion": 1, "kind": "library", "name": "acme/web",
        "version": "1.0.0", "exports": {".": "index.kscript"}});
    project.put("web/kscript.json", &web.to_string());
    project.put(
        "web/index.kscript",
        "export fn receive(): string => hostReceive(\"\\r\\n\\r\\n\")\n",
    );
    let manifest = json!({"schemaVersion": 1,
        "dependencies": {"acme/web": {"path": "web", "host": ["listen"]}}});
    project.put("kscript.json", &manifest.to_string());
    let output = project.command(&["lock", "web.kscript"], &[]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let service = project.0.join("provider");
    let words = ["run", "web.kscript", "--serve", "--listen", "127.0.0.1:0", "--service"];
    let mut command = project.command(&words, &[]);
    command.arg(service).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut site = command.spawn().unwrap();
    let log = BufReader::new(site.stderr.take().unwrap());
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in log.lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let mut said = Vec::new();
    while let Ok(line) = receive.recv_timeout(std::time::Duration::from_secs(40)) {
        said.push(line);
        if said.last().is_some_and(|line| line.contains("minimum is 8")) {
            break;
        }
    }
    let _ = site.kill();
    let _ = site.wait();
    assert!(said.iter().any(|line| line.contains("minimum is 8")), "{said:?}");
    assert!(said.iter().all(|line| !line.contains("PRINTED")), "{said:?}");
}

