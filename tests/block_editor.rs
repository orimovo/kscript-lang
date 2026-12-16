use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

const IMPORT: &str = "import './setup.kscript' as config\n";
const LIB: &str = "export interface Setup { title: string, active: bool }
export fn block(name: string = '', active: bool = false, (left: string | right: string)?): Setup => {title: name, active: active}
export fn enable(self: Setup, value: bool, note: string = ''): Setup => self
export fn set(self: Setup, title: string): Setup => self
export fn inspect(self: Setup): string => self.title
export fn create(value: Setup): Setup => value
fn hidden(self: Setup): Setup => self
export fn other(self: string): string => self";

const ROUTES: &str = "export interface Routes { path: string }
export fn block(with: string = ''): Routes => {path: with}
export fn get(self: Routes, path: string): Routes => self
export fn matches(self: Routes): bool => true
export fn handle(self: Routes, value: string): bool => true
export fn finish(self: Routes): bool => false";

struct Project(PathBuf);

impl Project {
    fn new(library: &str) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-block-editor-{}-{:?}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("setup.kscript"), library).unwrap();
        Self(root)
    }

    fn complete(&self, marked: &str) -> Value {
        self.complete_in("main.kscript", marked)
    }

    fn complete_in(&self, file: &str, marked: &str) -> Value {
        let (before, after) = marked.split_once('▏').unwrap();
        fs::write(self.0.join(file), format!("{IMPORT}{before}{after}")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(["complete", file, &(IMPORT.len() + before.len()).to_string()])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].take()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn header_body_and_children_use_their_own_signatures() {
    let p = Project::new(LIB);
    for (source, expected) in [
        ("config(na▏", json!(["name: "])),
        ("config(name: 'x', a▏) {}", json!(["active"])),
        (
            "config(name: 'x', left: 'y') { ▏",
            json!(["active: ", "enable()", "set()"]),
        ),
        (
            "config('x') { active: true, ▏",
            json!(["left: ", "right: "]),
        ),
        ("config { enable(▏", json!(["value", "note: "])),
        ("config { enable(true, ▏", json!(["note: "])),
        ("config { enable(not ▏", json!(["value"])),
        ("config { enable(true); ▏", json!(["enable()", "set()"])),
        ("config { enable(true)\ns▏", json!(["set()"])),
        ("let x = config { enable(true) }\nx.ac▏", json!(["active"])),
        (
            "let x = config(name: 'x') { enable(true) }\nx->ins▏",
            json!(["inspect()"]),
        ),
        ("fn enable(local: string) {}\nenable(▏", json!(["local: "])),
        (
            "fn enable(local: string) {}\nconfig { enable(▏",
            json!(["value", "note: "]),
        ),
        (
            "fn label(prefix: string) {}\nconfig { set(title: label(▏",
            json!(["prefix: "]),
        ),
        ("config.create(▏", json!(["value: "])),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
    let prefix = "config(name: 'é') { ";
    let start = IMPORT.len() + prefix.len();
    assert_eq!(
        p.complete(&format!("{prefix}en▏錯(true) }}")),
        json!({"items":["enable"],"start":start,"end":start+"en錯".len()})
    );
}

#[test]
fn child_suggestions_stop_at_expression_and_statement_boundaries() {
    let p = Project::new(LIB);
    for source in [
        "config { hidden(▏",
        "config { inspect(▏",
        "config { create(▏",
        "config { other(▏",
        "config { name: en▏",
        "config { name: 'en▏",
        "config { // en▏",
        "config { name: { en▏",
        "config { name: 'x', en▏",
        "config { enable(true) en▏ }",
        "config { enable(true), en▏",
        "config { enable(value: en▏",
        "config { enable([1, en▏",
        "if config { en▏",
        "while config { en▏",
        "for x in config { en▏",
        "config\n{ en▏",
        "unknown { en▏",
        "config.block() { en▏",
        "config.block { na▏",
    ] {
        assert_eq!(p.complete(source)["items"], json!([]), "{source}");
    }
}

#[test]
fn handler_scopes_preserve_outer_bindings_and_hide_sibling_locals() {
    let p = Project::new(ROUTES);
    for (source, expected) in [
        ("config(wi▏", json!(["with: "])),
        ("config(with: 'x') { ▏", json!(["get()"])),
        ("config { get(pa▏", json!(["path: "])),
        ("config { get('/') { return 'ok' }\n▏", json!(["get()"])),
        ("config { get('/') { ge▏", json!([])),
        ("config { get('/') => 'one'\nge▏", json!(["get()"])),
        ("let a = @Joan\nconfig { get('/') => a.na▏", json!(["name"])),
        (
            "config { get('/') { let a = @Joan; return a.na▏",
            json!(["name"]),
        ),
        (
            "let a = @Joan\nconfig { get('/') { return a.na▏",
            json!(["name"]),
        ),
        (
            "config { get('/') { let a = @Joan; return a.name }; get('/b') { return a.na▏",
            json!([]),
        ),
        (
            "let result = config { get('/') { return 'ok' } }\nresult.pa▏",
            json!([]),
        ),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
}

#[cfg(feature = "lsp")]
#[test]
fn scoped_navigation_resolves_only_eligible_exports() {
    use std::{io::Write, process::Stdio};
    let project = Project::new(LIB);
    let path = project
        .0
        .to_str()
        .unwrap()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/")
        .replace(' ', "%20");
    let base = format!("file:///{}", path.trim_start_matches('/'));
    let uri = format!("{base}/main.kscript");
    let lib = format!("{base}/setup.kscript");
    let main = format!("{IMPORT}config(name: 'x') {{ enable(true) }}");
    fs::write(project.0.join("main.kscript"), &main).unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["lsp", "--workspace"])
        .arg(&project.0)
        .args(["--env", "dev"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let at =
        |character| json!({"textDocument":{"uri":uri},"position":{"line":1,"character":character}});
    for mut message in [
        json!({"id":0,"method":"initialize","params":{"capabilities":{}}}),
        json!({"method":"initialized","params":{}}),
        json!({"method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":1,"languageId":"kscript","text":main}}}),
        json!({"id":1,"method":"textDocument/definition","params":at(2)}),
        json!({"id":2,"method":"textDocument/definition","params":at(22)}),
        json!({"id":3,"method":"textDocument/references","params":at(22)}),
        json!({"id":4,"method":"textDocument/completion","params":at(22)}),
        json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":format!("{IMPORT}config {{ inspect() }}")} ]}}),
        json!({"id":5,"method":"textDocument/definition","params":at(11)}),
        json!({"id":6,"method":"shutdown"}),
        json!({"method":"exit"}),
    ] {
        message["jsonrpc"] = json!("2.0");
        let body = message.to_string();
        write!(
            server.stdin.as_mut().unwrap(),
            "Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    }
    let output = server.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut bytes = output.stdout.as_slice();
    let mut replies = std::collections::HashMap::new();
    while !bytes.is_empty() {
        let end = bytes.windows(4).position(|s| s == b"\r\n\r\n").unwrap();
        let len: usize = std::str::from_utf8(&bytes[..end])
            .unwrap()
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse()
            .unwrap();
        let (body, rest) = bytes[end + 4..].split_at(len);
        bytes = rest;
        let response: Value = serde_json::from_slice(body).unwrap();
        if let Some(id) = response["id"].as_u64() {
            replies.insert(id, response);
        }
    }
    if replies[&0]["result"]["capabilities"]["definitionProvider"] != true {
        return; // The oldest catalogue only supports completion and diagnostics.
    }
    for id in [1, 2] {
        assert_eq!(replies[&id]["result"]["uri"], lib, "{replies:?}");
        assert_eq!(
            replies[&id]["result"]["range"]["start"],
            json!({"line":id,"character":10})
        );
    }
    assert_eq!(replies[&3]["result"].as_array().unwrap().len(), 2);
    assert_eq!(
        replies[&4]["result"]["items"][0]["textEdit"]["newText"],
        "enable"
    );
    assert_eq!(replies[&5]["result"], Value::Null);
    assert!(replies[&5].get("error").is_none(), "{}", replies[&5]);
}

const BUILDER: &str = "export interface Setup { title: string }
export enum Mode { site, worker }
export enum Format { csv, json }
export const MySql = 'mysql'
export fn block(name: string, parent: map): Setup => {title: name}
export fn run(self: Setup, as: Mode, port: int): Setup => self
export fn provide(self: Setup, services: list): Setup => self
export fn convert(self: string, from: Format, header: bool = false): string => self";

#[test]
fn word_completion() {
    let p = Project::new(BUILDER);
    for (source, expected) in [
        ("'a'->indexOf('x', ▏", json!(["ignoreCase", "last"])),
        ("'a'->indexOf('x', not l▏", json!(["last"])),
        ("'a'->indexOf('x', last: true, ▏", json!(["ignoreCase"])),
        ("'a'->indexOf('x', false, ▏", json!(["last"])),
        ("'a'->indexOf(l▏", json!([])),
        ("'a'->replace('x', i▏", json!([])),
        ("'a'->contains('x', ignoreCase: i▏", json!([])),
        ("let last = false\n'a'->indexOf('x', l▏", json!([])),
        ("let text = ''\ntext->convert(from: c▏", json!(["csv"])),
        ("''->convert(c▏", json!(["csv"])),
        ("''->convert(from: csv, not h▏", json!(["header"])),
        ("''->convert(from: csv, c▏", json!([])),
        ("''->convert(from: [c▏", json!([])),
        ("''->convert(from: {x: c▏", json!([])),
        ("''->convert(header: c▏", json!([])),
        ("let csv = ''\n''->convert(from: c▏", json!([])),
        (
            "enum File { csv, json }\nfn read(as: File) => as\nread(as: j▏",
            json!(["json"]),
        ),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
}

#[test]
fn named_builder_completion_is_scoped() {
    let p = Project::new(BUILDER);
    for (source, expected) in [
        (
            "config local(default) { fn build(item: Se▏",
            json!(["Setup"]),
        ),
        (
            "config local { fn build(item: Setup) => item->ru▏",
            json!(["run()"]),
        ),
        (
            "config local { fn build(item: Setup) => item->run(as: si▏",
            json!(["site"]),
        ),
        (
            "config local { fn build(item: Setup) => item->run(as: site, port: 80)->pr▏",
            json!(["provide()"]),
        ),
        (
            "config local { fn build(item: Setup) => item->provide([My▏",
            json!(["MySql"]),
        ),
        (
            "config local { fn build(item: Setup) => item }\nitem->ru▏",
            json!([]),
        ),
        (
            "config local { fn build(item: Setup) => item }\necho [My▏",
            json!([]),
        ),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
}

#[test]
fn exception_words_respect_clause_and_literal_boundaries() {
    let p = Project::new(BUILDER);
    for (source, expected) in [
        (
            "try {} catch Validation as issue { echo issue.me▏ }",
            json!(["message"]),
        ),
        ("try {} catch issue {}\necho issue.me▏", json!([])),
        ("tr▏", json!(["try"])),
        ("th▏", json!(["throw"])),
        ("try {} ca▏", json!(["catch"])),
        ("try {} catch err wh▏", json!(["when"])),
        ("try {} catch err {} fi▏", json!(["finally"])),
        ("echo 'th▏", json!([])),
        ("// tr▏", json!([])),
        ("echo ```text\nth▏\n```", json!([])),
        ("config.convert(th▏", json!([])),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
}

#[test]
fn named_headers_skip_the_implicit_name_and_offer_literal_choices() {
    let p = Project::new(
        r#"
export enum Mode { readOnly, edit }
export type Storage with [string] { oneOf: ["remote", 'x{danger()}'] }
export interface Model { name: string }
export fn block(name: string, mode: Mode, storage: Storage, audit: bool = false, (id: int | slug: string)?): Model => {name: name}
export fn apply(self: Model): Model => self
"#,
    );
    for (source, expected) in [
        ("config Contact(readO▏", json!(["readOnly"])),
        (
            "config Contact(readOnly, storage: ▏",
            json!([r#""remote""#, r#""x\u007bdanger()}""#]),
        ),
        (
            "config Contact(readOnly, storage: 'remote', not au▏",
            json!(["audit"]),
        ),
        (
            "config Contact(readOnly, storage: 'remote', id: 2, sl▏",
            json!([]),
        ),
        ("config Contact(na▏", json!([])),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
    let answer = p.complete("config Contact(readOnly, storage: ▏");
    let storage = answer["items"][1].as_str().unwrap();
    fs::write(
        p.0.join("main.kscript"),
        format!("{IMPORT}config Contact(readOnly, storage: {storage}) {{ apply() }}"),
    )
    .unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&p.0)
        .env_remove("KSCRIPT_ENV")
        .args(["run", "main.kscript"])
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
}

#[test]
fn group_completion_recovers_partial_statements_without_entering_leaf_handlers() {
    let p = Project::new(&format!(
        "{ROUTES}
export fn section(self: Routes, prefix: string): Routes => self
export fn leaveSection(self: Routes): Routes => self
export fn modifyUse(self: Routes, guard: string): Routes => self"
    ));
    for (source, expected) in [
        ("config { section('/') { ge▏ } }", json!(["get()"])),
        (
            "config { section('/') { section('/api') { ge▏",
            json!(["get()"]),
        ),
        (
            "config { section('/') { section('/api') { get('/', handler)->u▏",
            json!(["use()"]),
        ),
        ("config { section('/') { get('/') { sec▏ } } }", json!([])),
        ("config { section('/')->u▏", json!([])),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
}

#[test]
fn anonymous_blocks_offer_declared_methods() {
    let p = Project::new(
        "export enum Mode { readOnly, edit }
export interface Model { mode: Mode }
export fn block(mode: Mode): Model => {mode: mode}
export fn requiredOnLazyLoad(self: Model): string => ''",
    );
    assert_eq!(
        p.complete("config(readOnly) { fn onL▏")["items"],
        json!(["onLazyLoad()"])
    );
    assert_eq!(
        p.complete("config(readOnly) { ▏")["items"],
        json!(["fn onLazyLoad()"])
    );
}

#[test]
fn deferred_methods_use_the_declared_signature_and_lexical_scope() {
    let p = Project::new(
        "export interface Policy { name: string }
export fn block(name: string): Policy => {name: name}
export fn requiredAllowed(self: Policy, verified: bool): bool => false
export fn optionalAudit(self: Policy, user: string, allowed: bool): bool => allowed",
    );
    for (source, expected) in [
        (
            "export config SignedIn { fn al▏",
            json!(["allowed(verified: bool)"]),
        ),
        (
            "export config SignedIn { fn au▏",
            json!(["audit(user: string, allowed: bool)"]),
        ),
        ("config signedIn { al▏", json!([])),
        (
            "config signedIn { fn al▏(verify: bool) => verify }",
            json!(["allowed"]),
        ),
        (
            "config signedIn { fn allowed(verified: bool) => verified\nfn al▏",
            json!([]),
        ),
        (
            "config SignedIn { fn audit(user: string, allowed: bool) { echo user->upp▏",
            json!(["upper()"]),
        ),
        (
            "config SignedIn { fn allowed(verified: bool) { echo self.na▏",
            json!(["name"]),
        ),
        (
            "config SignedIn { fn allowed(verified: bool) => verified }\necho SignedIn->al▏",
            json!(["allowed()"]),
        ),
        (
            "config SignedIn { fn allowed(verified: bool) => verified }\necho SignedIn->req▏",
            json!([]),
        ),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
    fs::write(
        p.0.join("policies.kscript"),
        format!("{IMPORT}export config SignedIn {{ fn allowed(verified: bool) => verified }}"),
    )
    .unwrap();
    let prefix =
        "import './policies.kscript' as policies\nlet guard = policies.SignedIn()\necho guard->";
    assert_eq!(
        p.complete(&format!("{prefix}al▏"))["items"],
        json!(["allowed()"])
    );
    assert_eq!(
        p.complete(&format!("{prefix}allowed(ver▏"))["items"],
        json!(["verified"])
    );
}

#[test]
fn deferred_signatures_use_visible_imports_and_respect_naming() {
    let p = Project::new(
        "import './types.kscript' as http
export interface Policy { name: string }
export fn block(name: string, enabled: bool = true): Policy => {name: name}
export fn requiredAllowed(self: Policy, request: http.Request): bool => false
export fn optionalCompare(self: Policy, other: Policy): bool => true",
    );
    fs::write(
        p.0.join("types.kscript"),
        "export interface Request { path: string }",
    )
    .unwrap();
    for (source, expected) in [
        ("config signedIn(en▏", json!(["enabled"])),
        ("config SignedIn { fn al▏", json!([])),
        (
            "config SignedIn { fn com▏",
            json!(["compare(other: config.Policy)"]),
        ),
        (
            "import './types.kscript' as web\nexport config SignedIn { fn al▏",
            json!(["allowed(request: web.Request)"]),
        ),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
    let anonymous = Project::new(ROUTES);
    assert_eq!(anonymous.complete("config api { ge▏")["items"], json!([]));
}

#[test]
fn assertions_complete_only_in_test_statements() {
    let p = Project::new(LIB);
    for (source, expected) in [
        ("ass▏", json!(["assert()"])),
        ("fn testOne() { ass▏ }", json!(["assert()"])),
        ("fn testOne() { ass▏ert(true) }", json!(["assert"])),
        ("// ass▏", json!([])),
        ("echo 'ass▏'", json!([])),
        ("config.ass▏", json!([])),
    ] {
        assert_eq!(
            p.complete_in("unit.test.kscript", source)["items"],
            expected,
            "{source}"
        );
        assert_eq!(p.complete(source)["items"], json!([]), "{source}");
    }
}
