//! F5 lazy guards: a block lowers `use:` and `->use(f)` to an application
//! call that runs only for the selected route. The library receives the
//! decision, never the function. See docs/language.md#library-block-features.
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-lazy-guards-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("routes.kscript", ROUTES);
        p
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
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
            assert!(!output.status.success(), "{data}");
            assert_eq!(data["diagnostics"][0]["code"], error, "{data}");
            return data["diagnostics"][0].take();
        }
        assert!(output.status.success(), "{data}");
        data["result"].take()
    }
    fn main(&self, source: &str) {
        self.put("main.test.kscript", &format!("{APP}{source}"));
    }
    fn reject(&self, source: &str, code: &str, offending: &str) {
        self.main(source);
        let diagnostic = self.invoke("check", &[], code);
        let start = APP.len() + source.rfind(offending).unwrap();
        assert_eq!(diagnostic["start"], start, "{diagnostic}");
        assert_eq!(diagnostic["end"], start + offending.len(), "{diagnostic}");
    }
    fn lines(&self, args: &[&str]) -> Vec<String> {
        let out = self.invoke("run", args, "")["output"].clone();
        out.as_str().unwrap().lines().map(str::to_owned).collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// A minimal routes contract. The guard hook takes the decision and an
// optional failure status. Groups nest through a prefix stack.
const ROUTES: &str = r#"
export interface State { request: string, prefix: string, parents: list, selected: bool, failure: int }
export fn block(request: string): State => {request: request, prefix: "", parents: [], selected: false, failure: 0}
export fn group(self: State, prefix: string): State {
    if self.selected { return self }
    return {request: self.request, prefix: self.prefix + prefix, parents: self.parents->push(self.prefix), selected: false, failure: 0}
}
export fn leaveGroup(self: State): State {
    if self.selected { return self }
    return {request: self.request, prefix: self.parents[self.parents.length - 1], parents: self.parents->take(self.parents.length - 1), selected: false, failure: 0}
}
export fn get(self: State, path: string): State {
    if self.selected or self.request !== self.prefix + path { return self }
    return {request: self.request, prefix: self.prefix, parents: self.parents, selected: true, failure: 0}
}
export fn guardUse(self: State, allowed: bool, failure: int = 403): State {
    if allowed or not matches(self) { return self }
    return {request: self.request, prefix: self.prefix, parents: self.parents, selected: true, failure: failure}
}
export fn matches(self: State): bool => self.selected and self.failure == 0
export fn context(self: State): string => self.request
export fn handle(self: State, value: string): string => "200 " + value
export fn finish(self: State): string => self.selected ? "{self.failure}" : "404"
"#;

const APP: &str = r#"import "./routes.kscript" as routes
fn signedIn(ctx: string): bool {
    echo "signedIn " + ctx
    return not ctx->endsWith("/denied")
}
fn owner(ctx: string): bool {
    echo "owner " + ctx
    return ctx->endsWith("/mine")
}
fn read(ctx: string): string => "read " + ctx
"#;

const SERVE: &str = r#"fn serve(path: string): string {
    return routes(path) {
        get("/health") { return "ok" }
        group("/notes", use: signedIn) {
            get("/list", read)
            get("/denied", read)
            group("/own", use: fn(ctx: string) => owner(ctx), failure: 409) {
                get("/mine", read)
                get("/other", read)
            }
            get("/leaf", read)->use(owner, failure: 404)
        }
    }
}
for path in ["/health", "/missing", "/notes/list", "/notes/denied", "/notes/nope", "/notes/own/mine", "/notes/own/other", "/notes/leaf"] {
    echo path + " => " + serve(path)
}
"#;

#[test]
fn a_guard_runs_only_for_the_selected_route_and_in_order() {
    let p = Project::new();
    p.main(SERVE);
    p.invoke("lock", &[], "");
    let expected = [
        "/health => 200 ok",
        "/missing => 404",
        "signedIn /notes/list",
        "/notes/list => 200 read /notes/list",
        "signedIn /notes/denied",
        "/notes/denied => 403",
        "/notes/nope => 404",
        "signedIn /notes/own/mine",
        "owner /notes/own/mine",
        "/notes/own/mine => 200 read /notes/own/mine",
        "signedIn /notes/own/other",
        "owner /notes/own/other",
        "/notes/own/other => 409",
        "signedIn /notes/leaf",
        "owner /notes/leaf",
        "/notes/leaf => 404",
    ];
    assert_eq!(p.lines(&["--locked"]), expected);
    // A rejected outer guard skips every later guard and the handler.
    let calls = |path: &str| {
        p.lines(&["--locked"])
            .iter()
            .filter(|l| !l.contains("=>") && l.ends_with(path))
            .count()
    };
    assert_eq!(calls("/notes/denied"), 1);
    assert_eq!(calls("/health"), 0);
    assert_eq!(calls("/notes/nope"), 0);
    let native = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    for (name, mode) in [("image", None), ("native", Some(native))] {
        let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let mut args = vec!["--out", &exe];
        args.extend(mode);
        args.push("--locked");
        p.invoke("build", &args, "");
        let output = Command::new(p.0.join(&exe)).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn guard_contracts_are_checked_at_compile_time() {
    let p = Project::new();
    let leaf =
        |modifier: &str| format!("echo routes('/a') {{\n    get('/a', read){modifier}\n}}\n");
    // A decision computed ahead of routing is not a guard.
    p.reject(&leaf("->use(true)"), "KS_ARGUMENT", "true");
    p.reject(&leaf("->use(failure: 404)"), "KS_LABEL", "failure: 404");
    p.reject(&leaf("->use()"), "KS_MISSING", "use");
    p.reject(&leaf("->use(read)"), "KS_TYPE", "read");
    p.reject(&leaf("->use(owner, failure: 'x')"), "KS_TYPE", "'x'");
    // A guard result that is not a bool fails at run time.
    p.main(&leaf("->use(fn(ctx: string) => ctx)"));
    p.invoke("run", &[], "KS_TYPE");
    // An ambiguous hook pair is rejected, as is a non-bool decision.
    p.put(
        "routes.kscript",
        &format!("{ROUTES}export fn modifyUse(self: State, guard: bool): State => self\n"),
    );
    p.reject(&leaf("->use(owner)"), "KS_SIGNATURE", "use");
    p.put(
        "routes.kscript",
        &ROUTES.replace("allowed: bool, failure", "allowed: string, failure"),
    );
    p.reject(&leaf("->use(owner)"), "KS_SIGNATURE", "use");
}

#[cfg(feature = "host")]
#[test]
fn a_guard_keeps_its_authority_in_the_application() {
    let p = Project::new();
    for name in ["reader", "router"] {
        fs::create_dir(p.0.join(name)).unwrap();
        p.put(
            &format!("{name}/kscript.json"),
            &json!({
                "schemaVersion":1,"kind":"library","name":format!("acme/{name}"),"version":"1.0.0",
                "exports":{".":"index.kscript"},"dependencies":{}
            })
            .to_string(),
        );
    }
    p.put(
        "reader/index.kscript",
        "export fn load(): string => hostRead('sample')",
    );
    p.put("router/index.kscript", ROUTES);
    fs::create_dir(p.0.join("private")).unwrap();
    p.put("private/sample", "yes");
    let manifest = |grants: Value| {
        p.put(
            "kscript.json",
            &json!({"schemaVersion":1,"dependencies":{
                "acme/reader":{"path":"reader","host":grants},
                "acme/router":{"path":"router"}
            }})
            .to_string(),
        );
    };
    manifest(json!(["read"]));
    // The ungranted router library calls nothing with host authority. The
    // application, which holds the delegation, calls the guard.
    p.put(
        "main.test.kscript",
        r#"import "acme/reader" as reader
import "acme/router" as routes
fn granted(ctx: string): bool => reader.load() == "yes"
fn open(ctx: string): string => "open"
echo routes("/a") {
    get("/b") { return "never" }
    get("/a", open)->use(granted)
}
"#,
    );
    p.invoke("lock", &[], "");
    assert_eq!(
        p.invoke("run", &["--read", "private", "--locked"], "")["output"],
        "200 open"
    );
    // The guard still needs the delegation the application granted.
    p.invoke("run", &["--locked"], "KS_GRANT");
    // A guard calling an adapter the application did not grant fails to lock.
    manifest(json!(["write"]));
    p.invoke("lock", &[], "KS_GRANT");
}

#[test]
fn the_editor_offers_guard_modifiers_and_group_labels() {
    let p = Project::new();
    let complete = |source: &str| {
        let text = format!("{APP}echo routes('/a') {{ {source}");
        p.put("main.test.kscript", &text);
        let at = text.len().to_string();
        p.invoke("complete", &[&at], "")["items"].clone()
    };
    assert_eq!(complete("get('/a', read)->u"), json!(["use()"]));
    assert_eq!(
        complete("get('/a', read)->use(owner, "),
        json!(["failure: "])
    );
    assert_eq!(complete("group('/n', "), json!(["use: ", "failure: "]));
}

#[test]
fn a_group_parameter_never_takes_a_guard_silently() {
    let p = Project::new();
    let group =
        |source: &str| format!("echo routes('/a') {{\n    {source} {{ get('/a', read) }}\n}}\n");
    // Two guard labels on one group are ambiguous. Combine them instead.
    p.reject(
        &group("group('', use: owner, use: owner)"),
        "KS_DUPLICATE",
        "use: owner",
    );
    for (param, source, arg) in [
        (
            "use: function? = null",
            "group('', use: owner)",
            "use: owner",
        ),
        (
            "failure: int = 0",
            "group('', use: owner, failure: 409)",
            "failure: 409",
        ),
    ] {
        let shadowed = format!("group(self: State, prefix: string, {param})");
        p.put(
            "routes.kscript",
            &ROUTES.replace("group(self: State, prefix: string)", &shadowed),
        );
        p.reject(&group(source), "KS_SIGNATURE", arg);
    }
}
