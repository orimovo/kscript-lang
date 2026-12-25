//! A library finds the blocks of the project it is used in, and offers a
//! command that runs as a program there.
#![cfg(all(feature = "host", feature = "ide"))]
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);

const CARDS: &str = r#"export interface Card {name: string, size: int}
export fn block(name: string, size: int = 1): Card => {name: name, size: size}"#;

const DECK: &str = r#"import "acme/cards" as cards
export interface Step {name: string, label: string}
export fn block(name: string, label: string): Step => {name: name, label: label}
fn files(): list<map> => projectBlocks("steps")
fn models(): list<map> => projectBlocks("acme/cards")
fn word(item: map): string => "{item.file}/{item.name}"
export fn named(): string => files()->map(fn(item: map): string => word(item))->join(" ")
export fn found(): string => models()->map(fn(item: map): string => word(item))->join(" ")
export fn sizes(): list<any> => models()->map(fn(item: map): any => item.block.size)
export fn command(words: list<string>): map {
    if words->first() == "make" {
        return {text: "made", files: [{path: "steps/0009_new.kscript", text: "echo 1\n"}]}
    }
    if words->first() == "outside" {
        return {text: "made", files: [{path: "steps/../../x.kscript", text: "echo 1\n"}]}
    }
    if words->first() == "twice" {
        return {text: "made", files: [{path: "steps/0001_one.kscript", text: "echo 1\n"}]}
    }
    if words->first() == "say" {
        echo "on the way"
        echo "{words->join(" ")}\nand on"
        return {text: "done"}
    }
    if words->first() == "fail" {
        return {text: "no", exitCode: 4}
    }
    return {text: "{words->join(",")}|{named()}|{found()}"}
}"#;

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-blocks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let p = Self(root);
        p.put(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/cards":{"path":"libs/cards"},"acme/deck":{"path":"libs/deck"}}}"#,
        );
        p.put(
            "libs/cards/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/cards","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"},"dependencies":{},"capabilities":[]}"#,
        );
        p.put("libs/cards/src/index.kscript", CARDS);
        p.put(
            "libs/deck/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/deck","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"},"folders":["data/steps"],"commands":{"deck":{"program":"command"}},"dependencies":{"acme/cards":{"shared":true}},"capabilities":[]}"#,
        );
        p.put("libs/deck/src/index.kscript", DECK);
        p.put(
            "models.kscript",
            "import \"acme/cards\" as card\nexport card big(size: 9) {}\nexport card small {}\n",
        );
        for (file, name) in [("0002_two", "two"), ("0001_one", "one")] {
            p.put(
                &format!("data/steps/{file}.kscript"),
                &format!(
                    "import \"acme/deck\" as step\nexport step {name}(label: \"{name}\") {{}}\n"
                ),
            );
        }
        p
    }

    fn put(&self, path: &str, source: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn run(&self, args: &[&str]) -> (Option<i32>, Value) {
        self.run_in(None, args)
    }

    /// With this value of KSCRIPT_ENV in the shell.
    fn run_in(&self, environment: Option<&str>, args: &[&str]) -> (Option<i32>, Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .envs(environment.map(|name| ("KSCRIPT_ENV", name)))
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let data = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (out.status.code(), data)
    }

    fn output(&self, args: &[&str]) -> String {
        let (code, data) = self.run(args);
        assert_eq!(code, Some(0), "{data}");
        match &data {
            Value::String(text) => text.trim_end().to_owned(),
            data => data["result"]["output"]
                .as_str()
                .or(data["result"]["text"].as_str())
                .unwrap_or_default()
                .to_owned(),
        }
    }

    fn code(&self, args: &[&str]) -> String {
        let (code, data) = self.run(args);
        assert_ne!(code, Some(0), "{data}");
        data["diagnostics"][0]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MAIN: &str = r#"import "acme/deck" as deck
import "acme/cards" as card
import "./models.kscript" as models
card own(size: 5) {}
echo "{deck.named()}|{deck.found()}|{deck.sizes()->toJson()}"
"#;

#[test]
fn a_library_finds_the_blocks_of_the_project() {
    let p = Project::new("found");
    p.put("main.kscript", MAIN);
    assert_eq!(
        p.output(&["run", "main.kscript"]),
        "0001_one/one 0002_two/two|main/own models/big models/small|[5,9,1]"
    );
}

/// Migrations run in this order. The tenth import is not the second.
#[test]
fn more_than_ten_files_of_a_folder_keep_the_order_of_their_names() {
    let p = Project::new("ten");
    p.put("main.kscript", MAIN);
    let mut expected = vec!["0001_one/one".to_owned(), "0002_two/two".to_owned()];
    for at in 3..=12 {
        p.put(
            &format!("data/steps/{at:04}_s.kscript"),
            &format!("import \"acme/deck\" as step\nexport step s{at}(label: \"s\") {{}}\n"),
        );
        expected.push(format!("{at:04}_s/s{at}"));
    }
    let output = p.output(&["run", "main.kscript"]);
    let found = output.split('|').next().unwrap();
    assert_eq!(found.split(' ').collect::<Vec<_>>(), expected);
}

#[test]
fn a_file_of_a_folder_exports_one_block() {
    let p = Project::new("one");
    p.put("main.kscript", MAIN);
    p.put(
        "data/steps/0003_none.kscript",
        "export fn other(): int => 1\n",
    );
    assert_eq!(p.code(&["check", "main.kscript"]), "KS_FOLDER");
}

#[test]
fn the_project_can_move_the_folder() {
    let p = Project::new("moved");
    p.put("main.kscript", MAIN);
    fs::rename(p.0.join("data"), p.0.join("other")).unwrap();
    assert!(p.output(&["run", "main.kscript"]).starts_with("|main/own"));
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    p.put(
        "kscript.json",
        &manifest.replacen('{', r#"{"paths":{"steps":"other/steps"},"#, 1),
    );
    assert!(
        p.output(&["run", "main.kscript"])
            .starts_with("0001_one/one")
    );
}

#[test]
fn only_a_library_asks_and_only_for_what_it_may_see() {
    let p = Project::new("refused");
    p.put(
        "main.kscript",
        "fn all(): list<map> => projectBlocks(\"steps\")\necho all()\n",
    );
    assert_eq!(p.code(&["check", "main.kscript"]), "KS_CALL");
    let asks = |name: &str| {
        p.put("main.kscript", MAIN);
        let asked = format!("projectBlocks(\"{name}\")");
        let source = DECK.replace("projectBlocks(\"steps\")", &asked);
        p.put("libs/deck/src/index.kscript", &source);
    };
    for wrong in ["other", "../steps", ""] {
        asks(wrong);
        assert_eq!(p.code(&["check", "main.kscript"]), "KS_FOLDER", "{wrong}");
    }
    // Its own blocks are for its command. Any other program shows it none.
    asks("acme/deck");
    assert_eq!(
        p.output(&["run", "main.kscript"]),
        "|main/own models/big models/small|[5,9,1]"
    );
}

#[test]
fn a_command_runs_in_the_project_and_the_main_program_does_not() {
    let p = Project::new("command");
    p.put(
        "main.kscript",
        &format!("{MAIN}throw Ran \"the program ran\"\n"),
    );
    assert_eq!(
        p.output(&["deck", "status", "--plan"]),
        "status,--plan|0001_one/one 0002_two/two|main/own models/big models/small"
    );
    let (code, data) = p.run(&["deck", "fail"]);
    assert_eq!(
        (code, &data["result"]["exitCode"]),
        (Some(4), &Value::from(4))
    );
}

#[test]
fn what_a_command_prints_stands_beside_its_result() {
    let p = Project::new("command-says");
    p.put("main.kscript", MAIN);
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&p.0)
        .env_remove("KSCRIPT_ENV")
        .args(["deck", "say", "\u{1b}[31m"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    // One document on standard output, and what was printed beside it.
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["result"]["text"], "done");
    let said = String::from_utf8(out.stderr).unwrap();
    assert_eq!(said.lines().count(), 3, "{said:?}");
    assert!(!said.contains('\u{1b}'), "{said:?}");
}

/// A project with a setting that has no value yet, and these environments.
fn with_settings(name: &str, environments: &str) -> Project {
    let p = Project::new(name);
    p.put(
        "kscript.json",
        &format!(r#"{{"schemaVersion":1,"environments":{environments},"dependencies":{{"acme/cards":{{"path":"libs/cards"}},"acme/deck":{{"path":"libs/deck"}},"acme/settings":{{"path":"libs/settings","host":["settings"]}}}}}}"#),
    );
    p.put(
        "libs/settings/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/settings","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    );
    p.put(
        "libs/settings/index.kscript",
        include_str!("support/stand_ins/settings.kscript"),
    );
    p.put(
        "main.kscript",
        &format!(
            "import \"acme/settings\" as settings\n{MAIN}settings App {{ token: hidden string }}\n"
        ),
    );
    p.run(&["lock", "main.kscript", "--env", "dev"]);
    p
}

#[test]
fn a_command_has_the_settings_of_the_project() {
    let p = with_settings("settings", "{}");
    assert_eq!(p.code(&["deck", "status"]), "KS_SETTING");
    p.put(".env", "TOKEN=made-up\n");
    assert!(p.output(&["deck", "status"]).starts_with("status|"));
}

#[test]
fn a_command_runs_in_the_environment_of_the_shell() {
    let p = with_settings("shell", r#"{"local":{},"staging":{"default":true}}"#);
    let status = |environment| {
        let (code, data) = p.run_in(environment, &["deck", "status"]);
        (code == Some(0), data["diagnostics"][0]["code"].clone())
    };
    p.put(".env.staging", "TOKEN=made-up\n");
    assert_eq!(status(None), (true, Value::Null));
    // It has no value there, and never takes the one of another environment.
    assert_eq!(status(Some("local")), (false, Value::from("KS_SETTING")));
    p.put(".env.local", "TOKEN=made-up\n");
    assert_eq!(status(Some("local")), (true, Value::Null));
}

#[test]
fn a_command_writes_new_files_of_the_project_only() {
    let p = Project::new("files");
    p.put("main.kscript", MAIN);
    p.output(&["deck", "make"]);
    assert_eq!(
        fs::read_to_string(p.0.join("data/steps/0009_new.kscript")).unwrap(),
        "echo 1\n"
    );
    fs::remove_file(p.0.join("data/steps/0009_new.kscript")).unwrap();
    assert_eq!(p.code(&["deck", "outside"]), "KS_COMMAND_RESULT");
    assert!(!p.0.parent().unwrap().join("x.kscript").exists());
    assert_ne!(p.code(&["deck", "twice"]), "");
    let first = fs::read_to_string(p.0.join("data/steps/0001_one.kscript")).unwrap();
    assert_ne!(first, "echo 1\n");
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    let moved = manifest.replacen('{', r#"{"paths":{"steps":"other"},"#, 1);
    p.put("kscript.json", &moved);
    fs::create_dir(p.0.join("other")).unwrap();
    p.output(&["deck", "make"]);
    assert!(p.0.join("other/0009_new.kscript").exists());
}

#[test]
fn a_command_does_not_run_in_production() {
    let p = Project::new("production");
    p.put("main.kscript", MAIN);
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&p.0)
        .env("KSCRIPT_ENV", "prod")
        .args(["deck", "make"])
        .output()
        .unwrap();
    assert_ne!(out.status.code(), Some(0));
    assert!(!p.0.join("data/steps/0009_new.kscript").exists());
}

#[test]
fn the_lock_does_not_list_what_a_library_found() {
    let p = Project::new("lock");
    p.put("main.kscript", MAIN);
    let (code, data) = p.run(&["lock", "main.kscript"]);
    assert_eq!(code, Some(0), "{data}");
    let mut locks = 0;
    for file in fs::read_dir(&p.0).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|e| e == "lock") {
            locks += 1;
            assert!(!fs::read_to_string(path).unwrap().contains("#blocks"));
        }
    }
    assert!(locks > 0);
}

#[test]
fn help_lists_the_command_and_asks_the_library() {
    let p = Project::new("help");
    p.put("main.kscript", MAIN);
    let help = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&p.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(help(&["help"]).contains("acme/deck"));
    let (code, asked) = p.run(&["help", "deck"]);
    assert_eq!((code, &asked), (Some(0), &p.run(&["deck", "--help"]).1));
    assert!(!help(&["help", "build"]).contains("acme/deck"));
    assert_eq!(p.run(&["help", "nothing"]).0, Some(2));
}
