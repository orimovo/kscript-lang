//! `export { a, b }`, functions that return a fence, and view blocks without
//! a fence.

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

// The view library contract, as in `view_html.rs`.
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

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("kscript-less-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let project = Self(root);
        project.put("view.kscript", LIB);
        project
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn run(&self, args: &[&str]) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
    }
    /// What `pages.kscript` prints when `main` calls into it.
    fn output(&self, pages: &str, main: &str) -> String {
        self.put("pages.kscript", pages);
        self.put(
            "main.kscript",
            &format!("import './pages.kscript' as pages\n{main}\n"),
        );
        let data = self.run(&["run", "main.kscript"]);
        data["result"]["output"]
            .as_str()
            .unwrap_or_else(|| panic!("{pages}: {data}"))
            .to_owned()
    }
    /// The code of the first diagnostic of `pages` and the source it spans.
    fn refused(&self, pages: &str) -> (String, String) {
        self.put("pages.kscript", pages);
        self.put("main.test.kscript", "import './pages.kscript' as pages\n");
        let data = self.run(&["check", "main.test.kscript"]);
        let found = &data["diagnostics"][0];
        let at = |key: &str| found[key].as_u64().unwrap_or(0) as usize;
        (
            found["code"]
                .as_str()
                .unwrap_or_else(|| panic!("{pages}: {data}"))
                .to_owned(),
            pages
                .get(at("start")..at("end"))
                .unwrap_or_default()
                .to_owned(),
        )
    }
    #[cfg(feature = "lsp")]
    fn warnings(&self, source: &str) -> Vec<(String, String)> {
        self.put("pages.kscript", source);
        let data = self.run(&["check", "pages.kscript"]);
        data["result"]["diagnostics"]
            .as_array()
            .unwrap_or_else(|| panic!("{source}: {data}"))
            .iter()
            .filter(|w| w["code"] == "KS_RETURN_TYPE")
            .map(|w| {
                let at = |key: &str| w[key].as_u64().unwrap_or(0) as usize;
                (
                    w["severity"].as_str().unwrap().to_owned(),
                    source[at("start")..at("end")].to_owned(),
                )
            })
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const USE: &str = "import './view.kscript' as view\n";

#[test]
fn a_list_exports_each_kind_of_declaration() {
    let p = Project::new("list");
    let pages = format!(
        "{USE}export {{\n    double, Name, Point, Colour, Box, Card,\n    Site,\n    answer,\n}}\n\
         fn double(n: int): int => n * 2\n\
         type Name with [string] {{}}\n\
         interface Point {{ x: int }}\n\
         enum Colour {{ red, green }}\n\
         interface Box {{\n    size: int = 1\n}}\n\
         view Card(n: int) {{\n    <p>{{n}}</p>\n}}\n\
         view Site {{\n```html\n<hr>\n```\n}}\n\
         const answer = 42\n"
    );
    let main = "let n: pages.Name = 'a'\nlet at: pages.Point = {x: 1}\n\
                let box = pages.Box()\nlet colour = pages.Colour.green\n\
                echo \"{pages.double(2)} {n} {at.x} {box.size} {colour} {pages.answer}\"\n\
                echo pages.Card(3)\necho pages.Site()";
    assert_eq!(p.output(&pages, main), "4 a 1 1 green 42\n<p>3</p>\n<hr>");
    // The other spellings keep working beside a list, which may come last.
    let both = "export fn a(): int => 1\nfn b(): int => 2\nexport { b }\n";
    assert_eq!(p.output(both, "echo pages.a() + pages.b()"), "3");
}

#[test]
fn the_export_example_runs() {
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["run", "examples/exports/main.kscript"])
        .output()
        .unwrap();
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        data["result"]["output"], "12\n.shape { display: grid; }",
        "{data}"
    );
}

#[test]
fn an_unlisted_declaration_stays_private() {
    let p = Project::new("private");
    p.put(
        "pages.kscript",
        "export { a }\nfn a(): int => 1\nfn b(): int => 2\n",
    );
    p.put(
        "main.test.kscript",
        "import './pages.kscript' as pages\necho pages.b()\n",
    );
    let data = p.run(&["check", "main.test.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_PRIVATE", "{data}");
}

#[test]
fn a_list_refuses_unknown_and_repeated_names() {
    let p = Project::new("bad-list");
    for (source, code, spanned) in [
        ("export { nope }\n", "KS_NAME", "nope"),
        ("fn a(): int => 1\nexport { a, a }\n", "KS_DUPLICATE", "a"),
        (
            "fn a(): int => 1\nexport { a }\nexport { a }\n",
            "KS_DUPLICATE",
            "a",
        ),
        (
            "export fn a(): int => 1\nexport { a }\n",
            "KS_DUPLICATE",
            "a",
        ),
        ("export const a = 1\nexport { a }\n", "KS_DUPLICATE", "a"),
        ("let a = 1\nexport { a }\n", "KS_SYNTAX", "a"),
        ("export { }\n", "KS_SYNTAX", "}"),
        ("fn f() {\n    export { a }\n}\n", "KS_SYNTAX", "export"),
    ] {
        assert_eq!(p.refused(source), (code.into(), spanned.into()), "{source}");
    }
}

#[test]
fn a_function_returning_an_html_fence_is_a_view() {
    let p = Project::new("fn-view");
    let body =
        "<a title=\"{title}\" href=\"/b/{title}\">{title}</a><k:if (n > 1)><b>{n}</b></k:if>";
    let pages = format!(
        "{USE}export {{ page, block, kept }}\n\
         fn page(title: string, n: int) => ```html\n{body}\n```\n\
         view Card(title: string, n: int) {{\n```html\n{body}\n```\n}}\n\
         fn block(title: string, n: int): view.Html {{\n    return ```html\n{body}\n```\n}}\n\
         fn kept(): string => ```html\n<p>{{{{name}}}}</p>\n```\n\
         export fn card(title: string, n: int): view.Html => Card(title, n)\n"
    );
    let output = p.output(
        &pages,
        "echo pages.page('<\"a', 2)\necho pages.card('<\"a', 2)\necho pages.block('<\"a', 2)\necho pages.kept()",
    );
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines[0], lines[1], "{output}");
    assert_eq!(lines[0], lines[2], "{output}");
    assert!(lines[0].contains("&lt;&quot;a"), "{output}");
    assert_eq!(lines[3], "<p>{{name}}</p>");
    // The result is `view.Html`, which other text cannot become.
    let wrong = format!(
        "{USE}fn page() => ```html\n<p></p>\n```\nfn f() {{\n    let s: int = page()\n}}\n"
    );
    assert_eq!(p.refused(&wrong).0, "KS_TYPE");
    // The same checks as a view, at the same spans.
    let unknown = format!("{USE}fn page() => ```html\n<p>{{nope}}</p>\n```\n");
    assert_eq!(p.refused(&unknown), ("KS_NAME".into(), "nope".into()));
}

// A function inside another one, and a function value, follow the same rule.
#[test]
fn a_nested_function_returning_an_html_fence_is_a_view() {
    let p = Project::new("nested-fn");
    let fence = |body: &str| format!("```html\n{body}\n```\n");
    for nested in [
        format!(
            "fn card(n: int) => {}",
            fence("<b title=\"{title}\">{n}{up}</b>")
        ),
        format!(
            "let card = fn(n: int) => {}",
            fence("<b title=\"{title}\">{n}{up}</b>")
        ),
        format!(
            "fn card(n: int): view.Html {{\nlet t = title\nreturn {}}}\n",
            fence("<b title=\"{t}\">{n}{up}</b>")
        ),
        format!(
            "fn outer(up: string): fn(int): view.Html {{\nlet card = fn(n: int) => {}return card }}\nlet card = outer(title->upper())\n",
            fence("<b title=\"{title}\">{n}{up}</b>")
        ),
    ] {
        let pages = format!(
            "{USE}export fn page(title: string): view.Html {{\nlet up = title->upper()\n{nested}return card(2)\n}}\n"
        );
        assert_eq!(
            p.output(&pages, "echo pages.page('<\"a')"),
            "<b title=\"&lt;&quot;a\">2&lt;&quot;A</b>",
            "{nested}"
        );
    }
    // A callback written in place, inside a branch, and one passed on.
    let row = fence("<k:if row != \"\"><li>{row}{mark}</li></k:if>");
    let pages = format!(
        "{USE}view Page(content: view.Html) {{ <main>{{content}}</main> }}\n\
         fn use(f: fn(string): view.Html): string => Page(f('>'))\n\
         export fn list(rows: list<string>): string {{\nvar out = ''\n\
         for mark in ['&'] {{\n\
         for item in rows->map(fn(row) => {row}) {{\nout += item\n}}\n\
         out += use(fn(row) => {row})\n}}\nreturn out\n}}\n"
    );
    assert_eq!(
        p.output(&pages, "echo pages.list(['<', ''])"),
        "<li>&lt;&amp;</li><main><li>&gt;&amp;</li></main>"
    );
    // A value inside the page that uses it, and one in a script.
    let pages = format!(
        "{USE}export fn page(title: string): view.Html {{\n\
         let item = fn(x: string) => {}return {}}}\n",
        fence("<i>{x}{title}</i>"),
        fence("<p>{item(title)}{title}</p>")
    );
    let main = format!(
        "import './view.kscript' as view\necho pages.page('<')\nlet at = '\"'\n\
         let link = fn(to: string) => {}echo link('/a')",
        fence("<a title=\"{at}\" href=\"{to}\"></a>")
    );
    assert_eq!(
        p.output(&pages, &main),
        "<p><i>&lt;&lt;</i>&lt;</p>\n<a title=\"&quot;\" href=\"/a\"></a>"
    );
    // The same checks, at the same spans.
    let unknown = format!(
        "{USE}fn f(): string {{\nlet g = fn() => {}return g()\n}}\n",
        fence("<p>{nope}</p>")
    );
    assert_eq!(p.refused(&unknown), ("KS_NAME".into(), "nope".into()));
    let unsafe_slot = format!(
        "{USE}fn f() {{\nfn g(x: string) => {}}}\n",
        fence("<p onclick=\"{x}\"></p>")
    );
    assert_eq!(p.refused(&unsafe_slot).0, "KS_VIEW");
    // Text that asks to be text stays so, as at the top level.
    let kept = format!(
        "{USE}export fn f(): string {{\nfn g(): string => {}return g()\n}}\n",
        fence("<p>{{x}}</p>")
    );
    assert_eq!(p.output(&kept, "echo pages.f()"), "<p>{{x}}</p>");
    let plain =
        "export fn f(): string {\nfn g(x: int) => ```html\n<p>{x}</p>\n```\nreturn g(1)\n}\n";
    assert_eq!(p.output(plain, "echo pages.f()"), "<p>{x}</p>");
}

#[test]
fn css_and_javascript_fences_are_strings() {
    let p = Project::new("css");
    let pages = "export { css, js, page }\nfn css() => ```css\na { b: c }\n```\n\
                 fn js() => ```javascript\nf({})\n```\nfn page() => ```html\n<p>{x}</p>\n```\n";
    let output = p.output(
        pages,
        "let a: string = pages.css()\nlet b: string = pages.js()\nlet c: string = pages.page()\necho a + b + c",
    );
    assert_eq!(output, "a { b: c }f({})<p>{x}</p>");
}

#[cfg(feature = "lsp")]
#[test]
fn a_written_result_type_on_a_fence_function_warns() {
    let p = Project::new("warn");
    for (source, header) in [
        (
            "fn a(): string => ```css\nx\n```\n",
            "fn a(): string => ```css\n",
        ),
        (
            "fn a(): string {\n    return ```javascript\nx\n```\n}\n",
            "fn a(): string {\n    return ```javascript\n",
        ),
        (
            "fn a(): string => ```html\nx\n```\n",
            "fn a(): string => ```html\n",
        ),
        (
            "import './view.kscript' as view\nfn a(): view.Html => ```html\nx\n```\n",
            "fn a(): view.Html => ```html\n",
        ),
    ] {
        assert_eq!(p.warnings(source), vec![("warning".into(), header.into())]);
    }
    for quiet in [
        "fn a() => ```css\nx\n```\n",
        "fn a(): string {\n    let b = 1\n    return ```css\nx\n```\n}\n",
        "fn a(): string => 'x'\n",
    ] {
        assert!(p.warnings(quiet).is_empty(), "{quiet}");
    }
}

#[test]
fn markup_in_a_view_block_reads_as_the_fence_does() {
    let p = Project::new("unfenced");
    for body in [
        "    <p title=\"it's {n}\">{n} &#125; // \"not a string\n    </p>",
        "    <!-- don't } { -->\n    <k:if n != \"}\"><b>{n}</b><k:else />no</k:if>",
        "    <k:for i in 0..2>\n        <i>{i}</i>\n    </k:for>\n    <k:raw>{a} } </k:raw>",
        "    <input value={n} disabled={n == \"\"}>\n    <a href=\"/x/{n}\">\\{literal</a>",
        "    <style>p > a</style>\n    <script>go(1)</script>\n    <pre>a\n\n    b</pre>",
        "    {n}",
        "<p>é 🎉 {n}</p>",
    ] {
        let unfenced = format!("{USE}export view V(n: string) {{\n{body}\n}}\n");
        let fenced = format!("{USE}export view V(n: string) {{\n```html\n{body}\n```\n}}\n");
        let main = "echo pages.V('<x>')";
        assert_eq!(p.output(&unfenced, main), p.output(&fenced, main), "{body}");
        let crlf = unfenced.replace('\n', "\r\n");
        p.output(&crlf, main);
    }
    let one = format!("{USE}export view V {{ <p>a</p> }}\n");
    assert_eq!(p.output(&one, "echo pages.V()"), "<p>a</p>");
}

#[test]
fn an_ambiguous_brace_in_a_view_block_is_refused() {
    let p = Project::new("braces");
    for (body, code, spanned) in [
        ("<p>a } b</p>", "KS_VIEW", "}"),
        ("<pre>\n}\n</pre>", "KS_VIEW", "}"),
        ("<p>a { b</p>", "KS_VIEW", "{"),
        ("<p>a {{n}} b</p>", "KS_VIEW", "{"),
        ("<p title=\"a}\">x</p>", "KS_VIEW", "}"),
        ("<p { n }>x</p>", "KS_VIEW", "{"),
        ("<style>\n    a { b: c }\n</style>", "KS_VIEW", "{"),
        ("<SCRIPT>f(\"}\")</script>", "KS_VIEW", "}"),
        ("<p>x</p> }", "KS_VIEW", "}"),
        ("<p>{nope}</p>", "KS_NAME", "nope"),
        ("<p>{n</p>", "KS_SYNTAX", "<"),
        ("<!-- open", "KS_VIEW", "<"),
        ("<p title=\"x", "KS_VIEW", "}"),
    ] {
        let source = format!("{USE}export view V(n: string) {{\n{body}\n}}\n");
        assert_eq!(p.refused(&source), (code.into(), spanned.into()), "{body}");
    }
    let open = format!("{USE}export view V {{\n<p>a</p>\n");
    assert_eq!(p.refused(&open).0, "KS_SYNTAX");
}

#[test]
fn hostile_view_markup_stays_bounded() {
    let p = Project::new("hostile");
    // Each slot or `k:` header opens another view block.
    for opener in ["{x view b {\n", "<k:if view b {\n"] {
        let source = format!("view a {{\n{}", opener.repeat(2000));
        assert_eq!(p.refused(&source).0, "KS_SYNTAX", "{opener}");
    }
    // Many comments, none ending in `--!>`, under the source limit.
    let comments = format!("{USE}export view V {{\n{}\n}}\n", "<!---->".repeat(100_000));
    assert_eq!(p.output(&comments, "echo pages.V()->type()"), "string");
    // Only an ASCII name or `_` opens a slot, as in a fence.
    let accent = format!("{USE}export view V {{\n<p>{{é}}</p>\n}}\n");
    assert_eq!(p.refused(&accent).0, "KS_VIEW");
}

#[cfg(feature = "fmt")]
#[test]
fn formatting_keeps_markup_and_lists() {
    let p = Project::new("fmt");
    let source = format!(
        "{USE}export {{ V,\n    W }}\nview V(n: int) {{\n    <p>\n        {{n}}\n    </p>\n}}\nview W {{ <b>x</b> }}\n"
    );
    p.put("pages.kscript", &source);
    let once = p.run(&["fmt", "pages.kscript", "--env", "dev"])["result"]["formatted"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        once.contains("\n    <p>\n        {n}\n    </p>\n}"),
        "{once}"
    );
    let main = "echo pages.V(1)\necho pages.W()";
    let before = p.output(&source, main);
    assert_eq!(p.output(&once, main), before);
    p.put("pages.kscript", &once);
    let twice = p.run(&["fmt", "pages.kscript", "--env", "dev"]);
    assert_eq!(twice["result"]["formatted"], once);
}
