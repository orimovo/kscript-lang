//! `allowPlainHttp` of the application: the lock records it, `--locked` refuses
//! a change of it, and no package can set it.
#![cfg(feature = "host")]
use std::{fs, path::Path, process::Command};

fn kscript(root: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(root)
        .env_remove("KSCRIPT_ENV")
        .env("KSCRIPT_HOME", root.join("home"))
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_lock_holds_what_may_be_asked_over_plain_http() {
    let root = std::env::temp_dir().join(format!("ks-plain-http-{}", std::process::id()));
    fs::create_dir_all(root.join("dep")).unwrap();
    let put = |file: &str, text: &str| fs::write(root.join(file), text).unwrap();
    let manifest = |listed: &str| format!("{{\"schemaVersion\":1,\"allowPlainHttp\":{listed}}}");
    put("main.kscript", "echo \"ran\"\n");

    for wrong in [
        r#""files""#,
        r#"["*"]"#,
        r#"["http://a/path"]"#,
        r#"["https://a"]"#,
        r#"["http://user@a"]"#,
    ] {
        put("kscript.json", &manifest(wrong));
        let refused = kscript(&root, &["lock", "main.kscript"]);
        assert!(refused.contains("KS_MANIFEST"), "{wrong}: {refused}");
    }

    put("kscript.json", &manifest(r#"["files"]"#));
    let locked = kscript(&root, &["lock", "main.kscript"]);
    assert!(!locked.contains("diagnostics"), "{locked}");
    assert!(kscript(&root, &["run", "main.kscript", "--locked"]).contains("ran"));
    for changed in [r#"["files","http://search:7700"]"#, r#"["other"]"#] {
        put("kscript.json", &manifest(changed));
        let refused = kscript(&root, &["run", "main.kscript", "--locked"]);
        assert!(refused.contains("KS_LOCK_DRIFT"), "{changed}: {refused}");
    }

    put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"a/dep":{"path":"dep"}}}"#,
    );
    put(
        "dep/kscript.json",
        r#"{"schemaVersion":1,"name":"a/dep","version":"1.0.0","exports":{".":"index.kscript"},"allowPlainHttp":["files"]}"#,
    );
    put("dep/index.kscript", "export fn f(): int => 1\n");
    put("main.kscript", "import \"a/dep\" as dep\necho dep.f()\n");
    let refused = kscript(&root, &["lock", "main.kscript"]);
    assert!(refused.contains("KS_MANIFEST"), "{refused}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn locked_refuses_a_wider_list_to_every_program() {
    let root = std::env::temp_dir().join(format!("ks-plain-second-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let put = |file: &str, text: &str| fs::write(root.join(file), text).unwrap();
    let manifest = |listed: &str| format!("{{\"schemaVersion\":1,\"allowPlainHttp\":{listed}}}");
    put("main.kscript", "echo \"ran\"\n");
    put("second.kscript", "echo \"ran\"\n");
    put("kscript.json", &manifest(r#"["files"]"#));
    for program in ["main.kscript", "second.kscript"] {
        let locked = kscript(&root, &["lock", program]);
        assert!(!locked.contains("diagnostics"), "{locked}");
    }
    put("kscript.json", &manifest(r#"["files","other"]"#));
    for args in [
        &["run", "second.kscript", "--locked"][..],
        &["build", "second.kscript", "--locked", "--out", "built"],
    ] {
        let refused = kscript(&root, args);
        assert!(refused.contains("KS_LOCK_DRIFT"), "{args:?}: {refused}");
    }
    fs::remove_dir_all(root).unwrap();
}
