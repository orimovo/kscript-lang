use serde_json::Value;
use std::{env, fs, process::Command};

#[test]
fn update_is_reserved_and_refuses_redirects_and_unmanaged_installations() {
    let root = env::temp_dir().join(format!("kscript 'update' {}", std::process::id()));
    let bin = root.join("bin");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&bin).unwrap();
    let cli = bin.join(format!("kscript{}", env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_kscript"), &cli).unwrap();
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
