// A `json` mapping reaches into nested data: a path, the mapping of a nested
// struct, and a list of either.
use crate::support::program::{Program, rejects};

const REPO: &str = r#"struct Repo {
    name: string
    stars: int
    login: string
    ownerId: int
    license?: string
}
json RepoApi for Repo {
    stars: "stargazers_count"
    login: "owner.login"
    ownerId: "owner.id"
    license: "license.spdx_id"
}
fn told(err: map): string => err.errors->map(fn(e) => "{e.path} {e.code} {e.expected}")->join("\n")
"#;

const ISSUES: &str = r#"struct Owner {
    login: string
    admin: bool
    rule login != "root" or admin
}
json OwnerApi for Owner { admin: "site_admin" }

struct Label { name: string, color: string }
json LabelApi for Label { name: "label_name" }

struct Issue { title: string, owner: Owner, labels: list<Label> }
json IssueApi for Issue {
    owner: "user" with OwnerApi
    labels: LabelApi
}
fn told(err: map): string => err.errors->map(fn(e) => "{e.path} {e.code}")->join("\n")
"#;

#[test]
fn a_path_reads_and_writes_nested_data() {
    Program::new(&format!(
        r#"{REPO}let body = '{{"name":"kscript","stargazers_count":12,"owner":{{"login":"kyle","id":1}},"license":null}}'
let repo: Repo = body->parseJson(RepoApi)
echo "{{repo.login}} {{repo.license ?? "none"}}"
echo repo->toJson(RepoApi)
let other: Repo = '{{"name":"a","stargazers_count":1,"owner":{{"login":"b","id":2}}}}'->parseJson(RepoApi)
echo other->toJson(RepoApi)
echo repo->toJson(RepoApi)->parseJson(RepoApi) == repo"#
    ))
    .prints(concat!(
        "kyle none\n",
        r#"{"name":"kscript","stargazers_count":12,"owner":{"login":"kyle","id":1},"license":{"spdx_id":null}}"#,
        "\n",
        r#"{"name":"a","stargazers_count":1,"owner":{"login":"b","id":2}}"#,
        "\ntrue"
    ));
}

#[test]
fn what_is_missing_and_what_is_wrong_on_the_way() {
    Program::new(&format!(
        r#"{REPO}for body in [
    '{{"name":"a","stargazers_count":"many"}}',
    '{{"name":"a","stargazers_count":1,"owner":null}}',
    '{{"name":"a","stargazers_count":1,"owner":"kyle","license":"MIT"}}',
    '{{"name":"a","stargazers_count":1,"owner":{{"login":"b","id":"c"}},"license":{{"spdx_id":1}}}}',
] {{
    let text: string = body
    echo text->parseJson(RepoApi) catch Type => told(err)
    echo "-"
}}"#
    ))
    .prints(
        "owner.login KS_FIELD string\n\
         owner.id KS_FIELD int\n\
         stargazers_count KS_TYPE int\n\
         -\n\
         owner.login KS_FIELD string\n\
         owner.id KS_FIELD int\n\
         -\n\
         owner KS_TYPE map\n\
         license KS_TYPE map\n\
         -\n\
         license.spdx_id KS_TYPE string\n\
         owner.id KS_TYPE int\n\
         -",
    );
}

#[test]
fn nested_mappings_and_lists_of_them() {
    Program::new(&format!(
        r#"{ISSUES}fn read(text: string): string {{
    let issues: list<Issue> = text->parseJson([IssueApi]) catch Type => return told(err)
    return issues->toJson([IssueApi])
}}
let good = '{{"title":"a","user":{{"login":"kyle","site_admin":true}},"labels":[{{"label_name":"bug","color":"red"}}]}}'
echo read("[{{good}}]")
echo read('[{{"title":"a","user":{{"login":"b","site_admin":true}},"labels":[]}},{{"title":"b","user":{{"login":"kyle","site_admin":"yes"}},"labels":[{{"name":"x","color":"red"}}]}}]')
echo read('{{}}')
echo read('[1]')
let one = good->parseJson(IssueApi)
echo one.owner.admin
echo [one]->toJson([IssueApi]) == read("[{{good}}]")"#
    ))
    .prints(concat!(
        r#"[{"title":"a","user":{"login":"kyle","site_admin":true},"labels":[{"label_name":"bug","color":"red"}]}]"#,
        "\n[1].labels[0].label_name KS_FIELD\n[1].user.site_admin KS_TYPE\n KS_TYPE\n[0] KS_TYPE\ntrue\ntrue"
    ));
    // A rule between the fields of a nested struct names the sender's keys.
    Program::new(&format!(
        r#"{ISSUES}let text = '[{{"title":"a","labels":[],"user":{{"login":"root","site_admin":false}}}}]'
let issues: list<Issue>? = text->parseJson([IssueApi]) catch Type => show(err)
fn show(err: map) {{
    for e in err.errors {{ echo "{{e.path}} {{e.fields->join(",")}}" }}
    return null
}}"#
    ))
    .prints("[0].user login,site_admin");
}

#[test]
fn a_mapping_names_itself_or_a_later_one() {
    Program::new(
        r#"struct Node { name: string, children: list<Node>, parent?: Tag }
json NodeApi for Node { name: "n", children: "kids.all" with NodeApi, parent: TagApi }
struct Tag { id: int }
json TagApi for Tag { id: "tag_id" }
let node = '{"n":"a","kids":{"all":[{"n":"b","kids":{"all":[]},"parent":{"tag_id":4}}]},"parent":null}'->parseJson(NodeApi)
echo node.children[0].parent.id
echo node->toJson(NodeApi)"#,
    )
    .prints(concat!(
        "4\n",
        r#"{"n":"a","kids":{"all":[{"n":"b","kids":{"all":[]},"parent":{"tag_id":4}}]},"parent":null}"#
    ));
}

#[test]
fn exact_steps_and_positions() {
    let build = r#"struct Build { version: string, first: string, place?: string }
json BuildApi for Build {
    version: ["app.version"]
    first: "items[0].name"
    place: ["items", 1, "first name"]
}
"#;
    Program::new(&format!(
        r#"{build}let build = '{{"app.version":"1.2","items":[{{"name":"a"}},{{"first name":"b"}}]}}'->parseJson(BuildApi)
echo "{{build.version}} {{build.first}} {{build.place}}"
fn told(err: map): string => err.errors->map(fn(e) => "{{e.path}} {{e.code}} {{e.expected}}")->join("\n")
echo '{{"app.version":"1.2","items":[]}}'->parseJson(BuildApi) catch Type => told(err)
echo '{{"app.version":"1.2","items":{{"0":1}}}}'->parseJson(BuildApi) catch Type => told(err)"#
    ))
    .prints("1.2 a b\nitems[0].name KS_FIELD string\nitems KS_TYPE list");
    rejects(
        &format!("{build}echo Build(version: \"1\", first: \"a\")->toJson(BuildApi)\n"),
        "KS_TYPE",
        "BuildApi",
    );
    rejects(
        &format!(
            "{build}struct All {{ build: Build }}\njson AllApi for All {{ build: BuildApi }}\nfn f(all: All) => all->toJson(AllApi)\n"
        ),
        "KS_TYPE",
        "AllApi",
    );
}

#[test]
fn the_rest_and_strict_look_into_every_parent() {
    let repo = "struct Repo { login: string, extra: map }\njson Open for Repo { login: \"owner.login\", ...extra }\n";
    Program::new(&format!(
        r#"{repo}let repo = '{{"owner":{{"login":"kyle","id":1}},"private":false}}'->parseJson(Open)
echo repo.extra->toJson()
echo repo->toJson(Open)
let forged: Repo = {{login: "ann", extra: {{owner: {{login: "eve", id: 2}}, "owner\u{{1}}login": "eve", login: "eve"}}}}
echo forged->toJson(Open)
let odd: Repo = {{login: "ann", extra: {{owner: "eve"}}}}
echo odd->toJson(Open)"#
    ))
    .prints(concat!(
        r#"{"owner":{"id":1},"private":false}"#,
        "\n",
        r#"{"owner":{"login":"kyle","id":1},"private":false}"#,
        "\n",
        r#"{"owner":{"login":"ann","id":2},"owner\u0001login":"eve"}"#,
        "\n",
        r#"{"owner":{"login":"ann"}}"#
    ));
    Program::new(
        r#"struct Owner { id: int }
json OwnerApi for Owner strict { id: "owner_id" }
struct Short { login: string, by: Owner }
json Closed for Short strict { login: "owner.login", by: "made.by" with OwnerApi }
fn told(err: map): string => err.errors->map(fn(e) => "{e.path} {e.code}")->join("\n")
echo '{"owner":{"id":1,"login":"a"},"private":false,"made":{"by":{"owner_id":1,"x":2},"at":3}}'->parseJson(Closed) catch Type => told(err)"#,
    )
    .prints("made.by.x KS_FIELD\nowner.id KS_FIELD\nprivate KS_FIELD\nmade.at KS_FIELD");
}

#[test]
fn a_nested_struct_keeps_its_hidden_and_private_fields() {
    let account = "struct Account { name: string, balance: private set int = 0, pin?: hidden string }\njson AccountApi for Account { name: \"full_name\", balance: \"funds.now\", pin: \"secret.pin\" }\nstruct Team { lead: Account }\njson TeamApi for Team { lead: \"team.lead\" with AccountApi }\n";
    Program::new(&format!(
        "{account}let team = Team(lead: Account(name: \"ann\", balance: 5, pin: \"sk-zq9\"))\necho team->toJson(TeamApi)"
    ))
    .prints(r#"{"team":{"lead":{"full_name":"ann","funds":{"now":5}}}}"#);
    for lead in [
        r#"{"full_name":"eve","funds":{"now":9}}"#,
        r#"{"full_name":"eve","balance":9}"#,
        r#"{"full_name":"eve","balance":9,"funds":1}"#,
    ] {
        let source =
            format!("{account}let team = '{{\"team\":{{\"lead\":{lead}}}}}'->parseJson(TeamApi)\n");
        Program::new(&source).stops("KS_PRIVATE");
    }
}

#[test]
fn a_mistake_is_reported_where_it_stands() {
    let head = "struct Owner { login: string }\njson OwnerApi for Owner { login: \"l\" }\nstruct Repo { login: string, id: int, owner?: Owner, any?: any, set: private set int = 0 }\n";
    for (entries, code, offending) in [
        (r#"login: "a..b""#, "KS_SYNTAX", r#""a..b""#),
        (r#"login: ".a""#, "KS_SYNTAX", r#"".a""#),
        (r#"login: "a.""#, "KS_SYNTAX", r#""a.""#),
        (r#"login: """#, "KS_SYNTAX", r#""""#),
        (r#"login: "[0].a""#, "KS_SYNTAX", r#""[0].a""#),
        (r#"login: "a[x]""#, "KS_SYNTAX", r#""a[x]""#),
        (r#"login: "a[0]b""#, "KS_SYNTAX", r#""a[0]b""#),
        (r#"login: "a]""#, "KS_SYNTAX", r#""a]""#),
        (r#"login: "a\nb""#, "KS_SYNTAX", r#""a\nb""#),
        (r#"login: []"#, "KS_SYNTAX", "[]"),
        (r#"login: ["a", ""]"#, "KS_SYNTAX", r#"["a", ""]"#),
        (r#"login: [0, "a"]"#, "KS_SYNTAX", "0"),
        (
            r#"login: "a.b.c.d.e.f.g.h.i.j.k.l.m.n.o.p.q""#,
            "KS_SYNTAX",
            r#""a.b.c.d.e.f.g.h.i.j.k.l.m.n.o.p.q""#,
        ),
        (
            r#"owner: "owner", login: "owner.login""#,
            "KS_DUPLICATE",
            r#"login: "owner.login""#,
        ),
        (r#"login: "x.y", id: "x.y""#, "KS_DUPLICATE", r#"id: "x.y""#),
        // An unmapped field keeps its name, which the path goes through.
        (
            r#"login: "id.login""#,
            "KS_DUPLICATE",
            r#"login: "id.login""#,
        ),
        (r#"login: "set.x""#, "KS_DUPLICATE", r#"login: "set.x""#),
        (r#"login: "a[0]", id: "a.b""#, "KS_TYPE", r#"id: "a.b""#),
        ("owner: Owner", "KS_TYPE", "Owner"),
        ("owner: Missing", "KS_TYPE", "Missing"),
        ("login: OwnerApi", "KS_TYPE", "OwnerApi"),
        (r#"any: "x" with OwnerApi"#, "KS_TYPE", "OwnerApi"),
        ("owner: Api", "KS_TYPE", "Api"),
    ] {
        rejects(
            &format!("{head}json Api for Repo {{ {entries} }}\n"),
            code,
            offending,
        );
    }
    rejects(
        &format!("{head}json Api for Repo strict {{ login: \"a[0]\" }}\n"),
        "KS_TYPE",
        "login: \"a[0]\"",
    );
}

#[test]
fn one_value_and_a_list_do_not_stand_for_each_other() {
    let head = "struct Repo { login: string }\njson RepoApi for Repo { login: \"owner.login\" }\n";
    for (body, offending) in [
        ("fn f(all: list<Repo>) => all->toJson(RepoApi)", "all"),
        ("fn f(one: Repo) => one->toJson([RepoApi])", "one"),
        (
            "fn f(text: string) {\n    let all: list<Repo> = text->parseJson(RepoApi)\n    return all\n}",
            "text->parseJson(RepoApi)",
        ),
        (
            "fn f(text: string) {\n    let one: Repo = text->parseJson([RepoApi])\n    return one\n}",
            "text->parseJson([RepoApi])",
        ),
    ] {
        let source = format!("{head}{body}\n");
        let found = Program::new(&source).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_TYPE", "{found}");
        assert_eq!(
            found["start"],
            source.rfind(offending).unwrap(),
            "{source}\n{found}"
        );
    }
}

#[test]
fn describe_and_the_formatter_know_paths() {
    let source = concat!(
        "struct Owner {\n    login: string\n}\n\n",
        "json OwnerApi for Owner {\n    login: \"l\"\n}\n\n",
        "struct Repo {\n    login: string\n    owner: Owner\n    first: string\n}\n\n",
        "json RepoApi for Repo {\n    login: \"user.login\"\n    owner: \"by\" with OwnerApi\n    first: [\"items\", 0, \"a.b\"]\n}\n"
    );
    let program = Program::new(source);
    let described = program.invoke("describe", &[], 0);
    let types = described["modules"][0]["types"].to_string() + &described.to_string();
    assert!(types.contains(r#""login":"user.login""#), "{described}");
    assert!(
        types.contains(r#""with":{"owner":"OwnerApi"}"#),
        "{described}"
    );
    #[cfg(feature = "fmt")]
    assert_eq!(
        program.invoke("fmt", &["--env", "dev"], 0)["formatted"],
        source
    );
}
