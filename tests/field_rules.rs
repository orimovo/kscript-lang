// Plan step 14 (first slice): inline rules on struct fields, and boundary
// failures that list every failing field.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const HEADER: &str = "struct Signup {\n    name: string with { min: 2, max: 5, trim, lower }\n    age: int with { min: 18 }\n    password: hidden string with { min: 15 }\n    nick?: string with { max: 3 }\n}\n";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-rules-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Self(dir)
    }

    fn put(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }

    fn invoke(&self, command: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(command)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            json["result"].take()
        } else {
            json["diagnostics"][0].take()
        }
    }

    fn binary(&self) -> PathBuf {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let _ = fs::remove_file(&binary);
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        binary
    }

    // The VM and the standalone executable print the same lines.
    fn parity(&self, expected: &str) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 0)["output"], expected);
        let native = Command::new(self.binary()).output().unwrap();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    }

    // A failure at run time has the same code in both implementations.
    fn parity_fails(&self, code: &str) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 3)["code"], code);
        let native = Command::new(self.binary()).output().unwrap();
        let stderr = String::from_utf8(native.stderr).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
    }
}

#[test]
fn rules_apply_to_construction_literals_and_typed_values() {
    let app = Project::new(&format!(
        r#"{HEADER}
let a = Signup(name: "  Ann ", age: 18, password: "correct horse battery")
let b: Signup = {{name: "BO", age: 40, password: "correct horse battery", nick: null}}
echo a
echo b.name
echo a.name->upper()
"#
    ));
    app.parity("{age: 18, name: ann, nick: null, password: <hidden>}\nbo\nANN");
}

#[test]
fn every_boundary_runs_the_rules() {
    const BAD: &str = r#"{name: "ann", age: 3, password: "correct horse battery"}"#;
    for body in [
        // A dynamic constructor argument.
        r#"fn run(n: any) => Signup(name: "ann", age: n, password: "correct horse battery")
echo run(3)"#
            .to_owned(),
        format!("fn raw(): any => {BAD}\nlet s: Signup = raw()"),
        format!("fn raw(): any => [{BAD}]\nlet s: list<Signup> = raw()"),
        format!("struct Box {{ inner: Signup }}\nfn raw(): any => {{inner: {BAD}}}\nlet s: Box = raw()"),
        format!("fn use(s: Signup) => s.age\nfn raw(): any => {BAD}\necho use(raw())"),
        format!("fn make(v: any): Signup => v\necho make({BAD})"),
        format!("fn raw(): any => {BAD}->toJson()->parseJson()\nlet s: Signup = raw()"),
        // A copy of a checked value is checked again.
        r#"let a = Signup(name: "ann", age: 30, password: "correct horse battery")
fn use(s: Signup) => s.age
echo use(a->set("age", 3))"#
            .to_owned(),
        r#"let a = Signup(name: "ann", age: 30, password: "correct horse battery")
let copy: any = a->merge({age: 3})
let s: Signup = copy"#
            .to_owned(),
        r##"enum Event { joined(who: Signup) }
let raw: any = '{"#tag":"joined","who":{"name":"ann","age":3,"password":"correct horse battery"}}'->parseJson()
let e = Event.decode(raw)"##
            .to_owned(),
    ] {
        let app = Project::new(&format!("{HEADER}{body}\n"));
        app.parity_fails("KS_REFINEMENT");
    }
}

#[test]
fn a_caught_failure_lists_every_field_without_its_value() {
    let app = Project::new(&format!(
        r#"{HEADER}
struct Team {{ members: list<Signup>, size: int with {{ max: 1 }} }}
fn report(e: map) {{
    echo e.code
    echo e.path
    for f in e.errors {{ echo "{{f.path}} {{f.expected}} {{f.code}}" }}
    return null
}}
fn run(input: any) {{
    let t: Team? = input catch Type => report(err)
    echo t
}}
run('{{"size":9,"members":[{{"name":"éàüöïñ","age":"SECRET-AGE","password":"SECRET-pw"}}, 7, {{"age":30,"password":"correct horse battery"}}]}}'->parseJson())
"#
    ));
    app.parity(
        "KS_TYPE\nmembers[0].age\nmembers[0].age int KS_TYPE\nmembers[0].name string KS_REFINEMENT\nmembers[0].password string KS_REFINEMENT\nmembers[1] Signup KS_TYPE\nmembers[2].name string KS_FIELD\nsize int KS_REFINEMENT\nnull",
    );
    let output = app.invoke("run", &[], 0).to_string();
    for secret in ["SECRET", "éàü", "correct horse"] {
        assert!(!output.contains(secret), "{output}");
    }
}

#[test]
fn an_explicit_null_optional_field_is_not_listed() {
    let app = Project::new(
        r#"struct S { age: int with { min: 18 }, o?: int with { max: 2 } }
fn list(e: map) {
    for f in e.errors { echo f.path }
    return null
}
let raw: any = {age: 1, o: null}
let s: S? = raw catch Type => list(err)
"#,
    );
    app.parity("age");
}

#[test]
fn a_caught_failure_lists_at_most_64_fields() {
    let app = Project::new(
        r#"struct Item { n: int with { min: 1 } }
fn count(e: map) {
    echo e.errors.length
    return null
}
var items = []
for i in 0..200 { items = items->push({n: 0}) }
let raw: any = items
let all: list<Item>? = raw catch Type => count(err)
"#,
    );
    app.parity("64");
}

#[test]
fn literals_and_defaults_fail_at_compile_time_with_exact_spans() {
    for (body, code, bad) in [
        (
            r#"let s: Signup = {name: "é", age: 30, password: "correct horse battery"}"#,
            "KS_REFINEMENT",
            r#""é""#,
        ),
        (
            r#"let s = Signup(name: "ann", age: 17, password: "correct horse battery")"#,
            "KS_REFINEMENT",
            "17",
        ),
        (
            r#"let s: Signup = {name: "ann", age: 30, password: "short"}"#,
            "KS_REFINEMENT",
            r#""short""#,
        ),
        (
            "struct D { n: int with { min: 2 } = 1 }",
            "KS_REFINEMENT",
            "1",
        ),
        ("struct D { n: float with { min: 1 } }", "KS_TYPE", "with"),
        ("struct D { n: Signup with { min: 1 } }", "KS_TYPE", "with"),
        (
            "struct D { n: int with { trim } }",
            "KS_REFINEMENT",
            "n: int with { trim }",
        ),
        (
            "struct D { n: int with { min: 2, max: 1 } }",
            "KS_REFINEMENT",
            "n: int with { min: 2, max: 1 }",
        ),
        (
            "struct D { n: string with { hidden: true } }",
            "KS_SYNTAX",
            "hidden",
        ),
        ("struct D { n: int with { } }", "KS_SYNTAX", "{"),
        (
            "interface D { n: int with { min: 1 } }",
            "KS_SYNTAX",
            "with",
        ),
    ] {
        let source = format!("{HEADER}// 🧭 π\n{body}\n").replace('\n', "\r\n");
        let app = Project::new(&source);
        let diagnostic = app.invoke("check", &[], 3);
        assert_eq!(diagnostic["code"], code, "{body}: {diagnostic}");
        let start = source.rfind(body).unwrap() + body.rfind(bad).unwrap();
        assert_eq!(diagnostic["start"], start, "{body}: {diagnostic}");
        assert_eq!(diagnostic["end"], start + bad.len(), "{body}: {diagnostic}");
    }
}

#[test]
fn a_function_named_like_a_tagged_enum_keeps_its_default() {
    let app = Project::new(
        "enum E { v(x: int), k(n: int) }\nfn E(v: int = 5) => v\necho E()\necho E(7)\n",
    );
    app.parity("5\n7");
}

// The exported-type example in docs/native-types.md, as written.
#[test]
fn the_documented_exported_type_example_runs() {
    let doc = include_str!("../docs/native-types.md").replace("\r\n", "\n");
    let after = doc.split("// postcodes.kscript\n").nth(1).unwrap();
    let library = after.split("```").next().unwrap();
    let script = after.split("```kscript fragment\n").nth(1).unwrap();
    let app = Project::new(script.split("```").next().unwrap());
    app.put("postcodes.kscript", library);
    app.parity("SW1A 1AA");
}

#[test]
fn imported_and_composed_fields_keep_their_rules() {
    let app = Project::new(
        r#"import "./m.kscript" as m
fn run(n: any) {
    let u = m.User(name: "ann", age: n)
    echo u.age
}
run(20)
let raw: any = {name: "ann", age: 3}
fn path(e: map) {
    echo e.path
    return null
}
let bad: m.User? = raw catch Type => path(err)
"#,
    );
    app.put(
        "m.kscript",
        "export struct Aged { age: int with { min: 18 } }\nexport struct User with [Aged] { name: string with { min: 2 } }\n",
    );
    app.parity("20\nage");
    app.put(
        "main.kscript",
        "import \"./m.kscript\" as m\nfn run(n: any) => m.User(name: \"ann\", age: n)\necho run(3)\n",
    );
    app.parity_fails("KS_REFINEMENT");
    // A composing type cannot drop a rule by declaring the field again.
    app.put(
        "main.kscript",
        "struct Aged { age: int with { min: 18 } }\nstruct Loose with [Aged] { age: int }\n",
    );
    assert_eq!(app.invoke("check", &[], 3)["code"], "KS_DUPLICATE");
}

#[test]
fn describe_lists_rules_but_not_those_of_hidden_fields() {
    let app = Project::new(&format!(
        "{HEADER}struct K {{ key: hidden string with {{ oneOf: ['SECRET-KEY'] }} }}\n"
    ));
    let described = app.invoke("describe", &[], 0);
    let text = described.to_string();
    assert!(!text.contains("SECRET-KEY"), "{text}");
    assert!(!text.contains('#'), "{text}");
    let signup = described["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Signup")
        .unwrap();
    assert_eq!(
        signup["rules"],
        json!({
            "name": {"min": 2, "max": 5},
            "age": {"min": 18, "max": null},
            "nick": {"min": null, "max": 3},
        })
    );
    assert_eq!(signup["fields"]["age"], "int");

    let app = Project::new(
        "struct Aged { age: int with { min: 18 }, pin: hidden string with { min: 4 } }\nstruct User with [Aged] { name: string }\n",
    );
    let described = app.invoke("describe", &[], 0);
    let user = described["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "User")
        .unwrap();
    assert_eq!(user["rules"], json!({"age": {"min": 18, "max": null}}));
}

#[cfg(feature = "fmt")]
#[test]
fn formatting_keeps_field_rules_on_their_line() {
    let source = "struct D {\n    n: int with { min: 2, max: 3 }\n}";
    let app = Project::new(source);
    assert_eq!(app.invoke("fmt", &["--env", "dev"], 0)["formatted"], source);
}
