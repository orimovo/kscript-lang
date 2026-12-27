use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const IMPORT: &str = "import 'acme/http' as api\n";
const LIBRARY: &str = "
    export interface Request { path: string, status: int }
    export enum Method { GET, POST }
    export type Id with [int] { min: 1 }
    export fn request(): Request => { path: '/', status: 200 }
    interface Secret { token: string }
    enum Hidden { INTERNAL }
    type Private with [handle] { min: 2 }
    fn hidden(): Secret => { token: 'x' }
";

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-contract-completion-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("http")).unwrap();
        let p = Self(root);
        p.write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/http":{"path":"http","labels":["web"]}}}"#,
        );
        p.write("http/kscript.json", r#"{"schemaVersion":1,"kind":"library","name":"acme/http","version":"1.0.0","exports":{".":"index.kscript"}}"#);
        p.write("http/index.kscript", LIBRARY);
        p
    }

    fn write(&self, file: &str, source: &str) {
        fs::write(self.0.join(file), source).unwrap();
    }

    fn invoke(&self, args: &[&str]) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join(".kscript"))
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"].take()
    }

    fn complete(&self, marked: &str) -> Value {
        let (before, after) = marked.split_once('▏').unwrap();
        self.write("main.kscript", &format!("{IMPORT}{before}{after}"));
        self.invoke(&[
            "complete",
            "main.kscript",
            &(IMPORT.len() + before.len()).to_string(),
        ])
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn distinguish_type_annotations_from_value_expressions_in_unfinished_code() {
    let p = Project::new();
    let types = json!(["Request", "Method", "Id"]);
    for source in [
        "let r: api.▏",
        "fn f(r: api.▏",
        "fn f(r?: api.▏",
        "fn f(): api.▏",
        "fn f() -> api.▏",
        "fn f() { if true { var r: api.▏",
        "interface Envelope { msg: api.▏",
    ] {
        assert_eq!(p.complete(source)["items"], types, "{source}");
    }
    for source in [
        "echo api.▏",
        "echo { msg: api.▏",
        "send(msg: api.▏",
        "echo true ? 0 : api.▏",
    ] {
        assert_eq!(
            p.complete(source)["items"],
            json!(["Method", "request()"]),
            "{source}"
        );
    }
}

#[test]
fn suggest_type_names_and_qualifiers_only_in_annotations() {
    let p = Project::new();
    for (source, expected) in [
        ("let r: ap▏", json!(["api."])),
        ("fn f(r: a▏pi.Request) {}", json!(["api"])),
        ("enum Action { GET }\nfn f() -> Ac▏", json!(["Action"])),
        ("send(msg: ap▏", json!([])),
        ("echo { msg: ap▏", json!([])),
        ("echo true ? 0 : ap▏", json!([])),
    ] {
        assert_eq!(p.complete(source)["items"], expected, "{source}");
    }
}

#[test]
fn interface_fields_follow_binding_scope_and_declared_result_types() {
    let p = Project::new();
    for source in [
        "let r: api.Request = api.request(); echo r.▏",
        "fn f(r: api.Request) { if true { return r.▏",
        "fn f(r?: api.Request) => r?.▏",
        "fn f(r: api.Request?) => r?.▏",
        "fn f(r: api.Request) { let copy = r; echo copy.▏",
        "let r = api.request(); echo r.▏",
        "fn make(): api.Request => api.request()\nlet r = make(); echo r.▏",
    ] {
        assert_eq!(
            p.complete(source)["items"],
            json!(["path", "status"]),
            "{source}"
        );
    }
    for (source, items) in [
        ("fn f(id: api.Id) => id->ab▏", json!(["abs()"])),
        ("fn f(m: api.Method) => m->upp▏", json!(["upper()"])),
        (
            "fn f(r: api.Request) { if true { let r = @Joan; echo r.▏",
            json!(["name"]),
        ),
        (
            "interface Request { local: int }\nfn f(r: Request) => r.▏",
            json!(["local"]),
        ),
        (
            "enum Method { LOCAL }\necho Method.▏",
            json!(["LOCAL", "values"]),
        ),
        (
            "enum Method { LOCAL }\necho api.Method.▏",
            json!(["GET", "POST", "values"]),
        ),
    ] {
        assert_eq!(p.complete(source)["items"], items, "{source}");
    }
}

#[test]
fn replace_only_the_whole_member_under_the_caret_in_utf8() {
    let p = Project::new();
    for (prefix, word, tail, expected) in [
        (
            "// 🧭\r\nlet r: api.",
            "Re▏錯",
            " = api.request()",
            "Request",
        ),
        ("fn f(名: api.Request) => 名.", "pa▏錯", "", "path"),
        ("// π\necho api.Method.", "PO▏錯", "", "POST"),
    ] {
        let start = IMPORT.len() + prefix.len();
        let end = start + word.replace('▏', "").len();
        assert_eq!(
            p.complete(&format!("{prefix}{word}{tail}")),
            json!({"start":start,"end":end,"items":[expected]})
        );
    }
}

#[test]
fn hidden_invalid_and_unrelated_receivers_supply_no_members() {
    let p = Project::new();
    for source in [
        "let r: api.Se▏",
        "fn f(r: api.Secret) => r.▏",
        "fn f(r: api.Private) => r.▏",
        "fn f(r?: api.Request) => r.▏",
        "fn f(r: api.Request?) => r.▏",
        "fn f(r: api.Request) => r->pa▏",
        "fn f(r: api.Request) => r.status.▏",
        "echo api.Hidden.▏",
        "echo api.Method?.▏",
        "echo other.api.Method.▏",
        "echo unknown.Method.▏",
        "echo Method.▏",
        "// api.Method.▏",
        "echo 'api.Method.▏'",
    ] {
        assert_eq!(p.complete(source)["items"], json!([]), "{source}");
    }
    // A type is no value. All it offers is to read a form.
    let read = p.complete("echo api.Request.▏");
    assert_eq!(read["items"], json!(["fromForm()"]));
    p.write(
        "http/index.kscript",
        "export interface Bad { field: Unknown }",
    );
    assert_eq!(p.complete("let r: api.▏")["items"], json!([]));
}

#[test]
fn stale_locks_and_omitted_dependencies_hide_only_imported_contracts() {
    let p = Project::new();
    crate::support::installed(&p.0);
    p.write("main.kscript", &format!("{IMPORT}echo api.Method.GET"));
    p.invoke(&["lock", "main.kscript"]);
    assert_eq!(
        p.complete("echo api.Method.▏")["items"],
        json!(["GET", "POST", "values"])
    );
    let hidden = || {
        for source in [
            "let r: api.▏",
            "fn f(r: api.Request) => r.▏",
            "let r = api.request(); echo r.▏",
            "echo api.Method.▏",
        ] {
            assert_eq!(p.complete(source)["items"], json!([]), "{source}");
        }
        assert_eq!(
            p.complete("enum Method { LOCAL }\necho Method.▏")["items"],
            json!(["LOCAL", "values"])
        );
    };
    p.write("http/index.kscript", &format!("{LIBRARY}\n// drift"));
    hidden();
    p.write("http/index.kscript", LIBRARY);
    p.invoke(&["lib", "get", "--omit=web"]);
    hidden();
}

#[test]
fn a_missing_member_preserves_imports_after_the_caret_for_lock_validation() {
    let p = Project::new();
    let tail = "\nimport './other.kscript' as other";
    p.write("other.kscript", "export enum Code { OK }");
    p.write(
        "main.kscript",
        &format!("{IMPORT}echo api.Method.GET{tail}"),
    );
    p.invoke(&["lock", "main.kscript"]);
    let source = format!("echo api.Method.▏{tail}");
    assert_eq!(
        p.complete(&source)["items"],
        json!(["GET", "POST", "values"])
    );
    // An edit to the application's own module needs no lock refresh.
    p.write("other.kscript", "export enum Code { CHANGED }");
    assert_eq!(
        p.complete(&source)["items"],
        json!(["GET", "POST", "values"])
    );
}
