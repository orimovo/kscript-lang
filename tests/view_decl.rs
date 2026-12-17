//! `view Name(params) { ```html … ``` }`: a function that returns the library's
//! view value. The checker sees the parameters as slots, never as handlers.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

// A view library only exports `declare(source, refs, values)`; its result type
// is the value every view builds.
const LIB: &str = r#"
export interface View { source: string, refs: list, values: map }
export fn declare(source: string, refs: list, values: map): View => {source: source, refs: refs, values: values}
"#;

const MODELS: &str = r#"
export interface Book { id: int, title: string, tags: list }
"#;

const VIEWS: &str = r#"import './view.kscript' as view
import './models.kscript' as models
export view BookPage(book: models.Book) {
    ```html
    <h1 class="t-{book.id}">{book.title}</h1>
    ```
}
"#;

const APP: &str = r#"import './view.kscript' as view
import './views.kscript' as views
import './models.kscript' as models
view Banner(name: string) {
    ```html
    <p>{name}</p>
    ```
}
view Accent(v: string) {
    ```html
    <p>é{v}</p>
    ```
}
let page = views.BookPage({id: 7, title: "Tea", tags: []})
echo page.values.book.title
echo page.refs.length
let first: map = page.refs[0]
echo first.name + " " + first.kind + " " + first.attribute
let accent = Accent("x")
let accented: map = accent.refs[0]
echo accented.start
echo accented.end
let banner = Banner("Ann")
echo banner.values.name
echo banner.source->trim()
"#;

const EXPECTED: &str = "Tea\n2\nbook attribute class\n8\n11\nAnn\n<p>{name}</p>";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-viewdecl-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("view.kscript", LIB);
        p.put("models.kscript", MODELS);
        p
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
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
    fn ok(&self, args: &[&str]) -> Value {
        let (code, mut data) = self.run(args);
        assert_eq!(code, Some(0), "{data}");
        data["result"].take()
    }
    /// The first diagnostic of `views.kscript` with `view_source` as its body.
    fn code(&self, view_source: &str) -> Value {
        self.put(
            "views.kscript",
            &format!("import './view.kscript' as view\nimport './models.kscript' as models\n{view_source}\n"),
        );
        self.put("main.test.kscript", "import './views.kscript' as views\n");
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{view_source}: {data}");
        data["diagnostics"][0].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_view_is_a_function_returning_the_library_value_on_both_backends() {
    let p = Project::new("parity");
    p.put("views.kscript", VIEWS);
    p.put("main.test.kscript", APP);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("view{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    p.ok(&[
        "build",
        "main.test.kscript",
        "--out",
        &exe,
        mode,
        "--locked",
    ]);
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{EXPECTED}\n").as_bytes());
}

#[test]
fn a_bad_view_is_a_compile_error_with_the_markup_span() {
    let p = Project::new("errors");
    let view = |params: &str, body: &str| {
        format!("export view V({params}) {{\n    ```html\n    {body}\n    ```\n}}")
    };
    // A slot nobody declared.
    let unknown = p.code(&view("name: string", "<p>{nam}</p>"));
    assert_eq!(unknown["code"], "KS_NAME");
    let file = fs::read_to_string(p.0.join("views.kscript")).unwrap();
    let (from, to) = (
        unknown["start"].as_u64().unwrap() as usize,
        unknown["end"].as_u64().unwrap() as usize,
    );
    assert!(file[from..to].contains("nam"), "{}", &file[from..to]);
    // A field the parameter's type does not have.
    assert_eq!(
        p.code(&view("book: models.Book", "<p>{book.titel}</p>"))["code"],
        "KS_FIELD"
    );
    // A handler: a view has no actions.
    assert_eq!(
        p.code(&view("name: string", "<button on={name}>x</button>"))["code"],
        "KS_VIEW"
    );
    // A URL sink takes a slot only as `a href`, `img src` or `form action`
    // whose value opens with the slot or a literal path root.
    for body in [
        "<a href=\"x{name}\">x</a>",
        "<iframe src=\"{name}\"></iframe>",
        "<script>var t = {name}</script>",
    ] {
        assert_eq!(
            p.code(&view("name: string", body))["code"],
            "KS_VIEW",
            "{body}"
        );
    }
    // Foreign content and script escapes parse differently from HTML text.
    for body in [
        "<svg><title><a href=\"{name}\">x</a></title></svg>",
        "<script><!--<script></script>{name}</script>",
    ] {
        assert_eq!(
            p.code(&view("name: string", body))["code"],
            "KS_VIEW",
            "{body}"
        );
    }
    // A path this long is refused, not compiled recursively.
    let path = ".a".repeat(2000);
    assert_eq!(
        p.code(&view("name: string", &format!("<p>{{name{path}}}</p>")))["code"],
        "KS_VIEW"
    );
    // A parameter that is not `name: Type`, and a duplicate one.
    assert_eq!(
        p.code("export view V(1) {\n    ```html\n    <p></p>\n    ```\n}")["code"],
        "KS_VIEW"
    );
    assert_eq!(
        p.code(&view("a: string, a: string", "<p></p>"))["code"],
        "KS_DUPLICATE"
    );
    // No fence, and a second fence.
    assert_eq!(p.code("export view V(a: string) {\n}")["code"], "KS_VIEW");
    // A name that is not capitalised.
    assert_eq!(
        p.code("export view small(a: string) {\n    ```html\n    <p></p>\n    ```\n}")["code"],
        "KS_VIEW"
    );
}
