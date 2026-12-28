//! `tests.json`: rights that a project asks for and a person gives with
//! `--permit`.
#![cfg(all(feature = "testing", feature = "host"))]
use crate::support;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const READS: &str =
    "import \"kscript/io\" as io\nfn testReads() { assert(io.readText(\"a.txt\") == \"yes\") }\n";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(test: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-test-permit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.write(
            "app/kscript.json",
            &json!({"schemaVersion":1,"name":"acme/app","kind":"application","version":"0.1.0",
                "dependencies":{"kscript/io":{"path":"libs/io"},
                    "kscript/process":{"path":"libs/process"}}})
            .to_string(),
        );
        support::adapter("io", &p.0.join("app/libs/io"));
        support::adapter("process", &p.0.join("app/libs/process"));
        p.write("app/fixtures/a.txt", "yes");
        p.write("app/a.test.kscript", test);
        fs::create_dir(p.0.join("app/out")).unwrap();
        fs::create_dir(p.0.join("outside")).unwrap();
        p
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn kscript(&self, args: &[&str]) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(self.0.join("app"))
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)))
    }

    /// Writes the file of rights and records it.
    fn permit(&self, file: Value) {
        self.write("app/tests.json", &file.to_string());
        let locked = self.kscript(&["lock", "--tests"]);
        assert!(locked["diagnostics"].is_null(), "{locked}");
    }

    /// The code of each failed case, or of the run.
    fn failures(&self, rights: &[&str]) -> Vec<String> {
        let mut args = vec!["test", "a.test.kscript"];
        args.extend(rights);
        let report = self.kscript(&args);
        if let Some(code) = report["diagnostics"][0]["code"].as_str() {
            return vec![code.to_owned()];
        }
        let cases = report["result"]["cases"].as_array().unwrap();
        cases
            .iter()
            .filter(|case| case["passed"] == false)
            .map(|case| case["diagnostic"]["code"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[test]
fn the_file_gives_nothing_without_the_flag() {
    let p = Project::new(READS);
    p.permit(json!({"permit":{"read":"fixtures"}}));
    assert_eq!(p.failures(&[]), ["KS_GRANT"]);
    assert!(p.failures(&["--permit"]).is_empty());
    let report = p.kscript(&["test", "a.test.kscript", "--permit"]);
    assert_eq!(report["result"]["grants"]["permit"], "tests.json");
    assert!(
        report["result"]["grants"]["read"]
            .as_str()
            .unwrap()
            .ends_with("fixtures")
    );
}

#[test]
fn a_file_that_the_lock_does_not_record_is_not_taken() {
    let p = Project::new(READS);
    let file = json!({"permit":{"read":"fixtures"}});
    p.write("app/tests.json", &file.to_string());
    assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"]);
    p.permit(file);
    assert!(p.failures(&["--permit"]).is_empty());
    // More rights need the lock again, and no other command records them.
    p.write(
        "app/tests.json",
        &json!({"permit":{"read":"."}}).to_string(),
    );
    assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"]);
    p.write("app/main.kscript", "echo 1\n");
    for words in [
        &["lock", "main.kscript"][..],
        &["lock", "main.kscript", "--env", "dev"],
    ] {
        p.kscript(words);
        assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"], "{words:?}");
    }
    p.kscript(&["test", "a.test.kscript"]);
    assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"]);
}

#[test]
fn an_environment_lays_its_keys_over_the_top_ones() {
    let p = Project::new(READS);
    p.permit(json!({"permit":{"read":"fixtures"},
        "environments":{"ci":{"permit":{"read":[]}},"dev":{"permit":{"read":"out"}}}}));
    assert!(p.failures(&["--permit"]).is_empty());
    assert_eq!(p.failures(&["--env", "ci", "--permit"]), ["KS_GRANT"]);
    assert_eq!(
        p.failures(&["--env", "dev", "--permit"]),
        ["KS_FILE_MISSING"]
    );
    // What the person names stands.
    let fixtures = p.0.join("app/fixtures");
    assert!(
        p.failures(&[
            "--env",
            "dev",
            "--permit",
            "--read",
            fixtures.to_str().unwrap()
        ])
        .is_empty()
    );
}

#[test]
fn what_could_be_turned_against_the_person_is_refused() {
    let p = Project::new("fn testNothing() {}\n");
    p.write("app/nested/kscript.json", "{}");
    // Both files must pass platform validation so the location decides the grant.
    let tool = format!("tool{}", std::env::consts::EXE_SUFFIX);
    let inside = p.0.join("app/out").join(&tool);
    let outside = p.0.join("outside").join(&tool);
    for path in [&inside, &outside] {
        fs::write(path, "x").unwrap();
        #[cfg(unix)]
        fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    let here = p.0.join("app/a.test.kscript");
    for permit in [
        json!({"read":"../outside"}),
        json!({"read":p.0.join("outside")}),
        json!({"write":"."}),
        json!({"edit":"nested"}),
        json!({"write":"missing"}),
        json!({"exec":[format!("t={}", inside.display())]}),
        json!({"exec":[format!("t={}", here.display())]}),
        json!({"exec":["t=relative/tool"]}),
        json!({"service":inside}),
        json!({"public":"."}),
        json!({"listenPublic":"0.0.0.0:80"}),
        json!({"read":["fixtures"]}),
        json!({"env":["--exec"]}),
        json!({"appData":"yes"}),
    ] {
        p.permit(json!({"permit":permit.clone()}));
        assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"], "{permit}");
    }
    // A program inside a folder that the person lets the run write.
    p.permit(json!({"permit":{"exec":[format!("t={}", outside.display())]}}));
    assert!(p.failures(&["--permit"]).is_empty());
    let folder = p.0.join("outside");
    assert_eq!(
        p.failures(&["--permit", "--write", folder.to_str().unwrap()]),
        ["KS_TEST_PERMIT"]
    );
    // So it is for a folder that has a name.
    let named = format!("tools={}", folder.display());
    for flag in ["--write", "--edit"] {
        assert_eq!(
            p.failures(&["--permit", flag, &named]),
            ["KS_TEST_PERMIT"],
            "{flag}"
        );
    }
    // The same checks as the flags.
    p.permit(json!({"permit":{"listen":"0.0.0.0:80"}}));
    assert_eq!(p.failures(&["--permit"]), ["KS_GRANT"]);
    for broken in ["[]", "{\"rights\":{}}", "not json"] {
        p.write("app/tests.json", broken);
        p.kscript(&["lock", "--tests"]);
        assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"], "{broken}");
    }
}

#[test]
fn a_process_of_parallel_gets_the_same_rights() {
    let p = Project::new(READS);
    p.write("app/b.test.kscript", READS);
    p.permit(json!({"permit":{"read":"fixtures"}}));
    let report = p.kscript(&[
        "test",
        "a.test.kscript",
        "b.test.kscript",
        "--parallel",
        "--permit",
    ]);
    assert_eq!(report["result"]["passed"], 2, "{report}");
}

#[test]
fn the_flag_needs_the_file_and_one_project() {
    let p = Project::new("fn testNothing() {}\n");
    assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"]);
    p.permit(json!({"permit":{}}));
    p.write("outside/b.test.kscript", "fn testNothing() {}\n");
    let other = p.0.join("outside");
    let report = p.kscript(&[
        "test",
        "a.test.kscript",
        other.to_str().unwrap(),
        "--permit",
    ]);
    assert_eq!(
        report["diagnostics"][0]["code"], "KS_TEST_PERMIT",
        "{report}"
    );
}

#[test]
fn a_program_is_read_as_the_flag_reads_it() {
    let p = Project::new("fn testNothing() {}\n");
    // A folder and a file whose names hold the sign that ends a name.
    p.write("app/x=y/tool", "x");
    p.write("outside/a=b/tool", "x");
    let inside = p.0.join("app/x=y/tool");
    #[cfg(unix)]
    for tool in [&inside, &p.0.join("outside/a=b/tool")] {
        fs::set_permissions(tool, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    for value in [
        inside.display().to_string(),
        format!("t={}", inside.display()),
    ] {
        p.permit(json!({"permit":{"exec":[value.clone()]}}));
        assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"], "{value}");
    }
    p.permit(json!({"permit":{"service":inside}}));
    assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"]);
    #[cfg(unix)]
    {
        let outside = p.0.join("outside/a=b/tool");
        p.permit(json!({"permit":{"exec":[outside.display().to_string()]}}));
        assert!(p.failures(&["--permit"]).is_empty());
    }
}

#[test]
fn no_folder_of_a_tool_is_written() {
    let p = Project::new("fn testNothing() {}\n");
    p.write("app/.git/config", "");
    p.write("app/.tools/out/a", "");
    p.write("app/vendor/lib/.git/config", "");
    for permit in [
        json!({"edit":".git"}),
        json!({"write":".tools/out"}),
        json!({"edit":"vendor"}),
    ] {
        p.permit(json!({"permit":permit.clone()}));
        assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"], "{permit}");
    }
}

#[test]
fn a_repeated_key_is_refused() {
    let p = Project::new("fn testNothing() {}\n");
    p.write(
        "app/tests.json",
        r#"{"permit":{"read":"fixtures","read":"out"}}"#,
    );
    p.kscript(&["lock", "--tests"]);
    assert_eq!(p.failures(&["--permit"]), ["KS_TEST_PERMIT"]);
}

#[test]
fn the_rights_are_said_before_the_tests_run() {
    let p = Project::new("fn testSays() { echo \"ran\" }\n");
    p.permit(json!({"permit":{"read":"fixtures","env":["A\u{1b}[2J"],"appData":true}}));
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(p.0.join("app"))
        .env_remove("KSCRIPT_ENV")
        .args(["test", "a.test.kscript", "--permit", "--json"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        said.starts_with("tests.json gives this run:\n  --read "),
        "{said}"
    );
    assert!(said.contains("\n  --read-env A\\u{1b}[2J\n"), "{said}");
    assert!(said.contains("\n  --app-data"), "{said}");
    assert!(!said.contains('\u{1b}'));
}
