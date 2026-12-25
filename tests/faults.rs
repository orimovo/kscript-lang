// A bad index, a missing key, a division by zero and an overflow can be caught,
// as `Index` and `Math`. Limits stay fatal. The VM and standalone agree.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-faults-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Script(dir)
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut message: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            message["result"].take()
        } else {
            message["diagnostics"][0].take()
        }
    }

    /// The VM and the standalone executable agree on output, or on the code of
    /// the failure and the line it began on.
    fn parity(&self, expected: Result<&[&str], (&str, u64)>) {
        self.invoke("check", &[], 0);
        let status = if expected.is_ok() { 0 } else { 3 };
        let vm = self.invoke("run", &[], status);
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        let native = Command::new(binary).output().unwrap();
        assert_eq!(native.status.code(), Some(status), "{native:?}");
        match expected {
            Ok(lines) => {
                let text = lines.join("\n");
                assert_eq!(vm["output"], text.as_str());
                assert_eq!(native.stdout, format!("{text}\n").as_bytes());
            }
            Err((code, line)) => {
                assert_eq!(vm["code"], code, "{vm}");
                assert_eq!(vm["span"]["line"], line, "{vm}");
                let stderr = String::from_utf8(native.stderr).unwrap();
                assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
            }
        }
    }
}

#[test]
fn each_fault_is_caught_by_its_type() {
    Script::new(
        r#"fn zero(): int => 0
fn empty(): list<int> => []
fn most(): int => 9223372036854775807
echo (1 / zero()) catch Math => err.code
echo (1 % zero()) catch Math => err.code
echo (most() + 1) catch Math => err.code
echo (most() * 2) catch Math => err.code
echo (-most() - 2) catch Math => err.code
echo [most(), 1]->sum() catch Math => err.code
echo empty()[0] catch Index => err.code
let row = {a: 1}
echo row.b catch Index => err.code
echo row["b"] catch Index => err.code
var xs = empty()
try { echo xs->pop() } catch Index as e { echo e.type }
try { xs[5] = 1 } catch Index as e { echo e.code }
var m = {a: {n: 1}}
try { m["x"]["n"] = 1 } catch Index as e { echo e.code }
echo "{xs.length} {m.a.n}"
"#,
    )
    .parity(Ok(&[
        "KS_DIV_ZERO",
        "KS_DIV_ZERO",
        "KS_OVERFLOW",
        "KS_OVERFLOW",
        "KS_OVERFLOW",
        "KS_OVERFLOW",
        "KS_INDEX",
        "KS_KEY",
        "KS_KEY",
        "Index",
        "KS_INDEX",
        "KS_KEY",
        "0 1",
    ]));
}

#[test]
fn one_bad_row_does_not_end_the_program() {
    Script::new(
        r#"fn share(total: int, people: int): int {
    try { return total->divFloor(people) } finally { echo "done {people}" }
}
var sum = 0
for people in [2, 0, 5] {
    try {
        sum += share(10, people)
    } catch err {
        echo "skipped: {err.type} {err.code}"
    }
}
echo sum
fn safe(n: int): int => share(10, n)
catch Math => -1
echo safe(0)
"#,
    )
    .parity(Ok(&[
        "done 2",
        "done 0",
        "skipped: Math KS_DIV_ZERO",
        "done 5",
        "7",
        "done 0",
        "-1",
    ]));
}

#[test]
fn a_fault_that_is_passed_on_keeps_its_code_and_place() {
    // Another type's handler, a `finally` and a bare `throw` pass it on.
    for body in [
        "try {\n    echo row[\"b\"]\n} catch NotFound { echo 1 }",
        "try {\n    echo row[\"b\"]\n} finally { echo 1 }",
        "try {\n    echo row[\"b\"]\n} catch Type { echo 1 }",
        "try {\n    echo row[\"b\"]\n} catch err { throw }",
    ] {
        Script::new(&format!("let row = {{a: 1}}\n{body}\n")).parity(Err(("KS_KEY", 3)));
    }
    Script::new("fn zero(): int => 0\nfn half(): int {\n    return 1->divFloor(zero())\n}\ntry {\n    echo half()\n} finally { echo 1 }\n")
        .parity(Err(("KS_DIV_ZERO", 3)));
    // A fault nobody stands around reports as before, also after one was caught.
    Script::new("fn zero(): int => 0\necho (1 / zero()) catch => 0\necho 2\necho 1 / zero()\n")
        .parity(Err(("KS_DIV_ZERO", 4)));
}

#[test]
fn limits_stay_fatal() {
    Script::new("fn down(n: int): int => down(n + 1)\necho down(0) catch => 5\n")
        .parity(Err(("KS_RESOURCE_LIMIT", 1)));
    Script::new("echo \"x\"->repeat(2000000) catch => \"caught\"\n")
        .parity(Err(("KS_VALUE_LIMIT", 1)));
}

#[test]
fn the_names_of_faults_are_taken() {
    for name in ["Math", "Index"] {
        let script = Script::new(&format!("error {name} {{ id: int }}\n"));
        assert_eq!(script.invoke("check", &[], 3)["code"], "KS_DUPLICATE");
    }
}

#[test]
fn an_error_has_its_own_message_and_field_values() {
    Script::new(
        r#"error OutOfStock(status: 409, message: "Out of stock") { left: int = 0, sku: string }
error Gone(message: "Gone")
error Late { minutes: int = 5 }
fn take(sku: string) {
    throw OutOfStock { sku: sku }
}
fn gone() {
    throw Gone
}
try { take("a1") } catch OutOfStock as e { echo "{e.message} {e.left} {e.sku}" }
try { take("b2") } catch OutOfStock as e { echo e.sku }
try { throw OutOfStock "Only 2" { left: 2, sku: "c3" } } catch OutOfStock as e { echo "{e.message} {e.left}" }
try { gone() } catch Gone as e { echo e.message }
try { throw Late(message: "now") } catch Late as e { echo "{e.minutes} {e.message}" }
"#,
    )
    .parity(Ok(&["Out of stock 0 a1", "b2", "Only 2 2", "Gone", "5 now"]));
    for (source, code) in [
        // A message is needed where the declaration has none, or there is none.
        ("error Late { minutes: int = 5 }\nthrow Late\n", "KS_FIELD"),
        ("throw Unknown\n", "KS_SYNTAX"),
        // Also a field without a value of its own.
        (
            "error Gone(message: \"x\") { id: int }\nthrow Gone\n",
            "KS_FIELD",
        ),
        (
            "error Late { minutes: int = \"five\" }\nthrow Late \"x\"\n",
            "KS_TYPE",
        ),
        (
            "fn n(): int => 1\nerror Late { minutes: int = n() }\n",
            "KS_CONST",
        ),
        (
            "error Late(message: \"a\", message: \"b\")\n",
            "KS_DUPLICATE",
        ),
        ("error Late(exposed, message: \"a\")\n", "KS_MISSING"),
    ] {
        assert_eq!(
            Script::new(source).invoke("check", &[], 3)["code"],
            code,
            "{source}"
        );
    }
}
