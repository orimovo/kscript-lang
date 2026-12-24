//! F22: handlers and guards declare only what they use. The compiler supplies
//! each parameter by its kind: the raw request, a provider type from an
//! imported library, a validated body, path text or a model. The declared
//! result picks the reply hook. Run on the VM and as a standalone program.
// The resolver is a `host` feature, like the other block-library hooks.
#![cfg(feature = "host")]
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const HTTP: &str = r#"
export interface Request { path: string, token: string }
"#;

const AUTH: &str = r#"import './http.kscript' as http
export interface User { id: int, name: string }
export fn provide(request: http.Request): User? {
    if request.token == "ann" => return {id: 1, name: "ann"}
    if request.token == "bob" => return {id: 2, name: "bob"}
    return null
}
"#;

const ROUTES: &str = r#"import './http.kscript' as http
export interface State { path: string, url: string, token: string, body: map?, values: map, denied: int }
export interface Redirect { location: string }
export interface Context { path: string }
export fn block(url: string, token: string, body: map?, values: map): State {
    return {path: "", url: url, token: token, body: body, values: values, denied: 0}
}
export fn get(self: State, path: string): State => {path: path, url: self.url, token: self.token, body: self.body, values: self.values, denied: self.denied}
export fn post(self: State, path: string): State => get(self, path)
export fn matches(self: State): bool => self.path == self.url and self.denied == 0
export fn request(self: State): http.Request => {path: self.path, token: self.token}
export fn input(self: State): map? => self.body
export fn param(self: State, name: string): string? => name in self.values ? self.values[name] : null
export fn pathParam(self: State, name: string): string? => self.path->contains(":" + name) ? param(self, name) : null
export fn reject(self: State, name: string): string => "reject " + name
export fn unauthorized(self: State, name: string): string => "401 " + name
export fn invalid(self: State, err: map): string => "422 " + err.path
export fn guardCan(self: State, allowed: bool, failure: int = 403): State {
    if allowed or not matches(self) { return self }
    return {path: self.path, url: self.url, token: self.token, body: self.body, values: self.values, denied: failure}
}
export fn handle(self: State, value: string): string => value
export fn handleRedirect(self: State, value: Redirect): string => "303 " + value.location
export fn handleJson(self: State, value: any): string => "json"
export fn finish(self: State): string => self.denied > 0 ? "denied {self.denied}" : "miss"
export fn fail(self: State, err: map): string => "fail " + err.type
"#;

const APP: &str = r#"import './http.kscript' as http
import './auth.kscript' as auth
import './routes.kscript' as routes
interface NewBook { title: string, pages: int }
interface Book { id: int, title: string }
fn raw(request: http.Request): string => "path " + request.path
fn who(user: auth.User): string => "user " + user.name
fn maybe(user: auth.User?): string => "maybe " + (user?.name ?? "-")
fn store(user: auth.User, input: NewBook): string => user.name + " " + input.title + " " + input.pages->toString()
fn page(page: int = 1): string => "page " + page->toString()
fn show(id: int): Book => {id: id, title: "t"}
fn all(): list => [{id: 1, title: "a"}]
fn go(): routes.Redirect => {location: "/books/7"}
fn text(): string => "plain"
fn owns(user: auth.User): bool => user.name == "ann"
fn edit(user: auth.User, id: int): string => "edit " + id->toString() + " by " + user.name
fn serve(url: string, token: string, body: map?, values: map): string {
    return routes(url, token, body, values) {
        get("/raw", raw)
        get("/who", who)
        get("/maybe", maybe)
        post("/books", store)
        get("/page", page)
        get("/books/:id", show)
        get("/all", all)
        get("/go", go)
        get("/text", text)
        post("/edit/:id", edit)->can(owns)
    }
}
echo serve("/raw", "", null, {})
echo serve("/who", "ann", null, {})
echo serve("/who", "", null, {})
echo serve("/maybe", "", null, {})
echo serve("/maybe", "bob", null, {})
echo serve("/books", "ann", {title: "Go", pages: 3}, {})
echo serve("/books", "ann", {title: "Go"}, {})
echo serve("/books", "ann", {title: "Go", pages: "x"}, {})
echo serve("/books", "ann", {title: "Go", pages: "4"}, {})
echo serve("/books", "ann", {title: "Go", pages: "007"}, {})
echo serve("/books", "ann", null, {})
echo serve("/books", "", {title: "Go", pages: 3}, {})
echo serve("/page", "", null, {})
echo serve("/page", "", null, {page: "4"})
echo serve("/page", "", null, {page: "zz"})
echo serve("/books/:id", "", null, {id: "7"})
echo serve("/books/:id", "", null, {id: "q"})
echo serve("/all", "", null, {})
echo serve("/go", "", null, {})
echo serve("/text", "", null, {})
echo serve("/edit/:id", "ann", null, {id: "3"})
echo serve("/edit/:id", "bob", null, {id: "3"})
echo serve("/edit/:id", "", null, {id: "3"})"#;

const EXPECTED: &str = "path /raw\nuser ann\n401 user\nmaybe -\nmaybe bob\nann Go 3\n422 pages\n422 pages\nann Go 4\n422 pages\n\
reject body\n401 user\npage 1\npage 4\nreject page\njson\nreject id\n\
json\n303 /books/7\nplain\nedit 3 by ann\ndenied 403\n401 user";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-inject-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("http.kscript", HTTP);
        p.put("auth.kscript", AUTH);
        p.put("routes.kscript", ROUTES);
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
    fn reject(&self, source: &str, code: &str, offending: &str) {
        self.put("main.test.kscript", source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{data}");
        let d = &data["diagnostics"][0];
        assert_eq!(d["code"], code, "{data}");
        let start = source.rfind(offending).unwrap();
        assert_eq!(d["start"], start, "{data}");
        assert_eq!(d["end"], start + offending.len(), "{data}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn parameters_are_supplied_by_kind_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", APP);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("inject{}", std::env::consts::EXE_SUFFIX);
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

// Plan step 06a-codec: a typed body reads nested tagged enums from their
// wire shape, and a bad one is a 422 like any other field.
const TAGGED_APP: &str = r##"import './http.kscript' as http
import './routes.kscript' as routes
enum Role { admin(id: int), guest }
interface NewUser { name: string, role: Role }
fn describe(role: Role): string => match role { Role.admin(i) => "admin" + i->toString(), _ => "guest" }
fn add(input: NewUser): string => input.name + " " + describe(input.role)
fn serve(body: map?): string {
    return routes("/users", "", body, {}) { post("/users", add) }
}
fn wire(text: string): any => text->parseJson()
echo serve({name: "a", role: wire('{"#tag":"admin","id":5}')})
echo serve({name: "b", role: wire('{"#tag":"guest"}')})
echo serve({name: "c", role: "admin"})
echo serve({name: "d", role: wire('{"#tag":"admin","id":"x"}')})
echo serve({name: "e", role: wire('{"#tag":"root"}')})
echo serve({name: "f"})"##;

#[test]
fn a_typed_body_decodes_nested_tagged_enums_on_both_backends() {
    let expected = "a admin5\nb guest\n422 role\n422 role\n422 role\n422 role";
    let p = Project::new("tagged");
    p.put("main.test.kscript", TAGGED_APP);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], expected);
    let exe = format!("tagged{}", std::env::consts::EXE_SUFFIX);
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
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn unsuppliable_and_old_parameters_are_compile_errors_with_spans() {
    let p = Project::new("invalid");
    let app = |handler: &str| {
        format!(
            "import './http.kscript' as http\nimport './auth.kscript' as auth\nimport './routes.kscript' as routes\ninterface NewBook {{ title: string }}\n{handler}\necho routes('/a', '', null, {{}}) {{ get('/a', show) }}"
        )
    };
    // The older context shape is renamed, and the span covers the parameter.
    p.reject(
        &app("fn show(ctx: routes.Context): string => 'x'"),
        "KS_RENAMED",
        "ctx: routes.Context",
    );
    // A required scalar that no path segment or default can supply.
    p.reject(
        &app("fn show(count: int): string => 'x'"),
        "KS_ROUTE_PARAM",
        "show",
    );
    // A local type named like the provider's never reaches `provide`.
    p.reject(
        &app("interface User { id: int, name: string }\nfn show(user: User, a: NewBook, b: NewBook): string => 'x'"),
        "KS_TYPE",
        "show",
    );
    // Two bodies are refused.
    p.reject(
        &app("fn show(a: NewBook, b: NewBook): string => 'x'"),
        "KS_ROUTE_PARAM",
        "show",
    );
    // The routes module must itself import the provider's library.
    p.put(
        "handlers.kscript",
        "import './auth.kscript' as auth\nexport fn who(user: auth.User): string => 'x'",
    );
    p.reject(
        "import './handlers.kscript' as handlers\nimport './routes.kscript' as routes\necho routes('/a', '', null, {}) { get('/a', handlers.who) }",
        "KS_TYPE",
        "handlers.who",
    );
    // Bad hooks.
    let good = app("fn show(input: NewBook): string => 'x'");
    for (from, to) in [
        (
            "export fn input(self: State): map?",
            "export fn input(self: State): map",
        ),
        (
            "export fn invalid(self: State, err: map): string",
            "export fn invalid(self: State, err: map): int",
        ),
    ] {
        p.put("routes.kscript", &ROUTES.replace(from, to));
        p.reject(&good, "KS_SIGNATURE", "show");
    }
}

#[test]
fn a_block_that_is_not_a_route_does_not_read_its_first_string_as_a_path() {
    // `on("rename", rename)` names an action, not a path: its scalar
    // parameter still reads through the library's `param` hook.
    let p = Project::new("action-name");
    p.put(
        "main.test.kscript",
        "import './routes.kscript' as routes\nfn rename(label: string): string => \"renamed \" + label\n\
         fn serve(): string {\n    return routes(\"rename\", \"\", null, {label: \"x\"}) {\n        get(\"rename\", rename)\n    }\n}\necho serve()\n",
    );
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
}

#[test]
fn a_typed_body_runs_inline_field_rules_and_lists_each_failure() {
    const APP: &str = r#"import './http.kscript' as http
import './auth.kscript' as auth
import './routes.kscript' as routes
struct NewBook { title: string with { min: 2 }, pages: int with { min: 1 } }
fn store(input: NewBook): string => input.title + " " + input.pages->toString()
fn serve(body: map): string => routes("/books", "", body, {}) {
    post("/books", store)
}
echo serve({title: "Go", pages: "4"})
echo serve({title: "G", pages: 0, role: "admin"})"#;
    let p = Project::new("rules");
    p.put(
        "routes.kscript",
        &ROUTES.replace(
            r#""422 " + err.path"#,
            r#""422 " + err.errors->map(.path)->join(",")"#,
        ),
    );
    p.put("main.test.kscript", APP);
    p.ok(&["lock", "main.test.kscript"]);
    let expected = "Go 4\n422 pages,title";
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], expected);
    let exe = format!("rules{}", std::env::consts::EXE_SUFFIX);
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
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}

// Plan step 14: a typed body never sets a private field, even in the file
// that declares the struct, and the handler does not run.
#[test]
fn a_typed_body_supplying_a_private_field_is_refused() {
    let p = Project::new("private");
    let app = APP
        .split("\necho serve(")
        .next()
        .unwrap()
        .replace(
            "interface NewBook { title: string, pages: int }",
            "struct NewBook { title: string, pages: int, sold?: private set int, key?: private string }",
        );
    p.put(
        "main.test.kscript",
        &format!(
            "{app}
echo serve(\"/books\", \"ann\", {{title: \"Go\", pages: 3}}, {{}})
echo serve(\"/books\", \"ann\", {{title: \"Go\", pages: 3, sold: 9}}, {{}})
echo serve(\"/books\", \"ann\", {{title: \"Go\", pages: 3, key: \"k\"}}, {{}})"
        ),
    );
    p.ok(&["lock", "main.test.kscript"]);
    let out = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(out["output"], "ann Go 3\n422 sold\n422 key");
}

// The person a function's own policy reads comes from a provider or the
// path, never from the request body.
#[test]
fn a_policy_parameter_never_comes_from_the_request_body() {
    let p = Project::new("policy-body");
    let app = APP.split("fn serve(").next().unwrap();
    // A local that shares the policy's name hides nothing.
    let serve = "fn serve(): string {\n    let titled = 1\n    return routes(\"/b\", \"\", {title: \"t\"}, {}) {\n        post(\"/b\", save)\n    }\n}\n";
    let guarded = "fn titled(input: NewBook): bool => true\nfn save(user: auth.User, input: NewBook): string->can(titled) => user.name\n";
    p.put("main.test.kscript", &format!("{app}{guarded}{serve}"));
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_ROUTE_PARAM", "{data}");
}

// A guard decides before the handler's body is read. One that reads it would
// let a sender choose what it is judged by.
#[test]
fn a_guard_cannot_read_the_request_body() {
    let p = Project::new("guard-body");
    let head = APP.split("fn serve(").next().unwrap();
    let source = |params: &str| {
        format!(
            "{head}fn allowed({params}): bool => true\nfn serve(): string {{\n    return routes(\"/b\", \"\", {{title: \"t\"}}, {{}}) {{\n        post(\"/b\", store)->can(allowed)\n    }}\n}}\n"
        )
    };
    for params in [
        "input: NewBook",
        "input: NewBook?",
        "user: auth.User, input: NewBook",
    ] {
        p.reject(&source(params), "KS_ROUTE_PARAM", "allowed");
    }
    // The handler beside it still reads its body.
    p.put("main.test.kscript", &source("user: auth.User"));
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
}

// The route and the direct call ask the handler's own policy about the same
// provided user.
#[test]
fn a_provided_user_is_refused_by_the_route_and_the_direct_call() {
    let p = Project::new("policy-route");
    let app = APP.split("fn serve(").next().unwrap();
    let source = r#"fn isAnn(user: auth.User): bool => user.name == "ann"
fn mine(user: auth.User): string->can(isAnn) => "mine " + user.name
fn serve(token: string): string {
    return routes("/m", token, null, {}) {
        get("/m", mine)
    }
}
echo serve("ann")
echo serve("bob")
echo mine({id: 2, name: "bob"}) catch Forbidden => "no""#;
    p.put("main.test.kscript", &format!("{app}{source}"));
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], "mine ann\nfail Forbidden\nno");
}

// An inline body picks its reply hook by its result's type, as a named handler
// does. `Response` is the block's own reply type.
#[test]
fn an_inline_body_replies_by_its_result_type_on_both_backends() {
    let p = Project::new("inline");
    let routes = ROUTES.replace(
        "export fn handle(self: State, value: string): string => value",
        "export interface Response { body: string }\nexport fn handle(self: State, value: Response): string => \"response \" + value.body\nexport fn handleText(self: State, value: string): string => \"text \" + value",
    );
    assert!(routes.contains("handleText"));
    p.put("routes.kscript", &routes);
    let app = |body: &str| {
        format!(
            r#"import './http.kscript' as http
import './routes.kscript' as routes
fn go(id: int): routes.Redirect => {{location: "/books/" + id->toString()}}
fn serve(url: string, id: int): string {{
    return routes(url, "", null, {{}}) {{
        get("/go") {{ {body} }}
        get("/response") {{ return {{body: "b"}} }}
        get("/text") {{ return "t" }}
        get("/fail") {{
            if id > 0 => throw Broken "x"
            return go(id)
        }}
    }}
}}
echo serve("/go", 7)
echo serve("/go", 0)
echo serve("/response", 7)
echo serve("/text", 7)
echo serve("/fail", 7)
echo serve("/fail", 0)"#
        )
    };
    p.put(
        "main.test.kscript",
        &app("if id == 0 { return go(1) }\n return go(id)"),
    );
    let expected = "303 /books/7\n303 /books/1\nresponse b\ntext t\nfail Broken\n303 /books/0";
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], expected);
    let exe = format!("inline{}", std::env::consts::EXE_SUFFIX);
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
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
    // One body has one kind of reply, whichever return comes first.
    for (first, last) in [
        ("go(1)", "{body: \"b\"}"),
        ("{body: \"b\"}", "go(1)"),
        ("go(1)", "\"t\""),
        ("\"t\"", "go(1)"),
    ] {
        let body = format!("if id == 0 {{ return {first} }}\n return {last}");
        p.put("main.test.kscript", &app(&body));
        let (status, data) = p.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{body}: {data}");
        assert_eq!(data["diagnostics"][0]["code"], "KS_TYPE", "{body}: {data}");
    }
}
