// Plan step 11: `parallel { .. }` and its sequential reference. Entries run
// one after another on the VM and both standalone builds. A bounded join must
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

// `parallel` is contextual, so these programs keep their meaning.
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

// Declaration order, one record with a kind per field, and the enclosing
// bindings, narrowing and local functions all reach an entry.
#[test]
fn a_block_builds_one_typed_record() {
    succeeds(
        r#"
struct Summary { heading: string, estimate: int }
fn heading(title: string): string => "Issue: {title}"
let title = "x"
let note: string? = "n"
let double = fn(v: int) => v * 2
if note != null {
    let summary = parallel {
        heading: heading(title),
        estimate: double(title.length),
        note: note.length,
        all: [1, 2]->map(fn(v) => v + 1),
        inner: parallel { a: title }.a,
    }
    let typed: Summary = parallel { heading: summary.heading, estimate: summary.estimate }
    echo "{typed.heading} {typed.estimate} {summary.note} {summary.all} {summary.inner}"
}
"#,
        "Issue: x 2 1 [2, 3] x",
    );
}

#[test]
fn a_block_reports_the_first_failure_and_shares_the_step_budget() {
    stops(
        "fn overflows(n: int): int => n * 9223372036854775807 // overflow\n\
         fn outside(n: int): int => [n][n] // index\n\
         let r = parallel { a: overflows(2), b: outside(2) }\necho r.a",
        "KS_OVERFLOW",
        "// overflow",
    );
    let script = Script::new(
        "fn burn(n: int): int {\n var total = 0\n for i in 0..n { if i > total { total += 1 } }\n return total\n}\n\
         let r = parallel { a: burn(2500000), b: burn(2500000) }\necho r.a",
    );
    assert_eq!(script.invoke("run", &[], 3)["code"], "KS_STEP_LIMIT");
}

fn refused(source: &str, code: &str) {
    let error = Script::new(source).invoke("check", &[], 3);
    assert_eq!(error["code"], code, "{source}: {error}");
}

#[test]
fn an_entry_that_is_not_proved_independent_is_refused() {
    for source in [
        // A var binding, read or written, directly or through a local function.
        "var n = 1\nlet r = parallel { a: n }",
        "var n = 1\nlet r = parallel { a: [1]->map(fn(x) { n += x; return x }) }",
        "var n = 1\nlet add = fn(x: int) => x + n\nlet r = parallel { a: add(1) }",
        "var n = 1\nlet r = parallel { a: fn() => n }",
        // Output, followed through calls, including one declared later.
        "fn say(): int { echo 1; return 1 }\nfn mid(): int => say()\nlet r = parallel { a: mid() }",
        "fn a(): int => b()\nlet r = parallel { x: a() }\nfn b(): int { echo 2; return 1 }",
        "fn say(n: int): int { echo n; return n }\nlet r = parallel { a: [1]->map(say) }",
        // A target known only when the program runs.
        "fn one(): int => 1\nfn run(f: fn(): int): int => f()\nlet r = parallel { a: run(one) }",
        "fn one(): int => 1\nlet all = [one]\nlet r = parallel { a: all[0]() }",
    ] {
        refused(source, "KS_PARALLEL");
    }
}

#[test]
fn a_block_needs_unique_named_entries_that_cannot_see_each_other() {
    refused("let r = parallel { a: 1, a: 2 }", "KS_DUPLICATE");
    refused("let r = parallel { }", "KS_SYNTAX");
    refused("let r = parallel { 1 }", "KS_SYNTAX");
    refused("let r = parallel { a: 1, b: a }", "KS_NAME");
    refused("let r = parallel { a: 1 }\necho r.b", "KS_FIELD");
    refused(
        "fn f(n: int?): int { let r = parallel { a: n ?? return 1 }\n return r.a }",
        "KS_SYNTAX",
    );
}

#[test]
fn an_import_named_parallel_keeps_its_library_block() {
    let script = Script::new("import './lib.kscript' as parallel\necho parallel { a: 2 }");
    fs::write(
        script.0.join("lib.kscript"),
        "export fn block(a: int): int => a + 1\n",
    )
    .unwrap();
    assert_eq!(script.invoke("run", &[], 0)["output"], "3");
}

// The result's type is made by the compiler, so every path that looks a type
// up must cope with one that has no declaration.
#[test]
fn a_result_takes_methods_like_a_map() {
    succeeds(
        r#"
let r = parallel { a: 1, b: parallel { c: "x" } }
fn inside(n: int): string {
    let q = parallel { a: n }
    return q->toJson()
}
let make = fn() => parallel { a: 1 }
let all = [1, 2]->map(fn(v) => parallel { v: v })
let listed = [r, r]
let plain: map = r
echo r->toJson()
echo r->has("a")
echo r->keys()
echo r->set("z", 1)->keys()
echo r->merge({ q: 1 })->keys()
echo r.b->toJson()
echo inside(3)
echo make()->keys()
echo all->count(fn(i) => i.v > 1)
echo listed[0].a + plain->keys()->count(fn(k) => true)
"#,
        "{\"a\":1,\"b\":{\"c\":\"x\"}}\ntrue\n[a, b]\n[a, b, z]\n[a, b, q]\n\
         {\"c\":\"x\"}\n{\"a\":3}\n[a]\n1\n3",
    );
    refused("let r = parallel { a: 1 }\nr->nope()", "KS_METHOD");
}

// Each level names the one before twice. Spelled in full, the type name of
// the last would not fit in memory.
#[test]
fn a_deeply_shared_result_type_stays_small() {
    let mut source = String::from("let r0 = parallel { a: 1, b: 2 }\n");
    for i in 1..200 {
        let _ = std::fmt::Write::write_fmt(
            &mut source,
            format_args!("let r{i} = parallel {{ a: r{0}, b: r{0} }}\n", i - 1),
        );
    }
    source.push_str("let x: int = r199\n");
    let error = Script::new(&source).invoke("check", &[], 3);
    assert_eq!(error["code"], "KS_TYPE");
    assert!(error["message"].as_str().unwrap().len() < 400, "{error}");
}

// Entries may run on threads of their own, so what they use and return is
// copied. A copy without its cover would print the password.
#[test]
fn a_hidden_value_stays_hidden_into_and_out_of_a_block() {
    succeeds(
        r#"
struct Login { name: string, password: hidden string }
fn work(n: int): int {
    var total = 0
    for i in 0..n {
        if i > total { total += 1 }
    }
    return total
}
fn covered(login: Login): bool => work(20000) > 0 and login.password->isHidden()
fn same(login: Login): Login => work(20000) > 0 ? login : login
fn made(text: string): any => work(20000) > 0 ? text->hide() : null
let login: Login = {name: "ann", password: "s3cret-pw"}
let r = parallel {
    covered: covered(login),
    login: same(login),
    made: made("s3cret-tk"),
    all: [made("s3cret-tk")]
}
echo r.covered
echo r.login
echo r.made
echo r.all
echo r->toJson()
echo r.login.password->reveal()
"#,
        "true\n{name: ann, password: <hidden>}\n<hidden>\n[<hidden>]\n\
         {\"all\":[null],\"covered\":true,\"login\":{\"name\":\"ann\"}}\ns3cret-pw",
    );
}
