use crate::support;
use serde_json::Value;
use std::{env, fs, process::Command, sync::Mutex};

// Both tests copy the CLI and run the copy. A child forked while the other test
// is still writing holds that file open, and Linux reports "Text file busy".
static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn update_is_reserved_and_refuses_redirects_and_unmanaged_installations() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = env::temp_dir().join(format!("kscript 'update' {}", std::process::id()));
    let bin = root.join("bin");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&bin).unwrap();
    let cli = bin.join(format!("kscript{}", env::consts::EXE_SUFFIX));
    support::copy_program(env!("CARGO_BIN_EXE_kscript"), &cli);
    let marker = bin.join(".kscript-install");
    let project = root.join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("kscript.json"), "invalid").unwrap();
    let run = |args: &[&str], code| {
        let output = Command::new(&cli)
            .current_dir(&project)
            .env("KSCRIPT_HOME", &project)
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert!(
        run(&["context"], 0)["result"]["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "update")
    );
    for flag in [
        "--production",
        "--developer",
        "--root",
        "--env",
        "main.kscript",
    ] {
        assert_eq!(
            run(&["update", flag], 2)["diagnostics"][0]["code"],
            "KS_USAGE"
        );
    }
    let refuse = || assert_eq!(run(&["update"], 3)["diagnostics"][0]["code"], "KS_UPDATE");
    refuse();
    fs::write(&marker, "stale\n").unwrap();
    refuse();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let foreign = project.join("marker");
        fs::write(&foreign, concat!(env!("CARGO_PKG_VERSION"), "\n")).unwrap();
        fs::remove_file(&marker).unwrap();
        symlink(&foreign, &marker).unwrap();
        refuse();
        assert!(marker.is_symlink());
    }
    assert_eq!(
        fs::read_to_string(project.join("kscript.json")).unwrap(),
        "invalid"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn chrome_is_developer_only_and_never_uses_project_commands() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = env::temp_dir().join(format!("kscript-chrome-cli-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let cli = dir.join(format!("kscript{}", env::consts::EXE_SUFFIX));
    support::copy_program(env!("CARGO_BIN_EXE_kscript"), &cli);

    let run = |args: &[&str]| {
        let output = Command::new(&cli)
            .args(args)
            .arg("--json")
            .current_dir(&dir)
            .env_remove("KSCRIPT_ENV")
            .env_remove("KSCRIPT_CATALOG")
            .env("KSCRIPT_HOME", dir.join("home"))
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    if cfg!(feature = "ide") {
        assert_eq!(
            run(&["chrome", "extension", "--env", "prod"])["diagnostics"][0]["code"],
            "KS_TOOL_ENVIRONMENT"
        );
        assert_eq!(
            run(&["chrome", "extension"])["diagnostics"][0]["code"],
            "KS_CHROME_DEPENDENCY"
        );
        let catalog = dir.join("kscript-libraries-v1.json");
        let manifest = serde_json::json!({
            "name":"kscript/chrome", "kind":"library", "version":"0.2.0",
            "exports":{".":"src/index.kscript"}
        });
        let mut data = serde_json::json!({"schemaVersion":1,"files":{
            "kscript-chrome/kscript.json":manifest.to_string(),
            "kscript-chrome/src/index.kscript":"// fixture"
        }});
        fs::write(&catalog, data.to_string()).unwrap();
        assert_eq!(
            run(&["lib", "add", "kscript/chrome"])["result"]["command"],
            "chrome"
        );
        assert_eq!(
            run(&["chrome", "extension", "--url", "other"])["diagnostics"][0]["code"],
            "KS_USAGE"
        );
        // Without an index, or with one for another version, nothing is fetched.
        for index in [
            None,
            Some(serde_json::json!({"chrome":{"version":"0.1.0"}})),
        ] {
            if let Some(index) = index {
                data["artifacts"] = index;
            }
            fs::write(&catalog, data.to_string()).unwrap();
            assert_eq!(
                run(&["chrome", "extension"])["diagnostics"][0]["code"],
                "KS_CATALOG"
            );
        }
    } else {
        assert!(run(&["chrome", "extension"])["diagnostics"].is_array());
    }
    assert!(!dir.join("home/chrome").exists());
    fs::remove_dir_all(dir).unwrap();
}

/// Only a developer's kscript has `lib update`, and only a newer release
/// brings newer libraries. JSON stays the one result.
#[cfg(unix)]
#[test]
fn an_update_to_a_newer_release_names_the_command_that_moves_the_libraries() {
    let script = include_str!("../src/update.sh");
    let start = script.find("done_update() {").unwrap();
    let end = start + script[start..].find("\n}\n").unwrap() + 3;
    let script = format!(
        "version=$1; shift\n{}done_update \"$@\"",
        &script[start..end]
    );
    let says = |new: &str, profile: &str, format: &str| {
        let args = [new, "cli", "1.0.0", "linux", "x64", profile, format];
        let output = Command::new("/bin/sh")
            .args(["-ec", &script, "kscript"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(says("1.1.0", "dev", "text").contains("kscript lib update"));
    assert!(!says("1.0.0", "dev", "text").contains("lib update"));
    assert!(!says("1.1.0", "prod", "text").contains("lib update"));
    let reply: Value = serde_json::from_str(&says("1.1.0", "dev", "json")).unwrap();
    assert_eq!(reply["result"]["version"], "1.1.0");
}
