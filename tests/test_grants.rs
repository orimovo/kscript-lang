//! The rights a person gives to a test run. Nothing a project holds gives one.
#![cfg(all(feature = "testing", feature = "host"))]
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

const LIBRARY: &str = "export fn load(name: string): string => hostRead(name)\n\
    export fn save(name: string, text: string): bool => hostWrite(name, text)\n\
    export fn append(name: string, text: string): bool { hostAppend(name, text)\n return true }\n\
    export fn token(): string? => hostEnv(\"TEST_TOKEN\")\n\
    export fn ask(): string? => hostAsk(\"Name? \")\n";

impl Project {
    /// acme/host may do what a run allows.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-test-grants-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        let rights = json!(["read", "write", "edit", "ask", "service", "env:TEST_TOKEN"]);
        p.write(
            "kscript.json",
            &json!({"schemaVersion":1,"dependencies":{
                "acme/host":{"path":"libs/host","host":rights}}})
            .to_string(),
        );
        p.write(
            "libs/host/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/host","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
        );
        p.write("libs/host/index.kscript", LIBRARY);
        p.write("fixtures/a.txt", "hello");
        fs::create_dir(p.0.join("out")).unwrap();
        p
    }

    fn write(&self, file: &str, source: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    /// Writes one test file, and the lock it needs.
    fn test(&self, name: &str, body: &str) {
        self.write(name, &format!("import \"acme/host\" as host\n{body}\n"));
        let locked = self.run(&["lock", "--tests"]);
        assert_eq!(locked["diagnostics"], Value::Null, "{locked}");
    }

    fn run(&self, args: &[&str]) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("TEST_TOKEN", "a secret value")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"))
    }

    fn code(&self, args: &[&str]) -> Value {
        self.run(args)["result"]["cases"][0]["diagnostic"]["code"].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn a_run_gives_every_case_its_folders_and_variables() {
    let p = Project::new();
    p.test(
        "tests/a.test.kscript",
        "fn testRead() { assert(host.load(\"a.txt\") == \"hello\") }\n\
         fn testReadAgain() { assert(host.load(\"a.txt\") == \"hello\") }\n\
         fn testWrite() { assert(host.save(\"b.txt\", \"new\")) }\n\
         fn testToken() { assert(host.token() == \"a secret value\") }",
    );
    // Without the flags each one is refused, and the others still run.
    let refused = p.run(&["test", "tests"]);
    assert_eq!(refused["result"]["failed"], 4, "{refused}");
    for case in refused["result"]["cases"].as_array().unwrap() {
        assert_eq!(case["diagnostic"]["code"], "KS_GRANT", "{case}");
    }
    assert_eq!(refused["result"]["grants"], Value::Null);
    let given = p.run(&[
        "test",
        "tests",
        "--read",
        "fixtures",
        "--write",
        "out",
        "--read-env",
        "TEST_TOKEN",
        "--locked",
        "--json",
    ]);
    assert_eq!(given["result"]["passed"], 4, "{given}");
    assert_eq!(
        given["result"]["grants"],
        json!({"read":"fixtures","write":"out","env":["TEST_TOKEN"]})
    );
    // The names of variables, never what they hold.
    assert!(!given.to_string().contains("a secret value"));
    assert_eq!(fs::read_to_string(p.0.join("out/b.txt")).unwrap(), "new");
}

#[test]
fn a_run_may_let_a_test_change_files() {
    let p = Project::new();
    p.test(
        "a.test.kscript",
        "fn testAppend() { assert(host.append(\"a.txt\", \"!\")) }",
    );
    assert_eq!(p.code(&["test", "--write", "fixtures"]), "KS_EDIT");
    let given = p.run(&["test", ".", "--filter", "testAppend", "--edit", "fixtures"]);
    assert_eq!(given["result"]["passed"], 1, "{given}");
    assert_eq!(given["result"]["grants"], json!({"edit":"fixtures"}));
    let text = fs::read_to_string(p.0.join("fixtures/a.txt")).unwrap();
    assert_eq!(text, "hello!");
}

#[test]
fn only_these_flags_and_only_after_the_path() {
    let p = Project::new();
    p.test("a.test.kscript", "fn testOne() { assert(1 == 1) }");
    let code = |args: &[&str]| p.run(args)["diagnostics"][0]["code"].clone();
    for flags in [
        &["--listen", "127.0.0.1:0"][..],
        &["--listen-public", "0.0.0.0:0"],
        &["--connect", "127.0.0.1:1"],
        &["--exec", "/bin/sh"],
        &["--public", "fixtures"],
        &["--workers", "2"],
        &["--deadline", "5"],
        &["--serve"],
        &["--read"],
        &["--read", ""],
        &["--read", "--write"],
        &["--read", "fixtures", "tests"],
        &["--read", "fixtures", "--filter", "testOne"],
        &["--locked", "--read", "fixtures"],
    ] {
        let args: Vec<&str> = ["test"].iter().chain(flags).copied().collect();
        assert_eq!(code(&args), "KS_USAGE", "{flags:?}");
    }
    // What a run refuses is refused here, before any test starts.
    for flags in [
        &["--read", "missing"][..],
        &["--read", "fixtures", "--read", "out"],
        &["--read-env", "lower"],
        &["--service", "relative"],
        &["--write", "out", "--edit", "fixtures"],
    ] {
        let args: Vec<&str> = ["test"].iter().chain(flags).copied().collect();
        assert_eq!(code(&args), "KS_GRANT", "{flags:?}");
    }
    assert_eq!(
        code(&["test", "--read", "fixtures", "--env", "prod"]),
        "KS_TEST_ENVIRONMENT"
    );
}

#[test]
fn nothing_in_a_project_gives_a_right() {
    let p = Project::new();
    p.write(".env", "TEST_TOKEN=x\nREAD=fixtures\n");
    p.test(
        "a.test.kscript",
        "fn testToken() { assert(host.token() == null) }",
    );
    assert_eq!(p.code(&["test"]), "KS_GRANT");
    let manifest = p.0.join("kscript.json");
    let mut data: Value = serde_json::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
    data["grants"] = json!({"read":"fixtures"});
    fs::write(&manifest, data.to_string()).unwrap();
    let refused = p.run(&["test"]);
    assert_eq!(refused["result"]["passed"], Value::Null, "{refused}");
}

#[test]
fn an_example_never_gets_the_rights_of_the_run() {
    let p = Project::new();
    p.write(
        "a.kscript",
        "@example {\n    import \"acme/host\" as host\n    assert(host.load(\"a.txt\") == \"hello\")\n}\nexport fn one(): int => 1\n",
    );
    p.run(&["lock", "--tests"]);
    assert_eq!(p.code(&["test", "--read", "fixtures"]), "KS_GRANT");
}

#[test]
fn nobody_is_there_to_ask() {
    let p = Project::new();
    p.test(
        "a.test.kscript",
        "fn testAsk() { assert(host.ask() == null) }",
    );
    for args in [&["test"][..], &["test", "--read", "fixtures"]] {
        assert_eq!(p.code(args), "KS_ASK", "{args:?}");
    }
}

// Answers every request with the one text `v`.
#[cfg(unix)]
#[test]
fn a_run_may_name_a_service() {
    use std::os::unix::fs::PermissionsExt;
    const PROVIDER: &str = r#"#!/bin/sh
echo start >> "$(dirname "$0")/starts"
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null > /dev/null
    printf '\011\000\000\000\000\000\000\000\001\000\000\000v'
done
"#;
    let p = Project::new();
    p.write(
        "libs/host/index.kscript",
        "export fn ask(): bool => hostService([\"sql.query\", \"SELECT 1\", \"0\"]).ok\n",
    );
    p.test(
        "a.test.kscript",
        "fn testOne() { assert(host.ask()) }\nfn testTwo() { assert(host.ask()) }",
    );
    p.write("service/run", PROVIDER);
    let program = p.0.join("service/run");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let program = program.to_str().unwrap();
    assert_eq!(p.code(&["test"]), "KS_GRANT");
    let given = p.run(&["test", "--service", program]);
    assert_eq!(given["result"]["passed"], 2, "{given}");
    assert_eq!(given["result"]["grants"], json!({"service":program}));
    // The cases of a file share one, as the requests of a program do.
    let starts = fs::read_to_string(p.0.join("service/starts")).unwrap();
    assert_eq!(starts.lines().count(), 1);
}
