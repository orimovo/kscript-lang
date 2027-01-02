use serde_json::Value;
use std::{fs, process::Command};

const SCRIPT: &str = r#"
fn difference(a: int, b: int): int => a - b
fn twice(x: int): int => x * 2
fn combine(start: int, stop: int): int {
    var count = 0
    var acc = 0
    for i in start..stop {
        count += 1
        acc += difference(b: count, a: twice(i))
    }
    return acc
}
fn inclusive(start: int, stop: int): int {
    var count = 0
    for i in start..=stop { count += 1 }
    return count
}
fn effect(x: int): int { echo x; return x - 1 }
fn fallback(): int {
    var total = 0
    for i in 0..4 { total += effect(i) }
    for i in 0..4 {
        if i == 1 { continue }
        total += i
    }
    return total
}
echo combine(0, 2000)
echo combine(7, -3)
echo combine(4, 4)
echo inclusive(9223372036854775806, 9223372036854775807)
echo inclusive(-3, -6)
echo inclusive(4, 4)
echo fallback()
fn reduced(increment: bool): int {
    var total = 9
    var scale = 3
    if increment { scale = 7 }
    for i in 3..=190 { total -= difference(b: 1, a: i * scale) }
    return total
}
echo reduced(false)
echo reduced(true)
"#;

#[test]
fn checked_ranges_preserve_values_limits_and_failure_locations() {
    let root = std::env::temp_dir().join(format!("ks-range-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let input = root.join("matrix.kscript");
    fs::write(&input, SCRIPT).unwrap();
    let invoke = |action: &str| {
        let result = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(&input)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let mut data: Value = serde_json::from_slice(&result.stdout).unwrap();
        data["result"].take()
    };
    let output = invoke("run")["output"].as_str().unwrap().to_owned();
    assert_eq!(
        output,
        // Reversed ranges are empty: combine(7, -3) and inclusive(-3, -6).
        "1997000\n0\n0\n2\n0\n1\n0\n1\n2\n3\n7\n-54229\n-126797"
    );
    let generated = invoke("emit-rust");
    let source = generated["source"].as_str().unwrap();
    assert_eq!(source.matches("s.batch_steps()").count(), 2);
    assert!(source.contains("s.remaining >= 2618"));

    // Use the emitted functions directly to force the exact points at which
    // a deadline, fuel exhaustion, stack or frame check must fire.
    let mut source = source.replace("check_deadline()?", "poll()?");
    source.push_str(&format!("\nconst EXPECTED: &str = {output:?};\n"));
    source.push_str(PROBE);
    let path = root.join("probe.rs");
    fs::write(&path, source).unwrap();
    let binary = root.join(format!("probe{}", std::env::consts::EXE_SUFFIX));
    let build = Command::new("rustc")
        .args(["--edition=2024", "--test"])
        .arg(path)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let run = Command::new(binary)
        .args(["--exact", "probe"])
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(run.status.success(), "{run:?}");
}

const PROBE: &str = r#"
thread_local! { static CANCEL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

fn poll() -> Result<(), &'static str> {
    if CANCEL.get() { Err("cancelled") } else { Ok(()) }
}

fn state(remaining: usize) -> State {
    let mut locals = vec![Val::Null; 6];
    locals[0] = Val::Int(0);
    locals[1] = Val::Int(2000);
    State { methods: Default::default(), thrown: None, updated: false, constants: Vec::new(), rules: RULES.get_or_init(rules), locals, stack: Vec::new(), output: runtime::Output::held(),
            depth: 1, remaining, next_check: State::next_check(remaining), location: (0,0), null: (0,0), floor: 0 }
}

#[test]
fn probe() {
    let mut whole = State::new(Vec::new());
    f0(&mut whole, 0).unwrap();
    assert_eq!(whole.output.text, format!("{EXPECTED}\n"));
    // combine uses two stores, nested calls and a named argument permutation.
    let mut s = state(12 + 22 * 2000 + 3);
    f3(&mut s, 0).unwrap();
    assert_eq!(s.remaining, 0);
    assert_eq!(s.stack, [Val::Int(1997000)]);
    let mut s = state(12 + 22 * 80 + 11);
    assert_eq!(f3(&mut s, 0).unwrap_err(), "KS_STEP_LIMIT");
    assert_eq!(s.location, (2, 2));
    CANCEL.set(true);
    let mut s = state(1024 + 12 + 22 * 40 + 12);
    assert_eq!(f3(&mut s, 0).unwrap_err(), "cancelled");
    assert_eq!((s.location, s.remaining), ((2, 2), 1024));
    CANCEL.set(false);
    let mut s = state(2048);
    s.stack.resize(65533, Val::Null);
    assert_eq!(f3(&mut s, 0).unwrap_err(), LIMIT);
    assert_eq!(s.location, (2, 2));
    let mut s = state(2048);
    s.locals.resize(65535, Val::Null);
    assert_eq!(f3(&mut s, 0).unwrap_err(), LIMIT);
    assert_eq!(s.location, (3, 21));
    // Only the first iteration can complete. The second must replay its
    // first assignment exactly once before the callee overflows.
    let mut s = state(1000);
    s.locals[0] = Val::Int(i64::MAX / 2);
    s.locals[1] = Val::Int(i64::MAX / 2 + 3);
    assert_eq!(f3(&mut s, 0).unwrap_err(), "KS_OVERFLOW");
    assert_eq!(s.location, (2, 2));
    assert_eq!(s.locals[2], Val::Int(2));
    // The inclusive range crosses the full integer domain without
    // overflowing an intermediate distance or stepping past an endpoint.
    let mut s = state(10 + 6 * 200);
    s.locals[0] = Val::Int(i64::MIN);
    s.locals[1] = Val::Int(i64::MAX);
    assert_eq!(f4(&mut s, 0).unwrap_err(), "KS_STEP_LIMIT");
    assert_eq!(s.location, (4, 10));
    assert_eq!(s.locals[2], Val::Int(200));
    // The folded expression must retain the charge for all 187 ordinary
    // iterations plus the inclusive final iteration without a back edge.
    let mut s = state(13 + 14 * 187 + 13 + 2);
    s.locals[0] = Val::Bool(true);
    f7(&mut s, 0).unwrap();
    assert_eq!(s.stack, [Val::Int(-126797)]);
    assert_eq!(s.remaining, 0);
    let mut s = state(13 + 14 * 3 + 4);
    s.locals[0] = Val::Bool(true);
    assert_eq!(f7(&mut s, 0).unwrap_err(), "KS_STEP_LIMIT");
    assert_eq!(s.location, (7, 17));
    let mut s = state(3000);
    s.locals[0] = Val::Bool(true);
    s.depth = 1000;
    assert_eq!(f7(&mut s, 0).unwrap_err(), LIMIT);
    assert_eq!(s.location, (7, 18));
}
"#;
