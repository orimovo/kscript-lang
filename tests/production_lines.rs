//! The command of production has no code that checks a publisher, so it takes
//! no library without a path and says what to do instead.
#![cfg(not(any(feature = "host", feature = "lsp")))]
use std::{fs, process::Command};

#[test]
fn a_line_without_a_path_is_refused_with_both_ways_out() {
    let root = std::env::temp_dir().join(format!("ks-production-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let line = format!(
        r#"{{"version":"1.0.0","digest":"k1:{}","size":1}}"#,
        "0".repeat(64)
    );
    let named = |name: &str| format!(r#""{name}":{{"pin":{line}}}"#);
    let manifest = format!(
        r#"{{"schemaVersion":1,"dependencies":{{{},{}}}}}"#,
        named("kscript/probe"),
        named("kscript/other")
    );
    fs::write(root.join("kscript.json"), manifest).unwrap();
    fs::write(root.join("main.kscript"), "echo 1\n").unwrap();
    for command in ["run", "check"] {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&root)
            .args([command, "main.kscript", "--json"])
            .output()
            .unwrap();
        let told = String::from_utf8(out.stdout).unwrap();
        assert!(!out.status.success(), "{told}");
        for part in [
            "noPublisher",
            "kscript/other, kscript/probe",
            "kscript build",
            "kscript lib vendor",
        ] {
            assert!(told.contains(part), "{command}: {told}");
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_a_name_of_the_usual_form_is_shown() {
    let root = std::env::temp_dir().join(format!("ks-production-names-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let line = format!(
        r#"{{"pin":{{"version":"1.0.0","digest":"k1:{}","size":1}}}}"#,
        "0".repeat(64)
    );
    let manifest = format!(
        r#"{{"schemaVersion":1,"dependencies":{{"kscript/probe":{line},"Odd Name":{line},"kscript/odd\nname":{line}}}}}"#
    );
    fs::write(root.join("kscript.json"), manifest).unwrap();
    fs::write(root.join("main.kscript"), "echo 1\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&root)
        .args(["check", "main.kscript", "--json"])
        .output()
        .unwrap();
    let told = String::from_utf8(out.stdout).unwrap();
    assert!(!out.status.success(), "{told}");
    assert!(
        told.contains("kscript/probe and 2 with a malformed name"),
        "{told}"
    );
    for part in ["Odd", "odd"] {
        assert!(!told.contains(part), "{told}");
    }
    fs::remove_dir_all(root).unwrap();
}
