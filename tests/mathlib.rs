//! Cases from KScript.Tests/IntegerMathLibraryTests.cs at 6e7ff412.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct App(PathBuf);

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl App {
    // Keep the checked-in graph lock when exercising a different caller.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-mathlib-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let app = Self(dir);
        fs::create_dir_all(app.0.join("packages/integer-math/src")).unwrap();
        for file in [
            "main.kscript",
            "kscript.json",
            "kscript.lock",
            "packages/integer-math/kscript.json",
            "packages/integer-math/src/index.kscript",
        ] {
            fs::copy(Path::new("examples/mathlib").join(file), app.0.join(file)).unwrap();
        }
        app
    }

    fn caller(&self, body: &str) {
        let source = format!("import \"orimovo/integer-math\" as integers\n{body}");
        fs::write(self.0.join("main.kscript"), source).unwrap();
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let result = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .args([action, "main.kscript"])
            .args(args)
            .arg("--locked")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(status), "{result:?}");
        serde_json::from_slice(&result.stdout).unwrap()
    }

    fn native(&self) -> std::process::Output {
        let binary = format!("mathlib{}", std::env::consts::EXE_SUFFIX);
        self.invoke("build", &["--out", &binary], 0);
        Command::new(self.0.join(binary)).output().unwrap()
    }
}

#[test]
fn locked_example_matches_original_outputs_including_large_factorial_digits() {
    let app = App::new();
    let expected = include_str!("../examples/mathlib/reference/output.txt").replace("\r\n", "\n");
    let vm = app.invoke("run", &[], 0);
    assert_eq!(vm["result"]["output"], expected.strip_suffix('\n').unwrap());
    let native = app.native();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(native.stdout, expected.as_bytes());
    assert!(native.stderr.is_empty());
}

#[test]
fn operands_truncate_towards_zero_and_safe_limits_are_inclusive() {
    let app = App::new();
    app.caller(
        r#"echo integers.gcd(-9007199254740991, 9007199254740990)
echo integers.gcd(0, -9007199254740991)
echo integers.lcm(-9007199254740991, 1)
echo integers.lcm(-0.9, 13)
echo integers.lcm(12.9, -18.4)
echo integers.lcm(0, 0)
echo integers.factorial(-0.9)
echo integers.factorial(1.8)
echo integers.factorial(20.9)
for n in 0..=20 {
    echo integers.factorial(n)->toString() == integers.factorialText(n)
}"#,
    );
    let output = app.invoke("run", &[], 0);
    let expected = format!(
        "1\n9007199254740991\n9007199254740991\n0\n36\n0\n1\n1\n2432902008176640000{}",
        "\ntrue".repeat(21)
    );
    assert_eq!(output["result"]["output"], expected);
}

#[test]
fn argument_failures_reject_invalid_operands_even_when_the_other_is_zero() {
    let app = App::new();
    for call in [
        "gcd(9007199254740992, 1)",
        "lcm(9007199254740991, 2)",
        "factorial(-1)",
        "factorial(171)",
        "lcm(0, -9007199254740992)",
        "factorialText(-1)",
        "factorialText(171)",
    ] {
        app.caller(&format!("echo integers.{call}"));
        let vm = app.invoke("run", &[], 3);
        assert_eq!(vm["diagnostics"][0]["code"], "KS_THROW", "{call}: {vm}");
    }
}

#[test]
fn numeric_factorial_fails_before_overflow_on_both_backends() {
    let app = App::new();
    app.caller("echo integers.factorial(21)");
    let vm = app.invoke("run", &[], 3);
    assert_eq!(vm["diagnostics"][0]["code"], "KS_THROW");
    let native = app.native();
    assert_eq!(native.status.code(), Some(3), "{native:?}");
    assert!(native.stderr.starts_with(b"KS_THROW "));
    assert!(native.stdout.is_empty());
}

#[test]
fn type_failures_point_to_the_rejected_word_in_the_caller() {
    let app = App::new();
    for (call, word) in [
        ("gcd(12, 'NaN')", "'NaN'"),
        ("lcm('Infinity', 0)", "'Infinity'"),
    ] {
        app.caller(&format!("echo integers.{call}"));
        let result = app.invoke("run", &[], 3);
        let diag = &result["diagnostics"][0];
        assert_eq!(diag["code"], "KS_TYPE", "{diag}");
        let source = fs::read_to_string(app.0.join("main.kscript")).unwrap();
        let start = source.find(word).unwrap();
        assert_eq!(diag["start"], start);
        assert_eq!(diag["end"], start + word.len());
    }
}
