//! Behind a guard that takes parameters, a handler reads path segments only.
//! Otherwise a guard could authorise `:id` while the handler acts on `?book=`.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

// `param` falls back to every request value, as kscript/routes falls back to
// the query string. `pathParam` reads only what the route pattern names.
const ROUTES: &str = r#"
export interface State { path: string, url: string, values: map, denied: int, prefix: string }
export fn block(url: string, values: map): State => {path: "", url: url, values: values, denied: 0, prefix: ""}
export fn group(self: State, prefix: string): State => {path: self.path, url: self.url, values: self.values, denied: self.denied, prefix: self.prefix + prefix}
export fn leaveGroup(self: State): State => {path: self.path, url: self.url, values: self.values, denied: self.denied, prefix: ""}
export fn get(self: State, path: string): State => {path: self.prefix + path, url: self.url, values: self.values, denied: self.denied, prefix: self.prefix}
export fn matches(self: State): bool => self.path == self.url and self.denied == 0
export fn context(self: State): string => self.path
export fn param(self: State, name: string): string? => name in self.values ? self.values[name] : null
export fn pathParam(self: State, name: string): string? => self.path->contains(":" + name) ? param(self, name) : null
export fn reject(self: State, name: string): string => "reject " + name
export fn guardCan(self: State, allowed: bool, failure: int = 403): State {
    if allowed or not matches(self) { return self }
    return {path: self.path, url: self.url, values: self.values, denied: failure, prefix: self.prefix}
}
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => self.denied > 0 ? "denied {self.denied}" : "miss"
"#;

const HEAD: &str = r#"import './routes.kscript' as routes
fn ownsId(ctx: string, id: int): bool => id == 1
fn open(ctx: string): bool => true
fn destroy(ctx: string, book: int): string => "destroyed " + book->toString()
fn browse(ctx: string, book: int = 0): string => "browsed " + book->toString()
fn remove(ctx: string, id: int): string => "removed " + id->toString()
"#;

const MAIN: &str = r#"fn dynamic(): string => "/d"
fn serve(url: string, values: map): string {
    return routes(url, values) {
        get("/b/:id", remove)->can(ownsId)
        get(dynamic() + "/:id", destroy)->can(ownsId)
        get("/open", browse)->can(open)
        get("/free", browse)
        group("/g/:book") {
            get("/:id", destroy)->can(ownsId)
        }
    }
}
echo serve("/b/:id", {id: "1", book: "2"})
echo serve("/b/:id", {id: "2"})
echo serve("/d/:id", {id: "1", book: "2"})
echo serve("/open", {book: "2"})
echo serve("/free", {book: "2"})
echo serve("/g/:book/:id", {id: "1", book: "5"})"#;

// The computed `/d/:id` route compiles; `book` is not a path segment there,
// so it rejects and `destroy` never runs.
const EXPECTED: &str = "removed 1\ndenied 403\nreject book\nbrowsed 2\nbrowsed 2\ndestroyed 5";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-guarded-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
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
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn guarded_handlers_read_path_segments_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", &format!("{HEAD}{MAIN}"));
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], EXPECTED);
    let exe = format!("guarded{}", std::env::consts::EXE_SUFFIX);
    p.ok(&["build", "main.test.kscript", "--out", &exe]);
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{EXPECTED}\n").as_bytes());
}

#[test]
fn a_guarded_handler_parameter_without_a_path_segment_is_an_error() {
    let p = Project::new("invalid");
    // The exploit: the guard checks `:id`, the handler would read `?book=`.
    for route in [
        "get(\"/b/:id\", destroy)->can(ownsId)",
        "group(\"/g\") {\n            get(\"/:id\", destroy)->can(ownsId)\n        }",
    ] {
        let source = format!(
            "{HEAD}fn serve(url: string): string {{\n    return routes(url, {{}}) {{\n        {route}\n    }}\n}}"
        );
        p.put("main.test.kscript", &source);
        let (status, data) = p.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{data}");
        let d = &data["diagnostics"][0];
        assert_eq!(d["code"], "KS_ROUTE_PARAM", "{data}");
        let start = source.rfind("destroy)").unwrap();
        assert_eq!(d["start"], start, "{data}");
        assert_eq!(d["end"], start + "destroy".len(), "{data}");
    }
}

fn serving(routes: &str) -> String {
    format!(
        "{HEAD}fn tree(ctx: string, rest: string): string => \"tree \" + rest\nfn other(ctx: string, rest2: string): string => rest2\nfn any(ctx: string, rest: string): bool => true\nfn serve(url: string, values: map): string {{\n    return routes(url, values) {{\n        {routes}\n    }}\n}}\n"
    )
}

#[test]
fn a_wildcard_segment_names_its_parameter_and_must_end_the_route() {
    let p = Project::new("wildcard");
    let valid = serving(
        "get(\"/t/:rest*\", tree)\n        get(\"/g/:rest*\", tree)->can(any)\n        group(\"/a\") {\n            get(\"/:rest*\", tree)\n        }",
    );
    p.put(
        "main.test.kscript",
        &format!("{valid}echo serve(\"/g/:rest*\", {{rest: \"x/y\"}})"),
    );
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "tree x/y");
    // Placement of `*` is checked in host builds only, which keeps the
    // production CLI inside its size budget.
    let misplaced = if cfg!(feature = "host") { 5 } else { 1 };
    for route in [
        "get(\"/t/:rest*\", other)",
        "get(\"/t/:rest*/x\", tree)",
        "get(\"/t/:rest*/\", tree)",
        "get(\"/:a*/:rest*\", tree)",
        "group(\"/:rest*\") {\n            get(\"/x\", tree)\n        }",
    ]
    .into_iter()
    .take(misplaced)
    {
        p.put("main.test.kscript", &serving(route));
        let (status, data) = p.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{route} {data}");
        assert_eq!(data["diagnostics"][0]["code"], "KS_ROUTE_PARAM", "{data}");
    }
}
