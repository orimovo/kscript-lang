// Plan step 27: declarative cross-field rules on structs.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const UNIT: &str = r#"struct Unit {
    health: string
    sitePort: int with { min: 0 }
    name?: string with { max: 3 }
    rule health == "" or sitePort > 0
}
fn report(error: map) {
    for field in error.errors { echo "{field.path}|{field.expected}|{field.code}" }
    return null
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
            "ks-crossfield-{}-{}",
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
fn a_failing_rule_is_reported_with_the_field_errors() {
    let app = Project::new(&format!(
        r#"{UNIT}
let a: Unit? = '{{"health": "secret-7", "sitePort": 0, "name": "long-name"}}'->parseJson() catch Type => report(err)
struct Box {{ units: list<Unit> }}
let b: Box? = '{{"units": [{{"health": "secret-7", "sitePort": 0}}]}}'->parseJson() catch Type => report(err)
"#
    ));
    // Neither line carries an input value.
    app.parity("name|string|KS_REFINEMENT\n|Unit|KS_REFINEMENT\nunits[0]|Unit|KS_REFINEMENT");
}

#[test]
fn a_rule_waits_for_the_fields_it_reads() {
    let app = Project::new(&format!(
        r#"{UNIT}
let a: Unit? = '{{"health": "x", "sitePort": -1}}'->parseJson() catch Type => report(err)
let b: Unit? = '{{"health": "x"}}'->parseJson() catch Type => report(err)
"#
    ));
    app.parity("sitePort|int|KS_REFINEMENT\nsitePort|int|KS_FIELD");
}

#[test]
fn every_way_of_making_the_struct_runs_the_rules() {
    const RAW: &str = r#"{health: "x", sitePort: p}"#;
    for body in [
        "let a = Unit(health: \"x\", sitePort: p)".to_owned(),
        "let a = Unit(health: \"x\", sitePort: 0)".to_owned(),
        "let a: Unit = {health: \"x\", sitePort: 0}".to_owned(),
        format!("fn make(p: int): Unit => {RAW}\nlet a = make(p)"),
        format!("struct Box {{ unit: Unit }}\nlet a: Box = {{unit: {RAW}}}"),
        format!("let a: list<Unit> = [{RAW}]"),
        format!("fn use(u: Unit) => u.sitePort\necho use({RAW})"),
        format!("let a: Unit = true ? {RAW} : good"),
        "let a: Unit = good->set(\"sitePort\", p)".to_owned(),
        "let a: Unit = good->merge({sitePort: p})".to_owned(),
        format!("var v = good\nv = {RAW}"),
    ] {
        let app = Project::new(&format!(
            "{UNIT}let good = Unit(health: \"x\", sitePort: 1)\nlet p = good.sitePort - 1\n{body}\n"
        ));
        app.invoke("check", &[], 0);
        let error = app.invoke("run", &[], 3);
        assert_eq!(error["code"], "KS_REFINEMENT", "{body}");
    }
    // The constructor and a typed literal fail the same way standalone.
    for body in [
        "let a = Unit(health: \"x\", sitePort: 0)",
        "let a: Unit = {health: \"x\", sitePort: 0}",
    ] {
        Project::new(&format!("{UNIT}{body}\n")).parity_fails("KS_REFINEMENT");
    }
}

#[test]
fn rules_read_nulls_checked_values_and_composed_fields() {
    let app = Project::new(
        r#"struct Range {
    from: int
    to?: int
    label: string with { trim, lower }
    token: hidden string
    confirm: hidden string
    rule to == null or to > from
    rule not (label == "admin") and from >= -1
    rule token == confirm
}
struct Named with [Range] {
    open: bool
    rule open or to != null
}
struct Bare {
    n?: int
    rule n > 0
}
fn report(error: map) {
    for field in error.errors { echo "{field.expected}|{field.code}" }
    return null
}
let a: Named? = '{"from": 1, "label": "bob", "token": "s", "confirm": "s", "open": true}'->parseJson() catch Type => report(err)
echo a != null
let b: Named? = '{"from": 1, "to": 0, "label": " ADMIN ", "token": "s", "confirm": "t", "open": false}'->parseJson() catch Type => report(err)
let c: Bare? = '{}'->parseJson() catch Type => report(err)
"#,
    );
    // Four rules of `Named` fail, three of them composed from `Range`. An
    // ordering against `null` is unknown, so it fails too.
    let failed = "Named|KS_REFINEMENT\n".repeat(3);
    app.parity(&format!("true\n{failed}Bare|KS_REFINEMENT"));
}

#[test]
fn a_rule_is_an_expression_over_the_structs_own_public_fields() {
    let source = |rule: &str| {
        format!(
            "struct R {{\n    a: int\n    s: private int = 1\n    l: list<int>\n    {rule}\n}}\n"
        )
    };
    for (rule, at, code) in [
        ("rule len(a) > 0", "len(a)", "KS_SYNTAX"),
        ("rule a->abs() > 0", "a->abs()", "KS_SYNTAX"),
        ("rule a + 1 > 0", "a + 1", "KS_SYNTAX"),
        ("rule other > 0", "other", "KS_FIELD"),
        ("rule a > \"x\"", "a > \"x\"", "KS_TYPE"),
        ("rule a", "a", "KS_TYPE"),
        ("rule l == null", "l ==", "KS_TYPE"),
        // Passing or failing would tell another file what `s` is.
        ("rule a > s", "s", "KS_PRIVATE"),
    ] {
        let source = source(rule);
        let app = Project::new(&source);
        let error = app.invoke("check", &[], 3);
        assert_eq!(error["code"], code, "{rule}");
        let start = source.find(rule).unwrap() + rule.find(at).unwrap();
        assert_eq!(error["start"], json!(start), "{rule}");
    }
    // `rule` is still a field name.
    let app = Project::new(
        "struct R {\n    rule: string\n    rule rule != \"\"\n}\necho R(rule: \"x\").rule\n",
    );
    app.parity("x");
}

#[test]
fn an_importer_runs_the_declaring_files_rules() {
    let app = Project::new(
        "import \"./lib.kscript\" as lib\nfn raw(): any => {from: 2, to: 1}\nlet r: lib.Range = raw()\n",
    );
    app.put(
        "lib.kscript",
        "export struct Range {\n    from: int\n    to: int\n    rule to > from\n}\n",
    );
    app.parity_fails("KS_REFINEMENT");
}

#[test]
fn a_failure_names_the_fields_its_rule_reads_by_the_senders_keys() {
    let app = Project::new(
        r#"struct Range {
    from: int
    to: int
    limit: int
    rule to > from and to > 0
    rule from < limit
}
json RangeApi for Range {
    from: "start_at"
    to: "end_at"
}
fn report(error: map) {
    for field in error.errors { echo field.fields->join(",") }
    return null
}
let a: Range? = '{"from": 3, "to": 1, "limit": 2}'->parseJson() catch Type => report(err)
let b: Range? = '{"start_at": 3, "end_at": 1, "limit": 2}'->parseJson(RangeApi) catch Type => report(err)
"#,
    );
    app.parity("to,from\nfrom,limit\nend_at,start_at\nstart_at,limit");
}

#[test]
fn describe_lists_rules_except_those_reading_hidden_fields() {
    let app = Project::new(
        r#"type Token with [string] { hidden: true }
struct Base {
    low: int
    high: int
    rule (low < high) or low == 0
}
struct Login with [Base] {
    password: hidden string
    confirm: hidden string
    token: Token
    rule password == confirm
    rule token != "letmein"
    rule high > 1
}
struct Plain {
    a: int
}
"#,
    );
    let types = app.invoke("describe", &[], 0)["types"].take();
    let find = |name: &str| {
        let all = types.as_array().unwrap();
        all.iter().find(|t| t["name"] == name).unwrap()
    };
    assert_eq!(
        find("Login")["crossFieldRules"],
        json!([
            {"fields": ["low", "high"], "rule": "(low < high) or low == 0"},
            {"fields": ["high"], "rule": "high > 1"},
        ])
    );
    assert!(find("Plain").get("crossFieldRules").is_none());
}
