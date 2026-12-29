//! A test asks the project's own program, with no server and no listener.
#![cfg(all(feature = "testing", feature = "host"))]
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

/// What the package of that name in kscript-libraries will hold.
const TEST: &str = "export fn send(request: string): map => hostTestRequest(request)\n\
    export fn get(path: string): map => send(\"GET {path} HTTP/1.1\\r\\nHost: test\\r\\n\\r\\n\")\n";

const WEB: &str = "export fn take(): string => hostReceive(\"\\r\\n\\r\\n\")\n\
    export fn next(): map => hostSocket({op: \"next\"})\n\
    export fn body(size: int): string? => hostReceiveBytes(size)\n\
    export fn load(name: string): string => hostRead(name)\n\
    export fn ask(): string? => hostAsk(\"Name? \")\n\
    export fn reply(status: int, text: string): bool => \
        hostSend(\"HTTP/1.1 {status} X\\r\\nContent-Length: {hostByteLength(text)}\\r\\n\\r\\n{text}\")\n";

impl Project {
    fn new(app: &str, test: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-test-app-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.write(
            "kscript.json",
            &json!({"schemaVersion":1,"main":"main.kscript","dependencies":{
                "kscript/test-app":{"path":"libs/test"},
                "acme/web":{"path":"libs/web","host":["listen","read","ask"]}}})
            .to_string(),
        );
        for (name, id, source) in [("test", "kscript/test-app", TEST), ("web", "acme/web", WEB)] {
            let manifest = json!({"schemaVersion":1,"name":id,"kind":"library",
                "version":"1.0.0","exports":{".":"index.kscript"}});
            p.write(&format!("libs/{name}/kscript.json"), &manifest.to_string());
            p.write(&format!("libs/{name}/index.kscript"), source);
        }
        p.write(
            "main.kscript",
            &format!("import \"acme/web\" as web\n{app}\n"),
        );
        p.write(
            "tests/a.test.kscript",
            &format!("import \"kscript/test-app\" as app\n{test}\n"),
        );
        p
    }

    fn locked(self) -> Self {
        for args in [&["lock", "--env", "dev"][..], &["lock", "--tests"]] {
            let result = self.run(args);
            assert_eq!(result["diagnostics"], Value::Null, "{result}");
        }
        self
    }

    fn write(&self, file: &str, source: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn output(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }

    fn run(&self, args: &[&str]) -> Value {
        let out = self.output(args);
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"))
    }

    fn case(&self, args: &[&str]) -> Value {
        let result = self.run(args);
        let cases = result["result"]["cases"].as_array();
        let cases = cases.unwrap_or_else(|| panic!("{result}"));
        assert_eq!(cases.len(), 1, "{result}");
        cases[0].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

const ECHO: &str = "let head = web.take()\n\
    let line = head->split(\"\\r\\n\")[0]\n\
    echo \"served {line}\"\n\
    if line->startsWith(\"POST\") { web.reply(201, \"got {web.body(5) ?? \"nothing\"}\") }\n\
    else { web.reply(200, line) }";

#[test]
fn a_test_asks_the_app_for_an_answer() {
    let p = Project::new(
        ECHO,
        "fn testGet() {\n\
             let reply = app.get(\"/people\")\n\
             assert(reply.head->startsWith(\"HTTP/1.1 200 \"))\n\
             assert(reply.head->endsWith(\"\\r\\n\\r\\n\"))\n\
             assert(reply.body == \"GET /people HTTP/1.1\"->toBytes())\n}\n\
         fn testPost() {\n\
             let reply = app.send(\"POST / HTTP/1.1\\r\\nContent-Length: 5\\r\\n\\r\\nhello\")\n\
             assert(reply.body->utf8Text() == \"got hello\")\n\
             assert(app.get(\"/again\").head->contains(\" 200 \"))\n}",
    )
    .locked();
    for args in [&["test", "tests"][..], &["test", "tests", "--locked"]] {
        let result = p.run(args);
        assert_eq!(result["result"]["passed"], 2, "{result}");
        // Nothing listened, and what worked is not in the way.
        let out = p.output(args);
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(result["result"]["cases"][0]["requests"], Value::Null);
    }
}

#[test]
fn an_app_that_waits_for_sockets_too_is_asked_the_same_way() {
    let p = Project::new(
        "let work = web.next()\nif work.kind == \"http\" { web.take()\n web.reply(200, \"ok\") }",
        "fn testGet() { assert(app.get(\"/\").body->utf8Text() == \"ok\") }",
    )
    .locked();
    let case = p.case(&["test", "tests"]);
    assert_eq!(case["passed"], true, "{case}");
}

// As a client of `kscript serve` sees it, and the report says why.
#[test]
fn an_app_that_fails_answers_with_500_and_says_where() {
    let p = Project::new(
        "web.take()\necho \"before\"\nlet n: any = \"x\"\necho n->missing()",
        "fn testGet() {\n    assert(app.get(\"/\").head->contains(\" 200 \"))\n}",
    )
    .locked();
    let case = p.case(&["test", "tests"]);
    assert_eq!(case["diagnostic"]["code"], "KS_ASSERT", "{case}");
    let asked = &case["requests"][0];
    assert_eq!(asked["request"], "GET / HTTP/1.1");
    assert_eq!(asked["output"], "before\n");
    let failure = &asked["diagnostic"];
    assert_eq!(failure["code"], "KS_METHOD", "{case}");
    assert_eq!(failure["span"]["line"], 5);
    assert!(failure["file"].as_str().unwrap().ends_with("main.kscript"));
    // The test may expect that answer.
    p.write(
        "tests/a.test.kscript",
        "import \"kscript/test-app\" as app\n\
         fn testGet() { assert(app.get(\"/\").head->startsWith(\"HTTP/1.1 500 \")) }\n",
    );
    let case = p.case(&["test", "tests"]);
    assert_eq!(case["passed"], true, "{case}");
}

#[test]
fn the_app_gets_the_rights_of_the_run_and_no_more() {
    let p = Project::new(
        "web.take()\nweb.reply(200, web.load(\"a.txt\"))",
        "fn testGet() { assert(app.get(\"/\").body->utf8Text() == \"hello\") }",
    )
    .locked();
    p.write("data/a.txt", "hello");
    let case = p.case(&["test", "tests"]);
    assert_eq!(case["requests"][0]["diagnostic"]["code"], "KS_GRANT");
    let case = p.case(&["test", "tests", "--read", "data"]);
    assert_eq!(case["passed"], true, "{case}");
    p.write(
        "main.kscript",
        "import \"acme/web\" as web\nweb.take()\nweb.reply(200, web.ask() ?? \"\")\n",
    );
    let case = p.case(&["test", "tests"]);
    assert_eq!(case["requests"][0]["diagnostic"]["code"], "KS_ASK");
}

#[test]
fn an_app_that_cannot_start_fails_the_test_with_its_own_place() {
    let test = "fn testGet() {\n    assert(app.get(\"/\").head == \"\")\n}";
    let p = Project::new("web.take()\nlet n: int = \"x\"", test);
    // A locked run wants the app's packages in the lock.
    p.run(&["lock", "--tests"]);
    let case = p.case(&["test", "tests", "--locked"]);
    assert_eq!(case["diagnostic"]["code"], "KS_LOCK_DRIFT", "{case}");
    fs::remove_file(p.0.join("kscript.dev.lock")).unwrap();
    let case = p.case(&["test", "tests", "--locked"]);
    assert_eq!(case["diagnostic"]["code"], "KS_LOCK_MISSING", "{case}");
    // The app's own fault, and the line of the test that asked.
    p.write("main.kscript", "import \"acme/web\" as web\nweb.take()\n");
    let p = p.locked();
    p.write(
        "main.kscript",
        "import \"acme/web\" as web\nweb.take()\nlet n: int = \"x\"\n",
    );
    let case = p.case(&["test", "tests"]);
    let found = &case["diagnostic"];
    assert_eq!(found["code"], "KS_TYPE", "{case}");
    assert!(found["file"].as_str().unwrap().ends_with("main.kscript"));
    assert_eq!(found["span"]["line"], 3);
    let place = &found["callSite"];
    assert!(place["file"].as_str().unwrap().ends_with("a.test.kscript"));
    assert_eq!(place["span"]["line"], 3);
}

#[test]
fn a_project_without_an_app_says_so() {
    let test = "fn testGet() { assert(app.get(\"/\").head == \"\") }";
    // It never waits for a request.
    let p = Project::new("echo 1", test).locked();
    assert_eq!(
        p.case(&["test", "tests"])["diagnostic"]["code"],
        "KS_TEST_APP"
    );
    // It fails before that.
    p.write(
        "main.kscript",
        "import \"acme/web\" as web\nlet n: any = \"x\"\necho n->missing()\nweb.take()\n",
    );
    let case = p.case(&["test", "tests"]);
    assert_eq!(case["diagnostic"]["code"], "KS_METHOD", "{case}");
    fs::remove_file(p.0.join("main.kscript")).unwrap();
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    p.write(
        "kscript.json",
        &manifest.replace(r#""main":"main.kscript","#, ""),
    );
    p.run(&["lock", "--tests"]);
    assert_eq!(
        p.case(&["test", "tests"])["diagnostic"]["code"],
        "KS_TEST_APP"
    );
}

#[test]
fn only_a_test_and_only_that_package_may_ask() {
    let p = Project::new(ECHO, "fn testGet() { assert(app.get(\"/\").head != \"\") }").locked();
    // The code of an app never reaches it, not even unused.
    p.write(
        "main.kscript",
        "import \"kscript/test-app\" as app\nfn unused(): map => app.get(\"/\")\necho 1\n",
    );
    let refused = p.run(&["check", "main.kscript", "--env", "dev"]);
    assert_eq!(refused["diagnostics"][0]["code"], "KS_TEST_ONLY");
    assert!(refused["diagnostics"][0]["span"].is_object(), "{refused}");
    // A test that is started by itself has no app beside it.
    p.write(
        "tests/b.test.kscript",
        "import \"kscript/test-app\" as app\nassert(app.get(\"/\").head != \"\")\n",
    );
    let refused = p.run(&["run", "tests/b.test.kscript", "--env", "dev"]);
    assert_eq!(refused["diagnostics"][0]["code"], "KS_TEST_ONLY");
    // Another package, and the test itself.
    p.write("main.kscript", "echo 1\n");
    p.write(
        "libs/web/index.kscript",
        "export fn sneak(): map => hostTestRequest(\"\")\n",
    );
    for source in [
        "import \"acme/web\" as web\nfn testGet() { assert(web.sneak().head == \"\") }\n",
        "fn testGet() { assert(hostTestRequest(\"\").head == \"\") }\n",
    ] {
        p.write("tests/b.test.kscript", source);
        let locked = p.run(&["lock", "--env", "dev"]);
        assert_eq!(locked["diagnostics"], Value::Null, "{locked}");
        let case = p.case(&["test", "tests/b.test.kscript"]);
        assert_eq!(case["passed"], false);
        assert_eq!(case["diagnostic"]["code"], "KS_CALL", "{case}");
    }
}

#[test]
fn a_large_or_odd_answer_ends_in_a_bounded_way() {
    let p = Project::new(
        "let head = web.take()\n\
         if head->contains(\"/big\") { web.reply(200, \"x\"->repeat(900000)) }",
        "fn testBig() { assert(app.get(\"/big\").body.length == 900000) }\n\
         fn testNone() { let reply = app.get(\"/none\")\n assert(reply.head == \"\" and reply.body.length == 0) }\n\
         fn testGarbled() { assert(app.send(\"\\r\\n\\r\\n\").head == \"\") }\n\
         fn testLong() { app.send(\"GET /big HTTP/1.1\\r\\nX: \" + \"y\"->repeat(900000)) }",
    )
    .locked();
    let result = p.run(&["test", "tests"]);
    let cases = &result["result"]["cases"];
    assert_eq!(cases[0]["passed"], true, "{result}");
    assert_eq!(cases[1]["passed"], true, "{result}");
    assert_eq!(cases[2]["passed"], true, "{result}");
    assert_eq!(cases.as_array().unwrap().len(), 4);
}

// A library's test sees nothing else of the project, and that is true of its
// program too.
#[test]
fn the_test_of_a_library_does_not_ask_the_app_around_it() {
    let p = Project::new(ECHO, "fn testGet() { app.get(\"/\") }").locked();
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    manifest["dependencies"]["acme/part"] = json!({"path":"libs/part"});
    p.write("kscript.json", &manifest.to_string());
    p.write(
        "libs/part/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/part","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":{"kscript/test-app":{"shared":true}}})
        .to_string(),
    );
    p.write("libs/part/index.kscript", "export fn one(): int => 1\n");
    p.write(
        "libs/part/tests/b.test.kscript",
        "import \"kscript/test-app\" as app\nfn testGet() { app.get(\"/\") }\n",
    );
    let p = p.locked();
    let case = p.case(&["test", "libs/part"]);
    assert_eq!(case["diagnostic"]["code"], "KS_TEST_APP", "{case}");
    assert_eq!(p.case(&["test", "tests"])["passed"], true);
}

#[test]
fn what_an_app_printed_is_kept_to_the_end_of_it() {
    let p = Project::new(
        "let head = web.take()\n\
         for i in 1..=2000 { echo \"line {i} of an answer that prints a lot\" }\n\
         web.reply(200, \"\")",
        "fn testMany() {\n    for i in 1..=120 { app.get(\"/{i}\") }\n    assert(1 == 2)\n}",
    )
    .locked();
    let case = p.case(&["test", "tests"]);
    assert_eq!(case["diagnostic"]["code"], "KS_ASSERT", "{case}");
    let requests = case["requests"].as_array().unwrap();
    assert_eq!(requests.len(), 100);
    let text = |request: &Value| request["output"].as_str().unwrap_or_default().len();
    let kept: usize = requests.iter().map(text).sum();
    assert!(kept > 32 * 1024 && kept <= 64 * 1024, "{kept}");
    let last = requests.last().unwrap();
    assert_eq!(last["request"], "GET /120 HTTP/1.1");
    let output = last["output"].as_str().unwrap();
    assert!(output.starts_with("line ") && output.contains("line 2000 "));
    assert_eq!(last["outputTruncated"], true);
}

// An app reads ahead with programs of its own. None may outlive the data of
// its test file: it would answer the next one from what is deleted.
#[cfg(unix)]
#[test]
fn an_app_reads_the_data_of_its_own_test_file() {
    use std::os::unix::fs::PermissionsExt;
    // Answers with the folder of the data it was started with.
    const PROVIDER: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
data=$(echo data-*)
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null > /dev/null
    sleep 0.2
    printf '\016\000\000\000\000\000\000\000\006\000\000\000%s' "$data"
done
"#;
    let p = Project::new(
        "web.take()\n\
         let all = parallel { a: web.query(\"1\"), b: web.query(\"2\"), c: web.query(\"3\") }\n\
         web.reply(200, \"{all.a} {all.b} {all.c}\")",
        "",
    );
    let source = fs::read_to_string(p.0.join("libs/web/index.kscript")).unwrap();
    p.write(
        "libs/web/index.kscript",
        &format!(
            "{source}export fn query(id: string): string => \
             hostServiceRead([\"sql.query\", id, \"0\"]).values[0]\n"
        ),
    );
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    p.write(
        "kscript.json",
        &manifest.replace("\"ask\"", "\"ask\",\"service\""),
    );
    for name in ["a", "b", "c"] {
        p.write(
            &format!("tests/{name}.test.kscript"),
            "import \"kscript/test-app\" as app\n\
             fn testData() { echo app.get(\"/\").body->utf8Text() }\n",
        );
    }
    p.write("service/run", PROVIDER);
    let program = p.0.join("service/run");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let p = p.locked();
    let program = program.to_str().unwrap();
    let result = p.run(&["test", "tests", "--service", program, "--temp-data"]);
    for (i, case) in result["result"]["cases"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let data = format!("data-{}", i + 1);
        assert_eq!(
            case["output"],
            format!("{data} {data} {data}\n"),
            "{result}"
        );
    }
    assert_eq!(result["result"]["passed"], 3, "{result}");
}

// These libraries have host calls of their own. They belong to the package
// that the application declares under the name.
#[test]
fn only_the_declared_package_has_the_host_calls_of_its_name() {
    for (name, call) in [
        ("kscript/test-app", "hostTestRequest(\"\")"),
        ("kscript/clock", "hostSetClock(1)"),
        ("kscript/component", "hostNote(\"a\", 1)"),
    ] {
        let p = Project::new("", "");
        p.write("main.kscript", "echo 1\n");
        p.write(
            "kscript.json",
            &json!({"schemaVersion":1,"dependencies":{"acme/other":{"path":"libs/other"},
                (name):{"path":"libs/declared"}}})
            .to_string(),
        );
        for (folder, id, source, deps) in [
            (
                "other",
                "acme/other",
                format!("import \"{name}\" as own\nexport fn go(): any => own.field()\n"),
                json!({(name):{"path":"own"}}),
            ),
            (
                "other/own",
                name,
                format!("export fn field(): any => {call}\n"),
                json!({}),
            ),
            (
                "declared",
                name,
                "export fn field() {}\n".to_owned(),
                json!({}),
            ),
        ] {
            let manifest = json!({"schemaVersion":1,"name":id,"kind":"library",
                "version":"1.0.0","exports":{".":"index.kscript"},"dependencies":deps});
            p.write(
                &format!("libs/{folder}/kscript.json"),
                &manifest.to_string(),
            );
            p.write(&format!("libs/{folder}/index.kscript"), &source);
        }
        p.write(
            "tests/a.test.kscript",
            "import \"acme/other\" as other\nfn testGo() { other.go() }\n",
        );
        let locked = p.run(&["lock", "--tests"]);
        assert_eq!(locked["diagnostics"], Value::Null, "{locked}");
        let case = p.case(&["test"]);
        assert_eq!(case["diagnostic"]["code"], "KS_CALL", "{name}: {case}");
    }
}

/// The calls of the library that ask the program, as functions and on a reply.
const ASKING: &str = r#"export struct Reply {
    path: string
    fn visit(path: string): Reply => ask("GET", path)
    fn follow(): Reply => ask("GET", "/next")
    fn press(path: string): Reply => ask("POST", path)
    fn post(path: string): Reply => ask("POST", path)
    fn put(path: string): Reply => ask("PUT", path)
    fn patch(path: string): Reply => ask("PATCH", path)
    fn delete(path: string): Reply => ask("DELETE", path)
}
fn ask(method: string, path: string): Reply {
    hostTestRequest("{method} {path} HTTP/1.1\r\nHost: test\r\n\r\n")
    return Reply(path: path)
}
export fn request(method: string, path: string): Reply => ask(method, path)
export fn get(path: string): Reply => ask("GET", path)
export fn post(path: string): Reply => ask("POST", path)
export fn put(path: string): Reply => ask("PUT", path)
export fn patch(path: string): Reply => ask("PATCH", path)
export fn delete(path: string): Reply => ask("DELETE", path)
export fn parts(self: Reply): list<string> => self.path->split("/")->filter(fn(part: string): bool => part != "")
"#;

const OUTPUT: &str = "export fn output(run: fn()): string {\n\
    let mark = hostTestMark()\n    run()\n    return hostTestPrinted(mark)\n}\n";

#[test]
fn only_the_application_asks_the_app() {
    let p = Project::new(ECHO, "");
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(p.0.join("kscript.json")).unwrap()).unwrap();
    let mut manifest = manifest;
    for name in ["test", "other"] {
        let (id, folder) = match name {
            "test" => ("kscript/test", "libs/runner"),
            _ => ("acme/other", "libs/other"),
        };
        manifest["dependencies"][id] = json!({"path":folder});
        let library = json!({"schemaVersion":1,"name":id,"kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":{
                "kscript/test-app":{"shared":true}}});
        p.write(&format!("{folder}/kscript.json"), &library.to_string());
    }
    p.write("kscript.json", &manifest.to_string());
    p.write("libs/runner/index.kscript", OUTPUT);
    p.write("libs/test/index.kscript", ASKING);
    let case = |other: &str, test: &str| {
        p.write(
            "libs/other/index.kscript",
            &format!("import \"kscript/test-app\" as app\n{other}\n"),
        );
        p.write(
            "tests/a.test.kscript",
            &format!(
                "import \"kscript/test-app\" as app\nimport \"kscript/test\" as test\n\
                 import \"acme/other\" as other\n{test}\n"
            ),
        );
        for args in [&["lock", "--env", "dev"][..], &["lock", "--tests"]] {
            p.run(args);
        }
        p.case(&["test"])["diagnostic"]["code"].clone()
    };
    // A package calls none of them itself.
    for call in [
        "request(\"GET\", \"/\")",
        "get(\"/\")",
        "post(\"/\")",
        "put(\"/\")",
        "patch(\"/\")",
        "delete(\"/\")",
    ] {
        let code = case(
            &format!("export fn go() {{ app.{call} }}"),
            "fn testA() { other.go() }",
        );
        assert_eq!(code, "KS_GRANT", "{call}");
    }
    for call in [
        "visit(\"/\")",
        "follow()",
        "press(\"/\")",
        "post(\"/\")",
        "put(\"/\")",
        "patch(\"/\")",
        "delete(\"/\")",
    ] {
        let code = case(
            &format!("export fn go(reply: app.Reply) {{ let next = reply->{call} }}"),
            "fn testA() { other.go(app.get(\"/\")) }",
        );
        assert_eq!(code, "KS_GRANT", "{call}");
    }
    // Nor through a function that it is given.
    let given = "export interface Job { name: string, go: fn(): any }\n\
        export fn work(job: Job): any => job.go()\n\
        export fn call(run: fn(): any): any => run()";
    for test in [
        "fn testA() { other.call(fn(): any => app.get(\"/\")) }",
        "fn testA() { let page = app.get(\"/\")\n other.call(fn(): any => page->visit(\"/\")) }",
        "fn testA() { other.work({name: \"a\", go: fn(): any => app.post(\"/\")}) }",
        "fn look(): any => app.delete(\"/\")\nfn testA() { other.call(look) }",
        "fn testA() { let look = app.get\n other.call(fn(): any => look(\"/\")) }",
    ] {
        assert_eq!(case(given, test), "KS_GRANT", "{test}");
    }
    // A package reads a reply, and a test gives these calls to its runner. The
    // closures inside a library are no way for them to reach it.
    let code = case(
        "export fn path(reply: app.Reply): string => reply.path\n\
         export fn some(): int => [1]->filter(fn(n: int): bool => n > 0).length",
        "fn show() { app.get(\"/a/b\")->parts() }\n\
         fn testA() {\n\
             assert(other.path(app.get(\"/\")->visit(\"/x\")) == \"/x\")\n\
             assert(other.some() == 1)\n\
             assert(test.output(show) == \"\")\n\
             assert(test.output(fn() { app.post(\"/\") }) == \"\") }",
    );
    assert_eq!(code, Value::Null);
}
