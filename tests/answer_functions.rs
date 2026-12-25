//! `after:` hands an answer to functions of the application before the
//! library sends it, and `to:` beside `use:` names a route by its function.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

// A routes library without a host. `want.kscript` holds the path of the
// request, and `send` echoes the answer.
const LIB: &str = r#"import "./want.kscript" as wanted
export interface Request { path: string }
export interface Answer { status: int, text: string }
export interface State { request: Request, prefix: string, selected: bool, status: int, to?: string }
fn with(self: State, key: string, value: any): map => self->set(key, value)
export fn block(): State => {request: {path: wanted.path()}, prefix: "", selected: false, status: 200}
export fn group(self: State, prefix: string, anySite: bool = false): State => self.selected ? self : with(self, "prefix", prefix == "/" ? "" : prefix)
export fn leaveGroup(self: State): State => self.selected ? self : with(self, "prefix", "")
export fn get(self: State, path: string): State => not self.selected and self.prefix + path == self.request.path ? with(self, "selected", true) : self
export fn post(self: State, path: string): State => self
export fn matches(self: State): bool => self.selected and self.status == 200
export fn settled(self: State): bool => self.selected and self.status != 200
export fn request(self: State): Request => self.request
export fn guardUse(self: State, allowed: bool, failure: int = 403, to?: string, back: bool = true): State {
    if allowed or not matches(self) { return self }
    return with(with(self, "status", failure), "to", to == null ? null : "{to}:{back}")
}
export fn handle(self: State, value: Answer): Answer => value
export fn handleText(self: State, value: string): Answer => {status: 200, text: value}
export fn finish(self: State): Answer => {status: self.selected ? self.status : 404, text: self.to ?? "none"}
export fn fail(self: State, err: map): Answer => {status: 500, text: err.type}
export fn send(self: State, answer: Answer): string {
    echo "{answer.status} {answer.text}"
    return answer.text
}
"#;

const TOP: &str = r#"import "./lib.kscript" as web
fn stamp(request: web.Request, answer: web.Answer): web.Answer => {status: answer.status, text: answer.text + " stamp"}
fn first(request: web.Request, answer: web.Answer): web.Answer => {status: answer.status, text: answer.text + " first"}
fn path(request: web.Request, answer: web.Answer): web.Answer => {status: answer.status, text: answer.text + " " + request.path}
fn home(): string => "home"
fn signIn(): string => "sign"
fn boom(): string { throw NotFound "x" }
fn no(): bool => false
fn yes(): bool => true
fn throws(): bool { throw NotFound "x" }
"#;

const ROUTES: &str = r#"web(after: stamp) {
    get("/", home)
    get("/own", home)->after(first)->after([path, first])
    get("/sign", signIn)->use(no, to: home)
    group("/area", after: [first, path]) {
        get("/text", home)
        get("/own", home)->after(path)
        get("/boom", boom)
        get("/guard", home)->use(throws)
        get("/shut", home)->use(no)->after(path)
        get("/in", boom)->use(no, to: signIn)
    }
    group("/later", after: first) { get("/text", home) }
    group("/closed", use: no, to: signIn, after: path) { get("/x", boom) }
}
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let name = format!("ks-answers-{name}-{}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let p = Self(root);
        p.put("lib.kscript", LIB);
        p.want("/");
        p
    }

    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }

    fn want(&self, path: &str) {
        let source = format!("export fn path(): string => \"{path}\"\n");
        self.put("want.kscript", &source);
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

    fn answers(&self, wanted: &[(&str, &str)]) {
        for (path, text) in wanted {
            self.want(path);
            let (code, data) = self.run(&["run", "main.kscript"]);
            assert_eq!(code, Some(0), "{path} {data}");
            assert_eq!(data["result"]["output"], *text, "{path}");
        }
    }

    // The first diagnostic has this code and covers `offending`.
    fn reject(&self, routes: &str, code: &str, offending: &str) {
        let source = format!("{TOP}{routes}");
        self.put("main.kscript", &source);
        let (status, data) = self.run(&["check", "main.kscript"]);
        assert_eq!(status, Some(3), "{routes} {data}");
        let found = &data["diagnostics"][0];
        assert_eq!(found["code"], code, "{routes} {data}");
        let start = source.rfind(offending).unwrap();
        assert_eq!(found["start"], start, "{routes} {data}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_answer_passes_the_functions_of_its_route_first() {
    let p = Project::new("order");
    p.put("main.kscript", &format!("{TOP}{ROUTES}"));
    p.answers(&[
        ("/", "200 home stamp"),
        ("/none", "404 none stamp"),
        ("/own", "200 home first /own first stamp"),
        ("/area/text", "200 home first /area/text stamp"),
        ("/area/own", "200 home /area/own first /area/own stamp"),
        ("/area/boom", "500 NotFound first /area/boom stamp"),
        ("/area/guard", "500 NotFound first /area/guard stamp"),
        ("/area/shut", "403 none /area/shut first /area/shut stamp"),
        ("/area/none", "404 none stamp"),
        ("/later/text", "200 home first stamp"),
        // The path of the route, and whether it takes a way back.
        ("/area/in", "403 /sign:true first /area/in stamp"),
        ("/closed/x", "403 /sign:true /closed/x stamp"),
        ("/sign", "403 /:false stamp"),
    ]);
    p.want("/area/own");
    let (code, data) = p.run(&["build", "main.kscript", "--out", "site"]);
    assert_eq!(code, Some(0), "{data}");
    let built = Command::new(p.0.join("site")).output().unwrap();
    let text = String::from_utf8(built.stdout).unwrap();
    assert_eq!(text.trim(), "200 home /area/own first /area/own stamp");
}

// Both send to each other, so the page with the form is the one to sign in at.
#[test]
fn an_account_page_and_a_sign_in_page_send_to_each_other() {
    let p = Project::new("pair");
    let routes = r#"web {
    get("/me", home)->use(no, to: signIn)
    get("/sign", signIn)->use(no, to: home)
    post("/sign", boom)
}
"#;
    p.put("main.kscript", &format!("{TOP}{routes}"));
    p.answers(&[("/me", "403 /sign:true"), ("/sign", "403 /me:false")]);
    let said = routes.replace("to: signIn", "to: signIn, back: false");
    p.put("main.kscript", &format!("{TOP}{said}"));
    p.answers(&[("/me", "403 /sign:false")]);
}

#[test]
fn a_bootstrap_takes_functions_and_guards_for_every_route() {
    let p = Project::new("bootstrap");
    let part =
        |own: &str| format!("import \"./lib.kscript\" as web\nfn show(): string => \"{own}\"\n");
    p.put(
        "a.kscript",
        &format!("{}web {{ get(\"/a\", show) }}\n", part("a")),
    );
    p.put(
        "b.kscript",
        &format!("{}web {{ get(\"/b\", show) }}\n", part("b")),
    );
    let blocks = "bootstrap(after: stamp, use: yes) {\n    routes(\"a.kscript\")\n    routes(\"b.kscript\", prefix: \"/api\", after: [first, path])\n}\n";
    p.put("main.kscript", &format!("{TOP}{blocks}"));
    p.answers(&[
        ("/a", "200 a stamp"),
        ("/api/b", "200 b first /api/b stamp"),
        ("/none", "404 none stamp"),
    ]);
    p.put(
        "main.kscript",
        &format!("{TOP}{}", blocks.replace("use: yes", "use: no")),
    );
    p.answers(&[("/a", "403 none stamp"), ("/none", "404 none stamp")]);
    for bad in ["bootstrap(stamp)", "bootstrap(prefix: \"/x\")"] {
        let source = blocks.replace("bootstrap(after: stamp, use: yes)", bad);
        p.reject(&source, "KS_BOOTSTRAP", "bootstrap");
    }
}

#[test]
fn a_wrong_function_or_target_is_refused_at_its_name() {
    let p = Project::new("refused");
    for (routes, code, at) in [
        (
            "web(after: home) { get(\"/\", home) }",
            "KS_TYPE",
            "home) { get",
        ),
        ("web { get(\"/\", home)->after(no) }", "KS_TYPE", "no) }"),
        (
            "web(after: [stamp, 4]) { get(\"/\", home) }",
            "KS_TYPE",
            "4]",
        ),
        (
            "web { group(\"/a\", after: missing) { get(\"/\", home) } }",
            "KS_CALL",
            "missing",
        ),
        ("web { get(\"/\", home)->after() }", "KS_MISSING", "after()"),
        (
            "web { group(\"/a\", after: stamp, after: first) { get(\"/\", home) } }",
            "KS_DUPLICATE",
            "after: first",
        ),
        (
            "web { group(\"/a\", to: home) { get(\"/\", home) } }",
            "KS_LABEL",
            "to: home",
        ),
        (
            "web { get(\"/a\", home)->use(no, to: boom) }",
            "KS_ROUTE_PARAM",
            "boom",
        ),
        (
            "web { get(\"/a\", home)->use(no, to: \"/x\") }",
            "KS_ROUTE_PARAM",
            "\"/x\"",
        ),
        (
            "web { group(\"/a\", use: no, to: signIn) { get(\"/s\", signIn) } }",
            "KS_ROUTE_PARAM",
            "signIn) { get",
        ),
        (
            "web { get(\"/s\", signIn)->use(no, to: signIn) }",
            "KS_ROUTE_PARAM",
            "signIn) }",
        ),
        (
            "web { get(\"/s/:id\", signIn)\n get(\"/a\", home)->use(no, to: signIn) }",
            "KS_LABEL",
            "signIn) }",
        ),
    ] {
        p.reject(routes, code, at);
    }
}
