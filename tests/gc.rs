use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn check(source: &str, expected: Result<&str, &str>, created: usize, peak: usize) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "ks-gc-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).unwrap();
    let dir = Fixture(path);
    let script = dir.0.join("main.kscript");
    let binary = dir.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    fs::write(&script, source).unwrap();
    let cli = |command: &str, args: &[&str], status: i32| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.arg(command).arg(&script).args(args);
        if command == "build" {
            cmd.arg("--out").arg(&binary);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let status = if expected.is_ok() { 0 } else { 3 };
    let gc = json!({
        "strategy": "referenceCounting",
        "created": created,
        "reclaimed": created,
        "peakLive": peak,
        "live": 0,
    });

    // Instrumentation is optional. Removing the report must recover the
    // ordinary result or diagnostic, even during a checked failure.
    cli("lock", &[], 0);
    let mut vm = cli("run", &["--gc-stats", "--locked"], status);
    let record = if expected.is_ok() {
        &mut vm["result"]
    } else {
        &mut vm["diagnostics"][0]
    };
    let report = record.as_object_mut().unwrap().remove("gc").unwrap();
    assert_eq!(report, gc);
    assert_eq!(vm, cli("run", &[], status));

    cli("build", &[], 0);
    let native = Command::new(&binary).arg("--gc-stats").output().unwrap();
    assert_eq!(native.status.code(), Some(status), "{native:?}");
    let stderr = String::from_utf8(native.stderr).unwrap();
    let (report, diagnostic) = stderr.split_once('\n').unwrap();
    assert_eq!(serde_json::from_str::<Value>(report).unwrap()["gc"], gc);
    let plain = Command::new(&binary).output().unwrap();
    assert_eq!(plain.status, native.status);
    assert_eq!(plain.stdout, native.stdout);
    assert_eq!(plain.stderr, diagnostic.as_bytes());
    match expected {
        Ok(text) => {
            assert_eq!(vm["result"]["output"], text);
            assert_eq!(native.stdout, format!("{text}\n").as_bytes());
            assert!(diagnostic.is_empty());
        }
        Err(code) => {
            assert_eq!(vm["diagnostics"][0]["code"], code);
            assert_eq!(diagnostic.split_whitespace().next(), Some(code));
            assert!(native.stdout.is_empty());
        }
    }
}

#[test]
fn loop_live_set_stays_bounded_on_continue_and_fallthrough() {
    check(
        include_str!("../examples/bench/gc.kscript"),
        Ok("2500000000"),
        200_000,
        2,
    );
}

#[test]
fn aliases_survive_return_scope_exit_and_reassignment() {
    check(
        r#"
fn makeRow(): map {
    let data = [7, 8]
    let row = {first: data, second: data}
    if true {
        let alias = row
        return alias
    }
    return {}
}
var row = makeRow()
let saved = row.second
row = {}
echo saved[1]
"#,
        Ok("8"),
        3,
        3,
    );
}

#[test]
fn break_releases_nested_roots_and_loop_collection() {
    // Two consecutive graphs of four objects. Even a single root left
    // over from the loop would raise the peak in the second graph.
    check(
        r#"
for item in [[1]] {
    let row = {value: item}
    if true {
        let nested = [row]
        break
    }
}
let later = [{value: [[2]]}]
echo later[0].value[0][0]
"#,
        Ok("2"),
        8,
        4,
    );
}

#[test]
fn error_releases_operand_stack_and_call_frames() {
    check(
        r#"
fn fail(items: list) {
    let snapshot = {saved: items}
    return snapshot.saved[10]
}
let roots = [1]
echo [[roots], fail(roots)]
"#,
        Err("KS_INDEX"),
        3,
        3,
    );
}

#[test]
fn count_lists_created_by_methods_and_range_expressions() {
    check(
        r#"
let sequence = 0..3
let names = "Sam,Jo"->split(",")
let shares = GBP1.00->split(2)
let data = {names: names, shares: shares}
let keys = data->keys()
let items = data->values()
echo "{sequence.length} {keys.length} {items[0][1]}"
"#,
        Ok("3 2 Jo"),
        6,
        6,
    );
}

#[test]
fn strings_and_scalars_are_outside_collection_counts() {
    check(r#"echo "π {1 + 1} {true}""#, Ok("π 2 true"), 0, 0);
}
