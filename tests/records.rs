// F20 phase 1a: `interface` declares fields, optional fields, defaults,
// methods, a constructor and shared handlers.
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
            "ks-records-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.test.kscript"), source).unwrap();
        Self(dir)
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
fn defaults_optional_fields_methods_and_structural_literals() {
    parity(
        r#"
interface Vehicle {
    name: string
    wheels: int = 4
    note?: string
    fn describe(): string => "{this.name} on {this.wheels}"
    fn noted(): bool => this.note != null
}
let van = Vehicle(name: "van")
let bike = Vehicle(name: "bike", wheels: 2, note: "fast")
echo van->describe()
echo bike->describe()
echo van->noted()
echo bike->noted()
let literal: Vehicle = {name: "cart", wheels: 1}
echo literal.name
"#,
        "van on 4\nbike on 2\nfalse\ntrue\ncart",
    );
}

#[test]
fn a_plain_data_interface_still_has_a_constructor() {
    parity(
        "interface Point { x: int, y: int }\nlet p = Point(x: 1, y: 2)\necho p.x + p.y",
        "3",
    );
}

#[test]
fn every_catch_level_works_in_an_interface() {
    parity(
        r#"
fn risky(mode: string) {
    if mode == "net" => throw Network "net"
    if mode == "missing" => throw NotFound "missing"
    if mode == "bad" => throw Validation "bad"
    return "ok"
}
interface Reader {
    fallback: string
    fn read(mode: string) => risky(mode)
    catch NotFound { return "method" }
    fn plain(mode: string) => risky(mode)
} catch Network as err {
    return this.fallback + ":" + err.message
}
fn load(mode: string) {
    return risky(mode)
} catch NotFound { return "function" }
let reader = Reader(fallback: "cached")
echo reader->read("net")
echo reader->read("missing")
echo reader->plain("net")
echo load("missing")
try { echo risky("bad") } catch Validation { echo "block" }
echo risky("bad") catch Validation => "expression"
let lambda = fn(x) => (throw Validation "x") catch Validation => "lambda"
echo lambda(1)
let raw: any = "x"
let boundary: int = raw catch Type => 7
echo boundary
"#,
        "cached:net\nmethod\ncached:net\nfunction\nblock\nexpression\nlambda\n7",
    );
}

#[test]
fn retired_spellings_and_malformed_records_report_codes() {
    fails("type Point { x: int }", "KS_RENAMED");
    fails("class Point { x: int }", "KS_RENAMED");
    fails("interface Point { x: int, x: int }", "KS_SYNTAX");
    fails("interface Point { x: int\nfn x() => 1 }", "KS_SYNTAX");
    fails("interface Empty {}", "KS_SYNTAX");
    fails("interface point { x: int }", "KS_NAMING");
    fails(
        "interface Point { x: int = \"no\" }\necho Point()",
        "KS_TYPE",
    );
    fails(
        "interface Point { x: int }\necho Point(x: 1, z: 2)",
        "KS_LABEL",
    );
}
