#![cfg(feature = "host")]
//! Raised value limits for a worker the application's manifest names, and for
//! nothing else.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};

const CLOCK: [&str; 2] = ["--deadline", "300"];

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    /// A `solve.kscript` with these limits, unless they are null.
    fn new(label: &str, source: &str, limits: Value) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-worker-limits-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        project.write("solve.kscript", source);
        project.limit(limits);
        project
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }

    fn limit(&self, limits: Value) {
        let mut manifest = json!({"schemaVersion": 1});
        if !limits.is_null() {
            manifest["workers"] = json!({"solve.kscript": limits});
        }
        self.write("kscript.json", &manifest.to_string());
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }

    fn lock(&self) {
        let output = self.cli(&["lock", "solve.kscript"]);
        assert!(output.status.success(), "{output:?}");
    }

    fn run(&self, flags: &[&str]) -> Output {
        self.cli(&[&["run", "solve.kscript"], flags].concat())
    }

    /// Lock, then run with a deadline.
    fn solve(&self) -> Output {
        self.lock();
        self.run(&CLOCK)
    }
}

fn answer(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

/// The code a run ended with, from its diagnostic or a bare stop.
fn code(output: &Output) -> String {
    assert!(!output.status.success(), "{output:?}");
    match answer(output)["diagnostics"][0]["code"].as_str() {
        Some(code) => code.to_owned(),
        None => {
            let text = String::from_utf8_lossy(&output.stderr);
            text.split_whitespace().next().unwrap_or("").to_owned()
        }
    }
}

fn echoed(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    answer(output)["result"]["output"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn limits() -> Value {
    json!({"items": 50_000, "textMiB": 2, "memoryMiB": 64})
}

const ITEMS: &str = "var items: list = []
for i in 0..50000 { items[i] = i }
echo items.length
";
const TEXT: &str = "echo 'x'->repeat(2000000).length\n";

#[test]
fn only_the_named_entry_gets_raised_limits() {
    for (label, source, expected) in [("items", ITEMS, "50000"), ("text", TEXT, "2000000")] {
        let project = Project::new(label, source, Value::Null);
        assert_eq!(code(&project.solve()), "KS_VALUE_LIMIT");
        project.limit(limits());
        assert_eq!(echoed(&project.solve()), expected);
        // The same code under another entry, and imported by one.
        project.write("other.kscript", source);
        assert!(project.cli(&["lock", "other.kscript"]).status.success());
        let output = project.cli(&["run", "other.kscript", "--deadline", "300"]);
        assert_eq!(code(&output), "KS_VALUE_LIMIT");
    }
}

#[test]
fn importing_a_workers_file_raises_nothing() {
    let source = "export fn size(): int {
    var items: list = []
    for i in 0..50000 { items[i] = i }
    return items.length
}
";
    let project = Project::new("imported", source, limits());
    project.write(
        "web.kscript",
        "import \"./solve.kscript\" as solve\necho solve.size()\n",
    );
    assert!(project.cli(&["lock", "web.kscript"]).status.success());
    let output = project.cli(&["run", "web.kscript", "--deadline", "300"]);
    assert_eq!(code(&output), "KS_VALUE_LIMIT");
}

#[test]
fn a_value_one_past_its_limit_is_refused() {
    let at = |n: usize| format!("let items = 0..{n}\necho items.length\n");
    let project = Project::new("edge", &at(50_000), limits());
    assert_eq!(echoed(&project.solve()), "50000");
    project.write("solve.kscript", &at(50_001));
    assert_eq!(code(&project.run(&CLOCK)), "KS_VALUE_LIMIT");
    let text = |n: usize| format!("echo 'x'->repeat({n}).length\n");
    project.write("solve.kscript", &text(2 << 20));
    assert_eq!(echoed(&project.run(&CLOCK)), (2 << 20).to_string());
    project.write("solve.kscript", &text((2 << 20) + 1));
    assert_eq!(code(&project.run(&CLOCK)), "KS_VALUE_LIMIT");
}

#[test]
fn a_limit_outside_the_compiled_range_is_refused() {
    let project = Project::new("range", "echo 1\n", Value::Null);
    let most = json!({"items": 8_388_608, "textMiB": 64, "memoryMiB": 2048});
    let least = json!({"items": 10_000, "textMiB": 1, "memoryMiB": 64});
    for good in [
        most,
        least,
        json!({"items": 20_000, "memoryMiB": 64}),
        json!({"textMiB": 2, "memoryMiB": 64}),
    ] {
        project.limit(good);
        assert_eq!(echoed(&project.solve()), "1");
    }
    for bad in [
        json!({"items": 8_388_609, "memoryMiB": 64}),
        json!({"items": 9_999, "memoryMiB": 64}),
        json!({"textMiB": 65, "memoryMiB": 64}),
        json!({"textMiB": 0, "memoryMiB": 64}),
        json!({"items": 20_000, "memoryMiB": 2049}),
        json!({"items": 20_000, "memoryMiB": 63}),
        // Memory is always stated, and never alone.
        json!({"items": 20_000}),
        json!({"textMiB": 2}),
        json!({"memoryMiB": 64}),
        json!({"items": "20000", "memoryMiB": 64}),
        json!({"items": 20_000.5, "memoryMiB": 64}),
        json!({"items": -1, "memoryMiB": 64}),
        json!({"items": 18_446_744_073_709_551_615u64, "memoryMiB": 64}),
        json!({"textMiB": 18_446_744_073_709_551_615u64, "memoryMiB": 64}),
        json!({"items": 20_000, "memoryMiB": 64, "steps": 9}),
        json!({}),
        json!(true),
    ] {
        project.limit(bad.clone());
        assert_eq!(code(&project.run(&CLOCK)), "KS_MANIFEST", "{bad}");
    }
    for file in ["../solve.kscript", "a/solve.kscript", "solve", ""] {
        let manifest = json!({"schemaVersion": 1, "workers": {file: limits()}});
        project.write("kscript.json", &manifest.to_string());
        assert_eq!(code(&project.run(&CLOCK)), "KS_MANIFEST", "{file}");
    }
}

#[test]
fn a_dependency_cannot_raise_limits() {
    let project = Project::new("library", "echo 1\n", Value::Null);
    fs::create_dir(project.0.join("lib")).unwrap();
    project.write(
        "solve.kscript",
        "import \"acme/lib\" as lib\necho lib.one()\n",
    );
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib"}}}"#,
    );
    project.write("lib/index.kscript", "export fn one(): int => 1\n");
    let mut library = json!({"schemaVersion": 1, "name": "acme/lib", "kind": "library",
        "version": "1.0.0", "exports": {".": "index.kscript"}});
    project.write("lib/kscript.json", &library.to_string());
    assert_eq!(echoed(&project.solve()), "1");
    library["workers"] = json!({"solve.kscript": limits()});
    project.write("lib/kscript.json", &library.to_string());
    let output = project.cli(&["lock", "solve.kscript"]);
    assert_eq!(code(&output), "KS_MANIFEST");
}

#[test]
fn a_raised_worker_needs_a_deadline_and_cannot_serve() {
    let project = Project::new("flags", "echo 'zq9marker'\n", limits());
    project.lock();
    let refused: &[&[&str]] = &[
        &[],
        &["--gc-stats"],
        &["--steps", "9"],
        &["--deadline", "901"],
        &["--deadline", "5", "--listen", "127.0.0.1:0"],
        &["--serve", "--listen", "127.0.0.1:0"],
        &["--serve", "--listen", "127.0.0.1:0", "--deadline", "5"],
        &["--serve", "--workers", "2", "--listen", "127.0.0.1:0"],
        // No flag raises a value limit.
        &["--items", "20000", "--deadline", "5"],
    ];
    for flags in refused {
        let output = project.run(flags);
        assert_eq!(code(&output), "KS_GRANT", "{flags:?}");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(!text.contains("zq9marker"), "{flags:?}");
    }
    let output = project.cli(&["serve", "solve.kscript", "--port", "0"]);
    assert_eq!(code(&output), "KS_GRANT");
}

#[test]
fn raising_a_limit_needs_a_reviewed_lock() {
    let project = Project::new("lock", "echo 1\n", limits());
    assert_eq!(code(&project.run(&CLOCK)), "KS_LOCK_MISSING");
    assert_eq!(echoed(&project.solve()), "1");
    let mut wider = limits();
    wider["items"] = json!(60_000);
    project.limit(wider);
    let output = project.run(&CLOCK);
    assert_eq!(code(&output), "KS_LOCK_DRIFT");
    assert_eq!(
        answer(&output)["diagnostics"][0]["grant"],
        json!(["workers.solve.kscript.items:60000"])
    );
    // Lowering one needs no review, except under --locked.
    let mut narrower = limits();
    narrower["items"] = json!(20_000);
    project.limit(narrower);
    let output = project.run(&["--deadline", "300", "--locked"]);
    assert_eq!(code(&output), "KS_LOCK_DRIFT");
    assert_eq!(echoed(&project.run(&CLOCK)), "1");
}

// Each keeps far less in any one value than its items or text allow.
const HOARDS: [(&str, &str); 7] = [
    ("lists", "kept[i] = [i, i]"),
    ("maps", "kept[i] = {x: i}"),
    ("texts", "kept[i] = \"abcdefghijklmnopqrstuvwxyz{i}\""),
    ("hidden", "kept[i] = i->hide()"),
    ("copies", "kept[i] = big->reverse()"),
    // Held by a capture, not by a collection.
    ("captures", "kept[i] = hold(\"{wide}{i}\"->toBytes())"),
    ("hexes", "let h: hex = wide\n kept[i] = hold(h)"),
];

#[test]
fn memory_is_bounded_whatever_holds_it() {
    let limits = json!({"items": 8_388_608, "textMiB": 64, "memoryMiB": 64});
    for (label, step) in HOARDS {
        let source = format!(
            "fn hold(x: any) {{ return fn() => x }}
let wide = 'a'->repeat(100000)\nlet big = 0..100000\nvar kept: list = []\nfor i in 0..8000000 {{ {step} }}\necho kept.length\n"
        );
        let project = Project::new(label, &source, limits.clone());
        assert_eq!(code(&project.solve()), "KS_MEMORY_LIMIT", "{label}");
    }
}

// One step builds millions of values, so no check comes between them.
#[test]
fn one_operation_cannot_pass_the_memory_bound() {
    let limits = json!({"items": 8_388_608, "memoryMiB": 128});
    let source = "let rows = (0..2000000)->chunk(1)\necho rows.length\n";
    let project = Project::new("operation", source, limits);
    let output = project.solve();
    assert_eq!(code(&output), "KS_MEMORY_LIMIT");
    // Ended there, not at the check that follows.
    assert!(output.stdout.is_empty(), "{output:?}");
}

#[test]
fn memory_that_is_let_go_can_be_used_again() {
    let source = "var kept: list = [0]
var rows: map = {}
for i in 0..400000 {
    kept[0] = [i, \"abcdefghijklmnopqrstuvwxyz{i}\", i->hide()]
    rows[\"k{i % 10}\"] = {x: i}
}
echo kept.length + rows.length
";
    let limits = json!({"items": 20_000, "memoryMiB": 64});
    let project = Project::new("reuse", source, limits);
    assert_eq!(echoed(&project.solve()), "11");
}

#[test]
fn step_and_time_budgets_still_apply() {
    let limits = json!({"items": 400_000, "memoryMiB": 256});
    let project = Project::new("budgets", ITEMS, limits);
    project.lock();
    let output = project.run(&["--deadline", "300", "--steps", "1000"]);
    assert_eq!(code(&output), "KS_STEP_LIMIT");
    // One quadratic operation, a single step.
    let slow = "echo (0..400000)->unique()->length\n".replace("->length", ".length");
    project.write("solve.kscript", &slow);
    let started = Instant::now();
    assert_eq!(code(&project.run(&["--deadline", "1"])), "KS_TIMEOUT");
    assert!(started.elapsed() < Duration::from_secs(30));
}

// A list that holds one list twice doubles at each level. Memory never sees
// it, so its rendered size stays bounded, or comparing two would never end.
#[test]
fn a_shared_value_cannot_double_without_end() {
    let source = "fn chain(): list {
    var at: list = [1]
    for i in 0..60 { at = []->push(at, at) }
    return at
}
echo chain() == chain()
";
    let project = Project::new("doubling", source, limits());
    assert_eq!(code(&project.solve()), "KS_VALUE_LIMIT");
}

/// A package with the file operations, for what leaves the program.
fn files(label: &str, source: &str) -> Project {
    let project = Project::new(label, "", Value::Null);
    fs::create_dir(project.0.join("files")).unwrap();
    fs::create_dir(project.0.join("data")).unwrap();
    project.write(
        "solve.kscript",
        &format!("import \"acme/files\" as files\n{source}"),
    );
    project.write(
        "files/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/files","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"}}"#,
    );
    project.write(
        "files/index.kscript",
        "export fn read(name: string): string => hostRead(name)
export fn save(name: string, text: string) { hostWrite(name, text) }
",
    );
    let manifest = json!({"schemaVersion": 1, "workers": {"solve.kscript": limits()},
        "dependencies": {"acme/files": {"path": "files", "host": ["read", "write"]}}});
    project.write("kscript.json", &manifest.to_string());
    project.lock();
    project
}

#[test]
fn what_enters_or_leaves_the_program_keeps_its_own_limit() {
    let grants = ["--deadline", "300", "--read", "data", "--write", "data"];
    let project = files("output", "files.save(\"a\", 'x'->repeat(1048576))\n");
    let output = project.run(&grants);
    assert!(output.status.success(), "{output:?}");
    let project = files("write", "files.save(\"a\", 'x'->repeat(1048577))\n");
    assert_eq!(code(&project.run(&grants)), "KS_VALUE_LIMIT");
    let project = files("read", "echo files.read(\"big\").length\n");
    project.write("data/big", &"x".repeat((1 << 20) + 1));
    assert_eq!(code(&project.run(&grants)), "KS_VALUE_LIMIT");
    // An input past it comes in as parts.
    let parts =
        "var text = ''\nfor i in 0..2 { text = text + files.read(\"part\") }\necho text.length\n";
    let project = files("parts", parts);
    project.write("data/part", &"x".repeat(1 << 20));
    assert_eq!(echoed(&project.run(&grants)), "2097152");
    let project = files("echo", "echo 'x'->repeat(1048577)\n");
    assert_eq!(code(&project.run(&grants)), "KS_RESOURCE_LIMIT");
    let project = files("bytes", "echo 'x'->repeat(1048577)->toBytes().length\n");
    assert_eq!(code(&project.run(&grants)), "KS_VALUE_LIMIT");
}

fn start(app: &Path, flags: &[&str]) -> Output {
    Command::new(app).args(flags).output().unwrap()
}

/// A built worker holds the limits its lock pinned, with or without host calls.
fn built(extra: &[&str]) {
    let label = if extra.is_empty() { "native" } else { "fast" };
    let project = Project::new(label, ITEMS, limits());
    project.lock();
    let app = project
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let target = app.to_str().unwrap().to_owned();
    let build = || {
        let output = project.cli(&[&["build", "solve.kscript", "--out", &target], extra].concat());
        assert!(output.status.success(), "{output:?}");
    };
    build();
    let output = start(&app, &CLOCK);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "50000");
    for flags in [
        &[][..],
        &["--steps", "9"],
        &["--deadline", "5", "--listen", "127.0.0.1:0"],
        &["--serve", "--listen", "127.0.0.1:0"],
    ] {
        assert_eq!(code(&start(&app, flags)), "KS_GRANT", "{flags:?}");
    }
    let hoard = "var kept: list = []
for i in 0..50000 { kept[i] = 'x'->repeat(10000) }
echo kept.length
";
    project.write("solve.kscript", hoard);
    fs::remove_file(&app).unwrap();
    build();
    assert_eq!(code(&start(&app, &CLOCK)), "KS_MEMORY_LIMIT");
}

#[test]
fn a_native_build_keeps_the_limits() {
    built(&[]);
}

#[cfg(feature = "fast-build")]
#[test]
fn a_fast_build_keeps_the_limits() {
    built(&["--fast"]);
}
