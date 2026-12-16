use serde_json::Value;
use std::{env, fs, process::Command};

#[test]
fn installed_command_preserves_plain_output_and_uses_its_own_global_root() {
    let root = env::temp_dir().join(format!("ks cli-{}", std::process::id()));
    let bin = root.join("bin");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&bin).unwrap();
    let cli = bin.join(format!("kscript{}", env::consts::EXE_SUFFIX));
    fs::write(bin.join(".kscript-install"), "0.1.0").unwrap();
    fs::copy(env!("CARGO_BIN_EXE_kscript"), &cli).unwrap();
    fs::write(
        root.join("kscript.json"),
        include_str!("../examples/starter/kscript.json"),
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        let r = Command::new(&cli)
            .current_dir(&bin)
            .env_remove("KSCRIPT_HOME")
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        assert!(r.status.success(), "{args:?}: {r:?}");
        String::from_utf8(r.stdout).unwrap()
    };
    assert_eq!(
        invoke(&["--version"]),
        format!("kscript {}\n", env!("CARGO_PKG_VERSION"))
    );
    let version: Value = serde_json::from_str(&invoke(&["-V", "--json"])).unwrap();
    assert_eq!(version["result"]["version"], env!("CARGO_PKG_VERSION"));
    invoke(&["lib", "get", "--global", "--omit=local"]);
    assert!(root.join("kscript.libs.lock").is_file());
    let file = "demo script.kscript";
    fs::write(bin.join(file), "let x = 7").unwrap();
    assert_eq!(invoke(&[file]), "");
    fs::write(bin.join(file), "echo 'Joan'\necho ''").unwrap();
    assert_eq!(invoke(&[file]), "Joan\n\n");
    assert_eq!(invoke(&[file, "--json"]), invoke(&["run", file]));
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "host")]
#[test]
fn web_starter_is_offline_locked_and_refuses_replacement() {
    // macOS may expose its private temporary directory through /var.
    // Resolve the test harness root while keeping the starter's refusal
    // of linked destination directories intact.
    let root = env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-web-starter-{}", std::process::id()));
    let cli = env!("CARGO_BIN_EXE_kscript");
    let create = || {
        Command::new(cli)
            .args(["new", "--web"])
            .arg(&root)
            .output()
            .unwrap()
    };
    let created = create();
    assert!(created.status.success(), "{created:?}");
    let app = root.join("web.kscript");
    let check = Command::new(cli)
        .arg("check")
        .arg(&app)
        .arg("--locked")
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
    fs::write(&app, "echo 42").unwrap();
    assert!(!create().status.success());
    assert_eq!(fs::read_to_string(app).unwrap(), "echo 42");
    fs::remove_dir_all(root).unwrap();
}
