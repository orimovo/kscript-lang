//! F14 B phase 2: `component Counter { count: int  fn increment() => … }`.
//! Each `fn` is a member over the state record. It sees every field as a
//! local, returns only the fields it changes, and is merged into `this`.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const LIB: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Comp { members: int }
export fn block(name: string): Comp => {members: 0}
export fn field(self: Comp, name: string, type: FieldType): Comp => self
export fn member(self: Comp, name: string): Comp => {members: self.members + 1}
"#;

const HTML: &str = r#"
export sealed type Html with [string] {}
export fn escapeValue(value: any): string => "{value}"
export fn control(action: string): string => 'value="' + action + '"'
"#;

const APP: &str = r#"import './comp.kscript' as component
component Counter {
    count: int = 0
    label: string
    fn increment() => {count: count + 1}
    fn add(by: int) {
        if by > 10 { return {count: 10} }
        return {count: this.count + by}
    }
    action rename(label: string) => {label: label}
    fn nothing() => {}
}
let s: Counter = {count: 1, label: "tea"}
let a = Counter.increment(s)
let b = Counter.add(a, 50)
let c = Counter.rename(b, "coffee")
let d = Counter.nothing(c)
echo "{a.count} {b.count} {c.label} {d.count} {d.label}"
let action: Counter.Action = Counter.Action.rename
echo action
"#;

const EXPECTED: &str = "2 10 coffee 10 coffee\nrename";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-component-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("comp.kscript", LIB);
        p.put("view.kscript", HTML);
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
    fn code(&self, source: &str) -> Value {
        self.put("main.test.kscript", source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{data}");
        data["diagnostics"][0].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn members_merge_their_patch_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", APP);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("component{}", std::env::consts::EXE_SUFFIX);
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
fn a_member_is_checked_against_the_state() {
    let p = Project::new("checks");
    let head = "import './comp.kscript' as component\ncomponent Counter {\n    count: int\n    label: string\n";
    let tail = "}\nlet s: Counter = {count: 1, label: \"a\"}\n";
    let case = |member: &str, after: &str| p.code(&format!("{head}{member}\n{tail}{after}"));
    // An unknown field, also in a nested return.
    assert_eq!(case("    fn bad() => {countt: 1}", "")["code"], "KS_FIELD");
    assert_eq!(
        case(
            "    fn bad(n: int) {\n        if n > 1 { return {count: 1} }\n        return {nope: 2}\n    }",
            ""
        )["code"],
        "KS_FIELD"
    );
    // A field of the wrong type, and an unknown local.
    assert_eq!(
        case("    fn bad() => {count: \"x\"}", "")["code"],
        "KS_TYPE"
    );
    assert_eq!(
        case("    fn bad() => {count: cnt + 1}", "")["code"],
        "KS_NAME"
    );
    // The generated type names and non-camelCase names are reserved.
    assert_eq!(case("    fn Patch() => {}", "")["code"], "KS_DUPLICATE");
    assert_eq!(case("    fn Action() => {}", "")["code"], "KS_DUPLICATE");
    // Calls and actions are checked.
    let ok = "    action up() => {count: count + 1}";
    assert_eq!(case(ok, "echo Counter.Action.nope")["code"], "KS_ENUM");
    assert_eq!(case(ok, "echo Counter.up(s, 1)")["code"], "KS_ARGUMENT");
    assert_eq!(case(ok, "echo Counter.missing(s)")["code"], "KS_IMPORT");
}

#[test]
fn a_parameter_shadows_a_field_of_the_same_name() {
    let p = Project::new("shadow");
    p.put(
        "main.test.kscript",
        "import './comp.kscript' as component\ncomponent Counter {\n    count: int\n    fn set(count: int) => {count: count}\n}\nlet s: Counter = {count: 1}\necho Counter.set(s, 7).count\n",
    );
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "7");
}

const VIEW: &str = "import './comp.kscript' as component\nimport './view.kscript' as view\ncomponent Counter {\n    count: int\n    note: string?\n    action up() => {count: count + 1}\n    fn clear() => {note: null}\n    ```html\n<p>{count}</p><button on={up}>+</button>\n    ```\n}\nlet s: Counter = {count: 1, note: \"x\"}\n";

#[test]
fn a_view_reference_is_checked_at_its_source_span() {
    let p = Project::new("view-checks");
    let cases = [
        ("{count}", "{cnt}", "KS_NAME"),
        ("{count}", "{up}", "KS_NAME"),
        ("on={up}", "on={count}", "KS_VIEW"),
        ("on={up}", "on={upp}", "KS_NAME"),
        ("<p>{count}</p>", "<a href=\"x{count}\">x</a>", "KS_VIEW"),
        ("<p>{count}</p>", "<a href = \"x{count}\">x</a>", "KS_VIEW"),
        ("<p>{count}</p>", "<p>{count</p>", "KS_VIEW"),
    ];
    for (from, to, code) in cases {
        let source = VIEW.replace(from, to);
        let d = p.code(&source);
        assert_eq!(d["code"], code, "{to} {d}");
        // The span names the reference in the file.
        let (start, end) = (
            d["start"].as_u64().unwrap() as usize,
            d["end"].as_u64().unwrap() as usize,
        );
        let from = source.find(to).unwrap() + to.find('{').unwrap();
        assert!(
            start >= from && start < end && end <= from + to.len(),
            "{to}: {:?}",
            &source[start..end]
        );
    }
}

#[test]
fn a_patch_can_set_a_nullable_field_to_null_but_not_a_required_one() {
    let p = Project::new("null");
    p.put(
        "main.test.kscript",
        "import './comp.kscript' as component\ncomponent Counter {\n    count: int\n    note: string?\n    fn clear() => {note: null}\n    fn bad() => {count: null}\n}\nlet s: Counter = {count: 1, note: \"x\"}\necho Counter.clear(s).note\necho Counter.bad(s).count\n",
    );
    let (status, data) = p.run(&["run", "main.test.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_TYPE", "{data}");
}

#[test]
fn a_fence_only_reaches_a_component_and_is_checked_once() {
    let p = Project::new("fence-places");
    // A library with an `html` hook but no typed fields never sees a fence.
    p.put(
        "raw.kscript",
        "export interface R { n: int }\nexport fn block(name: string): R => {n: 0}\nexport fn html(self: R, offset: int, source: string): R => self\n",
    );
    let d = p.code(
        "import './raw.kscript' as raw\nraw C {\n    ```html\n    <p>{nope}</p>\n    ```\n}\n",
    );
    assert_eq!(d["code"], "KS_VIEW", "{d}");
    // Two views are one too many, and a method named html is no view.
    let two = VIEW.replace(
        "    ```html",
        "    ```html\n<p>{count}</p><button on={up}>+</button>\n    ```\n    ```html",
    );
    assert_eq!(p.code(&two)["code"], "KS_VIEW");
    p.put(
        "main.test.kscript",
        &VIEW.replace("    action up()", "    fn html() => {}\n    action up()"),
    );
    assert_eq!(p.run(&["check", "main.test.kscript"]).0, Some(0));
}

#[test]
fn markup_that_nothing_compiles_is_refused_at_its_fence() {
    let p = Project::new("fence-unread");
    p.put(
        "text.kscript",
        "export fn escapeValue(value: any): string => \"{value}\"\n",
    );
    let import = "import './view.kscript' as view\n";
    for (case, source) in [
        ("no view library", VIEW.replace(import, "")),
        (
            "another library",
            VIEW.replace("./view.kscript", "./text.kscript"),
        ),
        // This name lifts nothing, so no view would exist.
        (
            "a lower-case name",
            VIEW.replace("component Counter", "component counter")
                .replace("let s: Counter = {count: 1, note: \"x\"}\n", ""),
        ),
    ] {
        let d = p.code(&source);
        assert_eq!(d["code"], "KS_VIEW", "{case} {d}");
        let start = d["start"].as_u64().unwrap() as usize;
        assert!(source[start..].starts_with("```html"), "{case} {d}");
    }
}

// A component action is one more way of calling a guarded method.
#[test]
fn a_guarded_component_action_is_refused() {
    let p = Project::new("guarded");
    p.put(
        "main.test.kscript",
        r#"import './comp.kscript' as component
fn mayBump(by: int): bool => by < 10
component Counter {
    count: int = 0
    fn add(by: int)->can(mayBump) {
        echo "effect"
        return {count: count + by}
    }
}
let s: Counter = {count: 1}
let refused = Counter.add(s, 50) catch Forbidden => s
echo refused.count
echo Counter.add(s, 2).count"#,
    );
    let output = p.ok(&["run", "main.test.kscript"])["output"].clone();
    assert_eq!(output, "1\neffect\n3");
}
