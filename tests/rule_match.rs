// `rule match`, `not in` and the `any` catch-all.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const PAYMENT: &str = r#"enum Method { card, sepa, cash }
struct Payment {
    method: Method
    country: string
    zip?: string with { max: 5 }
    vatNumber?: string
    rule match (method, country) {
        where method == "card" and country in ["US", "CA"] => [zip]
        where method == "card" => []
        where method == "sepa" => refuse
        any => [vatNumber]
    }
}
fn report(error: map) {
    for field in error.errors {
        let names = field->get("fields") ?? []
        echo "{field.path}|{field.code}|{names->join(",")}"
    }
    return null
}
fn read(text: string) {
    let p: Payment? = text->parseJson() catch Type => report(err)
    if p != null { echo "ok" }
}
"#;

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
            "ks-rule-match-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Self(dir)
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

    // The VM and the standalone executable print the same lines.
    fn parity(&self, expected: &str) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 0)["output"], expected);
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        let native = Command::new(binary).output().unwrap();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    }
}

// The error, whose span must start at `at` and cover it.
fn fails(source: &str, code: &str, at: &str) -> Value {
    let error = Project::new(source).invoke("check", &[], 3);
    assert_eq!(error["code"], code, "{source}\n{error}");
    let start = error["start"].as_u64().unwrap() as usize;
    let end = error["end"].as_u64().unwrap() as usize;
    assert_eq!(&source[start..end], at, "{source}\n{error}");
    error
}

fn rule(body: &str) -> String {
    format!(
        "enum Method {{ card, sepa }}\nstruct R {{\n    m: Method\n    n?: Method\n    on: bool\n    s: string\n    i: int\n    f: float\n    l: list<int>\n    p: private int = 1\n    a?: int\n    b?: list<int>\n    {body}\n}}\n"
    )
}

#[test]
fn the_first_line_that_applies_decides() {
    let app = Project::new(&format!(
        r#"{PAYMENT}
read('{{"method": "card", "country": "US"}}')
read('{{"method": "card", "country": "US", "zip": "90210"}}')
read('{{"method": "card", "country": "FR"}}')
read('{{"method": "sepa", "country": "FR", "vatNumber": "x"}}')
read('{{"method": "cash", "country": "FR"}}')
read('{{"method": "cash", "country": "FR", "vatNumber": "x"}}')
read('{{"method": "card", "country": "US", "zip": "too-long"}}')
read('{{"method": "cash", "country": "FR", "zip": "too-long"}}')
read('{{"method": "card"}}')
"#
    ));
    // Missing fields are named alone, a refusal names the tested ones, and a
    // field that failed its own check is reported once.
    app.parity(
        "|KS_REFINEMENT|zip\nok\nok\n|KS_REFINEMENT|method,country\n|KS_REFINEMENT|vatNumber\nok\nzip|KS_REFINEMENT|\nzip|KS_REFINEMENT|\n|KS_REFINEMENT|vatNumber\ncountry|KS_FIELD|",
    );
}

#[test]
fn null_and_every_result_work_in_composed_structs_and_constructors() {
    let app = Project::new(
        r#"struct Base {
    kind?: string
    open: bool
    a?: int
    b?: list<int>
    rule match (kind, open) {
        where kind == null and open == true => refuse
        where kind == null => [a, b],
        where kind not in ["x", "y;", ","] => []
        where open != false => [b]
        any => []
    }
}
struct Whole with [Base] { note: string }
fn report(error: map) {
    for field in error.errors { echo "{field.expected}|{field.fields->join(",")}" }
    return null
}
fn read(text: string) {
    let p: Whole? = text->parseJson() catch Type => report(err)
    if p != null { echo "ok" }
}
read('{"open": true, "note": ""}')
read('{"open": false, "note": ""}')
read('{"open": false, "note": "", "a": 1, "b": []}')
read('{"open": true, "note": "", "kind": "z"}')
read('{"open": true, "note": "", "kind": "y;"}')
read('{"open": false, "note": "", "kind": ","}')
echo Base(kind: "z", open: true).kind
"#,
    );
    app.parity("Whole|kind,open\nWhole|a,b\nok\nok\nWhole|b\nok\nz");
    let app = Project::new(&format!(
        "{PAYMENT}let p = Payment(method: \"card\", country: \"US\")\n"
    ));
    app.invoke("check", &[], 0);
    assert_eq!(app.invoke("run", &[], 3)["code"], "KS_REFINEMENT");
}

#[test]
fn a_forgotten_combination_is_named_at_the_closing_brace() {
    for (body, missing, arm) in [
        (
            "rule match (m, on) { where m == \"card\" => [] where on == true => refuse }",
            "m == \"sepa\" and on == false",
            "where m == \"sepa\" and on == false",
        ),
        // A field that makes no difference is left out.
        (
            "rule match (on, m) { where m == \"card\" => [] }",
            "m == \"sepa\"",
            "where m == \"sepa\"",
        ),
        (
            "rule match (n) { where n in [\"card\", \"sepa\"] => [] }",
            "n == null",
            "where n == null",
        ),
        // Text and integers have no last value, so only `any` is offered.
        (
            "rule match (s) { where s in [\"a\", \"\\{b\"] => [] where s == \"c\" => [] }",
            "s not in [\"a\", \"\\{b\", \"c\"]",
            "any",
        ),
        (
            "rule match (i) { where i == -1 => [] }",
            "i not in [-1]",
            "any",
        ),
    ] {
        let error = fails(&rule(body), "KS_MATCH", "}");
        assert_eq!(error["missing"], json!([missing]), "{body}");
        assert_eq!(error["arms"], json!([arm]), "{body}");
        // The suggested line completes the rule.
        let fixed = format!("{} {arm} => refuse }}", body.strip_suffix(" }").unwrap());
        Project::new(&rule(&fixed)).invoke("check", &[], 0);
    }
    for body in [
        "rule match (m) { where m == \"card\" => [] where m != \"card\" => [a] }",
        "rule match (s) { where s in [\"a\"] => [] where s not in [\"a\"] => refuse }",
        "rule match (on, m) { where on == true => [] where m == \"card\" => [] where m == \"sepa\" => [] }",
        "rule match (i) { any => [a, b] }",
    ] {
        Project::new(&rule(body)).invoke("check", &[], 0);
    }
}

#[test]
fn a_line_that_can_never_apply_is_unreachable() {
    for (body, at) in [
        (
            "rule match (m) { where m == \"card\" => [] where m in [\"card\"] => [a] any => [] }",
            "where m in [\"card\"]",
        ),
        // Covered by two earlier lines together.
        (
            "rule match (m, on) { where on == true => [] where on == false => [] where m == \"card\" => refuse }",
            "where m == \"card\"",
        ),
        (
            "rule match (m) { where m != \"card\" => [] where m == \"card\" => [] any => refuse }",
            "any",
        ),
        (
            "rule match (m) { any => [] where m == \"card\" => [a] }",
            "where m == \"card\"",
        ),
        (
            "rule match (s) { where s == \"a\" and s == \"b\" => [] any => [] }",
            "where s == \"a\" and s == \"b\"",
        ),
        (
            "rule match (m) { where m == null => [] any => [] }",
            "where m == null",
        ),
    ] {
        fails(&rule(body), "KS_UNREACHABLE", at);
    }
}

#[test]
fn a_malformed_rule_match_fails_at_its_span() {
    let line = |test: &str| format!("rule match (m, s) {{ where {test} => [] any => [] }}");
    for (body, code, at) in [
        (
            line("m == \"card\" or s == \"a\""),
            "KS_SYNTAX",
            "m == \"card\" or s == \"a\"",
        ),
        (line("not m == \"card\""), "KS_SYNTAX", "not m == \"card\""),
        (line("\"card\" == m"), "KS_SYNTAX", "\"card\" == m"),
        (line("s > \"a\""), "KS_SYNTAX", "s > \"a\""),
        (line("s == m"), "KS_SYNTAX", "s == m"),
        (line("s == len(m)"), "KS_SYNTAX", "s == len(m)"),
        (line("s in m"), "KS_SYNTAX", "s in m"),
        (line("s in []"), "KS_SYNTAX", "[]"),
        (line("s"), "KS_SYNTAX", "s"),
        (line("i == 1"), "KS_FIELD", "i"),
        (line("m == \"crad\""), "KS_ENUM", "\"crad\""),
        (line("s in [\"a\", 1]"), "KS_TYPE", "s in [\"a\", 1]"),
        ("rule match (gone) { any => [] }".into(), "KS_FIELD", "gone"),
        ("rule match (f) { any => [] }".into(), "KS_TYPE", "f"),
        ("rule match (l) { any => [] }".into(), "KS_TYPE", "l"),
        ("rule match (p) { any => [] }".into(), "KS_PRIVATE", "p"),
        ("rule match (m) { any => [p] }".into(), "KS_PRIVATE", "p"),
        (
            "rule match (m) { any => [gone] }".into(),
            "KS_FIELD",
            "gone",
        ),
        // It is always given, so requiring it says nothing.
        ("rule match (m) { any => [s] }".into(), "KS_TYPE", "s"),
        ("rule match (m, m) { any => [] }".into(), "KS_SYNTAX", "m"),
        ("rule match (m) { any => [a, a] }".into(), "KS_SYNTAX", "a"),
        ("rule match () { any => [] }".into(), "KS_SYNTAX", "("),
        ("rule match (m) { }".into(), "KS_SYNTAX", "}"),
        ("rule match (m) { any => null }".into(), "KS_SYNTAX", "null"),
        ("rule match (m) { _ => [] }".into(), "KS_SYNTAX", "_"),
        (
            "rule match (m) { \"card\" => [] }".into(),
            "KS_SYNTAX",
            "\"card\"",
        ),
        ("rule match (m) { any [] }".into(), "KS_SYNTAX", "["),
    ] {
        fails(&rule(&body), code, at);
    }
    // Hostile sizes end with a limit, not a long search.
    let mut names = String::new();
    let mut fields = String::new();
    for i in 0..8 {
        fields += &format!("    e{i}: E\n");
        names += &format!("e{i}, ");
    }
    let mut lines = String::new();
    for i in 0..31 {
        let (a, b) = (i % 8, (i * 3 + 1) % 8);
        if a != b {
            lines += &format!(
                "where e{a} == \"v{i}\" and e{b} == \"v{}\" => []\n",
                (i * 7) % 31
            );
        }
    }
    let members: Vec<String> = (0..31).map(|i| format!("v{i}")).collect();
    let source = format!(
        "enum E {{ {} }}\nstruct R {{\n{fields}    rule match ({names}) {{\n{lines}any => [] }}\n}}\n",
        members.join(", ")
    );
    let error = Project::new(&source).invoke("check", &[], 3);
    assert_eq!(error["code"], "KS_LIMIT");
}

#[test]
fn lists_work_in_plain_rules_and_expressions() {
    let app = Project::new(
        r#"struct R {
    s?: string
    i: int
    rule s in ["a", "b", null]
    rule i not in [1, -2] or s == "a"
}
fn report(error: map) {
    for field in error.errors { echo field.fields->join(",") }
    return null
}
let a: R? = '{"s": "c", "i": 1}'->parseJson() catch Type => report(err)
let b: R? = '{"i": -2}'->parseJson() catch Type => report(err)
echo R(s: "a", i: 1).i
let xs = [1, 2]
let type = 3
echo 3 not in xs
echo 1 not in xs and true
echo type not in xs
type not in xs or report({errors: []}) == null
if 1 + 1 not in xs { echo "no" } else { echo "yes" }
echo "z" not in "abc" ? "out" : "in"
"#,
    );
    app.parity("s\ni,s\ni,s\n1\ntrue\nfalse\ntrue\nyes\nout");
    for (body, code, at) in [
        ("rule s in l", "KS_SYNTAX", "s in l"),
        ("rule 1 in [1]", "KS_SYNTAX", "1 in [1]"),
        ("rule i not in [s]", "KS_SYNTAX", "s"),
        ("rule i not in [\"a\"]", "KS_TYPE", "i not in [\"a\"]"),
    ] {
        fails(&rule(body), code, at);
    }
}

#[test]
fn any_is_the_catch_all_and_still_a_type_name() {
    let app = Project::new(
        r#"enum Look { found(id: int, name: string), missing, stale }
enum Filter { any, open, shut }
fn a(r: Look): int => match r {
    Look.found(id, any) => id
    any => 0
}
fn b(r: Look): string => match r {
    Look.found(any, any) => "found"
    _ => "other"
}
fn c(x: any): any => match x { 1 => "one", any => x }
fn d(f: Filter): int => match f {
    Filter.any => 1
    any => 2
}
fn e(f: Filter): int => match f { Filter.any => 1, open => 2, shut => 3 }
let raw: any = 1
let list: list<any> = [1, "x"]
echo a(Look.found(id: 4, name: "n"))
echo a(Look.stale)
echo b(Look.found(id: 4, name: "n"))
echo c(raw)
echo c(list[1])
echo d(Filter.any)
echo d(Filter.shut)
echo e(Filter.shut)
"#,
    );
    app.parity("4\n0\nfound\none\nx\n1\n2\n3");
    const FILTER: &str = "enum Filter { any, open }\n";
    // A bare `any` could mean the variant, so it has to be qualified.
    fails(
        &format!("{FILTER}fn f(x: Filter) => match x {{ open => 1, any => 2 }}"),
        "KS_ENUM",
        "any",
    );
    fails(
        &format!("{FILTER}fn f(x: Filter) => match x {{ Filter.any => 1, open => 2, any => 3 }}"),
        "KS_UNREACHABLE",
        "any",
    );
    // A skipped payload field is not a name in the arm.
    let app = Project::new(
        "enum Look { found(id: int), gone }\nfn f(r: Look) => match r { Look.found(any) => any, Look.gone => 1 }\n",
    );
    app.invoke("check", &[], 3);
}

#[test]
fn an_arm_that_skips_with_any_cannot_read_an_outer_any() {
    const LOOK: &str = "enum Look { found(id: int), pair(a: int, b: int), gone }\n";
    for (arm, at) in [
        ("Look.found(any) => any", "any"),
        ("Look.found(any) => \"{any}\"", "any"),
        ("Look.pair(any, n) => n + any", "any"),
        ("Look.found(any) => (fn() => any)()", "any"),
        ("Look.found(any) => any()", "any"),
        ("Look.found(any) => match 1 { 1 => any, _ => 0 }", "any"),
    ] {
        for outer in ["let any = 1\n", "fn any(): int => 1\n"] {
            let source = format!(
                "{LOOK}{outer}let r = Look.found(id: 9)\necho match r {{ {arm}, _ => 0 }}\n"
            );
            let error = Project::new(&source).invoke("check", &[], 3);
            assert_eq!(error["code"], "KS_NAME", "{source}");
            let start = error["start"].as_u64().unwrap() as usize;
            assert!(source[start..].starts_with(at), "{source}\n{error}");
            assert!(start > source.find("=>").unwrap(), "{source}");
        }
    }
    // Another arm, the code after it and a new `any` inside it are untouched.
    let app = Project::new(&format!(
        "{LOOK}let any = 1\nfn f(r: Look, x: int): int => match r {{ Look.found(any) => (fn(any: int): int => any)(x), Look.gone => 3, any => x }}\nlet r = Look.gone\necho match r {{ Look.found(any) => 0, _ => any }}\necho any\necho f(Look.found(id: 9), 5)\n"
    ));
    app.parity("1\n1\n5");
}

#[test]
fn a_literal_the_field_never_holds_is_refused() {
    let source = |line: &str| {
        format!(
            "enum M {{ card }}\ntype Code with [string] {{ upper, max: 3 }}\nstruct R {{\n    s: string with {{ trim, lower }}\n    c?: Code\n    h: handle\n    t: hidden string with {{ min: 2 }}\n    n: int with {{ min: 0, max: 9 }}\n    i: int\n    f: float\n    m: M\n    {line}\n}}\n"
        )
    };
    for (test, code, at) in [
        ("s == \"Root\"", "KS_REFINEMENT", "\"Root\""),
        ("s != \" root\"", "KS_REFINEMENT", "\" root\""),
        ("c in [\"US\", \"ca\"]", "KS_REFINEMENT", "\"ca\""),
        ("c not in [\"LONG\"]", "KS_REFINEMENT", "\"LONG\""),
        ("h == \"bob\"", "KS_REFINEMENT", "\"bob\""),
        ("t == \"x\"", "KS_REFINEMENT", "\"x\""),
        ("n == -1", "KS_REFINEMENT", "-1"),
        ("i == 1.5", "KS_TYPE", "1.5"),
        ("i in [1, 2.0]", "KS_TYPE", "2.0"),
        ("i != -1.5", "KS_TYPE", "-1.5"),
        ("m == \"crad\"", "KS_ENUM", "\"crad\""),
    ] {
        let field = &test[..1];
        fails(&source(&format!("rule {test}")), code, at);
        fails(
            &source(&format!(
                "rule match ({field}) {{ where {test} => refuse any => [] }}"
            )),
            code,
            at,
        );
    }
    fails(&source("rule \"Root\" == s"), "KS_REFINEMENT", "\"Root\"");
    for line in [
        "rule s == \"root\" or c == null or c == \"US\" or h == \"@bob\"",
        // Ordering and a float field take any number.
        "rule i > 0.5 or f == 1 or n > -1 or f in [1, 2.5]",
        "rule match (s, h) { where s == \"root\" => refuse where h in [\"@Bob\"] => refuse any => [] }",
    ] {
        Project::new(&source(line)).invoke("check", &[], 0);
    }
    // Both spellings are one handle, so the second line never applies.
    fails(
        &source("rule match (h) { where h == \"@Bob\" => [] where h == @bob => refuse any => [] }"),
        "KS_UNREACHABLE",
        "where h == @bob",
    );
    // The refusal a lost test would have skipped.
    let app = Project::new(
        "struct R {\n    s: string with { trim, lower }\n    h: handle\n    rule match (s, h) { where s == \"root\" => refuse where h == \"@Bob\" => refuse any => [] }\n}\nfn go(t: string) {\n    let r: R? = t->parseJson() catch Type => null\n    echo r == null\n}\ngo('{\"s\": \" ROOT\", \"h\": \"@a\"}')\ngo('{\"s\": \"x\", \"h\": \"@BOB\"}')\ngo('{\"s\": \"x\", \"h\": \"@a\"}')\n",
    );
    app.parity("true\ntrue\nfalse");
}

#[test]
fn long_field_lists_stop_early() {
    let names = |count: usize| {
        let names: Vec<String> = (0..count).map(|i| format!("a{i}")).collect();
        names.join(", ")
    };
    fails(
        &rule(&format!("rule match ({}) {{ any => [] }}", names(5_000))),
        "KS_SYNTAX",
        "a8",
    );
    fails(
        &rule(&format!("rule match (m) {{ any => [{}] }}", names(5_000))),
        "KS_SYNTAX",
        "a64",
    );
}

#[test]
fn describe_lists_the_lines_unless_they_test_a_hidden_field() {
    let app = Project::new(&format!(
        "{PAYMENT}struct Login {{
    kind: hidden string
    on: bool
    token?: hidden string
    rule match (kind) {{ where kind == \"root\" => refuse any => [] }}
    rule match (on) {{ where on == true => [token] any => [] }}
}}
"
    ));
    let types = app.invoke("describe", &[], 0)["types"].take();
    let find = |name: &str| {
        let all = types.as_array().unwrap();
        all.iter().find(|t| t["name"] == name).unwrap()["crossFieldRules"].clone()
    };
    assert_eq!(
        find("Payment"),
        json!([{
            "fields": ["method", "country", "zip", "vatNumber"],
            "match": ["method", "country"],
            "lines": [
                {"where": "method == \"card\" and country in [\"US\", \"CA\"]", "requires": ["zip"]},
                {"where": "method == \"card\"", "requires": []},
                {"where": "method == \"sepa\"", "refuse": true},
                {"any": true, "requires": ["vatNumber"]},
            ],
        }])
    );
    assert_eq!(
        find("Login"),
        json!([{
            "fields": ["on", "token"],
            "match": ["on"],
            "lines": [
                {"where": "on == true", "requires": ["token"]},
                {"any": true, "requires": []},
            ],
        }])
    );
}

#[test]
fn completion_knows_each_place_in_a_rule_match() {
    let head = "enum Method { card, sepa }\nstruct Base { base?: int }\nstruct P with [Base] {\n    method: Method\n    on: bool\n    tags: list<int>\n    zip?: string\n    secret?: private string\n    rule ";
    for (typed, expected) in [
        ("", json!(["match", "method", "on", "zip", "base"])),
        ("match (", json!(["method", "on", "zip", "base"])),
        ("match (method, ", json!(["on", "zip", "base"])),
        ("match (method) {\n        ", json!(["where", "any"])),
        (
            "match (method, on) {\n        where ",
            json!(["method", "on"]),
        ),
        (
            "match (method) {\n        where method == ",
            json!(["\"card\"", "\"sepa\""]),
        ),
        (
            "match (method) {\n        where method not in [\"card\", ",
            json!(["\"sepa\""]),
        ),
        (
            "match (on) {\n        where on != ",
            json!(["true", "false"]),
        ),
        (
            "match (on) {\n        where on == true => ",
            json!(["refuse"]),
        ),
        (
            "match (on) {\n        where on == true => [",
            json!(["zip", "base"]),
        ),
        (
            "match (on) {\n        where on == true => [zip]\n        a",
            json!(["any"]),
        ),
    ] {
        let source = format!("{head}{typed}");
        let app = Project::new(&source);
        let found = app.invoke("complete", &[&source.len().to_string()], 0);
        assert_eq!(found["items"], expected, "{typed}");
    }
}
