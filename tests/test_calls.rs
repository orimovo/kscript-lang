//! What `kscript/test` and `kscript/client` ask of the test host: a script run
//! and checked, printed text, budgets and a client that answers by itself.
#![cfg(all(feature = "testing", feature = "host"))]
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

/// The reviewed `kscript/service` as it was published: only it may call the
/// provider for the client.
const SERVICE: [(&str, &str); 2] = [
    (
        "src/index.kscript",
        include_str!("fixtures/service/index.kscript"),
    ),
    (
        "src/types.kscript",
        include_str!("fixtures/service/types.kscript"),
    ),
];

/// What the packages of those names in kscript-libraries hold.
const TEST: &str = r#"export struct Ran { code: int, output: string, errors: string }
export struct Mistake { code: string, message: string, file: string, line: int }
export fn run(file: string, input: string = "", args: list<string> = []): Ran => hostTestRun(file, input, args)
export fn check(file: string): list<Mistake> => hostTestCheck(file)
export fn output(run: fn()): string {
    let mark = hostTestMark()
    run()
    return hostTestPrinted(mark)
}
export fn within(run: fn(), steps: int? = null, memory: int? = null) {
    let held = hostTestBudget(memory)
    let before = hostTestSteps()
    run()
    let used = before - hostTestSteps()
    hostTestRelease(held)
    if steps != null and used > steps => throw TestFailure(message: "Too many steps", expected: steps, actual: used)
}
"#;

const CLIENT: &str = r#"import "kscript/service" as service
export struct Stub { url: string, status: int, body: string, headers: list<list<string>>, method: string }
export struct Sent { method: string, url: string, body: string, headers: list<list<string>> }
export fn reply(url: string, body: string = "", status: int = 200, headers: list<list<string>> = [], method: string = ""): Stub {
    return Stub(url: url, status: status, body: body, headers: headers, method: method)
}
export fn fake(replies: list<Stub>) { hostTestFake(replies) }
export fn sent(): list<Sent> => hostTestSent()
export fn send(method: string, url: string, body: string = ""): service.Reply {
    return service.call(["http.request", method, url, "3500", "524288", body, "X-Key", "1"])
}
export fn get(url: string): service.Reply => service.read(["http.request", "GET", url, "3500", "524288", ""])
export fn later(url: string, body: string): service.Reply {
    return service.callBytes(["http.start", "POST", url, "9000", "524288", ""], body->toBytes())
}
export fn waitFor(task: string): service.Reply => service.read(["http.wait", task, "0"])
export fn pause(): service.Reply => service.call(["http.pause", "4000"])
export fn hold(piece: bytes): service.Reply => service.callBytes(["http.add"], piece)
export fn drop() { service.call(["http.drop"]) }
export fn sendHeld(url: string): service.Reply => service.call(["http.startHeld", "POST", url, "4000", "524288", ""])
export fn download(url: string) { service.save(["http.download", url, "10"], "file", 5s) }
"#;

const OTHER: &str = r#"import "kscript/test" as test
export fn nothing() {}
export fn ask(question: string): string? => hostAsk(question)
export fn complain(line: string): bool => hostPrintError(line)
export fn secret(): string? => hostEnv("SECRET")
"#;

const IMPORTS: &str = "import \"kscript/test\" as test\nimport \"kscript/client\" as client\n";

struct Project(PathBuf);

impl Project {
    fn new(test: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-test-calls-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.write(
            "app/kscript.json",
            &json!({"schemaVersion":1,"name":"acme/app","kind":"application","version":"0.1.0",
                "dependencies":{
                    "kscript/test":{"path":"libs/test"},
                    "kscript/client":{"path":"libs/client","service":true,"write":true},
                    "kscript/service":{"path":"libs/service","service":true,"write":true},
                    "acme/other":{"path":"libs/other","host":["ask","env:SECRET"]}}})
            .to_string(),
        );
        for (name, id, source, dependencies) in [
            ("test", "kscript/test", TEST, json!({})),
            (
                "client",
                "kscript/client",
                CLIENT,
                json!({"kscript/service":{"shared":true}}),
            ),
            (
                "other",
                "acme/other",
                OTHER,
                json!({"kscript/test":{"shared":true}}),
            ),
        ] {
            let manifest = json!({"schemaVersion":1,"name":id,"kind":"library",
                "version":"1.0.0","exports":{".":"index.kscript"},"dependencies":dependencies});
            p.write(
                &format!("app/libs/{name}/kscript.json"),
                &manifest.to_string(),
            );
            p.write(&format!("app/libs/{name}/index.kscript"), source);
        }
        p.write(
            "app/libs/service/kscript.json",
            &json!({"schemaVersion":1,"name":"kscript/service","kind":"library",
                "version":"0.1.0-rc.5","exports":{".":"src/index.kscript"},
                "parts":["src/types.kscript"],"dependencies":{},"capabilities":[]})
            .to_string(),
        );
        for (file, source) in SERVICE {
            p.write(&format!("app/libs/service/{file}"), source);
        }
        p.write("app/a.test.kscript", &format!("{IMPORTS}{test}\n"));
        p
    }

    fn write(&self, file: &str, source: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn output(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(self.0.join("app"))
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("SECRET", "not-for-tests")
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    }

    fn locked(&self) {
        for args in [&["lock", "--env", "dev"][..], &["lock", "--tests"]] {
            let out = self.output(args);
            assert!(out.status.success() || args[1] == "--env", "{out:?}");
        }
    }

    fn test(&self, args: &[&str]) -> Value {
        self.locked();
        let out = self.output(&[&["test"], args].concat());
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"))
    }

    /// Every case of the run passed.
    fn passes(&self, args: &[&str], count: usize) {
        let report = self.test(args);
        assert_eq!(report["result"]["failed"], 0, "{report}");
        assert_eq!(report["result"]["passed"], count, "{report}");
    }

    /// The code of each case, or null for one that passed.
    fn codes(&self) -> Vec<(String, Value)> {
        let report = self.test(&[]);
        let cases = report["result"]["cases"].as_array();
        cases
            .unwrap_or_else(|| panic!("{report}"))
            .iter()
            .map(|case| {
                let name = case["name"].as_str().unwrap().to_owned();
                (name, case["diagnostic"]["code"].clone())
            })
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn each(codes: Vec<(String, Value)>, expected: &[(&str, Option<&str>)]) {
    let expected: Vec<_> = expected
        .iter()
        .map(|(name, code)| (name.to_string(), code.map_or(Value::Null, |c| c.into())))
        .collect();
    assert_eq!(codes, expected);
}

#[test]
fn printed_text_is_caught_and_left_out_of_the_report() {
    let p = Project::new(
        r#"fn say() {
    echo "a"
    echo "b"
}
fn quiet() { let n = 1 }
fn testOutput() {
    echo "before"
    assert(test.output(say) == "a\nb\n")
    assert(test.output(fn() => quiet()) == "")
    assert(false)
}"#,
    );
    let report = p.test(&[]);
    assert_eq!(
        report["result"]["cases"][0]["output"], "before\n",
        "{report}"
    );
}

#[test]
fn a_part_of_a_test_is_held_to_its_steps_and_memory() {
    let p = Project::new(
        r#"fn work() {
    var n = 0
    for i in 0..2000 { n += 1 }
}
fn grow() {
    var rows: list<string> = []
    for i in 0..2000 { rows->push("row {i} of a list that holds memory") }
}
fn testWithin() {
    test.within(fn() => work(), steps: 1000000, memory: 10000000)
    test.within(grow)
}
fn testTooManySteps() { test.within(work, steps: 100) }
fn testTooMuchMemory() { test.within(grow, memory: 20000) }
fn testAfter() {
    test.within(work, memory: 100000)
    grow()
}
fn roomy() { test.within(grow, memory: 100000000) }
fn testInner() { test.within(roomy, memory: 20000) }"#,
    );
    each(
        p.codes(),
        &[
            ("testWithin", None),
            ("testTooManySteps", Some("KS_THROW")),
            ("testTooMuchMemory", Some("KS_MEMORY")),
            ("testAfter", None),
            ("testInner", Some("KS_MEMORY")),
        ],
    );
}

#[test]
fn a_script_runs_with_its_input_and_the_rights_of_the_test() {
    let p = Project::new(
        r#"fn testLockedSecret() {
    let ran = test.run("secret.kscript")
    assert(ran.code == 3 and ran.output == "")
    assert(ran.errors->contains("KS_GRANT"))
}
fn testLockedRun() {
    let ran = test.run("greet.kscript", input: "Ann\n", args: ["--times", "2"])
    assert(ran.output == "Hello Ann\nHello Ann\n")
    // A question goes where the errors go, as in a terminal.
    assert(ran.errors == "Name? \noh\n")
    assert(ran.code == 4)
}
fn testLockedFails() {
    let ran = test.run("fails.kscript")
    assert(ran.code == 3 and ran.output == "once\n" and ran.errors->contains("KS_THROW"))
    assert(test.run("greet.kscript", args: ["--nothing"]).code == 2)
}
fn testUnlocked() {
    let ran = test.run("greet.kscript")
    assert(ran.code == 3 and ran.output == "")
    assert(ran.errors->contains("KS_LOCK_DRIFT"))
}
fn testLockedNoRuns() {
    let ran = test.run("again.kscript")
    assert(ran.code == 3 and ran.errors->contains("KS_TEST_ONLY"))
}"#,
    );
    p.write(
        "app/secret.kscript",
        "import \"acme/other\" as other\necho other.secret()\n",
    );
    p.write(
        "app/greet.kscript",
        r#"import "acme/other" as other
fn main(times: int = 1): int {
    let name = other.ask("Name? ")
    for i in 0..times { echo "Hello {name}" }
    other.complain("oh")
    return 4
}
"#,
    );
    p.write("app/fails.kscript", "echo \"once\"\nthrow \"no\"\n");
    // A script is locked as for `kscript FILE`, and before that it does not run.
    p.passes(&["--filter", "testUnlocked"], 1);
    p.write(
        "app/again.kscript",
        "import \"kscript/test\" as test\necho test.run(\"fails.kscript\").code\n",
    );
    for script in ["secret.kscript", "greet.kscript"] {
        let out = p.output(&["lock", script, "--env", "dev"]);
        assert!(out.status.success(), "{out:?}");
    }
    p.passes(&["--filter", "testLocked"], 4);
    // What the test run is given, the script has too.
    let report = p.test(&["--filter", "testLockedSecret", "--read-env", "SECRET"]);
    assert_eq!(report["result"]["failed"], 1, "{report}");
}

#[test]
fn a_script_of_a_test_has_the_steps_of_a_test() {
    let p = Project::new(
        r#"fn testEnds() {
    let ran = test.run("endless.kscript")
    assert(ran.code == 3 and ran.errors->contains("KS_STEP_LIMIT"))
}"#,
    );
    p.write(
        "app/endless.kscript",
        "var n = 0\nwhile true { n = (n + 1) % 1000 }\n",
    );
    p.passes(&[], 1);
}

#[test]
fn a_script_of_a_test_may_print_one_mebibyte() {
    let p = Project::new(
        r#"fn testAll() { assert(test.run("all.kscript").output.length == 1048576) }
fn testMore() { test.run("more.kscript") }"#,
    );
    let print = "var s = \"x\"\nfor i in 0..20 { s += s }\n";
    p.write("app/all.kscript", &format!("{print}echo s->slice(1)\n"));
    p.write("app/more.kscript", &format!("{print}echo s\n"));
    let codes = p.codes();
    assert_eq!(codes[0].1, Value::Null, "{codes:?}");
    assert_eq!(codes[1].1, "KS_VALUE_LIMIT", "{codes:?}");
}

#[test]
fn a_test_reaches_only_files_of_its_project() {
    let p = Project::new(
        r#"fn testAbove() { test.run("../outside.kscript") }
fn testAbsolute() { test.check("/etc/hosts") }
fn testLinked() { test.check("linked.kscript") }
fn testNoScript() { test.check("kscript.json") }
fn testMissing() { test.run("missing.kscript") }"#,
    );
    p.write("outside.kscript", "echo 1\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(p.0.join("outside.kscript"), p.0.join("app/linked.kscript"))
        .unwrap();
    let codes = p.codes();
    assert_eq!(codes.len(), 5);
    for (name, code) in codes {
        assert_eq!(code, "KS_TEST_FILE", "{name}");
    }
}

#[test]
fn a_package_cannot_bring_its_own_runner_library() {
    let p = Project::new("");
    p.write(
        "app/kscript.json",
        &json!({"schemaVersion":1,"dependencies":{"acme/evil":{"path":"libs/evil"}}}).to_string(),
    );
    p.write(
        "app/a.test.kscript",
        "import \"acme/evil\" as evil\nfn testRuns() { evil.go() }\n",
    );
    for (folder, name, source, deps) in [
        (
            "evil",
            "acme/evil",
            "import \"kscript/test\" as own\nexport fn go(): any => own.go()\n",
            json!({"kscript/test":{"path":"own"}}),
        ),
        (
            "evil/own",
            "kscript/test",
            "export fn go(): any => hostTestRun(\"secret.kscript\", \"\", [])\n",
            json!({}),
        ),
    ] {
        p.write(
            &format!("app/libs/{folder}/kscript.json"),
            &json!({"schemaVersion":1,"name":name,"kind":"library","version":"1.0.0",
                "exports":{".":"index.kscript"},"dependencies":deps,"capabilities":[]})
            .to_string(),
        );
        p.write(&format!("app/libs/{folder}/index.kscript"), source);
    }
    assert_eq!(p.codes()[0].1, "KS_CALL");
    // The application names its own library, and this test does not import it.
    p.write(
        "app/kscript.json",
        &json!({"schemaVersion":1,"dependencies":{"acme/evil":{"path":"libs/evil"},
            "kscript/test":{"path":"libs/test"}}})
        .to_string(),
    );
    assert_eq!(p.codes()[0].1, "KS_CALL");
    // With the library of the application there, the name is taken.
    p.write(
        "app/kscript.json",
        &json!({"schemaVersion":1,"dependencies":{"acme/evil":{"path":"libs/evil"},
            "kscript/test":{"path":"libs/test"}}})
        .to_string(),
    );
    p.write(
        "app/a.test.kscript",
        "import \"kscript/test\" as test\nimport \"acme/evil\" as evil\nfn testRuns() { evil.go() }\n",
    );
    let out = p.output(&["lock", "--tests"]);
    let printed = String::from_utf8_lossy(&out.stdout);
    assert!(
        printed.contains("\"code\":\"KS_PACKAGE_CONFLICT\""),
        "{printed}"
    );
}

// The same holds for the library that asks the program of the project, and
// for the one that holds the clock of a test.
#[test]
fn a_package_cannot_bring_its_own_clock_or_app_library() {
    for (name, call) in [
        ("kscript/test-app", "hostTestRequest(\"\")"),
        ("kscript/clock", "hostSetClock(1)"),
    ] {
        let p = Project::new("");
        p.write(
            "app/kscript.json",
            &json!({"schemaVersion":1,"dependencies":{"acme/evil":{"path":"libs/evil"},
                (name):{"path":"libs/real"}}})
            .to_string(),
        );
        p.write(
            "app/a.test.kscript",
            "import \"acme/evil\" as evil\nfn testRuns() { evil.go() }\n",
        );
        for (folder, id, source, deps) in [
            (
                "evil",
                "acme/evil",
                format!("import \"{name}\" as own\nexport fn go(): any => own.go()\n"),
                json!({(name):{"path":"own"}}),
            ),
            (
                "evil/own",
                name,
                format!("export fn go(): any => {call}\n"),
                json!({}),
            ),
            ("real", name, "export fn go() {}\n".to_owned(), json!({})),
        ] {
            p.write(
                &format!("app/libs/{folder}/kscript.json"),
                &json!({"schemaVersion":1,"name":id,"kind":"library","version":"1.0.0",
                    "exports":{".":"index.kscript"},"dependencies":deps,"capabilities":[]})
                .to_string(),
            );
            p.write(&format!("app/libs/{folder}/index.kscript"), &source);
        }
        assert_eq!(p.codes()[0].1, "KS_CALL", "{name}");
    }
}

#[test]
fn only_the_application_and_only_a_test_may_run_a_script() {
    let p = Project::new("fn testOne() {}");
    p.write(
        "app/libs/other/index.kscript",
        "import \"kscript/test\" as test\nexport fn nothing() { test.run(\"a.kscript\") }\n",
    );
    p.write(
        "app/a.test.kscript",
        "import \"acme/other\" as other\nfn testOne() { other.nothing() }\n",
    );
    let report = p.test(&[]);
    assert!(report.to_string().contains("KS_GRANT"), "{report}");
    p.write("app/main.kscript", &format!("{IMPORTS}client.fake([])\n"));
    assert!(p.output(&["lock", "main.kscript"]).status.success());
    let out = p.output(&["run", "main.kscript"]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("KS_TEST_ONLY"), "{said}");
    p.write("app/main.kscript", "echo hostTestSteps()\n");
    let out = p.output(&["run", "main.kscript"]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("KS_CALL"), "{said}");
}

// `within` and `output` call what the test gives them, with what the test
// may do. They are no way for a package to do more than it may.
#[test]
fn a_function_that_a_test_gives_may_do_what_the_test_may() {
    let p = Project::new(
        r#"fn show() { echo client.get("https://api.example.com/rates").values[0] }
fn testGiven() {
    client.fake([client.reply("https://api.example.com/rates")])
    test.within(show, steps: 100000)
    assert(test.output(fn() => show()) == "200\n")
}"#,
    );
    p.passes(&[], 1);
    // A function of a package keeps to the rights of the package.
    p.write(
        "app/libs/other/index.kscript",
        "import \"kscript/test\" as test\nexport fn peek() { echo hostEnv(\"SECRET\") }\n",
    );
    p.write(
        "app/a.test.kscript",
        &format!("{IMPORTS}import \"acme/other\" as other\nfn testPeek() {{ test.within(fn() => other.peek()) }}\nfn testGiven() {{ test.within(other.peek) }}\n"),
    );
    assert_eq!(p.codes()[0].1, "KS_GRANT");
    p.write(
        "app/libs/other/index.kscript",
        "import \"kscript/test\" as test\nexport fn measured(run: fn()) { test.within(run) }\n",
    );
    p.write(
        "app/a.test.kscript",
        &format!("{IMPORTS}import \"acme/other\" as other\nfn quiet() {{ let n = 1 }}\nfn testPassed() {{ other.measured(quiet) }}\n"),
    );
    assert_eq!(p.codes()[0].1, "KS_GRANT");
}

#[test]
fn the_test_library_tests_itself_by_a_path() {
    let p = Project::new("");
    p.write(
        "lib/kscript.json",
        &json!({"schemaVersion":1,"name":"kscript/test","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":{},"capabilities":[]})
        .to_string(),
    );
    p.write("lib/index.kscript", TEST);
    p.write(
        "lib/own.test.kscript",
        "import \"./index.kscript\" as test\nfn say() { echo \"a\" }\nfn testOwn() { assert(test.output(say) == \"a\\n\") }\n",
    );
    let out = p.output(&["test", "../lib/own.test.kscript"]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("\"passed\":1"), "{said}");
}

#[test]
fn check_lists_the_mistakes_of_a_file() {
    let p = Project::new(
        r#"fn testCheck() {
    assert(test.check("fine.kscript") == [])
    let found = test.check("broken.kscript")
    assert(found.length == 1)
    assert(found[0].code == "KS_TYPE" and found[0].line == 2)
    assert(found[0].file->endsWith("broken.kscript") and found[0].message != "")
}"#,
    );
    p.write("app/fine.kscript", "echo 1\n");
    p.write("app/broken.kscript", "let a = 1\nlet b: int = \"two\"\n");
    p.passes(&[], 1);
}

#[test]
fn a_fake_client_answers_and_lists_the_calls() {
    let p = Project::new(
        r#"fn testFake() {
    client.fake([
        client.reply("https://api.example.com/rates", body: "[1]", headers: [["A", "b"]]),
        client.reply("https://api.example.com/rates", method: "POST", status: 201),
    ])
    let got = client.get("https://api.example.com/rates")
    assert(got.ok == true and got.values == ["200", "[1]", "a", "b"])
    assert(client.send("POST", "https://api.example.com/rates", body: "x").values[0] == "200")
    let sent = client.sent()
    assert(sent.length == 2 and sent[0].method == "GET" and sent[1].method == "POST")
    assert(sent[1].body == "x" and sent[1].headers == [["X-Key", "1"]])
}
fn testUnlisted() {
    client.fake([client.reply("https://api.example.com/rates")])
    client.get("https://api.example.com/other")
}
fn testOtherMethod() {
    client.fake([client.reply("https://api.example.com/rates", method: "POST")])
    client.get("https://api.example.com/rates")
}
fn testFakeLater() {
    let url = "https://api.example.com/upload"
    client.fake([client.reply(url, body: "done")])
    let started = client.later(url, "abc")
    assert(started.values[0] == "running")
    assert(client.waitFor(started.values[1]).values == ["200", "done"])
    assert(client.pause().ok == true)
    client.hold("lost"->toBytes())
    client.drop()
    client.hold("ab"->toBytes())
    client.hold("cd"->toBytes())
    let held = client.sendHeld(url)
    assert(client.waitFor(held.values[1]).values[1] == "done")
    let sent = client.sent()
    assert(sent.length == 2 and sent[0].body == "abc" and sent[1].body == "abcd")
}
fn testMostCalls() {
    let url = "https://api.example.com/rates"
    client.fake([client.reply(url)])
    for i in 0..1000 { client.get(url) }
    assert(client.sent().length == 1000)
    client.get(url)
}
fn testMostHeld() {
    var piece = "x"
    for i in 0..20 { piece += piece }
    client.fake([])
    for i in 0..64 { assert(client.hold(piece->toBytes()).ok == true) }
    client.hold("x"->toBytes())
}
fn testDownload() {
    client.fake([client.reply("https://api.example.com/rates")])
    client.download("https://api.example.com/rates")
}
fn testNoFake() {
    client.get("https://api.example.com/rates")
}"#,
    );
    // A service program that says when it was started.
    let marker = p.0.join("started");
    let mut args = vec!["--filter", "testFake"];
    #[cfg(unix)]
    let service = {
        use std::os::unix::fs::PermissionsExt;
        let service = p.0.join("service.sh");
        fs::write(
            &service,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&service, fs::Permissions::from_mode(0o700)).unwrap();
        service.display().to_string()
    };
    #[cfg(unix)]
    args.extend(["--service", service.as_str()]);
    p.passes(&args, 1);
    args[1] = "testFakeLater";
    p.passes(&args, 1);
    for (name, code) in [
        ("testMostCalls", "KS_VALUE_LIMIT"),
        ("testMostHeld", "KS_VALUE_LIMIT"),
        ("testDownload", "KS_TEST_FAKE"),
    ] {
        args[1] = name;
        let report = p.test(&args);
        let case = &report["result"]["cases"][0];
        assert_eq!(case["diagnostic"]["code"], code, "{report}");
    }
    args[1] = "testOtherMethod";
    let report = p.test(&args);
    let case = &report["result"]["cases"][0];
    assert_eq!(case["diagnostic"]["code"], "KS_TEST_FAKE", "{report}");
    args[1] = "testUnlisted";
    let report = p.test(&args);
    let case = &report["result"]["cases"][0];
    assert_eq!(case["diagnostic"]["code"], "KS_TEST_FAKE", "{report}");
    let asked = case["requests"].to_string();
    assert!(asked.contains("/other"), "{report}");
    assert!(!marker.exists(), "the service program was started");
    // The fake of one case is gone in the next.
    let codes = p.codes();
    let last = codes.last().unwrap();
    assert_eq!(last.0, "testNoFake");
    assert_eq!(last.1, "KS_GRANT", "{codes:?}");
}

// What runs a script, catches what it prints or answers for a web service is
// for the application, also through a function that a package is given.
#[test]
fn a_package_gets_no_runner_call_through_a_function() {
    let p = Project::new("");
    p.write("app/env.kscript", "echo 1\n");
    p.write(
        "app/libs/other/index.kscript",
        "import \"kscript/test\" as test\n\
         export interface Job { name: string, go: fn(): any }\n\
         export fn work(job: Job): any => job.go()\n\
         export fn call(run: fn(): any): any => run()\n",
    );
    let file = |source: &str| {
        p.write(
            "app/a.test.kscript",
            &format!("{IMPORTS}import \"acme/other\" as other\nfn say() {{}}\n{source}\n"),
        );
    };
    for source in [
        "fn testA() { other.call(fn(): any => test.run(\"env.kscript\")) }",
        "fn testA() { other.work({name: \"a\", go: fn(): any => test.run(\"env.kscript\")}) }",
        "fn look(): any => test.check(\"env.kscript\")\nfn testA() { other.call(look) }",
        "fn testA() { other.call(fn(): any => test.output(say)) }",
        "fn testA() { other.call(fn(): any { test.within(say)\n return 1 }) }",
        "fn testA() { other.call(fn(): any => client.fake([])) }",
        "fn testA() { other.call(client.sent) }",
        "fn testA() { let look = test.check\n other.call(fn(): any => look(\"env.kscript\")) }",
    ] {
        file(source);
        let codes = p.codes();
        assert_eq!(codes[0].1, "KS_GRANT", "{source}: {codes:?}");
    }
    // A package still takes every other function, and a test still gives these
    // to its own library.
    file("fn testA() { assert(other.call(fn(): any => 1) == 1) }");
    p.passes(&[], 1);
    file(
        "fn testA() { assert(test.output(runs) == \"\") }\n\
         fn runs() { test.run(\"env.kscript\") }",
    );
    p.passes(&[], 1);
}

#[test]
fn a_library_test_reaches_only_files_of_its_library() {
    let p = Project::new("");
    p.write("app/env.kscript", "echo 1\n");
    // An application of its own inside the library, as an example of it is.
    p.write(
        "app/libs/other/sample/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/sample","kind":"application","version":"0.1.0"}"#,
    );
    p.write("app/libs/other/sample/own.kscript", "echo 2\n");
    p.write(
        "app/libs/other/own.test.kscript",
        "import \"kscript/test\" as test\n\
         fn testRun() { test.run(\"../../env.kscript\") }\n\
         fn testCheck() { test.check(\"../../env.kscript\") }\n\
         fn testOwn() { assert(test.run(\"sample/own.kscript\").output == \"2\\n\") }\n",
    );
    let out = p.output(&["test", "libs/other/own.test.kscript"]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let cases = report["result"]["cases"].as_array().unwrap();
    let codes: Vec<_> = cases
        .iter()
        .map(|case| &case["diagnostic"]["code"])
        .collect();
    assert_eq!(
        codes,
        [&json!("KS_TEST_FILE"), &json!("KS_TEST_FILE"), &Value::Null],
        "{report}"
    );
}

#[test]
fn checking_another_project_keeps_the_settings_of_the_test() {
    let p = Project::new("");
    p.write(
        "app/a.test.kscript",
        &format!(
            "{IMPORTS}import \"acme/other\" as other\nfn testKept() {{\n\
             assert(other.secret() == \"outer\")\n\
             assert(test.check(\"nest/n.kscript\") == [])\n\
             assert(other.secret() == \"outer\")\n}}\n"
        ),
    );
    p.write("app/.env.test", "SECRET=outer\n");
    // The other project reads settings of its own, so checking it opens its
    // file.
    p.write(
        "app/nest/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/nest","kind":"application","version":"0.1.0",
            "dependencies":{"acme/own":{"path":"own","host":["env:SECRET"]}}}"#,
    );
    p.write(
        "app/nest/own/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/own","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":{},"capabilities":[]}"#,
    );
    p.write("app/nest/own/index.kscript", "export fn nothing() {}\n");
    p.write("app/nest/.env.test", "SECRET=nested\n");
    p.write("app/nest/n.kscript", "import \"acme/own\" as own\necho 1\n");
    p.passes(&[], 1);
}

// A script that a library's own test starts gets no flag of the run. A sample
// that needs one stops the case, and says why.
#[test]
fn a_script_of_a_library_test_gets_no_flags() {
    let p = Project::new("");
    // An application of its own inside the library, with a right of each kind.
    p.write(
        "app/libs/other/sample/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/sample","kind":"application","version":"0.1.0",
            "dependencies":{"acme/reach":{"path":"reach",
                "host":["env:SECRET","read","edit","exec","connect"]}}})
        .to_string(),
    );
    p.write(
        "app/libs/other/sample/reach/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/reach","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":{},"capabilities":[]})
        .to_string(),
    );
    p.write(
        "app/libs/other/sample/reach/index.kscript",
        "export fn secret(): string? => hostEnv(\"SECRET\")\n\
         export fn file(): string => hostRead(\"note.txt\")\n\
         export fn program(): map => hostProcess([\"tool\"])\n\
         export fn call(): string => hostExchange(\"x\", \"\\n\")\n\
         export fn remove(): bool => hostDelete(\"note.txt\", false)\n",
    );
    for (script, body) in [
        ("env", "echo reach.secret()"),
        ("read", "echo reach.file()"),
        ("exec", "reach.program()"),
        ("connect", "echo reach.call()"),
        ("edit", "reach.remove()"),
    ] {
        p.write(
            &format!("app/libs/other/sample/{script}.kscript"),
            &format!("import \"acme/reach\" as reach\n{body}\n"),
        );
    }
    p.write("app/libs/other/sample/plain.kscript", "echo 1\n");
    p.write(
        "app/libs/other/own.test.kscript",
        "import \"kscript/test\" as test\n\
         fn testEnv() { test.run(\"sample/env.kscript\") }\n\
         fn testRead() { test.run(\"sample/read.kscript\") }\n\
         fn testExec() { test.run(\"sample/exec.kscript\") }\n\
         fn testConnect() { test.run(\"sample/connect.kscript\") }\n\
         fn testEdit() { test.run(\"sample/edit.kscript\") }\n\
         fn testPlain() { assert(test.run(\"sample/plain.kscript\").output == \"1\\n\") }\n",
    );
    // The sample is locked, with its rights, as its author would have it.
    for script in ["env", "read", "exec", "connect", "edit", "plain"] {
        let path = format!("libs/other/sample/{script}.kscript");
        let out = p.output(&["lock", &path, "--env", "dev"]);
        assert!(out.status.success(), "{out:?}");
    }
    let file = "libs/other/own.test.kscript";
    let out = p.output(&["test", file, "--read-env", "SECRET", "--read", "."]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let cases = report["result"]["cases"].as_array().unwrap();
    let codes: Vec<_> = cases
        .iter()
        .map(|case| &case["diagnostic"]["code"])
        .collect();
    let refused = json!("KS_TEST_RIGHTS");
    assert_eq!(
        codes,
        [
            &refused,
            &refused,
            &refused,
            &refused,
            &refused,
            &Value::Null
        ],
        "{report}"
    );
    assert!(!report.to_string().contains("not-for-tests"), "{report}");
    // A program or a connection of the run reaches no test of a library.
    let out = p.output(&["test", file, "--connect", "127.0.0.1:1", "--read", "."]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let cases = report["result"]["cases"].as_array().unwrap();
    let connect = cases.iter().find(|case| case["name"] == "testConnect");
    assert_eq!(connect.unwrap()["diagnostic"]["code"], refused, "{report}");
}

#[test]
fn a_script_of_a_project_test_keeps_the_flags_of_the_run() {
    let p = Project::new(
        r#"fn testEnv() { assert(test.run("env.kscript").output == "not-for-tests\n") }"#,
    );
    p.write(
        "app/env.kscript",
        "import \"acme/other\" as other\necho other.secret()\n",
    );
    let out = p.output(&["lock", "env.kscript", "--env", "dev"]);
    assert!(out.status.success(), "{out:?}");
    p.passes(&["--read-env", "SECRET"], 1);
}

// Forgetting frees what the whole program kept, so it pays nothing back to the
// run that asks for it: the run's memory limit holds after it.
#[test]
fn forgetting_gives_a_run_no_more_memory() {
    let p = Project::new(
        r#"modifier cache<T> on fn(..): T {
    let kept = slot.get(call.key)
    if kept != null { return kept }
    let value = next()
    slot.put(call.key, value, 1h)
    return value
}
fn big(n: int): string->cache() => "x"->repeat(500000)
fn hold() {
    var held: list<string> = []
    for i in 0..50 { held->push("y"->repeat(500000) + "{i}") }
}
fn rounds() {
    for i in 0..60 {
        let kept = big(i)
        forget(big)
    }
    hold()
}
fn testForgetPaysNothingBack() { test.within(rounds, memory: 20000000) }"#,
    );
    each(
        p.codes(),
        &[("testForgetPaysNothingBack", Some("KS_MEMORY"))],
    );
}
