#![cfg(feature = "host")]
use std::{fs, process::Command};

#[test]
fn application_manifest_precedes_defaults_and_explicit_files_win() {
    let root = std::env::temp_dir().join(format!("ks-discovery-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let work = root.join("nested");
    fs::create_dir(&work).unwrap();
    fs::write(root.join("main.kscript"), "fn main() { echo 1 }").unwrap();
    fs::write(root.join("index.kscript"), "echo 2").unwrap();
    let run = |args: &[&str], nested: bool| {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(if nested { &work } else { &root })
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    };
    assert_eq!(run(&[], false).stdout, b"1\n");
    fs::write(
        root.join("kscript.json"),
        r#"{"schemaVersion":1,"app":{"main":"app.kscript"},"dependencies":{}}"#,
    )
    .unwrap();
    assert!(
        String::from_utf8(run(&["run"], true).stdout)
            .unwrap()
            .contains("KS_ENTRY")
    );
    assert_eq!(run(&["main.kscript"], false).stdout, b"1\n");
    fs::write(root.join("app.kscript"), "fn main() { echo 3 }").unwrap();
    assert_eq!(run(&[], true).stdout, b"3\n");
    for args in [&["run"][..], &["run", "."], &["run", "--env", "dev"]] {
        let data: serde_json::Value = serde_json::from_slice(&run(args, false).stdout).unwrap();
        assert_eq!(data["result"]["output"], "3");
    }
    assert!(run(&["lock"], true).status.success());
    assert!(run(&["check", "--locked"], true).status.success());
    assert!(run(&["--help"], true).stdout.starts_with(b"KScript "));
    fs::remove_dir_all(root).unwrap();
}
