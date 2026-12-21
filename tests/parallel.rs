// The sequential reference for plan step 11: independent bindings run one
// after another on the VM and both standalone builds. A bounded join must
// match these results, failures and shared request limits. Rules:
// plans/plan-runtime.md, section 1.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ks-join-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let script = Self(path);
        fs::write(script.0.join("main.kscript"), source).unwrap();
        script
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        let mut data: Value = serde_json::from_slice(&out.stdout).unwrap();
        if status == 0 {
            data["result"].take()
        } else {
            data["diagnostics"][0].take()
        }
    }

    /// Every standalone backend this CLI can produce, run once each.
    fn standalone(&self) -> Vec<Output> {
        let mut modes = vec!["--native"];
        if cfg!(feature = "fast-build") {
            modes.push("--fast");
        }
        modes
            .into_iter()
            .map(|mode| {
                let binary = self
                    .0
                    .join(format!("app{mode}{}", std::env::consts::EXE_SUFFIX));
                self.invoke("build", &["--out", binary.to_str().unwrap(), mode], 0);
                Command::new(binary).output().unwrap()
            })
            .collect()
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn succeeds(source: &str, expected: &str) {
    let script = Script::new(source);
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    for out in script.standalone() {
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), expected);
    }
}

/// Fails with `code` on every backend, prints nothing and, on the VM, points
/// at the source line that holds `marker`.
fn stops(source: &str, code: &str, marker: &str) {
    let script = Script::new(source);
    let error = script.invoke("run", &[], 3);
    assert_eq!(error["code"], code, "{error}");
    let start = usize::try_from(error["start"].as_u64().unwrap()).unwrap();
    let line = source[..start].rfind('\n').map_or(0, |n| n + 1);
    let line = source[line..].lines().next().unwrap();
    assert!(line.contains(marker), "{marker}: {line}");
    for out in script.standalone() {
        assert_eq!(out.status.code(), Some(3), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(code),
            "{out:?}"
        );
    }
}

#[test]
fn independent_bindings_give_one_typed_result() {
    succeeds(
        r#"
struct Summary {
    heading: string
    estimate: int
    note: string?
}
fn formatHeading(title: string): string => "Issue: {title}"
fn estimatePoints(title: string): int => title.length + 2
fn note(title: string): string? => null

let title = "café"
let heading = formatHeading(title)
let estimate = estimatePoints(title)
let summary = Summary(heading: heading, estimate: estimate, note: note(title))
echo summary.note == null
echo "{summary.heading} ({summary.estimate})"
"#,
        "true\nIssue: café (6)",
    );
}

#[test]
fn the_first_failure_in_declaration_order_is_reported_alone() {
    let functions = r#"
fn overflows(n: int): int => n * 9223372036854775807 // overflow
fn outside(n: int): int => [n][n] // index
"#;
    stops(
        &format!("{functions}let a = overflows(2)\nlet b = outside(2)\necho a + b"),
        "KS_OVERFLOW",
        "// overflow",
    );
    stops(
        &format!("{functions}let a = outside(2)\nlet b = overflows(2)\necho a + b"),
        "KS_INDEX",
        "// index",
    );
    // A later failure returns no earlier result and no partial record.
    stops(
        &format!("{functions}let a = overflows(1)\nlet b = outside(2)\necho a\necho b"),
        "KS_INDEX",
        "// index",
    );
}

// Each entry fits the request step budget alone. Together they do not, so a
// join must charge its children against one shared budget.
#[test]
fn entries_share_one_step_budget() {
    let burn = r#"
fn burn(n: int): int {
    var total = 0
    for i in 0..n {
        if i > total { total += 1 }
    }
    return total
}
"#;
    let n = 2_500_000;
    succeeds(&format!("{burn}let a = burn({n})\necho a > 0"), "true");
    let script = Script::new(&format!(
        "{burn}let a = burn({n})\nlet b = burn({n})\necho a + b"
    ));
    assert_eq!(script.invoke("run", &[], 3)["code"], "KS_STEP_LIMIT");
    for out in script.standalone() {
        assert_eq!(out.status.code(), Some(3), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("KS_STEP_LIMIT"));
    }
}

// Depth is what is live at once: siblings do not add up, and one entry over
// the frame limit fails.
#[test]
fn call_depth_is_per_entry_and_bounded() {
    let down = "fn down(n: int): int => n == 0 ? 0 : down(n - 1) // recurse\n";
    succeeds(
        &format!("{down}let a = down(250)\nlet b = down(250)\necho a + b"),
        "0",
    );
    stops(
        &format!("{down}let a = down(10)\nlet b = down(300)\necho a + b"),
        "KS_RESOURCE_LIMIT",
        "// recurse",
    );
}

// `parallel` is planned as a contextual word, so these programs must keep
// their meaning.
#[test]
fn parallel_stays_an_ordinary_name() {
    succeeds(
        r#"
fn parallel(n: int): int => n + 1
let parallelism = { parallel: 2 }
echo parallel(parallelism.parallel)
"#,
        "3",
    );
    succeeds("let parallel = true\nif parallel { echo parallel }", "true");
}
