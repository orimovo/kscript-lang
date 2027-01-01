use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

impl Project {
    fn new(main: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ks-blocks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let project = Self(path);
        project.write("main.kscript", main);
        project
    }

    fn write(&self, file: &str, source: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn invoke(&self, args: &[&str], failure: Option<&str>) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let mut response: Value = serde_json::from_slice(&output.stdout).unwrap();
        if let Some(code) = failure {
            assert_eq!(
                output.status.code(),
                Some(crate::support::stopped(args[0])),
                "{response}"
            );
            assert_eq!(response["diagnostics"][0]["code"], code, "{response}");
            response["diagnostics"][0].take()
        } else {
            assert!(output.status.success(), "{response}");
            response["result"].take()
        }
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn direct_alias_calls_a_typed_handler_with_literal_data_on_both_backends() {
    let raw = "\\frac{a}{b} + {assert(false)}\r\n  λ \"hi\"  ";
    let app = Project::new(&format!(
        "import './math.kscript' as latex\nimport './size.kscript' as count\n\
         let x = ```latex\r\n{raw}\r\n```\n\
         echo latex.read(x)\necho ```count\nabc\n``` + 2"
    ));
    app.write(
        "math.kscript",
        "type Formula with [string] { min: 1 }\n\
         export fn docblock(source: string): Formula => 'tex ' + source\n\
         export fn read(value: Formula): string => value",
    );
    app.write(
        "size.kscript",
        "export fn docblock(source: string): int => source.length",
    );
    // The value has LF line ends, whatever the file has.
    let raw = raw.replace("\r\n", "\n");
    app.invoke(&["lock", "main.kscript"], None);
    let code = app.invoke(&["bytecode", "main.kscript", "--locked"], None);
    let instructions = &code["bodies"][0]["instructions"];
    assert_eq!(instructions[0]["op"], "String(0)");
    assert_eq!(code["strings"][0], raw);
    assert_eq!(instructions[1]["op"], "Call(1, 0)");
    assert_eq!(code["layouts"][0], json!([0]));
    let expected = format!("tex {raw}\n5");
    assert_eq!(
        app.invoke(&["run", "main.kscript", "--locked"], None)["output"],
        expected
    );
    let binary = format!("app{}", std::env::consts::EXE_SUFFIX);
    app.invoke(
        &["build", "main.kscript", "--out", &binary, "--locked"],
        None,
    );
    let output = Command::new(app.0.join(binary)).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn invalid_handler_points_to_the_label_even_in_parentheses() {
    let src = "import './math.kscript' as latex\n// π\necho ((```latex\r\nx\r\n```))";
    let app = Project::new(src);
    for decl in [
        "docblock() : string => ''",
        "docblock(source?: string): string => ''",
        "docblock(source: string = ''): string => ''",
        "docblock(source: string, extra: bool): string => ''",
        "docblock(source: int): int => source",
        "docblock(source: string) => source",
    ] {
        app.write("math.kscript", &format!("export fn {decl}"));
        let d = app.invoke(&["check", "main.kscript"], Some("KS_SIGNATURE"));
        let start = src.rfind("latex").unwrap();
        assert_eq!(d["start"], start);
        assert_eq!(d["end"], start + 5);
    }
    app.write(
        "math.kscript",
        "fn docblock(source: string): string => source",
    );
    app.invoke(&["check", "main.kscript"], Some("KS_PRIVATE"));
}

#[test]
fn only_direct_imports_bind_and_plain_fences_stay_constants() {
    let app = Project::new(
        r#"import "./card.kscript" as html
import "./math.kscript" as tex
const x = ```html
{literal}
```
echo x
echo ```latex
other alias
```
echo ```
plain
```
echo html.render()
echo html.raw()"#,
    );
    app.write(
        "math.kscript",
        "export fn docblock(source: string): string => 'math ' + source",
    );
    app.write(
        "card.kscript",
        r#"import "./math.kscript" as latex
export fn render(): string => ```latex
inner
```
export fn raw(s: string = ```tex
default
```): string => s"#,
    );
    assert_eq!(
        app.invoke(&["run", "main.kscript"], None)["output"],
        "{literal}\nother alias\nplain\nmath inner\ndefault"
    );
}

#[test]
fn binding_never_executes_library_code_during_check_or_in_literal_contexts() {
    let app = Project::new("");
    let import = "import './math.kscript' as latex\n";
    let fence = "```latex\nno evaluation\n```";
    app.write(
        "math.kscript",
        "export fn docblock(source: string): string { throw Unexpected 'Handler executed' }",
    );
    app.write("main.kscript", &format!("{import}echo {fence}"));
    app.invoke(&["check", "main.kscript"], None);
    app.invoke(&["run", "main.kscript"], Some("KS_THROW"));
    for (body, code) in [
        (format!("const x = [{fence}]"), "KS_CONST"),
        (
            format!("fn f(s: string = {fence}): string => s"),
            "KS_DEFAULT",
        ),
        (
            format!("type Name with [string] {{ not: [{fence}] }}"),
            "KS_REFINEMENT",
        ),
    ] {
        app.write("main.kscript", &format!("{import}{body}"));
        app.invoke(&["check", "main.kscript"], Some(code));
    }
}

#[test]
fn omitted_library_is_never_loaded_by_a_fence() {
    let app = Project::new("import 'kscript/latex' as latex\necho ```latex\nx\n```");
    app.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{
        "kscript/latex":{"path":"math","labels":["typeset"]}}}"#,
    );
    app.write(
        "math/kscript.json",
        r#"{"schemaVersion":1,"kind":"library","version":"1.0.0",
        "name":"kscript/latex","exports":{".":"index.kscript"}}"#,
    );
    app.write(
        "math/index.kscript",
        "export fn docblock(source: string): string => 'bound ' + source",
    );
    assert_eq!(
        app.invoke(&["run", "main.kscript"], None)["output"],
        "bound x"
    );
    app.invoke(&["lib", "get", "--omit=typeset"], None);
    app.invoke(&["run", "main.kscript"], Some("KS_IMPORT"));
    app.write("main.kscript", "echo ```latex\nx\n```");
    assert_eq!(app.invoke(&["run", "main.kscript"], None)["output"], "x");
}

#[test]
fn caller_refinements_check_the_result_instead_of_folding_the_source() {
    let app = Project::new(
        r#"import "./math.kscript" as latex
type Title with [string] { min: 3 }
let title: Title = ```latex
x
```
echo title"#,
    );
    app.write(
        "math.kscript",
        "export fn docblock(source: string): string { echo 'called'; return 'result ' + source }",
    );
    assert_eq!(
        app.invoke(&["run", "main.kscript"], None)["output"],
        "called\nresult x"
    );
    app.write(
        "math.kscript",
        "export fn docblock(source: string): int => 42",
    );
    app.invoke(&["check", "main.kscript"], Some("KS_TYPE"));
}
