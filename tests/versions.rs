//! `kscript version` and which release runs a command. The installation is a
//! temporary folder with the built command in it. Its kept releases are shell
//! scripts that say who ran. Nothing here reaches the network: every release
//! that a test asks for is there already, or the command refuses first.
//! Downloads are covered by the unit tests of `src/versions.rs`.
#![cfg(all(unix, feature = "ide"))]
use crate::support;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};
#[cfg(feature = "mcp")]
use std::{io::Write, process::Stdio};

const OWN: &str = env!("CARGO_PKG_VERSION");

struct Computer(PathBuf);

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Computer {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-versions-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("home/bin")).unwrap();
        fs::create_dir_all(root.join("shop/src")).unwrap();
        let computer = Self(root);
        computer.write("home/bin/.kscript-install", &format!("{OWN}\n"));
        support::copy_program(env!("CARGO_BIN_EXE_kscript"), computer.installed());
        computer.write("shop/main.kscript", "echo 'here'\n");
        computer
    }

    fn installed(&self) -> PathBuf {
        self.0.join("home/bin/kscript")
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.0.join(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }

    /// A kept release. One that is new enough names `version` in its context.
    fn keep(&self, version: &str, reads_pins: bool) {
        let folder = format!("home/versions/{version}/bin");
        fs::create_dir_all(self.0.join(&folder)).unwrap();
        self.write(
            &format!("{folder}/.kscript-install"),
            &format!("{version}\n"),
        );
        let commands = if reads_pins { "\"version\"" } else { "" };
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = context ]; then echo '{{\"result\":{{\"commands\":[{commands}]}}}}'; exit 0; fi\necho \"kept {version}: $*\"\nexit 7\n"
        );
        let source = format!("{folder}/script");
        self.write(&source, &script);
        let source = self.0.join(source);
        fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
        support::copy_program(source, self.0.join(folder).join("kscript"));
    }

    fn command(&self, program: &Path, folder: &str, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.0.join(folder))
            .args(args)
            .env_remove("KSCRIPT_USE")
            .env_remove("KSCRIPT_HOME")
            .env_remove("KSCRIPT_ENV");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(&self.installed(), "shop", args)
            .output()
            .unwrap()
    }

    fn asking(&self, version: &str, args: &[&str]) -> Output {
        self.command(&self.installed(), "shop", args)
            .env("KSCRIPT_USE", version)
            .output()
            .unwrap()
    }

    fn result(&self, args: &[&str]) -> Value {
        let output = self.run(&[args, &["--json"]].concat());
        assert!(output.status.success(), "{args:?}: {output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].clone()
    }
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn refusal(output: &Output) -> String {
    assert!(!output.status.success(), "{output:?}");
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    reply["diagnostics"][0]["code"].as_str().unwrap().to_owned()
}

#[test]
fn the_variable_wins_over_the_project_and_the_project_over_the_computer() {
    let computer = Computer::new("order");
    for version in ["1.0.0", "2.0.0", "2.0.1", "2.1.0-rc.1"] {
        computer.keep(version, true);
    }
    let own = format!("kscript {OWN}");
    assert_eq!(said(&computer.run(&["--version"])), own);
    computer.result(&["version", "use", "1.0.0"]);
    let ran = computer.run(&["main.kscript", "two words"]);
    assert_eq!(said(&ran), "kept 1.0.0: main.kscript two words");
    // The status of the kept release is the status of the command.
    assert_eq!(ran.status.code(), Some(7));
    computer.write(
        "shop/kscript.json",
        r#"{"schemaVersion":1,"kscript":"2.0"}"#,
    );
    let mut below = computer.command(&computer.installed(), "shop/src", &["check"]);
    let ran = below.output().unwrap();
    assert_eq!(said(&ran), "kept 2.0.1: check");
    let ran = computer.asking("2.0.0", &["--version"]);
    assert_eq!(said(&ran), "kept 2.0.0: --version");
    // A candidate runs only when it is named.
    let ran = computer.asking("2.1.0-rc.1", &["--version"]);
    assert_eq!(said(&ran), "kept 2.1.0-rc.1: --version");
    assert_eq!(
        refusal(&computer.asking("2.1", &["--version", "--json"])),
        "KS_VERSION_MISSING"
    );
    // `latest` is the newest that is here, and never a candidate.
    let latest = computer.asking("latest", &["--version"]);
    assert!(
        said(&latest) == own || said(&latest) == "kept 2.0.1: --version",
        "{latest:?}"
    );

    let shown = computer.result(&["version"]);
    assert_eq!(shown["chosenBy"], "project");
    assert_eq!(shown["asked"], "2.0");
    assert_eq!(shown["version"], "2.0.1");
    assert_eq!(shown["installed"]["version"], OWN);
    // Managing versions is never handed to a kept release.
    assert!(computer.run(&["help", "version"]).status.success());
    // Naming the flag changes nothing where the version is already here.
    let ran = computer.run(&["--install-version", "test"]);
    assert_eq!(said(&ran), "kept 2.0.1: test");

    // A kept release that is started by itself runs itself.
    let direct = "home/versions/3.0.0/bin";
    fs::create_dir_all(computer.0.join(direct)).unwrap();
    computer.write(&format!("{direct}/.kscript-install"), "3.0.0\n");
    let program = computer.0.join(direct).join("kscript");
    support::copy_program(env!("CARGO_BIN_EXE_kscript"), &program);
    let mut command = computer.command(&program, "shop", &["--version"]);
    let ran = command.env("KSCRIPT_USE", "1.0.0").output().unwrap();
    assert_eq!(said(&ran), own);
}

#[test]
fn a_version_that_is_not_here_is_named_and_not_downloaded() {
    let computer = Computer::new("missing");
    computer.keep("1.0.0", true);
    for (asked, code) in [
        ("9.9.9", "KS_VERSION_MISSING"),
        ("9.9", "KS_VERSION_MISSING"),
        ("../1.0.0", "KS_SEMVER"),
        ("https://example.com", "KS_SEMVER"),
    ] {
        let ran = computer.asking(asked, &["main.kscript", "--json"]);
        assert_eq!(refusal(&ran), code, "{asked}");
    }
    computer.write(
        "shop/kscript.json",
        r#"{"schemaVersion":1,"kscript":"7.1"}"#,
    );
    let ran = computer.run(&["check", "main.kscript", "--json"]);
    assert_eq!(refusal(&ran), "KS_VERSION_MISSING");
    let reply: Value = serde_json::from_slice(&ran.stdout).unwrap();
    assert_eq!(reply["diagnostics"][0]["asked"], "7.1");
    assert_eq!(reply["diagnostics"][0]["chosenBy"], "project");
    let shown = computer.result(&["version"]);
    assert_eq!(shown["version"], Value::Null);
    let kept = fs::read_dir(computer.0.join("home/versions")).unwrap();
    assert_eq!(kept.count(), 1);
}

#[test]
fn a_project_names_a_release_or_a_series_and_nothing_else() {
    let computer = Computer::new("manifest");
    for value in [
        r#""../1.0.0""#,
        r#""https://example.com/kscript""#,
        r#"">=1.0.0""#,
        r#""latest""#,
        r#""1""#,
        r#""""#,
        "1",
    ] {
        let manifest = format!(r#"{{"schemaVersion":1,"kscript":{value}}}"#);
        computer.write("shop/kscript.json", &manifest);
        // None of these chooses a release, and the project is refused.
        let ran = computer.run(&["check", "main.kscript", "--json"]);
        assert_eq!(refusal(&ran), "KS_MANIFEST", "{value}");
    }
    computer.write(
        "shop/kscript.json",
        &format!(r#"{{"schemaVersion":1,"kscript":"{OWN}"}}"#),
    );
    assert!(computer.run(&["check", "main.kscript"]).status.success());
}

#[test]
fn pin_and_unpin_change_one_setting() {
    let computer = Computer::new("pin");
    computer.keep("1.0.0", false);
    computer.keep("2.0.3", true);
    let original = "{\n  \"schemaVersion\": 1,\n  \"name\": \"acme/shop\",\n  \"http\": { \"port\": 8123 }\n}\n";
    computer.write("shop/kscript.json", original);
    assert!(computer.run(&["lock", "main.kscript"]).status.success());

    let pinned = computer.result(&["version", "pin", "2.0"]);
    assert_eq!(pinned["pinned"], "2.0");
    assert_eq!(pinned["version"], "2.0.3");
    let written = computer.read("shop/kscript.json");
    assert_eq!(
        written,
        original.replace("8123 }", "8123 },\n  \"kscript\": \"2.0\"")
    );
    // An exact release replaces the series in place.
    computer.result(&["version", "pin", "2.0.3"]);
    let exact = written.replace("\"2.0\"", "\"2.0.3\"");
    assert_eq!(computer.read("shop/kscript.json"), exact);

    // One that cannot read the setting would refuse the whole project.
    let ran = computer.run(&["version", "pin", "1.0.0", "--json"]);
    assert_eq!(refusal(&ran), "KS_VERSION_PIN");
    assert_eq!(computer.read("shop/kscript.json"), exact);

    assert_eq!(computer.result(&["version", "unpin"])["unpinned"], true);
    assert_eq!(computer.read("shop/kscript.json"), original);
    assert_eq!(computer.result(&["version", "unpin"])["unpinned"], false);

    // The pin is no part of what a lock covers.
    computer.result(&["version", "pin", OWN]);
    assert!(
        computer
            .run(&["run", "main.kscript", "--locked"])
            .status
            .success()
    );

    let library = r#"{"schemaVersion":1,"kind":"library","name":"acme/math","version":"1.0.0","kscript":"2.0","exports":{".":"src/index.kscript"}}"#;
    computer.write("shop/kscript.json", library);
    let ran = computer.run(&["version", "pin", "2.0.3", "--json"]);
    assert_eq!(refusal(&ran), "KS_VERSION_PIN");
    assert_eq!(computer.read("shop/kscript.json"), library);
    // A library's range is no pin.
    assert_eq!(computer.result(&["version"])["chosenBy"], "installed");

    fs::remove_file(computer.0.join("shop/kscript.json")).unwrap();
    let ran = computer.run(&["version", "pin", "2.0.3", "--json"]);
    assert_eq!(refusal(&ran), "KS_PROJECT");
}

#[test]
fn a_pin_never_leaves_a_project_file_too_large_to_read() {
    let computer = Computer::new("full");
    computer.keep("2.0.3", true);
    let manifest = |length: usize| {
        let text = r#"{"schemaVersion":1}"#;
        format!("{text}{}", " ".repeat(length - text.len()))
    };
    // With the setting it has exactly the 65,536 bytes that are read.
    let added = r#", "kscript": "2.0.3""#.len();
    computer.write("shop/kscript.json", &manifest(65536 - added));
    computer.result(&["version", "pin", "2.0.3"]);
    assert_eq!(computer.read("shop/kscript.json").len(), 65536);
    computer.write("shop/kscript.json", &manifest(65537 - added));
    let ran = computer.run(&["version", "pin", "2.0.3", "--json"]);
    assert_eq!(refusal(&ran), "KS_MANIFEST");
    assert_eq!(computer.read("shop/kscript.json"), manifest(65537 - added));
}

#[test]
fn list_and_remove_keep_what_is_in_use() {
    let computer = Computer::new("remove");
    computer.keep("0.0.1", true);
    computer.keep("999.0.0", true);
    computer.result(&["version", "use", "0.0.1"]);
    let list = computer.result(&["version", "list"]);
    let rows: Vec<Value> = list["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            json!([
                row["version"],
                row["runs"],
                row["default"],
                row["installed"]
            ])
        })
        .collect();
    let expected = [
        json!(["999.0.0", false, false, false]),
        json!([OWN, false, false, true]),
        json!(["0.0.1", true, true, false]),
    ];
    assert_eq!(rows, expected);
    for (version, code) in [
        ("0.0.1", "KS_VERSION_KEPT"),
        (OWN, "KS_VERSION_KEPT"),
        ("5.0.0", "KS_VERSION_MISSING"),
        ("999.0", "KS_SEMVER"),
        ("../bin", "KS_SEMVER"),
    ] {
        let ran = computer.run(&["version", "remove", version, "--json"]);
        assert_eq!(refusal(&ran), code, "{version}");
    }
    let removed = computer.result(&["version", "remove", "999.0.0"]);
    assert_eq!(removed["removed"], "999.0.0");
    assert!(!computer.0.join("home/versions/999.0.0").exists());
    // Back to what setup installed.
    computer.result(&["version", "use", OWN]);
    assert_eq!(
        said(&computer.run(&["--version"])),
        format!("kscript {OWN}")
    );
    computer.result(&["version", "remove", "0.0.1"]);
    // The computer's version is gone from the disk: it is named, and another
    // can be chosen.
    computer.keep("0.0.2", true);
    computer.result(&["version", "use", "0.0.2"]);
    fs::remove_dir_all(computer.0.join("home/versions/0.0.2")).unwrap();
    let ran = computer.run(&["main.kscript", "--json"]);
    assert_eq!(refusal(&ran), "KS_VERSION_MISSING");
    computer.result(&["version", "use", OWN]);
    assert_eq!(said(&computer.run(&["main.kscript"])), "here");
    let ran = computer.run(&["--install-version", "main.kscript"]);
    assert_eq!(said(&ran), "here");
    let ran = computer.run(&["version", "set", "1.2.0", "--json"]);
    assert_eq!(refusal(&ran), "KS_USAGE");
}

#[test]
fn the_project_of_the_named_file_chooses_not_the_folder_you_are_in() {
    let computer = Computer::new("named");
    computer.keep("1.0.0", true);
    fs::create_dir_all(computer.0.join("tool")).unwrap();
    computer.write("tool/tool.kscript", "echo 'tool'\n");
    computer.write(
        "shop/kscript.json",
        r#"{"schemaVersion":1,"kscript":"1.0.0"}"#,
    );
    let from = |folder: &str, args: &[&str]| {
        let mut command = computer.command(&computer.installed(), folder, args);
        said(&command.output().unwrap())
    };
    // A file of another project never gets the version of this folder.
    for args in [
        &["../tool/tool.kscript"][..],
        &["run", "../tool/tool.kscript"],
        &["run", "--env", "dev", "../tool/tool.kscript"],
    ] {
        let ran = from("shop", args);
        assert!(
            ran.contains("tool") && !ran.contains("kept"),
            "{args:?}: {ran}"
        );
    }
    // A file of a pinned project keeps its version from anywhere.
    for args in [
        &["../shop/main.kscript"][..],
        &["run", "../shop/main.kscript"],
        &["run", "../shop"],
        &["check", "--locked", "../shop/main.kscript"],
    ] {
        let kept = format!("kept 1.0.0: {}", args.join(" "));
        assert_eq!(from("tool", args), kept, "{args:?}");
    }
    // Without a file it is the folder, also from below it.
    assert_eq!(from("shop/src", &["check"]), "kept 1.0.0: check");
    // Code from the command line and a new project name no file of a project.
    for args in [
        &["-r", "echo 'typed'"][..],
        &["run", "-r", "echo 'typed'"],
        &["make", "app", "new"],
    ] {
        let kept = format!("kept 1.0.0: {}", args.join(" "));
        assert_eq!(from("shop", args), kept, "{args:?}");
    }
    let typed = from("tool", &["-r", "echo 'typed'"]);
    assert!(
        typed.contains("typed") && !typed.contains("kept"),
        "{typed}"
    );
    // `--locked` before the file does not hide it.
    let args = ["run", "--locked", "../shop/main.kscript"];
    let kept = format!("kept 1.0.0: {}", args.join(" "));
    assert_eq!(from("tool", &args), kept);
}

#[test]
fn a_project_cannot_choose_a_release_from_before_versions() {
    let computer = Computer::new("floor");
    computer.keep("0.1.0", true);
    let pin = |spec: &str| {
        let manifest = format!(r#"{{"schemaVersion":1,"kscript":"{spec}"}}"#);
        computer.write("shop/kscript.json", &manifest);
    };
    for spec in ["0.1.0", "0.1"] {
        pin(spec);
        for args in [
            &["main.kscript", "--json"][..],
            &["--install-version", "main.kscript", "--json"],
            &["lsp", "--env", "dev", "--json"],
            &["version", "install", "--json"],
        ] {
            assert_eq!(refusal(&computer.run(args)), "KS_VERSION_PIN", "{args:?}");
        }
        assert_eq!(computer.result(&["version"])["version"], Value::Null);
    }
    computer.write("shop/kscript.json", r#"{"schemaVersion":1}"#);
    for spec in ["0.1.0", "0.1"] {
        let ran = computer.run(&["version", "pin", spec, "--json"]);
        assert_eq!(refusal(&ran), "KS_VERSION_PIN", "{spec}");
    }
    assert_eq!(computer.read("shop/kscript.json"), r#"{"schemaVersion":1}"#);
    // A person still chooses it.
    let ran = computer.asking("0.1.0", &["main.kscript"]);
    assert_eq!(said(&ran), "kept 0.1.0: main.kscript");
    computer.result(&["version", "use", "0.1.0"]);
    let ran = computer.run(&["main.kscript"]);
    assert_eq!(said(&ran), "kept 0.1.0: main.kscript");
}

/// `kscript mcp` starts this program again for code that it runs.
#[cfg(feature = "mcp")]
#[test]
fn code_run_by_the_mcp_server_uses_the_release_of_the_server() {
    let computer = Computer::new("mcp");
    computer.keep("1.0.0", true);
    computer.result(&["version", "use", "1.0.0"]);
    // An installed release reads the catalogue beside it.
    let catalogue = computer.0.join("home/bin/kscript-libraries-v1.json");
    fs::copy(support::mcp_stand_in(), catalogue).unwrap();
    computer.write(
        "shop/kscript.json",
        r#"{"schemaVersion":1,"devDependencies":{"kscript/mcp":{"version":"0.1.0"}}}"#,
    );
    let mut server = computer
        .command(&computer.installed(), "shop", &["mcp", "--env", "local"])
        .env("KSCRIPT_USE", OWN)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let ask = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ask",
        "arguments":{"asks":[{"op":"run","code":"echo 'child'"}]}}});
    let mut input = server.stdin.take().unwrap();
    writeln!(input, "{ask}").unwrap();
    drop(input);
    let output = server.wait_with_output().unwrap();
    let reply = said(&output);
    assert!(reply.contains("child"), "{output:?}");
    assert!(!reply.contains("kept 1.0.0"), "{output:?}");
}

#[test]
fn a_command_that_setup_did_not_install_switches_nothing() {
    let computer = Computer::new("unmanaged");
    computer.write(
        "shop/kscript.json",
        r#"{"schemaVersion":1,"kscript":"7.1"}"#,
    );
    let built = Path::new(env!("CARGO_BIN_EXE_kscript"));
    let run = |args: &[&str]| computer.command(built, "shop", args).output().unwrap();
    assert!(run(&["main.kscript"]).status.success());
    let shown: Value = serde_json::from_slice(&run(&["version", "--json"]).stdout).unwrap();
    assert_eq!(shown["result"]["managed"], false);
    for args in [
        &["version", "list", "--json"][..],
        &["version", "use", "1.0.0", "--json"],
        &["--install-version", "main.kscript", "--json"],
    ] {
        assert_eq!(refusal(&run(args)), "KS_VERSION_UNMANAGED", "{args:?}");
    }
}

/// The rewrite of a project file keeps its permissions.
#[test]
fn a_pin_keeps_the_permissions_of_the_project_file() {
    let computer = Computer::new("mode");
    computer.keep("2.0.3", true);
    computer.write("shop/kscript.json", r#"{"schemaVersion":1}"#);
    let file = computer.0.join("shop/kscript.json");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    for args in [&["version", "pin", "2.0.3"][..], &["version", "unpin"]] {
        computer.result(args);
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{args:?}");
    }
}

/// The kept release is asked about itself between the read and the write, so
/// its script stands in for somebody who edits the file meanwhile.
#[test]
fn a_pin_leaves_a_project_file_that_changed_meanwhile() {
    let computer = Computer::new("meanwhile");
    computer.keep("2.0.3", true);
    computer.write("shop/kscript.json", r#"{"schemaVersion":1}"#);
    let newer = r#"{"schemaVersion":1,"name":"acme/shop"}"#;
    let file = computer.0.join("shop/kscript.json");
    let script = format!(
        "#!/bin/sh\necho '{newer}' > '{}'\necho '{{\"result\":{{\"commands\":[\"version\"]}}}}'\n",
        file.display()
    );
    computer.write("home/versions/2.0.3/bin/script", &script);
    let binary = computer.0.join("home/versions/2.0.3/bin/kscript");
    fs::remove_file(&binary).unwrap();
    support::copy_program(computer.0.join("home/versions/2.0.3/bin/script"), binary);
    let ran = computer.run(&["version", "pin", "2.0.3", "--json"]);
    assert_eq!(refusal(&ran), "KS_IO");
    assert_eq!(computer.read("shop/kscript.json"), format!("{newer}\n"));
}

#[test]
fn a_project_pin_chooses_no_release_for_user_wide_tools() {
    let computer = Computer::new("global");
    computer.keep("1.0.0", true);
    let pinned = r#"{"schemaVersion":1,"kscript":"1.0.0"}"#;
    computer.write("shop/kscript.json", pinned);
    let ran = computer.run(&["lib", "update", "--global", "--json"]);
    assert!(!said(&ran).contains("kept 1.0.0"), "{ran:?}");
    // A colour switch in front hides no command, and goes to no kept release.
    for args in [
        &["--no-ansi", "lib", "update", "--global"][..],
        &["--ansi", "version"],
    ] {
        let ran = computer.run(args);
        assert!(!said(&ran).contains("kept 1.0.0"), "{ran:?}");
    }
    let ran = computer.run(&["--no-ansi", "check"]);
    assert_eq!(said(&ran), "kept 1.0.0: check");
}
