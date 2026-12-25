//! `ask FIELD WORD in MODEL` lines of a struct: what a typed handler asks a
//! model about its body, after that field's own rules passed. Every query of
//! the stub library prints itself, so a test sees what was asked and in which
//! order. Run on the VM and as a built program.
#![cfg(feature = "host")]
use crate::typed_forms::{HTTP, Project, ROUTES, VIEW};
use serde_json::{Value, json};

const AUTH: &str = r#"import './http.kscript' as http
import './models.kscript' as models
export interface Me { name: string }
export fn provide(request: http.Request): Me? => request.token == "" ? null : {name: request.token}
"#;

const ORM: &str = r#"export type Id with [int] { min: 1 }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, unique?: bool }
export interface Model { table: string }
export fn block(name: string): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn bind(self: Model, key: string): Self? {
    if key == "1" => return {id: 1, email: "ann@example.test", team: 7, password: "s", note: null}
    return null
}
fn said(table: string, word: string, column: string?, values: list, except: any) {
    echo "{word} {table}.{column ?? "key"} {values->join("+")} {except ?? "-"}"
}
export fn askFree(self: Model, column: Self.Field?, values: list, except: any): bool {
    said(self.table, "free", column, values, except)
    if values[0] == "down@example.test" => throw Unavailable "store down"
    return values[0] not in ["ann@example.test", "bob@example.test"] or values[0] == "ann@example.test" and except == 1
}
export fn askExists(self: Model, column: Self.Field?, values: list, except: any): bool {
    said(self.table, "exists", column, values, except)
    return values->filter(fn(v) => v not in [7, 8, "red", "blue"]).length == 0
}
export fn askActive(self: Model, column: Self.Field?, values: list, except: any): bool {
    said(self.table, "active", column, values, except)
    return values[0] == 7
}
export fn askWrong(self: Model, value: any): bool => true
export fn askText(self: Model, column: Self.Field?, values: list, except: any): string => "yes"
"#;

const MODELS: &str = r#"import './orm.kscript' as orm
export orm Team { id: orm.Id, slug: string, secret: hidden string }
export orm User { id: orm.Id, email: email(unique), team: Team.Id, password: hidden string, note: string? }
"#;

/// The block library of the form tests, with a budget for its asks.
fn routes() -> String {
    let limited = r#"
export fn guardAsks(self: State, allowed: bool): State {
    if allowed => return self
    return {path: self.path, url: self.url, token: self.token, sent: self.sent, json: self.json, browser: self.browser, denied: 429}
}
export fn invalid(self: State, err: map): string => "{self.denied > 0 ? self.denied : 422} " + told(err)
"#;
    let old = r#"export fn invalid(self: State, err: map): string => "422 " + told(err)"#;
    assert!(ROUTES.contains(old));
    ROUTES.replace(old, limited)
}

pub(crate) const APP: &str = r#"import './http.kscript' as http
import './orm.kscript' as orm
import './auth.kscript' as auth
import './routes.kscript' as routes
import './view.kscript' as view
import './models.kscript' as models
struct Signup {
    email: email
    team: models.Team.Id
    password: hidden string with { min: 15 }
    ask email free in models.User.email
    ask team exists in models.Team
}
fn signup(input: Signup): string => "saved {input.email} {input.team}"
fn budget(): bool {
    echo "budget"
    return true
}
fn spent(): bool {
    echo "spent"
    return false
}
fn long(): string => "a long enough password"
fn sent(form: map): string => routes("/users", sent: form, browser: false) { post("/users", signup)->asks(budget) }
fn json(body: map): string => routes("/users", json: body, browser: false) { post("/users", signup)->asks(budget) }
"#;

pub(crate) fn application() -> Project {
    let p = Project::new();
    p.put("http.kscript", HTTP);
    p.put("orm.kscript", ORM);
    p.put("models.kscript", MODELS);
    p.put("auth.kscript", AUTH);
    p.put("routes.kscript", &routes());
    p.put("view.kscript", VIEW);
    p
}

const FREE: &str = "free User.email new@example.test -";

#[test]
fn a_body_asks_after_its_own_rules_and_reports_everything_at_once() {
    let p = application();
    let source = format!(
        r#"{APP}
echo sent({{email: "new@example.test", team: "7", password: long()}})
echo sent({{email: "ann@example.test", team: "99", password: "short"}})
echo sent({{email: "ann@example.test", team: "7", password: long()}})
echo sent({{email: "not-an-email", team: "x", password: long()}})
echo sent({{email: "not-an-email", team: "9", password: long()}})
echo json({{email: "new@example.test", team: 7, password: long()}})
echo json({{email: "bob@example.test", team: "7", password: long()}})
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "budget",
            FREE,
            "exists Team.key 7 -",
            "saved new@example.test 7",
            "budget",
            "free User.email ann@example.test -",
            "exists Team.key 99 -",
            "422 password:KS_REFINEMENT:string email:free:email team:exists:Team.Id | email,team",
            "budget",
            "free User.email ann@example.test -",
            "exists Team.key 7 -",
            "422 email:free:email | email,team",
            // Nothing passed, so nothing is asked and no try is spent.
            "422 email:KS_EMAIL:email team:KS_TYPE:Team.Id | email,team",
            "budget",
            "exists Team.key 9 -",
            "422 email:KS_EMAIL:email team:exists:Team.Id | email,team",
            "budget",
            FREE,
            "exists Team.key 7 -",
            "saved new@example.test 7",
            // JSON stays strict: the text "7" is no key, and is not asked.
            "budget",
            "free User.email bob@example.test -",
            "422 team:KS_TYPE:Team.Id email:free:email | email,team",
        ]
    );
}

#[test]
fn an_absent_field_a_list_and_a_field_of_a_broken_rule() {
    let p = application();
    let source = format!(
        r#"{APP}
struct Page {{
    title: string with {{ trim, lower, min: 2 }}
    other?: string
    team: models.Team.Id?
    teams: list<models.Team.Id>
    slugs?: list<string>
    rule title != other
    ask title exists in models.Team.slug
    ask other exists in models.Team.slug
    ask team exists in models.Team
    ask teams exists in models.Team
    ask slugs exists in models.Team.slug
}}
fn save(input: Page): string => "saved {{input.title}}"
fn page(form: map): string => routes("/pages", sent: form, browser: false) {{ post("/pages", save)->asks(budget) }}
fn data(body: map): string => routes("/pages", json: body, browser: false) {{ post("/pages", save)->asks(budget) }}
echo page({{title: " RED "}})
echo page({{title: "red", other: "", team: "", teams: ["7", "8", "7"], slugs: "blue"}})
echo page({{title: "red", other: "red", teams: ["7", "9"]}})
echo page({{title: "red", teams: ["7", "x"], slugs: ["blue", "green"]}})
echo data({{title: "r", teams: (1..102)->map(fn(i) => 7), team: 7}})
echo data({{title: "red", team: null, teams: (1..102)->map(fn(i) => 7)}})
echo data({{title: "r", team: null, teams: []}})
"#
    );
    let many: Vec<String> = p.lines(&source);
    assert_eq!(
        many[..18],
        [
            "budget",
            "exists Team.slug red -",
            "saved red",
            "budget",
            "exists Team.slug red -",
            "exists Team.key 7+8+7 -",
            "exists Team.slug blue -",
            "saved red",
            // Both fields of the broken rule are named, so neither is asked.
            "budget",
            "exists Team.key 7+9 -",
            "422 :KS_REFINEMENT:Page teams:exists:list<Team.Id> | other,slugs,team,teams,title",
            "budget",
            "exists Team.slug red -",
            "exists Team.slug blue+green -",
            "422 teams[1]:KS_TYPE:Team.Id slugs:exists:list<string> | other,slugs,team,teams,title",
            "budget",
            "exists Team.key 7 -",
            "422 title:KS_REFINEMENT:string teams:KS_REFINEMENT:list<Team.Id> | other,slugs,team,teams,title",
        ]
    );
    assert_eq!(
        many[18..],
        [
            "budget",
            "exists Team.slug red -",
            "422 teams:KS_REFINEMENT:list<Team.Id> | other,slugs,team,teams,title",
            "422 title:KS_REFINEMENT:string | other,slugs,team,teams,title",
        ]
    );
}

#[test]
fn the_record_being_edited_is_left_out() {
    let p = application();
    let source = format!(
        r#"{APP}
struct Profile {{
    email: email
    team?: models.Team.Id
    ask email free in models.User.email
    ask team exists in models.Team
}}
fn owns(user: models.User): bool => user.id == 1
fn update(input: Profile, user: models.User): string => "saved {{user.id}} {{input.email}}"
fn put(url: string, form: map): string => routes(url, sent: form, browser: false) {{ post("/users/:user", update)->can(owns)->asks(budget) }}
fn open(url: string, form: map): string => routes(url, sent: form, browser: false) {{ post("/users/:user", update)->asks(budget) }}
echo put("/users/1", {{email: "ann@example.test", team: "7"}})
echo put("/users/1", {{email: "bob@example.test", user: "2", except: "2"}})
echo put("/users/2", {{email: "bob@example.test"}})
echo open("/users/1", {{email: "ann@example.test"}})
"#
    );
    p.put(
        "routes.kscript",
        &format!(
            "{}\nexport fn guardCan(self: State, allowed: bool): State => guardUse(self, allowed)\n",
            routes()
        ),
    );
    assert_eq!(
        p.lines(&source),
        [
            "budget",
            "free User.email ann@example.test 1",
            "exists Team.key 7 -",
            "saved 1 ann@example.test",
            "budget",
            "free User.email bob@example.test 1",
            "422 email:free:email | email,team",
            // The record is looked up before the body is asked about.
            "reject user",
            "budget",
            "free User.email ann@example.test 1",
            "saved 1 ann@example.test",
        ]
    );
}

#[test]
fn a_record_from_a_provider_is_left_out_too() {
    let p = application();
    p.put(
        "models.kscript",
        &format!(
            r#"import './http.kscript' as http
{MODELS}
export fn provide(request: http.Request): User? {{
    if request.token != "ann" => return null
    return {{id: 1, email: "ann@example.test", team: 7, password: "s", note: null}}
}}
"#
        ),
    );
    let source = format!(
        r#"{APP}
struct Profile {{ email: email, ask email free in models.User.email }}
fn update(user: models.User, input: Profile): string => "saved {{user.id}} {{input.email}}"
fn maybe(user: models.User?, input: Profile): string => "saved {{input.email}}"
fn put(token: string, form: map): string => routes("/me", token: token, sent: form, browser: false) {{ post("/me", update)->asks(budget) }}
fn any(token: string, form: map): string => routes("/me", token: token, sent: form, browser: false) {{ post("/me", maybe)->asks(budget) }}
echo put("ann", {{email: "ann@example.test"}})
echo put("", {{email: "ann@example.test"}})
echo any("", {{email: "ann@example.test"}})
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "budget",
            "free User.email ann@example.test 1",
            "saved 1 ann@example.test",
            "401 user",
            "budget",
            "free User.email ann@example.test -",
            "422 email:free:email | email",
        ]
    );
}

/// A resource has one budget for the actions that ask.
#[test]
fn a_resource_names_one_budget() {
    let p = application();
    let table = r#"export const resourceChildren: string = "store post, forget post /:key/forget, update post /:key""#;
    p.put("routes.kscript", &format!("{}\n{table}\n", routes()));
    p.put(
        "accounts.kscript",
        r#"import './models.kscript' as models
export struct Account { email: email, ask email free in models.User.email }
export fn forget(user: models.User): string => "gone"
export fn store(input: Account): string => "saved {input.email}"
export fn update(user: models.User, input: Account): string => "saved {user.id} {input.email}"
"#,
    );
    let app = |group: &str, budget: &str| {
        format!(
            r#"{APP}
import './accounts.kscript' as accounts
fn open(url: string, form: map): string => routes(url, sent: form, browser: false{group}) {{ resource("/people", accounts){budget} }}
echo open("/people", {{email: "new@example.test"}})
echo open("/people/1", {{email: "ann@example.test"}})
"#
        )
    };
    let expected = [
        "budget",
        FREE,
        "saved new@example.test",
        "budget",
        "free User.email ann@example.test 1",
        "saved 1 ann@example.test",
    ];
    assert_eq!(p.lines(&app("", "->asks(budget)")), expected);
    p.refuses(&app("", ""), "KS_MISSING", "accounts");
    p.refuses(
        &app("", "->asks(budget)->asks(budget)"),
        "KS_DUPLICATE",
        "asks",
    );
}

#[test]
fn completion_knows_each_place_in_an_ask() {
    let p = application();
    let head = "import './orm.kscript' as orm\nimport './models.kscript' as models\norm Plan { id: orm.Id, code: string, key: hidden string }\nstruct Base { base?: string }\nstruct Form with [Base] {\n    email: email\n    teams: list<models.Team.Id>\n    pin: hidden string\n    own: private string\n    data: map\n    ";
    for (typed, expected) in [
        ("ask ", json!(["email", "teams", "base"])),
        ("ask e", json!(["email"])),
        ("ask email ", json!(["active", "exists", "free"])),
        ("ask teams ", json!(["exists"])),
        ("ask email free ", json!(["in"])),
        ("ask email free in ", json!(["Plan", "models"])),
        ("ask email free in Plan.", json!(["id", "code"])),
        ("ask email free in models.", json!(["Team", "User"])),
        (
            "ask email free in models.User.",
            json!(["id", "email", "team", "note"]),
        ),
        ("ask email gone in ", json!([])),
        ("ask email free in Nobody.", json!([])),
    ] {
        let source = format!("{head}{typed}");
        p.put("main.test.kscript", &source);
        let at = source.len().to_string();
        let found = p.ok(&["complete", "main.test.kscript", &at]);
        assert_eq!(found["items"], expected, "{typed}");
    }
}

#[test]
fn a_budget_is_asked_once_and_never_skips_a_check() {
    let p = application();
    let source = format!(
        r#"{APP}
view Page(form: routes.Form) {{
    ```html
<p>{{form.shown->toJson()}} {{form.errors->map(fn(e) => "{{e.path}}:{{e.code}}")->join(" ")}}</p>
    ```
}}
fn page(form: routes.Form): view.Html => Page(form)
fn known(request: http.Request, user: auth.Me, id: int): bool {{
    echo "known {{user.name}} {{id}}"
    return true
}}
fn own(id: int, input: Signup): string => "own {{id}}"
fn over(form: map): string => routes("/users", sent: form, browser: false) {{ post("/users", signup)->asks(spent) }}
fn shown(form: map): string => routes("/users", sent: form) {{ post("/users", signup)->asks(spent)->refused(page) }}
fn typed(token: string, form: map): string => routes("/users/4", token: token, sent: form, browser: false) {{ post("/users/:id", own)->asks(known) }}
fn good(): map => {{email: "new@example.test", team: "7", password: long()}}
echo over(good())
echo over(good()->merge({{password: "x"}}))
echo over(good()->merge({{email: "x", team: "x"}}))
echo shown(good())
echo typed("ann", good())
echo typed("", good())
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "spent",
            "429 :limit: | email,team",
            "spent",
            "422 password:KS_REFINEMENT:string | email,team",
            "422 email:KS_EMAIL:email team:KS_TYPE:Team.Id | email,team",
            "spent",
            r#"again <p>{"email":"new@example.test","team":"7"} :limit</p>"#,
            "known ann 4",
            FREE,
            "exists Team.key 7 -",
            "own 4",
            "401 user",
        ]
    );
}

#[test]
fn a_group_names_a_budget_and_the_nearest_one_counts() {
    let p = application();
    let group = format!(
        r#"{}
export fn group(self: State, path: string): State => self
export fn leaveGroup(self: State): State => self
"#,
        routes()
    );
    p.put("routes.kscript", &group);
    let source = format!(
        r#"{APP}
fn plain(): string => "plain"
fn at(url: string, form: map): string => routes(url, sent: form, browser: false) {{
    group("/", asks: budget) {{
        post("/plain", plain)
        post("/users", signup)
        post("/spent", signup)->asks(spent)
    }}
}}
fn good(): map => {{email: "new@example.test", team: "7", password: long()}}
echo at("/plain", {{}})
echo at("/users", good())
echo at("/spent", good())
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "plain",
            "budget",
            FREE,
            "exists Team.key 7 -",
            "saved new@example.test 7",
            "spent",
            "429 :limit: | email,team",
        ]
    );
    p.refuses(
        &format!(
            "{APP}\nlet r = routes(\"/\") {{\n    group(\"/\", asks: true) {{ post(\"/users\", signup) }}\n}}"
        ),
        "KS_ARGUMENT",
        "true",
    );
}

#[test]
fn a_store_that_is_down_fails_the_request_and_a_refused_caller_asks_nothing() {
    let p = application();
    let source = format!(
        r#"{APP}
fn admin(user: auth.Me): bool => user.name == "ann"
fn guarded(user: auth.Me, input: Signup): string->can(admin) => "saved by {{user.name}}"
fn by(token: string, form: map): string => routes("/users", token: token, sent: form, browser: false) {{ post("/users", guarded)->asks(budget) }}
fn good(): map => {{email: "new@example.test", team: "7", password: long()}}
echo sent(good()->merge({{email: "down@example.test"}}))
echo sent(good()->merge({{email: "down@example.test", password: "x"}}))
echo by("ann", good())
echo by("eve", good())
echo by("eve", good()->merge({{password: "x"}}))
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "budget",
            "free User.email down@example.test -",
            "fail Unavailable",
            "budget",
            "free User.email down@example.test -",
            "fail Unavailable",
            "budget",
            FREE,
            "exists Team.key 7 -",
            "saved by ann",
            "fail Forbidden",
            "fail Forbidden",
        ]
    );
}

/// A library may hand over a hidden value. It fits a string field, but no
/// model may see it, so it is refused: a check that does not run never passes.
#[test]
fn a_hidden_value_is_refused_and_not_passed_over() {
    let p = application();
    let source = format!(
        r#"{APP}
struct Pick {{
    slug: string
    team?: models.Team.Id
    ask slug exists in models.Team.slug
    ask slug free in models.Team.slug
    ask team exists in models.Team
}}
fn save(input: Pick): string => "saved"
fn page(form: map): string => routes("/picks", sent: form, browser: false) {{ post("/picks", save)->asks(budget) }}
fn data(body: map): string => routes("/picks", json: body, browser: false) {{ post("/picks", save)->asks(budget) }}
echo page({{slug: "green"->hide()}})
echo data({{slug: "green"->hide()}})
echo data({{slug: "green"->hide(), team: 7}})
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "422 slug:KS_HIDDEN:string | slug,team",
            "422 slug:KS_HIDDEN:string | slug,team",
            "budget",
            "exists Team.key 7 -",
            "422 slug:KS_HIDDEN:string | slug,team",
        ]
    );
}

/// The path is checked before the body is asked about, also a typed segment
/// that no parameter reads.
#[test]
fn a_path_that_does_not_fit_asks_nothing() {
    let p = application();
    let source = format!(
        r#"{APP}
struct Contact {{ email: email, ask email free in models.User.email }}
fn save(input: Contact): string => "saved {{input.email}}"
fn read(n: int, input: Contact): string => "saved {{n}} {{input.email}}"
struct Note {{ email?: email, ask email free in models.User.email }}
fn note(input: Note): string => "noted {{input.email ?? "-"}}"
fn numbered(n: int): bool {{
    echo "numbered {{n}}"
    return true
}}
fn at(url: string, form: map): string => routes(url, sent: form, browser: false) {{
    post(/lists/:n<int>, save)->asks(budget)
    post(/read/:n<int>, read)->asks(budget)
    post(/notes/:n<int>, note)->asks(numbered)
}}
for url in ["/lists/x", "/read/x"] {{
    echo at(url, {{email: "ann@example.test"}})
    echo at(url, {{email: "new@example.test"}})
}}
echo at("/lists/4", {{email: "ann@example.test"}})
echo at("/lists/4", {{email: "new@example.test"}})
// Nothing is asked, so the budget that reads the segment is not called.
echo at("/notes/x", {{}})
echo at("/notes/4", {{}})
echo at("/notes/4", {{email: "new@example.test"}})
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "reject n",
            "reject n",
            "reject n",
            "reject n",
            "budget",
            "free User.email ann@example.test -",
            "422 email:free:email | email",
            "budget",
            FREE,
            "saved new@example.test",
            "reject n",
            "noted -",
            "numbered 4",
            FREE,
            "noted new@example.test",
        ]
    );
}

#[test]
fn nothing_else_asks() {
    let p = application();
    let source = format!(
        r#"{APP}
struct Contact {{ email: email, ask email free in models.User.email }}
fn raw(value: any): any => value
fn take(input: Contact): string => input.email
let one: Contact = {{email: "ann@example.test"}}
let two: Contact = raw({{email: "ann@example.test"}})
let three = Contact(email: "ann@example.test")
let four = Contact.fromForm({{email: "ann@example.test"}})
echo take(one) + take(two) + take(three) + take(four)
"#
    );
    assert_eq!(p.lines(&source), ["ann@example.test".repeat(4)]);
}

#[test]
fn a_struct_and_its_model_may_live_in_their_own_files() {
    let p = application();
    p.put(
        "forms.kscript",
        r#"import './models.kscript' as people
export struct Named { email: email, ask email free in people.User.email }
export struct Signup with [Named] { team: people.Team.Id, ask team active in people.Team, ask team exists in people.Team }
"#,
    );
    p.put(
        "shop.kscript",
        r#"import './orm.kscript' as orm
export orm Shop { id: orm.Id, slug: string }
export struct NewShop { slug: string, ask slug exists in Shop.slug }
export fn open(input: NewShop): string => "open {input.slug}"
"#,
    );
    // The entry imports neither the models nor the library.
    let source = r#"import './routes.kscript' as routes
import './forms.kscript' as forms
import './shop.kscript' as shop
fn signup(input: forms.Signup): string => "saved {input.email}"
fn budget(): bool => true
fn sent(url: string, form: map): string {
    let User = "a local of that name"
    return routes(url, sent: form, browser: false) {
        post("/users", signup)->asks(budget)
        post("/shops", shop.open)->asks(budget)
    }
}
echo sent("/users", {email: "new@example.test", team: "8"})
echo sent("/shops", {slug: "red"})
"#;
    assert_eq!(
        p.lines(source),
        [
            FREE,
            "active Team.key 8 -",
            "exists Team.key 8 -",
            "422 team:active:Team.Id | email,team",
            "exists Shop.slug red -",
            "open red",
        ]
    );
}

/// `line` inside a struct of the application, and the code it is refused with.
fn refused_line(p: &Project, line: &str, code: &str, at: &str) {
    let source = format!(
        r#"import './orm.kscript' as orm
import './models.kscript' as models
import './http.kscript' as http
interface Plain {{ email: email }}
enum Color {{ red, green }}
enum Size {{ small, large }}
orm Paint {{ id: orm.Id, color: Color, name: string }}
struct Form {{
    email: email
    name: string
    own: private string
    set: private set string
    secret: hidden string
    team: models.Team.Id
    teams: list<models.Team.Id>
    loose: list
    size: Size
    data: map
    {line}
}}
"#
    );
    p.refuses(&source, code, at);
}

#[test]
fn an_ask_line_is_checked_where_it_is_written() {
    let p = application();
    for (line, code, at) in [
        ("ask email free in Nobody.email", "KS_NAME", "Nobody"),
        (
            "ask email free in models.Nobody",
            "KS_NAME",
            "models.Nobody",
        ),
        ("ask email free in Plain.email", "KS_TYPE", "Plain"),
        ("ask email free in models.User.mail", "KS_FIELD", "mail"),
        (
            "ask nothing free in models.User.email",
            "KS_FIELD",
            "nothing",
        ),
        ("ask name free in models.User.email", "KS_TYPE", "name"),
        ("ask email free in models.User", "KS_TYPE", "email"),
        ("ask team exists in models.User", "KS_TYPE", "team"),
        ("ask size exists in Paint.color", "KS_TYPE", "size"),
        ("ask data exists in models.Team", "KS_TYPE", "data"),
        ("ask loose exists in models.Team.slug", "KS_TYPE", "loose"),
        ("ask secret free in models.Team.slug", "KS_HIDDEN", "secret"),
        ("ask own free in models.Team.slug", "KS_PRIVATE", "own"),
        ("ask set free in models.Team.slug", "KS_PRIVATE", "set"),
        ("ask name free in models.Team.secret", "KS_HIDDEN", "secret"),
        ("ask email known in models.User.email", "KS_CALL", "known"),
        ("ask teams free in models.Team", "KS_TYPE", "teams"),
        ("ask teams active in models.Team", "KS_TYPE", "teams"),
        (
            "ask team wrong in models.Team",
            "KS_SIGNATURE",
            "ask team wrong in models.Team",
        ),
        (
            "ask team text in models.Team",
            "KS_SIGNATURE",
            "ask team text in models.Team",
        ),
        (
            "ask team exists in models.Team\n    ask team exists in models.User.team",
            "KS_DUPLICATE",
            "ask team exists in models.User.team",
        ),
        ("ask email free models.User.email", "KS_SYNTAX", "models"),
        ("ask email in models.User.email", "KS_SYNTAX", "models"),
        ("ask email free in models.User.email.x", "KS_SYNTAX", "."),
    ] {
        refused_line(&p, line, code, at);
    }
    let nine: Vec<String> = ["email", "name", "team", "size"]
        .iter()
        .flat_map(|field| {
            let of = match *field {
                "email" => "models.User.email",
                "team" => "models.Team",
                _ => "models.Team.slug",
            };
            ["free", "exists", "active"].map(|word| format!("ask {field} {word} in {of}"))
        })
        .take(9)
        .collect();
    refused_line(&p, &nine.join("\n    "), "KS_LIMIT", &nine[8]);
    // Eight are fine, and so are fields that are called like the words.
    p.put(
        "main.test.kscript",
        &format!(
            "import './models.kscript' as models\nstruct Many {{\n    email: email\n    name: string\n    team: models.Team.Id\n    ask: string\n    from?: string\n    ask ask free in models.Team.slug\n    ask from free in models.Team.slug\n    {}\n}}\nstruct Copy {{ ask from Many }}\n",
            nine[..6].join("\n    ")
        ),
    );
    p.ok(&["check", "main.test.kscript"]);
}

#[test]
fn composed_asks_count_and_say_a_thing_once() {
    let p = application();
    let head = "import './models.kscript' as models\nstruct Named { email: email, ask email free in models.User.email }\n";
    p.refuses(
        &format!("{head}struct Again with [Named] {{ team: models.Team.Id, ask email free in models.User.email }}"),
        "KS_DUPLICATE",
        "ask email free in models.User.email",
    );
    for (source, code, at) in [
        (
            "interface Plain { email: email, ask email free in models.User.email }",
            "KS_SYNTAX",
            "ask",
        ),
        (
            "struct Page<T> { item: T, email: email, ask email free in models.User.email }",
            "KS_SYNTAX",
            "ask",
        ),
        (
            "struct Page { email: string with { ask email free in models.User.email } }",
            "KS_SYNTAX",
            "ask",
        ),
    ] {
        p.refuses(&format!("{head}{source}"), code, at);
    }
}

#[test]
fn a_route_that_asks_names_one_budget() {
    let p = application();
    let app = format!(
        "{APP}\nfn plain(): string => \"p\"\nfn other(input: http.Request): bool => true\nfn body(input: Signup): bool => true\nfn needs(id: int): bool => true\nfn of(one: models.User): bool => true\nfn two(one: models.User, two: models.User, input: Signup): string => \"\"\nfn asked(user: models.User?, input: Signup): string => \"\"\nstruct Outer {{ inner: Signup }}\nfn nested(input: Outer): string => \"\"\nstruct Card {{ kind: \"card\", team: models.Team.Id, ask team exists in models.Team }}\nstruct Bank {{ kind: \"bank\" }}\ntype Pay = Card | Bank\nfn pay(input: Pay): string => \"\"\n"
    );
    for (route, code, at) in [
        ("post(\"/users\", signup)", "KS_MISSING", "signup"),
        ("post(\"/users\", signup)->asks()", "KS_MISSING", "asks"),
        (
            "post(\"/users\", signup)->asks(true)",
            "KS_ARGUMENT",
            "true",
        ),
        (
            "post(\"/users\", signup)->asks(fn() => true)",
            "KS_ARGUMENT",
            "fn() => true",
        ),
        (
            "post(\"/users\", signup)->asks(check: budget)",
            "KS_LABEL",
            "check: budget",
        ),
        (
            "post(\"/users\", signup)->asks(budget, spent)",
            "KS_ARGUMENT",
            "spent",
        ),
        (
            "post(\"/users\", signup)->asks(budget)->asks(spent)",
            "KS_DUPLICATE",
            "asks",
        ),
        (
            "post(\"/plain\", plain)->asks(budget)",
            "KS_ROUTE_PARAM",
            "asks",
        ),
        (
            "post(\"/users\", signup)->asks(body)",
            "KS_ROUTE_PARAM",
            "body",
        ),
        (
            "post(\"/users\", signup)->asks(needs)",
            "KS_ROUTE_PARAM",
            "needs",
        ),
        ("post(\"/users\", signup)->asks(plain)", "KS_TYPE", "plain"),
        (
            "post(\"/users/:one/:two\", two)->asks(budget)",
            "KS_ROUTE_PARAM",
            "two",
        ),
        // Without a segment the query would say which record is left out.
        (
            "post(\"/users\", asked)->asks(budget)",
            "KS_ROUTE_PARAM",
            "asked",
        ),
        // The budget is not always called, so it alone cannot check a record.
        (
            "post(/users/:one<models.User>, signup)->asks(of)",
            "KS_ROUTE_PARAM",
            "signup",
        ),
        (
            "post(\"/outer\", nested)->asks(budget)",
            "KS_TYPE",
            "nested",
        ),
        ("post(\"/pay\", pay)->asks(budget)", "KS_TYPE", "pay"),
    ] {
        p.refuses(
            &format!("{app}let r = routes(\"/\") {{ {route} }}"),
            code,
            at,
        );
    }
    p.put(
        "main.test.kscript",
        &format!("{app}let r = routes(\"/\") {{ post(\"/users\", signup)->asks(other) }}"),
    );
    p.ok(&["check", "main.test.kscript"]);
    // A library without the hook asks nothing, so it may not take the body.
    p.put("routes.kscript", ROUTES);
    p.refuses(
        &format!("{app}let r = routes(\"/\") {{ post(\"/users\", signup) }}"),
        "KS_SIGNATURE",
        "signup",
    );
}

#[test]
fn describe_lists_what_a_body_asks() {
    let p = application();
    p.put(
        "main.test.kscript",
        "import './models.kscript' as models\nexport struct Named { email: email, ask email free in models.User.email }\nexport struct Signup with [Named] { team: models.Team.Id, ask team exists in models.Team }\n",
    );
    let mut described = p.ok(&["describe", "main.test.kscript"]);
    let types = described["types"].take();
    let asks = |name: &str| -> Value {
        let all = types.as_array().unwrap();
        all.iter().find(|t| t["name"] == name).unwrap()["asks"].clone()
    };
    assert_eq!(
        asks("Signup"),
        json!([
            {"field": "email", "ask": "free", "in": "User", "column": "email"},
            {"field": "team", "ask": "exists", "in": "Team", "column": null},
        ])
    );
    assert_eq!(asks("Team"), Value::Null);
}

/// The code and the place of each mistake that `check` lists.
fn mistakes(p: &Project, source: &str) -> Vec<(String, String)> {
    p.put("main.test.kscript", source);
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    let mut all = data["diagnostics"].as_array().unwrap().clone();
    all.sort_by_key(|e| e["start"].as_u64());
    let text = |e: &Value| {
        let at = |key: &str| e[key].as_u64().unwrap() as usize;
        (
            e["code"].as_str().unwrap().to_owned(),
            source[at("start")..at("end")].to_owned(),
        )
    };
    all.iter().map(text).collect()
}

#[test]
fn wrong_ask_lines_and_wrong_routes_are_listed_together() {
    let p = application();
    let source = format!(
        r#"{APP}
struct Join {{
    email: email
    team: models.Team.Id
    ask email free in models.User.mail
    ask team exists in models.Nobody
    ask email free in models.User.email
}}
fn join(input: Join): string => input.email
fn plain(): string => "x"
fn page(form: map): string => "x"
echo routes("/users") {{
    post("/a", signup)
    post("/b", signup)->asks(plain)
    post("/c", signup)->asks(budget)->asks(budget)
    post("/d", signup)->asks(budget)->refused(page, page)
    post("/e", signup)->asks(budget)
}}
fn made(): Join => Join(email: "a@example.test", team: false)
echo totl
"#
    );
    let found = mistakes(&p, &source);
    let expected = [
        ("KS_FIELD", "mail"),
        ("KS_NAME", "models.Nobody"),
        ("KS_MISSING", "signup"),
        ("KS_TYPE", "plain"),
        ("KS_DUPLICATE", "asks"),
        ("KS_ARGUMENT", "page"),
        ("KS_TYPE", "false"),
        ("KS_NAME", "totl"),
    ];
    let expected = expected.map(|(code, at)| (code.to_owned(), at.to_owned()));
    assert_eq!(found, expected);
}
