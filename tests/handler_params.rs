//! F4: a selection block's `param` hook fills typed handler parameters.
//! Absent or invalid text calls `reject` and the handler never runs.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ROUTES: &str = r#"
export interface State { prefix: string, path: string, url: string, values: map }
export fn block(url: string, values: map): State => {prefix: "", path: "", url: url, values: values}
export fn get(self: State, path: string): State {
    return {prefix: self.prefix, path: self.prefix + path, url: self.url, values: self.values}
}
export fn group(self: State, prefix: string): State {
    return {prefix: prefix, path: "", url: self.url, values: self.values}
}
export fn leaveGroup(self: State): State => {prefix: "", path: "", url: self.url, values: self.values}
export fn matches(self: State): bool => self.path == self.url
export fn context(self: State): string => self.path
export fn param(self: State, name: string): string? => name in self.values ? self.values[name] : null
export fn reject(self: State, name: string): string => "reject " + name
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => "miss"
export fn fail(self: State, err: map): string => "fail " + err.type
"#;

const APP: &str = r#"import "./routes.kscript" as routes
type Pages with [int] { min: 1 }
fn show(ctx: string, id: int): string => ctx + " " + id->toString()
fn tagged(ctx: string, tag: slug, page: Pages = 1, note: string?): string {
    return ctx + " " + tag->toString() + " " + page->toString() + " " + (note ?? "-")
}
fn never(ctx: string, id: int): string { assert(false); return "never" }
fn boom(ctx: string, id: int): string { throw Validation "bad" }
fn serve(url: string, values: map): string {
    return routes(url, values) {
        get("/books/:id", show)
        get("/tags/:tag", tagged)
        group("/v2") { get("/:id", never) }
        get("/boom/:id", boom)
    }
}
echo serve("/books/:id", {id: "7"})
echo serve("/books/:id", {id: "x"})
echo serve("/books/:id", {id: "99999999999999999999"})
echo serve("/books/:id", {})
echo serve("/v2/:id", {id: "1.5"})
echo serve("/books/:id", {id: "+7"})
echo serve("/books/:id", {id: "007"})
echo serve("/tags/:tag", {tag: "rust-lang"})
echo serve("/tags/:tag", {tag: "../etc"})
echo serve("/tags/:tag", {tag: "rust", page: "0"})
echo serve("/tags/:tag", {tag: "rust", page: "3", note: "hi"})
echo serve("/boom/:id", {id: "1"})
echo serve("/boom/:id", {id: "z"})
echo serve("/nope", {})"#;

const EXPECTED: &str = "/books/:id 7\nreject id\nreject id\nreject id\nreject id\nreject id\nreject id\n\
/tags/:tag rust-lang 1 -\nreject tag\nreject page\n/tags/:tag rust 3 hi\nfail Validation\nreject id\nmiss";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-params-{name}-{}", std::process::id()));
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
    // The first diagnostic must carry this code and cover the last
    // occurrence of `offending` in the entry source.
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
fn param_hook_binds_converts_and_rejects_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", APP);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("params{}", std::env::consts::EXE_SUFFIX);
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
fn param_hooks_and_handler_types_are_checked_at_the_reference() {
    let p = Project::new("invalid");
    let app = |handler: &str| {
        format!(
            "import './routes.kscript' as routes\n{handler}\necho routes('/a', {{}}) {{ get('/a/:id', show) }}"
        )
    };
    // A record parameter needs a typed input boundary (F6), not text.
    p.reject(
        &app("fn show(ctx: string, id: map): string => ctx"),
        "KS_TYPE",
        "show",
    );
    p.reject(
        &app("fn show(ctx: string, id: string[]): string => ctx"),
        "KS_TYPE",
        "show",
    );
    let good = app("fn show(ctx: string, id: int): string => ctx");
    for (from, to, code) in [
        (
            "fn param(self: State, name: string): string?",
            "fn param(self: State, name: string): string",
            "KS_SIGNATURE",
        ),
        (
            "fn param(self: State, name: string): string?",
            "fn param(self: State, name: int): string?",
            "KS_SIGNATURE",
        ),
        (
            "fn reject(self: State, name: string): string => \"reject \" + name",
            "fn reject(self: State, name: string): int => 0",
            "KS_SIGNATURE",
        ),
        ("export fn reject(", "fn reject(", "KS_PRIVATE"),
    ] {
        p.put("routes.kscript", &ROUTES.replace(from, to));
        p.reject(&good, code, "show");
    }
    // Without a param hook a handler with extra parameters is unchanged:
    // the call is missing an argument, as before F4.
    p.put(
        "routes.kscript",
        &ROUTES.replace("export fn param(", "fn param("),
    );
    p.put("main.test.kscript", &good);
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_MISSING", "{data}");
}

#[test]
fn library_without_param_hook_keeps_context_handlers() {
    let p = Project::new("old");
    p.put(
        "routes.kscript",
        &ROUTES
            .replace("export fn param(", "fn param(")
            .replace("export fn reject(", "fn reject("),
    );
    p.put(
        "main.test.kscript",
        "import './routes.kscript' as routes\nfn show(ctx: string): string => 'old ' + ctx\necho routes('/a', {}) { get('/a', show) }",
    );
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "old /a");
}

// Editor checks ship only in developer builds (`lsp`).
#[cfg(feature = "lsp")]
#[test]
fn required_parameter_missing_from_every_path_warns() {
    let p = Project::new("warn");
    let source = "import './routes.kscript' as routes
fn show(ctx: string, owner: int, id: int, slug: string, page: int = 1, note: string?): string => ctx
echo routes('/a', {}) {
    group('/u/:owner') { get('/b/:id', show) }
    get('/c/:id', show)
}";
    p.put("main.test.kscript", source);
    let result = p.ok(&["check", "main.test.kscript"]);
    let warnings = result["diagnostics"].as_array().unwrap();
    let found: Vec<_> = warnings
        .iter()
        .filter(|w| w["code"] == "KS_ROUTE_PARAM")
        .map(|w| (w["start"].as_u64().unwrap() as usize, w["severity"].clone()))
        .collect();
    let at = source.find("slug").unwrap();
    assert_eq!(found, [(at, "warning".into())], "{result}");
}

// Editor checks ship only in developer builds (`lsp`).
#[cfg(feature = "lsp")]
#[test]
fn handler_parameter_names_complete_from_route_paths() {
    let p = Project::new("complete");
    for (source, expected) in [
        (
            "fn show(ctx: string, ▏) : string => ctx",
            &["id", "owner"][..],
        ),
        ("fn show(ctx: string, o▏) : string => ctx", &["owner"][..]),
        (
            "fn show(ctx: string, id: int, ▏) : string => ctx",
            &["owner"][..],
        ),
        ("fn other(ctx: string, ▏) : string => ctx", &[][..]),
    ] {
        let (before, after) = source.split_once('▏').unwrap();
        let text = format!(
            "import './routes.kscript' as routes\n{before}{after}\necho routes('/a', {{}}) {{ group('/u/:owner') {{ get('/b/:id', show) }} }}"
        );
        p.put("main.test.kscript", &text);
        let at = "import './routes.kscript' as routes\n".len() + before.len();
        let result = p.ok(&["complete", "main.test.kscript", &at.to_string()]);
        let items: Vec<String> = expected.iter().map(|n| format!("{n}: ")).collect();
        assert_eq!(result["items"], serde_json::json!(items), "{source}");
    }
}
