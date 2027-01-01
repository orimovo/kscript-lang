use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const IMPORT: &str = "import './service.kscript' as api\n";
const SERVICE: &str = r#"
export interface Request { method: Method, path: string, status: Status }
export enum Method { GET, HEAD, POST }
export type Status with [int] { min: 100, max: 599 }
enum Private { Secret }
interface Hidden { password: string }
type Local with [string] {}
export fn relay(request: Request): Request => request
export fn method(value: Method = Method.GET): Method => value
export fn status(value: Status): Status => value
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(body: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-contracts-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), format!("{IMPORT}{body}")).unwrap();
        fs::write(dir.join("service.kscript"), SERVICE).unwrap();
        Self(dir)
    }

    fn invoke(&self, command: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(command)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            json["result"].take()
        } else {
            json["diagnostics"][0].take()
        }
    }

    fn parity(&self, expected: Result<&str, &str>) {
        self.invoke("check", &[], 0);
        let status = if expected.is_ok() { 0 } else { 3 };
        let vm = self.invoke("run", &[], status);
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        let native = Command::new(binary).output().unwrap();
        assert_eq!(native.status.code(), Some(status), "{native:?}");
        match expected {
            Ok(text) => {
                assert_eq!(vm["output"], text);
                assert_eq!(native.stdout, format!("{text}\n").as_bytes());
            }
            Err(code) => {
                assert_eq!(vm["code"], code, "{vm}");
                let stderr = String::from_utf8(native.stderr).unwrap();
                assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
            }
        }
    }

    fn checks(&self) -> usize {
        let code = self.invoke("bytecode", &[], 0);
        code["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|body| body["instructions"].as_array().unwrap())
            // A check of a declared result is a `Boundary`, which a caller can
            // catch: the same check by another instruction.
            .filter(|op| {
                let op = op["op"].as_str().unwrap();
                op.starts_with("Refine(") || op.starts_with("Boundary(")
            })
            .count()
    }
}

#[test]
fn checked_literals_and_returned_fields_keep_their_module_identity() {
    let app = Project::new(
        r#"
const send = api.Method.POST
fn retry(r: api.Request): api.Request => api.relay(r)
let status: api.Status = 201
let req: api.Request = {method: send, path: '/users', status: status}
let reply = retry(req)
let raw: map = reply
let method: string = api.method(reply.method)
echo "{method->lower()} {reply.path} {api.status(reply.status)}"
let Method = {GET: 'HEAD'}
echo api.method()
echo api.relay({path: '/', method: 'HEAD', status: 204}).method.length
"#,
    );
    assert_eq!(app.checks(), 0);
    app.parity(Ok("post /users 201\nGET\n4"));
}

#[test]
fn dynamic_maps_are_normalized_once_without_mutating_the_input() {
    let app = Project::new(
        r#"
interface Envelope { request: api.Request, items: list<string>, email: email, next: Envelope? }
fn accept(data: any): Envelope => data
let raw = {request: {method: 'GET', path: '/', status: 200}, items: ['a','b'], email: 'Joan@EXAMPLE.COM', next: null}
let data: Envelope = accept(raw)
echo api.relay(data.request).method
echo data.email.domain
echo data.items->join('-')
echo data.next?.email?.domain
echo raw.email
"#,
    );
    assert_eq!(app.checks(), 1);
    app.parity(Ok("GET\nexample.com\na-b\nnull\nJoan@EXAMPLE.COM"));
}

#[test]
fn bad_literals_and_unknown_members_fail_at_the_source_bytes() {
    for (body, code, bad) in [
        ("echo api.Method.PUT", "KS_ENUM", "PUT"),
        ("let m: api.Method = 'get'", "KS_ENUM", "'get'"),
        ("echo api.method('TRACE')", "KS_ENUM", "'TRACE'"),
        (
            "enum Other { TRACE }\necho api.method(Other.TRACE)",
            "KS_ENUM",
            "Other.TRACE",
        ),
        (
            "fn matchMethod(m?: api.Method = 'POST'): api.Method => m\necho matchMethod(null)",
            "KS_TYPE",
            "null",
        ),
        ("let n: api.Status = 600", "KS_REFINEMENT", "600"),
        (
            "let req: api.Request = {method: 'GET'}",
            "KS_FIELD",
            "{method: 'GET'}",
        ),
        (
            "echo api.relay({method:'X', status:200, path:'/'})",
            "KS_ENUM",
            "'X'",
        ),
        (
            "fn make(): api.Request => {method: 'GET', status: 99, path:'/'}",
            "KS_REFINEMENT",
            "99",
        ),
        (
            "let r: api.Request = {method:'HEAD', status:200, path:42}",
            "KS_TYPE",
            "42",
        ),
        ("fn read(r: api.Request) => r.methd", "KS_FIELD", "methd"),
        (
            "fn read(r: api.Request) => api.relay(r).headers",
            "KS_FIELD",
            "headers",
        ),
        (
            "fn read(r: api.Request) => r.status.name",
            "KS_FIELD",
            "name",
        ),
        ("fn read(r: api.Request) => r.method.bad", "KS_FIELD", "bad"),
        (
            "fn read(r: api.Request?) => r.path",
            "KS_NULLABLE",
            "r.path",
        ),
    ] {
        let body = format!("// 🧭\n{body}");
        let diagnostic = Project::new(&body).invoke("check", &[], 1);
        let start = IMPORT.len() + body.rfind(bad).unwrap();
        assert_eq!(diagnostic["code"], code, "{body}: {diagnostic}");
        assert_eq!(diagnostic["start"], start, "{body}: {diagnostic}");
        assert_eq!(diagnostic["end"], start + bad.len(), "{body}: {diagnostic}");
    }
}

#[test]
fn runtime_failures_point_at_the_untrusted_argument() {
    let body =
        "let input = {path: '/', method: 'UNKNOWN', status: 200}\n// π\necho api.relay(input)";
    let diagnostic = Project::new(body).invoke("run", &[], 3);
    let start = IMPORT.len() + body.rfind("input").unwrap();
    assert_eq!(diagnostic["code"], "KS_ENUM");
    assert_eq!(diagnostic["start"], start);
    assert_eq!(diagnostic["end"], start + "input".len());
}

#[test]
fn dynamic_inputs_and_updated_maps_are_checked_at_the_boundary() {
    for (body, code) in [
        ("let m = 'PUT'\necho api.method(m)", "KS_ENUM"),
        (
            "let raw = {path:'/', status:200}\necho api.relay(raw)",
            "KS_FIELD",
        ),
        (
            "let raw = {method:'HEAD', path:false, status:200}\necho api.relay(raw)",
            "KS_TYPE",
        ),
        (
            "let raw = {method:'BAD', path:'/', status:200}\necho api.relay(raw)",
            "KS_ENUM",
        ),
        (
            "let req: api.Request = {method:'POST', path:'/', status:200}\necho api.relay(req->set('status', 20))",
            "KS_REFINEMENT",
        ),
        (
            "enum Method { OTHER }\nlet m = Method.OTHER\necho api.method(m)",
            "KS_ENUM",
        ),
    ] {
        Project::new(body).parity(Err(code));
    }
}

#[test]
fn reject_private_unqualified_and_unknown_type_names_even_in_unused_signatures() {
    for body in [
        "let id: api.Local = 'x'",
        "fn read(m: api.Private) => m",
        "fn read(): api.Hidden => {}",
        "interface A { m: api.NoSuchType }",
        "interface A { m: api.Private }",
        "fn read(m: Method) => m",
        "fn read(m: list<api.Private>) => m",
        "fn read(m: list<api.Hidden>) => m",
        "fn read(m: api.Request|string) => m",
        "type Empty with [enum] {}",
        "type Empty with [interface] {}",
    ] {
        let diagnostic = Project::new(body).invoke("check", &[], 1);
        assert_eq!(diagnostic["code"], "KS_TYPE", "{body}: {diagnostic}");
    }
    let diagnostic = Project::new("echo api.Private.Secret").invoke("check", &[], 1);
    assert_eq!(diagnostic["code"], "KS_PRIVATE");
}

#[test]
fn invalid_producer_values_report_the_declaration_file() {
    let app = Project::new("echo api.method()");
    for (declaration, code, bad) in [
        (
            "export fn choose(m: Method = Method.PATCH) => m",
            "KS_ENUM",
            "PATCH",
        ),
        (
            "export fn bad(): Request => {method:'POST', path: 2, status: 200}",
            "KS_TYPE",
            "2",
        ),
    ] {
        let source = format!("{SERVICE}{declaration}");
        fs::write(app.0.join("service.kscript"), &source).unwrap();
        let diagnostic = app.invoke("check", &[], 1);
        assert_eq!(diagnostic["code"], code);
        assert!(
            diagnostic["file"]
                .as_str()
                .unwrap()
                .ends_with("service.kscript")
        );
        let start = diagnostic["start"].as_u64().unwrap() as usize;
        let end = diagnostic["end"].as_u64().unwrap() as usize;
        assert_eq!(&source[start..end], bad);
    }
}

#[test]
fn description_and_bytecode_expose_public_source_names() {
    let app = Project::new("echo api.Method.GET");
    let desc = app.invoke("describe", &[], 0);
    assert_eq!(desc["types"], app.invoke("bytecode", &[], 0)["types"]);
    let find = |name: &str| {
        desc["types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()
    };
    assert_eq!(find("Method")["members"], json!(["GET", "HEAD", "POST"]));
    assert_eq!(find("Method")["exported"], true);
    assert_eq!(
        find("Request")["fields"],
        json!({"method":"Method","path":"string","status":"Status"})
    );
    assert_eq!(find("Status")["min"], 100);
    assert_eq!(find("Hidden")["exported"], false);
}

#[test]
fn an_exported_typed_block_exports_its_record_type_and_field_enum() {
    let app = Project::new(
        r#"
import './models.kscript' as models
fn show(book: models.Book): string => "{book.id}:{book.title}"
fn column(c: models.Book.Field): string => c
echo show({id: 7, title: 'Dune'})
echo column(title)
echo models.Book().table
let wrong: models.Book = api.relay({method: 'GET', path: '/', status: 200})
"#,
    );
    fs::write(
        app.0.join("orm.kscript"),
        r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string, columns: map }
export fn block(name: string, table: string): Model => {table: table, columns: {}}
export fn field(self: Model, name: string, type: FieldType): Model => {table: self.table, columns: self.columns->set(name, type)}
"#,
    )
    .unwrap();
    fs::write(
        app.0.join("models.kscript"),
        "import './orm.kscript' as model\nexport model Book(table: 'books') { id: int, title: string }\n",
    )
    .unwrap();
    // A dynamic value crossing the declared record is checked on both backends.
    app.parity(Err("KS_FIELD"));
    let source = fs::read_to_string(app.0.join("main.kscript")).unwrap();
    let valid = source.replace("let wrong", "// let wrong");
    fs::write(app.0.join("main.kscript"), &valid).unwrap();
    fs::remove_file(app.0.join(format!("app{}", std::env::consts::EXE_SUFFIX))).unwrap();
    app.parity(Ok("7:Dune\ntitle\nbooks"));
}
