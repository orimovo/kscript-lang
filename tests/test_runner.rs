#![cfg(feature = "testing")]
use serde_json::{Value, json};
use std::{fs, process::Command};
#[test]
fn discovers_sorted_suites_isolates_cases_and_rejects_empty_discovery() {
    let root = std::env::temp_dir().join(format!("ks-runner-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let test = |args: &[&str], status: i32| {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&root)
            .env_remove("KSCRIPT_ENV")
            .arg("test")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    fs::write(root.join("ignore.kscript"), "assert(false)").unwrap();
    assert_eq!(test(&[], 3)["diagnostics"][0]["code"], "KS_TEST_EMPTY");
    fs::write(
        root.join("a.test.kscript"),
        "fn testFirst() { assert(false) }\nfn testNext() { echo 'alive' }",
    )
    .unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/b.test.kscript"), "assert(true)").unwrap();
    fs::write(root.join("c.test.kscript"), "let missing =").unwrap();
    let report = &test(&[], 1)["result"];
    assert_eq!(report["passed"], 2);
    assert_eq!(report["failed"], 2);
    assert_eq!(report["cases"][0]["name"], "testFirst");
    assert_eq!(report["cases"][1]["output"], json!("alive\n"));
    assert_eq!(test(&["nested/b.test.kscript"], 0)["result"]["passed"], 1);
    assert_eq!(
        test(&["--env", "prod"], 3)["diagnostics"][0]["code"],
        "KS_TEST_ENVIRONMENT"
    );
    fs::remove_dir_all(root).unwrap();
}
