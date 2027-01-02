//! `view` declarations whose library exports `sealed type Html with [string]`:
//! the fence compiles to code, every slot is escaped for where it sits and only
//! the compiler turns the result into `Html`.

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

// A stand-in for the view library: the contract the compiler calls, with
// escaping just strong enough to show which function filled each slot.
const LIB: &str = r##"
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

export fn escapeCss(value: any): string {
    let text = "{value}"
    let token = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.%"
    let body = text->startsWith("#") ? text->slice(1) : text
    if body.length == 0 or not body->containsOnly(token) => throw ViewError "css"
    return text
}

export fn escapeAsset(value: any): string {
    let text = "{value}"
    if text == "" or text->contains("/") or text->contains("..") => throw ViewError "asset"
    return entities(text)
}

export fn unsafeRaw(text: string): Html => text
"##;

// The rest of the contract, for `k:page`.
const PAGE: &str = r##"
export struct Page { title: string, lang: string = "en" }

export fn page(self: Page, head: Html, body: Html): Html => "<!DOCTYPE html><html lang=\"{escapeValue(self.lang)}\"><head><title>{escapeValue(self.title)}</title>" + head + "</head>" + body + "</html>"
"##;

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
    <k:layout Site(title: mode) />
    <k:let total = books.length />
    <p>{total}</p>
    <k:if total == 0>none<k:else if total == 1 />one<k:else />many</k:if>
    <k:for book in books>{Card(book, null)}</k:for>
    <k:for name, count in counts><i>{name}={count}</i></k:for>
    <k:for i in 0..2><b>{i}</b></k:for>
    <k:match mode><k:case "a" />A<k:case "b" />B<k:else />?</k:match>
    <a href="{link}">x</a><img src="{link}/{mode}">
    <textarea>{link}</textarea>
    <p>\{literal} {link ?? "none"}</p>
    <k:raw><code>{raw} <k-x></code></k:raw>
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
        assert_eq!(status, Some(1), "{body}: {data}");
        let diagnostic = &data["diagnostics"][0];
        let at = |key: &str| diagnostic[key].as_u64().unwrap_or(0) as usize;
        (
            diagnostic["code"].as_str().unwrap().to_owned(),
            file.get(at("start")..at("end"))
                .unwrap_or_default()
                .to_owned(),
        )
    }
    /// What `main.test.kscript` prints, the same on the VM and standalone.
    fn both(&self) -> String {
        self.ok(&["lock", "main.test.kscript"]);
        let vm = self.ok(&["run", "main.test.kscript", "--locked"]);
        let output = vm["output"].as_str().unwrap().to_owned();
        let exe = format!("app{}", std::env::consts::EXE_SUFFIX);
        let mode = if cfg!(feature = "fast-build") {
            "--fast"
        } else {
            "--native"
        };
        let build = ["build", "main.test.kscript", "--out", &exe, mode];
        self.ok(&[&build[..], &["--locked"]].concat());
        let native = Command::new(self.0.join(&exe))
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(native.status.success(), "{native:?}");
        assert_eq!(native.stdout, format!("{output}\n").as_bytes());
        output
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
        "<title>a</title><main>\n<p>1</p>",
        "one",
        "<div class=\"plain\" ><input  disabled><a href=\"/b/2?q=&lt;%2Fa&gt;&lt;!--\">&lt;/A&gt;&lt;!--</a></div>",
        "<i>k=3</i>",
        "<b>0</b><b>1</b>",
        "<textarea>https://e.test/&lt;/textarea&gt;&lt;!--</textarea>",
        "<p>{literal} https:",
        "<code>{raw} <k-x></code>",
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
        "export fn Frame(content: view.Html): string => content\nexport view V() {\n```html\n<k:layout Frame() />\nx\n```\n}",
        // An early return inside a slot's recovery is still the view's result.
        "fn fail(): int => throw \"x\"\nexport view V(s: string) {\n```html\n<k:let n = fail() catch => return s />\n```\n}",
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
        // k: tags outside element text.
        ("<p <k:if x>class=\"a\"</k:if>>", "<k:"),
        ("<p class=\"<k:if x>a</k:if>\">", "<k:"),
        ("<p title=\"a\" data-k=<k:else />>", "<k:"),
        ("<title><k:if x>a</k:if></title>", "<k:"),
        ("<textarea></k:if></textarea>", "</k"),
        ("<script><k:if x>a</k:if></script>", "<k:"),
        ("<style></k:for></style>", "</k"),
        ("<noscript><k:if x>a</k:if></noscript>", "<k:"),
        ("<svg><desc><k:if x></desc></svg>", "<"),
        ("<p></p <k:if x>>", "<"),
        // Retired forms, and slots in raw text.
        ("{if x}a{end}", "{if x}"),
        ("a{end}", "{end}"),
        ("<p class=\"{if x}\">", "{if x}"),
        ("<style>p { color: {x} }</style>", "{x}"),
        // A branch or slot that finishes a tag or an end tag.
        ("<<k:if x></k:if>script>", "<k:if x>"),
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
        ("<k:if x><svg></k:if></svg>", "</k:if>"),
        ("<svg><k:if x></svg><k:else /></k:if>", "<k:else />"),
        ("<k:if x><!--</k:if>-->", "<k:if x>"),
        ("<k:if x><p title=\"</k:if>\">", "</k"),
        ("<k:if x>a", "<k:if x>"),
        ("a</k:if>", "</k:if>"),
        ("<k:for y in x></k:if>", "</k:if>"),
        ("<k:for y in x><k:else /></k:for>", "<k:else />"),
        ("<k:match x> a <k:case \"a\" /></k:match>", "a"),
        ("<k:match x></k:match>", "</k:match>"),
        ("<k:case \"a\" />", "<k:case"),
        // Malformed k: tags.
        ("<k:if x />a", "<k:if x />"),
        ("<k:if x><k:else></k:if>", "<k:else>"),
        ("<k:let n = x>", "<k:let n = x>"),
        ("<k:iff x></k:iff>", "<k:iff x>"),
        ("<K:if x></k:if>", "<K:"),
        ("<k:if x></K:if>", "</K:"),
        ("<k:if x></k:if x>", "</k:if x>"),
        ("<k:else></k:else>", "<k:else>"),
        ("<k:if x", "<k:if"),
        ("<k:if \"x></k:if>", "<k:if"),
        ("<k:raw>a", "<k:raw>"),
        ("<k:raw x></k:raw>", "<k:raw x>"),
        // Raw content cannot leave anything open for a later slot.
        ("<k:raw><p title=\"</k:raw>{x}\">", "<"),
        ("<k:raw><svg></k:raw>{x}</svg>", "<k:raw>"),
        ("<k:raw><!--</k:raw>{x}-->", "<!--"),
        ("<k:raw><script></k:raw>{x}</script>", ""),
        ("<k:raw><</k:raw>{x}>", "<k:raw>"),
        ("<select><k:raw></select></k:raw>", "<k:raw>"),
        // A comparison cannot end a tag early.
        ("<k:if x > \"b\"></k:if>", "<k:if x >"),
        ("<k:if x>\"b\"></k:if>", "<k:if x>"),
        ("<k:if x>x</p><k:else if x > x /></k:if>", "<"),
        ("<k:for c in x->split(\"\")>{c}> 0</k:for>", "<k:for"),
        ("<k:let n = x.length > 1 />", "<k:let n = x.length >"),
        ("<k:match x>0><k:case \"a\" /></k:match>", "<k:match x>"),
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
fn a_k_tag_header_is_read_as_kscript() {
    let p = Project::new("header");
    p.put(
        "pages.kscript",
        "import './view.kscript' as view\nexport view V(n: int, s: string) {\n```html\n<k:if (n > 1) and n >= 2>big</k:if><k:for c in s->split(\">\")><i>{c}</i></k:for><k:let m = (n > 0) ? \"}>\" : \"\" />{m}<b>1 &gt; 0</b><!-- <k:if> -->\n```\n}\n",
    );
    p.put(
        "main.test.kscript",
        "import './pages.kscript' as pages\necho pages.V(3, \"a>b\")\n",
    );
    p.ok(&["lock", "main.test.kscript"]);
    let output = p.ok(&["run", "main.test.kscript", "--locked"])["output"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        output,
        "big<i>a</i><i>b</i>}&gt;<b>1 &gt; 0</b><!-- <k:if> -->"
    );
}

#[test]
fn views_are_bounded() {
    let p = Project::new("bounds");
    let deep = "<k:if x>".repeat(33) + &"</k:if>".repeat(33);
    p.refused("x: bool", &deep, "KS_VIEW", "<k:if x>");
    let long = format!("<p>{{x + \"{}\"}}</p>", "a".repeat(1100));
    p.refused("x: string", &long, "KS_VIEW", "{");
    // A layout that wraps itself never ends.
    p.refused(
        "content: view.Html",
        "<k:layout V() />\n{content}",
        "KS_VIEW",
        "<k:layout V() />",
    );
    let mut chain = String::new();
    for i in 0..10 {
        chain += &format!(
            "export view L{i}(content: view.Html) {{\n```html\n<k:layout L{}() />\n{{content}}\n```\n}}\n",
            i + 1
        );
    }
    chain += "export view L10(content: view.Html) {\n```html\n{content}\n```\n}";
    assert_eq!(p.diagnostic(&chain).0, "KS_VIEW");
    // A runaway loop ends at the runtime limits.
    p.put(
        "pages.kscript",
        "import './view.kscript' as view\nexport view V(n: int) {\n```html\n<k:for i in 0..n></k:for>\n```\n}\n",
    );
    p.put(
        "main.test.kscript",
        "import './pages.kscript' as pages\necho pages.V(1000000000)\n",
    );
    p.ok(&["lock", "main.test.kscript"]);
    let (status, data) = p.run(&[
        "run",
        "main.test.kscript",
        "--steps",
        "50000000",
        "--locked",
    ]);
    assert_ne!(status, Some(0), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_STEP_LIMIT", "{data}");
}

#[test]
fn svg_and_math_hold_no_raw_text_or_integration_points() {
    let p = Project::new("foreign");
    for (body, spanned) in [
        ("<svg><title><script>/*</title></svg>*/{x}</script>", "<"),
        ("<svg><title>{x}</title></svg>", "{x}"),
        ("<svg><title><k:if true>a</k:if></title></svg>", "<"),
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

#[test]
fn a_view_and_its_layout_can_be_imported_by_name() {
    let p = Project::new("named");
    p.put(
        "layouts.kscript",
        "import './view.kscript' as view\nexport view Frame(content: view.Html) {\n```html\n<main>{content}</main>\n```\n}\nexport view Item(n: int) {\n```html\n<i>{n}</i>\n```\n}\n",
    );
    p.put(
        "app.kscript",
        "import './view.kscript' as view\nimport './layouts.kscript' { Frame, Item }\nview Page(n: int) {\n```html\n<k:layout Frame() />\n<k:for i in 0..n>{Item(i)}</k:for>\n```\n}\necho Page(2)\n",
    );
    let data = p.ok(&["run", "app.kscript", "--json"]);
    let text = data.to_string();
    assert!(
        text.contains("<main>") && text.contains("<i>1</i>"),
        "{text}"
    );
}

// Lowering an inline `html` function replaces its fence, never its guard.
#[test]
fn a_guarded_html_function_still_asks_its_policy() {
    let p = Project::new("guarded");
    p.put(
        "main.test.kscript",
        r#"import './view.kscript' as view
fn known(name: string): bool => name != "<b>"
fn banner(name: string)->can(known) => ```html
<p>{name}</p>
```
echo banner("a&b")
echo banner("<b>") catch Forbidden => "no""#,
    );
    let output = p.ok(&["run", "main.test.kscript"])["output"].clone();
    let output = output.as_str().unwrap();
    assert!(output.contains("a&amp;b"), "{output}");
    assert!(output.ends_with("\nno"), "{output}");
}

// Nor an add-on, which wraps the sealed markup rather than the fence's text.
#[test]
fn an_add_on_keeps_an_html_function_a_view() {
    let p = Project::new("add-on");
    p.put(
        "main.test.kscript",
        r#"import './view.kscript' as view
modifier plain<T> on fn(..): T => next()
fn banner(name: string)->plain() => ```html
<p>{name}</p>
```
echo banner("a&b")"#,
    );
    let output = p.ok(&["run", "main.test.kscript"])["output"].clone();
    assert!(output.as_str().unwrap().contains("a&amp;b"), "{output}");
}

const DRAWN: &str = r##"import './view.kscript' as view
struct Ring { w: int, tilt: float, uid: string, route: string }
struct Nav { label: string, secret: hidden string, items: list<string> }
view Glyph(o: Ring, color: string) {
    ```html
    <i style="--c:{color};--pad:{o.w}px; width:calc(100% - {o.w}px);margin:-{o.w}px"></i><svg viewBox="0 0 {o.w} {o.w * 2}" width="{o.w}"><g id="g-{o.uid}" class={o.uid} transform="rotate({o.tilt} 1 2)" clip-path="url(#c-{o.uid})"><k:for at in 0..2><stop offset="{at}" stop-color="{color}"/></k:for><path d="{o.route}" stroke="url(#g-{o.uid})"/></g></svg>
    ```
}
view Data(nav: Nav, items: list<string>) {
    ```html
    <script type="application/json">{nav}</script><script type="application/ld+json"> {items->toJson()} </script>
    ```
}
let ring = Ring(w: 3, tilt: -1.5, uid: "u", route: "M0 0\"><script>")
echo Glyph(ring, "#8A50FF")
echo Data({label: "</script><!--&", secret: "s3cret", items: ["<b>"]}, ["</SCRIPT>"])
for hostile in ["red;background:url(//x)", "url(//x)", "}", "\"><script>", "", "a b", "x/**/", "\\75rl", "expression(1)", "&#59;", "var(--x)"] {
    let out = Glyph(ring, hostile) catch => null
    if out != null => echo "accepted " + hostile
}"##;

#[test]
fn drawings_styles_and_page_data_take_values_on_both_backends() {
    let p = Project::new("drawn");
    p.put("main.test.kscript", DRAWN);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    let output = vm["output"].as_str().unwrap().to_owned();
    let expected = [
        r##"<i style="--c:#8A50FF;--pad:3px; width:calc(100% - 3px);margin:-3px"></i><svg viewBox="0 0 3 6" width="3"><g id="g-u" class="u" transform="rotate(-1.5 1 2)" clip-path="url(#c-u)"><stop offset="0" stop-color="#8A50FF"/><stop offset="1" stop-color="#8A50FF"/><path d="M0 0&quot;&gt;&lt;script&gt;" stroke="url(#g-u)"/></g></svg>"##,
        r#"<script type="application/json">{"label":"\u003c/script\u003e\u003c!--\u0026","items":["\u003cb\u003e"]}</script><script type="application/ld+json"> ["\u003c/SCRIPT\u003e"] </script>"#,
    ]
    .join("\n");
    assert_eq!(output, expected);
    let exe = format!("drawn{}", std::env::consts::EXE_SUFFIX);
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
    assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn a_style_slot_is_one_value_of_a_literal_property() {
    let p = Project::new("style");
    for style in [
        "{x}",
        "{x}:red",
        "color:red;{x}",
        "co{x}:red",
        "color:r{x}",
        "color:{x}{x}",
        "color:{x}px{x}",
        "color:{x}(1)",
        "color:{x}rl(1)",
        "color:url({x})",
        "color:URL({x})",
        "color:src({x})",
        "color:image-set({x})",
        "color:attr({x})",
        "color:expression({x})",
        "color:u\\72l({x})",
        "color:'{x}'",
        "color:&#34;{x}",
        "color:/*{x}*/",
        "color:{x}/**/",
        "color:{x};background:url(//e.test)",
        "color:{x};background:'a'",
        "color:{x};@import a",
        "filter:progid:{x}",
        "color:({x}",
        "color:{x})",
        "color:(;color:{x})",
        "color:é{x}",
        ":{x}",
        "a b:{x}",
        "color:var(--{x})",
        "color:a-{x}",
        "color:red ! {x}",
        "color:red !{x}",
    ] {
        p.refused(
            "x: string",
            &format!("<p style=\"{style}\">"),
            "KS_VIEW",
            "",
        );
    }
    for body in [
        "<p style={x}>",
        "<math style=\"color:{x}\"><mrow style=\"color:{x}\"></mrow></math>",
        "<style>p{color:{x}}</style>",
    ] {
        p.refused("x: string", body, "KS_VIEW", "{x}");
    }
}

#[test]
fn an_svg_takes_no_url_text_or_animated_value() {
    let p = Project::new("vector");
    for body in [
        "<svg><text>{x}</text></svg>",
        "<svg><a href=\"{x}\">y</a></svg>",
        "<svg><a href=\"/b/{x}\">y</a></svg>",
        "<svg><a xlink:href=\"{x}\">y</a></svg>",
        "<svg><use href=\"#{x}\"/></svg>",
        "<svg><image href=\"{x}\"/></svg>",
        "<svg><img src=\"{x}\"></svg>",
        "<svg><set attributeName=\"href\" to=\"{x}\"/></svg>",
        "<svg><animate attributeName=\"{x}\"/></svg>",
        "<svg><animate values=\"{x}\"/></svg>",
        "<svg><animate from=\"{x}\" by=\"{x}\"/></svg>",
        "<svg><g onclick=\"{x}\"/></svg>",
        "<svg><g onbegin=\"{x}\"/></svg>",
        "<svg><script>{x}</script></svg>",
        "<svg><script type=\"application/json\">{x}</script></svg>",
        "<svg><style>{x}</style></svg>",
        "<svg><title>{x}</title></svg>",
        "<svg><g fill=\"url({x})\"/></svg>",
        "<svg><g fill=\"url(//e.test/#{x})\"/></svg>",
        "<svg><g fill=\"url(#a) {x}\"/></svg>",
        "<svg><g fill=\"url(#{x}\"/></svg>",
        "<svg><g fill=\"url(#a{x}) url(//e.test)\"/></svg>",
        "<svg><g fill=\"url(#&#41;{x})\"/></svg>",
        "<svg><g fill=\"{x}{x}\"/></svg>",
        "<svg><g fill=\"x{x}\"/></svg>",
        "<svg><g mask=\"{x}\"/></svg>",
        "<svg><math><mrow class=\"{x}\"/></math></svg>",
        "<math><mrow class=\"{x}\"/></math>",
        "<svg><g width={x}/></svg>",
        "<p d=\"{x}\">",
    ] {
        p.refused("x: string", body, "KS_VIEW", "{");
    }
    // Geometry takes a number the compiler can see, never text or `any`.
    for params in ["x: string", "x: any", "x: int?", "x: bool", "x: money"] {
        for attribute in ["width", "viewBox", "transform", "dur"] {
            let body = format!("<svg {attribute}=\"1 {{x}}\"></svg>");
            p.refused(params, &body, "KS_TYPE", "x");
        }
    }
    for params in ["x: any", "x: string?", "x: list<string>", "x: view.Html"] {
        p.refused(params, "<p style=\"color:{x}\">", "KS_TYPE", "x");
        p.refused(params, "<svg><g fill=\"{x}\"/></svg>", "KS_TYPE", "x");
    }
}

#[test]
fn only_a_script_that_never_runs_takes_page_data() {
    let p = Project::new("data");
    for body in [
        "<script>{x}</script>",
        "<script type>{x}</script>",
        "<script type=\"\">{x}</script>",
        "<script type type=\"application/json\">{x}</script>",
        "<script type=\"module\" type=\"application/json\">{x}</script>",
        "<script type=\"module\">{x}</script>",
        "<script type=\"importmap\">{x}</script>",
        "<script type=\"speculationrules\">{x}</script>",
        "<script type=\"text/javascript\">{x}</script>",
        "<script type=\" application/json\">{x}</script>",
        "<script data-type=\"application/json\">{x}</script>",
        "<script type=\"application/json\">{x}{x}</script>",
        "<script type=\"application/json\">{x},1</script>",
        "<script type=\"application/json\">[{x}]</script>",
        "<script type=\"application/json\">{x}<!--</script>",
        "<script type=\"application/json\">{x}",
        "<select><script type=\"application/json\">{x}</script></select>",
        "<style type=\"application/json\">{x}</style>",
        "<noscript><script type=\"application/json\">{x}</script></noscript>",
        "<script type=\"application/json\">{x->toJson(x)}</script>",
    ] {
        p.refused("x: string", body, "KS_VIEW", "");
    }
    let body = "<script type=\"application/json\">{x}</script>";
    p.refused("x: view.Html", body, "KS_TYPE", "x");
    p.refused("x: hidden string", body, "KS_HIDDEN", "x");
}

// A library without `escapeCss` still fills numbers, never text.
#[test]
fn text_in_css_needs_the_library_to_check_it() {
    let p = Project::new("no-css");
    let (before, after) = LIB.split_once("export fn escapeCss").unwrap();
    let (_, after) = after.split_once("\n}\n").unwrap();
    p.put("view.kscript", &format!("{before}{after}"));
    let body = "<p style=\"--c:{x}\">";
    p.refused("x: string", body, "KS_SIGNATURE", "x");
    p.put(
        "main.test.kscript",
        &format!("import './view.kscript' as view\nview V(x: int) {{\n```html\n{body}\n```\n}}\necho V(4)\n"),
    );
    let data = p.ok(&["run", "main.test.kscript"]);
    assert_eq!(data["output"], "<p style=\"--c:4\">");
}

// Page data follows `toJson`: marked fields stay out and nothing in the view
// can ask for them.
#[test]
fn page_data_leaves_out_what_json_leaves_out() {
    let p = Project::new("secrets");
    let source = |params: &str, slot: &str, call: &str| {
        format!(
            r#"import './view.kscript' as view
struct Kept {{ a: string, h: hidden string, p?: private string }}
struct Own {{ a: string, b: string
    fn toJson(): string => "[\"<\"]"
}}
view V({params}) {{
    ```html
    <script type="application/json">{{{slot}}}</script>
    ```
}}
echo V({call})
"#
        )
    };
    let kept = "Kept(a: \"x\", h: \"SECRET\", p: \"SECRET\")";
    for (params, slot, call, json) in [
        ("x: Kept", "x", kept, r#"{"a":"x"}"#),
        ("x: list<Kept>", "x", &format!("[{kept}]"), r#"[{"a":"x"}]"#),
        ("x: Own", "x", "{a: \"x\", b: \"INNER\"}", r#"["\u003c"]"#),
        ("x: int?", "x ?? 4", "null", "4"),
    ] {
        p.put("main.test.kscript", &source(params, slot, call));
        let output = p.ok(&["run", "main.test.kscript"])["output"].take();
        let expected = format!("<script type=\"application/json\">{json}</script>");
        assert_eq!(output, expected, "{params}");
    }
    for (params, slot, call, code) in [
        ("x: Kept", "x->withHidden()", kept, "KS_HIDDEN"),
        ("x: Kept", "x->withHidden()->toJson()", kept, "KS_HIDDEN"),
        ("x: any", "x", "1", "KS_TYPE"),
        ("x: int?", "x", "null", "KS_NULLABLE"),
    ] {
        p.put("main.test.kscript", &source(params, slot, call));
        let (status, data) = p.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(1), "{slot}: {data}");
        assert_eq!(data["diagnostics"][0]["code"], code, "{slot}: {data}");
    }
}

const HEAD: &str = r##"import './view.kscript' as view

view Head(here: string, title: string, lang: string, name: string) {
    ```html
    <link rel="canonical" href="{here}"><link REL=alternate hreflang="{lang}" href="{here}/{lang}"><link rel="icon" href="/i/{name}.png">
    <link rel="stylesheet" href="/css/{name}.css?v={lang}"><script type="module" src="/js/{lang}/{name}.js"></script>
    <meta name="description" content="{title}"><meta property="og:title" content='{title}'><meta property="og:url" content="{here}"><meta property="og:image" content="{here}/a.png">
    <a href="{here}" hreflang="{lang}" lang="{lang}">x</a><p style="background:linear-gradient(90deg, {name}, red 35%)"></p>
    ```
}
fn head(here: string, title: string, lang: string, name: string): string => Head(here, title, lang, name) catch => "refused"
echo head("https://e.test", "\"><script>'&", "x\" onclick=\"y", "app")
for bad in ["javascript:alert(1)", "data:text/html,x", "//e.test"] { echo head(bad, "t", "en", "app") }
for bad in ["../up/evil", "//e.test/x", ""] { echo head("https://e.test", "t", "en", bad) }
"##;

#[test]
fn a_page_head_takes_values_on_both_backends() {
    let p = Project::new("head");
    p.put("main.test.kscript", HEAD);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    let output = vm["output"].as_str().unwrap().to_owned();
    let (page, refused) = output.split_at(output.find("\nrefused").unwrap());
    assert_eq!(refused, "\nrefused".repeat(6));
    for part in [
        r#"<link rel="canonical" href="https://e.test">"#,
        r#"hreflang="x&quot; onclick=&quot;y" href="https://e.test/x" onclick="y">"#,
        r#"src="/js/x&quot; onclick=&quot;y/app.js"></script>"#,
        r#"<meta name="description" content="&quot;&gt;&lt;script&gt;&#39;&amp;">"#,
        r#"content='&quot;&gt;&lt;script&gt;&#39;&amp;'"#,
        r#"<meta property="og:image" content="https://e.test/a.png">"#,
        "linear-gradient(90deg, app, red 35%)",
    ] {
        // The stand-in library's `escapePath` writes quotes as references too.
        let part = part.replace("/x\" onclick=\"y\"", "/x&quot; onclick=&quot;y\"");
        assert!(page.contains(&part), "{part}: {page}");
    }
    let exe = format!("head{}", std::env::consts::EXE_SUFFIX);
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

// What a browser does with these depends on a word beside the slot, so that
// word is literal, known and first.
#[test]
fn a_page_head_slot_needs_a_literal_harmless_meaning() {
    let p = Project::new("headless");
    for body in [
        "<meta content=\"{x}\">",
        "<meta content=\"{x}\" name=\"description\">",
        "<meta charset=\"{x}\">",
        "<meta http-equiv=\"refresh\" content=\"0;url={x}\">",
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{x}\">",
        "<meta name=\"description\" http-equiv=\"refresh\" content=\"{x}\">",
        "<meta name=\"description\" content=\"{x}\" http-equiv=\"refresh\">",
        "<meta name=\"description\" content=\"{x}\" HTTP-EQUIV>",
        "<meta name=\"{x}\" content=\"{x}\">",
        "<meta name={x} content=\"{x}\">",
        "<meta name=\"referrer\" content=\"{x}\">",
        "<meta name=\"viewport\" content=\"{x}\">",
        "<meta name=\"htmx-config\" content=\"{x}\">",
        "<meta name=\"description\" name=\"referrer\" content=\"{x}\">",
        "<meta name=\"&#114;eferrer\" content=\"{x}\">",
        "<meta name=\"og&colon;url\" content=\"{x}\">",
        "<meta name=\"description\" content={x}>",
        "<meta property=\"og\" content=\"{x}\">",
        "<meta property=\"og:url\" content=\"java{x}\">",
        "<meta name=\"description\" property=\"og:url\" content=\"java{x}\">",
        "<svg><meta name=\"description\" content=\"{x}\"></svg>",
        "<noscript><meta name=\"description\" content=\"{x}\"></noscript>",
        "<link href=\"{x}\">",
        "<link href=\"{x}\" rel=\"canonical\">",
        "<link rel href=\"{x}\">",
        "<link rel=\"\" href=\"{x}\">",
        "<link rel=\"{x}\" href=\"{x}\">",
        "<link rel=\"import\" href=\"{x}\">",
        "<link rel=\"preconnect\" href=\"{x}\">",
        "<link rel=\"canonical unknown\" href=\"{x}\">",
        "<link rel=\"canonical\" href=\"{x}\" rel=\"stylesheet\">",
        "<link rel=\"canonical\" href=\"https://{x}\">",
        "<link rel=\"canonical\" href=\"{x}:a\">",
        "<link rel=\"stylesheet\" href=\"{x}\">",
        "<link rel=\"STYLESHEET\" href=\"{x}\">",
        "<link rel=\"alternate stylesheet\" href=\"{x}\">",
        "<link rel=\"alternate\tstylesheet\" href=\"{x}\">",
        "<link rel=\"canonical\" rel=\"stylesheet\" href=\"{x}\">",
        "<link rel=\"modulepreload\" href=\"{x}\">",
        "<link rel=\"manifest\" href=\"{x}\">",
        "<link rel=\"stylesheet\" href=\"//{x}\">",
        "<link rel=\"stylesheet\" href=\"/&#47;{x}\">",
        "<link rel=\"stylesheet\" href=\"/\t/{x}\">",
        "<link rel=\"stylesheet\" href=\"https://e.test/{x}.css\">",
        "<link rel=\"stylesheet\" href={x}>",
        "<link rel=\"icon\" imagesrcset=\"{x}\">",
        "<script src=\"{x}\"></script>",
        "<script src=\"{x}/a.js\"></script>",
        "<script src=\"a/{x}.js\"></script>",
        "<script src=\"?{x}\"></script>",
        "<script src=\"//{x}\"></script>",
        "<script src=\"/\\/{x}\"></script>",
        "<script src=\"https://e.test/{x}.js\"></script>",
        "<script src={x}></script>",
        "<script src=\"/a/%{x}.js\"></script>",
        "<script src=\"/a/%2{x}.js\"></script>",
        "<script src=\"/a/{x}/&#{x};&#46;/b.js\"></script>",
        "<script src=\"/a/{x}\\b.js\"></script>",
        "<meta name=\"twitter:app:url:iphone\" content=\"{x}\">",
        "<meta property=\"music:song\" content=\"java{x}\">",
        "<script integrity=\"{x}\"></script>",
        "<svg><script src=\"/{x}.js\"></script></svg>",
        "<svg><script href=\"/{x}.js\"></script></svg>",
        "<iframe src=\"/{x}\"></iframe>",
        "<p content=\"{x}\">",
    ] {
        p.refused("x: string", body, "KS_VIEW", "");
    }
    for body in [
        "<link rel=\"canonical\" href=\"{x}\">",
        "<script src=\"/{x}.js\"></script>",
        "<meta name=\"description\" content=\"{x}\">",
        "<a hreflang=\"{x}\">y</a>",
    ] {
        p.refused("x: view.Html", body, "KS_TYPE", "x");
    }
}

// A library without `escapeAsset` never loads a script by a value.
#[test]
fn a_loaded_file_needs_the_library_to_check_its_name() {
    let p = Project::new("assets");
    let (before, after) = LIB.split_once("export fn escapeAsset").unwrap();
    let (_, after) = after.split_once("\n}\n").unwrap();
    p.put("view.kscript", &format!("{before}{after}"));
    let body = "<script src=\"/a/{x}.js\"></script>";
    p.refused("x: string", body, "KS_SIGNATURE", "x");
}

const LOCALS: &str = r##"import './view.kscript' as view

struct Post {
    title: string
    fn heading(): string => "{this.title} · Site"
}
view Page(post: Post, tone: string? = null, tags: list<string>) {
    let title: string = post->heading()
    let shout = fn(text: string): string => text->upper()
    let count = tags.length; let last = count - 1
    ```html
    <title>{title}</title><p title={tone}>{shout(title)} {count} {last}</p>
    ```
}
fn row(post: Post): view.Html {
    let title = post->heading()
    return ```html
    <li>{title}</li>
    ```
}
fn plain(post: Post): string {
    let title = post->heading()
    return ```html
    <li>{title}</li>
    ```
}
fn loose(post: Post) {
    let title = post->heading()
    return ```html
    <li>{title}</li>
    ```
}
let post = Post(title: "<b>")
echo Page(post, tags: ["a"])
echo row(post)
echo plain(post)
echo loose(post)
"##;

#[test]
fn let_lines_before_the_fence_are_locals_of_the_view() {
    let p = Project::new("locals");
    p.put("main.test.kscript", LOCALS);
    let output = p.both();
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    let [page, typed, plain, loose] = lines[..] else {
        panic!("{output}");
    };
    assert!(page.contains("<title>&lt;b&gt; · Site</title>"), "{page}");
    assert!(page.contains("&lt;B&gt; · SITE 1 0</p>"), "{page}");
    assert!(typed.contains("&lt;b&gt;"), "{typed}");
    // Without `view.Html` such a function still returns the fence's text.
    assert!(plain.contains("{title}") && loose == plain, "{output}");
    let checked = p.ok(&["check", "main.test.kscript"]);
    assert!(!checked.to_string().contains("KS_RETURN_TYPE"), "{checked}");
}

#[test]
fn only_let_lines_come_before_the_fence() {
    let p = Project::new("local-errors");
    let fence = "```html\n<p>{x}</p>\n```";
    for (body, code) in [
        ("var x = 1\nFENCE", "KS_SYNTAX"),
        ("echo n\nlet x = 1\nFENCE", "KS_SYNTAX"),
        ("let x = 1\necho n\nFENCE", "KS_SYNTAX"),
        ("FENCE\nlet x = 1", "KS_SYNTAX"),
        ("let x = 1", "KS_VIEW"),
        ("let x = n->upper()\nFENCE", "KS_METHOD"),
        ("let x: string = n\nFENCE", "KS_TYPE"),
        ("let x = missing\nFENCE", "KS_NAME"),
        ("let x = 1\nlet x = 2\nFENCE", "KS_DUPLICATE"),
        ("let n = 1\nlet x = 2\nFENCE", "KS_DUPLICATE"),
        // A script body never seems to fill a local.
        (
            "let x = 1\n```html\n<script>var a = {x};</script>\n```",
            "KS_VIEW",
        ),
    ] {
        let source = format!(
            "export view V(n: int) {{\n{}\n}}",
            body.replace("FENCE", fence)
        );
        assert_eq!(p.diagnostic(&source).0, code, "{body}");
    }
}

#[test]
fn the_header_of_a_view_is_checked() {
    let p = Project::new("header");
    let fence = "```html\n<p></p>\n```";
    for (head, body, code) in [
        ("V(1)", fence, "KS_VIEW"),
        ("V(a: string, a: string)", fence, "KS_DUPLICATE"),
        ("V(a: string)", "", "KS_VIEW"),
        ("small(a: string)", fence, "KS_VIEW"),
    ] {
        let source = format!("export view {head} {{\n{body}\n}}");
        assert_eq!(p.diagnostic(&source).0, code, "{source}");
    }
}

const DOCUMENT: &str = r##"import './view.kscript' as view

view Whole(title: string, tone: string?, link: string, content: view.Html) {
    let full = "{title} · Site"
    ```html
    <k:page view.Page(title: full, lang: tone ?? "en")>
      <!-- extra tags -->
      <head>
        <k:if (tone != null)><link rel="icon" href="{link}"></k:if>
        <k:let full = "inner" /><meta name="theme-color" content="{full}">
      </head>
      <body class={tone} data-link="{link}">
        <main>{content}</main><svg><title>Close</title></svg>
      </body>
    </k:page>
    ```
}
view Home(title: string, tone: string?, link: string) {
    ```html
    <k:layout Whole(title, tone, link) />
    <p>{title}</p>
    ```
}
view Small(p: view.Page) {
    ```html
    <k:page p>
      <k:let after = "changed" />
      <p>{after}</p>
    </k:page>
    ```
}
fn short(p: view.Page) => ```html
<k:page p><head><script src="/a.js"></script></head></k:page>
```
echo Home("</title><script>", "x\" onload=\"y", "/i.png")
echo "#"
echo Home("t", null, "/i.png")
echo "#"
echo Small(view.Page(title: "first"))
echo "#"
echo short(view.Page(title: "t"))
echo "#"
echo Home("t", "a", "javascript:x") catch => "refused"
"##;

#[test]
fn a_page_writes_the_document_on_both_backends() {
    let p = Project::new("page");
    p.put("view.kscript", &format!("{LIB}{PAGE}"));
    p.put("main.test.kscript", DOCUMENT);
    let output = p.both();
    let pages: Vec<String> = output
        .split("\n#\n")
        .map(|page| page.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    let [hostile, plain, small, short, refused] = &pages[..] else {
        panic!("{output}");
    };
    for page in [hostile, plain, small, short] {
        // One of each part, in order.
        let mut from = 0;
        for tag in [
            "<!DOCTYPE html><html lang=",
            "<head><title>",
            "</title>",
            "</head>",
            "<body",
            "</body>",
            "</html>",
        ] {
            from += page[from..]
                .find(tag)
                .unwrap_or_else(|| panic!("{tag}: {page}"));
        }
        for tag in ["<!DOCTYPE", "<html", "<head", "<body", "</body", "</html"] {
            assert_eq!(page.matches(tag).count(), 1, "{tag}: {page}");
        }
    }
    let (head, body) = hostile.split_once("</head>").unwrap();
    assert!(
        head.contains("&lt;/title&gt;&lt;script&gt; · Site</title>"),
        "{head}"
    );
    assert!(head.contains("lang=\"x&quot; onload=&quot;y\""), "{head}");
    assert!(
        head.contains("<link rel=\"icon\" href=\"/i.png\">"),
        "{head}"
    );
    assert!(head.contains("content=\"inner\""), "{head}");
    assert!(
        body.contains("<body class=\"x&quot; onload=&quot;y\" data-link=\"/i.png\">"),
        "{body}"
    );
    assert!(body.contains("<main><p>&lt;/title&gt;"), "{body}");
    assert!(!hostile.contains("<script>"), "{hostile}");
    let (head, body) = plain.split_once("</head>").unwrap();
    assert!(
        !head.contains("<link") && body.contains("<body data-link="),
        "{plain}"
    );
    assert!(small.contains("<title>first</title>"), "{small}");
    assert!(small.contains("<body> <p>changed</p>"), "{small}");
    assert!(
        short.contains("<script src=\"/a.js\"></script></head><body></body>"),
        "{short}"
    );
    assert_eq!(refused, "refused");
}

#[test]
fn a_page_is_the_whole_view_and_its_parts_come_once() {
    let p = Project::new("page-parts");
    p.put("view.kscript", &format!("{LIB}{PAGE}"));
    let refused =
        |body: &str| p.refused("x: string, p: view.Page, h: view.Html", body, "KS_VIEW", "");
    for body in [
        "<p></p><k:page p></k:page>",
        "{x}<k:page p></k:page>",
        "<k:let a = 1 /><k:page p></k:page>",
        "<k:if true><k:page p></k:page></k:if>",
        "<k:page p></k:page><p></p>",
        "<k:page p></k:page>{x}",
        "<k:page p></k:page><k:page p></k:page>",
        "<k:page p><k:page p></k:page></k:page>",
        "<k:page p><k:layout V(x, p) /></k:page>",
        "<k:layout V(x, p) /><k:page p></k:page>",
        "<k:page p>",
        "<k:page p />",
        "<k:page></k:page>",
        "<k:page p><k:else /></k:page>",
        "<k:page p><k:if true></k:page></k:if>",
        "<k:page p><svg></k:page></svg>",
        "<p title=\"<k:page p>\"></p>",
    ] {
        refused(body);
    }
    for inner in [
        // Written by the library.
        "<!DOCTYPE html>",
        "<!doctype html><p></p>",
        "<html></html>",
        "</html>",
        "<title>a</title>",
        "<TITLE>a</TITLE>",
        "<base href=\"/\">",
        "<noscript><base href=\"/\"></noscript>",
        "<k:raw><title>a</title></k:raw>",
        // The parts, in order, once and whole.
        "<p></p><head></head>",
        "{x}<head></head>",
        "x<head></head>",
        "<head></head><head></head>",
        "<head>",
        "</head>",
        "</body>",
        "<head></body>",
        "<head><body></body></head>",
        "<body></body><head></head>",
        "<head lang=\"{x}\"></head>",
        "<head></head><p></p><body></body>",
        "<head></head>{x}<body></body>",
        "<head></head><k:let a = 1 /><body></body>",
        "<body></body><body></body>",
        "<body><body></body></body>",
        "<body></body><p></p>",
        "<body></body>{x}",
        "<body>",
        "<body></body></body>",
        "<body></body x=\">\">",
        "<head></head x='>'>",
        "<body><svg></body></svg>",
        "<body><select></body></select>",
        "<k:if true><head></head></k:if>",
        "<k:if true><body></body></k:if>",
        "<k:if true><head></k:if></head>",
        "<head><k:if true></head></k:if>",
        "<body><k:if true></body></k:if>",
        "<k:raw><head></head></k:raw>",
        "<k:raw><body></k:raw></body>",
        "<body><k:raw></body></k:raw>",
        "<head><k:raw></head></k:raw>",
        // A browser would end the head there.
        "<head><p></p></head>",
        "<head><svg></svg></head>",
        "<head>x</head>",
        "<head><k:if true>x</k:if></head>",
        "<head><k:raw><p></p></k:raw></head>",
        "<head>{x}</head>",
        "<head>{h}</head>",
        "<head><k:if true>{h}</k:if></head>",
        "<head>\\{x}</head>",
        "<head><</head>",
        "<head></br></head>",
        "<head></p></head>",
        "<head><k:raw>x</k:raw></head>",
        "<head><k:raw>{x}</k:raw></head>",
        "<head><k:raw><meta name=\"a\">x</k:raw></head>",
        "<head><k:raw>x<meta name=\"a\"></k:raw></head>",
        "<head><k:raw>< </k:raw></head>",
        "<head><noscript>x<link rel=\"icon\" href=\"/\"></noscript></head>",
        "<head><template>x</template></head>",
        // Attributes keep their rules.
        "<body onload=\"{x}\"></body>",
        "<body style={x}></body>",
        "<body background=\"{x}\"></body>",
        "<body {x}></body>",
        "<head><script>{x}</script></head>",
        "<head><meta http-equiv=\"refresh\" content=\"{x}\"></head>",
    ] {
        refused(&format!("<k:page p>{inner}</k:page>"));
    }
    for tag in [
        "<meta charset=\"utf-8\">",
        "<meta http-equiv=\"Content-Type\" content=\"text/html\">",
        "<meta name=\"viewport\" content=\"width=1\">",
        "<meta NAME=Description content=\"a\">",
        "<meta property=\"og:title\" content=\"{x}\">",
        "<meta property=\"og:url\" content=\"/\">",
        "<meta property=\"og:image\" content=\"/\">",
        "<meta property=\"og:locale:alternate\" content=\"fr\">",
        "<meta name=\"twitter:card\" content=\"a\">",
        "<link rel=\"canonical\" href=\"/\">",
        "<link rel=\"next canonical\" href=\"/\">",
        "<link rel=\"c&#97;nonical\" href=\"/\">",
        "<meta name=\"&#100;escription\" content=\"a\">",
        "<meta property=\"og&colon;title\" content=\"a\">",
        "<meta http-equiv=content&#45;type content=\"a\">",
        "<link rel=\"alternate\" hreflang=\"fr\" href=\"/\">",
        "<k:raw><link rel=\"canonical\" href=\"/\"></k:raw>",
    ] {
        refused(&format!("<k:page p><head>{tag}</head></k:page>"));
        refused(&format!("<k:page p>{tag}</k:page>"));
    }
    let check = |body: &str| {
        p.put(
            "main.test.kscript",
            &format!("import './view.kscript' as view\nview V(x: string, p: view.Page, h: view.Html) {{\n```html\n{body}\n```\n}}\n"),
        );
        let (status, data) = p.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(0), "{body}: {data}");
    };
    for inner in [
        "",
        "{x}",
        "<!-- a --><head></head><!-- b --><body></body><!-- c -->",
        "<HEAD></HEAD ><BODY></BODY >",
        "<head> <k:raw> <meta name=\"a\" content=\"&amp;\"> </k:raw> <script>var a = 1 < 2;</script><script type=\"application/json\">{x}</script><k:if (x != \"\")><meta name=\"robots\" content=\"{x}\"></k:if></head>",
        "<head><meta property=\"og:image:width\" content=\"1\"><meta name=\"twitter:image\" content=\"{x}\"></head>",
        "<head><meta name=\"a\" content=\"description\"><link rel=\"alternate\" type=\"application/rss+xml\" href=\"/rss\"></head>",
        "<head><noscript><link rel=\"stylesheet\" href=\"/a.css\"></noscript><style>p{}</style></head>",
        "<header></header><a rel=\"canonical\" hreflang=\"fr\">x</a><svg><title>Close</title></svg>",
    ] {
        check(&format!("<k:page p>{inner}</k:page>"));
    }
    // Without `k:page` a view still writes any of it.
    check(
        "<!DOCTYPE html><html><head><base href=\"/\"><title>{x}</title></head><body>{h}</body></html>",
    );
}

#[test]
fn the_value_of_a_page_is_the_librarys_page() {
    let p = Project::new("page-value");
    p.put("view.kscript", &format!("{LIB}{PAGE}"));
    for (value, code) in [
        ("view.Page(title: x, langg: x)", "KS_LABEL"),
        ("view.Page(lang: x)", "KS_MISSING"),
        ("{title: x, lang: 1}", "KS_TYPE"),
        ("x", "KS_TYPE"),
        ("q", "KS_TYPE"),
        ("m", "KS_TYPE"),
        ("a", "KS_TYPE"),
        ("missing", "KS_NAME"),
        // Nothing in the page is known yet.
        ("late", "KS_NAME"),
    ] {
        let body = format!("<k:page {value}><k:let late = x /></k:page>");
        let source = format!(
            "export view V(x: string, q: view.Page?, m: map, a: any) {{\n```html\n{body}\n```\n}}"
        );
        let (found, at) = p.diagnostic(&source);
        assert_eq!(found, code, "{value}: {at}");
        assert!(value.contains(&at), "{value}: {at}");
    }
    // A library without `page`, or with another one.
    for page in [
        "",
        "export struct Page { title: string }\n",
        "export struct Page { title: string }\nexport fn page(self: Page): Html => \"\"\n",
        "export struct Page { title: string }\nexport fn page(self: Page, head: Html, body: Html): string => \"\"\n",
        "export struct Page { title: string }\nfn page(self: Page, head: Html, body: Html): Html => \"\"\n",
        "export struct Page { title: string }\nexport fn page<T>(self: T, head: Html, body: Html): Html => \"\"\n",
    ] {
        p.put("view.kscript", &format!("{LIB}{page}"));
        p.refused("x: string", "<k:page x></k:page>", "KS_SIGNATURE", "x");
    }
}

/// A library with `openUrl` and `tryCss` leaves a refused value out of the
/// page instead of failing it.
#[test]
fn a_refused_value_leaves_its_attribute_out() {
    let p = Project::new("refused");
    p.put(
        "view.kscript",
        &format!(
            "{LIB}\n{}",
            r##"
export fn openUrl(value: any, opening: string, attribute: string, next: string): string? {
    let text = escapeUrl(value, attribute, next) catch => null
    return text == null ? null : opening + text
}
export fn tryCss(value: any): string? => escapeCss(value) catch => null
"##
        ),
    );
    p.put(
        "main.kscript",
        r##"import './view.kscript' as view

view Card(url: string, color: string) {
    ```html
    <a HREF="{url}?q={color}">a</a><p style="color: {color}">b</p>
    ```
}

echo Card("javascript:alert(1)", "red;x:y")
echo Card("/ok", "red")
"##,
    );
    let out = p.ok(&["run", "main.kscript"]);
    assert_eq!(
        out["output"],
        "<a data-refused=\"?q=red;x%3Ay\">a</a><p style=\"color: !\">b</p>\n\
         <a HREF=\"/ok?q=red\">a</a><p style=\"color: red\">b</p>",
    );
}

const FORMS: &str = r#"import './view.kscript' as view

export view Frame(content: view.Html, side: view.Html? = null) {
    ```html
    <section>{content}</section><aside>{side}</aside>
    ```
}
export view Row(name: string, n: int) {
    ```html
    <li>{name}:{n}</li>
    ```
}
export view Table(names: list<string>, counts: map) {
    ```html
    <k:layout Frame() />
    <ul><k:for n in names><li>{n}</li></k:for></ul>
    <ul><k:for a in names><k:for b in names><i>{a}{b}</i></k:for></k:for></ul>
    <ul><k:for i in 0..4><k:if i == 1><b>one</b><k:else if i == 2 /><b>two</b><k:else />{i}</k:if></k:for></ul>
    <ul><k:for n in names><k:match n><k:case "a" />A<k:case "b" />B<k:else />?</k:match></k:for></ul>
    <ul><k:for k, v in counts>{Row(k, v)}</k:for></ul>
    <ul><k:for n in names><k:raw><br data-x="{no slot}"></k:raw>{n}</k:for></ul>
    <k:for n in names><k:let t = n + n />{t}</k:for>
    ```
}
"#;

/// A view builds its markup by appending, in every form it has.
#[test]
fn every_form_of_a_view_builds_the_same_markup() {
    let p = Project::new("forms");
    p.put("forms.kscript", FORMS);
    p.put(
        "main.test.kscript",
        "import './forms.kscript' as forms\necho forms.Table([\"a\", \"b\", \"<c>\"], {x: 1, y: 2})\necho forms.Table([], {})\n",
    );
    let expected = r##"<section><ul><li>a</li><li>b</li><li>&lt;c&gt;</li></ul>
<ul><i>aa</i><i>ab</i><i>a&lt;c&gt;</i><i>ba</i><i>bb</i><i>b&lt;c&gt;</i><i>&lt;c&gt;a</i><i>&lt;c&gt;b</i><i>&lt;c&gt;&lt;c&gt;</i></ul>
<ul>0<b>one</b><b>two</b>3</ul>
<ul>AB?</ul>
<ul><li>x:1</li><li>y:2</li></ul>
<ul><br data-x="{no slot}">a<br data-x="{no slot}">b<br data-x="{no slot}">&lt;c&gt;</ul>
aabb&lt;c&gt;&lt;c&gt;</section><aside></aside>
<section><ul></ul>
<ul></ul>
<ul>0<b>one</b><b>two</b>3</ul>
<ul></ul>
<ul></ul>
<ul></ul>
</section><aside></aside>"##;
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], expected);
    let app = p.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    p.ok(&[
        "build",
        "main.test.kscript",
        "--out",
        app.to_str().unwrap(),
        "--locked",
    ]);
    let native = Command::new(app).output().unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(
        String::from_utf8_lossy(&native.stdout),
        format!("{expected}\n")
    );
}
