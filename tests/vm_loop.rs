use serde_json::Value;
use std::{
    env, fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

fn run(source: &str, status: i32) -> Value {
    static ID: AtomicUsize = AtomicUsize::new(0);
    let dir = env::temp_dir().join(format!(
        "ks-vm-loop-{}-{}",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("main.test.kscript");
    fs::write(&path, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(out.status.code(), Some(status), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn dynamic_ranges_handle_direction_inclusive_extremes_and_effects() {
    let source = r#"
fn delta(a: int, b: int): int => a - b
fn fold(first: int, stop: int, scale: int): int {
    var n = 33
    for i in first..stop {
        n += delta(b: scale, a: i * i) * (i + 4)
    }
    return n
}
echo fold(-89, 122, 66)
echo fold(122, -89, 11)
let peak = 9223372036854775807
var n = -1
for i in 9223372036854775707..=peak {
    n -= peak - i
}
echo n
for i in 100..=0 by -1 {
    n += i + 1
}
echo n
for i in 100..=0 {
    n += 1
}
echo n
fn noisy(x: int): int {
    if x == 65 { echo x }
    return 1
}
for i in 0..100 {
    n += noisy(i)
}
echo n
"#;
    assert_eq!(
        run(source, 0)["result"]["output"],
        // A reversed range is empty unless it counts down with a step.
        "41507953\n33\n-5051\n100\n100\n65\n200"
    );
}

#[test]
fn transient_and_intermediate_overflow_report_original_spans() {
    for (source, location) in [
        // The sum of -100..101 is zero, but its second term overflows.
        (
            "var n = 9223372036854775707\nfor i in -100..101 { n -= i }",
            "n -= i",
        ),
        // A late product overflows even though the final factor is zero.
        (
            "fn scale(x: int): int => (x * 100000000000000000) * 0\nvar n = 0\nfor i in 0..101 { n += scale(i) }",
            "(x * 100000000000000000)",
        ),
    ] {
        let response = run(source, 3);
        let diag = &response["diagnostics"][0];
        assert_eq!(diag["code"], "KS_OVERFLOW");
        let expected = source.find(location).unwrap();
        assert_eq!(diag["start"], expected);
        assert_eq!(diag["end"], expected + location.len());
    }
}

#[test]
fn repeated_immutable_inputs_keep_unicode_checks_and_final_partial_cycles() {
    let source = r#"
let rows = ["a|ä!", "b|🧭🐱!", "c|尾3h!"]
let names = ["ä", "🧭🐱", "尾3h"]
var n = 13
for i in 6..=200 {
    let index = i % 3
    let name = rows[index]->after("|")->before("!")
    assert(name == names[index])
    n -= name.length
}
echo n
for i in 143..7 by -1 {
    n += (i % 5) * 3
}
for i in 143..7 {
    n += 1
}
echo n
for i in -99..100 {
    n += i % 7
}
echo n
"#;
    let descending = (8..=143).map(|i| (i % 5) * 3).sum::<i64>();
    assert_eq!(
        run(source, 0)["result"]["output"],
        format!("-377\n{0}\n{0}", descending - 377)
    );
    let invalid = source.replace("尾3h!", "bad!");
    let failure = run(&invalid, 3);
    let diag = &failure["diagnostics"][0];
    assert_eq!(diag["code"], "KS_ASSERT");
    assert_eq!(diag["start"], invalid.find("assert(").unwrap());
}

// An exception can leave a periodic loop halfway through its sample. The
// handler's step count depends on the surrounding source, so sweep it.
fn interrupted(padding: usize, handler: usize) -> String {
    let pads: String = (0..padding)
        .map(|i| format!("            let p{i} = 0\n"))
        .collect();
    let handled: String = (0..handler)
        .map(|i| format!("        var h{i} = 0\n"))
        .collect();
    format!(
        r#"let rows = ["1", "x"]
var total = 0
var attempts = 0
var caught = 0
while attempts < 2 {{
    attempts += 1
    try {{
        for i in 0..100 {{
            let v = rows[i % 2]->toInt()
{pads}            total += v
        }}
    }} catch Type as e {{
        caught += 1
{handled}    }}
}}
echo "total={{total}} caught={{caught}}"
"#
    )
}

#[test]
fn a_caught_exception_discards_the_interrupted_loop_sample() {
    for padding in 0..30 {
        for handler in 0..3 {
            assert_eq!(
                run(&interrupted(padding, handler), 0)["result"]["output"],
                "total=2 caught=2",
                "{padding} {handler}"
            );
        }
    }
}

#[test]
fn non_periodic_reads_and_effects_are_never_skipped() {
    let source = r#"
var n = 0
var offset = 1
for i in 0..100 {
    let index = i % 3
    n += index + i
}
echo n
for i in 0..100 {
    let index = i % 2
    offset += 1
    n += index + offset
}
echo offset
echo n
for i in 0..100 {
    n += (i % 2) + (n % 5)
}
echo n
"#;
    let expected = (0..100).fold(10249, |n, i| n + (i % 2) + n % 5);
    assert_eq!(
        run(source, 0)["result"]["output"],
        format!("5049\n101\n10249\n{expected}")
    );
}

#[test]
fn overflowing_phase_of_a_repeated_cycle_is_not_masked_by_its_net_change() {
    // +100 and -99 leave only +1 per cycle. The intermediate result must
    // still fail even though the final sum would fit.
    let source = "var n = 9223372036854775700\nfor i in 0..200 { n += 100 - (i % 2) * 199 }";
    let response = run(source, 3);
    let diag = &response["diagnostics"][0];
    assert_eq!(diag["code"], "KS_OVERFLOW");
    assert_eq!(diag["start"], source.find("n +=").unwrap());
}

#[test]
fn immutable_prefixes_are_rechecked_for_each_invocation_and_counter_direction() {
    let source = r#"
fn sum(first: int, last: int, who: handle): int {
    var total = 11
    for i in first..last {
        let name = who.name
        assert(name.length > 0)
        total -= name.length - i
    }
    return total
}
echo sum(4, 14, @JoAn)
echo sum(13, 3, @KiM)
echo sum(-4, 6, @KiM)
"#;
    // A reversed range is empty, so the second total keeps its start value.
    assert_eq!(run(source, 0)["result"]["output"], "56\n11\n-14");
}

#[test]
fn transient_prefix_overflow_and_map_fields_cannot_be_assumed_safe() {
    for (source, code) in [
        (
            "var n = 9223372036854775705\nfor i in 0..120 { let k = 50\nn += k - i }",
            "KS_OVERFLOW",
        ),
        (
            "var n = 0\nlet m = {length: \"9\"}\nfor i in 0..50 { let j = i % 2\nn += m.length }",
            "KS_OPERATOR",
        ),
        (
            "let entries = [\"a\", \"b\"]\nvar total = 0\nfor i in 0..100 { let name = entries[i % 3]->trim()\ntotal += name.length }",
            "KS_INDEX",
        ),
    ] {
        let response = run(source, 3);
        assert_eq!(response["diagnostics"][0]["code"], code, "{source}");
    }
}
