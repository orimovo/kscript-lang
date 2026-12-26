//! A form sends only text. The declared type decides what each field becomes,
//! for a typed handler, for `T.fromForm` in application code and for the
//! inputs of a component action. Run on the VM and as a built program.
#![cfg(feature = "host")]
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

pub(crate) struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-forms-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    pub(crate) fn path(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }
    pub(crate) fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    pub(crate) fn run(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
    pub(crate) fn ok(&self, args: &[&str]) -> Value {
        let (code, mut data) = self.run(args);
        assert_eq!(code, Some(0), "{args:?} {data}");
        data["result"].take()
    }
    /// The lines `source` prints, the same on the VM and as a built program.
    pub(crate) fn lines(&self, source: &str) -> Vec<String> {
        self.put("main.test.kscript", source);
        self.ok(&["lock", "main.test.kscript"]);
        let vm = self.ok(&["run", "main.test.kscript", "--locked"]);
        let vm = vm["output"].as_str().unwrap().to_owned();
        let exe = format!("forms{}", std::env::consts::EXE_SUFFIX);
        let mode = match cfg!(feature = "fast-build") {
            true => "--fast",
            false => "--native",
        };
        self.ok(&[
            "build",
            "main.test.kscript",
            "--out",
            &exe,
            mode,
            "--locked",
        ]);
        let built = Command::new(self.0.join(&exe))
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        assert_eq!(built.stdout, format!("{vm}\n").as_bytes());
        vm.lines().map(str::to_owned).collect()
    }
    /// The code the program ends with, on both.
    pub(crate) fn ends(&self, source: &str) -> String {
        self.put("main.test.kscript", source);
        let (_, data) = self.run(&["run", "main.test.kscript"]);
        let code = data["diagnostics"][0]["code"].as_str().unwrap().to_owned();
        let exe = format!("{code}{}", std::env::consts::EXE_SUFFIX);
        self.ok(&["build", "main.test.kscript", "--out", &exe]);
        let built = Command::new(self.0.join(&exe)).output().unwrap();
        let text = String::from_utf8(built.stderr).unwrap();
        assert_eq!(
            text.split_whitespace().next(),
            Some(code.as_str()),
            "{text}"
        );
        code
    }
    /// `check` refuses `source` with `code` at `at`.
    pub(crate) fn refuses(&self, source: &str, code: &str, at: &str) {
        self.put("main.test.kscript", source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{data}\n{source}");
        let found = &data["diagnostics"][0];
        assert_eq!(found["code"], code, "{data}\n{source}");
        let start = source.rfind(at).unwrap();
        assert_eq!(found["start"], start, "{data}\n{source}");
        assert_eq!(found["end"], start + at.len(), "{data}\n{source}");
    }
}

/// `told(err)` prints each failure as `path:code:expected`, then what may be
/// shown again.
const TOLD: &str = r#"
fn told(err: any): string {
    let each = err.errors->map(fn(e) => "{e.path}:{e.code}:{e.expected}")->join(" ")
    return "{err.code} | {each} | {err.showable->join(",")}"
}
"#;

#[test]
fn a_form_becomes_the_declared_types_on_both_backends() {
    let p = Project::new();
    let source = format!(
        r#"{TOLD}
enum Color {{ red, green }}
type Seats with [int] {{ min: 1, max: 8 }}
struct Trip {{
    title: string
    pages: int
    price: float
    lent: bool
    seats: Seats
    color: Color
    tags: list<string>
    ids: list<int>
    colors: list<Color>
    more?: list<int>
    note?: string
    mail?: email
    by?: int
    done: bool?
    at: int?
    loose: list
}}
fn sent(): map => {{title: "Go", pages: "412", price: "1.50", lent: "on", seats: "2", color: "red"}}
fn read(more: map): string {{
    let trip: Trip = Trip.fromForm(sent()->merge(more)) catch Type => return told(err)
    return trip->toJson()
}}
echo read({{}})
echo read({{tags: "a", ids: "7", colors: "red", more: "1", note: "n", mail: "a@example.test", by: "-3", done: "0", at: "4", loose: "x"}})
echo read({{tags: ["a", ""], ids: ["7", "8"], colors: ["red", "green"], loose: ["x", "y"]}})
echo read({{more: "", note: " ", mail: "", by: "", done: "", at: "  "}})
echo read({{role: "admin", "address.city": "x", title: ""}})
"#
    );
    let lines = p.lines(&source);
    let json = |line: &str| -> Value { serde_json::from_str(line).unwrap() };
    let none = json(&lines[0]);
    assert_eq!(
        none,
        serde_json::json!({
            "title": "Go", "pages": 412, "price": 1.5, "lent": true, "seats": 2, "color": "red",
            "tags": [], "ids": [], "colors": [], "done": null, "at": null, "loose": []
        })
    );
    let one = json(&lines[1]);
    for (key, value) in [
        ("tags", serde_json::json!(["a"])),
        ("ids", serde_json::json!([7])),
        ("colors", serde_json::json!(["red"])),
        ("more", serde_json::json!([1])),
        ("mail", serde_json::json!("a@example.test")),
        ("by", serde_json::json!(-3)),
        ("done", serde_json::json!(false)),
        ("at", serde_json::json!(4)),
        ("loose", serde_json::json!(["x"])),
    ] {
        assert_eq!(one[key], value, "{key}");
    }
    let many = json(&lines[2]);
    assert_eq!(many["tags"], serde_json::json!(["a", ""]));
    assert_eq!(many["ids"], serde_json::json!([7, 8]));
    assert_eq!(many["loose"], serde_json::json!(["x", "y"]));
    // Blank text in an optional field was not sent, whatever its type.
    assert_eq!(json(&lines[3]), none);
    // An undeclared name is dropped. Blank text is a plain `string`.
    let extra = json(&lines[4]);
    assert_eq!(extra["title"], "");
    assert!(extra.get("role").is_none() && extra.get("address.city").is_none());
}

#[test]
fn a_refused_form_names_each_field_and_what_may_be_shown() {
    let p = Project::new();
    let source = format!(
        r#"{TOLD}
type Title with [string] {{ min: 2, max: 40 }}
struct Signup {{ name: string, titles: list<Title>, password: hidden string with {{ min: 15 }} }}
struct Book {{ title: Title, pages: int with {{ min: 1 }}, mail: email, lent: bool, ids?: list<int>, one?: int }}
struct Shelf {{ owner: string, rows: list<list<int>>, extra: map, any: any, code?: private string, seen?: private set int, inner: Signup? }}
type Backup with [string] {{ min: 4, hidden: true }}
struct Recovery {{ name: string with {{ min: 2 }}, codes: list<Backup> }}
fn recovery(fields: map): string {{
    let read: Recovery = Recovery.fromForm(fields) catch Type => return told(err)
    return "ok"
}}
fn sent(): map => {{title: "Dune", pages: "4", mail: "a@example.test"}}
fn signup(fields: map): string {{
    let read: Signup = Signup.fromForm(fields) catch Type => return told(err)
    return "ok"
}}
fn book(more: map): string {{
    let read: Book = Book.fromForm(sent()->merge(more)) catch Type => return told(err)
    return "ok"
}}
fn shelf(fields: any): string {{
    let read = Shelf.fromForm(fields) catch Type => return told(err)
    return "ok"
}}
echo signup({{name: "a", titles: "", password: "short"}})
echo signup({{name: "a", titles: ["ab", "x", ""], password: "a long enough password"}})
echo book({{}})
echo book({{pages: "0", title: "", mail: ""}})
echo book({{pages: " ", lent: "yes", ids: ["3", "x"], one: "x"}})
echo book({{title: ["Dune", "Two"], pages: ["1"], mail: "a"}})
for text in ["012", "+3", "-0", "3.0", "3e0", " 3", "3 ", "0x3", "9223372036854775808"] {{ echo book({{pages: text}}) }}
echo shelf({{owner: "a", code: "x", seen: "1"}})
echo shelf(null)
echo shelf("owner=a")
echo recovery({{name: "a", codes: ["4711", "47"]}})
"#
    );
    let lines = p.lines(&source);
    let expected = [
        "KS_REFINEMENT | password:KS_REFINEMENT:string titles[0]:KS_FIELD:Title | name,titles",
        "KS_REFINEMENT | titles[1]:KS_REFINEMENT:Title titles[2]:KS_FIELD:Title | name,titles",
        "ok",
        "KS_FIELD | mail:KS_FIELD:email pages:KS_REFINEMENT:int title:KS_FIELD:Title | ids,lent,mail,one,pages,title",
        "KS_TYPE | ids[1]:KS_TYPE:int lent:KS_TYPE:bool one:KS_TYPE:int pages:KS_FIELD:int | ids,lent,mail,one,pages,title",
        "KS_EMAIL | mail:KS_EMAIL:email pages:KS_TYPE:int title:KS_TYPE:Title | ids,lent,mail,one,pages,title",
    ];
    assert_eq!(lines[..6], expected);
    for line in &lines[6..15] {
        assert!(line.starts_with("KS_TYPE | pages:KS_TYPE:int |"), "{line}");
    }
    // A private field is refused as one, and only names the page may show.
    assert!(lines[15].starts_with("KS_PRIVATE | "), "{}", lines[15]);
    assert!(lines[15].contains("code:KS_PRIVATE:"), "{}", lines[15]);
    assert!(lines[15].ends_with(" | owner"), "{}", lines[15]);
    assert_eq!(lines[16], "KS_TYPE | :KS_TYPE:Shelf | owner");
    assert_eq!(lines[17], lines[16]);
    // A list whose items are of a hidden type is not shown either.
    assert_eq!(
        lines[18],
        "KS_REFINEMENT | codes[1]:KS_REFINEMENT:Backup name:KS_REFINEMENT:string | name"
    );
}

/// A list of files holds the one file that somebody chose, as it holds the one
/// text of a name sent once. A map that anybody can write is no file.
#[test]
fn one_file_fills_a_list_of_files() {
    let p = Project::new();
    let file = "export struct Upload { name: string, id: private int }\n\
                export fn take(name: string): Upload => Upload(name: name, id: 1)\n";
    p.put("upload.kscript", file);
    let source = format!(
        r#"import "./upload.kscript" as http
{TOLD}
struct Album {{ title: string, photos: list<http.Upload> }}
fn album(photos: any): string {{
    let read: Album = Album.fromForm({{title: "Sea", photos: photos}}) catch Type => return told(err)
    return read.photos->map(fn(p) => p.name)->join(",")
}}
echo album(http.take("a"))
echo album([http.take("a"), http.take("b")])
echo album({{name: "a"}})
echo album({{name: "a", id: 1}})
"#
    );
    let lines = p.lines(&source);
    assert_eq!(lines[..2], ["a", "a,b"]);
    assert_eq!(
        lines[2..],
        ["KS_TYPE | photos:KS_TYPE:list<Upload> | title"; 2]
    );
}

#[test]
fn numbers_and_checkboxes_have_one_spelling() {
    let p = Project::new();
    let source = r#"
struct One { n?: float, b?: bool }
fn n(text: string): string {
    let one: One = One.fromForm({n: text}) catch Type => return err.path + err.code
    return "{one.n}"
}
fn b(text: string): string {
    let one: One = One.fromForm({b: text}) catch Type => return err.path + err.code
    return "{one.b}"
}
for text in ["0", "1.50", "-0.5", "0.25", "12", "123456789012345.123456789012345"] { echo n(text) }
for text in ["-0", "-0.0", "01.5", ".5", "5.", "1e3", "+1", " 1", "1,5", "inf", "NaN", "1234567890123456", "0.1234567890123456"] { echo n(text) }
for text in ["on", "true", "1", "off", "false", "0"] { echo b(text) }
for text in ["yes", "TRUE", "2", " on"] { echo b(text) }
"#;
    let lines = p.lines(source);
    assert_eq!(lines[..5], ["0.0", "1.5", "-0.5", "0.25", "12.0"]);
    assert!(lines[5].starts_with("123456789012345."), "{}", lines[5]);
    assert_eq!(lines[6..19], ["nKS_TYPE"; 13]);
    assert_eq!(
        lines[19..25],
        ["true", "true", "true", "false", "false", "false"]
    );
    assert_eq!(lines[25..], ["bKS_TYPE"; 4]);
}

#[test]
fn a_form_reads_unions_covers_and_values_that_are_not_text() {
    let p = Project::new();
    let source = format!(
        r#"{TOLD}
struct Card {{ kind: "card", number: hidden string, cents: int }}
struct Bank {{ kind: "bank", number: string, fast: bool }}
type Payment = Card | Bank
fn pay(fields: map): string {{
    let payment: Payment = Payment.fromForm(fields) catch Type => return told(err)
    return match payment {{ Card => "card {{payment.cents}} {{payment.number->isHidden()}}", Bank => "bank {{payment.fast}}" }}
}}
struct Kept {{ secret: string, count: int, picture: map }}
fn kept(): string {{
    let read = Kept.fromForm({{secret: "s"->hide(), count: 3, picture: {{size: "3"}}}}) catch Type => return told(err)
    return "ok"
}}
struct Shown {{ count: int, picture: map }}
fn shown(): string {{
    let read = Shown.fromForm({{count: 3, picture: {{size: "3"}}}}) catch Type => return told(err)
    return read->toJson()
}}
echo pay({{kind: "card", number: "4111", cents: "12"}})
echo pay({{kind: "bank", number: "1"}})
echo pay({{kind: "card", number: "4111", cents: "x"}})
echo pay({{kind: "cash"}})
echo pay({{}})
echo kept()
echo shown()
"#
    );
    let lines = p.lines(&source);
    assert_eq!(lines[..2], ["card 12 true", "bank false"]);
    // `number` is hidden in one of the two structs, so it is never shown.
    assert_eq!(lines[2], "KS_TYPE | cents:KS_TYPE:int | cents,fast,kind");
    assert!(lines[3].contains("kind:KS_REFINEMENT:"), "{}", lines[3]);
    assert!(lines[4].contains("kind:KS_FIELD:"), "{}", lines[4]);
    assert_eq!(lines[5], "ok");
    assert_eq!(lines[6], r#"{"count":3,"picture":{"size":"3"}}"#);
}

#[test]
fn other_boundaries_stay_strict_and_an_uncaught_failure_ends_the_program() {
    let p = Project::new();
    let source = r#"
struct Book { pages: int, tags: list<string> }
fn raw(value: any): any => value
fn bind(value: any): string {
    let book: Book = raw(value) catch Type => return err.errors->map(fn(e) => "{e.path}:{e.code}:{e.expected}")->join(" ")
    return "ok"
}
echo bind({pages: "4", tags: ["a"]})
echo bind({pages: 4, tags: "a"})
echo bind({pages: 4})
"#;
    assert_eq!(
        p.lines(source),
        [
            "pages:KS_TYPE:int",
            "tags:KS_TYPE:list<string>",
            "tags:KS_FIELD:list<string>"
        ]
    );
    let ends = |fields: &str| {
        p.ends(&format!(
            "struct Book {{ mail: email, pages: int }}\necho Book.fromForm({fields}).pages"
        ))
    };
    assert_eq!(ends("{mail: \"a\", pages: \"4\"}"), "KS_EMAIL");
    assert_eq!(ends("{mail: \"\", pages: \"4\"}"), "KS_FIELD");
}

#[test]
fn reading_a_form_is_refused_where_it_cannot_work() {
    let p = Project::new();
    let head = "struct Book { pages: int }\nstruct Page<T> { items: list<T> }\ninterface A { a: int }\ninterface B { b: int }\ntype Either = A | B\n";
    for (line, code, at) in [
        ("echo Book.fromForm()", "KS_ARGUMENT", "Book.fromForm()"),
        (
            "echo Book.fromForm({}, {})",
            "KS_ARGUMENT",
            "Book.fromForm({}, {})",
        ),
        (
            "echo Book.fromForm(fields: {})",
            "KS_ARGUMENT",
            "fields: {}",
        ),
        ("echo Book.fromForm(\"pages=4\")", "KS_TYPE", "\"pages=4\""),
        ("echo Book.fromForm([1])", "KS_TYPE", "[1]"),
        ("echo Book.fromForm({}->hide())", "KS_HIDDEN", "{}->hide()"),
        ("echo Either.fromForm({})", "KS_TYPE", "Either.fromForm({})"),
    ] {
        p.refuses(&format!("{head}{line}"), code, at);
    }
    // Not a struct: no such name.
    p.put(
        "main.test.kscript",
        &format!("{head}echo Page.fromForm({{}})"),
    );
    assert_eq!(p.run(&["check", "main.test.kscript"]).0, Some(3));
    // A local binding of the same name is what the call is on.
    p.put(
        "main.test.kscript",
        &format!("{head}fn f(Book: map): any => Book.fromForm({{}})\necho f({{}})"),
    );
    assert_ne!(p.run(&["run", "main.test.kscript"]).0, Some(0));
    p.put(
        "models.kscript",
        "export struct Book { pages: int }\nstruct Own { pages: int }\n",
    );
    let import = "import './models.kscript' as models\n";
    p.refuses(
        &format!("{import}echo models.Own.fromForm({{}})"),
        "KS_PRIVATE",
        "models.Own",
    );
    let lines = p.lines(
        "import './models.kscript' as models { Book }\necho models.Book.fromForm({pages: \"4\"}).pages + Book.fromForm({pages: \"5\"}).pages"
    );
    assert_eq!(lines, ["9"]);
}

const COMPONENT: &str = r#"export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Spec { name: string }
export fn block(name: string): Spec => {name: name}
export fn field(self: Spec, name: string, type: FieldType): Spec => self
export fn member(self: Spec, name: string): Spec => self
"#;

#[test]
fn the_inputs_of_a_component_action_read_by_the_same_rules() {
    let p = Project::new();
    p.put("component.kscript", COMPONENT);
    let source = r#"import './component.kscript' as component
type Share with [float] { min: 0 }
component Cart {
    text: string
    action order(price: float, gift: bool, sizes: list<int>, by: int, note: string, mark: bool?) => {text: "{price} {gift} {sizes} {by} {note} {mark ?? "-"}"}
}
fn post(sent: map): string {
    let next: Cart = Cart.apply({text: ""}, Cart.Action.order, sent) catch Validation => return err.errors->map(fn(e) => "{e.path}:{e.code}:{e.expected}")->join(" ")
    return next.text
}
fn base(): map => {price: "1.50", by: "2", note: ""}
echo post(base())
echo post(base()->merge({gift: "on", sizes: "4", mark: "off"}))
echo post(base()->merge({sizes: ["4", "5"], price: 2.5, by: 3, gift: true}))
echo post(base()->merge({sizes: ["4", "x"], price: "1,5", gift: "yes", by: "02"}))
echo post({by: "2", note: ""})
echo post(base()->merge({extra: "1"}))
"#;
    let source = source.replace("type Share with [float] { min: 0 }\n", "");
    assert_eq!(
        p.lines(&source),
        [
            "1.5 false [] 2  -",
            "1.5 true [4] 2  false",
            "2.5 true [4, 5] 3  -",
            "by:KS_TYPE:int gift:KS_TYPE:bool price:KS_TYPE:float sizes[1]:KS_TYPE:int",
            "price:KS_FIELD:float",
            ":KS_FIELD:",
        ]
    );
}

pub(crate) const HTTP: &str = "export interface Request { path: string, token: string }\n";

const AUTH: &str = r#"import './http.kscript' as http
export interface User { name: string }
export fn provide(request: http.Request): User? {
    echo "provide"
    return request.token == "" ? null : {name: request.token}
}
"#;

/// A block library with the hooks of a form. It says which hook answered.
pub(crate) const ROUTES: &str = r#"import './http.kscript' as http
export interface State { path: string, url: string, token: string, sent: map?, json: map?, many?: list, browser: bool, denied: int }
export interface Form { values: map?, shown: map, errors: list }
export fn block(url: string, sent: map? = null, json: map? = null, many: list? = null, token: string = "", browser: bool = true): State {
    return {path: "", url: url, token: token, sent: sent, json: json, many: many, browser: browser, denied: 0}
}
export fn post(self: State, path: string): State => {path: path, url: self.url, token: self.token, sent: self.sent, json: self.json, many: self.many, browser: self.browser, denied: self.denied}
fn split(path: string): list => path->split("/")
export fn matches(self: State): bool => self.denied == 0 and split(self.path)[1] == split(self.url)[1] and split(self.path).length == split(self.url).length
export fn request(self: State): http.Request => {path: self.url, token: self.token}
export fn form(self: State): map? => self.sent
export fn input(self: State): map? => self.json
export fn inputList(self: State): list? => self.many
export fn param(self: State, name: string): string? => pathParam(self, name)
export fn pathParam(self: State, name: string): string? {
    let names = split(self.path)
    for at in 0..names.length { if names[at] == ":" + name { return split(self.url)[at] } }
    return null
}
export fn guardUse(self: State, allowed: bool): State {
    if allowed or not matches(self) => return self
    return {path: self.path, url: self.url, token: self.token, sent: self.sent, json: self.json, many: self.many, browser: self.browser, denied: 403}
}
export fn reject(self: State, name: string): string => "reject " + name
export fn unauthorized(self: State, name: string): string => "401 " + name
fn told(err: map): string {
    let each = err.errors->map(fn(e) => "{e.path}:{e.code}:{e.expected}")->join(" ")
    return each + " | " + err.showable->join(",")
}
export fn invalid(self: State, err: map): string => "422 " + told(err)
export fn refusal(self: State, err: map?): Form? {
    if not self.browser => return null
    if err == null => return {values: null, shown: {}, errors: []}
    var shown = {}
    let sent = self.sent ?? self.json ?? {}
    for name in err.showable { if sent->has(name) { shown = shown->set(name, sent[name]) } }
    return {values: null, shown: shown, errors: err.errors}
}
export fn handle(self: State, value: string): string => value
export fn handleHtml(self: State, value: string): string => "html " + value
export fn handleRefused(self: State, form: Form, page: string): string => "again " + page
export fn finish(self: State): string => self.denied > 0 ? "denied {self.denied}" : "miss"
export fn fail(self: State, err: map): string => "fail " + err.type
"#;

pub(crate) const VIEW: &str = r#"export sealed type Html with [string] {}
export fn escapeValue(value: any): string => "{value}"->replace("<", "&lt;")
export fn escapeUrl(value: any, attribute: string, next: string): string => "{value}"
export fn escapePath(value: any): string => "{value}"
"#;

const APP: &str = r#"import './http.kscript' as http
import './auth.kscript' as auth
import './routes.kscript' as routes
import './view.kscript' as view
struct NewBook { title: string with { min: 2 }, pages: int, tags: list<string>, password?: hidden string }
view Page(form: routes.Form, by: string) {
    ```html
<p>{by} {form.shown->toJson()} {form.errors->map(fn(e) => "{e.path}:{e.code}")->join(" ")}</p>
    ```
}
fn store(input: NewBook): string {
    if input.title == "Taken" => throw {type: "Validation", message: "x", showable: ["password"], errors: [{code: "", path: "title", expected: "", message: "Taken"}]}
    if input.title == "Bare" => throw Validation "x"
    if input.title == "Other" => throw Other "x"
    return "{input.title} {input.pages} {input.tags}"
}
fn page(form: routes.Form): view.Html => Page(form, "-")
fn broken(form: routes.Form): view.Html {
    throw {type: "Validation", message: "x", errors: []}
}
fn owned(user: auth.User, id: int, input: NewBook): string => user.name + " " + store(input) + " {id}"
fn ownPage(form: routes.Form, request: http.Request, id: int, user: auth.User): view.Html => Page(form, "{user.name} {request.path} {id}")
fn known(user: auth.User): bool => user.name != "eve"
"#;

fn application() -> Project {
    let p = Project::new();
    p.put("http.kscript", HTTP);
    p.put("auth.kscript", AUTH);
    p.put("routes.kscript", ROUTES);
    p.put("view.kscript", VIEW);
    p
}

#[test]
fn a_typed_handler_reads_a_form_by_type_and_json_strictly() {
    let p = application();
    let source = format!(
        r#"{APP}
fn sent(form: map): string => routes("/books", sent: form, browser: false) {{ post("/books", store) }}
fn json(body: map): string => routes("/books", json: body, browser: false) {{ post("/books", store) }}
echo sent({{title: "Dune", pages: "412", tags: "a"}})
echo sent({{title: "Dune", pages: "412"}})
echo sent({{title: "D", pages: "4.0", tags: ["a"], password: "p"}})
echo json({{title: "Dune", pages: 412, tags: ["a"]}})
echo json({{title: "Dune", pages: "412", tags: "a"}})
echo json({{title: "Dune", pages: 412}})
echo routes("/books") {{ post("/books", store) }}
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "Dune 412 [a]",
            "Dune 412 []",
            "422 pages:KS_TYPE:int title:KS_REFINEMENT:string | pages,tags,title",
            "Dune 412 [a]",
            "422 pages:KS_TYPE:int tags:KS_TYPE:list<string> | pages,tags,title",
            "422 tags:KS_FIELD:list<string> | pages,tags,title",
            "reject body",
        ]
    );
}

#[test]
fn a_refused_form_is_shown_by_the_applications_page() {
    let p = application();
    let source = format!(
        r#"{APP}
fn sent(form: map?, browser: bool = true): string => routes("/books", sent: form, browser: browser) {{ post("/books", store)->refused(page) }}
fn json(body: map): string => routes("/books", json: body) {{ post("/books", store)->refused(page) }}
echo sent({{title: "Dune", pages: "412"}})
echo sent({{title: "<", pages: "x", tags: "a", password: "secret"}})
echo sent({{title: "Taken", pages: "1", password: "secret"}})
echo sent({{title: "Bare", pages: "1"}})
echo sent({{title: "Other", pages: "1"}})
echo sent(null)
echo sent({{title: "D", pages: "1"}}, false)
echo sent({{title: "Taken", pages: "1"}}, false)
echo sent(null, false)
echo json({{title: "Dune", pages: "1", tags: []}})
echo routes("/books", sent: {{title: "D", pages: "1"}}) {{ post("/books", store)->refused(broken) }}
echo routes("/books", sent: {{title: "D", pages: "1"}}) {{ post("/books", store)->refused(broken)->use(fn() => false) }}
echo routes("/none") {{ post("/books", store)->refused(page) }}
"#
    );
    let lines = p.lines(&source);
    let again = |shown: &str, errors: &str| format!("again <p>- {shown} {errors}</p>");
    assert_eq!(lines[0], "Dune 412 []");
    // The hidden field is never shown, and neither is it when a handler says so.
    assert_eq!(
        lines[1],
        again(
            r#"{"pages":"x","tags":"a","title":"&lt;"}"#,
            "pages:KS_TYPE title:KS_REFINEMENT"
        )
    );
    assert_eq!(
        lines[2],
        again(r#"{"pages":"1","title":"Taken"}"#, "title:")
    );
    // Without a list of fields the failure is answered as before.
    assert_eq!(lines[3], "fail Validation");
    assert_eq!(lines[4], "fail Other");
    assert_eq!(lines[5], again("{}", ""));
    // A client that is no browser gets the answer of a route without a page.
    assert!(lines[6].starts_with("422 title:KS_REFINEMENT:string |"));
    assert_eq!(lines[7], "fail Validation");
    assert_eq!(lines[8], "reject body");
    assert_eq!(
        lines[9],
        again(r#"{"pages":"1","tags":[],"title":"Dune"}"#, "pages:KS_TYPE")
    );
    // A page that fails is not shown a second time.
    assert_eq!(lines[10], "fail Validation");
    assert_eq!(lines[11], "denied 403");
    assert_eq!(lines[12], "miss");
}

#[test]
fn the_page_takes_what_a_guard_takes_and_asks_once() {
    let p = application();
    let route = r#"post("/books/:id", owned)->use(known)->refused(ownPage)"#;
    let source = format!(
        r#"{APP}
fn sent(url: string, token: string, form: map): string => routes(url, sent: form, token: token) {{ {route} }}
echo sent("/books/7", "ann", {{title: "Dune", pages: "1"}})
echo sent("/books/7", "ann", {{title: "D", pages: "1"}})
echo sent("/books/7", "eve", {{title: "D", pages: "1"}})
echo sent("/books/x", "ann", {{title: "D", pages: "1"}})
echo sent("/books/7", "", {{title: "D", pages: "1"}})
"#
    );
    assert_eq!(
        p.lines(&source),
        [
            "provide",
            "ann Dune 1 [] 7",
            "provide",
            r#"again <p>ann /books/7 7 {"pages":"1","title":"D"} title:KS_REFINEMENT</p>"#,
            "provide",
            "denied 403",
            "provide",
            "reject id",
            "provide",
            "401 user",
        ]
    );
}

#[test]
fn a_page_that_cannot_answer_is_refused_where_it_is_named() {
    let p = application();
    let app = |more: &str, route: &str| {
        format!("{APP}{more}\necho routes(\"/books\") {{\n    {route}\n}}\n")
    };
    let leaf = |modifiers: &str| format!("post(\"/books\", store){modifiers}");
    for (more, route, code, at) in [
        (
            "",
            leaf("->refused(page)->refused(ownPage)"),
            "KS_DUPLICATE",
            "refused",
        ),
        ("", leaf("->refused()"), "KS_MISSING", "refused"),
        ("", leaf("->refused(form: page)"), "KS_LABEL", "form: page"),
        ("", leaf("->refused(page, page)"), "KS_ARGUMENT", "page"),
        (
            "fn two(form: routes.Form, input: NewBook): view.Html => Page(form, \"\")",
            leaf("->refused(two)"),
            "KS_ROUTE_PARAM",
            "two",
        ),
        (
            "fn none(request: http.Request): view.Html => page({values: null, shown: {}, errors: []})",
            leaf("->refused(none)"),
            "KS_SIGNATURE",
            "none",
        ),
        (
            "fn text(form: routes.Form): string => \"<b>\"",
            leaf("->refused(text)"),
            "KS_SIGNATURE",
            "text",
        ),
        (
            "fn maybe(form: routes.Form): view.Html? => null",
            leaf("->refused(maybe)"),
            "KS_SIGNATURE",
            "maybe",
        ),
        (
            "fn keyed(form: routes.Form, id: int): view.Html => page(form)",
            leaf("->refused(keyed)"),
            "KS_ROUTE_PARAM",
            "keyed",
        ),
        (
            "fn bodiless(request: http.Request): string => \"x\"",
            "post(\"/books\", bodiless)->refused(page)".into(),
            "KS_ROUTE_PARAM",
            "refused",
        ),
        (
            "",
            "post(\"/books\")->refused(page) { return \"x\" }".into(),
            "KS_ROUTE_PARAM",
            "refused",
        ),
    ] {
        p.refuses(&app(more, &route), code, at);
    }
    p.lines(&app("", &leaf("->refused(page: page)")));
    // The library must have both hooks, with the shapes the compiler calls.
    let source = app("", &leaf("->refused(page)"));
    for (from, to) in [
        ("export fn refusal(", "fn refusal("),
        ("export fn handleRefused(", "fn handleRefused("),
        (
            "refusal(self: State, err: map?): Form?",
            "refusal(self: State, err: map): Form?",
        ),
        (
            "handleRefused(self: State, form: Form,",
            "handleRefused(self: State, form: map,",
        ),
    ] {
        assert!(ROUTES.contains(from));
        p.put("routes.kscript", &ROUTES.replace(from, to));
        p.refuses(&source, "KS_SIGNATURE", "refused");
    }
    p.put(
        "routes.kscript",
        &ROUTES.replace(
            "export fn form(self: State): map?",
            "export fn form(self: State): map",
        ),
    );
    p.refuses(&source, "KS_SIGNATURE", "store");
}

#[test]
fn completion_and_describe_know_form_reading_and_the_page() {
    let p = application();
    let complete = |before: &str, after: &str| -> Vec<String> {
        p.put("main.test.kscript", &format!("{before}{after}"));
        let at = before.len().to_string();
        let found = p.ok(&["complete", "main.test.kscript", &at]);
        let items = found["items"].as_array().unwrap().iter();
        items.map(|i| i.as_str().unwrap().to_owned()).collect()
    };
    let head =
        "struct Book { pages: int }\nenum Color { red }\nstruct Page<T> { items: list<T> }\n";
    assert_eq!(
        complete(&format!("{head}let b = Book."), ""),
        ["fromForm()"]
    );
    assert_eq!(
        complete(&format!("{head}let b = Book.fro"), "({})"),
        ["fromForm"]
    );
    assert_eq!(
        complete(&format!("{head}let b = Color."), ""),
        ["red", "values"]
    );
    assert!(complete(&format!("{head}let b = Page."), "").is_empty());
    let open = format!("{APP}echo routes(\"/books\") {{ post(\"/books\", store)->");
    let modifiers = complete(&open, " }");
    for name in ["use()", "refused()"] {
        assert!(modifiers.iter().any(|m| m == name), "{name}: {modifiers:?}");
    }
    let pages = complete(&format!("{open}refused(pag"), ") }");
    assert_eq!(pages, ["page: "]);

    p.put("main.test.kscript", head);
    let data = p.ok(&["describe", "main.test.kscript"]);
    let types = data["types"].as_array().unwrap();
    let named = |name: &str| types.iter().find(|t| t["name"] == name).unwrap();
    assert_eq!(named("Book")["fromForm"]["result"], "Book");
    assert!(named("Page").get("fromForm").is_none());
}

#[test]
fn a_librarys_own_function_named_form_is_no_hook() {
    let p = application();
    let source = format!(
        r#"{APP}
fn json(body: map): string => routes("/books", json: body) {{ post("/books", store) }}
echo json({{title: "Dune", pages: "412", tags: ["a"]}})
"#
    );
    // It takes more than the block, so the library is read as in 0.16.0, which
    // converts the text of either kind of body.
    let hook = "export fn form(self: State): map? => self.sent";
    assert!(ROUTES.contains(hook));
    p.put(
        "routes.kscript",
        &ROUTES.replace(
            hook,
            "export fn form(self: State, name: string): string => name",
        ),
    );
    assert_eq!(p.lines(&source), ["Dune 412 [a]"]);
}

#[test]
fn a_page_behind_a_handlers_own_policy_is_not_shown_to_others() {
    let p = application();
    let source = format!(
        r#"{APP}
fn mayStore(user: auth.User): bool => user.name == "ann"
fn guarded(user: auth.User, input: NewBook): string->can(mayStore) => store(input)
fn sent(token: string, form: map?): string => routes("/books", sent: form, token: token) {{ post("/books", guarded)->refused(page) }}
echo sent("ann", {{title: "D", pages: "1"}})
echo sent("bob", {{title: "D", pages: "1"}})
echo sent("bob", null)
"#
    );
    let lines = p.lines(&source);
    let lines: Vec<_> = lines.iter().filter(|line| *line != "provide").collect();
    assert!(lines[0].starts_with("again "), "{}", lines[0]);
    assert_eq!(lines[1..], ["fail Forbidden", "fail Forbidden"]);
}

/// A library whose reply is a record, so a page may set headers.
const REPLIES: &str = r#"import './http.kscript' as http
export interface State { path: string, sent: map? }
export interface Reply { status: int, body: string, policy: string }
export interface Form { errors: list }
export fn block(sent: map?): State => {path: "", sent: sent}
export fn post(self: State, path: string): State => {path: path, sent: self.sent}
export fn matches(self: State): bool => true
export fn form(self: State): map? => self.sent
export fn input(self: State): map? => null
export fn param(self: State, name: string): string? => null
export fn pathParam(self: State, name: string): string? => null
fn reply(status: int, body: string): Reply => {status: status, body: body, policy: "none"}
export fn reject(self: State, name: string): Reply => reply(400, name)
export fn invalid(self: State, err: map): Reply => reply(422, "json")
export fn refusal(self: State, err: map?): Form? => {errors: err?.errors ?? []}
export fn handle(self: State, value: Reply): Reply => value
export fn handleHtml(self: State, value: string): Reply => reply(200, "page")
export fn refusedHtml(self: State, markup: string): Reply => reply(422, markup)
export fn handleRefused(self: State, form: Form, page: Reply): Reply => {status: 422, body: page.body, policy: page.policy}
export fn finish(self: State): Reply => reply(404, "")
"#;

#[test]
fn a_page_may_return_the_librarys_own_reply() {
    let p = application();
    p.put("replies.kscript", REPLIES);
    let app = r#"import './http.kscript' as http
import './replies.kscript' as routes
import './view.kscript' as view
struct NewBook { pages: int }
view Page(count: int) {
    ```html
<p>{count}</p>
    ```
}
fn store(input: NewBook): routes.Reply => {status: 201, body: "{input.pages}", policy: ""}
fn page(form: routes.Form): view.Html => Page(form.errors.length)
fn full(form: routes.Form): routes.Reply => {status: 200, body: "own", policy: "same-origin"}
"#;
    let source = format!(
        r#"{app}
fn show(reply: routes.Reply): string => "{{reply.status}} {{reply.body}} {{reply.policy}}"
echo show(routes({{pages: "4"}}) {{ post("/", store)->refused(page) }})
echo show(routes({{pages: "x"}}) {{ post("/", store)->refused(page) }})
echo show(routes({{pages: "x"}}) {{ post("/", store)->refused(full) }})
"#
    );
    assert_eq!(
        p.lines(&source),
        ["201 4 ", "422 <p>1</p> none", "422 own same-origin"]
    );
    p.refuses(
        &format!("{app}fn text(form: routes.Form): string => \"<b>\"\nlet r = routes(null) {{ post(\"/\", store)->refused(text) }}"),
        "KS_SIGNATURE",
        "text",
    );
}
