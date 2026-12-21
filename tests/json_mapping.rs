// Plan step 16: `json Name for Type` changes keys only. It reads through the
// struct's own checks and writes declared fields, never a hidden or private one.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const SECRET: &str = "sk-zq9-never-shown";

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
        assert!(!failed.to_string().contains(SECRET), "{failed}");
        let native = self.native();
        let stderr = String::from_utf8(native.stderr).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
        assert!(!stderr.contains(SECRET), "{stderr}");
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
    let secret = "struct A { id: int, secret?: private string }\n";
    rejects(
        &format!("{secret}json Api for A {{ secret: \"s\" }}\n"),
        "KS_PRIVATE",
        "secret: \"s\"",
    );
    rejects(
        &format!("{secret}json Api for A {{ id: \"secret\" }}\n"),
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
    for body in [
        "let x: Api = null",
        "fn f(x: Api) => 1",
        "fn f(): Api => null",
        "struct B { a: Api }",
        "struct B { a: list<Api> }",
        "struct B with [Api] { a: int }",
        "json Again for Api { }",
        "echo Other(name: \"a\")->toJson(Api)",
        "echo 1->parseJson(Api)",
        "fn f(u: User?) => u->toJson(Api)",
        "let u: hidden User = {name: \"a\"}\necho u->toJson(Api)",
    ] {
        let project = Project::new(&format!("{head}{body}\n"));
        let found = project.invoke("check", &[], 3);
        eprintln!("{body} => {} {}", found["code"], found["message"]);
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
