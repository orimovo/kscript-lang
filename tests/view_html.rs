//! `view` declarations whose library exports `sealed type Html with [string]`:
//! the fence compiles to code, every slot is escaped for where it sits and only
//! the compiler turns the result into `Html`.

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

// A stand-in for the view library: the contract the compiler calls, with
// escaping just strong enough to show which function filled each slot.
const LIB: &str = r#"
export sealed type Html with [string] {}

fn entities(text: string): string {
    let tags = text->replace("&", "&amp;")->replace("<", "&lt;")->replace(">", "&gt;")
    return tags->replace('"', "&quot;")->replace("'", "&#39;")
}

export fn escapeValue(value: any): string {
    if value->type() == "null" { return "" }
    return entities("{value}")
}

export fn escapeUrl(value: any, attribute: string, next: string): string {
    let text = "{value}"
    if text->contains(":") and not text->startsWith("https:") => throw ViewError "scheme"
    if text->startsWith("//") or text == "" and next == "/" => throw ViewError "host"
    return entities(text)
}

export fn escapePath(value: any): string => entities("{value}"->replace("/", "%2F")->replace(":", "%3A"))

export fn unsafeRaw(text: string): Html => text
"#;

const PAGES: &str = r#"import './view.kscript' as view

export interface Book { id: int, title: string }

export view Site(title: string, content: view.Html, footer: view.Html? = null) {
    ```html
    <title>{title}</title><main>{content}</main>{footer}
    ```
}

export view Card(book: Book, note: string?, tone: string = "plain", done: bool = false) {
    ```html
    <div class="{tone}" title={note}><input checked={done} disabled={not done}><a href="/b/{book.id}?q={book.title}">{book.title->upper()}</a></div>
    ```
}

export view Shelf(books: list<Book>, counts: map, mode: string, link: string) {
    ```html
    {layout Site(title: mode)}
    {let total = books.length}
    <p>{total}</p>
    {if total == 0}none{else if total == 1}one{else}many{end}
    {for book in books}{Card(book, null)}{end}
    {for name, count in counts}<i>{name}={count}</i>{end}
    {for i in 0..2}<b>{i}</b>{end}
    {match mode}{case "a"}A{case "b"}B{else}?{end}
    <a href="{link}">x</a><img src="{link}/{mode}">
    <textarea>{link}</textarea>
    <p>\{literal} {link ?? "none"}</p>
    <script>var a = {ok: 1};</script>
    ```
}
"#;

const APP: &str = r#"import './view.kscript' as view
import './pages.kscript' as pages

echo pages.Card({id: 1, title: "A/b"}, "\"q\"", tone: "x\" onclick=\"y", done: true)
echo pages.Shelf([{id: 2, title: "</a><!--"}], {k: 3}, "a", "https://e.test/</textarea><!--")
let hostile = pages.Shelf([], {}, "z", "javascript:alert(1)") catch => null
echo hostile == null
echo pages.Site("t", pages.Card({id: 3, title: "c"}, null), footer: pages.Card({id: 4, title: "f"}, null))
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-viewhtml-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("view.kscript", LIB);
        p
    }
    fn put(&self, path: &str, source: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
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
    /// The code of the first diagnostic for `body` and the source it spans.
    fn diagnostic(&self, body: &str) -> (String, String) {
        let file = format!("import './view.kscript' as view\n{body}\n");
        self.put("pages.kscript", &file);
        self.put("main.test.kscript", "import './pages.kscript' as pages\n");
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{body}: {data}");
        let diagnostic = &data["diagnostics"][0];
        let at = |key: &str| diagnostic[key].as_u64().unwrap_or(0) as usize;
        (
            diagnostic["code"].as_str().unwrap().to_owned(),
            file.get(at("start")..at("end"))
                .unwrap_or_default()
                .to_owned(),
        )
    }
    fn refused(&self, params: &str, body: &str, code: &str, spanned: &str) {
        let source = format!("export view V({params}) {{\n```html\n{body}\n```\n}}");
        let (found, text) = self.diagnostic(&source);
        assert_eq!(found, code, "{body}: {text}");
        assert!(text.contains(spanned), "{body}: spans {text:?}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn views_compile_to_escaped_html_on_both_backends() {
    let p = Project::new("parity");
    p.put("pages.kscript", PAGES);
    p.put("main.test.kscript", APP);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    let output = vm["output"].as_str().unwrap().to_owned();
    for part in [
        // Attribute, nullable, boolean, path and text slots.
        "<div class=\"x&quot; onclick=&quot;y\" title=\"&quot;q&quot;\"><input checked >",
        "<a href=\"/b/1?q=A%2Fb\">A/B</a></div>",
        // The layout wraps the content, and nested `Html` is not escaped again.
        "<title>a</title><main>\n    <p>1</p>",
        "one",
        "<div class=\"plain\" ><input  disabled><a href=\"/b/2?q=&lt;%2Fa&gt;&lt;!--\">&lt;/A&gt;&lt;!--</a></div>",
        "<i>k=3</i>",
        "<b>0</b><b>1</b>",
        "<textarea>https://e.test/&lt;/textarea&gt;&lt;!--</textarea>",
        "<p>{literal} https:",
        "<script>var a = {ok: 1};</script></main>",
        "\ntrue",
        // `Html?` passes unchanged when it holds a value.
        "</main><div class=\"plain\" >",
    ] {
        assert!(output.contains(part), "missing {part:?} in {output}");
    }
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
    let native = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(native.stdout, format!("{output}\n").as_bytes());
}

#[test]
fn nothing_but_a_view_or_the_library_makes_html() {
    let p = Project::new("seal");
    for body in [
        "export fn f(s: string): view.Html => s",
        "export fn f(): view.Html => \"<script>\"",
        "export fn f() { let h: view.Html = \"x\"; echo h }",
        "export view Page(content: view.Html) {\n```html\n{content}\n```\n}\nexport fn f(s: string) { echo Page(s) }",
        // A layout result is cast like any other.
        "export fn Frame(content: view.Html): string => content\nexport view V() {\n```html\n{layout Frame()}\nx\n```\n}",
        // An early return inside a slot's recovery is still the view's result.
        "fn fail(): int => throw \"x\"\nexport view V(s: string) {\n```html\n{let n = fail() catch => return s}\n```\n}",
    ] {
        let (code, _) = p.diagnostic(body);
        assert_eq!(code, "KS_SEALED", "{body}");
    }
    // `Html` is markup, so no attribute, URL or raw text context takes it.
    for body in [
        "<p title=\"{h}\">",
        "<p title={h}>",
        "<a href=\"{h}\">x</a>",
        "<a href=\"/{h}\">x</a>",
        "<textarea>{h}</textarea>",
    ] {
        p.refused("h: view.Html", body, "KS_TYPE", "h");
    }
}

#[test]
fn a_package_cannot_call_unsafe_raw() {
    let p = Project::new("raw");
    p.put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"t/view":{"path":"viewlib"},"t/widgets":{"path":"widgets"}}}"#,
    );
    p.put(
        "viewlib/kscript.json",
        r#"{"schemaVersion":1,"name":"t/view","kind":"library","version":"0.1.0","exports":{".":"index.kscript"}}"#,
    );
    p.put("viewlib/index.kscript", LIB);
    p.put(
        "widgets/kscript.json",
        r#"{"schemaVersion":1,"name":"t/widgets","kind":"library","version":"0.1.0","exports":{".":"index.kscript"},"dependencies":{"t/view":{"shared":true}}}"#,
    );
    p.put(
        "widgets/index.kscript",
        "import \"t/view\" as view\nexport fn banner(s: string): view.Html => view.unsafeRaw(s)\n",
    );
    p.put(
        "main.test.kscript",
        "import \"t/widgets\" as widgets\necho widgets.banner(\"<b>\")\n",
    );
    let (status, data) = p.run(&["lock", "main.test.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_GRANT", "{data}");
    // The application may.
    p.put(
        "main.test.kscript",
        "import \"t/view\" as view\necho view.unsafeRaw(\"<b>\")\n",
    );
    p.ok(&["lock", "main.test.kscript"]);
}

#[test]
fn a_slot_or_directive_in_an_unsafe_place_is_refused() {
    let p = Project::new("places");
    for (body, spanned) in [
        // Directives outside element text.
        ("<p {if x}class=\"a\"{end}>", "{if"),
        ("<p class=\"{if x}a{end}\">", "{if x}"),
        ("<title>{if x}a{end}</title>", "{if x}"),
        ("<script>{if x}a{end}</script>", "{end}"),
        ("<style>p { color: {x} }</style>", "{x}"),
        // A branch or slot that finishes a tag or an end tag.
        ("<{if x}{end}script>", "{if x}"),
        ("<{x}>", "{x}"),
        ("</{x}>", "{x}"),
        ("<!{x}>", "{x}"),
        ("<textarea></tex{x}tarea></textarea>", "{"),
        ("<div{x}>", "{x}"),
        ("<div {x}>", "{x}"),
        ("<p></p {x}>", "{x}"),
        ("<!DOCTYPE {x}>", "{x}"),
        ("<p></p a=\">\">{x}", "</p"),
        // Blocks that end in another state.
        ("{if x}<svg>{end}</svg>", "{end}"),
        ("<svg>{if x}</svg>{else}{end}", "{else}"),
        ("{if x}<!--{end}-->", "{if x}"),
        ("{if x}<p title=\"{end}\">", "{end}"),
        ("{if x}a", "{if x}"),
        ("a{end}", "{end}"),
        ("{for y in x}{else}{end}", "{else}"),
        ("{match x} a {case \"a\"}{end}", "a"),
        // Unclosed markup would swallow whatever follows the view.
        ("<p title=\"{x}\"", "<"),
        ("<script>", ""),
        ("<!-- {x}", "<!--"),
        ("<textarea>{x}", ""),
        ("a <", ""),
        ("<svg><p></p>", ""),
        // Sinks.
        ("<a href=\"javascript:{x}\">y</a>", "{x}"),
        ("<a href=\"java{x}\">y</a>", "{x}"),
        ("<a href=\"{x}script:alert(1)\">y</a>", "{x}"),
        ("<a href=\"{x}&#58;alert(1)\">y</a>", "{x}"),
        ("<a href=\"//{x}\">y</a>", "{x}"),
        ("<a href=\"/\\a{x}\">y</a>", "{x}"),
        ("<a href=\"/&#47;{x}\">y</a>", "{x}"),
        ("<a href=\"/\t/{x}\">y</a>", "{x}"),
        ("<meta http-equiv=\"refresh\" content=\"0;url={x}\">", "{x}"),
        ("<img srcset=\"{x}\">", "{x}"),
        ("<p onclick=\"{x}\">", "{x}"),
        ("<p onclick={x}>", "{x}"),
        ("<p style={x}>", "{x}"),
        ("<iframe srcdoc=\"{x}\"></iframe>", "{x}"),
        ("<script src=\"{x}\"></script>", "{x}"),
        ("<link href=\"{x}\">", "{x}"),
        ("<p title=a{x}>", "{"),
        ("<p title={x}y>", "{x}"),
        ("<svg><text>{x}</text></svg>", "{x}"),
        ("<svg><a href=\"{x}\">y</a></svg>", "{x}"),
        ("<p>{x +}</p>", "x +"),
    ] {
        p.refused("x: string", body, "KS_VIEW", spanned);
    }
    // A boolean attribute takes a bool only.
    p.refused("x: string", "<input disabled={x}>", "KS_TYPE", "x");
    // Markup from another view may not enter a select.
    p.refused("h: view.Html", "<select>{h}</select>", "KS_TYPE", "h");
    // Names and fields are checked like any other code.
    p.refused("x: string", "<p>{y}</p>", "KS_NAME", "y");
    p.refused("x: string", "<p>{x.title}</p>", "KS_FIELD", "title");
}

#[test]
fn views_are_bounded() {
    let p = Project::new("bounds");
    let deep = "{if x}".repeat(33) + &"{end}".repeat(33);
    p.refused("x: bool", &deep, "KS_VIEW", "{if x}");
    let long = format!("<p>{{x + \"{}\"}}</p>", "a".repeat(1100));
    p.refused("x: string", &long, "KS_VIEW", "{");
    // A layout that wraps itself never ends.
    p.refused(
        "content: view.Html",
        "{layout V()}\n{content}",
        "KS_VIEW",
        "{layout V()}",
    );
    let mut chain = String::new();
    for i in 0..10 {
        chain += &format!(
            "export view L{i}(content: view.Html) {{\n```html\n{{layout L{}()}}\n{{content}}\n```\n}}\n",
            i + 1
        );
    }
    chain += "export view L10(content: view.Html) {\n```html\n{content}\n```\n}";
    assert_eq!(p.diagnostic(&chain).0, "KS_VIEW");
    // A runaway loop ends at the runtime limits.
    p.put(
        "pages.kscript",
        "import './view.kscript' as view\nexport view V(n: int) {\n```html\n{for i in 0..n}{end}\n```\n}\n",
    );
    p.put(
        "main.test.kscript",
        "import './pages.kscript' as pages\necho pages.V(1000000000)\n",
    );
    p.ok(&["lock", "main.test.kscript"]);
    let (status, data) = p.run(&["run", "main.test.kscript", "--locked"]);
    assert_ne!(status, Some(0), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_STEP_LIMIT", "{data}");
}

#[test]
fn svg_and_math_hold_no_raw_text_or_integration_points() {
    let p = Project::new("foreign");
    for (body, spanned) in [
        ("<svg><title><script>/*</title></svg>*/{x}</script>", "<"),
        ("<svg><title>{x}</title></svg>", "{x}"),
        ("<svg><title>{if true}a{end}</title></svg>", "{if true}"),
        ("<svg><style><a></style></svg>", "<"),
        (
            "<svg><foreignObject></foreignObject></svg>",
            "<foreignObject>",
        ),
        (
            "<math><annotation-xml></annotation-xml></math>",
            "<annotation-xml>",
        ),
    ] {
        p.refused("x: string", body, "KS_VIEW", spanned);
    }
    p.put(
        "pages.kscript",
        "import './view.kscript' as view\nexport view Icon() {\n```html\n<svg><title>Close</title><desc>A cross</desc><path d=\"M0\"/></svg>\n```\n}\n",
    );
    p.put("main.test.kscript", "import './pages.kscript' as pages\n");
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
}
