//! A page calls only what a component declares as `action` (plan step 09).
//! `apply` returns the typed next state, so the application decides what to
//! store, and a typed view library's fence is compiled to escaped code.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const COMPONENT: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Comp { members: int }
export fn block(name: string): Comp => {members: 0}
export fn field(self: Comp, name: string, type: FieldType): Comp => self
export fn member(self: Comp, name: string): Comp => {members: self.members + 1}
"#;

// `control` owns the wire format. The compiler passes it the action's name.
const VIEW: &str = r#"
export sealed type Html with [string] {}
export fn escapeValue(value: any): string => "{value}"->replace("&", "&amp;")->replace("<", "&lt;")->replace("\"", "&quot;")
export fn escapeUrl(value: any, attribute: string, next: string): string => "{value}"
export fn escapePath(value: any): string => "{value}"
export fn control(action: string): string => 'name="_action" value="' + action + '"'
"#;

const HEAD: &str = r#"import './component.kscript' as component
import './view.kscript' as view
struct Issue { id: int, title: string, closed: bool }
type Title with [string] { min: 1, max: 12 }
component IssueCard {
    issue: Issue
    note: string
    action close() {
        return {issue: Issue(id: issue.id, title: issue.title, closed: true)}
    }
    action rename(title: Title) => {issue: Issue(id: issue.id, title: title, closed: issue.closed)}
    fn reopen() => {issue: Issue(id: issue.id, title: issue.title, closed: false)}
    ```html
    <article data-key="issue-{issue.id}">
        <h2>{issue.title}</h2>
        <k:if issue.closed><p role="status">Closed</p><k:else /><button on={close}>Close issue</button></k:if>
    </article>
    ```
}
let s: IssueCard = {issue: Issue(id: 7, title: "<b>Tea</b>", closed: false), note: "secret"}
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-actions-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("component.kscript", COMPONENT);
        p.put("view.kscript", VIEW);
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
    fn output(&self, source: &str) -> String {
        self.put("main.test.kscript", source);
        self.ok(&["run", "main.test.kscript"])["output"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    /// The code of the first diagnostic and the text it points at.
    fn refused(&self, source: &str) -> (String, String) {
        self.put("main.test.kscript", source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{source}\n{data}");
        let d = &data["diagnostics"][0];
        let at = |key: &str| d[key].as_u64().unwrap() as usize;
        (
            d["code"].as_str().unwrap().to_owned(),
            source[at("start")..at("end")].to_owned(),
        )
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const APP: &str = r#"let next = IssueCard.apply(s, IssueCard.Action.close, {})
echo "{s.issue.closed} {next.issue.closed} {next.note}"
echo IssueCard.apply(s, IssueCard.Action.rename, {title: "Milk"}).issue.title
echo IssueCard.reopen(next).issue.closed
let open: string = IssueCard.view(s)
echo open->contains('<article data-key="issue-7">')
echo open->contains("<h2>&lt;b>Tea&lt;/b></h2>")
echo open->contains('<button name="_action" value="close">Close issue</button>')
echo open->contains("secret")
let shut: string = IssueCard.dispatch(s, IssueCard.Action.close, {})
echo shut->contains("_action")
echo shut == IssueCard.view(next)
"#;

const EXPECTED: &str = "false true secret\nMilk\nfalse\ntrue\ntrue\ntrue\nfalse\nfalse\ntrue";

#[test]
fn an_action_returns_the_next_state_and_the_view_is_escaped_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", &format!("{HEAD}{APP}"));
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("actions{}", std::env::consts::EXE_SUFFIX);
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
fn a_posted_name_reaches_only_a_declared_action() {
    let p = Project::new("closed");
    // `reopen` is a helper: it exists and runs, but no posted name selects it.
    let post = r#"fn post(name: string, input: map): string {
    let action: IssueCard.Action = name catch Type => return "refused"
    let next = IssueCard.apply({issue: Issue(id: 7, title: "Tea", closed: false), note: ""}, action, input) catch Validation => return "invalid"
    return "ran"
}
for name in ["close", "reopen", "apply", "view", "dispatch", "Close", "close ", "@action:close", "Patch", ""] {
    echo post(name, {})
}
echo post("close", {closed: false})
echo post("close", {id: 9})
echo post("rename", {})
echo post("rename", {title: ""})
echo post("rename", {title: "Milk", id: 9})
echo post("rename", {title: "Milk"})
"#;
    let ran = p.output(&format!("{HEAD}{post}"));
    let (names, inputs) = ran.split_at(ran.match_indices('\n').nth(9).unwrap().0);
    assert_eq!(names, format!("ran{}", "\nrefused".repeat(9)));
    assert_eq!(inputs, "\ninvalid\ninvalid\ninvalid\ninvalid\ninvalid\nran");
    for tail in [
        "echo IssueCard.apply(s, IssueCard.Action.reopen, {})",
        "echo IssueCard.apply(s, \"reopen\", {})",
    ] {
        assert_eq!(p.refused(&format!("{HEAD}{tail}")).0, "KS_ENUM", "{tail}");
    }
}

#[test]
fn markup_names_only_a_declared_action_on_a_button() {
    let p = Project::new("markup");
    for (to, code, at) in [
        ("<button on={reopen}>", "KS_VIEW", "{reopen}"),
        ("<button on={nope}>", "KS_NAME", "{nope}"),
        ("<button on={issue}>", "KS_VIEW", "{issue}"),
        ("<button on={close.x}>", "KS_VIEW", "{close.x}"),
        ("<button on={close()}>", "KS_NAME", "{close()}"),
        ("<button on=\"{close}\">", "KS_VIEW", "{close}"),
        ("<button value=\"{close}\">", "KS_NAME", "close"),
        ("<a on={close}>", "KS_VIEW", "{close}"),
    ] {
        let source = HEAD.replace("<button on={close}>", to);
        assert_eq!(p.refused(&source), (code.into(), at.into()), "{to}");
    }
    // With no action at all there is nothing a page could call.
    let none = HEAD.replace("action ", "fn ");
    assert_eq!(p.refused(&none), ("KS_VIEW".into(), "{close}".into()));
    let closed = none.replace("<button on={close}>", "<button>");
    assert_eq!(
        p.refused(&format!("{closed}echo IssueCard.apply(s, \"close\", {{}})"))
            .0,
        "KS_IMPORT"
    );
    assert_eq!(
        p.output(&format!(
            "{closed}let html: string = IssueCard.view(s)\necho html->contains(\"<h2>\")"
        )),
        "true"
    );
    // A page has the layout, and a view declares no action.
    let layout = HEAD.replace(
        "    <article",
        "    <k:layout Site(title: \"x\") />\n    <article",
    );
    assert_eq!(p.refused(&layout).0, "KS_VIEW");
    assert_eq!(
        p.refused(
            "import './view.kscript' as view\nview Page(close: string) {\n    ```html\n<button on={close}>x</button>\n    ```\n}\n"
        )
        .0,
        "KS_VIEW"
    );
}

#[test]
fn an_action_is_refused_outside_a_component_and_its_word_stays_free() {
    let p = Project::new("elsewhere");
    p.put(
        "policy.kscript",
        "export interface P { n: int }\nexport fn block(name: string): P => {n: 0}\nexport fn member(self: P, name: string): P => self\n",
    );
    p.put(
        "rule.kscript",
        "export interface R { n: int }\nexport fn block(name: string): R => {n: 0}\nexport fn optionalKey(self: R): string => \"\"\n",
    );
    for (library, member) in [("policy", "close"), ("rule", "key")] {
        let source = format!(
            "import './{library}.kscript' as thing\nthing Book {{\n    action {member}() => \"x\"\n}}\n"
        );
        assert_eq!(
            p.refused(&source),
            ("KS_SIGNATURE".into(), member.into()),
            "{library}"
        );
    }
    let field = "import './component.kscript' as component\ncomponent Log {\n    action: string\n    fn set(action: string) => {action: action}\n}\nlet s: Log = {action: \"a\"}\necho Log.set(s, \"b\").action\n";
    assert_eq!(p.output(field), "b");
}

// `apply` fills the parameters from the client, so a policy that read one
// would check whatever the client sent. It also holds for a direct call.
#[test]
fn a_policy_guards_an_action_and_never_reads_its_input() {
    let p = Project::new("policy");
    let guarded = |policy: &str, action: &str| {
        format!("{policy}\n{}", HEAD.replace("action close()", action))
    };
    let (code, at) = p.refused(&guarded(
        "fn isAdmin(admin: bool): bool => admin",
        "action close(admin: bool)->can(isAdmin)",
    ));
    assert_eq!((code.as_str(), at.as_str()), ("KS_SIGNATURE", "isAdmin"));
    let source = guarded("fn never(): bool => false", "action close()->can(never)")
        + r#"let a = IssueCard.apply(s, IssueCard.Action.close, {}) catch Forbidden => s
let b = IssueCard.close(s) catch Forbidden => s
echo "{a.issue.closed} {b.issue.closed}"
"#;
    assert_eq!(p.output(&source), "false false");
}

#[test]
fn a_generated_name_is_reserved() {
    let p = Project::new("reserved");
    for word in ["apply", "view", "dispatch"] {
        let source = HEAD.replace("fn reopen()", &format!("fn {word}()"));
        assert_eq!(p.refused(&source).0, "KS_DUPLICATE", "{word}");
    }
}

const FORMS: &str = r#"import './view.kscript' as view
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Comp { members: int }
export interface Key { token: string }
export fn block(name: string): Comp => {members: 0}
export fn field(self: Comp, name: string, type: FieldType): Comp => self
export fn member(self: Comp, name: string): Comp => {members: self.members + 1}
view Hidden(token: string) {
    ```html
<input type="hidden" name="_token" value="{token}">
    ```
}
export fn fields(key: Key): view.Html => Hidden(key.token)
"#;

const CART: &str = r#"import './component.kscript' as component
import './view.kscript' as view
type Count with [int] { min: 1, max: 9 }
type Title with [string] { min: 1, max: 12 }
component Line {
    title: string
    count: int
    note: string?
    action order(title: Title, count: Count, extra: int?) => {title: title->toString(), count: count + (extra ?? 0)}
    action clear() => {count: 0}
    ```html
    <form on:submit={order} action="/lines"><input name="title" value="{title}"><button>Order</button></form>
    <form method="post">{component.fields({token: "own"})}<button on={clear}>Clear</button></form>
    ```
}
let s: Line = {title: "Tea", count: 2, note: null}
fn post(s: Line, input: map): string {
    let next: Line = Line.apply(s, Line.Action.order, input) catch Validation => return "refused " + err.errors->map(fn(e) => "{e.path}:{e.code}:{e.expected}")->join(" ")
    return "{next.title} {next.count}"
}
"#;

fn forms(name: &str) -> Project {
    let p = Project::new(name);
    p.put("component.kscript", FORMS);
    p
}

#[test]
fn a_submit_form_carries_the_same_fields_as_a_hand_written_one() {
    let p = forms("submit");
    let show = "let html: string = Line.view(s, {token: \"<t>\"})\necho html\nlet next: string = Line.dispatch(s, Line.Action.clear, {}, {token: \"n\"})\necho next->contains(\"value=\\\"n\\\"\")";
    assert_eq!(
        p.output(&format!("{CART}{show}")),
        "<form method=\"post\" action=\"/lines\"><input type=\"hidden\" name=\"_token\" value=\"&lt;t>\"><input type=\"hidden\" name=\"_action\" value=\"order\"><input name=\"title\" value=\"Tea\"><button>Order</button></form>\n    <form method=\"post\"><input type=\"hidden\" name=\"_token\" value=\"own\"><button name=\"_action\" value=\"clear\">Clear</button></form>\ntrue"
    );
    // Without the key there is nothing to print, so it does not compile.
    assert_eq!(
        p.refused(&format!("{CART}let html = Line.view(s)")).0,
        "KS_MISSING"
    );
}

#[test]
fn a_submit_form_is_checked_where_it_is_written() {
    let p = forms("submit-errors");
    let form = "<form on:submit={order} action=\"/lines\">";
    for (to, code, at) in [
        ("<form on:submit={nope}>", "KS_NAME", "{nope}"),
        ("<form on:submit={title}>", "KS_VIEW", "{title}"),
        (
            "<form on:submit={order} method=\"get\">",
            "KS_VIEW",
            "method",
        ),
        (
            "<form class=\"a\" on:submit={order}>",
            "KS_VIEW",
            "on:submit={order}",
        ),
        ("<FORM on:submit={order}>", "KS_VIEW", "on:submit={order}"),
        (
            "<form on:submit={order} on:submit={clear}>",
            "KS_VIEW",
            "on:submit={clear}",
        ),
        ("<p on:submit={order}>", "KS_VIEW", "on:submit={order}"),
        (
            "<form on:submit={order}><button on={clear}>x</button>",
            "KS_VIEW",
            "{clear}",
        ),
        (
            "<form on:submit={order}><form method=\"post\">",
            "KS_VIEW",
            "<form",
        ),
        (
            "<k:if (count > 1)><form on:submit={order}></k:if>",
            "KS_VIEW",
            "</k:if>",
        ),
        (
            "<p <form on:submit={order}>",
            "KS_VIEW",
            "on:submit={order}",
        ),
        (
            "<select><form on:submit={order}></select>",
            "KS_VIEW",
            "on:submit={order}",
        ),
        (
            "<form method=\"post\"><!-- </form> --><form on:submit={order}>",
            "KS_VIEW",
            "on:submit={order}",
        ),
        (
            "<form on:submit={order}><template></form></template>",
            "KS_VIEW",
            "<template>",
        ),
        (
            "<form on:submit={order}><button FormAction=\"//evil.example\">",
            "KS_VIEW",
            "FormAction",
        ),
        (
            "<form on:submit={order}><input type=\"submit\" formmethod=\"get\">",
            "KS_VIEW",
            "formmethod",
        ),
        // A hand-written form follows the same rule.
        (
            "<form method=\"post\"><!-- x=\" --><button formaction=\"//evil.example\">",
            "KS_VIEW",
            "formaction",
        ),
        (
            "<textarea><i x=\"</textarea><button form=\"f\" formmethod=\"get\">",
            "KS_VIEW",
            "formmethod",
        ),
        (
            "<k:raw><button x=<\" formaction=\"//evil.example\"></k:raw>",
            "KS_VIEW",
            "formaction",
        ),
        (
            "<noscript><button formaction=\"//evil.example\">x</button></noscript>",
            "KS_VIEW",
            "formaction",
        ),
        ("<base href=\"//evil.example\">", "KS_VIEW", "<base"),
        (
            "<k:raw><form method=\"post\"></k:raw><!-- </form> --><form on:submit={order}>",
            "KS_VIEW",
            "on:submit={order}",
        ),
        (
            "<form on:submit={order}><k:raw></form></k:raw>",
            "KS_VIEW",
            "<k:raw></form>",
        ),
    ] {
        let source = CART.replace(form, to);
        assert_eq!(p.refused(&source), (code.into(), at.into()), "{to}");
    }
    let open = CART.replace("<button>Order</button></form>", "").replace(
        "    <form method=\"post\">{component.fields({token: \"own\"})}<button on={clear}>Clear</button></form>\n",
        "",
    );
    assert_eq!(p.refused(&open), ("KS_VIEW".into(), "{order}".into()));
    // Fields that are not markup would print the token as text.
    let html = "export fn fields(key: Key): view.Html => Hidden(key.token)";
    for result in [
        "export fn fields(key: Key): string => key.token",
        "export fn fields(key: Key): view.Html? => null",
    ] {
        p.put("component.kscript", &FORMS.replace(html, result));
        let plain = CART.replace("{component.fields({token: \"own\"})}", "");
        assert_eq!(p.refused(&plain), ("KS_SIGNATURE".into(), "order".into()));
    }
    let untyped = "export fn fields(key: string): view.Html => Hidden(key)";
    p.put("component.kscript", &FORMS.replace(html, untyped));
    let plain = CART.replace("{component.fields({token: \"own\"})}", "");
    assert_eq!(p.refused(&plain), ("KS_VIEW".into(), "order".into()));
    // A library without the hook cannot protect the form.
    p.put("component.kscript", COMPONENT);
    let plain = CART.replace("{component.fields({token: \"own\"})}", "");
    assert_eq!(p.refused(&plain), ("KS_VIEW".into(), "order".into()));
}

const POSTS: &str = r#"for input in [
    {title: "Milk", count: "3"}, {title: "Milk", count: 3, extra: "-2"}, {title: "Milk", count: "3", extra: null},
    {title: "", count: "10"}, {title: "", count: "x", extra: "y"}, {count: "3"}, {},
    {title: "Milk", count: "3", owner: "x"}, {title: "Milk", count: "3", extra: 1.5}
] { echo post(s, input) }
for text in ["03", "+3", "-0", "3.0", "3e0", " 3", "3 ", "", "0x3", "３", "9223372036854775808", "99999999999999999999999999"] {
    echo post(s, {title: "Milk", count: text})
}
"#;

#[test]
fn a_refused_input_is_named_and_an_int_reads_canonical_text_on_both_backends() {
    let p = forms("inputs");
    // An absent optional input still has to be sent, as before.
    let mut expected = vec![
        "refused extra:KS_FIELD:int?".to_owned(),
        "Milk 1".into(),
        "Milk 3".into(),
        "refused count:KS_REFINEMENT:Count extra:KS_FIELD:int? title:KS_REFINEMENT:Title".into(),
        "refused count:KS_TYPE:Count extra:KS_TYPE:int? title:KS_REFINEMENT:Title".into(),
        "refused extra:KS_FIELD:int? title:KS_FIELD:Title".into(),
        "refused count:KS_FIELD:Count extra:KS_FIELD:int? title:KS_FIELD:Title".into(),
        "refused :KS_FIELD:".into(),
        "refused extra:KS_TYPE:int?".into(),
    ];
    expected.extend(vec![
        "refused count:KS_TYPE:Count extra:KS_FIELD:int?".into();
        12
    ]);
    let expected = expected.join("\n");
    p.put("main.test.kscript", &format!("{CART}{POSTS}"));
    p.ok(&["lock", "main.test.kscript"]);
    assert_eq!(
        p.ok(&["run", "main.test.kscript", "--locked"])["output"],
        expected.as_str()
    );
    let exe = format!("inputs{}", std::env::consts::EXE_SUFFIX);
    p.ok(&["build", "main.test.kscript", "--out", &exe, "--locked"]);
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert_eq!(
        output.stdout,
        format!("{expected}\n").as_bytes(),
        "{output:?}"
    );
}

// Reading a map's `length` with a dot gives its size.
#[test]
fn an_input_named_after_a_map_property_is_the_one_sent() {
    let p = forms("length");
    let source = r#"import './component.kscript' as component
type Pin with [int] { min: 1000 }
component Row {
    n: int
    action len(length: int) => {n: length}
    action pin(length: Pin) => {n: length + 0}
}
fn post(action: Row.Action, value: any): string {
    let next: Row = Row.apply({n: 0}, action, {length: value}) catch Validation => return err.errors[0].path + ":" + err.errors[0].code
    return "{next.n}"
}
echo post(Row.Action.len, "42") + " " + post(Row.Action.len, 42) + " " + post(Row.Action.len, "abc") + " " + post(Row.Action.pin, "5000") + " " + post(Row.Action.pin, "1")"#;
    assert_eq!(
        p.output(source),
        "42 42 length:KS_TYPE 5000 length:KS_REFINEMENT"
    );
}

// A component without actions can still print a token.
#[test]
fn no_component_moves_where_a_form_posts() {
    let p = forms("targets");
    let source = |head: &str, tag: &str| {
        format!(
            "{head}component Card {{\n    title: string\n    ```html\n    <p>{{title}}</p>{tag}\n    ```\n}}\n"
        )
    };
    let typed = "import './component.kscript' as component\nimport './view.kscript' as view\n";
    let kept = "import './component.kscript' as component\nimport './kept.kscript' as view\n";
    p.put(
        "kept.kscript",
        "export interface View { source: string }\nexport fn declare(source: string, refs: list, values: map): View => {source: source}\n",
    );
    for head in [typed, kept] {
        for (tag, at) in [
            (
                "<button formaction=\"//evil.example\">x</button>",
                "formaction",
            ),
            ("<input type=\"submit\" FORMMETHOD=\"get\">", "FORMMETHOD"),
            ("<base href=\"//evil.example\">", "<base"),
        ] {
            assert_eq!(
                p.refused(&source(head, tag)),
                ("KS_VIEW".into(), at.into()),
                "{head}{tag}"
            );
        }
    }
    p.output(&source(
        typed,
        "<button>formaction</button><!-- formmethod=\"get\" -->",
    ));
    // A plain view prints no token of its own, so it keeps them.
    p.output("import './view.kscript' as view\nview Page(title: string) {\n    ```html\n<form><button formmethod=\"get\">{title}</button></form>\n    ```\n}\n");
}
