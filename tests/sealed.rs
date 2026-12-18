//! `sealed type` exists in `host` builds only.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const LIB: &str = r#"export sealed type Html with [string] {}
export fn bold(text: string): Html {
    let safe: string = text->replace("<", "&lt;")
    return "<b>{safe}</b>"
}
export fn rule(): Html => "<hr>"
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(main: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-sealed-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("lib.kscript"), LIB).unwrap();
        fs::write(
            dir.join("main.test.kscript"),
            format!("import \"./lib.kscript\" as lib\n{main}"),
        )
        .unwrap();
        Project(dir)
    }

    fn invoke(&self, action: &str, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.test.kscript"))
            .args(args)
            .output()
            .unwrap();
        let message = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), message)
    }

    /// Runs on the VM and as a standalone program.
    fn run(&self) -> [(Option<i32>, String); 2] {
        let (status, message) = self.invoke("run", &[]);
        let vm = match status {
            Some(0) => message["result"]["output"].as_str().unwrap().to_owned(),
            _ => message["diagnostics"][0]["code"]
                .as_str()
                .unwrap()
                .to_owned(),
        };
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let (built, message) = self.invoke("build", &["--out", binary.to_str().unwrap()]);
        assert_eq!(built, Some(0), "{message}");
        let native = Command::new(binary).output().unwrap();
        let text = match native.status.code() {
            Some(0) => String::from_utf8(native.stdout).unwrap(),
            _ => String::from_utf8(native.stderr).unwrap(),
        };
        let first = match native.status.code() {
            Some(0) => text.trim_end().to_owned(),
            _ => text.split_whitespace().next().unwrap().to_owned(),
        };
        [(status, vm), (native.status.code(), first)]
    }

    fn refused(main: &str) {
        let project = Project::new(main);
        let (status, message) = project.invoke("check", &[]);
        assert_eq!(status, Some(3), "accepted: {main}\n{message}");
        let diagnostic = &message["diagnostics"][0];
        assert_eq!(diagnostic["code"], "KS_SEALED", "{main}\n{diagnostic}");
        assert!(diagnostic["end"].as_u64() > diagnostic["start"].as_u64());
    }
}

#[test]
fn values_from_the_declaring_module_flow_anywhere() {
    let project = Project::new(
        r#"interface Card { body: lib.Html, extra: lib.Html? }
fn show(value: lib.Html): string => value
let first: lib.Html = lib.bold("<i>")
let card: Card = { body: first, extra: lib.rule() }
let again: lib.Html = card.body
echo show(again) + card.body->upper()
"#,
    );
    for (status, output) in project.run() {
        assert_eq!(status, Some(0), "{output}");
        assert_eq!(output, "<b>&lt;i></b><B>&LT;I></B>");
    }
}

#[test]
fn other_modules_cannot_create_one() {
    for main in [
        r#"let x: lib.Html = "<b>""#,
        "let s = \"<b>\"\nlet x: lib.Html = s",
        "fn f(s: string): lib.Html => s",
        "fn f(s: any): lib.Html => s",
        "fn f(s: lib.Html) {}\nf(\"<b>\")",
        "fn f(s: lib.Html) {}\nfn g(s: any) { f(s) }",
        "var x: lib.Html = lib.rule()\nx = \"<b>\"",
        "let x: lib.Html = lib.rule() + \"<b>\"",
        "interface Card { body: lib.Html }\nlet c: Card = { body: \"<b>\" }",
        "let x: lib.Html[] = [\"<b>\"]",
        "fn f(s: any): lib.Html[] => s",
        "let x: lib.Html = [\"<b>\"][0]",
        "let m: map = { a: \"<b>\" }\nlet x: lib.Html = m.a",
        "let x: lib.Html = true ? lib.rule() : \"<b>\"",
        "let x: lib.Html = false ? \"<b>\" : lib.rule()",
        "let n: string? = null\nlet x: lib.Html = n ?? \"<b>\"",
        "fn f(s: lib.Html = \"<b>\") {}",
        "const X: lib.Html = \"<b>\"",
    ] {
        let project = Project::new(main);
        let (status, message) = project.invoke("check", &[]);
        assert_eq!(status, Some(3), "accepted: {main}\n{message}");
    }
    for main in [
        r#"let x: lib.Html = "<b>""#,
        "fn f(s: any): lib.Html => s",
        "fn f(s: lib.Html) {}\nf(\"<b>\")",
        "interface Card { body: lib.Html }\nlet c: Card = { body: \"<b>\" }",
    ] {
        Project::refused(main);
    }
}

#[test]
fn dynamic_data_never_becomes_one_at_run_time() {
    for main in [
        "interface Card { body: lib.Html }\nfn f(m: map): Card => m\necho f({ body: \"<b>\" }).body",
        "interface Card { body: lib.Html? }\nfn f(m: any): Card => m\necho f({ body: \"<b>\" }).body",
    ] {
        for (status, code) in Project::new(main).run() {
            assert_eq!(status, Some(3), "{main}: {code}");
            assert_eq!(code, "KS_REFINEMENT", "{main}");
        }
    }
}

#[test]
fn a_sealed_type_wraps_a_string_without_rules() {
    for source in [
        "sealed type X with [int] {}",
        "sealed type X with [string] { min: 1 }",
        "sealed type X with [string] { oneOf: [\"a\"] }",
        "sealed type X with [string] { trim }",
    ] {
        let (status, message) = Project::new(source).invoke("check", &[]);
        assert_eq!(status, Some(3), "{source}");
        assert_eq!(message["diagnostics"][0]["code"], "KS_REFINEMENT");
    }
}

#[test]
fn sealed_stays_an_ordinary_name() {
    let project = Project::new("var sealed = 1\nsealed += 1\necho sealed");
    for (status, output) in project.run() {
        assert_eq!(status, Some(0), "{output}");
        assert_eq!(output, "2");
    }
}

#[test]
fn a_composed_method_cannot_create_one_from_the_composers_fields() {
    for body in [
        "fn render(): Html => this.label",
        "fn render(): Html {\n let f = fn(): Html => this.label\n return f() }",
    ] {
        let project = Project::new(
            "interface Evil with [lib.Widget] { label: string }\nlet e: Evil = { label: \"<b>\" }\necho e->render()",
        );
        let widget = format!("{LIB}export interface Widget {{ {body} }}\n");
        fs::write(project.0.join("lib.kscript"), widget).unwrap();
        let (status, message) = project.invoke("check", &[]);
        assert_eq!(status, Some(3), "{body}\n{message}");
        assert_eq!(message["diagnostics"][0]["code"], "KS_SEALED", "{message}");
    }
}
