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

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-forms-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn run(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
    fn ok(&self, args: &[&str]) -> Value {
        let (code, mut data) = self.run(args);
        assert_eq!(code, Some(0), "{args:?} {data}");
        data["result"].take()
    }
    /// The lines `source` prints, the same on the VM and as a built program.
    fn lines(&self, source: &str) -> Vec<String> {
        self.put("main.test.kscript", source);
        self.ok(&["lock", "main.test.kscript"]);
        let vm = self.ok(&["run", "main.test.kscript", "--locked"]);
        let vm = vm["output"].as_str().unwrap().to_owned();
        let exe = format!("forms{}", std::env::consts::EXE_SUFFIX);
        let mode = match cfg!(feature = "fast-build") {
            true => "--fast",
            false => "--native",
        };
        self.ok(&["build", "main.test.kscript", "--out", &exe, mode, "--locked"]);
        let built = Command::new(self.0.join(&exe))
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        assert_eq!(built.stdout, format!("{vm}\n").as_bytes());
        vm.lines().map(str::to_owned).collect()
    }
    /// The code the program ends with, on both.
    fn ends(&self, source: &str) -> String {
        self.put("main.test.kscript", source);
        let (_, data) = self.run(&["run", "main.test.kscript"]);
        let code = data["diagnostics"][0]["code"].as_str().unwrap().to_owned();
        let exe = format!("{code}{}", std::env::consts::EXE_SUFFIX);
        self.ok(&["build", "main.test.kscript", "--out", &exe]);
        let built = Command::new(self.0.join(&exe)).output().unwrap();
        let text = String::from_utf8(built.stderr).unwrap();
        assert_eq!(text.split_whitespace().next(), Some(code.as_str()), "{text}");
        code
    }
    /// `check` refuses `source` with `code` at `at`.
    fn refuses(&self, source: &str, code: &str, at: &str) {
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
        ("echo Book.fromForm(fields: {})", "KS_ARGUMENT", "fields: {}"),
        ("echo Book.fromForm(\"pages=4\")", "KS_TYPE", "\"pages=4\""),
        ("echo Book.fromForm([1])", "KS_TYPE", "[1]"),
        ("echo Book.fromForm({}->hide())", "KS_HIDDEN", "{}->hide()"),
        ("echo Either.fromForm({})", "KS_TYPE", "Either.fromForm({})"),
    ] {
        p.refuses(&format!("{head}{line}"), code, at);
    }
    // Not a struct: no such name.
    p.put("main.test.kscript", &format!("{head}echo Page.fromForm({{}})"));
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
    let lines = p.lines(&format!(
        "import './models.kscript' as models {{ Book }}\necho models.Book.fromForm({{pages: \"4\"}}).pages + Book.fromForm({{pages: \"5\"}}).pages"
    ));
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
