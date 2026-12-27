//! Optional interface fields: `name?: T` may be omitted from a literal or an
//! input and reads as `null`. Required fields and field types stay checked.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const TYPES: &str = r#"
export interface Page { size: int, after?: string }
export interface Reply { status: int, body: string, location?: string, page?: Page }
"#;

const MAIN: &str = r#"import "./types.kscript" as api
fn redirect(to: string): api.Reply => {status: 303, body: "", location: to}
fn plain(body: string): api.Reply => {status: 200, body: body}
fn show(r: api.Reply): string => "{r.status} {r.location ?? "-"} {r.page?.after ?? "-"}"
echo show(plain("ok"))
echo show(redirect("/next"))
echo show({status: 200, body: "", page: {size: 2}})
echo show({status: 200, body: "", page: {size: 2, after: "k"}})
echo show({status: 200, body: "", location: null})
let raw: map = {status: 404, body: "x"}
let reply: api.Reply = raw
echo show(reply)
let broken: map = {status: 200}
let failed: api.Reply = broken catch Type => {status: 0, body: "missing"}
echo failed.body
// The boundary never inserts the absent field, so the value is unchanged.
echo "{reply == raw} {reply}"
let r: api.Reply = {status: 1, body: "b"}
echo r
echo check({status: 1, body: "b", location: 3})
echo check({status: 1, body: "b", page: {size: "x"}})
fn check(input: map): string {
    let r: api.Reply = input catch Type => return "{err.path}|{err.expected}"
    return "ok"
}
fn maybe(r: api.Reply?): string => r?.location ?? "none"
echo maybe(null)
echo maybe(redirect("/m"))"#;

const EXPECTED: &str = "200 - -\n\
303 /next -\n\
200 - -\n\
200 - k\n\
200 - -\n\
404 - -\n\
missing\n\
true {status: 404, body: x}\n\
{status: 1, body: b}\n\
location|string\n\
page.size|int\n\
none\n\
/m";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-optional-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("types.kscript", TYPES);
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

    // The first diagnostic has this code and covers the last occurrence of
    // `offending` in the source.
    fn reject(&self, source: &str, code: &str, offending: &str) {
        self.put("main.test.kscript", source);
        let (_, data) = self.run(&["run", "main.test.kscript"]);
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
fn optional_fields_read_as_null_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", MAIN);
    let vm = p.ok(&["run", "main.test.kscript"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("optional{}", std::env::consts::EXE_SUFFIX);
    p.ok(&["build", "main.test.kscript", "--out", &exe]);
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{EXPECTED}\n").as_bytes());
}

#[test]
fn required_fields_and_types_stay_checked() {
    let p = Project::new("invalid");
    let head = "interface R { a: int, b?: string }\n";
    // A required field is still required beside an optional one.
    p.reject(
        &format!("{head}let r: R = {{b: \"x\"}}"),
        "KS_FIELD",
        "{b: \"x\"}",
    );
    // A given optional field keeps its type.
    p.reject(&format!("{head}let r: R = {{a: 1, b: 2}}"), "KS_TYPE", "2");
    // Reading it gives `string?`, which a `string` binding refuses.
    p.reject(
        &format!("{head}let r: R = {{a: 1}}\nlet s: string = r.b"),
        "KS_NULLABLE",
        "r.b",
    );
    // An unknown field is still unknown.
    p.reject(
        &format!("{head}let r: R = {{a: 1}}\necho r.c"),
        "KS_FIELD",
        "c",
    );
    // Only interface fields can be optional.
    p.put("main.test.kscript", "enum E { a?, b }\n");
    let (_, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_SYNTAX", "{data}");
    // A dynamic input missing a required field still fails at the boundary.
    p.put(
        "main.test.kscript",
        &format!("{head}let raw: map = {{b: \"x\"}}\nlet r: R = raw\necho r.a"),
    );
    let (_, data) = p.run(&["run", "main.test.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_FIELD", "{data}");
}

#[test]
fn optional_fields_complete_after_a_dot() {
    let p = Project::new("editor");
    let main = "import \"./types.kscript\" as api\nfn f(r: api.Reply): string => r.";
    p.put("main.kscript", main);
    let items = p.ok(&["complete", "main.kscript", &main.len().to_string()])["items"].clone();
    for field in ["body", "location", "page", "status"] {
        assert!(
            items.as_array().unwrap().contains(&field.into()),
            "{field}: {items}"
        );
    }
}

#[test]
fn interface_literal_keys_complete_required_first() {
    let p = Project::new("keys");
    let head = "import \"./types.kscript\" as api\ninterface R { a: int, b?: string, c: int }\n";
    for (source, expected) in [
        ("let r: R = {", vec!["a: ", "c: ", "b: "]),
        ("let r: R = {a: 1, ", vec!["c: ", "b: "]),
        ("let r: R = {a: f(1, 2), c: {x: 1}, ", vec!["b: "]),
        ("let r: R = {a: 1, b", vec!["b: "]),
        (
            "let r: api.Reply = {status: 1, ",
            vec!["body: ", "location: ", "page: "],
        ),
        ("let m = {", vec![]),
    ] {
        let main = format!("{head}{source}");
        p.put("main.kscript", &main);
        let items = p.ok(&["complete", "main.kscript", &main.len().to_string()])["items"].clone();
        assert_eq!(items, serde_json::json!(expected), "{source}");
    }
}
