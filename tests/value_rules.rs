//! F21: field flags reach a library's field hook as data, and the record type
//! carries the value rules.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, unique?: bool }
export interface Model { table: string, desc: string }
export fn block(name: string, table: string): Model => {table: table, desc: ""}
export fn field(self: Model, name: string, type: FieldType): Model {
    return {table: self.table, desc: self.desc + name + (type.unique == true ? "!" : "") + ";"}
}
"#;
const PLAIN: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export fn block(name: string, table: string): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
"#;
const HEAD: &str =
    "import './orm.kscript' as model\ntype Username with [string] { trim, lower, min: 5 }\n";

struct Project(PathBuf);

impl Project {
    fn new(name: &str, orm: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-value-rules-{}-{name}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("orm.kscript"), orm).unwrap();
        Self(root)
    }
    fn run(&self, source: &str, action: &str, status: i32) -> Value {
        fs::write(self.0.join("main.test.kscript"), source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.test.kscript"])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(if status == 3 {
                crate::support::stopped(action)
            } else {
                status
            }),
            "{output:?}"
        );
        let mut data: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            data["result"].take()
        } else {
            data["diagnostics"][0].take()
        }
    }
    fn reject(&self, source: &str, code: &str, offending: &str) {
        let diag = self.run(source, "check", 3);
        assert_eq!(diag["code"], code, "{diag}");
        let start = source.rfind(offending).unwrap();
        assert_eq!(diag["start"], start, "{diag}");
        assert_eq!(diag["end"], start + offending.len(), "{diag}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn field_flags_reach_the_hook_as_data() {
    let p = Project::new("flags", ORM);
    let source = format!(
        "{HEAD}model User(table: \"users\") {{\n    username: Username(unique)\n    age: int\n    nick: string?(unique)\n}}\necho User.desc"
    );
    assert_eq!(p.run(&source, "run", 0)["output"], "username!;age;nick!;");
}

#[test]
fn unknown_duplicate_and_unsupported_flags_point_at_the_flag() {
    let p = Project::new("bad", ORM);
    let model = |body: &str| format!("{HEAD}model User(table: \"users\") {{\n    {body}\n}}\n");
    p.reject(&model("a: Username(shiny)"), "KS_ARGUMENT", "shiny");
    p.reject(
        &model("a: Username(unique, unique)"),
        "KS_DUPLICATE",
        "unique",
    );
    // `nullable` and other required members are not flags.
    p.reject(&model("a: Username(nullable)"), "KS_ARGUMENT", "nullable");
    // A library without the optional member rejects the flag.
    let plain = Project::new("plain", PLAIN);
    plain.reject(&model("a: Username(unique)"), "KS_ARGUMENT", "unique");
}

const RULES: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, rule?: list }
export interface Model { table: string, desc: string }
export fn block(name: string, table: string): Model => {table: table, desc: ""}
export fn field(self: Model, name: string, type: FieldType): Model {
    let rule: list = type.rule ?? []
    let text = rule.length == 0 ? "-" : "{rule[0]}:{rule[1]}:{rule[2]}:{rule[3]}:{rule[4]}:{rule.length - 5}"
    return {table: self.table, desc: self.desc + name + "=" + text + ";"}
}
"#;

#[test]
fn field_rules_reach_the_hook_as_data() {
    let p = Project::new("rules", RULES);
    let source = "import './orm.kscript' as model\ntype Username with [string] { trim, lower, pattern: '[a-z]+', min: 5, max: 20, not: [\"admin\", \"root\"] }\nenum Role { admin, user }\nmodel User(table: \"users\") {\n    username: Username\n    role: Role\n    age: int\n}\necho User.desc";
    assert_eq!(
        p.run(source, "run", 0)["output"],
        "username=5:20:false:3:[a-z]+:2;role=null:null:true:0:null:2;age=-;"
    );
    // A first slash always means `/pattern/flags`.
    let source = "import './orm.kscript' as model\ntype A with [string] { pattern: '/a/i' }\ntype B with [string] { pattern: /a/i }\nmodel User(table: \"users\") {\n    a: A\n    b: B\n}\necho User.desc";
    assert_eq!(
        p.run(source, "run", 0)["output"],
        "a=null:null:false:0:\\/a\\/i:0;b=null:null:false:0:/a/i:0;"
    );
}
