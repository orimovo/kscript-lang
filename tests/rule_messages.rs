// An own message on a declared rule, and the name of the rule that failed.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-rule-messages-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Script(dir)
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut message: Value = serde_json::from_slice(&output.stdout).unwrap();
        match (status, action) {
            (0, "describe") => message,
            (0, _) => message["result"].take(),
            _ => message["diagnostics"][0].take(),
        }
    }

    // The VM and the standalone executable print the same lines.
    fn prints(&self, lines: &[&str]) {
        let vm = self.invoke("run", &[], 0);
        let text = lines.join("\n");
        assert_eq!(vm["output"], text.as_str());
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        let native = Command::new(binary).output().unwrap();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{text}\n").as_bytes());
    }
}

// Each line is `path|rule|message` of one entry of `errors`.
const REPORT: &str = r#"fn raw(value: any): any => value
fn report(error: map): string {
    for field in error.errors {
        let rule = field->get("rule") ?? "-"
        let message = field->get("message") ?? "-"
        echo "{field.path}|{rule}|{message}"
    }
    return "refused"
}
"#;

#[test]
fn each_rule_of_a_type_names_itself_and_gives_its_message() {
    let script = Script::new(&format!(
        r#"{REPORT}type Code with [string] {{
    min: 3 else "short"
    max: 5 else "long"
    pattern: /[a-z]+/ else "letters"
    not: ["root"] else "taken"
}}
type Count with [int] {{ min: 1, max: 9 else "many" }}
type Unit with [string] {{ oneOf: ["kg", "m"] else "unit" }}
struct Form {{ a: Code, b: Code, c: Code, d: Code, e: Count, f: Count, g: Unit }}
fn read(input: any): string {{
    let form: Form = raw(input) catch Type => return report(err)
    return form.a
}}
echo read({{a: "ab", b: "abcdef", c: "ab1", d: "root", e: 0, f: 10, g: "x"}})"#
    ));
    script.prints(&[
        "a|min|short",
        "b|max|long",
        "c|pattern|letters",
        "d|not|taken",
        "e|min|-",
        "f|max|many",
        "g|oneOf|unit",
        "refused",
    ]);
}

#[test]
fn field_rules_and_rules_between_fields_give_their_messages() {
    let script = Script::new(&format!(
        r#"{REPORT}struct Stay {{
    name: string with {{ min: 2 else "name", trim }}
    starts: int
    ends: int with {{ max: 30 else "late" }}
    rule starts < ends else "order"
    rule starts > 0
}}
fn read(input: any): string {{
    let stay: Stay = raw(input) catch Type => return report(err)
    return stay.name
}}
echo read({{name: " a ", starts: -5, ends: -9}})
echo read({{name: "Ada", starts: 40, ends: 41}})"#
    ));
    // A broken rule between fields has no name, only its message.
    script.prints(&[
        "name|min|name",
        "|-|order",
        "|-|-",
        "refused",
        "ends|max|late",
        "refused",
    ]);
}

#[test]
fn a_type_failure_of_another_kind_names_no_rule() {
    let script = Script::new(&format!(
        r#"{REPORT}type Code with [string] {{ min: 3 else "short" }}
struct Form {{ a: Code, b: Code }}
fn read(input: any): string {{
    let form: Form = raw(input) catch Type => return report(err)
    return form.a
}}
echo read({{a: [1]}})"#
    ));
    script.prints(&["a|-|-", "b|-|-", "refused"]);
}

#[test]
fn a_literal_that_breaks_a_rule_fails_check_with_the_message() {
    for source in [
        "type Code with [string] { min: 3 else \"Use 3 letters or more\" }\nlet a: Code = \"ab\"",
        "type Code with [string] { min: 3 else \"Use 3 letters or more\" }\nconst A: Code = \"ab\"",
        "struct Form { a: string with { min: 3 else \"Use 3 letters or more\" } }\necho Form(a: \"ab\").a",
    ] {
        let found = Script::new(source).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_REFINEMENT", "{found}");
        assert_eq!(found["message"], "Use 3 letters or more", "{found}");
    }
}

#[test]
fn a_message_is_quoted_text_after_a_check() {
    for rules in [
        "min: 3 else short",
        "min: 3 else 4",
        "min: 3 else \"\"",
        "min: 3 else \"a {1} b\"",
        "trim else \"short\"",
        "else \"short\"",
    ] {
        let script = Script::new(&format!("type Code with [string] {{ {rules} }}\n"));
        let found = script.invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_SYNTAX", "{rules}: {found}");
    }
    let long = "a".repeat(257);
    let script = Script::new(&format!(
        "type Code with [string] {{ min: 3 else \"{long}\" }}\n"
    ));
    assert_eq!(script.invoke("check", &[], 3)["code"], "KS_SYNTAX");
}

#[test]
fn describe_lists_the_messages() {
    let script = Script::new(
        "type Code with [string] { min: 3 else \"short\" }\n\
         struct Stay { name: string with { max: 9 else \"long\" }, a: int, b: int\n\
         rule a < b else \"order\" }\n",
    );
    let found = script.invoke("describe", &[], 0);
    let text = found.to_string();
    for part in [
        r#""messages":{"min":"short"}"#,
        r#""messages":{"max":"long"}"#,
        r#""message":"order""#,
        r#""rule":"a < b""#,
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
}
