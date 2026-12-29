//! The root manifest's `http` policy is authority. Widening it needs an
//! explicit `kscript lock`, like a new host grant.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn locked_refuses_a_changed_http_policy() {
    let root = std::env::temp_dir().join(format!("ks-http-policy-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir(&root).unwrap();
    let manifest = |origins: &[&str]| {
        let mut data = json!({"schemaVersion": 1});
        if !origins.is_empty() {
            data["http"] = json!({"redirectOrigins": origins});
        }
        fs::write(root.join("kscript.json"), data.to_string()).unwrap();
    };
    let invoke = |args: &[&str]| -> (bool, Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&root)
            .args(args)
            .env_remove("KSCRIPT_ENV")
            .output()
            .unwrap();
        let answer = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        (out.status.success(), answer)
    };
    fs::write(root.join("main.kscript"), "echo 1").unwrap();
    // The address of the site, for the project and for one environment.
    for wider in [
        json!({"http": {"origin": "https://shop.example"}}),
        json!({"http": {"origin": "https://other.example"}}),
        json!({"environments": {"staging": {"origin": "https://staging.example"}}}),
    ] {
        let mut data = wider;
        data["schemaVersion"] = json!(1);
        fs::write(root.join("kscript.json"), data.to_string()).unwrap();
        if root.join("kscript.lock").exists() {
            let (ok, answer) = invoke(&["run", "main.kscript", "--locked"]);
            assert!(!ok, "{answer}");
            assert_eq!(answer["diagnostics"][0]["code"], "KS_LOCK_DRIFT");
        }
        assert!(invoke(&["lock", "main.kscript"]).0);
        assert!(invoke(&["run", "main.kscript", "--locked"]).0);
    }
    manifest(&[]);
    assert!(invoke(&["lock", "main.kscript"]).0);

    manifest(&["https://git.example.org"]);
    let (ok, answer) = invoke(&["run", "main.kscript", "--locked"]);
    assert!(!ok, "{answer}");
    let diagnostic = &answer["diagnostics"][0];
    assert_eq!(diagnostic["code"], "KS_LOCK_DRIFT", "{answer}");
    assert_eq!(diagnostic["fix"], "manifest-changed");
    // A plain run takes it.
    assert!(invoke(&["run", "main.kscript"]).0);
    assert!(invoke(&["run", "main.kscript", "--locked"]).0);
    fs::remove_dir_all(&root).unwrap();
}
