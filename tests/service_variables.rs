//! A provider starts with no variable of its caller, but those that the
//! settings beside it name under `passVariables`.
#![cfg(all(unix, feature = "ide"))]

use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

// Writes down what it was started with, and answers each frame with nothing.
const PROVIDER: &str = r#"#!/bin/sh
env > seen
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    printf '\004\000\000\000\000\000\000\000'
done
"#;

/// A project, and beside it the folder where the person keeps the service.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("kscript-passed-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("project/tool")).unwrap();
        fs::create_dir_all(root.join("own")).unwrap();
        let place = Self(root.canonicalize().unwrap());
        let manifest = json!({"schemaVersion": 1,
            "dependencies": {"acme/tool": {"path": "tool", "host": ["service"]}}});
        place.put("project/kscript.json", &manifest.to_string());
        let tool = json!({"schemaVersion": 1, "kind": "library", "name": "acme/tool",
            "version": "1.0.0", "exports": {".": "index.kscript"}});
        place.put("project/tool/kscript.json", &tool.to_string());
        place.put(
            "project/tool/index.kscript",
            "export fn ask(): any => hostService([\"sql.query\"])\n",
        );
        place.put(
            "project/main.kscript",
            "import \"acme/tool\" as tool\ntool.ask()\n",
        );
        // A project cannot set what a provider gets.
        place.put(
            "project/.env",
            "REDIS_URL=redis://project\nNOT_NAMED=project\n",
        );
        for flags in [&[][..], &["--env", "dev"]] {
            let words = [&["lock", "main.kscript"], flags].concat();
            let output = place.command(&words).output().unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        place
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    /// A service in `folder`, with `settings` that only the owner can open.
    fn service(&self, folder: &str, settings: &str, mode: u32) -> PathBuf {
        let folder = self.0.join(folder);
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("provider");
        fs::write(&program, PROVIDER).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        // A Mac scans a new script before its first start, so it starts once here.
        let warm = Command::new(&program)
            .current_dir(&folder)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(warm.status.success(), "{warm:?}");
        fs::remove_file(folder.join("seen")).unwrap();
        let file = folder.join("kscript-services.json");
        fs::write(&file, settings).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
        program
    }

    fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .args(words)
            .current_dir(self.0.join("project"))
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            .stdin(Stdio::null());
        command
    }

    /// What the provider behind `program` found, and what the command said.
    fn seen(&self, mut command: Command, program: &Path) -> (Vec<String>, Output) {
        let output = command
            .env("REDIS_URL", "redis://mine")
            .env("NOT_NAMED", "mine")
            .env("KSCRIPT_SECRET", "s".repeat(32))
            .env("LD_LIBRARY_PATH", "/nowhere")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let seen = fs::read_to_string(program.with_file_name("seen")).unwrap();
        let mine = |line: &&str| {
            [
                "REDIS_URL=",
                "NOT_NAMED=",
                "KSCRIPT_SECRET=",
                "LD_LIBRARY_PATH=",
            ]
            .iter()
            .any(|name| line.starts_with(name))
        };
        (
            seen.lines().filter(mine).map(str::to_owned).collect(),
            output,
        )
    }

    fn run(&self, program: &Path) -> (Vec<String>, String) {
        let command = self.command(&[
            "run",
            "main.kscript",
            "--service",
            program.to_str().unwrap(),
        ]);
        let (seen, output) = self.seen(command, program);
        (seen, String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const NAMES: &str = r#"{"passVariables": ["REDIS_URL", "NOT_SET_ANYWHERE"]}"#;

#[test]
fn a_provider_gets_the_named_variables_and_no_other() {
    let place = Place::new("named");
    let program = place.service("own", NAMES, 0o600);
    let (seen, said) = place.run(&program);
    assert_eq!(seen, ["REDIS_URL=redis://mine"]);
    assert!(!said.contains("passVariables"), "{said}");
}

#[test]
fn a_built_program_passes_them_too() {
    let place = Place::new("built");
    let program = place.service("own", NAMES, 0o600);
    let built = place.0.join("built");
    let words = ["build", "main.kscript", "--out", built.to_str().unwrap()];
    assert!(place.command(&words).output().unwrap().status.success());
    let mut command = Command::new(built);
    command
        .args(["--service", program.to_str().unwrap()])
        .current_dir(&place.0)
        .stdin(Stdio::null());
    assert_eq!(place.seen(command, &program).0, ["REDIS_URL=redis://mine"]);
}

#[test]
fn nothing_is_passed_where_the_list_may_not_count() {
    let place = Place::new("refused");
    for (folder, settings, mode, why) in [
        // Settings without the list, as every provider had them before.
        ("own", r#"{}"#, 0o600, ""),
        // Others could have written it.
        ("open", NAMES, 0o644, "others may open"),
        // Of the project, and of a package in it.
        ("project/bin", NAMES, 0o600, "in a project"),
        ("project/tool/bin", NAMES, 0o600, "in a project"),
        // Another object's key of that name says nothing.
        (
            "inner",
            r#"{"redis": {"passVariables": ["REDIS_URL"]}}"#,
            0o600,
            "",
        ),
        (
            "twice",
            r#"{"passVariables": [], "passVariables": ["REDIS_URL"]}"#,
            0o600,
            "up to 8 names",
        ),
        (
            "shell",
            r#"{"passVariables": ["REDIS_URL", "BASH_ENV"]}"#,
            0o600,
            "up to 8 names",
        ),
        // One name that may not pass refuses the whole list.
        (
            "steers",
            r#"{"passVariables": ["REDIS_URL", "KSCRIPT_SECRET"]}"#,
            0o600,
            "up to 8 names",
        ),
        (
            "loads",
            r#"{"passVariables": ["REDIS_URL", "LD_LIBRARY_PATH"]}"#,
            0o600,
            "up to 8 names",
        ),
        (
            "lower",
            r#"{"passVariables": ["REDIS_URL", "path"]}"#,
            0o600,
            "up to 8 names",
        ),
        (
            "text",
            r#"{"passVariables": "REDIS_URL"}"#,
            0o600,
            "up to 8 names",
        ),
        (
            "many",
            r#"{"passVariables": ["REDIS_URL","B","C","D","E","F","G","H","I"]}"#,
            0o600,
            "up to 8 names",
        ),
    ] {
        let program = place.service(folder, settings, mode);
        let (seen, said) = place.run(&program);
        assert_eq!(seen, Vec::<String>::new(), "{folder}");
        match why {
            "" => assert!(!said.contains("passVariables"), "{folder} {said}"),
            why => assert!(said.contains(why), "{folder} {said}"),
        }
    }
}

#[test]
fn a_settings_file_by_another_name_counts_for_nothing() {
    let place = Place::new("linked");
    // A second name of the file, and a link in its place.
    let twice = place.service("twice", NAMES, 0o600);
    fs::hard_link(
        twice.with_file_name("kscript-services.json"),
        place.0.join("other-name"),
    )
    .unwrap();
    let (seen, said) = place.run(&twice);
    assert_eq!(seen, Vec::<String>::new());
    assert!(said.contains("others may open or link"), "{said}");
    let linked = place.service("linked", NAMES, 0o600);
    let settings = linked.with_file_name("kscript-services.json");
    fs::rename(&settings, place.0.join("kept.json")).unwrap();
    std::os::unix::fs::symlink(place.0.join("kept.json"), &settings).unwrap();
    assert_eq!(place.run(&linked).0, Vec::<String>::new());
}
