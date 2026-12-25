//! `post("/repos", store)->reads(RepoApi)`: a JSON body comes in under the
//! keys of a `json` mapping, and a form keeps its field names. Run on the VM
//! and as a built program, with the block library of the form tests.
#![cfg(feature = "host")]
use crate::{
    asks::{self, APP},
    typed_forms::{HTTP, Project, ROUTES, VIEW},
};

const REPO: &str = r#"import './http.kscript' as http
import './routes.kscript' as routes
import './view.kscript' as view
struct Repo {
    name: string
    stars: int
    login: string
}
json RepoApi for Repo {
    stars: "stargazers_count"
    login: "owner.login"
}
fn store(repo: Repo): string => "stored {repo.login} {repo.stars}"
"#;

const MANY: &str = "fn many(repos: list<Repo>): string => \"stored {repos->map(fn(r) => \"{r.login} {r.stars}\")->join(\", \")}\"\n";

fn project() -> Project {
    let p = Project::new();
    p.put("http.kscript", HTTP);
    p.put("routes.kscript", ROUTES);
    p.put("view.kscript", VIEW);
    p
}

#[test]
fn json_arrives_under_the_keys_and_a_form_under_the_fields() {
    let source = format!(
        r#"{REPO}
fn json(body: map): string => routes("/repos", json: body, browser: false) {{ post("/repos", store)->reads(RepoApi) }}
fn form(body: map): string => routes("/repos", sent: body, browser: false) {{ post("/repos", store)->reads(RepoApi) }}
echo json({{name: "a", stargazers_count: 12, owner: {{login: "kyle", id: 1}}}})
echo json({{name: "kscript", stargazers_count: "many", owner: {{id: 1}}}})
echo json({{name: "kscript", stars: 1, login: "kyle"}})
echo form({{name: "a", stars: "12", login: "kyle"}})
echo form({{name: "a", stargazers_count: "12"}})
"#
    );
    assert_eq!(
        project().lines(&source),
        [
            "stored kyle 12",
            "422 owner.login:KS_FIELD:string stargazers_count:KS_TYPE:int | login,name,stars",
            "422 owner.login:KS_FIELD:string stargazers_count:KS_FIELD:int | login,name,stars",
            "stored kyle 12",
            "422 login:KS_FIELD:string stars:KS_FIELD:int | login,name,stars",
        ]
    );
}

#[test]
fn a_list_arrives_under_the_keys_of_each_item() {
    let source = format!(
        r#"{REPO}{MANY}
struct Secret {{ name: string, code: hidden string, note?: private string }}
json SecretApi for Secret {{ code: "the_code" }}
fn quiet(all: list<Secret>): string => "{{all.length}} {{all->toJson()}}"
fn json(body: list?): string => routes("/repos", many: body, browser: false) {{ post("/repos", many)->reads([RepoApi]) }}
fn secret(body: list): string => routes("/s", many: body, browser: false) {{ post("/s", quiet)->reads([SecretApi]) }}
fn one(body: map): string => routes("/repos", json: body, browser: false) {{ post("/repos", many)->reads([RepoApi]) }}
fn form(body: map): string => routes("/repos", sent: body, browser: false) {{ post("/repos", many)->reads([RepoApi]) }}
fn next(body: list): string => routes("/b", many: body, browser: false) {{ post("/a", many)->reads([RepoApi]); post("/b", many)->reads([RepoApi]) }}
let ok = {{name: "a", stargazers_count: 12, owner: {{login: "kyle", id: 1}}}}
echo json([ok, ok->set("stargazers_count", 3)])
echo json([])
echo json([ok, {{name: "b", stargazers_count: "many", owner: {{id: 1}}}}])
echo json([null, 3, ok->set("owner", 5)])
echo json([[ok]])
echo json(null)
echo one(ok)
echo form({{name: "a", stars: "12", login: "kyle"}})
echo next([ok])
echo secret([{{name: "n", the_code: "topsecret"}}])
echo secret([{{name: 1, the_code: ["topsecret"]}}])
echo secret([{{name: "n", the_code: "topsecret", note: "own"}}])
"#
    );
    assert_eq!(
        project().lines(&source),
        [
            "stored kyle 12, kyle 3",
            "stored ",
            "422 [1].owner.login:KS_FIELD:string [1].stargazers_count:KS_TYPE:int | ",
            "422 [0]:KS_TYPE:Repo [1]:KS_TYPE:Repo [2].owner:KS_TYPE:map | ",
            "422 [0]:KS_TYPE:Repo | ",
            "reject body[]",
            "reject body[]",
            "reject body[]",
            "stored kyle 12",
            "1 [{\"name\":\"n\"}]",
            "422 [0].the_code:KS_TYPE:string [0].name:KS_TYPE:string | ",
            "422 [0].note:KS_PRIVATE:hidden string? | ",
        ]
    );
}

/// The database cannot be asked about each item of a list, and a check that
/// is left out is no pass.
#[test]
fn a_struct_with_an_ask_line_has_no_list() {
    let source = format!(
        r#"{APP}
json SignupApi for Signup {{ email: "mail" }}
fn all(people: list<Signup>): string => "{{people.length}}"
let r = routes("/a") {{ post("/a", all)->reads([SignupApi]) }}
"#
    );
    asks::application().refuses(&source, "KS_TYPE", "reads");
}

#[test]
fn an_ask_line_names_the_key_that_was_sent() {
    let p = asks::application();
    let source = format!(
        r#"{APP}
json SignupApi for Signup {{ email: "user.mail", team: "user.teams[0]", password: "secret" }}
fn mapped(body: map): string => routes("/users", json: body, browser: false) {{ post("/users", signup)->asks(budget)->reads(SignupApi) }}
fn form(body: map): string => routes("/users", sent: body, browser: false) {{ post("/users", signup)->reads(SignupApi)->asks(budget) }}
echo mapped({{user: {{mail: "new@example.test", teams: [7]}}, secret: long()}})
echo mapped({{user: {{mail: "bob@example.test", teams: [9]}}, secret: long()}})
echo mapped({{user: {{mail: "ann@example.test", teams: ["7"]}}, secret: "short"}})
echo mapped({{user: "x", secret: long()}})
echo form({{email: "bob@example.test", team: "7", password: long()}})
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "budget",
            "free User.email new@example.test -",
            "exists Team.key 7 -",
            "saved new@example.test 7",
            "budget",
            "free User.email bob@example.test -",
            "exists Team.key 9 -",
            "422 user.mail:free:email user.teams[0]:exists:Team.Id | email,team",
            "budget",
            "free User.email ann@example.test -",
            "422 secret:KS_REFINEMENT:string user.teams[0]:KS_TYPE:Team.Id user.mail:free:email | email,team",
            "422 user:KS_TYPE:map | email,team",
            "budget",
            "free User.email bob@example.test -",
            "exists Team.key 7 -",
            "422 email:free:email | email,team",
        ]
    );
}

#[test]
fn a_wrong_mapping_is_reported_at_its_name() {
    let p = project();
    let head = format!(
        "{REPO}struct Other {{ id: int }}\njson OtherApi for Other {{ id: \"n\" }}\nfn plain(): string => \"plain\"\n{MANY}fn allowed(repos: list<Repo>): bool => true\n"
    );
    for (route, code, at) in [
        (
            "post(\"/a\", plain)->reads(RepoApi)",
            "KS_ROUTE_PARAM",
            "reads",
        ),
        (
            "post(\"/a\", store)->reads(OtherApi)",
            "KS_TYPE",
            "OtherApi",
        ),
        ("post(\"/a\", store)->reads(Repo)", "KS_TYPE", "Repo"),
        (
            "post(\"/a\", store)->reads([RepoApi])",
            "KS_TYPE",
            "[RepoApi]",
        ),
        ("post(\"/a\", many)->reads(RepoApi)", "KS_TYPE", "RepoApi"),
        (
            "post(\"/a\", many)->reads([OtherApi])",
            "KS_TYPE",
            "[OtherApi]",
        ),
        (
            "post(\"/a\", plain)->reads([RepoApi])",
            "KS_ROUTE_PARAM",
            "reads",
        ),
        (
            "post(\"/a\", many)->reads([RepoApi, RepoApi])",
            "KS_TYPE",
            "[RepoApi, RepoApi]",
        ),
        ("post(\"/a\", many)", "KS_ROUTE_PARAM", "many"),
        (
            "post(\"/a\", many)->use(allowed)->reads([RepoApi])",
            "KS_ROUTE_PARAM",
            "allowed",
        ),
        ("post(\"/a\", store)->reads()", "KS_MISSING", "reads"),
        (
            "post(\"/a\", store)->reads(RepoApi)->reads(RepoApi)",
            "KS_DUPLICATE",
            "reads",
        ),
    ] {
        p.refuses(
            &format!("{head}let r = routes(\"/a\") {{ {route} }}"),
            code,
            at,
        );
    }
    let hook = "export fn inputList(";
    assert!(ROUTES.contains(hook));
    p.put("routes.kscript", &ROUTES.replace(hook, "fn inputList("));
    let route = "post(\"/a\", many)->reads([RepoApi])";
    let source = format!("{head}let r = routes(\"/a\") {{ {route} }}");
    p.refuses(&source, "KS_SIGNATURE", "reads");
    // A library that takes every body as text cannot leave forms alone.
    let hook = "export fn form(";
    assert!(ROUTES.contains(hook));
    p.put("routes.kscript", &ROUTES.replace(hook, "fn form("));
    let route = "post(\"/a\", store)->reads(RepoApi)";
    let source = format!("{head}let r = routes(\"/a\") {{ {route} }}");
    p.refuses(&source, "KS_SIGNATURE", "reads");
}

#[test]
fn the_modifier_and_the_mappings_complete() {
    let p = project();
    for (route, item) in [
        ("post(\"/a\", store)->re", "reads()"),
        ("post(\"/a\", store)->reads(", "RepoApi"),
        ("post(\"/a\", store)->reads([", "RepoApi"),
    ] {
        let source = format!("{REPO}let r = routes(\"/a\") {{ {route}");
        p.put("main.test.kscript", &source);
        let at = source.len().to_string();
        let items = p.ok(&["complete", "main.test.kscript", &at])["items"].take();
        let items = items.as_array().unwrap();
        assert!(
            items.iter().any(|found| found == item),
            "{route}: {items:?}"
        );
    }
}
