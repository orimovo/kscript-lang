use serde_json::Value;
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

fn run(source: &str, status: i32) -> Value {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ks-recurrence-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("main.kscript");
    fs::write(&path, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("run")
        .arg(path)
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(out.status.code(), Some(status), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn dynamic_coefficients_directions_and_inclusive_last_value() {
    let source = r#"
fn series(start: int, stop: int, factor: int, offset: int, divisor: int): int {
    var x = 17
    var sum = 4
    for i in start..=stop {
        x = (x * factor - offset) % divisor
        sum -= x
    }
    echo x
    return sum
}
echo series(12, 117, 27, 3, 47)
echo series(97, -8, -11, 5, -101)
var x = 5
for i in 0..101 { x = x * -1 + 4 }
echo x
"#;
    let expected = |factor: i64, offset: i64, divisor: i64| {
        let mut x = 17;
        let mut sum = 4;
        for _ in 0..106 {
            x = (x * factor - offset) % divisor;
            sum -= x;
        }
        format!("{x}\n{sum}")
    };
    assert_eq!(
        run(source, 0)["result"]["output"],
        // The reversed range is empty: x and the sum keep their start values.
        format!("{}\n17\n4\n-1", expected(27, 3, 47))
    );
}

#[test]
fn changing_coefficients_and_effects_are_observed() {
    let source = r#"
var x = 3
var n = 2
for i in 0..120 {
    x = (x * n) % 23
    n += x
}
for i in 120..0 { x = (x * i) % 97 }
for i in 0..100 {
    x = (x * 7) % 31
    if i == 50 { echo i }
}
echo x
echo n
"#;
    let (mut x, mut n) = (3, 2);
    for _ in 0..120 {
        x = (x * n) % 23;
        n += x;
    }
    for i in (1..=120).rev() {
        x = (x * i) % 97;
    }
    for _ in 0..100 {
        x = (x * 7) % 31;
    }
    assert_eq!(run(source, 0)["result"]["output"], format!("50\n{x}\n{n}"));
}

#[test]
fn arithmetic_faults_retain_their_original_spans() {
    for (source, code, location) in [
        (
            "var x = 1\nfor i in 0..100 { x = x * 2 }",
            "KS_OVERFLOW",
            "x * 2",
        ),
        (
            "var x = 7\nvar n = 9223372036854775707\nfor i in 0..100 { x = (x * 3) % 17\nn += x }",
            "KS_OVERFLOW",
            "n += x",
        ),
        (
            "var x = 3\nfor i in 0..100 { x = (x * 7) % 0 }",
            "KS_DIV_ZERO",
            "(x * 7) % 0",
        ),
    ] {
        let result = run(source, 3);
        let diag = &result["diagnostics"][0];
        assert_eq!(diag["code"], code);
        let start = source.find(location).unwrap();
        assert_eq!(diag["start"], start);
        assert_eq!(diag["end"], start + location.len());
    }
}
