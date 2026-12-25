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
    assert!(p.names(&["--changed"]).is_empty());
    // A file that a test imports.
    p.write("lib.kscript", "export fn one(): int => 2");
    assert_eq!(p.names(&["--changed"]), ["testOne"]);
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
    assert!(xml.contains("name=\"testSays\""));
    assert!(xml.contains("<failure type=\"KS_ASSERT\">"));
    assert!(!xml.contains("<x a="), "{xml}");
    // An earlier report is replaced. Any other file is left as it was.
    assert_eq!(p.test(&["--junit", "report.xml"])["result"]["failed"], 1);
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
