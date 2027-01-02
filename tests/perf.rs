use crate::support::program::stood;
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
            "ks-scalar-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let script = Self(path);
        fs::write(script.0.join("main.test.kscript"), source).unwrap();
        script
    }

    fn binary(&self) -> PathBuf {
        self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX))
    }

    fn invoke(&self, action: &str, status: i32) -> Value {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.arg(action).arg(self.0.join("main.test.kscript"));
        if action == "build" {
            cmd.arg("--out").arg(self.binary());
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        let mut data: Value = serde_json::from_slice(&out.stdout).unwrap();
        if status == 0 {
            data["result"].take()
        } else {
            data["diagnostics"][0].take()
        }
    }

    fn native(&self, status: i32) -> Output {
        self.invoke("build", 0);
        let out = Command::new(self.binary()).output().unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        out
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn text_parts_preserve_unicode_and_aliased_indexed_values() {
    let script = Script::new(
        r#"
let rows = ["🧭|é|尾", "a longer shared string|🧭🐱|tail"]
let i = 1
let item = rows[i]
let sep = "|"
assert(item->after(sep)->before(sep) == "🧭🐱")
assert(item->after(sep, true) == "tail")
assert(item->before(sep, true) == "a longer shared string|🧭🐱")
assert(rows[0]->after("🧭|")->before("|") == "é")
assert(item->after("🧭") == "🐱|tail")
assert(item->before("", true) == item and item->after("missing") == item)
assert("aaa"->after("aa") == "a" and "aaa"->before("aa", true) == "a")
assert("x|"->after("|") == "" and "|x"->before("|") == "")
let fields = { name: item }
let key = "name"
assert(fields[key] == rows[i] and rows[i] == "a longer shared string|🧭🐱|tail")
let other = ["zero", "one"]
assert((i == 1 ? rows : other)[i] == item)
assert((i == 0 ? rows : other)[i] == "one")
let text = rows[0]
assert(text[i] == "|")
echo rows[i]
"#,
    );
    let expected = "a longer shared string|🧭🐱|tail";
    assert_eq!(script.invoke("run", 0)["output"], expected);
    assert_eq!(script.native(0).stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn borrowed_index_preserves_the_failing_instruction() {
    let script = Script::new("let xs = [1]\nlet i = -1\necho xs[i]");
    let error = script.invoke("run", 3);
    assert_eq!(error["code"], "KS_INDEX");
    let code = script.invoke("bytecode", 0);
    let index = &code["bodies"][0]["instructions"][8];
    assert_eq!(index["op"], "Index");
    assert_eq!(error["start"], index["start"]);
    assert_eq!(error["end"], index["end"]);
    let generated = script.invoke("emit-rust", 0);
    let source = generated["source"].as_str().unwrap();
    assert!(source.contains("s.tick_at(0,7,1)?;"));
    assert!(source.contains("s.tick_at(0,8,2)?;"));
    let out = script.native(3);
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.starts_with(&stood(&error)), "{stderr}");
}

#[test]
fn scalar_calls_honor_argument_layout_and_fall_back_at_branches_and_effects() {
    let script = Script::new(
        r#"
fn subtract(a: int, b: int = 2): int => a - b
fn affine(x: int): int => x * 2 + 1
fn noisy(x: int): int { echo x; return x * x }
var total = 0
for i in 0..3 {
    total += subtract(b: 1, a: affine(i)) * subtract(3)
}
let viewed = noisy(4)
let chosen = true ? total + 1 : 9223372036854775807 + 1
echo total
echo viewed
echo chosen
"#,
    );
    let generated = script.invoke("emit-rust", 0);
    let source = generated["source"].as_str().unwrap();
    assert!(source.contains("s.tick_at(1,2,"));
    assert!(source.contains("s.tick_at(2,4,"));
    assert!(source.contains("let result=f3(s,next);s.leave(next);result.map_err("));
    assert_eq!(script.invoke("run", 0)["output"], "4\n6\n16\n7");
    assert_eq!(script.native(0).stdout, b"4\n6\n16\n7\n");
}

#[test]
fn checked_failures_keep_the_original_operation_and_location() {
    for (input, code, body, pc) in [
        ("3037000500", "KS_OVERFLOW", 1, 2),
        ("2", "KS_OVERFLOW", 0, 5),
        ("[\"x\"][0]", "KS_TYPE", 0, 7),
    ] {
        let script = Script::new(&format!(
            "fn square(x: int): int => x * x\nvar n = 9223372036854775807\nn += square({input})"
        ));
        let failure = script.invoke("run", 3);
        assert_eq!(failure["code"], code);
        let bytecode = script.invoke("bytecode", 0);
        let op = &bytecode["bodies"][body]["instructions"][pc];
        assert_eq!(failure["start"], op["start"]);
        assert_eq!(failure["end"], op["end"]);
        let output = script.native(3);
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.starts_with(&stood(&failure)), "{stderr}");
        // A call that is written out in its caller is still named.
        let calls = stderr.lines().filter(|line| line.contains("called at"));
        assert_eq!(calls.count(), body, "{stderr}");
    }
}

#[test]
fn inlined_calls_preserve_fuel_stack_and_frame_limits() {
    let script = Script::new("fn scale(x: int): int => x * 2\nvar n = 1\nn += scale(4)");
    let generated = script.invoke("emit-rust", 0);
    let mut source = generated["source"].as_str().unwrap().to_owned();
    assert!(source.contains("s.tick_at(1,2,3)"));
    // Exercise the actual generated function near each limit without a
    // 50-million-step script or a platform-dependent recursive test.
    source.push_str(
        r#"
#[test]
fn scalar_limits() {
    fn probe(remaining: usize, stack: usize, depth: usize, locals: usize)
        -> (Result<(), String>, (usize, usize)) {
        let mut state = State {
            methods: Default::default(), thrown: None, updated: false, constants: Vec::new(), rules: RULES.get_or_init(rules), locals: vec![Val::Null; locals], stack: vec![Val::Null; stack],
            output: runtime::Output::held(), depth, remaining, next_check: State::next_check(remaining), location: (0, 0), null: (0, 0), floor: 0
        };
        let outcome = f0(&mut state, 0);
        if outcome.is_ok() {
            assert_eq!(state.locals[0], Val::Int(9));
            assert_eq!(state.stack.len(), stack);
            assert_eq!(state.remaining, 0);
        }
        (outcome, state.location)
    }
    assert_eq!(probe(12, 65533, 999, 65535), (Ok(()), (0, 7)));
    for (fuel, location) in [(4, (0, 4)), (7, (1, 2)), (8, (1, 3)), (11, (0, 7))] {
        assert_eq!(probe(fuel, 0, 0, 1), (Err("KS_STEP_LIMIT".into()), location));
    }
    assert_eq!(probe(12, 65534, 0, 1), (Err(LIMIT.into()), (1, 2)));
    assert_eq!(probe(12, 0, 1000, 1), (Err(LIMIT.into()), (0, 4)));
    assert_eq!(probe(12, 0, 0, 65536), (Err(LIMIT.into()), (0, 4)));
}
"#,
    );
    let path = script.0.join("probe.rs");
    fs::write(&path, source).unwrap();
    let build = Command::new("rustc")
        .args(["--edition=2024", "--test"])
        .arg(path)
        .arg("-o")
        .arg(script.binary())
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let probe = Command::new(script.binary())
        .args(["--exact", "scalar_limits"])
        .output()
        .unwrap();
    assert!(probe.status.success(), "{probe:?}");
}
