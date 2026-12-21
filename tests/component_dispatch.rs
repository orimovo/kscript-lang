//! A component's actions dispatch to the member they name and return the
//! view of the next state (F14 B phase 4). Needs a view library imported as
//! `view` next to the component library.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const COMPONENT: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Comp { members: int }
export fn block(name: string): Comp => {members: 0}
export fn field(self: Comp, name: string, type: FieldType): Comp => self
export fn member(self: Comp, name: string): Comp => {members: self.members + 1}
export fn view(self: Comp, source: string, refs: list): Comp => self
"#;

const VIEW: &str = r#"
export interface View { source: string, refs: list, values: map }
export fn declare(source: string, refs: list, values: map): View => {source: source, refs: refs, values: values}
"#;

const HEAD: &str = "import './component.kscript' as component\nimport './view.kscript' as view\ncomponent Counter {\n    count: int = 0\n    label: string\n    action up() => {count: count + 1}\n    action add(by: int) => {count: count + by}\n    action rename(label: string) => {label: label}\n    ```html\n<p>{count}</p><b>{label}</b><button on={up}>+</button>\n    ```\n}\nlet s: Counter = {count: 1, label: \"tea\"}\n";

const APP: &str = "let a = Counter.dispatch(s, Counter.Action.up, {})\nlet b = Counter.dispatch(s, Counter.Action.add, {by: 4})\nlet c = Counter.dispatch(s, Counter.Action.rename, {label: \"coffee\"})\nlet bad = Counter.dispatch(s, Counter.Action.add, {by: \"x\"}) catch => Counter.view(s)\necho a.values.count\necho b.values.count\necho c.values.label\necho bad.values.count\necho Counter.view(s).refs.length\n";

const EXPECTED: &str = "2\n5\ncoffee\n1\n3";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-dispatch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        fs::write(p.0.join("component.kscript"), COMPONENT).unwrap();
        fs::write(p.0.join("view.kscript"), VIEW).unwrap();
        p
    }
    fn put(&self, source: &str) {
        fs::write(self.0.join("main.test.kscript"), source).unwrap();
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
    fn diagnostic(&self, source: &str) -> Value {
        self.put(source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{source}\n{data}");
        data["diagnostics"][0].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn dispatch_runs_the_named_member_and_returns_the_view_on_both_backends() {
    let p = Project::new("parity");
    p.put(&format!("{HEAD}{APP}"));
    p.ok(&["lock", "main.test.kscript"]);
    assert_eq!(
        p.ok(&["run", "main.test.kscript", "--locked"])["output"],
        EXPECTED
    );
    let exe = format!("dispatch{}", std::env::consts::EXE_SUFFIX);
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
fn an_unknown_action_or_a_mistyped_argument_is_a_compile_error() {
    let p = Project::new("checks");
    let case = |tail: &str| p.diagnostic(&format!("{HEAD}{tail}"));
    assert_eq!(
        case("echo Counter.dispatch(s, Counter.Action.nope, {})")["code"],
        "KS_ENUM"
    );
    assert_eq!(
        case("echo Counter.dispatch(s, \"nope\", {})")["code"],
        "KS_ENUM"
    );
    assert_eq!(case("echo Counter.dispatch(s, 7, {})")["code"], "KS_TYPE");
    assert_eq!(
        case("echo Counter.dispatch(s, Counter.Action.up)")["code"],
        "KS_MISSING"
    );
    assert_eq!(case("echo Counter.add(s, \"x\")")["code"], "KS_TYPE");
    // A handler the view names must be a member.
    let d = p.diagnostic(&HEAD.replace("on={up}", "on={upp}"));
    assert_eq!(d["code"], "KS_NAME");
}

#[test]
fn a_member_named_like_a_generated_function_is_refused() {
    let p = Project::new("reserved");
    let d = p.diagnostic(&HEAD.replace("action up()", "action dispatch() => {}\n    action up()"));
    assert_eq!(d["code"], "KS_DUPLICATE");
}

#[test]
fn without_a_view_library_a_component_has_no_dispatch() {
    let p = Project::new("none");
    let source = HEAD.replace("import './view.kscript' as view\n", "");
    let d = p.diagnostic(&format!(
        "{source}echo Counter.dispatch(s, Counter.Action.up, {{}})"
    ));
    assert_eq!(d["code"], "KS_IMPORT");
}

const LIMITED: &str = "import './component.kscript' as component\nimport './view.kscript' as view\ncomponent Counter {\n    count: Small = 0\n    secret: string\n    action up() => {count: count + 1}\n    action add(by: int) => {count: count + by}\n    ```html\n<p>{count}</p><button on={up}>+</button>\n    ```\n}\n";

#[test]
fn state_the_markup_never_shows_stays_out_of_the_view_values() {
    let p = Project::new("values");
    p.put(&format!(
        "type Small with [int] {{ max: 2 }}\n{LIMITED}let s: Counter = {{count: 1, secret: \"k\"}}\nlet v = Counter.view(s)\necho \"secret\" in v.values\necho v.values.count\n"
    ));
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "false\n1");
}

#[test]
fn a_method_name_the_view_library_would_refuse_is_a_compile_error() {
    let p = Project::new("names");
    let d = p.diagnostic(
        &HEAD
            .replace("action up()", "action up_x()")
            .replace("on={up}", "on={up_x}"),
    );
    assert_eq!(d["code"], "KS_VIEW");
}

#[test]
fn a_member_result_that_breaks_a_field_is_a_validation_failure() {
    let p = Project::new("limits");
    let head = format!(
        "type Small with [int] {{ max: 2 }}\n{LIMITED}let s: Counter = {{count: 2, secret: \"k\"}}\n"
    );
    p.put(&format!(
        "{head}let a = Counter.dispatch(s, Counter.Action.up, {{}}) catch => Counter.view(s)\necho a.values.count\nlet b = Counter.up(s) catch => s\necho b.count\n"
    ));
    let (code, data) = p.run(&["run", "main.test.kscript"]);
    assert_eq!(code, Some(0), "{data}");
    assert_eq!(data["result"]["output"], "2\n2");
}

// Dispatch fills an action's parameters from client input, so a policy that
// reads one would check whatever the client sent.
#[test]
fn a_dispatched_member_policy_cannot_read_the_input() {
    let p = Project::new("policy");
    let guarded = |policy: &str, member: &str| {
        format!(
            "{policy}\n{}",
            HEAD.replace("action up() => {count: count + 1}", member)
        )
    };
    let d = p.diagnostic(&guarded(
        "fn isAdmin(admin: bool): bool => admin",
        "action up(admin: bool)->can(isAdmin) => {count: count + 1}",
    ));
    assert_eq!(d["code"], "KS_SIGNATURE", "{d}");
    // A policy that takes nothing still guards the action.
    p.put(&format!(
        "{}echo Counter.dispatch(s, Counter.Action.up, {{}}) catch Forbidden => \"no\"",
        guarded(
            "fn closed(): bool => false",
            "action up()->can(closed) => {count: count + 1}"
        )
    ));
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "no");
}
