//! The nesting limit is reached before the stack of the command is full, also
//! without optimisation and on Windows. A crash is no report.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

/// The exit code of `kscript check` and the codes that it reports.
fn check(file: &Path, source: &str) -> (Option<i32>, Vec<String>) {
    fs::write(file, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .env_remove("KSCRIPT_ENV")
        .arg("check")
        .arg(file)
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        let error = String::from_utf8_lossy(&out.stderr);
        panic!("no report, {}: {error}", out.status)
    });
    let codes = report["diagnostics"].as_array().into_iter().flatten();
    let codes = codes.map(|d| d["code"].as_str().unwrap().to_owned());
    (out.status.code(), codes.collect())
}

/// Those that take the most stack for each level.
fn nested(n: usize) -> [(&'static str, String); 4] {
    let around = |open: &str, inner: &str, close: &str| {
        format!("{}{inner}{}\n", open.repeat(n), close.repeat(n))
    };
    let functions: String = (0..n).map(|i| format!("fn f{i}() {{ ")).collect();
    [
        ("list", format!("echo {}", around("[", "1", "]"))),
        ("block", around("if true { ", "echo 1", " }")),
        ("function", functions + "echo 1" + &" }".repeat(n) + "\n"),
        (
            "constructor",
            format!(
                "struct U {{ u: U? = null }}\necho {}",
                around("U(u: ", "null", ")")
            ),
        ),
    ]
}

#[test]
fn deep_nesting_is_an_error_and_no_crash() {
    let root = std::env::temp_dir().join(format!("ks-deep-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let file = root.join("deep.kscript");
    // The deepest that the limit takes.
    for (name, source) in nested(46) {
        assert_eq!(check(&file, &source), (Some(0), vec![]), "{name}");
    }
    for (name, source) in nested(5000) {
        let (code, codes) = check(&file, &source);
        assert_eq!(code, Some(3), "{name}: {codes:?}");
        assert!(codes.iter().any(|c| c == "KS_SYNTAX"), "{name}: {codes:?}");
    }
    fs::remove_dir_all(&root).unwrap();
}
