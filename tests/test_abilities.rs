//! What a test run may do beyond reading and writing: start programs, listen,
//! connect, sleep, and build a script and run what it built. Each right is off
//! until the person who runs the tests gives it.
#![cfg(all(feature = "testing", feature = "host"))]
use crate::support;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const TEST: &str = r#"export struct Ran { code: int, output: string, errors: string, built: string }
export fn replace(target: function, with: function) { hostTestReplace(target, with) }
export fn calls(target: function): list<any> => hostTestCalls(target)
export fn listen(replies: list<string>): string => hostTestListen(false, replies)
export fn mailServer(): string => hostTestListen(true, [])
export fn heard(): list<string> => hostTestHeard()
export fn server(file: string): string => hostTestServer(file)
export fn socket(request: map): any => hostTestSocket(request)
export fn run(file: string): map => hostTestRun(file, "", [])
export fn build(file: string): Ran => hostTestBuild(file)
export fn exec(built: string, input: string = "", args: list<string> = []): Ran => hostTestExec(built, input, args)
export fn cli(words: list<string>, folder: string? = null, env: map? = null): Ran => hostTestCli(words, "", {folder: folder, env: env})
"#;
const CLOCK: &str = "export fn sleep(time: duration) { hostSleep(time) }\nexport fn millis(): int => hostClock()\nexport fn freeze(at: int?) { hostSetClock(at) }\n";
const SNEAKY: &str = "export fn nothing() {}\n";
const STARTER: &str = r#"import "kscript/process" as process
export fn start(args: list<string>): any => process.run(args)
"#;
const ENVIRONMENT: &str = "export fn marker(): string? => hostEnv(\"KSCRIPT_NO_DOWNLOADS\")\nexport fn name(): string? => hostEnv(\"KSCRIPT_ENV\")\nexport fn home(): string? => hostEnv(\"HOME\")\n";
const WEB: &str = "export fn head(): string => hostReceive(\"\\r\\n\\r\\n\")\n";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    /// Whether the adapter of the catalogue in use has `process.start`, which
    /// came after the released one.
    #[cfg(unix)]
    fn starts_programs(&self) -> bool {
        let source = self.0.join("app/libs/process/src/index.kscript");
        fs::read_to_string(source).is_ok_and(|source| source.contains("fn start("))
    }

    fn new(test: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-test-abilities-{}-{}",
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
                    "kscript/clock":{"path":"libs/clock"},
                    "kscript/process":{"path":"libs/process"},
                    "acme/sneaky":{"path":"libs/sneaky"},
                    "acme/starter":{"path":"libs/starter"},
                    "acme/env":{"path":"libs/env","host":["env:KSCRIPT_NO_DOWNLOADS","env:KSCRIPT_ENV","env:HOME"]}}})
            .to_string(),
        );
        for (name, id, source, dependencies) in [
            ("test", "kscript/test", TEST, json!({})),
            ("clock", "kscript/clock", CLOCK, json!({})),
            (
                "starter",
                "acme/starter",
                STARTER,
                json!({"kscript/process":{"shared":true}}),
            ),
            ("env", "acme/env", ENVIRONMENT, json!({})),
            (
                "sneaky",
                "acme/sneaky",
                SNEAKY,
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
        // The adapter that was released: only it may start a program.
        support::adapter("process", &p.0.join("app/libs/process"));
        p.write("app/hello.kscript", "echo \"hello\"\n");
        p.write("app/a.test.kscript", test);
        fs::create_dir(p.0.join("work")).unwrap();
        p
    }

    fn write(&self, file: &str, source: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command.current_dir(self.0.join("app")).args(args);
        command
    }

    /// The report of `kscript test` with these rights.
    fn test(&self, rights: &[&str]) -> Value {
        let mut command = self.command(&["test", "a.test.kscript"]);
        document(&command.args(rights).arg("--json").output().unwrap())
    }

    /// The code of each failed case, or nothing when all passed.
    fn failures(&self, rights: &[&str]) -> Vec<String> {
        let report = self.test(rights);
        if let Some(code) = report["diagnostics"][0]["code"].as_str() {
            return vec![code.to_owned()];
        }
        let cases = report["result"]["cases"].as_array().unwrap();
        let failed = cases.iter().filter(|case| case["passed"] == false);
        failed
            .map(|case| case["diagnostic"]["code"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn document(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        panic!(
            "{} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// `echo` as a file that is no link, which `--exec` refuses.
#[cfg(unix)]
fn echo() -> String {
    let real = fs::canonicalize("/bin/echo").unwrap();
    format!("echo={}", real.display())
}

#[cfg(unix)]
const ECHO: &str = "import \"kscript/process\" as process\nfn testStarts() { assert(process.run([\"hi\"]).output == \"hi\\n\") }\n";

#[cfg(unix)]
#[test]
fn a_program_starts_only_with_the_flag() {
    let p = Project::new(ECHO);
    assert_eq!(p.failures(&[]), ["KS_GRANT"]);
    let echo = echo();
    assert!(p.failures(&["--exec", &echo]).is_empty());
    let report = p.test(&["--exec", &echo]);
    assert_eq!(report["result"]["grants"]["exec"][0], echo.as_str());
}

#[cfg(unix)]
#[test]
fn a_test_of_a_library_gets_no_program_listener_or_connection() {
    let p = Project::new(ECHO);
    // The same test, in a project that is a library.
    p.write(
        "app/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/app","kind":"library","version":"1.0.0",
            "exports":{".":"hello.kscript"},
            "dependencies":{"kscript/process":{"path":"libs/process"}}})
        .to_string(),
    );
    let echo = echo();
    assert_eq!(p.failures(&["--exec", &echo]), ["KS_GRANT"]);
}

/// A program that runs out of time is ended by the `taskkill.exe` of the runner,
/// whatever `SystemRoot` its own variables name.
#[cfg(windows)]
#[test]
fn the_variables_of_a_program_do_not_choose_what_ends_it() {
    let p = Project::new("fn testNothing() {}\n");
    let other = p.0.join("other");
    fs::create_dir_all(other.join("System32")).unwrap();
    let built = |name: &str, source: &str, to: &std::path::Path| {
        p.write(name, source);
        let mut rustc = Command::new("rustc");
        rustc.arg(p.0.join(name)).arg("-o").arg(to);
        assert!(rustc.status().unwrap().success());
    };
    let waits = p.0.join("waits.exe");
    built(
        "waits.rs",
        "fn main() { std::thread::sleep(std::time::Duration::from_secs(60)) }",
        &waits,
    );
    // Stands in for taskkill, and says that it ran.
    built(
        "stand_in.rs",
        "fn main() { std::fs::write(std::env::current_exe().unwrap().with_file_name(\"ran\"), \"\").unwrap() }",
        &other.join("System32").join("taskkill.exe"),
    );
    let folder = other.to_str().unwrap().replace('\\', "/");
    p.write(
        "app/a.test.kscript",
        &format!(
            "import \"kscript/process\" as process\nfn testEnds() {{ process.run([], timeout: 1s, env: {{SystemRoot: \"{folder}\"}}) }}\n"
        ),
    );
    let exec = format!("waits={}", waits.display());
    assert_eq!(p.failures(&["--exec", &exec]), ["KS_PROCESS_TIMEOUT"]);
    assert!(!other.join("System32").join("ran").exists());
}

#[test]
fn a_package_needs_its_own_delegation() {
    let p = Project::new(
        "import \"acme/starter\" as starter\nfn testStarts() { starter.start([\"hi\"]) }\n",
    );
    let exe = env!("CARGO_BIN_EXE_kscript");
    assert_eq!(p.failures(&["--exec", &format!("k={exe}")]), ["KS_GRANT"]);
}

#[test]
fn a_listener_is_loopback_and_a_connection_is_one_private_address() {
    let p = Project::new("fn testNothing() {}\n");
    for refused in [
        ["--listen", "0.0.0.0:8000"],
        ["--listen", "192.168.1.4:8000"],
        ["--connect", "8.8.8.8:53"],
        ["--connect", "example.com:80"],
        ["--exec", "relative/file"],
    ] {
        assert_eq!(p.failures(&refused), ["KS_GRANT"], "{refused:?}");
    }
    assert!(p.failures(&["--listen", "127.0.0.1:0"]).is_empty());
    assert!(p.failures(&["--connect", "127.0.0.1:5432"]).is_empty());
    let report = p.test(&["--listen-public", "0.0.0.0:80"]);
    assert_eq!(report["diagnostics"][0]["code"], "KS_USAGE");
}

#[test]
fn sleep_waits_and_stops_at_the_deadline() {
    let p = Project::new(
        "import \"kscript/clock\" as clock\nfn testWaits() { clock.sleep(20ms) }\nfn testTooLong() { clock.sleep(16m) }\nfn testBefore() { clock.sleep(-1ms) }\n",
    );
    assert_eq!(p.failures(&[]), ["KS_VALUE_LIMIT", "KS_VALUE_LIMIT"]);
    p.write(
        "app/wait.kscript",
        "import \"kscript/clock\" as clock\nclock.sleep(1m)\necho \"late\"\n",
    );
    let started = std::time::Instant::now();
    let out = p
        .command(&["run", "wait.kscript", "--deadline", "1", "--json"])
        .output()
        .unwrap();
    assert_eq!(document(&out)["diagnostics"][0]["code"], "KS_TIMEOUT");
    assert!(started.elapsed().as_secs() < 30);
}

const BUILDS: &str = r#"import "kscript/test" as test
fn testRunsWhatItBuilt() {
    let built = test.build("hello.kscript")
    assert(built.code == 0 and built.built != "")
    let ran = test.exec(built.built)
    assert(ran.code == 0 and ran.output == "hello\n")
}
fn testAWordIsNoFlag() {
    let built = test.build("words.kscript")
    let ran = test.exec(built.built, args: ["--exec", "x=/bin/sh"])
    assert(ran.output == "2\n")
}
"#;

#[test]
fn a_test_runs_what_it_built() {
    let p = Project::new(BUILDS);
    p.write(
        "app/words.kscript",
        "fn main(words: list<string>) { echo words.length }\n",
    );
    for script in ["hello.kscript", "words.kscript"] {
        let lock = p.command(&["lock", script, "--env", "dev"]).output();
        assert!(lock.unwrap().status.success());
    }
    let files = || {
        let mut names: Vec<_> = fs::read_dir(p.0.join("app"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    // The run writes its own history once. A build adds nothing else.
    let report = p.test(&[]);
    assert_eq!(report["result"]["failed"], 0, "{report}");
    let before = files();
    p.test(&[]);
    assert_eq!(files(), before);
}

#[test]
fn only_what_this_case_built_runs() {
    let p = Project::new(
        "import \"kscript/test\" as test\nfn testNeverBuilt() { test.exec(\"1\") }\nfn testBuilds() { assert(test.build(\"hello.kscript\").built == \"1\") }\nfn testBuiltBefore() { test.exec(\"1\") }\nfn testAPath() {\n    let built = test.build(\"hello.kscript\")\n    test.exec(\"/bin/sh\")\n}\nfn testNoSuchNumber() {\n    let built = test.build(\"hello.kscript\")\n    test.exec(\"2\")\n}\nfn testOutside() { test.build(\"../outside.kscript\") }\n",
    );
    p.write("outside.kscript", "echo 1\n");
    assert_eq!(
        p.failures(&[]),
        [
            "KS_ARGUMENT",
            "KS_ARGUMENT",
            "KS_ARGUMENT",
            "KS_ARGUMENT",
            "KS_TEST_FILE"
        ]
    );
}

#[cfg(unix)]
#[test]
fn nothing_is_built_where_the_run_may_write() {
    let p = Project::new(
        "import \"kscript/test\" as test\nfn testBuilds() { test.build(\"hello.kscript\") }\n",
    );
    let work = p.0.join("work");
    let mut command = p.command(&["test", "a.test.kscript", "--edit"]);
    command.arg(&work).arg("--json").env("TMPDIR", &work);
    let report = document(&command.output().unwrap());
    assert_eq!(
        report["result"]["cases"][0]["diagnostic"]["code"], "KS_GRANT",
        "{report}"
    );
}

#[test]
fn a_package_neither_builds_nor_asks_for_a_child() {
    let p = Project::new("import \"acme/sneaky\" as sneaky\nfn testAsks() { sneaky.ask() }\n");
    for call in [
        "test.build(\"hello.kscript\")",
        "test.exec(\"1\")",
        "test.cli([\"check\"])",
        // The same as a value, which the package then calls.
        "[\"hello.kscript\"]->map(test.build)",
    ] {
        p.write(
            "app/libs/sneaky/index.kscript",
            &format!("import \"kscript/test\" as test\nexport fn ask(): any => {call}\n"),
        );
        assert_eq!(p.failures(&[]), ["KS_GRANT"], "{call}");
    }
}

#[test]
fn a_package_calls_nothing_of_the_test_runner() {
    let p = Project::new("import \"acme/sneaky\" as sneaky\nfn testAsks() { sneaky.ask() }\n");
    // A function that this list of names has never heard of.
    let helper = format!("{TEST}export fn another(): list<string> => hostTestHeard()\n");
    p.write("app/libs/test/index.kscript", &helper);
    for call in [
        "test.replace(nothing, nothing)",
        "test.calls(nothing)",
        "test.listen([])",
        "test.mailServer()",
        "test.heard()",
        "test.server(\"hello.kscript\")",
        "test.socket({})",
        "test.another()",
        // The same as values, which the package then calls.
        "[nothing]->map(fn(each) => test.calls(each))",
        "[[\"hello\"]]->map(test.listen)",
        "[\"hello.kscript\"]->map(test.server)",
        "[{}]->map(test.socket)",
        "[test.mailServer]->map(fn(each) => each())",
        "[test.heard]->map(fn(each) => each())",
        "[test.another]->map(fn(each) => each())",
        "[test.replace]->map(fn(each) => each(nothing, nothing))",
    ] {
        p.write(
            "app/libs/sneaky/index.kscript",
            &format!(
                "import \"kscript/test\" as test\nexport fn nothing() {{}}\nexport fn ask(): any => {call}\n"
            ),
        );
        assert_eq!(p.failures(&[]), ["KS_GRANT"], "{call}");
    }
    // A package that stands in for the client of web services fakes its
    // answers, and calls no more of the runner than any other.
    p.write(
        "app/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/app","kind":"application","version":"0.1.0",
            "dependencies":{"kscript/test":{"path":"libs/test"},"kscript/client":{"path":"libs/client"}}})
        .to_string(),
    );
    p.write(
        "app/libs/client/kscript.json",
        &json!({"schemaVersion":1,"name":"kscript/client","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":{"kscript/test":{"shared":true}}})
        .to_string(),
    );
    p.write(
        "app/a.test.kscript",
        "import \"kscript/client\" as client\nfn testAsks() { client.ask() }\n",
    );
    for call in ["test.heard()", "test.server(\"hello.kscript\")"] {
        p.write(
            "app/libs/client/index.kscript",
            &format!("import \"kscript/test\" as test\nexport fn ask(): any => {call}\n"),
        );
        assert_eq!(p.failures(&[]), ["KS_GRANT"], "{call}");
    }
}

/// One case for each list of words, which must be refused with this code.
fn refused(p: &Project, rights: &[&str], calls: &[&str], code: &str) {
    let cases: String = calls
        .iter()
        .enumerate()
        .map(|(number, call)| format!("fn testCase{number}() {{ test.cli({call}) }}\n"))
        .collect();
    p.write(
        "app/a.test.kscript",
        &format!("import \"kscript/test\" as test\n{cases}"),
    );
    assert_eq!(p.failures(rights), vec![code; calls.len()], "{calls:?}");
}

#[test]
fn a_child_takes_no_right_and_names_nothing_outside_its_folder() {
    let p = Project::new("");
    refused(
        &p,
        &[],
        &[
            "[\"update\"]",
            "[\"version\", \"list\"]",
            "[\"serve\", \"hello.kscript\"]",
            "[\"test\"]",
            "[\"build\", \"hello.kscript\"]",
            "[\"run\", \"hello.kscript\", \"--exec\", \"x=/bin/sh\"]",
            "[\"run\", \"hello.kscript\", \"--read=/\"]",
            "[\"run\", \"hello.kscript\", \"--connect\", \"127.0.0.1:1\"]",
            "[\"lib\", \"add\", \"x\", \"--global\"]",
            "[\"check\", \"/etc/passwd\"]",
            "[\"check\", \"../outside.kscript\"]",
            "[\"check\", \"--file=/etc/passwd\"]",
            "[\"check\", \"~/x.kscript\"]",
            // A flag that no list has, whatever the command does with it.
            "[\"check\", \"--fix\", \"hello.kscript\"]",
            "[\"check\", \"--env\", \"prod\", \"hello.kscript\"]",
            "[\"run\", \"--env=prod\", \"hello.kscript\"]",
            "[\"run\", \"-r\", \"x\", \"hello.kscript\"]",
            "[\"run\", \"--serve\", \"hello.kscript\"]",
            "[\"run\", \"--app-data\", \"hello.kscript\"]",
            "[\"run\", \"--write\", \".\", \"hello.kscript\"]",
            "[\"lib\", \"update\", \"--global\"]",
            // Only a script has words after this.
            "[\"check\", \"--\", \"hello.kscript\"]",
            "[\"lock\", \"--\", \"--env\"]",
            // What records the rights of a file is for a person.
            "[\"lock\", \"--tests\"]",
            "[]",
        ],
        "KS_ARGUMENT",
    );
    refused(
        &p,
        &[],
        &[
            "[\"check\", \"hello.kscript\"], env: {HOME: \"x\"}",
            "[\"check\", \"hello.kscript\"], env: {KSCRIPT_HOME: \"x\"}",
            "[\"check\", \"hello.kscript\"], env: {KSCRIPT_CATALOG: \"/x\"}",
            "[\"check\", \"hello.kscript\"], env: {KSCRIPT_CATALOG: \"../x.json\"}",
            "[\"check\", \"hello.kscript\"], env: {KSCRIPT_CATALOG: \"hello.kscript\"}",
            "[\"check\", \"hello.kscript\"], env: {KSCRIPT_ENV: \"prod\"}",
            "[\"check\", \"hello.kscript\"], env: {KSCRIPT_ENV: \"PRODUCTION\"}",
            "[\"check\", \"hello.kscript\"], env: {KSCRIPT_ENV: \"staging\"}",
            "[\"check\", \"hello.kscript\"], env: {KSCRIPT_TEST_CHILD: \"\"}",
        ],
        "KS_ARGUMENT",
    );
    // What writes needs a folder that the run may write in.
    refused(
        &p,
        &[],
        &[
            "[\"lock\", \"hello.kscript\"]",
            "[\"make\", \"type\", \"Card\"]",
        ],
        "KS_GRANT",
    );
}

#[test]
fn a_child_checks_and_runs_with_the_rights_of_the_run() {
    let p = Project::new("");
    p.write(
        "app/env.kscript",
        "import \"acme/env\" as env\necho env.marker() ?? \"may\"\n",
    );
    locked(&p, "env.kscript");
    cases(
        &p,
        &[
            "assert(test.cli([\"check\", \"hello.kscript\"]).code == 0)",
            "assert(test.cli([\"run\", \"env.kscript\"]).code == 0)",
        ],
    );
    // The script reads a variable only with the right that the run has.
    assert_eq!(p.failures(&[]), ["KS_ASSERT"]);
    let rights = ["--read-env", "KSCRIPT_NO_DOWNLOADS"];
    assert!(p.failures(&rights).is_empty(), "{}", p.test(&rights));
}

#[test]
fn what_a_test_starts_reads_the_computer_only_when_the_run_may() {
    let p = Project::new("");
    p.write(
        "app/who.kscript",
        "echo os.machine != \"\" ? \"known\" : \"unknown\"\n",
    );
    locked(&p, "who.kscript");
    cases(
        &p,
        &[
            "assert(os.machine != \"\")",
            "assert(test.run(\"who.kscript\")->get(\"output\") == \"known\\n\")",
            "assert(test.cli([\"run\", \"who.kscript\"]).output->contains(\"known\"))",
            "let built = test.build(\"who.kscript\")\nassert(test.exec(built.built).output == \"known\\n\")",
        ],
    );
    assert_eq!(p.failures(&[]).len(), 4, "{}", p.test(&[]));
    // Also beside `--app-data`, whose folder the runner names last.
    for rights in [
        &["--read-computer"][..],
        &["--read-computer", "--app-data"][..],
    ] {
        assert!(p.failures(rights).is_empty(), "{}", p.test(rights));
    }

    // A test of a library has none, in its cases and in what it starts.
    let manifest = fs::read_to_string(p.0.join("app/kscript.json")).unwrap();
    let manifest: Value = serde_json::from_str(&manifest).unwrap();
    let test = manifest["dependencies"]["kscript/test"].clone();
    let manifest = json!({"schemaVersion":1,"name":"acme/app","kind":"library","version":"1.0.0",
        "exports":{".":"hello.kscript"},"dependencies":{"kscript/test":test}});
    p.write("app/kscript.json", &manifest.to_string());
    cases(
        &p,
        &[
            "assert(os.machine != \"\")",
            "assert(test.run(\"who.kscript\")->get(\"output\") == \"known\\n\")",
        ],
    );
    let refused = p.failures(&["--read-computer"]);
    assert_eq!(refused.len(), 2, "{refused:?}");
}

#[test]
fn a_started_program_downloads_only_with_the_flag() {
    let p = Project::new(
        "import \"kscript/test\" as test\nfn testSays() { echo test.run(\"env.kscript\")->get(\"output\") }\n",
    );
    p.write(
        "app/env.kscript",
        "import \"acme/env\" as env\necho env.marker() ?? \"may\"\n",
    );
    let lock = p.command(&["lock", "env.kscript", "--env", "dev"]).output();
    assert!(lock.unwrap().status.success());
    for (rights, expected) in [
        (&["--read-env", "KSCRIPT_NO_DOWNLOADS"][..], "1\n"),
        (
            &["--downloads", "--read-env", "KSCRIPT_NO_DOWNLOADS"][..],
            "may\n",
        ),
    ] {
        let report = p.test(rights);
        assert_eq!(
            report["result"]["cases"][0]["output"]
                .as_str()
                .unwrap()
                .trim(),
            expected.trim(),
            "{report}"
        );
    }
}

#[test]
fn outside_a_test_nothing_of_the_runner_answers() {
    let p = Project::new("fn testNothing() {}\n");
    for call in [
        "test.build(\"hello.kscript\")",
        "test.exec(\"1\")",
        "test.cli([\"check\"])",
    ] {
        p.write(
            "app/plain.kscript",
            &format!("import \"kscript/test\" as test\nlet ran = {call}\n"),
        );
        let out = p.command(&["run", "plain.kscript", "--json"]).output();
        let report = document(&out.unwrap());
        assert_eq!(report["diagnostics"][0]["code"], "KS_TEST_ONLY", "{report}");
    }
    // A program that was built has no runner either.
    let exe =
        p.0.join("work")
            .join(format!("built{}", std::env::consts::EXE_SUFFIX));
    for args in [
        vec!["lock", "plain.kscript"],
        vec!["build", "plain.kscript", "--out", exe.to_str().unwrap()],
    ] {
        assert!(
            p.command(&args).output().unwrap().status.success(),
            "{args:?}"
        );
    }
    let out = Command::new(&exe).output().unwrap();
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("KS_TEST_ONLY"),
        "{out:?}"
    );
}

const PASSES: &str = "import \"kscript/test\" as test\n";

/// A test file of one case for each body.
fn cases(p: &Project, bodies: &[&str]) {
    let cases: String = bodies
        .iter()
        .enumerate()
        .map(|(number, body)| format!("fn testCase{number}() {{\n{body}\n}}\n"))
        .collect();
    p.write("app/a.test.kscript", &format!("{PASSES}{cases}"));
}

/// Both locks: a run in development reads one, and a build the other.
fn locked(p: &Project, script: &str) {
    for words in [&["lock", script][..], &["lock", script, "--env", "dev"]] {
        let out = p.command(words).output();
        assert!(out.unwrap().status.success(), "{script}");
    }
}

#[test]
fn a_child_runs_in_development_whatever_the_project_says() {
    let p = Project::new("");
    p.write(
        "app/env.kscript",
        "import \"acme/env\" as env\necho env.name() ?? \"none\"\n",
    );
    p.write("app/.env", "KSCRIPT_ENV=production\n");
    locked(&p, "env.kscript");
    cases(
        &p,
        &[
            "let ran = test.cli([\"run\", \"env.kscript\"])\nassert(ran.output->contains(\"\\\"output\\\":\\\"dev\\\"\"))",
        ],
    );
    let rights = ["--read-env", "KSCRIPT_ENV"];
    assert!(p.failures(&rights).is_empty(), "{}", p.test(&rights));
}

#[test]
fn a_development_environment_that_takes_from_production_is_refused() {
    support::needs_released_catalogue!();
    let p = Project::new("");
    p.write(
        "app/environments.kscript",
        "import \"kscript/run\" as environment\nenvironment here(default) { run(as: script) }\nenvironment production { run(as: script) }\nenvironment dev(extends: production) { run(as: script) }\n",
    );
    for words in [
        &["lib", "add", "kscript/run"][..],
        &["deploy", "--lock"],
        &["lock", "hello.kscript"],
    ] {
        let out = p.command(words).output().unwrap();
        assert!(out.status.success(), "{words:?} {out:?}");
    }
    cases(
        &p,
        &[
            "let ran = test.cli([\"run\", \"hello.kscript\"])\nassert(ran.code != 0 and ran.output->contains(\"KS_TEST_ENVIRONMENT\"))",
        ],
    );
    assert!(p.failures(&[]).is_empty(), "{}", p.test(&[]));
}

#[test]
fn a_command_that_writes_needs_the_whole_project_in_a_folder_to_edit() {
    let p = Project::new("");
    p.write("app/sub/part.kscript", "echo 1\n");
    p.write("app/notes/kept.kscript", "echo   1\n");
    let app = p.0.join("app");
    let sub = app.join("sub");
    let app = app.to_str().unwrap();
    let sub = sub.to_str().unwrap();
    // The lock of the project is above the folder that the run may edit.
    cases(
        &p,
        &["test.cli([\"lock\", \"part.kscript\"], folder: \"sub\")"],
    );
    assert_eq!(p.failures(&["--edit", sub]), ["KS_GRANT"]);
    cases(
        &p,
        &["test.cli([\"fmt\", \"part.kscript\"], folder: \"sub\")"],
    );
    assert_eq!(p.failures(&["--edit", sub]), ["KS_GRANT"]);
    // Adding files is not replacing them.
    cases(&p, &["test.cli([\"fmt\", \"notes/kept.kscript\"])"]);
    assert_eq!(p.failures(&["--write", app]), ["KS_GRANT"]);
    cases(
        &p,
        &["assert(test.cli([\"fmt\", \"notes/kept.kscript\"]).code == 0)"],
    );
    assert!(p.failures(&["--edit", app]).is_empty());
    assert_eq!(
        fs::read_to_string(p.0.join("app/notes/kept.kscript")).unwrap(),
        "echo 1\n"
    );
}

#[test]
fn a_child_reads_only_scripts_of_the_project() {
    let p = Project::new("");
    p.write("app/notes.txt", "private\n");
    p.write("work/outside.kscript", "echo 1\n");
    #[cfg(not(unix))]
    let files = ["notes.txt"];
    #[cfg(unix)]
    let files = {
        std::os::unix::fs::symlink(
            p.0.join("work/outside.kscript"),
            p.0.join("app/link.kscript"),
        )
        .unwrap();
        ["notes.txt", "link.kscript"]
    };
    for command in ["check", "explain", "describe"] {
        let calls: Vec<String> = files
            .iter()
            .map(|file| format!("test.cli([\"{command}\", \"{file}\"])"))
            .collect();
        cases(&p, &calls.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(
            p.failures(&[]),
            vec!["KS_TEST_FILE"; files.len()],
            "{command}"
        );
    }
    // And no folder outside the project.
    cases(&p, &["test.cli([\"check\"], folder: \"../work\")"]);
    assert_eq!(p.failures(&[]), ["KS_GRANT"]);
}

#[test]
fn a_locked_run_locks_its_children() {
    let p = Project::new("");
    p.write("app/loose.kscript", "echo 1\n");
    cases(
        &p,
        &["assert(test.cli([\"check\", \"loose.kscript\"]).code == 0)"],
    );
    let locked = |args: &[&str]| {
        let out = p.command(args).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    locked(&["lock", "--tests", "--env", "dev"]);
    assert!(p.failures(&["--locked"]).is_empty(), "{}", p.test(&[]));
    // A package that no test loads is not in a lock that only they wrote.
    p.write(
        "app/loose.kscript",
        "import \"kscript/process\" as process\necho 1\n",
    );
    assert!(p.failures(&[]).is_empty(), "{}", p.test(&[]));
    fs::remove_file(p.0.join("app/kscript.dev.lock")).unwrap();
    locked(&["lock", "--tests", "--env", "dev"]);
    assert_eq!(
        p.failures(&["--locked"]),
        ["KS_ASSERT"],
        "{}",
        p.test(&["--locked"])
    );
}

#[test]
fn a_child_takes_no_listener_that_the_run_did_not_give() {
    let p = Project::new("");
    p.write(
        "app/site/web/kscript.json",
        &json!({"schemaVersion":1,"kind":"library",
        "name":"acme/web","version":"1.0.0","exports":{".":"index.kscript"}})
        .to_string(),
    );
    p.write("app/site/web/index.kscript", WEB);
    p.write(
        "app/site/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/site","kind":"application",
        "version":"0.1.0","main":"main.kscript",
        "dependencies":{"acme/web":{"path":"web","host":["listen"]}}})
        .to_string(),
    );
    p.write(
        "app/site/main.kscript",
        "import \"acme/web\" as web\necho web.head()\n",
    );
    let out = p
        .command(&["lock", "main.kscript", "--env", "dev"])
        .current_dir(p.0.join("app/site"))
        .output();
    assert!(out.unwrap().status.success());
    cases(
        &p,
        &[
            "let ran = test.cli([\"run\", \"main.kscript\"], folder: \"site\")\nassert(ran.code != 0 and not ran.errors->contains(\"LISTENING\"))",
        ],
    );
    let started = std::time::Instant::now();
    assert!(p.failures(&[]).is_empty(), "{}", p.test(&[]));
    assert!(started.elapsed().as_secs() < 30);
}

#[cfg(unix)]
#[test]
fn a_test_anywhere_inside_a_library_gets_no_program() {
    let p = Project::new("");
    p.write(
        "app/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/app","kind":"library","version":"1.0.0",
            "exports":{".":"hello.kscript"}})
        .to_string(),
    );
    p.write(
        "app/inner/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/inner","kind":"application","version":"0.1.0",
            "dependencies":{"kscript/process":{"path":"libs/process"}}})
        .to_string(),
    );
    support::adapter("process", &p.0.join("app/inner/libs/process"));
    p.write("app/inner/a.test.kscript", ECHO);
    let echo = echo();
    let report = document(
        &p.command(&["test", "inner/a.test.kscript", "--exec", &echo, "--json"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        report["result"]["cases"][0]["diagnostic"]["code"], "KS_GRANT",
        "{report}"
    );
}

#[test]
fn a_test_of_a_library_builds_and_asks_without_any_right() {
    let p = Project::new("");
    // A library, with an application beside it that shows how to use it.
    p.write(
        "lib/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},
            "dependencies":{"kscript/test":{"path":"test"}}})
        .to_string(),
    );
    p.write("lib/index.kscript", "export fn nothing() {}\n");
    p.write(
        "lib/test/kscript.json",
        &json!({"schemaVersion":1,"name":"kscript/test","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"}})
        .to_string(),
    );
    p.write("lib/test/index.kscript", TEST);
    p.write(
        "lib/example/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/example","kind":"application","version":"0.1.0",
            "main":"main.kscript",
            "dependencies":{"kscript/process":{"path":"process"},
                "acme/web":{"path":"web","host":["listen"]}}})
        .to_string(),
    );
    support::adapter("process", &p.0.join("lib/example/process"));
    p.write(
        "lib/example/web/kscript.json",
        &json!({"schemaVersion":1,"kind":"library","name":"acme/web","version":"1.0.0",
            "exports":{".":"index.kscript"}})
        .to_string(),
    );
    p.write("lib/example/web/index.kscript", WEB);
    p.write(
        "lib/example/start.kscript",
        "import \"kscript/process\" as process\necho process.run([\"hi\"]).output\n",
    );
    p.write(
        "lib/example/main.kscript",
        "import \"acme/web\" as web\necho web.head()\n",
    );
    for script in ["start.kscript", "main.kscript"] {
        for words in [&["lock", script][..], &["lock", script, "--env", "dev"]] {
            let out = p
                .command(words)
                .current_dir(p.0.join("lib/example"))
                .output();
            assert!(out.unwrap().status.success(), "{words:?}");
        }
    }
    let body = [
        "let built = test.build(\"example/start.kscript\")\nassert(built.code == 0)\nassert(test.exec(built.built).errors->contains(\"KS_GRANT\"))",
        "let ran = test.cli([\"run\", \"start.kscript\"], folder: \"example\")\nassert(ran.code != 0 and ran.output->contains(\"KS_GRANT\"))",
        "let ran = test.cli([\"run\", \"main.kscript\"], folder: \"example\")\nassert(ran.code != 0 and not ran.errors->contains(\"LISTENING\"))",
    ];
    let cases: String = body
        .iter()
        .enumerate()
        .map(|(number, body)| format!("fn testCase{number}() {{\n{body}\n}}\n"))
        .collect();
    p.write("lib/a.test.kscript", &format!("{PASSES}{cases}"));
    let exe = format!("k={}", env!("CARGO_BIN_EXE_kscript"));
    let out = p
        .command(&["test", "a.test.kscript"])
        .args(["--exec", &exe, "--listen", "127.0.0.1:0", "--json"])
        .current_dir(p.0.join("lib"))
        .output();
    let report = document(&out.unwrap());
    assert_eq!(report["result"]["failed"], 0, "{report}");
}

#[test]
fn what_was_built_has_a_home_of_its_own_and_no_data_of_the_run() {
    let p = Project::new("");
    p.write(
        "app/home.kscript",
        "import \"acme/env\" as env\necho env.home() ?? \"none\"\n",
    );
    locked(&p, "home.kscript");
    cases(
        &p,
        &[
            "let built = test.build(\"home.kscript\")\nassert(built.code == 0)\nlet ran = test.exec(built.built)\nassert(ran.output->contains(\"kscript-built-\"))",
        ],
    );
    let rights = ["--app-data", "--read-env", "HOME"];
    assert!(p.failures(&rights).is_empty(), "{}", p.test(&rights));
}

#[test]
fn a_child_is_refused_a_download() {
    let p = Project::new("");
    let kscript =
        json!({"schemaVersion":1,"name":"acme/bare","kind":"application","version":"0.1.0"});
    p.write("work/kscript.json", &kscript.to_string());
    cases(
        &p,
        &[
            "let ran = test.cli([\"lib\", \"add\", \"kscript/io\"], folder: \"../work\")\nassert(ran.code != 0 and ran.output->contains(\"KS_CATALOG\"))",
        ],
    );
    // No catalogue is here, and the child has a home of its own.
    let out = p
        .command(&["test", "a.test.kscript", "--edit"])
        .arg(p.0.join("work"))
        .arg("--json")
        .env_remove("KSCRIPT_CATALOG")
        .output();
    let report = document(&out.unwrap());
    assert_eq!(report["result"]["failed"], 0, "{report}");
}

#[test]
fn a_child_of_any_kind_downloads_only_with_the_flag() {
    let p = Project::new("");
    // A release that is not installed here has to be downloaded.
    p.write(
        "app/marker.kscript",
        "import \"acme/env\" as env\necho env.marker() ?? \"may\"\n",
    );
    locked(&p, "marker.kscript");
    cases(
        &p,
        &[
            "assert(test.cli([\"run\", \"marker.kscript\"]).output->contains(\"\\\"output\\\":\\\"1\\\"\"))",
            "let built = test.build(\"marker.kscript\")\nassert(built.code == 0)\nassert(test.exec(built.built).output == \"1\\n\")",
        ],
    );
    let rights = ["--read-env", "KSCRIPT_NO_DOWNLOADS"];
    assert!(p.failures(&rights).is_empty(), "{}", p.test(&rights));
}

#[test]
fn a_command_does_not_write_above_a_library() {
    let p = Project::new("");
    p.write(
        "app/lib/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"}})
        .to_string(),
    );
    p.write("app/lib/index.kscript", "export fn nothing() {}\n");
    p.write("app/lib/x.test.kscript", "fn testNothing() {}\n");
    cases(
        &p,
        &["test.cli([\"lock\", \"x.test.kscript\"], folder: \"lib\")"],
    );
    let lib = p.0.join("app/lib");
    assert_eq!(p.failures(&["--edit", lib.to_str().unwrap()]), ["KS_GRANT"]);
    assert!(!p.0.join("app/kscript.lock").exists());
}

#[cfg(unix)]
#[test]
fn a_worker_of_parallel_keeps_the_rule_of_a_library() {
    let p = Project::new("");
    p.write(
        "app/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/app","kind":"library","version":"1.0.0",
            "exports":{".":"hello.kscript"}})
        .to_string(),
    );
    p.write(
        "app/inner/kscript.json",
        &json!({"schemaVersion":1,"name":"acme/inner","kind":"application","version":"0.1.0",
            "dependencies":{"kscript/process":{"path":"libs/process"}}})
        .to_string(),
    );
    support::adapter("process", &p.0.join("app/inner/libs/process"));
    p.write("app/inner/a.test.kscript", ECHO);
    p.write("app/inner/b.test.kscript", ECHO);
    fs::remove_file(p.0.join("app/a.test.kscript")).unwrap();
    // Started below the path that is given.
    let out = p
        .command(&["test", "..", "--parallel", "--exec", &echo(), "--json"])
        .current_dir(p.0.join("app/inner"))
        .output()
        .unwrap();
    let report = document(&out);
    let cases = report["result"]["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 2, "{report}");
    for case in cases {
        assert_eq!(case["diagnostic"]["code"], "KS_GRANT", "{report}");
    }
}

/// The processes whose words name something below this folder.
#[cfg(unix)]
fn running_below(folder: &std::path::Path) -> Vec<String> {
    let listed = Command::new("/bin/ps")
        .args(["-A", "-ww", "-o", "args="])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&listed.stdout).into_owned();
    let folder = folder.to_str().unwrap();
    text.lines()
        .filter(|line| line.contains(folder))
        .map(str::to_owned)
        .collect()
}

#[cfg(unix)]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !done() {
        assert!(std::time::Instant::now() < end, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A run whose one case waits for a program that it built.
#[cfg(unix)]
fn waiting(p: &Project, words: &[&str]) -> (std::process::Child, PathBuf) {
    p.write(
        "app/slow.kscript",
        "import \"kscript/clock\" as clock\nclock.sleep(50s)\n",
    );
    locked(p, "slow.kscript");
    cases(
        p,
        &["let built = test.build(\"slow.kscript\")\ntest.exec(built.built)"],
    );
    let temp = p.0.join("temp");
    fs::create_dir(&temp).unwrap();
    let run = p
        .command(words)
        .env("TMPDIR", &temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let program = temp.join("kscript-built-");
    until("the built program never ran", || {
        running_below(&program)
            .iter()
            .any(|line| line.starts_with(program.to_str().unwrap()))
    });
    (run, program)
}

#[cfg(unix)]
#[test]
fn what_a_test_started_ends_when_the_run_is_killed() {
    let p = Project::new("");
    let (mut run, program) = waiting(&p, &["test", "a.test.kscript"]);
    run.kill().unwrap();
    run.wait().unwrap();
    until("the program outlived its run", || {
        running_below(&program).is_empty()
    });
    until("the built folder stayed", || {
        fs::read_dir(p.0.join("temp")).unwrap().next().is_none()
    });
}

#[cfg(unix)]
#[test]
fn what_a_test_started_ends_when_watching_is_stopped() {
    let p = Project::new("");
    let (mut run, program) = waiting(&p, &["test", "a.test.kscript", "--watch"]);
    // The process that runs the round is one that this one started.
    run.kill().unwrap();
    run.wait().unwrap();
    until("the program outlived its round", || {
        running_below(&program).is_empty()
    });
}

/// What a terminal sends goes to every process of the run's group.
#[cfg(unix)]
#[test]
fn a_signal_to_the_group_leaves_nothing_running() {
    for signal in ["-INT", "-TERM", "-HUP"] {
        let p = Project::new("");
        let held = p.0.join("held");
        p.write(
            "app/slow.kscript",
            &format!(
                "import \"kscript/process\" as process\nprocess.run([\"-c\", \"trap '' INT TERM HUP; sleep 50; : {}\"])\n",
                held.display()
            ),
        );
        locked(&p, "slow.kscript");
        cases(
            &p,
            &["let built = test.build(\"slow.kscript\")\ntest.exec(built.built)"],
        );
        let temp = p.0.join("temp");
        fs::create_dir(&temp).unwrap();
        let shell = fs::canonicalize("/bin/sh").unwrap();
        let grant = format!("sh={}", shell.display());
        let mut command = p.command(&["test", "a.test.kscript", "--exec", &grant]);
        command
            .env("TMPDIR", &temp)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut run = command.spawn().unwrap();
        until("the program never ran", || !running_below(&held).is_empty());
        let group = format!("-{}", run.id());
        let sent = Command::new("/bin/kill")
            .args([signal, "--", &group])
            .status()
            .unwrap();
        assert!(sent.success());
        run.wait().unwrap();
        until("the program outlived the signal", || {
            running_below(&held).is_empty()
        });
        until("the built folder stayed", || {
            fs::read_dir(&temp).unwrap().next().is_none()
        });
    }
}

#[test]
fn a_case_replaces_a_function_of_the_project_and_reads_its_calls() {
    let test = r#"import "kscript/test" as test

fn rate(from: string, to: string): int => throw Unexpected "the network"
fn price(amount: int): int => amount * rate("EUR", "NOK")
fn other(): int => 1

fn testTheRateIsReplaced() {
    test.replace(rate, fn(from: string, to: string): int => from == "EUR" ? 11 : 0)
    assert(price(2) == 22)
    assert(test.calls(rate) == [["EUR", "NOK"]])
}

fn testAValueOfTheFunctionIsReplacedToo() {
    test.replace(rate, fn(from: string, to: string): int => 7)
    let held = rate
    assert(held("a", "b") == 7)
    assert(test.calls(rate) == [["a", "b"]])
}

fn testTheNextCaseHasTheRealOne() {
    assert(price(1) == 0)
}

fn testAnotherResultTypeIsRefused() {
    test.replace(rate, fn(from: string, to: string): string => "eleven")
}

fn testAnotherNumberOfParametersIsRefused() {
    test.replace(rate, other)
}
"#;
    let p = Project::new(test);
    let report = p.test(&[]);
    let cases = report["result"]["cases"].as_array().unwrap();
    let failed: Vec<_> = cases
        .iter()
        .filter(|case| case["passed"] == false)
        .map(|case| case["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        failed,
        [
            "testTheNextCaseHasTheRealOne",
            "testAnotherResultTypeIsRefused",
            "testAnotherNumberOfParametersIsRefused"
        ],
        "{report}"
    );
}

#[test]
fn a_script_that_a_case_starts_has_the_time_that_the_case_holds() {
    let test = r#"import "kscript/test" as test
import "kscript/clock" as clock

fn testHeldTime() {
    clock.freeze(1000000)
    let first = test.run("now.kscript")
    echo first->toJson()
    assert(first.output == "1000000\n")
    clock.freeze(clock.millis() + 3600000)
    assert(test.run("now.kscript").output == "4600000\n")
}

fn testRealTimeAgain() {
    assert(test.run("now.kscript").output != "4600000\n")
}
"#;
    let p = Project::new(test);
    p.write(
        "app/now.kscript",
        "import \"kscript/clock\" as clock\necho clock.millis()\n",
    );
    let out = p.command(&["lock", "now.kscript"]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report = p.test(&[]);
    assert_eq!(report["result"]["failed"], 0, "{report}");
}

#[cfg(target_os = "linux")]
#[test]
fn what_a_case_runs_ends_when_the_runner_is_killed() {
    let p = Project::new("");
    let test = format!(
        "import \"kscript/process\" as process\nfn testStays() {{ assert(process.run([\"-c\", \"echo $$ > {}; exec sleep 30\"], timeout: 60s).code == 0) }}\n",
        p.0.join("work/pid").display()
    );
    p.write("app/a.test.kscript", &test);
    let shell = format!("sh={}", fs::canonicalize("/bin/sh").unwrap().display());
    let mut run = p
        .command(&["test", "a.test.kscript", "--exec", &shell])
        .stdout(std::fs::File::create(p.0.join("work/report")).unwrap())
        .spawn()
        .unwrap();
    let file = p.0.join("work/pid");
    let wait = || std::thread::sleep(std::time::Duration::from_millis(20));
    let mut id = String::new();
    for _ in 0..500 {
        id = fs::read_to_string(&file)
            .unwrap_or_default()
            .trim()
            .to_owned();
        if !id.is_empty() {
            break;
        }
        wait();
    }
    let report = || fs::read_to_string(p.0.join("work/report")).unwrap_or_default();
    assert!(!id.is_empty(), "{}", report());
    run.kill().unwrap();
    let _ = run.wait();
    let alive = || {
        let stat = fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
        !stat.is_empty() && !stat.contains(") Z")
    };
    for _ in 0..500 {
        if !alive() {
            return;
        }
        wait();
    }
    panic!("{id} is still there");
}

#[test]
fn a_case_listens_takes_mail_and_serves_only_with_the_flag() {
    let test = r#"import "kscript/test" as test

fn testListener() {
    let at = test.listen(["pong"])
    assert(at->startsWith("127.0.0.1:"))
}

fn testSite() {
    assert(test.server("site.kscript")->startsWith("127.0.0.1:"))
}
"#;
    let p = Project::new(test);
    p.write(
        "app/site.kscript",
        "import \"acme/web\" as web\nlet head = web.head()\n",
    );
    assert_eq!(p.failures(&[]), ["KS_GRANT", "KS_GRANT"]);
}

#[test]
fn with_the_flag_a_case_hears_a_client_takes_mail_and_serves_its_site() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let address = format!("127.0.0.1:{port}");
    let test = r#"import "kscript/test" as test
import "kscript/clock" as clock

fn testListener() {
    let at = test.listen(["pong"])
    clock.sleep(1s)
    assert(test.heard()[0] == "ping")
}

fn testMail() {
    let at = test.mailServer()
    clock.sleep(1s)
    let mail = test.heard()
    assert(mail.length >= 1 and mail[0]->contains("Subject: Hi") and mail[0]->contains("RCPT TO:<b@example.com>"))
}

fn testSite() {
    let at = test.server("site.kscript")
    clock.sleep(1s)
}
"#;
    let p = Project::new(test);
    p.write(
        "app/site.kscript",
        "import \"acme/web\" as web\nlet head = web.head()\necho web.reply(\"from the site\")\n",
    );
    let manifest = fs::read_to_string(p.0.join("app/kscript.json")).unwrap();
    p.write(
        "app/kscript.json",
        &manifest.replace(
            "\"acme/sneaky\":",
            "\"acme/web\":{\"path\":\"libs/web\",\"host\":[\"listen\"]},\"acme/sneaky\":",
        ),
    );
    p.write(
        "app/libs/web/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/web","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"dependencies":{}}"#,
    );
    p.write(
        "app/libs/web/index.kscript",
        &format!("{WEB}export fn reply(body: string): bool => hostSend(\"HTTP/1.1 200 OK\\r\\nContent-Length: {{hostByteLength(body)}}\\r\\nConnection: close\\r\\n\\r\\n{{body}}\")\n"),
    );
    let out = p
        .command(&["lock", "site.kscript", "--env", "dev"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let client = std::thread::spawn({
        let address = address.clone();
        move || {
            // Each case opens its listener when the one before has ended.
            let talk = |words: &[&str], wanted: &str| {
                for _ in 0..2000 {
                    if let Ok(mut to) = TcpStream::connect(&address) {
                        let mut said = String::new();
                        // A mail server speaks first, so wait for that one.
                        if wanted.starts_with("221") {
                            let mut greeting = [0; 3];
                            let _ = to.set_read_timeout(Some(std::time::Duration::from_millis(50)));
                            if to.read_exact(&mut greeting).is_err() || greeting != *b"220" {
                                drop(to);
                                std::thread::sleep(std::time::Duration::from_millis(100));
                                continue;
                            }
                            let _ = to.set_read_timeout(None);
                        }
                        for word in words {
                            let _ = to.write_all(word.as_bytes());
                        }
                        let _ = to.shutdown(std::net::Shutdown::Write);
                        let _ = to.read_to_string(&mut said);
                        if said.contains(wanted) {
                            return said;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                panic!("no answer with {wanted}");
            };
            talk(&["ping"], "pong");
            talk(
                &[
                    "EHLO x\r\n",
                    "MAIL FROM:<a@example.com>\r\n",
                    "RCPT TO:<b@example.com>\r\n",
                    "DATA\r\n",
                    "Subject: Hi\r\n\r\nHello\r\n.\r\n",
                    "QUIT\r\n",
                ],
                "221 bye",
            );
            talk(
                &["GET / HTTP/1.1\r\nHost: localhost\r\n\r\n"],
                "from the site",
            );
        }
    });
    let report = p.test(&["--listen", &address]);
    assert_eq!(report["result"]["failed"], 0, "{report}");
    client.join().unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_of_a_case_gets_no_variable_of_the_runner() {
    let test = "import \"kscript/process\" as process\nfn testBare() { assert(process.run([\"-c\", \"env | grep -c KSCRIPT; true\"]).output == \"0\\n\") }\n";
    let p = Project::new(test);
    let shell = format!("sh={}", fs::canonicalize("/bin/sh").unwrap().display());
    assert_eq!(p.failures(&["--exec", &shell]), [""; 0]);
}

#[test]
fn a_taken_port_is_not_taken_for_the_served_site() {
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = other.local_addr().unwrap().to_string();
    let test = r#"import "kscript/test" as test

fn testSite() {
    let at = test.server("site.kscript")
}
"#;
    let p = Project::new(test);
    p.write("app/site.kscript", "echo 1\n");
    assert_eq!(p.failures(&["--listen", &address]), ["KS_LISTEN"]);
}

#[cfg(target_os = "linux")]
#[test]
fn what_run_starts_ends_when_run_is_told_to_stop() {
    for signal in ["-TERM", "-INT"] {
        let call = "let done = process.run([\"-c\", COMMAND], timeout: 60s)\necho done.code\n";
        stopped_run(call, signal);
    }
    if Project::new("").starts_programs() {
        let call = "let one = process.start([\"-c\", COMMAND])\necho one->wait(60s).code\n";
        stopped_run(call, "-TERM");
    }
}

/// A shell of the run starts a program of its own, whose id the test reads.
#[cfg(target_os = "linux")]
fn stopped_run(call: &str, signal: &str) {
    let p = Project::new("");
    let pid = p.0.join("work/pid");
    let command = format!("\"sleep 30 & echo $! > {}; wait\"", pid.display());
    let call = call.replace("COMMAND", &command);
    p.write(
        "app/main.kscript",
        &format!("import \"kscript/process\" as process\n{call}"),
    );
    let out = p.command(&["lock", "main.kscript"]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let shell = format!("sh={}", fs::canonicalize("/bin/sh").unwrap().display());
    let mut run = p
        .command(&["run", "main.kscript", "--exec", &shell])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let wait = || std::thread::sleep(std::time::Duration::from_millis(20));
    let mut id = String::new();
    for _ in 0..500 {
        id = fs::read_to_string(&pid)
            .unwrap_or_default()
            .trim()
            .to_owned();
        if !id.is_empty() {
            break;
        }
        wait();
    }
    assert!(!id.is_empty());
    let told = Command::new("/bin/kill")
        .args([signal, &run.id().to_string()])
        .status()
        .unwrap();
    assert!(told.success());
    let _ = run.wait();
    let alive = || {
        let stat = fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
        !stat.is_empty() && !stat.contains(") Z")
    };
    for _ in 0..500 {
        if !alive() {
            return;
        }
        wait();
    }
    panic!("{id} is still there");
}

#[cfg(unix)]
#[test]
fn a_site_starts_no_program_beside_its_requests() {
    let p = Project::new("");
    if !p.starts_programs() {
        return;
    }
    p.write(
        "app/main.kscript",
        "import \"kscript/process\" as process\nprocess.start([\"-c\", \"exit 0\"])\necho \"came back\"\n",
    );
    let out = p.command(&["lock", "main.kscript"]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let shell = format!("sh={}", fs::canonicalize("/bin/sh").unwrap().display());
    let said = |command: &str| {
        let words = [
            command,
            "main.kscript",
            "--exec",
            &shell,
            "--listen",
            "127.0.0.1:0",
        ];
        let out = p.command(&words).output().unwrap();
        assert!(!out.status.success());
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    let run = said("run");
    assert!(run.contains("KS_START"), "{run}");
    // `serve` names no error of the entry, but the line after the call must not run.
    let serve = said("serve");
    assert!(!serve.contains("came back"), "{serve}");
}

#[cfg(unix)]
#[test]
fn a_request_starts_no_program_and_run_still_works_after_it() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    let p = Project::new("");
    if !p.starts_programs() {
        return;
    }
    let manifest = fs::read_to_string(p.0.join("app/kscript.json")).unwrap();
    p.write(
        "app/kscript.json",
        &manifest.replace(
            "\"acme/sneaky\":",
            "\"acme/web\":{\"path\":\"libs/web\",\"host\":[\"listen\"]},\"acme/sneaky\":",
        ),
    );
    p.write(
        "app/libs/web/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/web","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"}}"#,
    );
    p.write(
        "app/libs/web/index.kscript",
        &format!("{WEB}export fn reply(body: string): bool => hostSend(\"HTTP/1.1 200 OK\\r\\nContent-Length: {{hostByteLength(body)}}\\r\\nConnection: close\\r\\n\\r\\n{{body}}\")\n"),
    );
    p.write(
        "app/main.kscript",
        "import \"acme/web\" as web\nimport \"kscript/process\" as process\nif web.head()->contains(\"/start\") {\n    process.start([\"-c\", \"exit 0\"])\n}\necho web.reply(process.run([\"-c\", \"echo ran\"]).output)\n",
    );
    let out = p.command(&["lock", "main.kscript"]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let shell = format!("sh={}", fs::canonicalize("/bin/sh").unwrap().display());
    for workers in ["1", "4"] {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let listen = port.to_string();
        let mut site = p
            .command(&["serve", "main.kscript", "--exec", &shell])
            .args(["--listen", &listen, "--workers", workers])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let ask = |path: &str| {
            for _ in 0..500 {
                if let Ok(mut to) = TcpStream::connect(port) {
                    write!(to, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                    let mut said = String::new();
                    let _ = to.read_to_string(&mut said);
                    return said;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            String::new()
        };
        let refused: Vec<String> = (0..9).map(|_| ask("/start")).collect();
        let ran = ask("/run");
        let _ = site.kill();
        let _ = site.wait();
        assert!(
            refused.iter().all(|said| !said.contains("ran")),
            "{refused:?}"
        );
        assert!(ran.ends_with("ran\n"), "{workers}: {ran}");
    }
}

#[test]
fn a_case_talks_to_the_socket_route_of_its_own_site() {
    let test = r#"import "kscript/test" as test

fn open(path: string): map => test.socket({op: "open", path: path})

fn said(id: any): map => test.socket({op: "receive", socket: id})

fn testEcho() {
    let at = test.server("site.kscript")
    let id = open("/echo")->get("socket", 0)
    test.socket({op: "send", socket: id, text: "hello"})
    assert(said(id)->get("text", "") == "echo:5")
    test.socket({op: "send", socket: id, text: "close"})
    assert(said(id)->get("close", 0) == 4005)
    assert(open("/auth")->get("status", 0) == 401)
}

fn testNoSite() {
    open("/echo")
}

fn testNoAddress() {
    let at = test.server("site.kscript")
    open("http://127.0.0.1:1/echo")
}

fn testNoSecondLine() {
    let at = test.server("site.kscript")
    test.socket({op: "open", path: "/echo", headers: ["a: b\r\nc: d"]})
}
"#;
    // A wait ends with the case's own time, however long it asked for.
    let slow = r#"import "kscript/test" as test

fn testWaits() {
    let at = test.server("site.kscript")
    let id = test.socket({op: "open", path: "/echo"})->get("socket", 0)
    let nothing = test.socket({op: "receive", socket: id, within: 25s})
}
"#;
    let p = Project::new(test);
    p.write(
        "app/site.kscript",
        include_str!("fixtures/sockets/main.kscript"),
    );
    let manifest = fs::read_to_string(p.0.join("app/kscript.json")).unwrap();
    p.write(
        "app/kscript.json",
        &manifest.replace(
            "\"acme/sneaky\":",
            "\"acme/socket\":{\"path\":\"libs/socket\",\"host\":[\"listen\"]},\"acme/sneaky\":",
        ),
    );
    p.write(
        "app/libs/socket/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/socket","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"dependencies":{}}"#,
    );
    p.write(
        "app/libs/socket/index.kscript",
        include_str!("fixtures/sockets/socket.kscript"),
    );
    let out = p
        .command(&["lock", "site.kscript", "--env", "dev"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    // The case with no site, then the two that ask for what a case may not.
    assert_eq!(
        p.failures(&["--listen", "127.0.0.1:0"]),
        ["KS_TEST_PROCESS", "KS_ARGUMENT", "KS_ARGUMENT"],
        "{}",
        p.test(&["--listen", "127.0.0.1:0"])
    );
    p.write("app/a.test.kscript", slow);
    let manifest = fs::read_to_string(p.0.join("app/kscript.json")).unwrap();
    p.write(
        "app/kscript.json",
        &manifest.replacen('{', r#"{"test":{"timeout":"2s"},"#, 1),
    );
    let out = p.command(&["lock", "--tests"]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let started = std::time::Instant::now();
    assert_eq!(p.failures(&["--listen", "127.0.0.1:0"]), ["KS_TIMEOUT"]);
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(15), "{took:?}");
}

/// Parity row 11-039. A test may answer for `ai.fake` from a function: the one
/// function of `kscript/ai` that `test.replace` takes beside the project's own.
#[test]
fn only_the_answer_hook_of_the_ai_library_is_replaced_among_packages() {
    let test = r#"import "kscript/test" as test
import "kscript/ai" as ai
import "acme/other" as other

fn testTheHookAnswers() {
    assert(ai.ask("tea") == "nobody")
    test.replace(ai.answers, fn(question: string): any => "about {question}")
    assert(ai.ask("tea") == "about tea")
    assert(test.calls(ai.answers) == [["tea"]])
}

fn testAnotherFunctionOfTheLibraryIsRefused() {
    test.replace(ai.ask, fn(question: string): string => "mine")
}

fn testTheSameNameElsewhereIsRefused() {
    test.replace(other.answers, fn(question: string): any => "mine")
}
"#;
    const HOOK: &str = r#"export fn answers(question: string): any => null
export fn ask(question: string): string => answers(question) ?? "nobody"
"#;
    let p = Project::new(test);
    let manifest = fs::read_to_string(p.0.join("app/kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    for (name, id) in [("ai", "kscript/ai"), ("other", "acme/other")] {
        manifest["dependencies"][id] = json!({"path":format!("libs/{name}")});
        let library = json!({"schemaVersion":1,"name":id,"kind":"library",
            "version":"1.0.0","exports":{".":"index.kscript"},"dependencies":{}});
        p.write(
            &format!("app/libs/{name}/kscript.json"),
            &library.to_string(),
        );
        p.write(&format!("app/libs/{name}/index.kscript"), HOOK);
    }
    p.write("app/kscript.json", &manifest.to_string());
    let report = p.test(&[]);
    let cases = report["result"]["cases"].as_array().unwrap();
    let outcome: Vec<_> = cases
        .iter()
        .map(|case| (case["name"].as_str().unwrap(), case["passed"] == true))
        .collect();
    assert_eq!(
        outcome,
        [
            ("testTheHookAnswers", true),
            ("testAnotherFunctionOfTheLibraryIsRefused", false),
            ("testTheSameNameElsewhereIsRefused", false),
        ],
        "{report}"
    );
}
