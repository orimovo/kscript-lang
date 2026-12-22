// Plan step 06 (b): a `match` over a closed enum names every variant or ends
// with `_`, and no arm repeats an earlier one.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const AUTH: &str = "enum Auth { admin(id: int), user(id: int), guest }\n";
const COLOR: &str = "enum Color { red, blue, green }\n";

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
            "ks-coverage-{}-{}",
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

// Multibyte text and CRLF line ends sit before every failure.
fn fails(body: &str, code: &str, bad: &str) -> Value {
    let source = format!("// 🧭 π\r\n{body}\r\n");
    let diagnostic = Project::new(&source).invoke("check", &[], 3);
    let start = source.rfind(bad).unwrap();
    assert_eq!(diagnostic["code"], code, "{body}: {diagnostic}");
    assert_eq!(diagnostic["start"], start, "{body}: {diagnostic}");
    assert_eq!(diagnostic["end"], start + bad.len(), "{body}: {diagnostic}");
    diagnostic
}

#[test]
fn exhaustive_matches_need_no_wildcard_in_both_implementations() {
    let app = Project::new(&format!(
        r#"{AUTH}{COLOR}enum One {{ only(n: int) }}
fn level(a: Auth): int => match a {{
    Auth.admin(i) => i
    Auth.user(i) => i + 1
    Auth.guest => 0
}}
fn paint(c: Color): string => match c {{
    Color.red => "r"
    blue => "b"
    Color.green => "g"
}}
fn pick(a: Auth?): string => match a {{
    Auth.admin(i) => "admin"
    Auth.user(i) => "user"
    Auth.guest => "guest"
    _ => "none"
}}
let raw: any = Auth.user(id: 4)
echo level(Auth.admin(id: 5))
echo level(Auth.user(id: 5))
echo level(Auth.guest)
echo paint(Color.red) + paint(Color.blue) + paint(Color.green)
echo pick(Auth.guest)
echo pick(null)
echo match raw {{ Auth.user(i) => i, Auth.admin(i) => 0, Auth.guest => 0 }}
echo match One.only(n: 3) {{ One.only(n) => n }}
"#
    ));
    app.parity("5\n6\n0\nrbg\nguest\nnone\n4\n3");
}

#[test]
fn imports_and_generics_keep_their_qualifier_and_coverage() {
    let app = Project::new(
        "import './lib.kscript' as lib\nstruct Page<T> { items: list<T> }\nlet p: Page<lib.Auth> = Page(items: [lib.Auth.guest])\necho match p.items[0] { lib.Auth.admin(i) => 1, lib.Auth.guest => 2 }\n",
    );
    fs::write(
        app.0.join("lib.kscript"),
        "export enum Auth { admin(id: int), guest }\n",
    )
    .unwrap();
    app.parity("2");
}

#[test]
fn a_missing_variant_is_named_at_the_closing_brace() {
    let error = fails(
        &format!("{AUTH}fn f(a: Auth): int => match a {{\n    Auth.admin(i) => i\n}}"),
        "KS_MATCH",
        "}",
    );
    assert_eq!(error["missing"], json!(["guest", "user"]));
    assert_eq!(error["arms"], json!(["Auth.guest", "Auth.user(id)"]));
    let error = fails(
        &format!("{COLOR}fn f(c: Color) => match c {{ Color.red => 1, blue => 2 }}"),
        "KS_MATCH",
        "}",
    );
    assert_eq!(error["arms"], json!(["Color.green"]));
    // An untyped subject is checked as the enum its first arm names.
    let error = fails(
        &format!("{AUTH}let raw: any = Auth.guest\necho match raw {{ Auth.guest => 1 }}"),
        "KS_MATCH",
        "}",
    );
    assert_eq!(error["missing"], json!(["admin", "user"]));
}

#[test]
fn null_is_not_a_variant_so_a_nullable_subject_needs_a_wildcard() {
    let error = fails(
        &format!(
            "{AUTH}fn f(a: Auth?): int => match a {{\n    Auth.admin(i) => i\n    Auth.user(i) => i\n    Auth.guest => 0\n}}"
        ),
        "KS_MATCH",
        "}",
    );
    assert_eq!(error["missing"], json!([]));
    assert_eq!(error["arms"], json!(["any"]));
    let error = fails(
        &format!("{COLOR}fn f(c: Color?) => match c {{ Color.red => 1 }}"),
        "KS_MATCH",
        "}",
    );
    assert_eq!(error["arms"], json!(["Color.blue", "Color.green", "any"]));
}

#[test]
fn repeated_and_unreachable_arms_fail_at_the_arm() {
    for (body, bad) in [
        (
            format!(
                "{AUTH}fn f(a: Auth) => match a {{ Auth.guest => 1, Auth.guest => 2, _ => 3 }}"
            ),
            "Auth.guest => 2",
        ),
        (
            format!(
                "{AUTH}fn f(a: Auth) => match a {{ Auth.admin(i) => 1, Auth.admin(j) => 2, _ => 3 }}"
            ),
            "Auth.admin(j)",
        ),
        (
            format!("{COLOR}fn f(c: Color) => match c {{ Color.red => 1, red => 2, _ => 3 }}"),
            "red => 2",
        ),
        (
            "fn f(n: int) => match n { 1 => 1, 1 => 2, _ => 3 }".into(),
            "1 => 2",
        ),
        (
            "fn f(s: string) => match s { 'a' => 1, 'a' => 2, _ => 3 }".into(),
            "'a' => 2",
        ),
    ] {
        let bad = bad.split(" =>").next().unwrap();
        fails(&body, "KS_UNREACHABLE", bad);
    }
    // `_` after every variant never runs, unless null can reach it.
    let error = fails(
        &format!(
            "{AUTH}fn f(a: Auth) => match a {{\n    Auth.admin(i) => 1\n    Auth.user(i) => 2\n    Auth.guest => 3\n    _ => 4\n}}"
        ),
        "KS_UNREACHABLE",
        "_",
    );
    assert_eq!(
        error["end"].as_u64().unwrap() - error["start"].as_u64().unwrap(),
        1
    );
}

#[test]
fn open_inputs_still_need_a_wildcard_and_a_wildcard_after_gaps_is_fine() {
    for body in [
        "fn f(n: int) => match n { 1 => 1 }",
        "fn f(s: string) => match s { 'a' => 1, 'b' => 2 }",
        "fn f(x: any) => match x { 1 => 1 }",
    ] {
        fails(body, "KS_SYNTAX", "}");
    }
    let error = Project::new("fn f(x: int) => match x {}").invoke("check", &[], 3);
    assert_eq!(error["code"], "KS_SYNTAX");
    let app = Project::new(&format!(
        "{AUTH}fn f(a: Auth): int => match a {{ Auth.guest => 0, _ => 1 }}\necho f(Auth.guest)\necho f(Auth.user(id: 1))"
    ));
    app.parity("0\n1");
}

#[test]
fn describe_and_diagnostics_carry_the_arms_to_add() {
    let app = Project::new(&format!(
        "{AUTH}fn f(a: Auth) => match a {{ Auth.guest => 1 }}"
    ));
    let error = app.invoke("check", &[], 3);
    assert_eq!(error["explain"], "kscript explain KS_MATCH");
    assert_eq!(error["arms"], json!(["Auth.admin(id)", "Auth.user(id)"]));
}

#[test]
fn completion_offers_only_the_arms_a_match_has_not_named() {
    for (source, expected) in [
        (
            format!("{AUTH}fn f(a: Auth): int => match a {{\n    Auth.admin(i) => i\n    "),
            json!(["Auth.user(id)", "Auth.guest"]),
        ),
        (
            format!("{COLOR}fn f(c: Color?): int => match c {{\n    Color.red => 1\n    Co"),
            json!(["Color.blue", "Color.green"]),
        ),
        (
            format!(
                "{COLOR}fn f(c: Color): int => match c {{\n    Color.red => 1,\n    Color.blue => 2,\n    "
            ),
            json!(["Color.green"]),
        ),
    ] {
        let app = Project::new(&source);
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg("complete")
            .arg(app.0.join("main.kscript"))
            .arg(source.len().to_string())
            .output()
            .unwrap();
        let items =
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"]["items"].clone();
        assert_eq!(items, expected, "{source}");
    }
}
