// Plan step 06 (a): an enum whose variants may carry a checked payload.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const HEADER: &str = "struct Issue { id: int, title: string }\nenum Lookup { found(issue: Issue), missing, pair(n: int, s: string) }\n";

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
            "ks-tagged-{}-{}",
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
        let vm = self.invoke("run", &[], 0);
        assert_eq!(vm["output"], expected);
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        let native = Command::new(binary).output().unwrap();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    }

    // A failure at run time has the same code in both implementations.
    fn parity_fails(&self, code: &str) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 3)["code"], code);
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        let native = Command::new(binary).output().unwrap();
        let stderr = String::from_utf8(native.stderr).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
    }
}

#[test]
fn variants_construct_bind_and_match_in_both_implementations() {
    let app = Project::new(&format!(
        r#"{HEADER}
fn title(r: Lookup): string => match r {{
    Lookup.found(item) => item.title
    Lookup.pair(n, s) => "{{n}}{{s}}"
    _ => "No issue"
}}
let prefix = "> "
let shout = fn(r: Lookup) => match r {{
    Lookup.found(item) => prefix + item.title
    _ => "none"
}}
let a: Lookup = Lookup.found(issue: {{id: 1, title: "Hi"}})
echo title(a)
echo title(Lookup.missing)
echo title(Lookup.pair(2, "x"))
echo shout(a)
echo a == Lookup.found(issue: {{id: 1, title: "Hi"}})
echo a == Lookup.missing
"#
    ));
    app.parity("Hi\nNo issue\n2x\n> Hi\ntrue\nfalse");
}

#[test]
fn untyped_subjects_are_checked_once_and_arms_do_not_run_unselected() {
    let app = Project::new(&format!(
        r#"{HEADER}
fn noisy(label: string): string {{
    echo "ran {{label}}"
    return label
}}
let raw: any = Lookup.found(issue: {{id: 7, title: "seven"}})
echo match raw {{
    Lookup.missing => noisy("missing")
    Lookup.found(item) => noisy(item.title)
    _ => noisy("other")
}}
"#
    ));
    app.parity("ran seven\nseven");
}

#[test]
fn values_round_trip_through_json_and_malformed_payloads_fail() {
    let app = Project::new(&format!(
        r#"{HEADER}
let a = Lookup.pair(3, "z")
let raw: any = a->toJson()->parseJson()
let back: Lookup = raw
echo back == a
echo a->toJson()
"#
    ));
    app.parity("true\n{\"#tag\":\"pair\",\"n\":3,\"s\":\"z\"}");
    for (bad, code) in [
        (r##"{"#tag":"pair","n":"x","s":"z"}"##, "KS_TYPE"),
        (r##"{"#tag":"pair","n":1}"##, "KS_FIELD"),
        (r##"{"n":1,"s":"z"}"##, "KS_TYPE"),
    ] {
        let app = Project::new(&format!(
            "{HEADER}\nlet raw: any = '{bad}'->parseJson()\nlet r: Lookup = raw\necho r"
        ));
        app.parity_fails(code);
    }
    let unknown = Project::new(&format!(
        "{HEADER}\nlet raw: any = '{{\"#tag\":\"gone\"}}'->parseJson()\nlet r: Lookup = raw\necho r"
    ));
    unknown.parity_fails("KS_ENUM");
}

#[test]
fn an_imported_tagged_enum_keeps_its_declaring_module() {
    let app = Project::new(
        "import './lib.kscript' as lib\nlet r = lib.find(1)\necho match r { lib.Lookup.found(i) => i.title, _ => 'none' }\necho match lib.find(0) { lib.Lookup.missing => 'gone', _ => 'x' }",
    );
    fs::write(
        app.0.join("lib.kscript"),
        "export struct Issue { id: int, title: string }\nexport enum Lookup { found(issue: Issue), missing }\nexport fn find(id: int): Lookup => id > 0 ? Lookup.found(issue: {id: id, title: 'T'}) : Lookup.missing",
    )
    .unwrap();
    app.parity("T\ngone");
}

#[test]
fn map_keys_starting_with_hash_stay_valid_except_the_reserved_tag() {
    let source = "let m = {\"#\": 1, \"#x\": 2}\necho m[\"#\"] + m[\"#x\"]\n";
    Project::new(source).parity("3");
}

#[test]
fn malformed_variants_fail_at_their_source_bytes() {
    for (body, code, bad) in [
        ("let x = Lookup.found(issue: 3)", "KS_TYPE", "3"),
        ("let x = Lookup.found()", "KS_ARGUMENT", "Lookup.found"),
        ("let x = Lookup.found", "KS_ARGUMENT", "Lookup.found"),
        ("let x = Lookup.nope", "KS_ENUM", "Lookup.nope"),
        ("let x = Lookup.missing(1)", "KS_ARGUMENT", "1"),
        (
            "let x = Lookup.found(issue: {id: 1, title: 'a'}, extra: 1)",
            "KS_ARGUMENT",
            "extra: 1",
        ),
        (
            "let x = Lookup.pair(n: 1, n: 2, s: 'a')",
            "KS_DUPLICATE",
            "n: 2",
        ),
        ("let x: Lookup = {'#tag': 'missing'}", "KS_SYNTAX", "'#tag'"),
        ("let x: any = {'#tag': 'missing'}", "KS_SYNTAX", "'#tag'"),
        ("let x: Lookup = 'missing'", "KS_TYPE", "'missing'"),
        ("fn f(r: Lookup) => r.issue", "KS_FIELD", "issue"),
        (
            "fn f(r: Lookup) => match r { Lookup.found => 1, _ => 2 }",
            "KS_ARGUMENT",
            "Lookup.found",
        ),
        (
            "fn f(r: Lookup) => match r { Lookup.pair(n) => 1, _ => 2 }",
            "KS_ARGUMENT",
            "Lookup.pair(n)",
        ),
        (
            "fn f(r: Lookup) => match r { Lookup.found(a) => 1 }",
            "KS_SYNTAX",
            "}",
        ),
        (
            "enum Other { o(v: int) }\nfn f(r: Lookup) => match r { Other.o(v) => 1, _ => 2 }",
            "KS_TYPE",
            "Other.o(v)",
        ),
        ("enum E { a(x: int, x: int) }", "KS_SYNTAX", "x"),
        ("enum E { a() }", "KS_SYNTAX", ")"),
        ("enum E { a(x: int), a }", "KS_SYNTAX", "a"),
    ] {
        // Multibyte text and CRLF line ends sit before the failure.
        let source = format!("{HEADER}// 🧭 π\r\n{body}\r\n").replace("\n// ", "\n// ");
        let diagnostic = Project::new(&source).invoke("check", &[], 3);
        let start = source.rfind(bad).unwrap();
        assert_eq!(diagnostic["code"], code, "{body}: {diagnostic}");
        assert_eq!(diagnostic["start"], start, "{body}: {diagnostic}");
        assert_eq!(diagnostic["end"], start + bad.len(), "{body}: {diagnostic}");
    }
}

#[test]
fn describe_lists_each_variant_and_hides_the_payload_records() {
    let app = Project::new(&format!("{HEADER}echo 1"));
    let described = app.invoke("describe", &[], 0);
    let types = described["types"].as_array().unwrap();
    let lookup = types.iter().find(|t| t["name"] == "Lookup").unwrap();
    assert_eq!(lookup["kind"], "enum");
    assert_eq!(lookup["variants"]["found"]["issue"], "Issue");
    assert_eq!(lookup["variants"]["pair"]["s"], "string");
    assert!(
        lookup["variants"]["missing"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    assert!(
        types
            .iter()
            .all(|t| !t["name"].as_str().is_some_and(|n| n.contains('#')))
    );
}

#[test]
fn completion_offers_variants_but_not_payload_records() {
    let source = format!("{HEADER}let x = Lookup.");
    let app = Project::new(&source);
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("complete")
        .arg(app.0.join("main.kscript"))
        .arg(source.len().to_string())
        .output()
        .unwrap();
    let items = serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"]["items"].clone();
    assert_eq!(items, serde_json::json!(["found", "missing", "pair"]));
    let source = format!("{HEADER}let x: ");
    let app = Project::new(&source);
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("complete")
        .arg(app.0.join("main.kscript"))
        .arg(source.len().to_string())
        .output()
        .unwrap();
    let items = serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"]["items"].clone();
    let items = items.as_array().unwrap();
    assert!(items.iter().any(|i| i == "Lookup"));
    assert!(items.iter().all(|i| !i.as_str().unwrap().contains('#')));
}

#[test]
fn a_nullable_subject_selects_no_variant_for_null() {
    let app = Project::new(
        "enum Auth { admin(name: string), guest }\nfn who(a: Auth?): string => match a {\n    Auth.admin(n) => n\n    Auth.guest => 'guest'\n    _ => 'none'\n}\necho who(Auth.admin(name: 'ann'))\necho who(Auth.guest)\necho who(null)",
    );
    app.parity("ann\nguest\nnone");
}

#[test]
fn plain_enums_stay_string_backed() {
    let app = Project::new(
        "enum Color { red, blue }\nlet c: Color = Color.red\necho c\necho match c { Color.red => 1, _ => 2 }",
    );
    app.parity("red\n1");
}
