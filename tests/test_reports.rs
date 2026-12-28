//! What `kscript test` tells about a case that failed.
use serde_json::Value;
#[cfg(feature = "testing")]
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-test-reports-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        Self(root)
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

    fn json(&self, args: &[&str]) -> Value {
        let out = self.output(args);
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"))
    }

    /// The diagnostic of a run that fails.
    fn fault(&self, file: &str) -> Value {
        self.json(&["run", file])["diagnostics"][0].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn a_check_that_compares_reports_both_sides() {
    let p = Project::new();
    for (check, left, operator, right) in [
        ("4 == 5", "4", "==", "5"),
        // Text and a number look the same without the quotes.
        ("text == number", "\"4\"", "==", "5"),
        ("text != text", "\"4\"", "!=", "\"4\""),
        ("number < 5", "5", "<", "5"),
        ("number <= 4", "5", "<=", "4"),
        ("number > 5", "5", ">", "5"),
        ("number >= 6", "5", ">=", "6"),
        ("GBP100.00 == GBP120.00", "GBP100.00", "==", "GBP120.00"),
        ("1.0 > 2.5", "1.0", ">", "2.5"),
        ("[1, \"a\", null] == []", "[1, \"a\", null]", "==", "[]"),
        (
            "{name: \"Ada\", \"two words\": true} == {}",
            "{name: \"Ada\", \"two words\": true}",
            "==",
            "{}",
        ),
        // One line, and nothing a terminal obeys.
        (
            "\"a\\nb\\u{1b}[31m \\{x\\} \\\" \\\\\" == \"\"",
            "\"a\\nb\\u{1b}[31m \\{x} \\\" \\\\\"",
            "==",
            "\"\"",
        ),
    ] {
        p.write(
            "side.test.kscript",
            &format!("let text: any = \"4\"\nlet number = 5\nassert({check})\n"),
        );
        let error = p.fault("side.test.kscript");
        assert_eq!(error["code"], "KS_ASSERT", "{check}: {error}");
        assert_eq!(error["left"], left, "{check}");
        assert_eq!(error["right"], right, "{check}");
        assert_eq!(error["operator"], operator, "{check}");
        assert_eq!(error["span"]["line"], 3, "{check}");
    }
}

#[test]
fn a_side_is_evaluated_once_and_other_conditions_report_none() {
    let p = Project::new();
    p.write(
        "once.test.kscript",
        "fn next(name: string): int {\n    echo name\n    return 1\n}\nassert(next(\"left\") == next(\"right\"))\nassert(next(\"third\") > 1)\n",
    );
    let out = p.output(&["once.test.kscript"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .take(3)
            .collect::<Vec<_>>(),
        ["left", "right", "third"]
    );
    // `and` stops early, so there is no pair to show.
    for check in ["false", "1 == 1 and 2 == 3", "not true"] {
        p.write("plain.test.kscript", &format!("assert({check})\n"));
        let error = p.fault("plain.test.kscript");
        assert_eq!(error["code"], "KS_ASSERT", "{check}");
        for key in ["left", "right", "operator"] {
            assert!(error.get(key).is_none(), "{check}: {error}");
        }
    }
    // A comparison that cannot be made keeps its own code and place.
    p.write("no.test.kscript", "let a: any = 1\nassert(a < \"x\")\n");
    let error = p.fault("no.test.kscript");
    assert_eq!(error["code"], "KS_COMPARE");
    assert_eq!(error["start"], 22);
    assert!(error.get("left").is_none());
}

#[cfg(feature = "testing")]
#[test]
fn the_reason_of_a_failed_test_is_told() {
    let p = Project::new();
    let case = |body: &str| {
        p.write(
            "why.test.kscript",
            &format!("fn testWhy() {{\n{body}\n}}\n"),
        );
        p.json(&["test", "why.test.kscript"])["result"]["cases"][0]["diagnostic"].clone()
    };
    let error = case("    throw TestFailure \"No currency\"");
    assert_eq!(error["code"], "KS_THROW");
    assert_eq!(error["message"], "No currency");
    assert_eq!(error["span"]["line"], 2);
    assert!(error.get("expected").is_none(), "{error}");
    // Any type of failure has a reason, which may come from a value.
    let error = case("    let row = 7\n    throw NoPrice \"Row {row}\"");
    assert_eq!(error["message"], "Row 7");
    // One line, bounded, and nothing that a terminal obeys.
    let error = case("    throw TestFailure \"a\\nb\\u{1b}[31m\\u{202e}c\"");
    assert_eq!(error["message"], "a b\u{fffd}[31m\u{fffd}c");
    let error = case("    throw TestFailure \"é\"->repeat(3000)");
    let told = error["message"].as_str().unwrap();
    assert_eq!(told.chars().count(), 1001);
    // The one that ended the test, not one that was caught before it.
    let error = case(
        "    try { throw A \"first\" } catch A => echo \"caught\"\n    try { throw B \"second\" } catch B as e { throw C \"third\" }",
    );
    assert_eq!(error["message"], "third");
    let error =
        case("    try { throw A \"first\" } catch A => echo \"caught\"\n    assert(1 == 2)");
    assert_eq!(error["code"], "KS_ASSERT");
    assert_ne!(error["message"], "first");
    let out = p.output(&["test", "why.test.kscript", "--json"]);
    assert_eq!(out.status.code(), Some(1));
}

#[cfg(feature = "testing")]
#[test]
fn a_failed_test_names_what_called_the_throw_but_not_the_runner() {
    let p = Project::new();
    p.write(
        "calls.test.kscript",
        "fn best(scores: list<int>): int {\n    if scores.length == 0 => throw \"None\"\n    return scores[0]\n}\nfn testCalls() {\n    assert(best([]) == 1)\n}\nfn testDirect() {\n    throw \"Straight\"\n}\n",
    );
    let report = p.json(&["test", "calls.test.kscript"]);
    let cases = report["result"]["cases"].as_array().unwrap();
    let error = &cases[0]["diagnostic"];
    assert_eq!(error["span"]["line"], 2, "{error}");
    let calls = error["calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1, "{error}");
    assert_eq!(calls[0]["function"], "testCalls");
    assert_eq!(calls[0]["span"]["line"], 6);
    // Only the runner called this one.
    let error = &cases[1]["diagnostic"];
    assert_eq!(error["span"]["line"], 9, "{error}");
    assert_eq!(error["calls"].as_array().map(Vec::len), Some(0), "{error}");
}

#[cfg(feature = "testing")]
#[test]
fn a_test_failure_carries_both_values() {
    let p = Project::new();
    let case = |thrown: &str| {
        p.write(
            "both.test.kscript",
            &format!(
                "struct Login {{ key: hidden string }}\nfn equal(actual: any, expected: any) {{\n    if actual != expected => throw {thrown}\n}}\nfn testBoth() {{ equal(\"4\", 5) }}\nfn testHidden() {{ equal([Login(key: \"s3cr3t\")], null) }}\n"
            ),
        );
        p.json(&["test", "both.test.kscript"])
    };
    let failure = "TestFailure(message: \"Not equal\", expected: expected, actual: actual)";
    let report = case(failure);
    let error = &report["result"]["cases"][0]["diagnostic"];
    assert_eq!(error["message"], "Not equal");
    assert_eq!(error["actual"], "\"4\"");
    assert_eq!(error["expected"], "5");
    let hidden = &report["result"]["cases"][1]["diagnostic"];
    assert!(hidden["actual"].is_string(), "{report}");
    assert!(!report.to_string().contains("s3cr3t"), "{report}");
    // No other type, and no other field.
    let report = case(&failure.replace("TestFailure", "Other"));
    let error = &report["result"]["cases"][0]["diagnostic"];
    assert_eq!(error["code"], "KS_THROW");
    assert!(error.get("expected").is_none() && error.get("actual").is_none());
    let report = case("TestFailure(message: \"Not equal\", token: actual)");
    let error = &report["result"]["cases"][0]["diagnostic"];
    assert_eq!(error["message"], "Not equal");
    assert!(error.get("token").is_none(), "{error}");
}

#[test]
fn a_long_side_is_cut() {
    let p = Project::new();
    p.write(
        "long.test.kscript",
        &format!("assert(\"{}\" == \"\")\n", "é".repeat(5000)),
    );
    let error = p.fault("long.test.kscript");
    let left = error["left"].as_str().unwrap();
    assert_eq!(left.chars().count(), 2001);
    assert!(left.starts_with("\"éé"));
}

#[test]
fn a_hidden_value_stays_hidden_in_a_side() {
    let p = Project::new();
    p.write(
        "hidden.test.kscript",
        "struct Login { name: string, key: hidden string }\nlet logins: any = [Login(name: \"ada\", key: \"s3cr3t\")]\nassert(logins == null)\n",
    );
    let error = p.fault("hidden.test.kscript");
    assert_eq!(error["code"], "KS_ASSERT", "{error}");
    assert!(!error.to_string().contains("s3cr3t"));
    assert_eq!(error["left"], "[{name: \"ada\", key: <hidden>}]");
}

#[cfg(feature = "testing")]
#[test]
fn a_failed_case_has_the_fields_of_a_failed_run() {
    let p = Project::new();
    p.write(
        "tests/price.test.kscript",
        "fn testFirst() {\n    echo \"before\"\n    let a = [1]\n    assert(a[0] == 2)\n}\nfn testIndex() {\n    let a = [1]\n    echo a[3]\n}\nfn testGood() { echo \"fine\" }\n",
    );
    let report = p.json(&["test", "tests"]);
    let cases = &report["result"]["cases"];
    let first = &cases[0]["diagnostic"];
    assert_eq!(first["code"], "KS_ASSERT");
    assert_eq!(
        first["span"],
        json!({"line":4,"column":5,"endLine":4,"endColumn":22})
    );
    assert_eq!(
        (&first["left"], &first["right"]),
        (&json!("1"), &json!("2"))
    );
    for diagnostic in [first, &cases[1]["diagnostic"]] {
        for key in ["title", "why", "help", "explain", "message", "file"] {
            assert!(diagnostic[key].is_string(), "{key}: {diagnostic}");
        }
        assert!(diagnostic["start"].is_u64() && diagnostic["end"].is_u64());
    }
    assert_eq!(cases[1]["diagnostic"]["code"], "KS_INDEX");
    assert_eq!(cases[1]["diagnostic"]["span"]["line"], 8);
    // What the case printed is kept whether it passed or not.
    assert_eq!(cases[0]["output"], "before\n");
    assert!(cases[1].get("output").is_none());
    assert_eq!(cases[2]["output"], "fine\n");
    assert!(cases[0].get("outputTruncated").is_none());
}

#[cfg(feature = "testing")]
#[test]
fn a_failed_case_keeps_the_end_of_a_long_output() {
    let p = Project::new();
    // Under and over the limit of a run, which is itself a failure.
    for (lines, code) in [(3000, "KS_ASSERT"), (30_000, "KS_RESOURCE_LIMIT")] {
        p.write(
            "long.test.kscript",
            &format!(
                "fn testLong() {{\n    for i in 1..={lines} {{ echo \"é line number {{i}} of a case that prints a lot\" }}\n    assert(false)\n}}\n"
            ),
        );
        let report = p.json(&["test", "long.test.kscript"]);
        let case = &report["result"]["cases"][0];
        assert_eq!(case["diagnostic"]["code"], code, "{lines}");
        assert_eq!(case["outputTruncated"], true);
        let output = case["output"].as_str().unwrap();
        assert!(output.len() <= 64 * 1024 && output.len() > 63 * 1024);
        assert!(output.starts_with('é') && output.ends_with('\n'));
        if code == "KS_ASSERT" {
            assert!(output.contains("number 3000 of"));
        }
        assert!(!output.contains("number 1 of"));
    }
}

#[cfg(feature = "testing")]
#[test]
fn a_failure_inside_a_library_leads_with_the_line_of_the_test() {
    let p = Project::new();
    p.write(
        "kscript.json",
        &json!({"schemaVersion":1,"dependencies":{"acme/check":{"path":"check"}}}).to_string(),
    );
    p.write(
        "check/kscript.json",
        &json!({"schemaVersion":1,"kind":"library","name":"acme/check","version":"1.0.0","exports":{".":"src/index.kscript"}}).to_string(),
    );
    p.write(
        "check/src/index.kscript",
        "export fn third(items: list): any {\n    return items[2]\n}\n",
    );
    p.write(
        "a.test.kscript",
        "import \"acme/check\" as check\nfn testThird() {\n    echo check.third([1])\n}\n",
    );
    let report = p.json(&["test", "a.test.kscript"]);
    let diagnostic = &report["result"]["cases"][0]["diagnostic"];
    assert_eq!(diagnostic["code"], "KS_INDEX");
    assert_eq!(diagnostic["span"]["line"], 2);
    let site = &diagnostic["callSite"];
    assert!(site["file"].as_str().unwrap().ends_with("a.test.kscript"));
    assert_eq!(site["span"]["line"], 3);
}

#[cfg(all(unix, feature = "testing"))]
#[test]
fn a_person_sees_the_place_the_values_and_what_was_printed_in_order() {
    let p = Project::new();
    p.write(
        "tests/cart.test.kscript",
        "fn testTotal() {\n    echo \"total is 4\\nand\\u{1b}[31m more\"\n    assert(4 == 5)\n}\nfn testQuiet() { echo \"not shown\" }\n",
    );
    // `script` gives the command a terminal on both streams.
    let mut command = Command::new("script");
    let kscript = env!("CARGO_BIN_EXE_kscript");
    if cfg!(target_os = "macos") {
        command.args(["-q", "/dev/null", kscript, "test", "tests"]);
    } else {
        command.args(["-qec", &format!("'{kscript}' test tests"), "/dev/null"]);
    }
    let Ok(out) = command
        .current_dir(&p.0)
        .env_remove("KSCRIPT_ENV")
        // PASS and FAIL have colour of their own, which is not what is asked here.
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .output()
    else {
        eprintln!("skipped: no script command");
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout).replace('\r', "");
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {text}"))
    };
    let order = [
        at("tests/cart.test.kscript  testTotal"),
        at("  | total is 4\n"),
        at("  | and"),
        at("[KS_ASSERT]"),
        at("tests/cart.test.kscript:3:5"),
        at("3 |     assert(4 == 5)"),
        at("^^^^^^^^^^^^^^"),
        at("left"),
        at("right"),
        at("testQuiet"),
    ];
    assert!(order.is_sorted(), "{order:?}: {text}");
    assert!(!text.contains("not shown"));
    assert!(!text.contains("\u{1b}[31m"));
    // The folder it was started in is not repeated on each line.
    assert!(!text.contains(p.0.to_str().unwrap()), "{text}");
}
