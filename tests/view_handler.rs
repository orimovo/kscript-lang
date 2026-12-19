//! A selection handler that returns a view library's `View` is rendered and
//! sent to the block's `handleHtml(self, value: string)`. Nothing else reaches
//! that hook, and a view never falls through to `handleJson`.

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const MENU: &str = r#"
export interface Menu { active: string, found: bool }
export fn block(active: string = "home"): Menu => {active: active, found: false}
export fn page(self: Menu, path: string): Menu => {active: self.active, found: self.active == path}
export fn matches(self: Menu): bool => self.found
export fn handle(self: Menu, value: string): string => "plain " + value
export fn handleText(self: Menu, value: string): string => "text[" + value + "]"
export fn handleHtml(self: Menu, value: string): string => "html[" + value + "]"
export fn handleJson(self: Menu, value: map): string => "json[" + value.secret + "]"
export fn finish(self: Menu): string => "absent"
"#;

const VIEW: &str = r#"
export interface View { source: string, refs: list, values: map }
export fn declare(source: string, refs: list, values: map): View => {source: source, refs: refs, values: values}
export fn render(self: View): string => "<p>" + self.source + "</p>"
"#;

// A string-rendering module that looks like a view library by shape alone.
const DOC: &str = r#"
export interface Doc { source: string }
export fn declare(source: string, refs: list, values: map): Doc => {source: source}
export fn render(text: string): string => "<b>" + text + "</b>"
"#;

const IMPORTS: &str = "import './menu.kscript' as tag\nimport './view.kscript' as view\nimport './doc.kscript' as doc\n";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-viewhandler-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        for (file, source) in [("menu", MENU), ("view", VIEW), ("doc", DOC)] {
            fs::write(root.join(format!("{file}.kscript")), source).unwrap();
        }
        Self(root)
    }
    fn put(&self, source: &str) {
        fs::write(
            self.0.join("main.test.kscript"),
            format!("{IMPORTS}{source}"),
        )
        .unwrap();
    }
    fn run(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
    fn code(&self, source: &str) -> String {
        self.put(source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{source}\n{data}");
        data["diagnostics"][0]["code"].as_str().unwrap().into()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_view_result_is_rendered_into_handle_html_and_nothing_else_is() {
    let p = Project::new("route");
    p.put(
        r#"
fn page(): view.View => view.declare("hi", [], {secret: "s3cr3t"})
fn plain(): string => "<b>raw</b>"
echo tag { page("home", page) }
echo tag { page("home", plain) }
echo tag { page("home") { return "inline" } }
"#,
    );
    // The string and Doc handlers must never be sent to handleHtml. Doc has no
    // hook, so it is an ordinary typed value for `handle`, which refuses it.
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    p.run(&["lock", "main.test.kscript"]);
    let (status, data) = p.run(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(status, Some(0), "{data}");
    assert_eq!(
        data["result"]["output"],
        "html[<p>hi</p>]\ntext[<b>raw</b>]\ntext[inline]"
    );
    let exe = format!("viewhandler{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    let (status, data) = p.run(&[
        "build",
        "main.test.kscript",
        "--out",
        &exe,
        mode,
        "--locked",
    ]);
    assert_eq!(status, Some(0), "{data}");
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"html[<p>hi</p>]\ntext[<b>raw</b>]\ntext[inline]\n"
    );
}

#[test]
fn a_view_never_reaches_json_or_a_looser_hook() {
    let p = Project::new("refuse");
    let page = "fn page(): view.View => view.declare('hi', [], {secret: 's'})\n";
    // Without handleHtml the View would go to handleJson and leak its values.
    let without = MENU.replace(
        "export fn handleHtml(self: Menu, value: string): string => \"html[\" + value + \"]\"\n",
        "",
    );
    fs::write(p.0.join("menu.kscript"), without).unwrap();
    assert_eq!(
        p.code(&format!("{page}echo tag {{ page('home', page) }}")),
        "KS_TYPE"
    );
    // Nullable results are never routed.
    fs::write(p.0.join("menu.kscript"), MENU).unwrap();
    assert_eq!(
        p.code("fn page(): view.View? => null\necho tag { page('home', page) }"),
        "KS_TYPE"
    );
    // The hook takes the rendered string.
    fs::write(
        p.0.join("menu.kscript"),
        MENU.replace(
            "handleHtml(self: Menu, value: string)",
            "handleHtml(self: Menu, value: int)",
        )
        .replace("\"html[\" + value + \"]\"", "\"x\""),
    )
    .unwrap();
    assert_eq!(
        p.code(&format!("{page}echo tag {{ page('home', page) }}")),
        "KS_SIGNATURE"
    );
}

// A package's own sealed `Html` is not the program's view library's, so it is
// never served as markup.
#[test]
fn another_sealed_html_is_not_sent_to_handle_html() {
    let p = Project::new("foreign-html");
    let library = r#"
export sealed type Html with [string] {}
export fn escapeValue(value: any): string => "{value}"
export fn trusted(value: string): Html => value
"#;
    fs::write(p.0.join("pack.kscript"), library).unwrap();
    let source = "import './menu.kscript' as tag\nimport './pack.kscript' as pack\nfn page(): pack.Html => pack.trusted(\"<script>\")\necho tag { page(\"home\", page) }\n";
    fs::write(p.0.join("main.test.kscript"), source).unwrap();
    let (status, data) = p.run(&["lock", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let (_, data) = p.run(&["run", "main.test.kscript", "--locked"]);
    let output = data["result"]["output"].as_str().unwrap_or_default();
    assert!(!output.starts_with("html["), "{data}");
}

// A typed view is already markup: it is sent as it is.
#[test]
fn a_typed_view_reaches_handle_html_unrendered() {
    let p = Project::new("typed");
    let typed = r#"
export sealed type Html with [string] {}
export fn escapeValue(value: any): string => "{value}"
export fn escapeUrl(value: any, attribute: string, next: string): string => "{value}"
export fn escapePath(value: any): string => "{value}"
"#;
    fs::write(p.0.join("view.kscript"), typed).unwrap();
    let source = "import './menu.kscript' as tag\nimport './view.kscript' as view\nview Page(n: int = 7) {\n```html\n<p>{n}</p>\n```\n}\nfn page(): view.Html => Page()\necho tag { page(\"home\", page) }\n";
    fs::write(p.0.join("main.test.kscript"), source).unwrap();
    let (status, data) = p.run(&["lock", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let (status, data) = p.run(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(status, Some(0), "{data}");
    assert_eq!(data["result"]["output"], "html[<p>7</p>]");
}
