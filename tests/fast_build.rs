#![cfg(feature = "fast-build")]

#[cfg(feature = "host")]
mod support;

use serde_json::{Value, json};
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ks-fast-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let project = Self(dir);
        project.write("main.test.kscript", source);
        project
    }

    fn write(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }

    fn cli(&self, action: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("PATH", "")
            .args([action, "main.test.kscript"]);
        cmd
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let out = self.cli(action).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        let mut reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        if status == 0 {
            reply["result"].take()
        } else {
            reply["diagnostics"][0].take()
        }
    }

    fn verify(&self, name: &str, expected: Result<&str, &str>) {
        let status = if expected.is_ok() { 0 } else { 3 };
        let vm = self.invoke("run", &["--gc-stats", "--locked"], status);
        let run = Command::new(self.0.join(name))
            .current_dir(&self.0)
            .arg("--gc-stats")
            .output()
            .unwrap();
        assert_eq!(run.status.code(), Some(status), "{run:?}");
        let stderr = String::from_utf8(run.stderr).unwrap();
        let (report, diagnostic) = stderr.split_once('\n').unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(report).unwrap()["gc"],
            vm["gc"]
        );
        match expected {
            Ok(text) => {
                assert_eq!(vm["output"], text);
                assert_eq!(run.stdout, format!("{text}\n").as_bytes());
                assert!(diagnostic.is_empty(), "{diagnostic}");
            }
            Err(message) => {
                assert_eq!(vm["code"], message.split_whitespace().next().unwrap());
                assert_eq!(diagnostic, format!("{message}\n"));
                assert!(run.stdout.is_empty());
            }
        }
    }
}

#[test]
fn one_shot_keeps_literals_as_data_and_checks_dynamic_bindings() {
    let project = Project::new(concat!(
        include_str!("../examples/language.kscript"),
        r#"
fn missing() => false
echo update(remove: "old", add: missing())
let amount = 1.25
assert(amount + 0.5 == 1.75)
echo '🧪 "); panic!("not code"); //'
"#
    ));
    let out = format!("one-shot{EXE_SUFFIX}");
    let mut args = vec!["--out", &out, "--fast"];
    if cfg!(fast_musl) {
        args.extend(["--target", "x86_64-unknown-linux-musl"]);
    }
    args.push("--locked");
    assert_eq!(project.invoke("build", &args, 3)["code"], "KS_LOCK_MISSING");
    assert!(!project.0.join(&out).exists());
    project.invoke("lock", &[], 0);
    assert_eq!(project.invoke("build", &args, 0)["executable"], out);
    project.verify(
        &out,
        Ok("joan at example.com\n5m30s\nadd report\n55\nremove old and notify\n🧪 \"); panic!(\"not code\"); //"),
    );
}

#[test]
fn scalar_output_keeps_literal_values_and_reports_the_failing_echo() {
    let project = Project::new("echo 5\necho 1.25\necho null\necho false\necho '🐜'");
    project.invoke("lock", &[], 0);
    let out = format!("values{EXE_SUFFIX}");
    project.invoke("build", &["--out", &out, "--fast", "--locked"], 0);
    project.verify(&out, Ok("5\n1.25\nnull\nfalse\n🐜"));

    // Both values fit individually. Their two newlines exceed the output budget.
    let line = format!("echo '{}'\n", "x".repeat(512 * 1024));
    project.write("main.test.kscript", &line.repeat(2));
    let out = format!("too-long{EXE_SUFFIX}");
    project.invoke("build", &["--out", &out, "--fast", "--locked"], 0);
    project.verify(&out, Err("KS_RESOURCE_LIMIT (function 0, instruction 3)"));
}

#[test]
fn locked_session_rechecks_modules_and_reuses_runtime_across_control_flow_changes() {
    const COST: &str = r#"
export type Qty with [int] { min: 1; max: 11; not: [4] }
export enum Unit { kg, pc }
export interface Row { unit: Unit, qty: Qty }
export fn total(row: Row, ship: bool = false): int {
    return row.qty * (ship ? 2 : 1)
}
"#;
    let project = Project::new(
        r#"import './cost.kscript' as cost
echo cost.total(ship, row: {qty: 3, unit: "pc"})"#,
    );
    project.write("cost.kscript", COST);
    project.invoke("lock", &[], 0);
    let mut child = project
        .cli("build")
        .args(["--session", "--fast", "--locked"])
        .env("TMPDIR", &project.0)
        .env("TMP", &project.0)
        .env("TEMP", &project.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut replies = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut request = |out: &str| {
        writeln!(child.stdin.as_mut().unwrap(), "{}", json!({"out":out})).unwrap();
        let line = replies.next().unwrap().unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["schemaVersion"], 1, "{reply}");
        if let Some(result) = reply.get("result") {
            assert_eq!(result["executable"], out, "{reply}");
        }
        reply
    };
    let first = format!("first{EXE_SUFFIX}");
    let second = format!("second{EXE_SUFFIX}");
    let fault = format!("fault{EXE_SUFFIX}");
    let built = request(&first);
    assert_eq!(built["result"]["reused"], false, "{built}");
    project.verify(&first, Ok("6"));

    project.write("cost.kscript", &COST.replace("2 : 1", "2 : 3"));
    // The application's own files are not pinned, so the edit builds.
    let edited = format!("edited{EXE_SUFFIX}");
    assert!(request(&edited).get("result").is_some());
    fs::remove_file(project.0.join(&edited)).unwrap();
    project.write(
        "main.test.kscript",
        "import './cost.kscript' as cost\necho cost.total(unknown: 1)",
    );
    let diagnostic = project.invoke("check", &["--locked"], 3);
    assert_eq!(request(&second)["diagnostics"][0], diagnostic);
    assert!(!project.0.join(&second).exists());
    project.write(
        "main.test.kscript",
        r#"import './cost.kscript' as cost
var n = 0
for i in 1..6 {
    if i == 4 { continue }
    n += cost.total({qty: i, unit: cost.Unit.kg})
}
echo n"#,
    );
    assert_eq!(request(&first)["diagnostics"][0]["code"], "KS_BUILD");
    let changed = request(&second);
    assert_eq!(changed["result"]["reused"], true, "{changed}");
    project.verify(&second, Ok("33"));

    project.write(
        "main.test.kscript",
        r#"import './cost.kscript' as cost
echo "partial"
let qty = 4
echo cost.total(ship, row: {qty: qty, unit: "pc"})"#,
    );
    let checked = request(&fault);
    assert_eq!(checked["result"]["reused"], true, "{checked}");
    project.verify(&fault, Err("KS_REFINEMENT (function 0, instruction 7)"));

    // Project files cannot substitute an archive for the built-in runtime.
    fs::write(project.0.join("libkscript_image.rlib"), b"damaged").unwrap();
    project.write(
        "main.test.kscript",
        "import './cost.kscript' as cost\necho cost.total({qty: 3, unit: 'kg'})",
    );
    let repaired = format!("repaired{EXE_SUFFIX}");
    let rebuilt = request(&repaired);
    assert_eq!(rebuilt["result"]["reused"], true, "{rebuilt}");
    project.verify(&repaired, Ok("9"));
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());

    // Earlier outputs stay independent of source edits and session lifetime.
    let run = Command::new(project.0.join(first)).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"6\n");
}

#[test]
fn copy_requires_explicit_grants() {
    let project = Project::new(include_str!("../examples/copy.kscript"));
    let out = format!("copy{EXE_SUFFIX}");
    project.invoke("build", &["--out", &out], 0);
    let run = Command::new(project.0.join(out)).output().unwrap();
    assert_eq!(run.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&run.stderr).contains("KS_GRANT"));
}

#[cfg(feature = "host")]
#[test]
fn approved_adapter_still_needs_grants() {
    let project = Project::new("import 'kscript/io' as io\necho io.readText('name')");
    support::needs_released_catalogue!();
    support::adapter("io", &project.0.join("io"));
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"kscript/io":{"path":"io"}}}"#,
    );
    project.invoke("check", &[], 0);
    let out = format!("reader{EXE_SUFFIX}");
    project.invoke("build", &["--out", &out, "--fast"], 0);
    project.write("name", "ok");
    #[cfg(fast_gnu_host)]
    {
        let interpreter = b"ld-linux-x86-64.so.2";
        let uses_glibc = |executable: &str| {
            fs::read(project.0.join(executable))
                .unwrap()
                .windows(interpreter.len())
                .any(|bytes| bytes == interpreter)
        };
        assert!(uses_glibc(&out));
        project.invoke(
            "build",
            &[
                "--out",
                "static-reader",
                "--fast",
                "--target",
                "x86_64-unknown-linux-musl",
            ],
            0,
        );
        assert!(!uses_glibc("static-reader"));
        let reader = Command::new(project.0.join("static-reader"))
            .env("PATH", "")
            .arg("--read")
            .arg(project.0.canonicalize().unwrap())
            .output()
            .unwrap();
        assert!(reader.status.success(), "{reader:?}");
        assert_eq!(reader.stdout, b"ok\n");
    }
    let mut run = Command::new(project.0.join(out));
    run.current_dir(&project.0).env("PATH", "");
    let denied = run.output().unwrap();
    assert_eq!(denied.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&denied.stderr).contains("KS_GRANT"));
    // On macOS TMPDIR can be under /var, a symlink to /private/var.
    // Host grants deliberately reject symlinks in any path component.
    let root = project.0.canonicalize().unwrap();
    let allowed = run.arg("--read").arg(root).output().unwrap();
    assert!(allowed.status.success(), "{allowed:?}");
    assert_eq!(allowed.stdout, b"ok\n");
}

#[test]
fn default_developer_build_works_without_a_toolchain_or_the_sources() {
    for length in [2, 5000, 300000] {
        let text = "x".repeat(length);
        let project = Project::new(&format!("let message = '{text}'\necho message"));
        let out = format!("standalone{EXE_SUFFIX}");
        project.invoke("build", &["--out", &out], 0);
        fs::remove_file(project.0.join("main.test.kscript")).unwrap();
        let run = Command::new(project.0.join(out))
            .env("PATH", "")
            .output()
            .unwrap();
        assert!(run.status.success());
        assert_eq!(run.stdout, format!("{text}\n").as_bytes());
    }
}

#[test]
fn unused_functions_stay_out_of_the_image() {
    const USED: &str = "export fn used(n: int): int { return helper(n) }\nfn helper(n: int): int { return n + 1 }\n";
    let project = Project::new("import './lib.kscript' as lib\necho lib.used(41)");
    let out = format!("app{EXE_SUFFIX}");
    let size = |library: &str| {
        project.write("lib.kscript", library);
        project.invoke("lock", &[], 0);
        let _ = fs::remove_file(project.0.join(&out));
        project.invoke("build", &["--out", &out, "--fast", "--locked"], 0);
        project.verify(&out, Ok("42"));
        fs::metadata(project.0.join(&out)).unwrap().len()
    };
    let small = size(USED);
    let unused: String = (0..400)
        .map(|i| {
            format!("export fn unused{i}(n: int): int {{ let a = n * {i}\n return a + {i} }}\n")
        })
        .collect();
    let large = size(&format!("{unused}{USED}"));
    // Each kept function costs hundreds of bytes.
    assert!(large < small + 4096, "{small} -> {large}");
}

#[test]
fn pruning_keeps_functions_reached_without_a_direct_call() {
    let project = Project::new(
        r#"
import './lib.kscript' as lib
fn apply(f: function, n: int) => f(n)
let f = lib.twice
echo apply(f, 2)
echo apply(fn(n: int) => lib.thrice(n), 2)
let box = lib.Box(size: 5)
echo box->grown()
echo lib.run(3)
"#,
    );
    project.write(
        "lib.kscript",
        r#"
export fn unused(): int => 0
export fn twice(n: int): int => n * 2
export fn thrice(n: int): int => n * 3
export fn run(n: int): int {
    let add = fn(m: int) => twice(m) + 1
    return add(n)
}
export interface Box {
    size: int
    fn grown(): int => twice(this.size)
}
"#,
    );
    project.invoke("lock", &[], 0);
    let out = format!("app{EXE_SUFFIX}");
    project.invoke("build", &["--out", &out, "--fast", "--locked"], 0);
    project.verify(&out, Ok("4\n6\n10\n7"));
}

/// A library that a program loads is in the memory of each one that runs.
#[test]
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn a_built_program_does_not_load_the_unwinding_library() {
    let project = Project::new("echo 1");
    project.invoke("build", &["--out", "app"], 0);
    let app = fs::read(project.0.join("app")).unwrap();
    let names = |library: &[u8]| app.windows(library.len()).any(|part| part == library);
    assert!(names(b"libc.so"));
    assert!(!names(b"libgcc_s.so"));
}
