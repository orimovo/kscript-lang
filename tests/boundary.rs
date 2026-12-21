// F6 · catchable typed boundary. A typed binding with an attached `catch`
// that admits `Type` turns a failed input check into a catchable failure.
// Every other typed boundary stays fatal.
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
            "ks-boundary-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), format!("{BOOK}{source}")).unwrap();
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

    fn ops(&self, prefix: &str) -> usize {
        let code = self.invoke("bytecode", &[], 0);
        code["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|body| body["instructions"].as_array().unwrap())
            .filter(|op| op["op"].as_str().unwrap().starts_with(prefix))
            .count()
    }

    // The VM and the standalone executable agree on output or fatal code.
    fn parity(&self, expected: Result<&[&str], &str>) {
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
            Err(code) => {
                assert_eq!(vm["code"], code, "{vm}");
                let stderr = String::from_utf8(native.stderr).unwrap();
                assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
            }
        }
    }
}

const BOOK: &str = r#"type Pages with [int] { min: 1, max: 5000 }
type Title with [string] { min: 1, max: 20 }
interface Author { name: Title }
interface NewBook { title: Title, pages: Pages, author: Author }
fn raw(value: any): any => value
"#;

// Each line is `path|expected|code` from the caught failure, or the value.
const PARSE: &str = r#"fn parse(input: any): string {
    let book: NewBook = raw(input) catch Type => return "{err.path}|{err.expected}|{err.code}"
    return "{book.title}:{book.pages}:{book.author.name}"
}
"#;

#[test]
fn valid_input_yields_the_typed_value() {
    let script = Script::new(&format!(
        "{PARSE}echo parse({{title: \"Dune\", pages: 412, author: {{name: \"Frank\"}}}})"
    ));
    assert_eq!(script.ops("Boundary("), 1);
    assert_eq!(script.ops("Refine("), 0);
    script.parity(Ok(&["Dune:412:Frank"]));
}

#[test]
fn each_failure_reports_its_declared_path_and_type() {
    let script = Script::new(&format!(
        r#"{PARSE}echo parse({{title: "A", author: {{name: "x"}}}})
echo parse({{title: "A", pages: 0, author: {{name: "x"}}}})
echo parse({{title: "A", pages: "12", author: {{name: "x"}}}})
echo parse({{title: "A", pages: 3, author: {{name: ""}}}})
echo parse({{title: "A", pages: 3, author: "x"}})
echo parse("not a map")
"#
    ));
    script.parity(Ok(&[
        "pages|Pages|KS_FIELD",
        "pages|Pages|KS_REFINEMENT",
        "pages|Pages|KS_TYPE",
        "author.name|Title|KS_REFINEMENT",
        "author|Author|KS_TYPE",
        "|NewBook|KS_TYPE",
    ]));
}

#[test]
fn without_a_catch_the_same_input_stays_fatal() {
    for (source, code) in [
        ("let book: NewBook = raw({title: \"A\"})", "KS_FIELD"),
        ("let pages: Pages = raw(0)", "KS_REFINEMENT"),
        ("let pages: int = raw(\"x\")", "KS_TYPE"),
    ] {
        let script = Script::new(source);
        assert_eq!(script.ops("Boundary("), 0, "{source}");
        script.parity(Err(code));
    }
}

#[test]
fn a_handler_that_does_not_admit_type_keeps_the_boundary_fatal() {
    let script = Script::new("let pages: Pages = raw(0) catch Validation => 1\necho pages");
    assert_eq!(script.ops("Boundary("), 0);
    script.parity(Err("KS_REFINEMENT"));
}

#[test]
fn a_fallback_value_is_checked_outside_the_handler() {
    let script = Script::new("let pages: Pages = raw(0) catch => raw(-1)\necho pages");
    script.parity(Err("KS_REFINEMENT"));
    let script = Script::new("let pages: Pages = raw(0) catch => raw(7)\necho pages + 1");
    script.parity(Ok(&["8"]));
}

#[test]
fn native_conversions_and_nullable_types_are_catchable() {
    let script = Script::new(
        r#"let n: int = raw("x") catch => -1
let e: email = raw("nope") catch => raw("a@b.co")
let p: Pages? = raw(null) catch => raw(1)
let q: Pages? = raw(0) catch Type => raw(null)
echo "{n} {e} {p} {q}"
"#,
    );
    script.parity(Ok(&["-1 a@b.co null null"]));
}

#[test]
fn the_failure_carries_only_declared_names() {
    // The fields come from declarations and fixed text, never the input.
    let script = Script::new(
        r#"fn keys(): string {
    let book: NewBook = raw({title: "<script>", pages: "<script>", author: {name: "x"}}) catch => return "{err->keys()} {err.type} {err.path} {err.expected}"
    return "unreachable"
}
echo keys()
"#,
    );
    script.parity(Ok(&[
        "[code, errors, expected, message, path, type] Type pages Pages",
    ]));
}

#[test]
fn return_in_a_recovery_runs_finally_blocks() {
    let script = Script::new(
        r#"fn guarded(): string {
    try {
        let pages: Pages = raw(0) catch Type => return err.path
        return "unreachable"
    } finally {
        echo "cleanup"
    }
}
echo "[{guarded()}]"
"#,
    );
    script.parity(Ok(&["cleanup", "[]"]));
}

#[test]
fn limits_stay_fatal_even_with_a_catch() {
    let script = Script::new(
        r#"interface Node { next: Node? }
fn deep(): string {
    var n: any = null
    for i in 0..60 {
        n = {next: n}
    }
    let node: Node = raw(n) catch => return "caught"
    return "ok"
}
echo deep()
"#,
    );
    script.parity(Err("KS_RESOURCE_LIMIT"));
}

#[test]
fn return_is_only_allowed_as_the_recovery_of_a_binding() {
    for (source, at) in [
        (
            "fn f(): int {\n    echo (1 catch => return 2)\n    return 1\n}\n",
            "return 2",
        ),
        ("fn g(): int => raw(1) catch => return 2\n", "return 2"),
    ] {
        let script = Script::new(source);
        let diag = script.invoke("check", &[], 3);
        assert_eq!(diag["code"], "KS_RETURN", "{diag}");
        let start = BOOK.len() + source.find(at).unwrap();
        assert_eq!(diag["start"], start, "{diag}");
        assert_eq!(diag["end"], start + at.len(), "{diag}");
    }
    let diag = Script::new("let x: int = raw(1) catch => return 2\n").invoke("check", &[], 3);
    assert_eq!(diag["code"], "KS_RETURN", "{diag}");
}

#[test]
fn a_return_value_must_match_the_function_result() {
    let script = Script::new(
        "fn f(): int {\n    let p: Pages = raw(0) catch => return \"text\"\n    return p\n}\necho f()\n",
    );
    let diag = script.invoke("check", &[], 3);
    assert_eq!(diag["code"], "KS_TYPE", "{diag}");
}

#[test]
fn a_literal_map_is_checked_as_one_boundary() {
    let script = Script::new(
        r#"fn build(pages: any): string {
    let book: NewBook = {title: "T", pages: raw(pages), author: {name: "A"}} catch => return "{err.path}|{err.code}"
    return "{book.pages}"
}
echo build(4)
echo build(0)
"#,
    );
    assert_eq!(script.ops("Refine("), 0);
    script.parity(Ok(&["4", "pages|KS_REFINEMENT"]));
}
