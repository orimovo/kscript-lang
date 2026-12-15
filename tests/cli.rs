use serde_json::Value;
use std::{env, fs, process::Command};

#[test]
fn installed_command_preserves_plain_output_and_uses_its_own_global_root() {
    let root = env::temp_dir().join(format!("ks cli-{}", std::process::id()));
    let bin = root.join("bin");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&bin).unwrap();
    let cli = bin.join(format!("kscript-lang{}", env::consts::EXE_SUFFIX));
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
        format!("kscript-lang {}\n", env!("CARGO_PKG_VERSION"))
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
