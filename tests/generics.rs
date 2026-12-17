// F20 phase 2: `list<T>` and generics.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?} {out:?}");
    let mut doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    if status == 0 {
        doc["result"].take()
    } else {
        doc["diagnostics"][0].take()
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-generics-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.test.kscript"), source).unwrap();
        Self(dir)
    }
    fn write(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }
    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let path = self.0.join("main.test.kscript");
        cli(&[&[action, path.to_str().unwrap()], args].concat(), status)
    }
    fn native(&self) -> Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }
}

fn parity(source: &str, expected: &str) {
    let script = Script::new(source);
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    let native = script.native();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), expected);
}

fn fails(source: &str, code: &str) -> Value {
    let error = Script::new(source).invoke("check", &[], 3);
    assert_eq!(error["code"], code, "{error}");
    error
}


#[test]
fn list_of_t_is_the_canonical_list_type() {
    parity(
        r#"
fn sum(xs: list<int>): int {
    var total = 0
    for x in xs => total += x
    return total
}
let names: list<string> = ["a", "b"]
let grid: list<list<int>> = [[1], [2, 3]]
echo sum([1, 2, 3])
echo names.length
echo grid[1].length
"#,
        "6\n2\n2",
    );
}

#[test]
fn list_element_types_are_checked_like_the_array_spelling() {
    fails("let xs: list<int> = [\"a\"]", "KS_TYPE");
    fails("let xs: list<Missing> = []", "KS_TYPE");
}

#[test]
fn malformed_list_types_are_syntax_errors() {
    fails("let xs: list<int|string> = []", "KS_SYNTAX");
    fails("let xs: list<> = []", "KS_SYNTAX");
    fails("let xs: list<int = []", "KS_SYNTAX");
}

#[test]
fn refinements_with_brackets_keep_working() {
    parity(
        "type Seats with [int] { min: 1 }\nlet s: Seats = 2\necho s",
        "2",
    );
}
