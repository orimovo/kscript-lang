//! A block is an ordinary direct import and a named call on both backends.
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

const IMPORT: &str = "import './badge.kscript' as tag\n";
const BADGE: &str = "
export type Count with [int] { min: 1 }
export interface Badge { title: string, visible: bool }
export fn block(title: string, times: Count = 1, show: bool = true, (left: string | right: string)?): Badge {
    return {title: (left ?? '') + title->repeat(times) + (right ?? ''), visible: show}
}
export fn render(self: Badge): string => self.visible ? self.title : '-'";

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-block-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("badge.kscript", BADGE);
        p
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn main(&self, source: &str) {
        self.put("main.test.kscript", &format!("{IMPORT}{source}"));
    }
    fn invoke(&self, action: &str, args: &[&str], error: &str) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.test.kscript"])
            .args(args)
            .output()
            .unwrap();
        let mut data: Value = serde_json::from_slice(&output.stdout).unwrap();
        if !error.is_empty() {
            assert_eq!(
                output.status.code(),
                Some(crate::support::stopped(action)),
                "{data}"
            );
            assert_eq!(data["diagnostics"][0]["code"], error, "{data}");
            return data["diagnostics"][0].take();
        }
        assert!(output.status.success(), "{data}");
        data["result"].take()
    }
    fn standalone(&self, name: &str) -> std::process::Output {
        self.built(
            name,
            if cfg!(feature = "fast-build") {
                "--fast"
            } else {
                "--native"
            },
        )
    }
    fn built(&self, name: &str, mode: &str) -> std::process::Output {
        let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        self.invoke("build", &["--out", &exe, mode, "--locked"], "");
        Command::new(self.0.join(exe))
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
    fn parity(&self, source: &str, expected: &str) {
        self.put("main.test.kscript", source);
        self.invoke("lock", &[], "");
        assert_eq!(self.invoke("run", &["--locked"], "")["output"], expected);
        let output = self.standalone("contract");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
    }

    fn reject(&self, source: &str, code: &str, offending: &str) {
        self.put("main.test.kscript", source);
        let diagnostic = self.invoke("check", &[], code);
        assert!(
            diagnostic["file"]
                .as_str()
                .unwrap()
                .ends_with("main.test.kscript"),
            "{diagnostic}"
        );
        let start = source.rfind(offending).unwrap();
        assert_eq!(diagnostic["start"], start, "{diagnostic}: {source}");
        assert_eq!(
            diagnostic["end"],
            start + offending.len(),
            "{diagnostic}: {source}"
        );
    }
    fn complete(&self, source: &str) -> Value {
        let (before, after) = source.split_once('▏').unwrap();
        self.main(&format!("{before}{after}"));
        self.invoke(
            "complete",
            &[&(IMPORT.len() + before.len()).to_string()],
            "",
        )
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn typed_blocks_keep_call_order_defaults_receiver_and_dynamic_checks() {
    let p = Project::new();
    p.main(
        "
fn mark(text: string): string { echo text; return text }
let show = false
let first: tag.Badge = tag {
    right: mark('!'), // source order differs from parameter order
    title: mark('hi'), times: 2,
}
echo first->render()
echo tag { title: first.title, show: show }->render()
echo tag { title: tag { title: 'inside' }.title, left: '<' }.title
assert(tag { title: 'ok' } == tag.block(title: 'ok'))
if tag { title: 'ok' }.visible { echo 'visible' }
let environment = false
if environment {} else { echo 'else' }
while environment {}
let names = ['end']
for name in names { echo name }
",
    );
    p.invoke("lock", &[], "");
    let expected = "!\nhi\nhihi!\n-\n<inside\nvisible\nelse\nend";
    assert_eq!(p.invoke("run", &["--locked"], "")["output"], expected);
    let output = p.standalone("ok");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());

    p.main("fn invalid(): int => 0\necho tag { title: 'x', times: invalid() }");
    p.invoke("check", &["--locked"], "");
    p.invoke("run", &["--locked"], "KS_REFINEMENT");
    let output = p.standalone("bad");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("KS_REFINEMENT"));
}

#[test]
fn block_errors_point_at_the_original_source_and_require_a_public_direct_import() {
    let p = Project::new();
    for (expr, code, offending) in [
        ("tag { times: 2 }", "KS_MISSING", "tag { times: 2 }"),
        ("tag { title: 'é', show: 1 }", "KS_TYPE", "1"),
        ("tag { title: 'é', times: 0 }", "KS_REFINEMENT", "0"),
        (
            "tag { title: 'é', title: 'x' }",
            "KS_DUPLICATE",
            "title: 'x'",
        ),
        ("tag { title: 'é', xyz: 2 }", "KS_LABEL", "xyz: 2"),
        (
            "tag { title: 'é', left: 'a', right: 'b' }",
            "KS_GROUP_CONFLICT",
            "right: 'b'",
        ),
        ("tag { title: 'é', show }", "KS_SYNTAX", "show"),
        ("tag { title: 'é', 'bad' }", "KS_SYNTAX", "'bad'"),
        ("missing { title: 'x' }", "KS_IMPORT", "missing"),
    ] {
        p.reject(&format!("{IMPORT}echo {expr}"), code, offending);
    }
    p.main("echo tag { title: 'x' }");
    p.put("badge.kscript", "fn block(title: string): string => title");
    p.invoke("check", &[], "KS_PRIVATE");
    p.put(
        "badge.kscript",
        "export fn other(title: string): string => title",
    );
    p.invoke("check", &[], "KS_CALL");
}

#[test]
fn block_completion_uses_checked_signatures_and_named_values_only() {
    let p = Project::new();
    p.main("echo tag { title: 'x' }");
    p.invoke("lock", &[], "");
    let before = "echo tag { title: 'é', ti";
    let answer = p.complete(&format!("{before}▏po: 3 }}"));
    assert_eq!(answer["items"], json!(["times"]));
    assert_eq!(answer["start"], IMPORT.len() + before.len() - 2);
    assert_eq!(answer["end"], IMPORT.len() + before.len() + 2);
    for (source, expected) in [
        ("echo tag { ti▏", json!(["title: ", "times: "])),
        ("echo tag { title: 'hi', sh▏", json!(["show: "])),
        (
            "echo tag { title: 'hi', left: 'x', ▏",
            json!(["times: ", "show: "]),
        ),
        (
            "echo tag { title: tag { title: 'x' }.title, t▏",
            json!(["times: "]),
        ),
        (
            "let result = tag { title: 'hi' }\necho result.vi▏",
            json!(["visible"]),
        ),
        (
            "let result = tag { title: 'hi' }\necho result->ren▏",
            json!(["render()"]),
        ),
        ("echo tag { title: 'x', not sh▏", json!([])),
        ("echo tag { title: 'ti▏", json!([])),
        ("echo tag { //ti▏", json!([])),
        ("echo tag { title: { ti▏", json!([])),
        ("echo missing { ti▏", json!([])),
        ("echo tag { title: ti▏", json!([])),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
    // The application's own module is not pinned by the lock.
    p.put("badge.kscript", &format!("{BADGE}\n// changed"));
    assert_eq!(
        p.complete("echo tag { ti▏")["items"],
        json!(["title: ", "times: "])
    );
}

#[cfg(feature = "host")]
#[test]
fn a_block_cannot_lend_a_dependencies_host_grant() {
    let p = Project::new();
    for name in ["reader", "wrapper"] {
        fs::create_dir(p.0.join(name)).unwrap();
        let deps = if name == "wrapper" {
            json!({"acme/reader":{"shared":true}})
        } else {
            json!({})
        };
        p.put(
            &format!("{name}/kscript.json"),
            &json!({
                "schemaVersion":1,"kind":"library","name":format!("acme/{name}"),"version":"1.0.0",
                "exports":{".":"index.kscript"},"dependencies":deps
            })
            .to_string(),
        );
    }
    p.put(
        "kscript.json",
        &json!({"schemaVersion":1,"dependencies":{
            "acme/reader":{"path":"reader","host":["read"]},
            "acme/wrapper":{"path":"wrapper"}
        }})
        .to_string(),
    );
    p.put(
        "reader/index.kscript",
        "export fn block(file: string): string => hostRead(file)",
    );
    p.put(
        "wrapper/index.kscript",
        "import 'acme/reader' as read\nexport fn get(): string => read { file: 'sample' }",
    );
    p.put(
        "main.test.kscript",
        "import 'acme/wrapper' as wrapper\necho wrapper.get()",
    );
    p.invoke("lock", &[], "KS_GRANT");

    // Even a reference in an unselected branch needs the caller's authority.
    p.put("wrapper/routes.kscript", ROUTES);
    p.put(
        "wrapper/index.kscript",
        r#"import 'acme/reader' as read
import './routes.kscript' as routes
export fn get(): string {
    return routes("root") {
        group("/other", "+guard") {
            get("/home", read.block)->use("+local")
        }
    }
}"#,
    );
    p.invoke("lock", &[], "KS_GRANT");
    // Registering a deferred method checks its author's grants, even if never called.
    p.put("wrapper/policy.kscript", POLICY);
    p.put(
        "wrapper/index.kscript",
        r#"import 'acme/reader' as read
import './policy.kscript' as policy
export fn get(): string {
    policy SignedIn {
        fn allowed(verified: bool): bool => read.block('sample') == 'yes'
    }
    return SignedIn.name
}"#,
    );
    p.invoke("lock", &[], "KS_GRANT");
    // Calling an application callback cannot give this library read access either.
    p.put("wrapper/index.kscript", POLICY);
    p.put(
        "main.test.kscript",
        r#"import 'acme/reader' as read
import 'acme/wrapper' as policy
fn decision(): bool => read.block('sample') == 'yes'
policy SignedIn { fn allowed(verified: bool): bool => decision() }
echo SignedIn->check(true)"#,
    );
    p.invoke("lock", &[], "KS_GRANT");
    p.put(
        "main.test.kscript",
        "import 'acme/reader' as read\necho read { file: 'sample' }",
    );
    p.invoke("lock", &[], "");
    p.invoke("run", &["--locked"], "KS_GRANT");
    assert!(!p.standalone("denied").status.success());
}

const MENU: &str = r#"
export interface Menu { active: string, allowed: bool, found: bool }
export fn block(active: string = "home", with: bool = true): Menu {
    return {active: active, allowed: with, found: false}
}
export fn page(self: Menu, path: string): Menu {
    return {active: self.active, allowed: self.allowed, found: self.active === path}
}
export fn matches(self: Menu): bool => self.allowed and self.found
export fn handle(self: Menu, value: string): string => "selected " + value
export fn finish(self: Menu): string => self.allowed ? "absent" : "denied"
fn hidden(self: Menu): Menu => self
export fn other(value: Menu): Menu => value
export fn wrong(self: Menu): bool => true
"#;

#[test]
fn imported_scope_evaluates_only_selected_body_and_returns_locally() {
    let p = Project::new();
    p.put("badge.kscript", MENU);
    p.main(
        r#"
fn fail(): string { assert(false); return "never" }
fn test(ok: bool): string {
    var calls = 0
    let result = tag(with: ok) {
        page(path: "absent") { return fail() }
        page("home") {
            let title = "Home"
            calls += 1
            if ok { return title }
            return fail()
        }
        page("home") { return fail() }
    }
    assert(calls == (ok ? 1 : 0))
    return result + "!"
}
echo test(true)
echo test(false)
echo tag { page("away") { return fail() } }
echo tag {
    page("home") {
        return tag { page("home") { return "nested" } }
    }
    page(fail()) { return fail() }
}
if test(true) == "selected Home!" { echo "ok" }
"#,
    );
    p.invoke("lock", &[], "");
    let expected = "selected Home!\ndenied!\nabsent\nselected selected nested\nok";
    assert_eq!(p.invoke("run", &["--locked"], "")["output"], expected);
    let output = p.standalone("scoped");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn block_headers_share_binding_and_member_signatures_are_checked() {
    let p = Project::new();
    p.main("echo tag(title: 'x') { times: 3 }.title");
    assert_eq!(p.invoke("run", &[], "")["output"], "xxx");
    p.main("tag(title: 'x') { title: 'y' }");
    p.invoke("check", &[], "KS_DUPLICATE");
    p.put("badge.kscript", MENU);
    for (source, error) in [
        ("tag { hidden() }", "KS_PRIVATE"),
        ("tag { unknown() }", "KS_CALL"),
        ("tag { wrong() }", "KS_SIGNATURE"),
        ("tag { other() }", "KS_SIGNATURE"),
        ("tag { finish() }", "KS_SIGNATURE"),
        ("tag(with: 7) { page('a') { return 'a' } }", "KS_TYPE"),
        ("tag { page(where: 'a') { return 'a' } }", "KS_LABEL"),
        ("tag { page(1) { return 'a' } }", "KS_TYPE"),
        ("tag { page() { return 'a' } }", "KS_MISSING"),
        ("tag { page('a') }", "KS_SIGNATURE"),
        ("tag { page('a') { return 42 } }", "KS_TYPE"),
        ("tag { page('a') { if true { return 'x' } } }", "KS_RETURN"),
        (
            "while false { echo tag { page('a') { break; return 'a' } } }",
            "KS_LOOP",
        ),
        ("tag { page('a') { return 'x' }\nassert(true) }", "KS_CALL"),
        ("tag { page('a') { return 'x' }\nwith: false }", "KS_SYNTAX"),
    ] {
        p.main(source);
        let diag = p.invoke("check", &[], error);
        if source.contains("unknown") {
            assert_eq!(
                diag["start"],
                IMPORT.len() + source.find("unknown").unwrap()
            );
            assert_eq!(
                diag["end"],
                IMPORT.len() + source.find("unknown").unwrap() + 7
            );
        }
    }
    p.put(
        "badge.kscript",
        &MENU.replace("matches(self: Menu)", "matches(self: Menu, x: bool)"),
    );
    p.main("tag { page('x') { return 'x' } }");
    p.invoke("check", &[], "KS_SIGNATURE");
}

// `handle` takes a typed reply, `handleText` keeps the text spelling.
const REPLY: &str = r#"
export interface Reply { status: int, body: string }
export interface Menu { active: string, allowed: bool, found: bool }
export fn block(active: string = "home", with: bool = true): Menu {
    return {active: active, allowed: with, found: false}
}
export fn page(self: Menu, path: string): Menu {
    return {active: self.active, allowed: self.allowed, found: self.active === path}
}
export fn matches(self: Menu): bool => self.allowed and self.found
export fn handle(self: Menu, value: Reply): string => "reply " + value.status->toString() + " " + value.body
export fn handleText(self: Menu, value: string): string => "selected " + value
export fn finish(self: Menu): string => self.allowed ? "absent" : "denied"
export fn made(body: string): Reply => {status: 201, body: body}
"#;

#[test]
fn selection_handlers_bind_text_or_value_hooks_by_static_result() {
    let p = Project::new();
    // Text handlers produce the same output with or without the typed hook.
    let text = r#"
fn named(): string => "Named"
echo tag { page("home") { return "Home" } }
echo tag { page("home", named) }
echo tag(with: false) { page("home") { return "never" } }
echo tag { page("away") { return "never" } }
"#;
    let expected = "selected Home\nselected Named\ndenied\nabsent";
    for (library, name) in [(MENU, "old"), (REPLY, "new")] {
        p.put("badge.kscript", library);
        p.main(text);
        p.invoke("lock", &[], "");
        assert_eq!(p.invoke("run", &["--locked"], "")["output"], expected);
        let output = p.standalone(name);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
    }
    p.main(
        r#"
fn named(): tag.Reply => tag.made("Named")
fn pick(ok: bool): string {
    return tag {
        page("home") {
            if ok { return tag.made("Body") }
            return {status: 202, body: "Later"}
        }
    }
}
echo pick(true)
echo pick(false)
echo tag { page("home", named) }
echo tag {
    page("away") { return "never" }
    page("home") { return tag.made("Second") }
}
"#,
    );
    p.invoke("lock", &[], "");
    let expected = "reply 201 Body\nreply 202 Later\nreply 201 Named\nreply 201 Second";
    assert_eq!(p.invoke("run", &["--locked"], "")["output"], expected);
    let output = p.standalone("reply");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());

    fs::remove_file(p.0.join("kscript.lock")).unwrap();
    let mixed = "tag { page('a') {\nif true { return 'x' }\nreturn tag.made('y')\n} }";
    for (source, error) in [
        ("tag { page('a') { return 42 } }", "KS_TYPE"),
        ("fn n(): int => 1\ntag { page('a', n) }", "KS_TYPE"),
        (mixed, "KS_TYPE"),
        (
            "tag { page('a') {\nif true { return tag.made('y') }\nreturn 'x'\n} }",
            "KS_TYPE",
        ),
    ] {
        p.main(source);
        let diag = p.invoke("check", &[], error);
        if source == mixed {
            let at = IMPORT.len() + source.find("tag.made('y')").unwrap();
            assert_eq!(diag["start"], at);
            assert_eq!(diag["end"], at + "tag.made('y')".len());
        }
    }
    let hook = "handleText(self: Menu, value: string): string => \"selected \" + value";
    for wrong in [
        "handleText(self: Menu, value: int): string => value->toString()",
        "handleText(self: Menu, value: string): bool => true",
    ] {
        p.put("badge.kscript", &REPLY.replace(hook, wrong));
        p.main("echo tag { page('home') { return 'x' } }");
        p.invoke("check", &[], "KS_SIGNATURE");
    }
}

#[test]
fn text_handlers_include_refined_text_and_agree_on_one_hook() {
    let p = Project::new();
    p.put("badge.kscript", REPLY);
    p.main(
        r#"
fn contact(): email => "a@b.co"
fn boom(): string { throw Validation "no" }
echo tag { page("home") { let e: email = "a@b.co"; return e } }
echo tag { page("home", contact) }
echo tag { page("home") { return tag { page("home") { return tag.made("inner") } } } }
echo tag { page("home") { return tag.made(tag { page("home") { return "inner" } }) } }
echo tag { page("home") { try { return "t" } finally { echo "done" } } }
"#,
    );
    p.invoke("lock", &[], "");
    let expected = "selected a@b.co\nselected a@b.co\nselected reply 201 inner\nreply 201 selected inner\ndone\nselected t";
    assert_eq!(p.invoke("run", &["--locked"], "")["output"], expected);
    let output = p.standalone("refined");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());

    // A `handle` that also accepts text must still see one hook per handler,
    // whichever return comes first.
    let any = REPLY.replace("value: Reply", "value: any").replace(
        "\"reply \" + value.status->toString() + \" \" + value.body",
        "\"any\"",
    );
    p.put("badge.kscript", &any);
    fs::remove_file(p.0.join("kscript.lock")).unwrap();
    for body in [
        "if true { return 'x' }\nreturn tag.made('y')",
        "if true { return tag.made('y') }\nreturn 'x'",
    ] {
        p.main(&format!("tag {{ page('a') {{\n{body}\n}} }}"));
        p.invoke("check", &[], "KS_TYPE");
    }
    p.main("tag { page('a') { throw Validation 'no' } }");
    p.invoke("check", &[], "");
}

const MODEL: &str = r#"
export enum Trait { SoftDelete, Strict }
export enum Mode { readOnly, edit }
export enum Column { username, password }
export enum Kind { handle, Password }
export interface Model { summary: string }
export fn block(name: string = "Anon", mode: Mode = edit, with: Trait = Strict, storage: string = "local"): Model {
    return {summary: name + ":" + with + (mode == Mode.readOnly ? ":" + storage : "")}
}
export fn field(self: Model, name: Column, typeName: Kind): Model {
    return {summary: self.summary + " " + name + ":" + typeName}
}
export fn requiredOnLazyLoad(self: Model): string => "missing"
export fn optionalOnSave(self: Model): string => "unsaved"
export fn load(self: Model, cached: bool): string {
    if cached { return self.summary }
    return self.summary + " " + self->onLazyLoad()
}
"#;

#[test]
fn named_models_check_fields_and_distinguish_required_and_optional_methods() {
    let p = Project::new();
    p.put("model.kscript", MODEL);
    p.parity(
        r#"import "./model.kscript" as model
model User(with: SoftDelete) {
    username: handle,
    password: Password,
    fn onLazyLoad() { echo "loading"; return "load" }
}
echo User->load(true)
echo User->load(false)
echo User->onSave()
model Account(readOnly, storage: "remote") {
    fn onLazyLoad() { return "fetch" }
    fn onSave() { return "save" }
}
echo Account->load(false) + " " + Account->onSave()
model Guest {
    fn onLazyLoad() { assert(false); return "never" }
    fn onSave() { assert(false); return "never" }
}
echo Guest->load(true)"#,
        "User:SoftDelete username:handle password:Password\nloading\nUser:SoftDelete username:handle password:Password load\nunsaved\nAccount:Strict:remote fetch save\nGuest:Strict",
    );
}

#[test]
fn model_errors_point_to_the_declaration_in_the_caller() {
    let p = Project::new();
    p.put("model.kscript", MODEL);
    for (body, code, offending) in [
        ("username: handle", "KS_MISSING", "User"),
        ("other: handle", "KS_ENUM", "other"),
        ("username: Unknown", "KS_ENUM", "Unknown"),
        ("username: user . Kind", "KS_ENUM", "user . Kind"),
        ("fn OnSave() { return 'x' }", "KS_CALL", "OnSave"),
        (
            "username: handle, username: handle",
            "KS_DUPLICATE",
            "username",
        ),
        ("fn onDelete() { return 'x' }", "KS_CALL", "onDelete"),
        ("fn onLazyLoad() { return 42 }", "KS_TYPE", "42"),
        (
            "fn onLazyLoad(arg: string) { return arg }",
            "KS_SIGNATURE",
            "onLazyLoad",
        ),
        (
            "fn onLazyLoad() { return 'a' }\nfn onLazyLoad() { return 'b' }",
            "KS_DUPLICATE",
            "onLazyLoad",
        ),
    ] {
        p.reject(
            &format!(
                "import './model.kscript' as model\n// é\nmodel User(with: SoftDelete) {{ {body} }}"
            ),
            code,
            offending,
        );
    }
}

#[test]
fn unnamed_field_blocks_also_require_declared_methods() {
    let p = Project::new();
    p.put("model.kscript", MODEL);
    for body in ["", "username: handle"] {
        let source =
            format!("import './model.kscript' as model\necho model(with: SoftDelete) {{ {body} }}");
        p.reject(&source, "KS_MISSING", "model");
    }
    p.put(
        "model.kscript",
        &MODEL.replace("requiredOnLazyLoad", "optionalOnLazyLoad"),
    );
    p.parity(
        r#"import "./model.kscript" as model
echo model(with: SoftDelete) { username: handle }.summary
echo model(with: SoftDelete) {}.summary"#,
        "Anon:SoftDelete username:handle\nAnon:SoftDelete",
    );
}

const POLICY: &str = r#"
export interface Policy { name: string }
export fn block(name: string): Policy => {name: name}
export fn requiredAllowed(self: Policy, verified: bool): bool => false
export fn optionalAudit(self: Policy, ok: bool) { echo "default" }
export fn check(self: Policy, verified: bool): bool {
    let ok = self->allowed(verified)
    self->audit(ok)
    return ok
}
"#;

#[test]
fn exported_policy_runs_only_when_asked_and_keeps_its_source_lock() {
    let p = Project::new();
    p.put("policy.kscript", POLICY);
    let policies = r#"import "./policy.kscript" as policy
fn decide(verified: bool): bool => verified
export policy SignedIn {
    fn allowed(verified: bool): bool => decide(verified)
    fn audit(ok: bool) { echo self.name; echo ok }
}"#;
    p.put("guards.kscript", policies);
    let main = r#"import "./guards.kscript" as guards
import "./policy.kscript" as policy
let current = guards.SignedIn()
echo "created"
echo current->check(false)
echo current->check(true)
echo current->allowed(verified: true)
policy Local { fn allowed(verified: bool) => not verified }
echo Local->check(false)"#;
    let expected = "created\nSignedIn\nfalse\nfalse\nSignedIn\ntrue\ntrue\ntrue\ndefault\ntrue";
    p.parity(main, expected);
    #[cfg(feature = "fast-build")]
    {
        let output = p.built("other", "--native");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
    }
    p.put(
        "guards.kscript",
        &policies.replace("=> verified", "=> false"),
    );
    // An edit to the application's own policy file needs no lock refresh.
    p.invoke("check", &["--locked"], "");
    p.put(
        "guards.kscript",
        &policies.replace("export policy", "policy"),
    );
    p.invoke("check", &[], "KS_MODULE_BODY");
}

#[test]
fn callbacks_capture_per_instance_and_receive_the_current_receiver() {
    let p = Project::new();
    p.put("model.kscript", MODEL);
    p.parity(
        r#"import "./model.kscript" as model
fn create(label: string): model.Model {
    var snapshot = label
    let item = model() {
        fn onLazyLoad() { return self.summary + ":" + snapshot }
        username: handle
    }
    snapshot = "changed"
    return item
}
let a = create("a")
let b = create("b")
echo b->onLazyLoad()
echo a->onLazyLoad()
echo b->onLazyLoad()"#,
        "Anon:Strict username:handle:b\nAnon:Strict username:handle:a\nAnon:Strict username:handle:b",
    );
}

#[test]
fn method_signatures_captures_and_name_contracts_are_checked_before_invocation() {
    let p = Project::new();
    p.put("badge.kscript", POLICY);
    for (source, code, offending) in [
        (
            "let guard = tag() { fn allowed(verified: bool) => true }",
            "KS_SIGNATURE",
            "tag",
        ),
        (
            "tag Admin { fn allowed(verified: int) => true }",
            "KS_SIGNATURE",
            "verified",
        ),
        (
            "tag Admin { fn allowed(verified: bool): int => 1 }",
            "KS_SIGNATURE",
            "allowed",
        ),
        (
            "fn decide(): bool => true\nlet decide = fn() => false\ntag Admin { fn allowed(verified: bool) => decide() }",
            "KS_CALL",
            "decide()",
        ),
        (
            "var seen = false\ntag Admin { fn allowed(verified: bool) { seen = true; return verified } }",
            "KS_IMMUTABLE",
            "seen = true",
        ),
        (
            "tag Admin { fn allowed(verified: bool) => verified }\necho Admin->allowed(42)",
            "KS_TYPE",
            "42",
        ),
    ] {
        p.reject(&format!("{IMPORT}{source}"), code, offending);
    }
    p.put("badge.kscript", ROUTES);
    p.reject(&format!("{IMPORT}tag Named {{}}"), "KS_SIGNATURE", "Named");
    p.put("badge.kscript", POLICY);
    p.parity(
        &format!("{IMPORT}let check = tag(name: 'local') {{ fn allowed(verified: bool) => verified }}\necho check.name"),
        "local",
    );
}

#[test]
fn a_structural_value_cannot_forge_a_required_callback() {
    let p = Project::new();
    p.put(
        "badge.kscript",
        &POLICY.replace(": bool => false", ": bool => true"),
    );
    p.main("let forged: tag.Policy = {name: 'SignedIn'}\necho forged->allowed(false)");
    p.invoke("lock", &[], "");
    p.invoke("run", &["--locked"], "KS_BLOCK_METHOD");
    let output = p.standalone("forged");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("KS_BLOCK_METHOD"));
}

#[test]
fn deferred_recursion_and_chains_of_hidden_captures_are_bounded() {
    let p = Project::new();
    p.put("badge.kscript", POLICY);
    for (name, source) in [
        (
            "recursion",
            r#"tag Loop { fn allowed(verified: bool) => self->allowed(verified) }
echo Loop->allowed(false)"#,
        ),
        (
            "captures",
            r#"fn wrap(parent: tag.Policy): tag.Policy {
    tag Wrapped { fn allowed(verified: bool) => parent->allowed(verified) }
    return Wrapped
}
tag Start { fn allowed(verified: bool) => verified }
var current = Start
var i = 0
while i < 100 {
    current = wrap(current)
    i += 1
}
echo current.name"#,
        ),
    ] {
        p.main(source);
        p.invoke("lock", &[], "");
        p.invoke("run", &["--locked"], "KS_RESOURCE_LIMIT");
        let output = p.standalone(name);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("KS_RESOURCE_LIMIT"),
            "{output:?}"
        );
    }
}

const OPTIONS: &str = r#"
export enum Mode { readOnly, edit }
export type Access with [string] { oneOf: ["read", "write"] }
export interface Options { summary: string }
export fn block(mode: Mode, audit: bool = false, access: Access = "read", (id: string | slug: string)?): Options {
    return {summary: mode + ":" + access + (audit ? "+" : "-") + (id ?? slug ?? "")}
}
export fn apply(self: Options): Options => self
"#;

#[test]
fn block_headers_bind_contextual_enums_flags_refinements_and_choices() {
    let p = Project::new();
    p.put("options.kscript", OPTIONS);
    p.parity(
        r#"import "./options.kscript" as model
echo model(readOnly) { apply() }.summary
echo model(edit, audit, access: "write", id: "a") { apply() }.summary
echo model(readOnly, not audit, slug: "b") { apply() }.summary"#,
        "readOnly:read-\nedit:write+a\nreadOnly:read-b",
    );
    for (args, code, offending) in [
        ("'invalid'", "KS_ENUM", "'invalid'"),
        ("edit, access: 'other'", "KS_REFINEMENT", "'other'"),
        ("edit, audit: 1", "KS_TYPE", "1"),
        ("edit, id: 'é', slug: 'b'", "KS_GROUP_CONFLICT", "slug: 'b'"),
        ("edit, nope: 1", "KS_LABEL", "nope: 1"),
    ] {
        p.reject(
            &format!("import './options.kscript' as model\necho model({args}) {{ apply() }}"),
            code,
            offending,
        );
    }
}

const ROUTES: &str = r#"
export interface State { chain: string, path: string }
export fn block(middleware: string): State => {chain: middleware, path: ""}
export fn group(self: State, prefix: string, guard: string): State {
    return {chain: self.chain + guard, path: prefix}
}
export fn leaveGroup(self: State): State => {chain: "outside", path: ""}
export fn get(self: State, path: string): State => {chain: self.chain, path: self.path + path}
export fn modifyUse(self: State, guard: string): State {
    return {chain: self.chain + guard, path: self.path}
}
export fn matches(self: State): bool => self.path == "/api/home" and self.chain != "root+group+deny"
export fn context(self: State): string => self.path
export fn handle(self: State, value: string): string => self.chain + ":" + value
export fn finish(self: State): string => self.chain + ":miss"
"#;

#[test]
fn grouped_routes_apply_middleware_before_selecting_and_skip_later_handlers() {
    let p = Project::new();
    p.put("routes.kscript", ROUTES);
    p.parity(
        r#"import "./routes.kscript" as routes
fn handler(path: string): string => "ok " + path
fn fail(): string { assert(false); return "never" }
fn serve(middleware: string, prefix: string, guard: string, path: string): string {
    return routes(middleware) {
        group(prefix, guard) {
            get(path, handler)->use(guard)
        }
        get("/other", fail)
    }
}
echo serve("root", "/api", "+auth", "/home")
echo routes("root") {
    group("/api", "+group") {
        get("/home", fail)->use("+deny")
    }
}
echo routes("root") {
    group("/api", "+group") {
        get("/home", handler)->use("+leaf")
        get(fail(), fail)
    }
}"#,
        "root+auth+auth:ok /api/home\noutside:miss\nroot+group+leaf:ok /api/home",
    );
}

#[test]
fn route_protocol_hooks_and_modifiers_are_not_children() {
    let p = Project::new();
    p.put("routes.kscript", ROUTES);
    for (body, code, offending) in [
        ("use('x')", "KS_CALL", "use"),
        ("leaveGroup()", "KS_SIGNATURE", "leaveGroup"),
        (
            "group('/', 'x') { modifyUse('x') }",
            "KS_SIGNATURE",
            "modifyUse",
        ),
        ("group('/', 'x') { unknown() }", "KS_CALL", "unknown"),
        ("group('/', 'x')", "KS_SIGNATURE", "group"),
        ("get('/', handler)->other('x')", "KS_CALL", "other"),
        (
            "group('/', 'x') { get('/', handler)-> other('x') }",
            "KS_CALL",
            "other",
        ),
        ("get('/', handler)->use(123)", "KS_TYPE", "123"),
        ("get('/', handler)->Use('x')", "KS_CALL", "Use"),
    ] {
        let source = format!(
            "import './routes.kscript' as routes\nfn handler(path: string): string => 'ok'\nroutes('root') {{ {body} }}"
        );
        p.reject(&source, code, offending);
    }
}

#[test]
fn contract_completion_keeps_members_in_their_declared_scopes() {
    let p = Project::new();
    for (library, examples) in [
        (
            MODEL,
            &[
                ("tag User(with: Sof▏", json!(["SoftDelete"])),
                ("tag User { us▏", json!(["username: "])),
                ("tag User { username: ha▏", json!(["handle"])),
                ("tag User { fn onLazyLoad() { us▏", json!([])),
                ("tag User { fn onL▏", json!(["onLazyLoad()"])),
                ("tag User { fn onS▏", json!(["onSave()"])),
                ("tag User { requiredOn▏", json!([])),
                ("tag User { username: handle, us▏", json!([])),
                ("tag User { fn onSave() { return 'a' }\nfn onS▏", json!([])),
            ][..],
        ),
        (
            OPTIONS,
            &[
                ("echo tag(readO▏", json!(["readOnly"])),
                ("echo tag(edit, au▏", json!(["audit"])),
                ("echo tag(edit, id: 'a', sl▏", json!([])),
            ][..],
        ),
        (
            ROUTES,
            &[
                (
                    "tag('root') { group('/api', 'auth') { ge▏",
                    json!(["get()"]),
                ),
                (
                    "tag('root') { group('/api', 'auth') { get('/', handler)->us▏",
                    json!(["use()"]),
                ),
                ("tag('root') { group('/api', 'auth') { us▏", json!([])),
                ("tag('root') { leaveG▏", json!([])),
                (
                    "tag('root') { group('/api', 'auth') { get(pa▏",
                    json!(["path: "]),
                ),
                (
                    "tag('root') { group('/api', 'auth') { get('/', handler)->use(gu▏",
                    json!(["guard: "]),
                ),
                ("tag('root') { get('/', handler)->ge▏", json!([])),
            ][..],
        ),
    ] {
        p.put("badge.kscript", library);
        for (source, expected) in examples {
            assert_eq!(p.complete(source)["items"], *expected, "{source}");
        }
    }
}

#[test]
fn block_example_matches_both_backends() {
    let p = Project::new();
    p.put(
        "model.kscript",
        include_str!("../examples/blocks/model.kscript"),
    );
    p.parity(
        include_str!("../examples/blocks/main.kscript"),
        "User schema ready\nremote",
    );
}

#[test]
fn grouped_handler_references_respect_import_visibility_and_locks() {
    let p = Project::new();
    p.put("routes.kscript", ROUTES);
    let source = r#"import "./routes.kscript" as routes
import "./actions.kscript" as actions
echo routes("root") {
    group("/api", "+auth") {
        get("/home", actions.show)->use("+local")
    }
}"#;
    p.put("actions.kscript", "fn show(path: string): string => path");
    p.put("main.test.kscript", source);
    p.invoke("check", &[], "KS_PRIVATE");
    p.put(
        "actions.kscript",
        "export fn show(path: string): string => path",
    );
    p.parity(source, "root+auth+local:/api/home");
    p.put("routes.kscript", &ROUTES.replace("+deny", "+changed"));
    // The routes file is the application's own, so the edit needs no new lock.
    p.invoke("check", &["--locked"], "");
}

// F9: an optional fail hook maps a catchable handler failure to a result.
const FAILING: &str = r#"
export fn fail(self: Menu, err: map): string => "failed " + err.type
"#;

#[test]
fn fail_hook_maps_catchable_handler_failures_on_both_backends() {
    let p = Project::new();
    p.put("badge.kscript", &format!("{MENU}{FAILING}"));
    p.parity(
        r#"import './badge.kscript' as tag
fn find(id: int): string? => id == 1 ? "one" : null
fn missing(): string => find(2) ?? throw NotFound "No book 2"
fn route(path: string): string => tag(active: path) {
    page("found") { return find(1) ?? throw NotFound "No book 1" }
    page("absent") {
        let local = "kept"
        return find(2) ?? throw NotFound "No book {local}"
    }
    page("text") { return "x"->toInt()->toString() }
    page("named", missing)
    page("caught") {
        try { throw Forbidden "inner" } catch Forbidden { return "recovered" }
    }
}
for path in ["found", "absent", "text", "named", "caught", "none"] { echo route(path) }
echo route("absent") + "!""#,
        "selected one\nfailed NotFound\nfailed Type\nfailed NotFound\nselected recovered\nabsent\nfailed NotFound!",
    );
}

#[test]
fn fail_hook_keeps_fatal_codes_fatal_and_is_optional() {
    let p = Project::new();
    p.put("badge.kscript", &format!("{MENU}{FAILING}"));
    let zero = "import './badge.kscript' as tag\nfn zero(): int => 0\necho tag { page('home') { return (1 / zero())->toString() } }";
    p.put("main.test.kscript", zero);
    p.invoke("lock", &[], "");
    p.invoke("run", &["--locked"], "KS_DIV_ZERO");
    assert!(!p.standalone("zero").status.success());
    // A failure raised by fail itself is not caught again.
    p.put(
        "badge.kscript",
        &format!("{MENU}export fn fail(self: Menu, err: map): string => throw Again \"x\""),
    );
    p.put(
        "main.test.kscript",
        "import './badge.kscript' as tag\necho tag { page('home') { throw NotFound 'x' } }",
    );
    p.invoke("lock", &[], "");
    p.invoke("run", &["--locked"], "KS_THROW");
    // Without the hook the failure still escapes the block.
    p.put("badge.kscript", MENU);
    p.invoke("lock", &[], "");
    p.invoke("run", &["--locked"], "KS_THROW");
}

#[test]
fn fail_hook_signature_is_checked() {
    let p = Project::new();
    for hook in [
        "export fn fail(self: Menu, err: string): string => err",
        "export fn fail(self: Menu, err: map): int => 1",
        "export fn fail(self: Menu, err: map, x: int): string => ''",
        "export fn fail(self: Menu): string => ''",
        "export fn fail(self: Menu, err: map?): string => ''",
    ] {
        p.put("badge.kscript", &format!("{MENU}{hook}"));
        p.reject(
            "import './badge.kscript' as tag\necho tag { page('a') { return 'a' } }",
            "KS_SIGNATURE",
            "page",
        );
    }
    p.put("badge.kscript", &format!("{MENU}{FAILING}"));
    assert_eq!(p.complete("echo tag { fa▏")["items"], json!([]));
    p.reject(
        "import './badge.kscript' as tag\necho tag { fail() }",
        "KS_SIGNATURE",
        "fail",
    );
}

#[test]
fn fail_hook_guards_stay_balanced_on_both_backends() {
    let p = Project::new();
    p.put("badge.kscript", &format!("{MENU}{FAILING}"));
    p.put(
        "plain.kscript",
        &MENU.replace("\"selected \" + value", "\"plain \" + value"),
    );
    p.parity(
        r#"import './badge.kscript' as tag
import './plain.kscript' as plain
fn route(path: string): string => tag(active: path) {
    page("early") {
        for i in 0..3 { if i == 1 { return "loop" } }
        return "never"
    }
    page("finally") { try { return "tried" } finally { echo "cleanup" } }
    page("inner") { return plain { page("home") { throw Inner "x" } } }
}
fn after(): string {
    let first = route("inner")
    throw Later "y"
}
var count = 0
for i in 0..200 { if route("early") == "selected loop" { count += 1 } }
echo count
echo route("finally")
echo route("inner")
echo after() catch => err.type
echo (tag { page("home") { return plain { page("home") { throw Deep "z" } } } }) catch => err.type"#,
        "200\ncleanup\nselected tried\nfailed Inner\nLater\nfailed Deep",
    );
    // A failure raised by fail reaches an outer catch with its own type.
    fs::remove_file(p.0.join(format!("contract{}", std::env::consts::EXE_SUFFIX))).unwrap();
    p.put(
        "badge.kscript",
        &format!("{MENU}export fn fail(self: Menu, err: map): string => throw Again \"x\""),
    );
    p.parity(
        "import './badge.kscript' as tag\necho (tag { page('home') { throw NotFound 'x' } }) catch => err.type",
        "Again",
    );
}

// F6 with F9: a typed binding's own `catch Type` answers first, so `fail`
// never sees it. A rethrown `Type` reaches `fail`. Without a catch the
// boundary stays fatal and `fail` is skipped.
#[test]
fn typed_boundary_inside_a_handler_is_caught_before_the_fail_hook() {
    let p = Project::new();
    p.put("badge.kscript", &format!("{MENU}{FAILING}"));
    p.parity(
        r#"import './badge.kscript' as tag
type Pages with [int] { min: 1 }
fn raw(value: any): any => value
fn route(path: string, input: any): string => tag(active: path) {
    page("bind") {
        let pages: Pages = raw(input) catch Type => return "invalid " + err.path + err.expected
        return pages->toString()
    }
    page("rethrow") {
        let pages: Pages = raw(input) catch Type => throw
        return pages->toString()
    }
}
echo route("bind", 3)
echo route("bind", 0)
echo route("rethrow", 0)"#,
        "selected 3\nselected invalid Pages\nfailed Type",
    );
    p.put(
        "main.test.kscript",
        "import './badge.kscript' as tag\ntype Pages with [int] { min: 1 }\nfn raw(v: any): any => v\necho tag { page('home') { let p: Pages = raw(0)\nreturn 'x' } }",
    );
    p.invoke("lock", &[], "");
    // Data of the run broke the rule, so the hook takes it like any throw.
    let data = p.invoke("run", &["--locked"], "");
    assert_eq!(data["output"], "failed Type", "{data}");
}

#[test]
fn a_hook_takes_no_run_past_the_step_limit() {
    let p = Project::new();
    p.put("badge.kscript", &format!("{MENU}{FAILING}"));
    p.main(
        r#"fn spin() {
    var n = 0
    while true {
        n += 1
    }
}
echo tag { page('home') { spin()
return 'x' } }
echo "after""#,
    );
    p.invoke("lock", &[], "");
    p.invoke("run", &["--locked", "--steps", "100000"], "KS_STEP_LIMIT");
}

const ORM: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string, columns: map }
export fn block(name: string, table: string = ""): Model => {table: table == "" ? name : table, columns: {}}
export fn field(self: Model, name: string, type: FieldType): Model {
    if self.columns->has(name) => throw SchemaError "Duplicate column {name}"
    return {table: self.table, columns: self.columns->set(name, type)}
}
"#;

const BOOK: &str = r#"import "./orm.kscript" as model
type Title with [string] { max: 20 }
enum Shelf { top, bottom }
model Book(table: "books") {
    id: int,
    owner: string?,
    title: Title,
    shelf: Shelf = Shelf.top,
    days: int = 0
}
"#;

#[test]
fn a_typed_field_block_declares_a_record_type_and_a_field_enum() {
    let p = Project::new();
    p.put("orm.kscript", ORM);
    let columns = |name: &str| format!("echo Book.columns[\"{name}\"]\n");
    let source = format!(
        "{BOOK}fn label(book: Book): string => \"{{book.title}}:{{book.days}}\"
fn column(c: Book.Field): string => c
let b: Book = {{id: 1, owner: null, title: \"Dune\", shelf: Shelf.top, days: 3}}
echo label(b)
echo column(title) + \" \" + Book.Field.days
echo Book.table
{}{}{}{}",
        columns("id"),
        columns("owner"),
        columns("title"),
        columns("shelf"),
    );
    p.parity(
        &source,
        "Dune:3\ntitle days\nbooks\n{name: int, nullable: false, refinement: null, default: null}\n{name: string, nullable: true, refinement: null, default: null}\n{name: string, nullable: false, refinement: Title, default: null}\n{name: string, nullable: false, refinement: Shelf, default: top}",
    );
    let described = p.invoke("describe", &[], "");
    let types = described["types"].as_array().unwrap();
    let book = types.iter().find(|t| t["name"] == "Book").unwrap();
    assert_eq!(book["kind"], "interface");
    assert_eq!(
        book["fields"],
        json!({"id": "int", "owner": "string?", "title": "Title", "shelf": "Shelf", "days": "int"})
    );
    let field = types.iter().find(|t| t["name"] == "Book.Field").unwrap();
    assert_eq!(
        field["members"],
        json!(["id", "owner", "title", "shelf", "days"])
    );
    for (source, expected) in [
        ("let b: Bo▏", json!(["Book", "Book.Field"])),
        (
            "fn f(c: Book.Field): string => c\necho f(ti▏",
            json!(["title"]),
        ),
    ] {
        let source = source.replace("▏", "");
        p.put("main.test.kscript", &format!("{BOOK}{source}"));
        let answer = p.invoke("complete", &[&(BOOK.len() + source.len()).to_string()], "");
        assert_eq!(answer["items"], expected, "{source}");
    }
}

#[test]
fn block_declared_type_errors_point_at_the_field() {
    let p = Project::new();
    p.put("orm.kscript", ORM);
    let header = "import './orm.kscript' as model\ntype Title with [string] { max: 3 }\n// é\n";
    for (body, code, offending) in [
        (
            "model Book { id: int, title: Missing }",
            "KS_TYPE",
            "Missing",
        ),
        ("model Book { id: int, id: string }", "KS_DUPLICATE", "id"),
        ("model Book { id: int = \"x\" }", "KS_TYPE", "\"x\""),
        (
            "model Book { title: Title = \"long\" }",
            "KS_REFINEMENT",
            "\"long\"",
        ),
        ("model Book { id: int = 1 + 2 }", "KS_CONST", "1 + 2"),
        ("model Book { id: int = null }", "KS_CONST", "null"),
        (
            "model Book { id: int }\nlet b: Book = {id: \"x\"}",
            "KS_TYPE",
            "\"x\"",
        ),
        (
            "model Book { id: int }\necho Book.Field.nope",
            "KS_ENUM",
            "nope",
        ),
        (
            "model Book { id: int }\nfn f(c: Book.Field): string => c\necho f(nope)",
            "KS_NAME",
            "nope",
        ),
        (
            "interface Book { id: int }\nmodel Book { id: int }",
            "KS_DUPLICATE",
            "model Book { id: int }",
        ),
    ] {
        p.reject(&format!("{header}{body}"), code, offending);
    }
    // The old type-word contract still takes no default.
    p.put("model.kscript", MODEL);
    p.reject(
        "import './model.kscript' as model\nmodel User { username: handle = 1, fn onLazyLoad() { return 'x' } }",
        "KS_SIGNATURE",
        "1",
    );
}

#[test]
fn lowercase_or_nested_typed_blocks_declare_no_type() {
    let p = Project::new();
    p.put("orm.kscript", ORM);
    p.parity(
        "import './orm.kscript' as model\nmodel book { id: int? = null }\nfn make(): string {\n    model Inner { id: int }\n    return Inner.table\n}\necho book.columns[\"id\"]\necho make()",
        "{name: int, nullable: true, refinement: null, default: null}\nInner",
    );
    p.reject(
        "import './orm.kscript' as model\nmodel book { id: int }\nlet b: book = {id: 1}",
        "KS_TYPE",
        "let b: book = {id: 1}",
    );
}

#[test]
fn a_typed_block_takes_at_most_256_fields() {
    let p = Project::new();
    p.put("orm.kscript", ORM);
    let fields = |n: usize| {
        (0..n)
            .map(|i| format!("f{i}: int"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let source = |n| {
        format!(
            "import './orm.kscript' as model\nmodel Big {{ {} }}",
            fields(n)
        )
    };
    p.put("main.test.kscript", &source(256));
    p.invoke("check", &[], "");
    p.put("main.test.kscript", &source(257));
    p.invoke("check", &[], "KS_SYNTAX");
}

#[test]
fn functions_and_route_handlers_can_read_a_script_level_model() {
    let p = Project::new();
    p.put("orm.kscript", ORM);
    p.put("badge.kscript", MENU);
    p.put(
        "orm.kscript",
        &format!("{ORM}\nexport fn label(self: Model): string => self.table + '/' + self.columns->keys().length->toString()"),
    );
    p.parity(
        r#"import './orm.kscript' as model
import './badge.kscript' as tag
model Book(table: 'books') { id: int, title: string }
fn table(): string => Book.table
fn described(): string => Book->label()
fn route(path: string): string => tag(active: path) {
    page("books") { return Book->label() + ":" + Book.table }
}
echo table()
echo described()
echo route("books")
echo route("other")
echo Book->label()"#,
        "books\nbooks/2\nselected books/2:books\nabsent\nbooks/2",
    );
}

// F20 phase 1c: `with [Trait]` makes the trait's fields columns and methods.
#[cfg(feature = "host")]
#[test]
fn a_model_composes_interfaces_whose_fields_become_columns() {
    let p = Project::new();
    p.put("orm.kscript", ORM);
    p.put(
        "auth.kscript",
        "export interface Authable {\n    passwordHash: string\n    token?: string\n    fn signedIn(): bool => this.token != null\n    fn who(): string => \"user {this.name}\"\n}\n",
    );
    p.parity(
        "import './orm.kscript' as model\nimport './auth.kscript' as auth\nmodel User(table: \"users\") with [auth.Authable] {\n    name: string\n}\nlet u: User = {name: \"ann\", passwordHash: \"x\", token: \"t\"}\necho u->signedIn()\necho u->who()\necho User.columns->keys().length\necho User.columns[\"passwordHash\"]\necho User.columns[\"token\"].nullable",
        "true\nuser ann\n3\n{name: string, nullable: false, refinement: null, default: null}\ntrue",
    );
    // A column the model declares itself wins over the composed one.
    p.reject(
        "import './orm.kscript' as model\nimport './auth.kscript' as auth\nmodel User with [auth.Authable] { passwordHash: int }",
        "KS_DUPLICATE",
        "model User with [auth.Authable] { passwordHash: int }",
    );
    p.reject(
        "import './orm.kscript' as model\nimport './auth.kscript' as auth\nmodel User with [Missing] { id: int }",
        "KS_TYPE",
        "model User with [Missing] { id: int }",
    );
}

// Plan step 14: a composed struct's inline field rule reaches the column.
#[cfg(feature = "host")]
#[test]
fn a_model_column_keeps_a_composed_inline_rule() {
    let p = Project::new();
    p.put("orm.kscript", ORM);
    p.put(
        "auth.kscript",
        "export struct Aged { age: int with { min: 18 } }\n",
    );
    let header = "import './orm.kscript' as model\nimport './auth.kscript' as auth\nmodel User with [auth.Aged] { name: string }\n";
    p.parity(
        &format!(
            "{header}fn check(v: any) {{\n    let u: User? = v catch Type => null\n    echo u == null\n}}\ncheck({{name: \"a\", age: 20}})\ncheck({{name: \"a\", age: 3}})\necho User.columns[\"age\"].refinement"
        ),
        "false\ntrue\nAged.age",
    );
    p.reject(
        &format!("{header}let u: User = {{name: \"a\", age: 3}}"),
        "KS_REFINEMENT",
        "3",
    );
}

// A typed block header can name another block: `job Plan(queue: Reading)`.
// The factory of the typed block rebuilds the referenced block, in the same
// file or from an imported file. An unknown name is KS_NAME and a name that
// is not a block of that type is KS_TYPE.
#[test]
fn a_block_header_can_reference_another_block() {
    let p = Project::new();
    p.put(
        "queue.kscript",
        "export interface Queue { name: string }\nexport fn block(name: string, tries: int = 3): Queue => {name: name}\n",
    );
    p.put(
        "job.kscript",
        "import './queue.kscript' as q\nexport interface Job { queue: string }\n\
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\n\
export fn block(name: string, queue: q.Queue): Job => {queue: queue.name}\n\
export fn field(self: Job, name: string, type: FieldType): Job => self\n",
    );
    p.put(
        "plain.kscript",
        "import './queue.kscript' as q\nexport interface Job { queue: string }\nexport fn block(name: string, queue: q.Queue): Job => {queue: queue.name}\n",
    );
    p.put(
        "reading.kscript",
        "import './queue.kscript' as q\nexport q Reading(tries: 5) {}\n",
    );
    let head = "import './queue.kscript' as q\nimport './job.kscript' as j\nimport './reading.kscript' as r\n";
    p.parity(
        &format!("{head}q Reading(tries: 5) {{}}\nq lower {{}}\nj Plan(queue: Reading) {{ title: string }}\nj Other(queue: lower) {{ n: int }}\nj Far(queue: r.Reading) {{ n: int }}\necho Plan.queue\necho Other.queue\necho Far.queue"),
        "Reading\nlower\nReading",
    );
    fs::remove_file(p.0.join(format!("contract{}", std::env::consts::EXE_SUFFIX))).unwrap();
    p.parity(
        "import './plain.kscript' as j\nimport './reading.kscript' as r\nj Far(queue: r.Reading) {}\necho Far.queue",
        "Reading",
    );
    let _ = fs::remove_file(p.0.join("kscript.lock"));
    p.reject(
        &format!("{head}j Plan(queue: Missing) {{ title: string }}"),
        "KS_NAME",
        "Missing",
    );
    p.reject(
        &format!("{head}interface Thing {{ x: int }}\nj Plan(queue: Thing) {{ title: string }}"),
        "KS_TYPE",
        "Thing",
    );
}

// Anonymous block headers, exported blocks that name each other and
// `alias.Block->verb` also work across modules.
#[test]
fn an_exported_block_is_usable_from_another_module() {
    let p = Project::new();
    p.put(
        "queue.kscript",
        "export interface Queue { name: string }\n\
export fn block(name: string, tries: int = 3): Queue => {name: name}\n\
export fn label(self: Queue): string => 'queue ' + self.name\n",
    );
    p.put(
        "work.kscript",
        "import './queue.kscript' as q\nexport fn block(queue: q.Queue, others: list<q.Queue>): string {\n    return queue.name + others[0].name\n}\n",
    );
    p.put(
        "job.kscript",
        "import './queue.kscript' as q\nexport interface Job { queue: string }\n\
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\n\
export fn block(name: string, queue: q.Queue): Job => {queue: queue.name}\n\
export fn field(self: Job, name: string, type: FieldType): Job => self\n",
    );
    p.put(
        "shared.kscript",
        "import './queue.kscript' as q\nimport './job.kscript' as j\n\
export q Reading(tries: 5) {}\nexport j Plan(queue: Reading) { n: int }\n",
    );
    p.parity(
        "import './queue.kscript' as q\nimport './work.kscript' as work\nimport './shared.kscript' as s\n\
let done = work(queue: s.Reading, others: [s.Reading]) { }\necho done\n\
echo s.Reading->label()\nlet plan = s.Plan()\necho plan.queue",
        "ReadingReading\nqueue Reading\nReading",
    );
}

// A method hook's `Self` parameter stands for the record the block declares.
#[test]
fn a_method_hook_self_parameter_is_the_blocks_record() {
    let p = Project::new();
    p.put(
        "kind.kscript",
        "export interface Spec { name: string }\n\
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\n\
export fn block(name: string): Spec => {name: name}\n\
export fn field(self: Spec, name: string, type: FieldType): Spec => self\n\
export fn requiredHandle(self: Spec, item: Self): bool => true\n",
    );
    let source = |ty: &str| {
        format!(
            "import './kind.kscript' as kind\ninterface Other {{ n: int }}\nkind Greet {{\n    who: string\n    fn handle(item: {ty}): bool {{\n        return item.who == \"ann\"\n    }}\n}}\necho \"ok\""
        )
    };
    p.parity(&source("Greet"), "ok");
    // A block named like a builtin type declares no record, so `Self` has none.
    p.put(
        "main.test.kscript",
        "import './kind.kscript' as kind\nkind int {\n    who: string\n    fn handle(item: int): bool {\n        return true\n    }\n}",
    );
    p.invoke("check", &[], "KS_SIGNATURE");
    for wrong in ["Other", "int", "string"] {
        // The span covers the offending parameter's name.
        let text = source(wrong);
        p.put("main.test.kscript", &text);
        let diagnostic = p.invoke("check", &[], "KS_SIGNATURE");
        let start = text.find("item: ").unwrap();
        assert_eq!(diagnostic["start"], start, "{diagnostic}");
        assert_eq!(diagnostic["end"], start + "item".len(), "{diagnostic}");
    }
}

// A block with an effect in its hook (here an echo, standing for a host write)
// runs once however many headers reference it, on both backends.
#[test]
fn a_referenced_block_is_evaluated_once() {
    let p = Project::new();
    p.put(
        "queue.kscript",
        "export interface Queue { name: string }\nexport fn block(name: string): Queue {\n    echo \"build {name}\"\n    return {name: name}\n}\n",
    );
    p.put(
        "job.kscript",
        "import './queue.kscript' as q\nexport interface Job { queue: string }\n\
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\n\
export fn block(name: string, queue: q.Queue): Job => {queue: queue.name}\n\
export fn field(self: Job, name: string, type: FieldType): Job => self\n",
    );
    p.put(
        "reading.kscript",
        "import './queue.kscript' as q\nexport q Far {}\n",
    );
    p.parity(
        "import './queue.kscript' as q\nimport './job.kscript' as j\nimport './reading.kscript' as r\n\
q Near {}\nj A(queue: Near) { n: int }\nj B(queue: Near) { n: int }\nj C(queue: r.Far) { n: int }\nj D(queue: r.Far) { n: int }\n\
echo A.queue + B.queue + C.queue + D.queue",
        "build Near\nbuild Far\nNearNearFarFar",
    );
}

// A header can list blocks, `job Digest(queues: [Reading, r.Far])`. The list
// resolves like a single reference and declares an enum of the listed names,
// so a verb's `on: Self.queues? = null` takes only those blocks, as words.
#[cfg(feature = "host")]
#[test]
fn a_header_list_of_blocks_limits_a_verb_argument() {
    let p = Project::new();
    p.put(
        "queue.kscript",
        "export interface Queue { name: string }\nexport fn block(name: string, tries: int = 3): Queue => {name: name}\n",
    );
    p.put(
        "job.kscript",
        "import './queue.kscript' as q\nexport interface Job { queues: list<q.Queue> }\n\
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\n\
export fn block(name: string, queues: list<q.Queue>): Job => {queues: queues}\n\
export fn field(self: Job, name: string, type: FieldType): Job => self\n\
export fn send(self: Job, item: Self, on: Self.queues? = null): string => (on ?? self.queues[0].name) + \":\" + self.queues->count(fn(x) => true)->toString()\n",
    );
    p.put(
        "far.kscript",
        "import './queue.kscript' as q\nexport q Far {}\n",
    );
    let head = "import './queue.kscript' as q\nimport './job.kscript' as j\nimport './far.kscript' as r\nq Reading {}\nq Mail {}\nq Elsewhere {}\nj Digest(queues: [Reading, r.Far, Mail]) { n: int }\n";
    p.parity(
        &format!("{head}echo Digest->send(n: 1)\necho Digest->send(n: 1, on: Mail)\necho Digest->send(n: 1, on: r.Far)\necho Digest->send(n: 1, on: null)"),
        "Reading:3\nMail:3\nFar:3\nReading:3",
    );
    // A same-named block of another module, or of an unknown alias, is not the listed one.
    p.put(
        "other.kscript",
        "import './queue.kscript' as q\nexport q Far {}\n",
    );
    let aliased = head.replace(
        "import './far.kscript' as r\n",
        "import './far.kscript' as r\nimport './other.kscript' as o\n",
    );
    p.reject(
        &format!("{aliased}echo Digest->send(n: 1, on: o.Far)"),
        "KS_ENUM",
        "Far",
    );
    p.reject(
        &format!("{aliased}echo Digest->send(n: 1, on: nowhere.Far)"),
        "KS_ENUM",
        "Far",
    );
    // A block the job does not list, a variable and a call are not words.
    p.reject(
        &format!("{head}echo Digest->send(n: 1, on: Elsewhere)"),
        "KS_ENUM",
        "Elsewhere",
    );
    p.reject(
        &format!("{head}let w = \"Mail\"\necho Digest->send(n: 1, on: w)"),
        "KS_ENUM",
        "w",
    );
    p.reject(
        &format!("{head}echo Digest->send(n: 1, on: 5)"),
        "KS_TYPE",
        "5",
    );
    // A list that repeats a name declares no enum, so the verb cannot be called.
    p.reject(
        "import './queue.kscript' as q\nimport './job.kscript' as j\nimport './far.kscript' as r\nq Far {}\nj Digest(queues: [Far, r.Far]) { n: int }\necho Digest->send(n: 1, on: Far)",
        "KS_TYPE",
        "Digest->send(n: 1, on: Far)",
    );
}

// A library that calls a block's hook gives it plain data. `Self` is that
// data inside the library, and the method checks the record at its entry: a
// value that breaks the declaration is a catchable `Type` failure, so the
// method body never sees it.
#[cfg(feature = "host")]
#[test]
fn a_hook_method_checks_its_record_when_a_library_calls_it() {
    let p = Project::new();
    p.put(
        "job.kscript",
        "export interface Spec { name: string, fields: map }\n\
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\n\
export fn block(name: string): Spec => {name: name, fields: {}}\n\
export fn field(self: Spec, name: string, type: FieldType): Spec => {name: self.name, fields: self.fields->set(name, type.name)}\n\
export fn requiredHandle(self: Spec, item: Self): bool => true\n\
export fn run(self: Spec, data: map): string {\n    let ok = self->handle(data) catch Type => false\n    return \"ran {ok}\"\n}\n",
    );
    let source = |case: &str| {
        format!(
            "import './job.kscript' as j\ntype Pages with [int] {{ min: 1 }}\nj Digest {{\n    title: string\n    pages: Pages\n    fn handle(item: Digest): bool {{\n        return item.pages < 50\n    }}\n}}\necho j.run(Digest, {case})"
        )
    };
    let cases = [
        ("{title: \"a\", pages: 3}", "ran true"),
        ("{title: \"a\", pages: 300}", "ran false"),
        ("{title: \"a\", pages: 0}", "ran false"),
        ("{title: 5, pages: 3}", "ran false"),
        ("{title: \"a\"}", "ran false"),
    ];
    for (case, expected) in cases {
        let _ = fs::remove_file(p.0.join(format!("contract{}", std::env::consts::EXE_SUFFIX)));
        p.parity(&source(case), expected);
    }
}

// An exported block of another file is a function that builds it. Passing its
// name alone says to call it.
#[test]
fn an_uncalled_block_of_another_file_says_to_call_it() {
    let p = Project::new();
    p.put(
        "badges.kscript",
        "import './badge.kscript' as tag\nexport tag Ready {}\n",
    );
    let source = "import './badges.kscript' as all\nimport './badge.kscript' as tag\nfn shown(badge: tag.Badge): string => badge.title\necho shown(all.Ready)\n";
    p.put("main.test.kscript", source);
    let diagnostic = p.invoke("check", &[], "KS_TYPE");
    assert!(
        diagnostic["message"].as_str().unwrap().contains("call it"),
        "{diagnostic}"
    );
}
