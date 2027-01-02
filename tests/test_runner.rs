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

#[test]
fn exact_test_filter_does_not_run_siblings_or_pass_an_unknown_name() {
    let root = std::env::temp_dir().join(format!("ks-test-filter-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("file.test.kscript"),
        "fn testOne() { echo 1 }\nfn testOneMore() { assert(false) }",
    )
    .unwrap();
    for (filter, expected) in [("testOne", 0), ("testOneMore", 1), ("testMissing", 1)] {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&root)
            .env_remove("KSCRIPT_ENV")
            .args(["test", "file.test.kscript", "--filter", filter, "--json"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected));
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        let cases = result["result"]["cases"].as_array().unwrap();
        if filter == "testMissing" {
            assert!(cases.is_empty());
        } else {
            assert_eq!(cases.len(), 1);
            assert_eq!(cases[0]["name"], filter);
        }
    }
    fs::remove_dir_all(root).unwrap();
}

/// A project with its own place for what the runner remembers.
struct Project(std::path::PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-runner-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("home")).unwrap();
        let project = Self(root);
        project.write(
            "kscript.json",
            r#"{"schemaVersion":1,"name":"acme/t","kind":"application","version":"0.1.0","dependencies":{}}"#,
        );
        project
    }

    /// The folder as a person types it.
    fn typed(&self) -> String {
        let path = self.0.to_str().unwrap();
        path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
    }

    fn write(&self, file: &str, source: &str) {
        fs::write(self.0.join(file), source).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .arg("test")
            .args(args)
            .arg("--json");
        command
    }

    fn test(&self, args: &[&str]) -> Value {
        let out = self.command(args).output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"))
    }

    fn names(&self, args: &[&str]) -> Vec<String> {
        let report = self.test(args);
        let cases = report["result"]["cases"].as_array();
        cases
            .unwrap_or_else(|| panic!("{report}"))
            .iter()
            .map(|case| case["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const TABLE: &str = r#"struct Shop { name: string }
struct Trim { name: string, input: string, want: string }

fn beforeEach(): Shop => Shop(name: "Corner")

fn trims(): list<Trim> => [
    Trim(name: "leading", input: "  a", want: "a"),
    Trim(name: "tail", input: "a  ", want: "b"),
]

/// The shop has its name before each test.
fn testName(shop: Shop) { assert(shop.name == "Corner") }

@cases(trims)
fn testTrims(row: Trim) { assert(row.input->trim() == row.want) }

fn testPlain() {}
"#;

#[test]
fn each_row_of_a_table_is_a_test_and_setup_gives_its_value() {
    let p = Project::new("table");
    p.write("a.test.kscript", TABLE);
    let report = p.test(&[]);
    let cases = report["result"]["cases"].as_array().unwrap();
    let results: Vec<_> = cases
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["passed"] == true))
        .collect();
    assert_eq!(
        results,
        [
            ("testName", true),
            ("testTrims[leading]", true),
            ("testTrims[tail]", false),
            ("testPlain", true),
        ],
        "{report}"
    );
    assert_eq!(cases[2]["diagnostic"]["code"], "KS_ASSERT");
    assert_eq!(
        p.names(&["--filter", "testTrims[tail]"]),
        ["testTrims[tail]"]
    );
    assert_eq!(
        p.names(&["--filter", "testTrims"]),
        ["testTrims[leading]", "testTrims[tail]"]
    );
    // Part of a name, of a row or of the sentence above a test.
    assert_eq!(p.names(&["--filter", "Plai"]), ["testPlain"]);
    assert_eq!(p.names(&["--filter", "lead"]), ["testTrims[leading]"]);
    assert_eq!(p.names(&["--filter", "has its name"]), ["testName"]);
}

#[test]
fn a_sentence_above_a_table_names_its_row() {
    let p = Project::new("sentence");
    p.write(
        "a.test.kscript",
        "fn rows(): list<int> => [4, 5]\n/// a square of {}\n@cases(rows)\nfn testSquare(n: int) {}\n",
    );
    let report = p.test(&[]);
    let about: Vec<_> = report["result"]["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["about"].as_str().unwrap())
        .collect();
    assert_eq!(about, ["a square of 0", "a square of 1"], "{report}");
    assert_eq!(p.names(&["--filter", "square of 1"]), ["testSquare[1]"]);
}

#[test]
fn a_table_or_a_parameter_that_cannot_be_filled_is_a_mistake() {
    let p = Project::new("unfilled");
    p.write(
        "a.test.kscript",
        "fn none(): list<int> => []\n@cases(none)\nfn testNone(row: int) {}\nfn testNext() {}",
    );
    let report = p.test(&[]);
    assert_eq!(
        report["result"]["cases"][0]["diagnostic"]["code"],
        "KS_TEST_CASES"
    );
    assert_eq!(report["result"]["cases"][1]["passed"], true);
    p.write("a.test.kscript", "fn testNeeds(shop: int) {}");
    let report = p.test(&[]);
    assert_eq!(
        report["result"]["cases"][0]["diagnostic"]["code"],
        "KS_TEST_ARGUMENT"
    );
}

#[test]
fn a_skipped_test_is_counted_and_only_runs_alone_outside_ci() {
    let p = Project::new("marks");
    p.write(
        "a.test.kscript",
        "fn testMail() { throw TestSkipped(message: \"needs mail\")\n }\nfn testOther() {}",
    );
    let report = p.test(&[]);
    assert_eq!(report["result"]["passed"], 1, "{report}");
    assert_eq!(report["result"]["skipped"], 1);
    assert_eq!(report["result"]["cases"][0]["skipped"], "needs mail");
    p.write(
        "b.test.kscript",
        "@only\nfn testChosen() {}\nfn testLeft() {}",
    );
    assert_eq!(p.names(&[]), ["testChosen"]);
    for args in [&["--env", "ci"][..], &["--locked"]] {
        let report = p.test(args);
        assert_eq!(
            report["diagnostics"][0]["code"], "KS_TEST_FOCUS",
            "{args:?}"
        );
    }
}

#[test]
fn failed_and_changed_tests_run_again() {
    let p = Project::new("again");
    p.write(
        "a.test.kscript",
        "fn testGood() {}\nfn testBad() { assert(false) }",
    );
    p.write("lib.kscript", "export fn one(): int => 1");
    p.write(
        "b.test.kscript",
        "import './lib.kscript' as lib\nfn testOne() { assert(lib.one() == 1) }",
    );
    assert_eq!(p.names(&[]).len(), 3);
    assert_eq!(p.names(&["--failed"]), ["testBad"]);
    // Only the file that still fails.
    assert_eq!(p.names(&["--changed"]), ["testGood", "testBad"]);
    // A file that a test imports.
    p.write("lib.kscript", "export fn one(): int => 2");
    assert_eq!(p.names(&["--changed"]), ["testGood", "testBad", "testOne"]);
    assert_eq!(p.names(&["--failed"]), ["testBad", "testOne"]);
    p.write("a.test.kscript", "fn testGood() {}\nfn testBad() {}");
    p.write("lib.kscript", "export fn one(): int => 1");
    assert_eq!(p.names(&["--failed"]), ["testBad", "testOne"]);
    let report = p.test(&["--failed"]);
    assert_eq!(report["result"]["passed"], 0, "{report}");
    assert_eq!(report["result"]["error"], Value::Null);
}

#[test]
fn a_junit_file_holds_each_case_and_no_markup_of_a_test() {
    let p = Project::new("junit");
    p.write(
        "a.test.kscript",
        "fn testSays() { echo '</system-out><x a=\"1\">&' }\nfn testFails() { assert(1 == 2) }",
    );
    p.test(&["--junit", "report.xml"]);
    let xml = fs::read_to_string(p.0.join("report.xml")).unwrap();
    assert!(xml.contains("tests=\"2\" failures=\"1\""), "{xml}");
    assert!(xml.contains("name=\"testSays\" time=\"0."), "{xml}");
    assert!(xml.contains("<failure type=\"KS_ASSERT\">"));
    assert!(!xml.contains("<x a="), "{xml}");
    // An earlier report is replaced. Any other file is left as it was.
    let again = p.test(&["--junit", "report.xml"]);
    assert_eq!(again["result"]["failed"], 1);
    assert!(again["result"]["cases"][0]["ms"].is_u64(), "{again}");
    for path in ["nowhere/report.xml", "a.test.kscript", "kscript.json"] {
        let before = fs::read_to_string(p.0.join(path)).ok();
        let report = p.test(&["--junit", path]);
        assert_eq!(report["diagnostics"][0]["code"], "KS_TEST_REPORT", "{path}");
        assert_eq!(fs::read_to_string(p.0.join(path)).ok(), before);
    }
}

#[test]
fn files_run_at_the_same_time_give_one_report_in_order() {
    let p = Project::new("parallel");
    p.write("a.test.kscript", TABLE);
    p.write("b.test.kscript", "fn testB() {}");
    p.write("c.test.kscript", "let broken =");
    let alone = p.test(&[]);
    let together = p.test(&["--parallel"]);
    let seen = |report: &Value| -> Vec<Value> {
        let cases = report["result"]["cases"].as_array().unwrap();
        cases
            .iter()
            .map(|c| json!([c["file"], c["name"], c["passed"], c["diagnostic"]["code"]]))
            .collect()
    };
    assert_eq!(seen(&alone), seen(&together), "{together}");
    assert_eq!(together["result"]["failed"], 2);
    // Several paths, each file once.
    fs::remove_file(p.0.join("c.test.kscript")).unwrap();
    // A whole name in one file holds for all of them.
    p.write("d.test.kscript", "fn testBMore() {}");
    assert_eq!(p.names(&["--parallel", "--filter", "testB"]), ["testB"]);
    assert_eq!(
        p.names(&["b.test.kscript", ".", "--filter", "testB"]),
        ["testB"]
    );
}

#[test]
fn watch_runs_again_after_a_saved_file() {
    use std::io::{BufRead, BufReader};
    let p = Project::new("watch");
    p.write("a.test.kscript", "fn testOne() {}");
    let mut child = p
        .command(&["--watch"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut passed = || {
        let line = lines.next().unwrap().unwrap();
        let report: Value = serde_json::from_str(&line).unwrap();
        report["result"]["passed"].clone()
    };
    let first = passed();
    p.write("a.test.kscript", "fn testOne() {}\nfn testTwo() {}");
    let second = passed();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!((first, second), (json!(1), json!(2)));
}

#[test]
fn a_failed_test_that_is_gone_is_no_mistake() {
    let p = Project::new("gone");
    p.write(
        "a.test.kscript",
        "fn testBad() { assert(false) }\nfn rows(): list<int> => [1]\n@cases(rows)\nfn testRow(row: int) { assert(row == 2) }",
    );
    assert_eq!(p.test(&[])["result"]["failed"], 2);
    // One test is renamed, and the row of the table has another place.
    p.write(
        "a.test.kscript",
        "struct Row { name: string }\nfn testGood() {}\nfn rows(): list<Row> => [Row(name: \"two\")]\n@cases(rows)\nfn testRow(row: Row) { assert(row.name == \"two\") }",
    );
    assert_eq!(p.names(&["--failed"]), ["testRow[two]"]);
    assert!(p.names(&["--failed"]).is_empty());
    // A file that no longer parses is not passed over.
    p.write("a.test.kscript", "fn testBad() { assert(false) }");
    assert_eq!(p.test(&[])["result"]["failed"], 1);
    p.write("a.test.kscript", "let broken =");
    assert_eq!(p.names(&["--failed"]), ["suite"]);
}

/// Waits for a run, and fails the test instead of hanging with it.
fn ended(command: &mut Command) -> Value {
    let mut child = command
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > until {
            child.kill().unwrap();
            panic!("the run did not end");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
}

#[test]
fn a_report_replaces_only_an_earlier_report() {
    let p = Project::new("target");
    p.write(
        "a.test.kscript",
        "fn testOne() { echo 'from a test'\n assert(false) }",
    );
    let other = "<?xml version=\"1.0\"?>\n<Project/>\n";
    p.write("app.csproj", other);
    fs::create_dir(p.0.join("folder")).unwrap();
    for path in ["app.csproj", "folder", "a.test.kscript"] {
        let report = ended(&mut p.command(&["--junit", path]));
        assert_eq!(report["diagnostics"][0]["code"], "KS_TEST_REPORT", "{path}");
    }
    assert_eq!(fs::read_to_string(p.0.join("app.csproj")).unwrap(), other);
    for _ in 0..2 {
        ended(&mut p.command(&["--junit", "folder/report.xml"]));
    }
    let left: Vec<_> = fs::read_dir(p.0.join("folder"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["report.xml"]);
}

#[cfg(unix)]
#[test]
fn a_report_goes_through_no_link_and_waits_for_no_pipe() {
    use std::os::unix::fs::symlink;
    let p = Project::new("linked");
    let outside = Project::new("outside");
    p.write("a.test.kscript", "fn testOne() {}");
    outside.write("old.xml", "<testsuites></testsuites>");
    symlink(outside.0.join("new.xml"), p.0.join("dangling.xml")).unwrap();
    symlink(outside.0.join("old.xml"), p.0.join("there.xml")).unwrap();
    symlink(&outside.0, p.0.join("out")).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(p.0.join("pipe.xml"))
            .status()
            .unwrap()
            .success()
    );
    for path in [
        "dangling.xml",
        "there.xml",
        "out/report.xml",
        "out/../report.xml",
        "pipe.xml",
    ] {
        let report = ended(&mut p.command(&["--junit", path]));
        assert_eq!(report["diagnostics"][0]["code"], "KS_TEST_REPORT", "{path}");
    }
    fs::create_dir(p.0.join("sub")).unwrap();
    let mut from_sub = p.command(&[p.typed().as_str(), "--junit", "../out/report.xml"]);
    let report = ended(from_sub.current_dir(p.0.join("sub")));
    assert_eq!(
        report["diagnostics"][0]["code"], "KS_TEST_REPORT",
        "{report}"
    );
    // Also from a folder outside the project whose tests run.
    let elsewhere = Project::new("elsewhere");
    let into = format!("{}/out/report.xml", p.typed());
    let report = ended(&mut elsewhere.command(&[p.typed().as_str(), "--junit", &into]));
    assert_eq!(
        report["diagnostics"][0]["code"], "KS_TEST_REPORT",
        "{report}"
    );
    assert!(!outside.0.join("new.xml").exists());
    assert!(!outside.0.join("report.xml").exists());
    let kept = fs::read_to_string(outside.0.join("old.xml")).unwrap();
    assert_eq!(kept, "<testsuites></testsuites>");
}

#[test]
fn an_empty_table_fails_only_a_run_that_takes_it() {
    let p = Project::new("empty-table");
    p.write(
        "a.test.kscript",
        "fn none(): list<int> => []\n@cases(none)\nfn testNone(row: int) {}\nfn testPlain() {}",
    );
    let report = p.test(&["--filter", "Plai"]);
    assert_eq!(report["result"]["failed"], 0, "{report}");
    assert_eq!(report["result"]["passed"], 1);
    for args in [&[][..], &["--filter", "Non"], &["--filter", "testNone"]] {
        let report = p.test(args);
        assert_eq!(report["result"]["failed"], 1, "{args:?} {report}");
    }
    // Emptied after one of its rows failed: `--failed` still says so.
    p.write(
        "a.test.kscript",
        "fn none(): list<int> => [1]\n@cases(none)\nfn testNone(row: int) { assert(false) }",
    );
    assert_eq!(p.test(&[])["result"]["failed"], 1);
    p.write(
        "a.test.kscript",
        "fn none(): list<int> => []\n@cases(none)\nfn testNone(row: int) {}",
    );
    let report = p.test(&["--failed"]);
    assert_eq!(report["result"]["failed"], 1, "{report}");
}

#[test]
fn a_failure_is_not_forgotten_by_changed() {
    let p = Project::new("still-failing");
    p.write(
        "a.test.kscript",
        "fn testBad() { assert(false) }\nfn testGood() {}",
    );
    p.write("b.test.kscript", "fn testOther() {}");
    assert_eq!(p.names(&[]).len(), 3);
    assert_eq!(p.names(&["--changed"]), ["testBad", "testGood"]);
}

/// The reports of a `--watch` run, one for each line, with a limit of time.
struct Watch {
    child: std::process::Child,
    lines: std::sync::mpsc::Receiver<String>,
}

impl Watch {
    fn start(command: &mut Command) -> Self {
        use std::io::{BufRead, BufReader};
        let mut child = command
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (send, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    fn passed(&self) -> Value {
        let line = self.lines.recv_timeout(std::time::Duration::from_secs(20));
        let report: Value = serde_json::from_str(&line.expect("no new report")).unwrap();
        report["result"]["passed"].clone()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn watch_looks_at_the_folder_of_each_path() {
    let here = Project::new("watch-here");
    let first = Project::new("watch-first");
    let second = Project::new("watch-second");
    // No manifest: the folder of the path is what is watched.
    fs::remove_file(second.0.join("kscript.json")).unwrap();
    first.write("a.test.kscript", "fn testOne() {}");
    second.write("b.test.kscript", "fn testTwo() {}");
    let paths = [first.typed(), second.typed()];
    let watch = Watch::start(&mut here.command(&[&paths[0], &paths[1], "--watch"]));
    assert_eq!(watch.passed(), 2);
    second.write("b.test.kscript", "fn testTwo() {}\nfn testMore() {}");
    assert_eq!(watch.passed(), 3);
}

#[test]
fn changed_reads_the_manifest_of_each_project() {
    let first = Project::new("own-first");
    let second = Project::new("own-second");
    first.write("a.test.kscript", "fn testOne() {}");
    second.write("b.test.kscript", "fn testTwo() {}");
    let other = second.typed();
    let other = other.as_str();
    assert_eq!(first.names(&[".", other]).len(), 2);
    let manifest = fs::read_to_string(second.0.join("kscript.json")).unwrap();
    second.write("kscript.json", &manifest.replace("0.1.0", "0.2.0"));
    assert_eq!(first.names(&[".", other, "--changed"]), ["testTwo"]);
}

#[cfg(unix)]
#[test]
fn processes_of_a_run_end_with_it() {
    use std::{io::Read, time::Duration};
    let p = Project::new("ended");
    // Each case runs until the step limit, so that the run is still busy.
    let spin: String = (0..12)
        .map(|n| format!("fn testSpin{n}() {{ var n = 0\n while true {{ n += 1 }} }}\n"))
        .collect();
    p.write("a.test.kscript", &spin);
    p.write("b.test.kscript", &spin);
    for choice in ["--parallel", "--watch"] {
        let mut child = p
            .command(&[choice])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut errors = child.stderr.take().unwrap();
        let started = || {
            let found = Command::new("pgrep")
                .args(["-P", &child.id().to_string()])
                .output();
            found.unwrap().status.success()
        };
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while !started() {
            assert!(
                std::time::Instant::now() < until,
                "{choice} started nothing"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let stop = Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status();
        assert!(stop.unwrap().success());
        child.wait().unwrap();
        // The pipe closes when the last process that has it is gone.
        let (send, gone) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = errors.read_to_end(&mut Vec::new());
            let _ = send.send(());
        });
        gone.recv_timeout(Duration::from_secs(4))
            .unwrap_or_else(|_| panic!("{choice} left a process running"));
    }
}

#[cfg(feature = "host")]
#[test]
fn kscript_json_says_where_tests_are_and_how_long_one_may_take() {
    let p = Project::new("settings");
    p.write(
        "kscript.json",
        r#"{"schemaVersion":1,"test":{"paths":["checks"],"workers":1,"timeout":"200ms"}}"#,
    );
    fs::create_dir(p.0.join("checks")).unwrap();
    p.write(
        "checks/a.test.kscript",
        "fn testSlow() { wait(5s) }\nfn testQuick() {}\n",
    );
    p.write("other.test.kscript", "fn testOther() {}");
    for flags in [&[][..], &["--parallel"]] {
        let report = p.test(flags);
        assert_eq!(report["result"]["failed"], 1, "{report}");
        assert_eq!(report["result"]["passed"], 1, "{report}");
        let slow = &report["result"]["cases"][0]["diagnostic"];
        assert_eq!(slow["code"], "KS_TIMEOUT");
        assert!(slow["message"].as_str().unwrap().contains("test.timeout"));
    }
    // A path that is given is the one that runs.
    assert_eq!(p.names(&["other.test.kscript"]), ["testOther"]);
    for wrong in [
        r#"{"paths":["../x"]}"#,
        r#"{"paths":["/tmp"]}"#,
        r#"{"workers":0}"#,
        r#"{"timeout":"soon"}"#,
        r#"{"retries":1}"#,
    ] {
        p.write(
            "kscript.json",
            &format!(r#"{{"schemaVersion":1,"test":{wrong}}}"#),
        );
        let report = p.test(&["other.test.kscript"]);
        assert!(
            report.to_string().contains("KS_MANIFEST"),
            "{wrong} {report}"
        );
    }
}

/// Parity row 05-041.
#[test]
fn check_watch_checks_again_after_a_saved_file() {
    use std::io::{BufRead, BufReader};
    let p = Project::new("check-watch");
    p.write("a.kscript", "echo 1\n");
    let file = p.0.join("a.kscript");
    let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["check", file.to_str().unwrap(), "--watch"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let first = lines.next().unwrap().unwrap();
    p.write("a.kscript", "echo nope\n");
    let second = lines.next().unwrap().unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(!first.contains("KS_NAME"), "{first}");
    assert!(second.contains("KS_NAME"), "{second}");
}

/// Parity row 14-009.
#[test]
fn after_each_runs_after_every_case_also_a_failed_one() {
    let p = Project::new("after");
    p.write(
        "a.test.kscript",
        "fn afterEach() { echo 'down' }\nfn testFails() { assert(1 == 2) }\nfn testPasses() { echo 'up' }\n",
    );
    let report = p.test(&[]);
    let cases = &report["result"]["cases"];
    assert_eq!(cases[0]["output"], "down\n", "{report}");
    assert_eq!(cases[0]["diagnostic"]["code"], "KS_ASSERT", "{report}");
    assert_eq!(cases[1]["passed"], true, "{report}");
    // A failure of it fails a case that passed.
    p.write(
        "a.test.kscript",
        "fn afterEach() { assert(false) }\nfn testPasses() {}\n",
    );
    assert_eq!(p.test(&[])["result"]["failed"], 1);
    p.write("a.test.kscript", "fn afterEach(n: int) {}\nfn testA() {}\n");
    assert!(p.test(&[]).to_string().contains("KS_TEST_ARGUMENT"));
}

/// Parity row 15-194.
#[cfg(feature = "ide")]
#[test]
fn agents_and_css_run_again_after_a_saved_file() {
    use std::time::{Duration, Instant};
    let p = Project::new("generated-watch");
    p.write(
        "kscript.json",
        r#"{"schemaVersion":1,"main":"main.kscript"}"#,
    );
    p.write("main.kscript", "fn first(): int => 1\necho first()\n");
    p.write("app.ks.css", "a { width: 1px }\n");
    for (args, file, saved, made) in [
        (
            &["agents", "--env", "dev", "--watch"][..],
            "main.kscript",
            "fn second(): int => 2\necho second()\n",
            (".kscript/agents/index.md", "second"),
        ),
        (
            &["css", "app.ks.css", "--out", "public", "--watch"][..],
            "app.ks.css",
            "a { width: 2px }\n",
            ("public/app.css", "2px"),
        ),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&p.0)
            .args(args)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let shown = |wanted: &str| {
            let until = Instant::now() + Duration::from_secs(30);
            while Instant::now() < until {
                let text = std::fs::read_to_string(p.0.join(made.0)).unwrap_or_default();
                if text.contains(wanted) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            false
        };
        let first = shown("");
        std::thread::sleep(Duration::from_millis(500));
        p.write(file, saved);
        let second = shown(made.1);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(first && second, "{args:?}");
    }
}

/// Parity row 14-037: a named set of test settings, which holds no right and
/// never leaves the project.
#[test]
fn a_named_set_of_test_settings_takes_the_place_of_the_others() {
    let p = Project::new("sets");
    let manifest = |test: Value| {
        let text = serde_json::json!({"schemaVersion": 1, "test": test}).to_string();
        p.write("kscript.json", &text);
    };
    fs::create_dir_all(p.0.join("tests")).unwrap();
    fs::create_dir_all(p.0.join("slow")).unwrap();
    p.write("tests/a.test.kscript", "fn testQuick() {}\n");
    p.write(
        "slow/b.test.kscript",
        "fn testSlow() {}\nfn testMore() {}\n",
    );
    let sets = serde_json::json!({"slow": {"paths": ["slow"], "timeout": "5m"}});
    manifest(serde_json::json!({"paths": ["tests"], "sets": sets}));
    let passed = |args: &[&str]| p.test(args)["result"]["passed"].clone();
    assert_eq!(passed(&[]), 1);
    assert_eq!(passed(&["--set", "slow"]), 2);
    assert_eq!(passed(&["--set", "slow", "--parallel"]), 2);
    assert!(
        p.test(&["--set", "fast"])
            .to_string()
            .contains("KS_TEST_SET")
    );
    // Neither a right nor a way out is part of one.
    for set in [
        serde_json::json!({"env": "prod"}),
        serde_json::json!({"read": "data"}),
        serde_json::json!({"sets": {}}),
        serde_json::json!({"paths": ["../elsewhere"]}),
    ] {
        manifest(serde_json::json!({"sets": {"bad": set}}));
        let report = p.test(&["--set", "bad"]);
        assert!(report.to_string().contains("KS_MANIFEST"), "{set} {report}");
    }
    #[cfg(unix)]
    {
        let outside = Project::new("sets-outside");
        outside.write("c.test.kscript", "fn testOutside() {}\n");
        std::os::unix::fs::symlink(&outside.0, p.0.join("linked")).unwrap();
        manifest(serde_json::json!({"sets": {"out": {"paths": ["linked"]}}}));
        let report = p.test(&["--set", "out"]);
        assert!(report.to_string().contains("KS_TEST_PATH"), "{report}");
    }
}
