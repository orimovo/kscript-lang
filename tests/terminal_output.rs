//! What a person sees at a terminal (docs/install.md): text from a project
//! cannot control the terminal, and an error names its code and what is wrong.
//! Real output, which needs a pseudo-terminal (`tests/support/person.py`).
#![cfg(unix)]
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

/// Renames the window, rings, deletes, and clears the screen with the one-byte
/// form of the escape, which is above ASCII.
const CONTROLS: &str = "\u{1b}]0;owned\u{7}\u{7f}\u{9b}2J";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-terminal-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("TERM", "xterm");
        command
    }

    fn piped(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_kscript"))
            .args(args)
            .output()
            .unwrap()
    }

    /// What the terminal shows, and the exit status.
    fn shown(&self, args: &[&str]) -> (String, i64) {
        let command = [&[env!("CARGO_BIN_EXE_kscript")], args].concat();
        let output = self
            .command("python3")
            .arg("-B")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/support/person.py"
            ))
            .arg(json!({"command":command,"steps":[],"columns":200}).to_string())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let seen: Value = serde_json::from_slice(&output.stdout).unwrap();
        let mut text = seen["shown"].as_str().unwrap().to_owned();
        // The colour of an error's head is the one control that KScript itself
        // writes, and only where the output begins. Any other is refused below.
        if let Some(rest) = text.strip_prefix("\u{1b}[31merror[") {
            text = format!("error[{}", rest.replacen("\u{1b}[0m", "", 1));
        }
        for c in text.chars() {
            assert!(!c.is_control() || "\r\n".contains(c), "{c:?} in {text:?}");
        }
        (text, seen["code"].as_i64().unwrap())
    }
}

#[test]
fn an_error_shows_its_code_its_title_and_harmless_text() {
    let project = Project::new("error");
    // In the file's name and in the line that the error shows.
    let file = format!("page{CONTROLS}.kscript");
    fs::write(project.0.join(&file), format!("let x = \"{CONTROLS}\" +\n")).unwrap();
    for args in [
        &["check", &file][..],
        &["run", &file],
        &["build", &file, "--out", "app"],
    ] {
        let piped = project.piped(args);
        let reply: Value = serde_json::from_slice(&piped.stdout).unwrap();
        let error = &reply["diagnostics"][0];
        let (text, code) = project.shown(args);
        assert_eq!(code, i64::from(piped.status.code().unwrap()), "{text}");
        assert_ne!(code, 0);
        // Both forms come from one registry, so the words stay free to change.
        for key in ["code", "title", "why", "help"] {
            let part = error[key].as_str().unwrap();
            assert!(!part.is_empty() && text.contains(part), "{key}: {text}");
        }
        assert!(
            text.contains("let x = ") && text.contains("2J.kscript"),
            "{text}"
        );
    }
}

#[test]
fn a_result_shows_harmless_text() {
    let project = Project::new("result");
    let file = format!("page{CONTROLS}.kscript");
    let source = format!("/// Says one{CONTROLS}\nexport fn one(): int => 1\necho one()\n");
    fs::write(project.0.join(&file), source).unwrap();
    for args in [
        &["check", &file][..],
        &["lock", &file],
        &["describe", &file],
        &["tree", &file],
    ] {
        let (text, code) = project.shown(args);
        assert_eq!(code, 0, "{args:?}: {text}");
        // Shown, not left out.
        assert!(
            text.contains("page") && text.contains("2J.kscript"),
            "{text}"
        );
        // A result without a form of its own stays the JSON that a pipe gets.
        if text.starts_with('{') {
            let reply: Value = serde_json::from_slice(&project.piped(args).stdout).unwrap();
            let seen: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(seen, reply["result"], "{text}");
        }
    }
}

#[test]
fn several_mistakes_are_a_list_and_one_without_a_place_comes_first() {
    let project = Project::new("several");
    let file = format!("page{CONTROLS}.kscript");
    let source = "echo totl\nlet a: int = \"x\"\n";
    fs::write(project.0.join(&file), source).unwrap();
    let (text, code) = project.shown(&["run", &file, "--locked"]);
    assert_eq!(code, 3, "{text}");
    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}: {text}"));
    let places = [
        at("KS_LOCK_MISSING"),
        at("2J.kscript:1:6"),
        at("2J.kscript:2:14"),
    ];
    assert!(places.is_sorted(), "{text}");
    // A place that nobody can open is no place.
    assert!(!text.contains(":0:0"), "{text}");
}

/// A reader that has gone, as `head` does, is no fault of KScript.
#[test]
fn a_closed_output_is_no_crash() {
    let project = Project::new("closed");
    fs::write(project.0.join("a.kscript"), "echo 'x'\n").unwrap();
    let temp = project.0.join("temp");
    fs::create_dir(&temp).unwrap();
    for args in [
        &["version"][..],
        &["help"],
        &["explain", "KS_IO"],
        &["check", "a.kscript"],
        &["run", "a.kscript"],
        &["a.kscript"],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = project
            .command(env!("CARGO_BIN_EXE_kscript"))
            .args(args)
            .env("TMPDIR", &temp)
            .env("TMP", &temp)
            .env("TEMP", &temp)
            .stdout(writer)
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!said.contains("KS_CRASH"), "{args:?} {said}");
        assert_ne!(out.status.code(), Some(101), "{args:?} {said}");
    }
    assert_eq!(fs::read_dir(&temp).unwrap().count(), 0);
}

/// Colour that is asked for never lets through what a project wrote.
#[cfg(all(unix, feature = "testing"))]
#[test]
fn forced_colour_lets_no_control_of_a_project_through() {
    let project = Project::new("forced");
    fs::create_dir(project.0.join("tests")).unwrap();
    let source = format!(
        "fn testSays() {{\n    echo \"{}\"\n    assert(1 == 2)\n}}\n",
        "\u{1b}[31mFAIL\u{1b}[0m"
    );
    fs::write(project.0.join("tests/a.test.kscript"), source).unwrap();
    let command = [env!("CARGO_BIN_EXE_kscript"), "test", "tests"];
    let out = project
        .command("python3")
        .env("FORCE_COLOR", "1")
        .arg("-B")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/person.py"
        ))
        .arg(json!({"command":command,"steps":[],"columns":200}).to_string())
        .output()
        .unwrap();
    let seen: Value = serde_json::from_slice(&out.stdout).unwrap();
    let shown = seen["shown"].as_str().unwrap().replace('\r', "");
    assert!(shown.contains("\u{1b}[31mFAIL\u{1b}[0m  "), "{shown:?}");
    // Only the word that starts a line of KScript's own is coloured.
    for line in shown.lines() {
        let own = line.strip_prefix("\u{1b}[31mFAIL\u{1b}[0m");
        let line = own.unwrap_or(line);
        assert!(!line.contains('\u{1b}'), "{line:?} in {shown:?}");
    }
}

/// Any other failure to write is told, and is still no crash.
#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_says_that_the_output_could_not_be_written() {
    let project = Project::new("full");
    fs::write(project.0.join("a.kscript"), "echo 'x'\n").unwrap();
    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let out = project
        .command(env!("CARGO_BIN_EXE_kscript"))
        .args(["check", "a.kscript"])
        .stdout(full)
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("error[KS_IO]"), "{said}");
    assert!(!said.contains("KS_CRASH"), "{said}");
    assert_eq!(out.status.code(), Some(3), "{said}");
}
