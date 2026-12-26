// Plan step 07: completion, `describe` and `kscript agents` keep up with
// struct privacy, guards, typed errors, tagged enums and JSON mappings.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const LIB: &str = r#"export struct Member {
    name: string
    token?: private string
    hits: private set int = 0
}
export json MemberApi for Member strict {
    name: "full_name"
}
export error Missing(status: 404, exposed) { id: int }
export enum Auth { token(value: string), anonymous }
export fn signedIn(id: int): bool => id > 0
export fn show(id: int): int->can(signedIn) => id
"#;

struct Project(PathBuf);

impl Project {
    fn new(main: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-recent-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("lib.kscript"), LIB).unwrap();
        fs::write(dir.join("main.kscript"), main).unwrap();
        Self(dir)
    }

    fn invoke(&self, args: &[&str]) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"].take()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn complete(marked: &str) -> Value {
    let (before, after) = marked.split_once('▏').unwrap();
    let project = Project::new(&format!("{before}{after}"));
    let offset = before.len().to_string();
    project.invoke(&["complete", "main.kscript", &offset])["items"].take()
}

const LOCAL: &str = "struct User {\n    id: int\n    secret?: private string\n}\njson UserApi for User {}\nerror Gone { id: int }\nfn open(id: int): bool => true\nfn other(name: string): bool => true\n";

#[test]
fn declared_names_complete_where_only_they_fit() {
    for (tail, items) in [
        ("let u: User = \"\"->parseJson(▏)", json!(["UserApi"])),
        ("let u = \"\"->parseJson(Use▏", json!(["UserApi"])),
        ("fn f(u: User) => u->toJson(▏)", json!(["UserApi"])),
        ("json Api for ▏", json!(["User"])),
        ("json Api for User {\n    ▏\n}", json!(["id: "])),
        (
            "json Api for User strict {\n    id: \"a\"\n    ▏\n}",
            json!([]),
        ),
        ("json Api for User {\n    id: ▏\n}", json!([])),
        (
            "struct Team {\n    lead: User\n    all?: list<User>\n}\njson TeamApi for Team {\n    lead: ▏\n}",
            json!(["UserApi"]),
        ),
        (
            "struct Team {\n    lead: User\n    all?: list<User>\n}\njson TeamApi for Team {\n    lead: \"a\", all: \"b\" with U▏\n}",
            json!(["UserApi"]),
        ),
        ("let all = \"\"->parseJson([▏])", json!(["UserApi"])),
        (
            "fn f(all: list<User>) => all->toJson([Use▏])",
            json!(["UserApi"]),
        ),
        ("error Taken(▏", json!(["status: ", "exposed"])),
        ("export error Taken(status: 409, ▏) {}", json!(["exposed"])),
        ("fn f(error: int) => g(error, ▏", json!([])),
        ("try {} catch ▏", json!(["Gone"])),
        ("fn f() { throw Go▏", json!(["Gone"])),
        ("fn f(id: int): int->can(▏) => id", json!(["open"])),
        (
            "let s = parallel { heading: 1, size: 2 }\necho s.▏",
            json!(["heading", "size"]),
        ),
        (
            "fn f() {\n    let s = parallel { heading: 1 }\n    echo s.he▏",
            json!(["heading"]),
        ),
    ] {
        assert_eq!(complete(&format!("{LOCAL}{tail}")), items, "{tail}");
    }
}

#[test]
fn payload_fields_complete_at_a_throw() {
    let local = "error Gone { id: int, why: string }\n";
    let both = json!(["id: ", "why: "]);
    for (tail, items) in [
        ("throw Gone \"m\" { ▏", both.clone()),
        ("throw Gone \"m\" { ▏ }", both.clone()),
        ("throw Gone \"m\" { id: 1, ▏", json!(["why: "])),
        (
            "fn f() {\n    throw Gone \"m\" {\n        ▏\n    }\n}",
            both.clone(),
        ),
        ("throw Gone(▏", json!(["message: ", "id: ", "why: "])),
        ("throw Gone(message: \"m\", id: 1, ▏", json!(["why: "])),
        ("throw Gone({▏", json!([])),
        ("throw Gone \"m\" { id: ▏", json!([])),
    ] {
        assert_eq!(complete(&format!("{local}{tail}")), items, "{tail}");
    }
    let source = "import './lib.kscript' as lib\nthrow lib.Missing \"m\" { ▏";
    assert_eq!(complete(source), json!(["id: "]));
}

#[test]
fn imported_names_complete_under_their_alias() {
    for (tail, items) in [
        ("let u = \"\"->parseJson(▏)", json!(["lib.MemberApi"])),
        ("let u = \"\"->parseJson(lib.▏)", json!(["MemberApi"])),
        ("try {} catch ▏", json!(["lib.Missing"])),
        ("fn f(id: int): int->can(▏) => id", json!(["lib.signedIn"])),
    ] {
        let source = format!("import './lib.kscript' as lib\n{tail}");
        assert_eq!(complete(&source), items, "{tail}");
    }
}

#[test]
fn a_constructor_in_another_file_does_not_offer_private_fields() {
    let items = complete("import './lib.kscript' as lib\nlet m = lib.Member(▏)");
    assert_eq!(items, json!(["name: ", "hits: "]));
}

// The `docs` list comes with the editor service.
#[cfg(feature = "lsp")]
#[test]
fn describe_docs_entries_have_no_members_key_unless_they_have_members() {
    let project = Project::new("import './lib.kscript' as lib\necho 1\n");
    let found = project.invoke(&["describe", "lib.kscript"]);
    for entry in found["docs"].as_array().unwrap() {
        if let Some(members) = entry.get("members") {
            assert!(members.is_array(), "{entry}");
        }
    }
    let show = found["docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "show")
        .unwrap();
    assert!(show.get("members").is_none(), "{show}");
}

#[test]
fn describe_lists_guards_and_leaves_private_fields_and_nulls_out() {
    let project = Project::new("import './lib.kscript' as lib\necho 1\n");
    let found = project.invoke(&["describe", "main.kscript"]);
    let types = found["types"].as_array().unwrap();
    assert!(types.iter().all(Value::is_object), "{found}");
    let member = types.iter().find(|t| t["name"] == "Member").unwrap();
    assert!(!member.to_string().contains("token"), "{member}");
    let functions = found["functions"].as_array().unwrap();
    let named = |name: &str| functions.iter().find(|f| f["name"] == name).unwrap();
    assert_eq!(named("show")["guards"], json!(["signedIn"]));
    let parameters: Vec<_> = named("Member")["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].clone())
        .collect();
    assert_eq!(parameters, [json!("name"), json!("hits")]);
}

// `kscript agents` ships in host builds.
#[cfg(feature = "host")]
#[test]
fn the_agent_guide_uses_the_declared_syntax() {
    let project = Project::new("import './lib.kscript' as lib\necho 1\n");
    project.invoke(&["agents", "--env", "dev"]);
    let index = fs::read_to_string(project.0.join(".kscript/agents/index.md")).unwrap();
    for text in [
        "json MemberApi for Member strict`",
        "error Missing(status: 404, exposed) { id: int }`",
        "enum Auth { token(value: string), anonymous }`",
        "fn show(id: int): int->can(signedIn)`",
    ] {
        assert!(index.contains(text), "{text}\n{index}");
    }
    for leaked in ["full_name", "token?:", "hidden string"] {
        assert!(!index.contains(leaked), "{leaked}\n{index}");
    }
}

/// `where` is for the name of a `catch`, inside it.
#[test]
fn a_caught_error_offers_where_it_came_from() {
    for (source, offered) in [
        ("try { echo 1 } catch err {\n    echo err->w▏\n}\n", true),
        (
            "try { echo 1 } catch Index as e {\n    if true { echo e->w▏ }\n}\n",
            true,
        ),
        ("echo 1 catch => err->w▏\n", true),
        ("let err = {a: 1}\necho err->w▏\n", false),
        (
            "try { echo 1 } catch err { echo 1 }\nlet row = {a: 1}\necho row->w▏\n",
            false,
        ),
        (
            "try { echo 1 } catch err {\n    let row = {a: 1}\n    echo row->w▏\n}\n",
            false,
        ),
    ] {
        let found = complete(source);
        let named = |item: &Value| item.as_str().unwrap().starts_with("where");
        let items = found.as_array().unwrap();
        assert_eq!(items.iter().any(named), offered, "{source}\n{found}");
    }
}
