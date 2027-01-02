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
    // Without the flags each one fails, and the others still run. A read finds
    // the files of the project alone, where there is no a.txt.
    let refused = p.run(&["test", "tests"]);
    assert_eq!(refused["result"]["failed"], 4, "{refused}");
    for case in refused["result"]["cases"].as_array().unwrap() {
        let read = case["name"].as_str().unwrap().starts_with("testRead");
        let code = if read { "KS_FILE_MISSING" } else { "KS_GRANT" };
        assert_eq!(case["diagnostic"]["code"], code, "{case}");
    }
    // The project's own files need no flag, and nothing outside them.
    p.write("own.txt", "mine");
    p.test(
        "tests/own.test.kscript",
        "fn testOwn() { assert(host.load(\"own.txt\") == \"mine\") }\n\
         fn testOutside() { assert(host.load(\"../own.txt\") == \"mine\") }\n\
         fn testChange() { assert(host.save(\"new.txt\", \"x\")) }",
    );
    let own = p.run(&["test", "tests/own.test.kscript"]);
    let codes: Vec<_> = own["result"]["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| case["diagnostic"]["code"].clone())
        .collect();
    assert_eq!(codes, [Value::Null, "KS_GRANT".into(), "KS_GRANT".into()]);
    fs::remove_file(p.0.join("tests/own.test.kscript")).unwrap();
    assert_eq!(refused["result"]["grants"], Value::Null);
    hidden_files_need_the_flag(&p);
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
        &["--listen-public", "0.0.0.0:0"][..],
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
        &["--exec", "relative/file"],
        &["--listen", "0.0.0.0:0"],
        &["--connect", "8.8.8.8:53"],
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

#[test]
fn fresh_data_needs_a_service() {
    let p = Project::new();
    p.test("a.test.kscript", "fn testOne() { assert(1 == 1) }");
    for flags in [
        &["--temp-data"][..],
        &["--read", "fixtures", "--temp-data"],
        &["--temp-data", "yes"],
        &["--temp-data", "--temp-data"],
    ] {
        let args: Vec<&str> = ["test"].iter().chain(flags).copied().collect();
        let refused = &p.run(&args)["diagnostics"][0];
        assert_eq!(refused["code"], "KS_USAGE", "{flags:?}");
    }
}

#[test]
fn the_folders_of_the_program_are_named_in_the_report_and_never_the_persons() {
    let p = Project::new();
    p.test("a.test.kscript", "fn testOne() { assert(1 == 1) }");
    let report = p.run(&["test", "--app-data"]);
    assert_eq!(report["result"]["grants"]["appData"], true);
    for flags in [
        &["--app-data", "fixtures"][..],
        &["--app-data", "--app-data"],
    ] {
        let args: Vec<&str> = ["test"].iter().chain(flags).copied().collect();
        let refused = &p.run(&args)["diagnostics"][0];
        assert_eq!(refused["code"], "KS_USAGE", "{flags:?}");
    }
}

// Writes down its configuration and what is in its folder, then answers every
// request with the one text `v`.
#[cfg(unix)]
#[test]
fn each_case_has_data_of_its_own_unless_the_project_shares_it_in_a_file() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let log = p.0.join("log");
    fs::create_dir(&log).unwrap();
    // The files are made as the real program makes them.
    let provider = r#"#!/bin/sh
[ "$KSCRIPT_STDIN" = frames ] || exit 1
cd "$(dirname "$0")" || exit 1
used=no
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null > /dev/null
    if [ $used = no ]; then
        used=yes
        cp kscript-services.json "LOG/$$.json"
        { ls -ld . kscript-services.json data-*; ls data-*; } > "LOG/$$.list"
        for dir in data-*; do echo x > "$dir/database.sqlite"; done
    fi
    printf '\011\000\000\000\000\000\000\000\001\000\000\000v'
done
"#;
    p.write(
        "service/run",
        &provider.replace("LOG", log.to_str().unwrap()),
    );
    p.write("service/kscript-services.json", "the data of an app");
    let program = p.0.join("service/run");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    p.write(
        "libs/host/index.kscript",
        "export fn ask(): bool => hostService([\"sql.query\", \"SELECT 1\", \"0\"]).ok\n",
    );
    let case = "import \"acme/host\" as host\nfn testOne() { assert(host.ask()) }\n\
        fn testTwo() { assert(host.ask()) }\n";
    p.write("a.test.kscript", case);
    p.write("tests/b.test.kscript", case);
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    let mut shared: Value = serde_json::from_str(&manifest).unwrap();
    shared["test"] = json!({"data":"file"});
    p.write("kscript.json", &shared.to_string());
    p.run(&["lock", "--tests"]);
    let args = [
        "test",
        "--service",
        program.to_str().unwrap(),
        "--temp-data",
    ];
    let given = p.run(&args);
    assert_eq!(given["result"]["passed"], 4, "{given}");
    assert_eq!(given["result"]["grants"]["tempData"], true);
    let read = |ending: &str| {
        let files = fs::read_dir(&log).unwrap().map(|file| file.unwrap().path());
        let files = files.filter(|path| path.extension().unwrap() == ending);
        let texts = files.map(|path| fs::read_to_string(path).unwrap());
        texts.collect::<Vec<_>>()
    };
    let configs: Vec<Value> = read("json")
        .iter()
        .map(|text| serde_json::from_str(text).unwrap())
        .collect();
    // One program for each file, with files that nobody else had.
    assert_eq!(configs.len(), 2);
    let mut paths = std::collections::BTreeSet::new();
    for config in &configs {
        assert_eq!(config["crypto"], true);
        assert_eq!(config.as_object().unwrap().len(), 5, "{config}");
        for path in [
            &config["database"],
            &config["identity"],
            &config["jobs"],
            &config["shared"]["path"],
        ] {
            let path = PathBuf::from(path.as_str().unwrap());
            assert!(!path.starts_with(&p.0), "{config}");
            // The whole folder is gone, with the copy of the program.
            assert!(!path.parent().unwrap().parent().unwrap().exists());
            assert!(paths.insert(path));
        }
    }
    for list in read("list") {
        let lines: Vec<&str> = list.lines().collect();
        // Only this person may look in, and nothing was there before.
        assert_eq!(lines.len(), 3, "{list}");
        let count = |mode| lines.iter().filter(|line| line.starts_with(mode)).count();
        assert_eq!(count("drwx------"), 2, "{list}");
        assert_eq!(count("-rw-------"), 1, "{list}");
    }
    let kept = fs::read_to_string(p.0.join("service/kscript-services.json"));
    assert_eq!(kept.unwrap(), "the data of an app");

    // By default each case has its own.
    p.write("kscript.json", &manifest);
    p.run(&["lock", "--tests"]);
    fs::remove_dir_all(&log).unwrap();
    fs::create_dir(&log).unwrap();
    let given = p.run(&args);
    assert_eq!(given["result"]["passed"], 4, "{given}");
    let databases: std::collections::BTreeSet<String> = read("json")
        .iter()
        .map(|text| serde_json::from_str::<Value>(text).unwrap()["database"].to_string())
        .collect();
    assert_eq!(databases.len(), 4);
}

#[cfg(unix)]
#[test]
fn a_later_case_that_finds_no_table_is_told_that_its_data_is_empty() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    p.write(
        "libs/host/index.kscript",
        "export fn count(): int => throw ModelError \"The table of the model is not in the database. Check that a migration made it\"\n\
         export fn other(): int => throw ModelError \"No such record\"\n",
    );
    p.test(
        "a.test.kscript",
        "fn testOne() { assert(host.count() == 0) }\n\
         fn testTwo() { assert(host.count() == 0) }\n\
         fn testThree() { assert(host.other() == 0) }",
    );
    p.write("service/run", "#!/bin/sh\ncat > /dev/null\n");
    let program = p.0.join("service/run");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let args = [
        "test",
        "--service",
        program.to_str().unwrap(),
        "--temp-data",
    ];
    let told = |result: &Value, case: usize| {
        let help = &result["result"]["cases"][case]["diagnostic"]["help"];
        help.as_str()
            .is_some_and(|help| help.starts_with("Each case starts with empty data."))
    };
    let given = p.run(&args);
    let found: Vec<bool> = (0..3).map(|case| told(&given, case)).collect();
    assert_eq!(found, [false, true, false], "{given}");
    // Shared data is not empty.
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    let mut shared: Value = serde_json::from_str(&manifest).unwrap();
    shared["test"] = json!({"data":"file"});
    p.write("kscript.json", &shared.to_string());
    p.run(&["lock", "--tests"]);
    let given = p.run(&args);
    assert!((0..3).all(|case| !told(&given, case)), "{given}");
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

// Ctrl-C ends a run in the middle of a test.
#[cfg(all(unix, feature = "ide"))]
#[test]
fn a_run_that_is_stopped_leaves_no_data() {
    use std::{
        os::unix::fs::PermissionsExt,
        process::Stdio,
        time::{Duration, Instant},
    };
    // Tells where its data is, and never answers.
    const PROVIDER: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
[ -n "$size" ] || exit 0
pwd > "OUT/new" && mv "OUT/new" "OUT/folder"
cat > /dev/null
"#;
    let p = Project::new();
    p.write(
        "libs/host/index.kscript",
        "export fn ask(): bool => hostService([\"sql.query\", \"SELECT 1\", \"0\"]).ok\n",
    );
    p.test("a.test.kscript", "fn testOne() { assert(host.ask()) }");
    let out = p.0.join("out");
    p.write(
        "service/run",
        &PROVIDER.replace("OUT", out.to_str().unwrap()),
    );
    let program = p.0.join("service/run");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    for signal in ["-INT", "-TERM"] {
        let _ = fs::remove_file(out.join("folder"));
        let mut run = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&p.0)
            .env_remove("KSCRIPT_ENV")
            .args(["test", "--service", program.to_str().unwrap()])
            .arg("--temp-data")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(30);
        while !out.join("folder").exists() {
            assert!(Instant::now() < until && run.try_wait().unwrap().is_none());
            std::thread::sleep(Duration::from_millis(5));
        }
        let folder = fs::read_to_string(out.join("folder")).unwrap();
        let folder = PathBuf::from(folder.trim());
        assert!(folder.join("kscript-services.json").exists());
        let id = run.id().to_string();
        Command::new("kill").args([signal, &id]).status().unwrap();
        assert!(!run.wait().unwrap().success(), "{signal}");
        assert!(!folder.exists(), "{signal}");
    }
}

// A file system that folds case finds the package under another spelling, and
// its tests are still not the project's.
#[test]
fn the_tests_of_a_package_get_no_rights_from_a_run_of_the_project() {
    let p = Project::new();
    p.test("a.test.kscript", "fn testOne() { assert(1 == 1) }");
    p.write(
        "libs/host/tests/b.test.kscript",
        "fn testTheirs() { assert(1 == 1) }\n",
    );
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    for path in ["libs/host", "Libs/Host"] {
        if !p.0.join(path).exists() {
            continue;
        }
        p.write("kscript.json", &manifest.replace("libs/host", path));
        p.run(&["lock", "--tests"]);
        let run = p.run(&["test", "--read", "fixtures"]);
        assert_eq!(run["result"]["passed"], 1, "{path} {run}");
        let cases = run["result"]["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 1, "{path} {run}");
        assert!(
            cases[0]["file"]
                .as_str()
                .unwrap()
                .ends_with("a.test.kscript")
        );
    }
}

/// A file or folder whose name starts with a dot is not one of the files that a
/// case reads without a flag, also not where a link leads to it.
fn hidden_files_need_the_flag(p: &Project) {
    for file in [".env", ".private/key.txt", "notes/.draft"] {
        p.write(file, "kept");
    }
    p.write("notes/open.txt", "mine");
    #[cfg(unix)]
    {
        fs::hard_link(p.0.join(".env"), p.0.join("notes/second.txt")).unwrap();
        std::os::unix::fs::symlink("../.env", p.0.join("notes/link.txt")).unwrap();
    }
    let mut source =
        String::from("fn testOpen() { assert(host.load(\"notes/open.txt\") == \"mine\") }\n");
    let mut names = vec![".env", ".private/key.txt", "notes/.draft"];
    if cfg!(unix) {
        names.extend(["notes/second.txt", "notes/link.txt"]);
    }
    for (at, name) in names.iter().enumerate() {
        source += &format!("fn testHidden{at}() {{ assert(host.load(\"{name}\") == \"kept\") }}\n");
    }
    p.test("tests/hidden.test.kscript", &source);
    let run = p.run(&["test", "tests/hidden.test.kscript"]);
    assert_eq!(run["result"]["passed"], 1, "{run}");
    for case in run["result"]["cases"].as_array().unwrap() {
        if case["name"] != "testOpen" {
            assert_eq!(case["diagnostic"]["code"], "KS_GRANT", "{case}");
        }
    }
    let given = p.run(&["test", "tests/hidden.test.kscript", "--read", "."]);
    assert_eq!(given["result"]["cases"][1]["passed"], true, "{given}");
    fs::remove_file(p.0.join("tests/hidden.test.kscript")).unwrap();
    for name in [".env", ".private", "notes"] {
        let path = p.0.join(name);
        fs::remove_dir_all(&path)
            .or_else(|_| fs::remove_file(&path))
            .unwrap();
    }
}
