// Plan step 15: `field from Type`, nested variants and literal fields. A
// derived field keeps its source's type, rules and marks, and a variant only
// adds.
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
    .parity("{\"id\":1,\"displayName\":\"Ann\"}\ndisplayName: KS_REFINEMENT\nid: KS_TYPE");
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
    .parity("{\"source\":\"web\",\"email\":\"a@b.co\"}\nhi a@b.co\na@b.co");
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
    for field in ["secret?", "secret"] {
        for source in ["Account", "Account.Audit", "AccountView"] {
            rejects(
                &format!("import './models.kscript' as m\nstruct P {{ {field} from m.{source} }}"),
                "KS_PRIVATE",
                field.trim_end_matches('?'),
            );
        }
    }
    // Neither a default nor a composing struct in this file opens it.
    for body in [
        "struct P { secret from m.Account = \"x\" }",
        "struct C with [m.Account] { note: string }\nstruct P { secret? from C }",
    ] {
        let found = Project::using(body).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_PRIVATE", "{body}\n{found}");
    }
}

#[test]
fn a_composing_struct_cannot_take_over_a_private_field() {
    // Each would let this file set or read a field `Account` keeps.
    for body in [
        "struct C with [m.Account] { balance from m.Account }",
        "struct C with [m.Account] { balance: private set int }",
        "struct C with [m.Account] { secret?: private string }",
        "struct C with [m.Account] { balance: int = 9 }",
        "struct C with [m.Account] { secret?: hidden string = \"x\" }",
        "struct U { b: int }\nstruct C with [m.Account] { balance from U.b = 9 }",
        "struct B { balance from m.Account }\nstruct C with [B, m.Account] {}",
        "struct B { balance: private set int }\nstruct C with [m.Account, B] {}",
    ] {
        let found = Project::using(body).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_PRIVATE", "{body}\n{found}");
    }
    // The same file may still repeat its own mark.
    Project::new(
        "struct A { n: private set int }\nstruct C with [A] { n: private set int }\necho C(n: 2).n",
    )
    .parity("2");
}

#[test]
fn another_file_derives_a_private_set_field_with_its_mark() {
    // The deriving file sets its own struct's field. Others only read it.
    for source in ["Account", "Account.Audit", "AccountView"] {
        Project::using(&format!(
            "struct P {{ balance from m.{source} }}\necho P(balance: 5).balance"
        ))
        .parity("5");
        // Data never sets it, in the deriving file either.
        Project::using(&format!(
            "struct P {{ balance? from m.{source} }}\nlet p: P = '{{\"balance\":9}}'->parseJson()"
        ))
        .parity_fails("KS_PRIVATE");
    }
    // The value is not one of the source's, however it is passed.
    Project::using(
        "struct P {\n  owner from m.Account\n  balance from m.Account\n}\n\
         let p: any = P(owner: \"a\", balance: 9)\nlet a: m.Account = p",
    )
    .parity_fails("KS_PRIVATE");
    let described =
        Project::using("struct P { balance from m.Account }").invoke("describe", &[], 0);
    let types = described["types"].as_array().unwrap();
    let p = types.iter().find(|t| t["name"] == "P").unwrap();
    assert_eq!(p["access"]["balance"], "privateSet");
}

#[test]
fn a_mark_follows_a_chain_of_files() {
    let middle = "import './models.kscript' { Account }\n\
        export struct Mid { total from Account.balance = 1 }\n\
        export struct Own with [Mid] {}\n";
    for (body, code) in [
        (
            "struct P { total from m.Mid }\necho P(total: 2).total",
            None,
        ),
        (
            "struct P { total from m.Own }\necho P(total: 2).total",
            None,
        ),
        ("echo m.Mid().total", None),
        ("let p = m.Mid(total: 2)", Some("KS_PRIVATE")),
        ("let p: m.Own = {total: 2}", Some("KS_PRIVATE")),
    ] {
        let project = Project::new(&format!("import './middle.kscript' as m\n{body}\n"));
        fs::write(project.0.join("middle.kscript"), middle).unwrap();
        match code {
            Some(code) => assert_eq!(project.invoke("check", &[], 3)["code"], code, "{body}"),
            None => drop(project.invoke("run", &[], 0)),
        }
    }
}

#[test]
fn a_default_on_a_derived_field_is_checked_against_the_source() {
    Project::using(
        "struct P {\n  id from m.User = 7\n  name from m.User = \"Ann\"\n  nick? from m.User = \"A\"\n}\n\
         echo P()->toJson()\necho P(id: 1, name: \"Bo\")->toJson()",
    )
    .parity(
        "{\"id\":7,\"name\":\"Ann\",\"nick\":\"A\"}\n{\"id\":1,\"name\":\"Bo\",\"nick\":\"A\"}",
    );
    for (field, code, value) in [
        ("name from m.User", "KS_REFINEMENT", "\"x\""),
        ("id from m.User", "KS_TYPE", "\"y\""),
        ("token? from m.User", "KS_TYPE", "4"),
    ] {
        rejects(
            &format!("import './models.kscript' as m\nstruct P {{ {field} = {value} }}"),
            code,
            value,
        );
    }
    // The source's own default is still never copied.
    let project = Project::using("struct P { balance from m.Account }\nlet p = P()");
    project.invoke("check", &[], 3);
}

#[test]
fn a_derived_field_chooses_its_own_optional_mark() {
    let source = "struct P {\n  name? from m.User\n  nick from m.User\n  token from m.User\n}\n";
    Project::using(&format!(
        "{source}let p: P = '{{\"nick\":\"n\",\"token\":\"{UNSHOWN}\"}}'->parseJson()\n\
         echo p.name == null\necho p->toJson()\nlet n: string = p.nick\necho p"
    ))
    .parity("true\n{\"nick\":\"n\"}\n{nick: n, token: <hidden>}");
    // An optional source is now required, and a required one still checked.
    Project::using(&format!(
        "{source}let p: P = '{{\"nick\":\"n\"}}'->parseJson()"
    ))
    .parity_fails("KS_FIELD");
    Project::using(&format!(
        "{source}let p: P = '{{\"name\":\"x\",\"nick\":\"n\",\"token\":\"t\"}}'->parseJson()"
    ))
    .parity_fails("KS_REFINEMENT");
}

const MEMBERS: &str = "struct Member { id: int }\n\
    struct Usa with [Member] {\n  country: \"US\"\n  zip: string\n}\n";

#[test]
fn a_sibling_struct_cannot_clear_a_private_default() {
    let models = "export struct Lock {\n  locked?: private set bool = true\n  \
        pin?: private string = \"1\"\n  \
        fn guard(): string => (this.locked ?? false) ? \"refused\" : \"open\"\n}\n\
        ";
    let program = |body: &str| {
        let project = Project::new(&format!(
            "import './lock.kscript' as m\nimport './third.kscript' as t\n{body}\necho C()->guard()"
        ));
        fs::write(project.0.join("lock.kscript"), models).unwrap();
        fs::write(
            project.0.join("third.kscript"),
            "export struct B { locked?: bool }",
        )
        .unwrap();
        project
    };
    for (part, name) in [
        ("struct B { locked?: bool }", "B"),
        ("interface B { locked?: bool }", "B"),
        ("struct B { locked: bool = false }", "B"),
        ("struct B { pin?: hidden string }", "B"),
        ("struct U { l?: bool }\nstruct B { locked? from U.l }", "B"),
        ("struct B { locked? from m.Lock }", "B"),
        ("struct A { locked?: bool }\nstruct B with [A] {}", "B"),
        ("", "t.B"),
    ] {
        for with in [format!("m.Lock, {name}"), format!("{name}, m.Lock")] {
            for body in [
                format!("{part}\nstruct C with [{with}] {{}}"),
                format!("{part}\nstruct C with [{with}] {{\n  struct V {{ note: string }}\n}}"),
            ] {
                let found = program(&body).invoke("check", &[], 3);
                assert_eq!(found["code"], "KS_PRIVATE", "{body}\n{found}");
            }
        }
    }
    // The marking file's struct cannot pull one in from elsewhere either, and
    // composing without a clash keeps the default.
    let own = "import './third.kscript' as t\nstruct L { locked?: private set bool = true }\n\
        struct C with [L, t.B] {}";
    let project = program("");
    fs::write(project.0.join("main.kscript"), own).unwrap();
    assert_eq!(project.invoke("check", &[], 3)["code"], "KS_PRIVATE");
    program("struct B { note?: string }\nstruct C with [m.Lock, B] {}").parity("refused");
}

#[test]
fn a_literal_field_holds_one_value() {
    Project::new(&format!(
        "{MEMBERS}let u = Usa(id: 1, zip: \"9\")\necho u.country\necho u->toJson()\n\
         let v: Usa = '{{\"id\":2,\"country\":\"US\",\"zip\":\"8\"}}'->parseJson()\necho v.zip\n\
         echo Usa(id: 1, country: \"US\", zip: \"9\") == u"
    ))
    .parity("US\n{\"country\":\"US\",\"zip\":\"9\",\"id\":1}\n8\ntrue");
    // Data has to say it, and to say exactly it.
    for (country, code) in [
        (String::new(), "KS_FIELD"),
        (format!("\"country\":\"{UNSHOWN}\","), "KS_REFINEMENT"),
        ("\"country\":\"us\",".into(), "KS_REFINEMENT"),
        ("\"country\":null,".into(), "KS_TYPE"),
    ] {
        Project::new(&format!(
            "{MEMBERS}let v: Usa = '{{{country}\"id\":2,\"zip\":\"8\"}}'->parseJson()"
        ))
        .parity_fails(code);
    }
    rejects(
        "struct A { kind: \"a\" }\nlet a = A(kind: \"b\")",
        "KS_REFINEMENT",
        "\"b\"",
    );
}

#[test]
fn a_literal_field_works_in_nested_derived_and_imported_structs() {
    Project::new(
        "struct W {\n  a: int\n  struct Api { kind: \"api\" }\n}\n\
         struct D { source from W.Api.kind }\n\
         echo W.Api(a: 1)->toJson()\necho D(source: \"api\").source",
    )
    .parity("{\"kind\":\"api\",\"a\":1}\napi");
    let project = Project::new("import './models.kscript' { Usa }\necho Usa(zip: \"1\").country");
    fs::write(
        project.0.join("models.kscript"),
        "export struct Usa {\n  country: \"US\"\n  zip: string\n}",
    )
    .unwrap();
    project.parity("US");
    rejects(
        "struct A { kind: \"a\" }\nstruct D { kind from A = \"b\" }",
        "KS_REFINEMENT",
        "\"b\"",
    );
}

#[test]
fn a_literal_field_takes_nothing_else() {
    for source in [
        "struct A { kind?: \"a\" }",
        "struct A { kind: private set \"a\" }",
        "struct A { kind: private \"a\" }",
        "struct A { kind: hidden \"a\" }",
        "struct A { kind: \"a\" = \"a\" }",
        "struct A { kind: \"a\" with { min: 1 } }",
        "struct A { kind: \"a\"|\"b\" }",
        "struct A { kind: \"a{1}\" }",
        "interface A { kind: \"a\" }",
    ] {
        let found = Project::new(source).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_SYNTAX", "{source}\n{found}");
    }
    let twice = "struct M { kind: string }\nstruct A with [M] { kind: \"a\" }";
    assert_eq!(
        Project::new(twice).invoke("check", &[], 3)["code"],
        "KS_DUPLICATE"
    );
}

#[test]
fn a_bad_source_is_reported_at_the_field() {
    rejects("struct B { x from Nope }", "KS_TYPE", "x");
    rejects(
        "struct A { y: int }\nstruct B { x from A }",
        "KS_FIELD",
        "x",
    );
    let cycle = Project::new("struct A { x from B }\nstruct B { x from A }");
    assert_eq!(cycle.invoke("check", &[], 3)["code"], "KS_LIMIT");
    rejects(
        "struct A { x: int }\nstruct B { x from A with { min: 1 } }",
        "KS_SYNTAX",
        "with",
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

const VIEWS: &str = "import './models.kscript' as m\n\
    struct Public {\n  id from m.User\n  displayName from m.User.name\n  token? from m.User\n  age: int with { min: 18 }\n}\n\
    let u: m.User = {id: 1, name: \"Ann\", token: \"sk-zq9-never-shown\"}\n";

#[test]
fn a_value_is_written_as_a_struct_derived_from_it() {
    Project::new(&format!(
        "{VIEWS}let n = 40\necho u->toJson(Public, {{age: 30}})\necho u->toJson(Public, {{age: n + 1}})\n\
         struct Card {{ id from m.User\n  kind: \"user\"\n  level: int = 1 }}\n\
         echo u->toJson(Card)\n\
         fn twice(x: m.User): string => x->toJson(Public, {{age: x->toJson(Card).length + 1}})\necho twice(u)"
    ))
    .parity(
        "{\"id\":1,\"displayName\":\"Ann\",\"age\":30}\n\
         {\"id\":1,\"displayName\":\"Ann\",\"age\":41}\n\
         {\"id\":1,\"kind\":\"user\",\"level\":1}\n\
         {\"id\":1,\"displayName\":\"Ann\",\"age\":33}",
    );
}

#[test]
fn a_derived_field_can_be_written_in_the_second_argument() {
    // `nick` may be null, so a view that requires it needs a value for it.
    let view = "import './models.kscript' as m\nstruct P { nick from m.User }\n\
        let u: m.User = {id: 1, name: \"Ann\"}\n";
    Project::new(&format!(
        "{view}echo u->toJson(P, {{nick: u.nick ?? \"none\"}})"
    ))
    .parity("{\"nick\":\"none\"}");
    rejects(&format!("{view}echo u->toJson(P)"), "KS_NULLABLE", "P");
    Project::new(
        "import './models.kscript' as m\nstruct P { nick? from m.User\n  id from m.User }\n\
         let u: m.User = {id: 1, name: \"Ann\"}\necho u->toJson(P)",
    )
    .parity("{\"nick\":null,\"id\":1}");
}

#[test]
fn a_struct_that_composes_the_source_is_written_too() {
    Project::using(
        "struct Admin with [m.User] { level: int }\nstruct P { id from m.User }\n\
         struct Q with [P] { level from Admin }\n\
         struct W { a: int\n  struct V { b: int } }\nstruct Out { a from W\n  struct More { b from W.V } }\n\
         let a = Admin(id: 7, name: \"Ann\", level: 2)\necho a->toJson(P)\necho a->toJson(Q)\n\
         echo W.V(a: 1, b: 2)->toJson(Out.More)",
    )
    .parity("{\"id\":7}\n{\"level\":2,\"id\":7}\n{\"b\":2,\"a\":1}");
    // The nearest declaration of a field decides whether it is derived.
    Project::using(
        "struct P { id from m.User }\nstruct Q with [P] { id: int }\n\
         let u: m.User = {id: 1, name: \"Ann\"}\necho u->toJson(Q, {id: 9})",
    )
    .parity("{\"id\":9}");
}

#[test]
fn a_view_checks_every_rule_and_shows_no_value() {
    let source = format!("{VIEWS}fn old(): int => 3\necho u->toJson(Public, {{age: old()}})");
    Project::new(&source).parity_fails("KS_REFINEMENT");
    Project::new(
        "struct A { low: int }\nstruct B { low from A\n  high: int\n  rule low < high }\n\
         let a = A(low: 5)\necho a->toJson(B, {high: 6})",
    )
    .parity("{\"low\":5,\"high\":6}");
    Project::new(
        "struct A { low: int }\nstruct B { low from A\n  high: int\n  rule low < high }\n\
         echo A(low: 5)->toJson(B, {high: 4})",
    )
    .parity_fails("KS_REFINEMENT");
}

#[test]
fn a_view_with_a_mistake_is_reported_where_it_is_written() {
    for (call, code, offending) in [
        ("u->toJson(Public)", "KS_FIELD", "Public"),
        ("u->toJson(Public, {age: \"x\"})", "KS_TYPE", "\"x\""),
        ("u->toJson(Public, {age: 3})", "KS_REFINEMENT", "3"),
        (
            "u->toJson(Public, {age: 30, admin: true})",
            "KS_FIELD",
            "admin",
        ),
        ("u->toJson(Public, more)", "KS_ARGUMENT", "more"),
        ("[u]->toJson(Public, {age: 30})", "KS_TYPE", "[u]"),
        ("more->toJson(Public, {age: 30})", "KS_TYPE", "more"),
    ] {
        let source = format!("{VIEWS}let more: map = {{age: 30}}\nlet r = {call}");
        let project = Project::new(&source);
        let found = project.invoke("check", &[], 3);
        assert_eq!(found["code"], code, "{call}\n{found}");
        let start = source.rfind(call).unwrap() + call.find(offending).unwrap();
        assert_eq!(found["start"], start, "{call}\n{found}");
        assert_eq!(found["end"], start + offending.len(), "{call}\n{found}");
    }
    // A type's own `toJson` may leave out what this would write.
    let own = "struct A { id: int\n  fn toJson(): string => \"own\" }\nstruct B { id from A }\n\
        let r = A(id: 1)->toJson(B)";
    assert_eq!(Project::new(own).invoke("check", &[], 3)["code"], "KS_TYPE");
    // One that takes a constructor is still the method called.
    Project::new(
        "struct P { id: int }\nstruct A { id: int\n  \
         fn toJson(make: fn(int): P): string => \"mine {make(this.id).id}\" }\n\
         echo A(id: 3)->toJson(P)",
    )
    .parity("mine 3");
}

#[test]
fn a_view_does_not_open_private_or_hidden_fields() {
    let models = "export struct Vault {\n  owner: string\n  total: private set int = 0\n  pin?: private string\n  key?: hidden string\n}\n\
        export struct Shown {\n  owner from Vault\n  total from Vault\n  pin? from Vault\n  key? from Vault\n}\n\
        export struct Pinned { pin from Vault }\n\
        export fn open(): Vault => Vault(owner: \"a\", total: 5, pin: \"PIN\", key: \"PIN\")\n\
        export fn write(): string => open()->toJson(Shown)\n"
        .replace("PIN", UNSHOWN);
    let program = |body: &str| {
        let project = Project::new(&format!(
            "import './vault.kscript' as v\nlet a = v.open()\n{body}"
        ));
        fs::write(project.0.join("vault.kscript"), &models).unwrap();
        project
    };
    // `private set` is read by anyone, so it is written from the value.
    program(
        "echo a->toJson(v.Shown)\necho v.write()\nstruct Own { total from v.Vault }\necho a->toJson(Own)",
    )
    .parity("{\"owner\":\"a\",\"total\":5}\n{\"owner\":\"a\",\"total\":5}\n{\"total\":5}");
    for body in [
        "echo a->toJson(v.Shown, {total: 9})",
        "echo a->toJson(v.Shown, {pin: \"x\"})",
        "echo a->toJson(v.Pinned)",
    ] {
        let found = program(body).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_PRIVATE", "{body}\n{found}");
    }
}

#[test]
fn a_changed_source_applies_to_the_derived_field() {
    let project = Project::new(
        "import './source.kscript' as s\nstruct P { code from s.Source }\nlet p = P(code: \"ab\")\necho p.code",
    );
    let source = |rule: &str| {
        let text = format!("export struct Source {{ code: string with {{ min: {rule} }} }}");
        fs::write(project.0.join("source.kscript"), text).unwrap();
    };
    source("2");
    project.parity("ab");
    source("3");
    assert_eq!(project.invoke("check", &[], 3)["code"], "KS_REFINEMENT");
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

#[test]
fn completion_offers_nested_structs_and_views() {
    let nested = "struct W {\n  a: int\n  struct Api { b: int }\n  struct Web { c: int }\n}\n";
    let view = "struct U { id: int }\nstruct P { id from U }\nstruct Q { id: int }\n\
        json UApi for U { id: \"user_id\" }\nfn f(u: U) => u->toJson(";
    for (source, expected) in [
        (format!("{nested}let x: W."), vec!["Api", "Web"]),
        (format!("{nested}fn f(x: W."), vec!["Api", "Web"]),
        (
            format!("{nested}let x = W."),
            vec!["Api()", "Web()", "fromForm()"],
        ),
        (
            format!("{nested}fn f() {{\n  return W."),
            vec!["Api()", "Web()", "fromForm()"],
        ),
        (
            "import './models.kscript' as m\nlet x: m.WaitList.".into(),
            vec!["Api"],
        ),
        (
            "import './models.kscript' as m\nlet x = m.WaitList.".into(),
            vec!["Api()", "fromForm()"],
        ),
        (
            "import './models.kscript' { WaitList }\nlet x: WaitList.".into(),
            vec!["Api"],
        ),
        // A value has fields, not nested structs.
        (format!("{nested}fn f(w: W) => w."), vec!["a"]),
        (view.to_owned(), vec!["P", "UApi"]),
        (view.replace("toJson", "parseJson"), vec!["UApi"]),
    ] {
        let project = Project::new(&source);
        let found = project.invoke("complete", &[&source.len().to_string()], 0);
        let mut items: Vec<_> = found["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap().to_owned())
            .collect();
        items.sort();
        assert_eq!(items, expected, "{source}");
    }
}
