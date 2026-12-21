// Plan step 16: `json Name for Type` changes keys only. It reads through the
// struct's own checks and writes declared fields, never a hidden or private one.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const UNSHOWN: &str = "sk-zq9-never-shown";

const MODELS: &str = r#"export struct Member {
    email: email
    name: string with { min: 2 }
    age?: int
    token?: hidden string
}
export json MemberApi for Member {
    email: "email_address"
    name: "full_name"
}
export struct Account {
    owner: string
    balance: private set int = 0
    secret?: private string
}
export json AccountApi for Account {
    owner: "account_owner"
    balance: "funds"
}
export fn open(owner: string): Account => Account(owner: owner, balance: 5, secret: "sk-zq9-never-shown")
"#;

const HEAD: &str = "import './models.kscript' as m\n";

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
            "ks-mapping-{}-{}",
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
        Self::new(&format!("{HEAD}{body}\n"))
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
fn a_mapping_round_trips_and_drops_unknown_keys() {
    Project::using(
        r#"let body = '{"email_address":"a@b.co","full_name":"Ann","age":4,"admin":true,"name":"Eve"}'
let member: m.Member = body->parseJson(m.MemberApi)
echo member->toJson(m.MemberApi)
echo member->toJson()
let back = member->toJson(m.MemberApi)->parseJson(m.MemberApi)
echo back == member"#,
    )
    .parity(concat!(
        r#"{"age":4,"email_address":"a@b.co","full_name":"Ann"}"#,
        "\n",
        r#"{"age":4,"email":"a@b.co","name":"Ann"}"#,
        "\ntrue"
    ));
}

#[test]
fn named_imports_lists_and_composed_structs_use_it() {
    Project::new(
        r#"import './models.kscript' { Member, MemberApi }
struct Named { nick: string }
struct Guest with [Named] { seen: bool = false, swap: string, other: string }
export { GuestApi }
json GuestApi for Guest { nick: "handle", swap: "other", other: "swap" }
let member: Member = {email: "a@b.co", name: "Ann", token: "t0p"}
echo member->toJson(MemberApi)
let guest = '{"handle":"bo","other":"1","swap":"2","seen":true}'->parseJson(GuestApi)
echo "{guest.nick} {guest.swap} {guest.other}"
echo guest->toJson(GuestApi)"#,
    )
    .parity(concat!(
        r#"{"email_address":"a@b.co","full_name":"Ann"}"#,
        "\nbo 1 2\n",
        r#"{"handle":"bo","other":"1","seen":true,"swap":"2"}"#
    ));
}

#[test]
fn two_bad_fields_give_two_errors_under_the_senders_keys() {
    Project::using(
        r#"fn report(error: map) {
    echo error.path
    for field in error.errors { echo "{field.path} {field.code}" }
    return null
}
let input = '{"email_address":"sk-zq9-never-shown","full_name":"A"}'
let member: m.Member? = input->parseJson(m.MemberApi) catch Type => report(err)
echo member"#,
    )
    .parity("email_address\nemail_address KS_EMAIL\nfull_name KS_REFINEMENT\nnull");
    Project::using(r#"let x = '[1]'->parseJson(m.MemberApi)"#).parity_fails("KS_TYPE");
}

#[test]
fn a_mapping_never_sets_or_writes_a_private_field() {
    Project::using("let a = m.open(\"ann\")\necho a->toJson(m.AccountApi)")
        .parity(r#"{"account_owner":"ann","funds":5}"#);
    for input in [
        r#"{"account_owner":"eve","funds":999}"#,
        r#"{"account_owner":"eve","balance":999}"#,
        r#"{"account_owner":"eve","secret":"sk-zq9-never-shown"}"#,
    ] {
        Project::using(&format!("let a = '{input}'->parseJson(m.AccountApi)"))
            .parity_fails("KS_PRIVATE");
    }
    // Even the declaring file cannot put a private field in a mapping, and a
    // public key cannot take its name.
    let head = "struct A { id: int, secret?: private string }\n";
    rejects(
        &format!("{head}json Api for A {{ secret: \"s\" }}\n"),
        "KS_PRIVATE",
        "secret: \"s\"",
    );
    rejects(
        &format!("{head}json Api for A {{ id: \"secret\" }}\n"),
        "KS_DUPLICATE",
        "id: \"secret\"",
    );
}

#[test]
fn mistakes_are_reported_where_they_are_written() {
    let user = "struct User { name: string, nick: string }\n";
    for (mapping, code, offending) in [
        (
            "json Api for User { nmae: \"n\" }",
            "KS_FIELD",
            "nmae: \"n\"",
        ),
        (
            "json Api for User { name: \"a\", name: \"b\" }",
            "KS_DUPLICATE",
            "name: \"b\"",
        ),
        (
            "json Api for User { name: \"nick\" }",
            "KS_DUPLICATE",
            "name: \"nick\"",
        ),
        ("json Api for Missing { }", "KS_TYPE", "Missing"),
        ("json Api for string { }", "KS_TYPE", "string"),
    ] {
        rejects(&format!("{user}{mapping}\n"), code, offending);
    }
}

#[test]
fn it_is_not_a_type_and_fits_only_its_own_struct() {
    let head = "struct User { name: string }\nstruct Other { name: string }\njson Api for User { name: \"n\" }\n";
    for (body, code) in [
        ("let x: Api = null", "KS_TYPE"),
        ("fn f(x: Api) => 1", "KS_TYPE"),
        ("fn f(): Api => null", "KS_TYPE"),
        ("struct B { a: Api }", "KS_TYPE"),
        ("struct B { a: list<Api> }", "KS_TYPE"),
        ("struct B with [Api] { a: int }", "KS_TYPE"),
        ("json Again for Api { }", "KS_TYPE"),
        ("echo Other(name: \"a\")->toJson(Api)", "KS_TYPE"),
        ("echo 1->parseJson(Api)", "KS_TYPE"),
        ("fn f(u: User?) => u->toJson(Api)", "KS_NULLABLE"),
        (
            "let u: hidden User = {name: \"a\"}\necho u->toJson(Api)",
            "KS_TYPE",
        ),
    ] {
        let project = Project::new(&format!("{head}{body}\n"));
        let found = project.invoke("check", &[], 3);
        assert_eq!(found["code"], code, "{body}\n{found}");
    }
    let own = "struct User {\n    name: string\n    fn toJson(): string => \"x\"\n}\njson Api for User { name: \"n\" }\n";
    rejects(
        &format!("{own}echo User(name: \"a\")->toJson(Api)\n"),
        "KS_TYPE",
        "User(name: \"a\")->toJson(Api)",
    );
    // `json` stays an ordinary name everywhere else.
    Project::new("let json = 1\necho json").parity("1");
}

#[test]
fn describe_lists_the_keys_and_the_struct() {
    let project = Project::new(
        "struct User { name: string, pin?: hidden string }\njson Api for User { name: \"n\" }\n",
    );
    let described = project.invoke("describe", &[], 0).to_string();
    assert!(described.contains(r#""keys":{"name":"n"}"#), "{described}");
    assert!(described.contains(r#""for":"User""#), "{described}");
}

const OPEN: &str = r#"struct Open {
    name: string
    token?: hidden string
    role: string
    extra: map
}
json OpenApi for Open {
    name: "full_name"
    token: "api_token"
    ...extra
}
"#;

#[test]
fn a_strict_mapping_reports_every_unknown_key_with_the_other_errors() {
    Project::new(
        r##"import './models.kscript' { Member }
struct Login { owner: string, balance: private set int = 0 }
json Strict for Member strict {
    email: "email_address"
}
fn report(error: map) {
    echo "{error.code} {error.path}"
    for field in error.errors { echo "{field.path} {field.code} {field.expected}" }
    return null
}
let ok = '{"email_address":"a@b.co","name":"Ann"}'->parseJson(Strict)
echo ok->toJson(Strict)
let a = '{"email_address":"a@b.co","name":"Ann","email":"sk-zq9-never-shown","admin":true}'
let one: Member? = a->parseJson(Strict) catch Type => report(err)
let b = '{"email_address":"sk-zq9-never-shown","name":"Ann","#tag":"sk-zq9-never-shown"}'
let two: Member? = b->parseJson(Strict) catch Type => report(err)"##,
    )
    .parity(concat!(
        r#"{"email_address":"a@b.co","name":"Ann"}"#,
        "\nKS_FIELD admin\nadmin KS_FIELD Member\nemail KS_FIELD Member\n",
        "KS_EMAIL email_address\nemail_address KS_EMAIL email\n#tag KS_FIELD Member"
    ));
    Project::new(
        "struct A { id: int }\njson Api for A strict { }\nlet a = '{\"id\":1,\"x\":\"sk-zq9-never-shown\"}'->parseJson(Api)\n",
    )
    .parity_fails("KS_FIELD");
}

#[test]
fn unknown_key_failures_are_bounded() {
    let keys: Vec<_> = (0..200)
        .map(|n| format!("\"{}{n:03}\":1", "k".repeat(200)))
        .collect();
    Project::new(&format!(
        r#"struct A {{ id: int }}
json Api for A strict {{ }}
fn report(error: map) {{
    echo error.errors.length
    echo error.path.length
    return null
}}
let input = '{{"id":"x",{}}}'
let a: A? = input->parseJson(Api) catch Type => report(err)"#,
        keys.join(",")
    ))
    .parity("64\n2");
}

#[test]
fn kept_keys_round_trip() {
    Project::new(&format!(
        r#"{OPEN}let body = '{{"full_name":"Ann","api_token":"t","plan":{{"seats":3}},"extra":1,"tags":[1],"role":"user"}}'
let open: Open = body->parseJson(OpenApi)
echo open.extra->toJson()
echo open->toJson(OpenApi)
echo open->toJson(OpenApi)->parseJson(OpenApi)->toJson(OpenApi)"#
    ))
    .parity(concat!(
        r#"{"extra":1,"plan":{"seats":3},"tags":[1]}"#,
        "\n",
        r#"{"extra":1,"full_name":"Ann","plan":{"seats":3},"role":"user","tags":[1]}"#,
        "\n",
        r#"{"extra":1,"full_name":"Ann","plan":{"seats":3},"role":"user","tags":[1]}"#
    ));
}

#[test]
fn kept_keys_never_set_or_impersonate_a_declared_field() {
    // Names of renamed, hidden and private fields, and a tag, from the wire.
    Project::new(&format!(
        r##"{OPEN}let body = '{{"full_name":"Ann","name":"Eve","token":"sk-zq9-never-shown","#tag":"admin","role":"user"}}'
let open: Open = body->parseJson(OpenApi)
echo open.name
echo open.token == null
echo open.extra->toJson()"##
    ))
    .parity("Ann\ntrue\n{\"#tag\":\"admin\"}");
    // The same names put in the map by code are never written back.
    Project::new(&format!(
        r#"{OPEN}let open: Open = {{name: "Ann", role: "user", extra: {{full_name: "Eve", name: "Eve", api_token: "x", token: "x", role: "admin", note: "n"}}}}
echo open->toJson(OpenApi)"#
    ))
    .parity(r#"{"full_name":"Ann","note":"n","role":"user"}"#);
    let head = "struct A { id: int, balance: private set int = 0, secret?: private string, extra: map }\njson Api for A { ...extra }\n";
    for key in ["balance", "secret"] {
        Project::new(&format!(
            "{head}let a = '{{\"id\":1,\"{key}\":\"sk-zq9-never-shown\"}}'->parseJson(Api)\n"
        ))
        .parity_fails("KS_PRIVATE");
    }
    Project::new(&format!(
        "{head}let a = A(id: 1, balance: 5, secret: \"sk-zq9-never-shown\", extra: {{balance: 9, secret: \"x\", n: 2}})\necho a->toJson(Api)\n"
    ))
    .parity(r#"{"balance":5,"id":1,"n":2}"#);
}

#[test]
fn unknown_key_options_are_checked_where_written() {
    let user = "struct User { name: string, more?: map, secret?: private map, mine: private set int = 0, cover?: hidden map }\n";
    for (mapping, code, offending) in [
        ("json Api for User strict { ...more }", "KS_TYPE", "...more"),
        ("json Api for User { ...nope }", "KS_FIELD", "...nope"),
        ("json Api for User { ...name }", "KS_TYPE", "...name"),
        ("json Api for User { ...cover }", "KS_TYPE", "...cover"),
        ("json Api for User { ...secret }", "KS_PRIVATE", "...secret"),
        ("json Api for User { ...mine }", "KS_PRIVATE", "...mine"),
        (
            "json Api for User { more: \"m\", ...more }",
            "KS_DUPLICATE",
            "...more",
        ),
    ] {
        rejects(&format!("{user}{mapping}\n"), code, offending);
    }
    let two = format!("{user}json Api for User {{ ...more, ...more }}\n");
    assert_eq!(
        Project::new(&two).invoke("check", &[], 3)["code"],
        "KS_SYNTAX"
    );
    let described = Project::new(&format!(
        "{user}json Api for User strict {{ }}\njson Open for User {{ ...more }}\n"
    ))
    .invoke("describe", &[], 0)
    .to_string();
    assert!(described.contains(r#""strict":true"#), "{described}");
    assert!(described.contains(r#""rest":"more""#), "{described}");
    // `strict` stays an ordinary name everywhere else.
    Project::new("let strict = 1\necho strict").parity("1");
}

#[test]
fn a_key_that_is_a_private_set_name_is_refused() {
    rejects(
        "struct A { owner: string, balance: private set int = 0 }\njson Api for A { owner: \"balance\", balance: \"funds\" }\n",
        "KS_DUPLICATE",
        "owner: \"balance\"",
    );
}

#[test]
fn an_indexed_list_element_takes_its_mapping() {
    Project::using(
        r#"let all: list<m.Member> = [{email: "a@b.co", name: "Ann"}]
echo all[0]->toJson(m.MemberApi)"#,
    )
    .parity(r#"{"email_address":"a@b.co","full_name":"Ann"}"#);
    Project::using(
        r#"let all: list<any> = [{email: "sk-zq9-never-shown", name: "Ann"}]
echo all[0]->toJson(m.MemberApi)"#,
    )
    .parity_fails("KS_EMAIL");
}
