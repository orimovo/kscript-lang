// Plan step 15 (first part): `field from Type` and nested variants. A derived
// field keeps its source's type, rules and marks, and a variant only adds.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const UNSHOWN: &str = "sk-zq9-never-shown";

const MODELS: &str = r#"export struct User {
    id: int
    name: string with { min: 2 }
    nick?: string
    token?: hidden string
}
export struct WaitList {
    email: email
    struct Api { source: string with { min: 2 } }
    fn greet(): string => "hi {this.email}"
}
struct Account {
    owner: string
    balance: private set int = 0
    secret?: private string
    struct Audit { note: string }
}
export { Account }
export struct AccountView {
    holder from Account.owner
    balance from Account
    secret? from Account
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
            "ks-derived-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let project = Self(dir);
        fs::write(project.0.join("models.kscript"), MODELS).unwrap();
        fs::write(project.0.join("main.kscript"), source).unwrap();
        project
    }

    fn using(body: &str) -> Self {
        Self::new(&format!("import './models.kscript' as m\n{body}\n"))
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
        match status {
            0 => json["result"].take(),
            _ => json["diagnostics"][0].take(),
        }
    }

    fn native(&self) -> std::process::Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }

    // The VM and the standalone executable print the same lines.
    fn parity(&self, expected: &str) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 0)["output"], expected);
        let native = self.native();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    }

    // A failure at run time has the same code in both, and no value in it.
    fn parity_fails(&self, code: &str) {
        self.invoke("check", &[], 0);
        let failed = self.invoke("run", &[], 3);
        assert_eq!(failed["code"], code, "{failed}");
        assert!(!failed.to_string().contains(UNSHOWN));
        let native = self.native();
        let stderr = String::from_utf8(native.stderr).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
        assert!(!stderr.contains(UNSHOWN));
    }
}

// The diagnostic covers the last `offending` text of `source`.
fn rejects(source: &str, code: &str, offending: &str) {
    let project = Project::new(source);
    let found = project.invoke("check", &[], 3);
    assert_eq!(found["code"], code, "{source}\n{found}");
    let start = source.rfind(offending).unwrap();
    assert_eq!(found["start"], start, "{source}\n{found}");
    assert_eq!(found["end"], start + offending.len(), "{source}\n{found}");
}

#[test]
fn a_derived_field_takes_the_source_type_and_rules() {
    Project::using(
        r#"struct Public {
    id from m.User
    displayName from m.User.name
    nick? from m.User
    token? from m.User
}
let view: Public = '{"id":1,"displayName":"Ann","token":"t"}'->parseJson()
echo view->toJson()
fn report(error: map) {
    for field in error.errors { echo "{field.path}: {field.code}" }
    return null
}
let bad: Public? = '{"id":"x","displayName":"A"}'->parseJson() catch Type => report(err)"#,
    )
    .parity("{\"displayName\":\"Ann\",\"id\":1}\ndisplayName: KS_REFINEMENT\nid: KS_TYPE");
}

#[test]
fn a_constant_is_checked_against_the_source_rule() {
    rejects(
        "struct A { name: string with { min: 2 } }\nstruct B { title from A.name }\nlet b = B(title: \"x\")",
        "KS_REFINEMENT",
        "\"x\"",
    );
}

#[test]
fn a_variant_has_every_parent_field() {
    Project::using(
        r#"let entry = m.WaitList.Api(email: "a@b.co", source: "web")
echo entry->toJson()
echo entry->greet()
let parent: m.WaitList = entry
echo parent.email"#,
    )
    .parity("{\"email\":\"a@b.co\",\"source\":\"web\"}\nhi a@b.co\na@b.co");
    Project::using(r#"let entry: m.WaitList.Api = '{"source":"web"}'->parseJson()"#)
        .parity_fails("KS_FIELD");
}

#[test]
fn a_listed_import_brings_the_variant() {
    Project::new(
        "import './models.kscript' { WaitList }\nlet e: WaitList.Api = WaitList.Api(email: \"a@b.co\", source: \"ad\")\necho e.source",
    )
    .parity("ad");
}

#[test]
fn a_variant_cannot_redeclare_a_field() {
    for field in ["a: int", "a?: int", "a: string"] {
        rejects(
            &format!("struct W {{\n  a: int\n  struct V {{ {field} }}\n}}"),
            "KS_DUPLICATE",
            "a",
        );
    }
    // Declared after the variant, and inherited by the parent.
    let later = Project::new("struct W {\n  struct V { b: int }\n  b: int\n}");
    assert_eq!(later.invoke("check", &[], 3)["code"], "KS_DUPLICATE");
    rejects(
        "struct A { x: int }\nstruct W with [A] {\n  b: int\n  struct V { x: int }\n}",
        "KS_DUPLICATE",
        "x",
    );
}

#[test]
fn a_nested_struct_only_adds_fields() {
    for source in [
        "struct A { struct B { struct C { x: int } } }",
        "interface A { struct B { x: int } }",
        "struct A<T> { x: T\n struct B { y: int } }",
        "struct A { x: int\n struct B { fn f() => 1 } }",
        "struct A { x: int\n struct B with [A] { y: int } }",
    ] {
        let found = Project::new(source).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_SYNTAX", "{source}\n{found}");
    }
}

#[test]
fn a_private_mark_follows_the_field() {
    // In the declaring file the derived fields stay covered.
    Project::using("echo \"ok\"").parity("ok");
    let secret = format!(
        "struct A {{ n: int\n  p?: private string }}\nstruct B {{ n from A\n  p? from A }}\n\
         let b = B(n: 1, p: \"{UNSHOWN}\")\necho b\necho b->toJson()"
    );
    Project::new(&secret).parity("{n: 1, p: <hidden>}\n{\"n\":1}");
    Project::new(&format!(
        "{secret}\necho b.p->reveal() == \"\"\nlet a: A = b"
    ))
    .parity_fails("KS_PRIVATE");
    // Data never sets one, and other files neither.
    Project::using(r#"let v: m.AccountView = '{"holder":"a","balance":9}'->parseJson()"#)
        .parity_fails("KS_PRIVATE");
    Project::using(
        r#"let v: m.Account.Audit = '{"owner":"a","note":"n","balance":9}'->parseJson()"#,
    )
    .parity_fails("KS_PRIVATE");
    for body in [
        "let v = m.Account.Audit(owner: \"a\", note: \"n\", balance: 9)",
        "let v: m.AccountView = {holder: \"a\", balance: 9}",
    ] {
        let source = format!("import './models.kscript' as m\n{body}");
        let found = Project::new(&source).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_PRIVATE", "{source}\n{found}");
    }
}

#[test]
fn deriving_through_a_composed_struct_keeps_the_mark() {
    Project::new(
        "struct A { p?: private string }\nstruct C with [A] {}\nstruct D { p? from C }\n\
         let d = D(p: \"x\")\necho d->toJson()",
    )
    .parity("{}");
}

#[test]
fn private_wins_over_private_set_when_deriving() {
    let models = "type H with [string] { hidden: true }\n\
        struct A { p?: private H }\n\
        export struct C with [A] { p?: private set H }\n\
        export struct D { p? from C }\n\
        export fn open(): D => D(p: \"x\")\n";
    let project = Project::new("import './models.kscript' as m\necho m.open().p->reveal()");
    fs::write(project.0.join("models.kscript"), models).unwrap();
    let found = project.invoke("check", &[], 3);
    assert_eq!(found["code"], "KS_PRIVATE", "{found}");
}

#[test]
fn derived_fields_count_towards_the_record_limits() {
    let fields: String = (0..300).map(|i| format!("f{i} from A.x\n")).collect();
    let project = Project::new(&format!("struct A {{ x: int }}\nstruct B {{\n{fields}}}"));
    assert_eq!(project.invoke("check", &[], 3)["code"], "KS_SYNTAX");
}

#[test]
fn a_private_field_is_derived_only_in_its_own_file() {
    for field in ["balance", "secret?"] {
        rejects(
            &format!("import './models.kscript' as m\nstruct P {{ {field} from m.Account }}"),
            "KS_PRIVATE",
            field.trim_end_matches('?'),
        );
    }
}

#[test]
fn a_bad_source_is_reported_at_the_field() {
    rejects("struct B { x from Nope }", "KS_TYPE", "x");
    rejects(
        "struct A { y: int }\nstruct B { x from A }",
        "KS_FIELD",
        "x",
    );
    rejects(
        "struct A { x?: int }\nstruct B { x from A }",
        "KS_TYPE",
        "x",
    );
    rejects(
        "struct A { x: int }\nstruct B { x? from A }",
        "KS_TYPE",
        "x",
    );
    let cycle = Project::new("struct A { x from B }\nstruct B { x from A }");
    assert_eq!(cycle.invoke("check", &[], 3)["code"], "KS_LIMIT");
    rejects(
        "struct A { x: int }\nstruct B { x from A = 1 }",
        "KS_SYNTAX",
        "=",
    );
}

#[test]
fn a_mapping_on_a_derived_struct_keeps_the_marks() {
    Project::using(
        r#"struct Public {
    id from m.User
    token? from m.User
}
json PublicApi for Public { id: "user_id" }
let p: Public = '{"user_id":3,"token":"t"}'->parseJson(PublicApi)
echo p->toJson(PublicApi)"#,
    )
    .parity("{\"user_id\":3}");
}

#[test]
fn describe_shows_the_source_type_and_rules() {
    let project = Project::new(
        "struct A { name: string with { min: 2 }\n  key: hidden string }\nstruct B { title from A.name\n  key from A }",
    );
    let found = project.invoke("describe", &[], 0);
    let types = found["types"].as_array().unwrap();
    let b = types.iter().find(|t| t["name"] == "B").unwrap();
    assert_eq!(b["fields"]["title"], "string");
    assert_eq!(b["rules"]["title"]["min"], 2);
    assert!(!found.to_string().contains("from "), "{found}");
}

#[test]
fn completion_offers_derived_and_parent_fields() {
    for (source, expected) in [
        (
            "struct U { name: string }\nstruct P { title from U.name }\nfn f(p: P) => p.",
            serde_json::json!(["title"]),
        ),
        (
            "struct W { a: int\n struct V { b: int } }\nfn f(p: W.V) => p.",
            serde_json::json!(["a", "b"]),
        ),
    ] {
        let project = Project::new(source);
        let found = project.invoke("complete", &[&source.len().to_string()], 0);
        let mut items: Vec<_> = found["items"].as_array().unwrap().clone();
        items.sort_by_key(|item| item.to_string());
        assert_eq!(serde_json::Value::from(items), expected, "{source}");
    }
}
