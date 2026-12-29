//! Plan step 19: a model is returned only when it is declared `exposed`. The
//! model library opts in with `exposed: bool` on `block`; a program that holds
//! one then returns only types whose whole shape is declared.
// Block result hooks are a `host` feature.
#![cfg(feature = "host")]
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export fn block(name: string, table: string = "t", exposed: bool = false): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn page(self: Model): list => []
"#;

// The same library before it learns `exposed`.
const OLD: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export fn block(name: string, table: string = "t"): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
"#;

const ROUTES: &str = r#"
export interface State { url: string, path: string }
export fn block(url: string): State => {url: url, path: ""}
export fn get(self: State, path: string): State => {url: self.url, path: path}
export fn matches(self: State): bool => self.url == self.path
export fn handle(self: State, value: any): string => value->toJson()
export fn finish(self: State): string => "miss"
"#;

const MODELS: &str = r#"import './orm.kscript' as orm
export orm Secret { id: int, hash: string }
export orm Post(exposed) { id: int, title: string }
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-expose-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("orm.kscript", ORM);
        p.put("old.kscript", OLD);
        p.put("routes.kscript", ROUTES);
        p.put("models.kscript", MODELS);
        p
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
    fn diagnostic(&self, source: &str) -> Value {
        self.put("main.test.kscript", source);
        let (status, mut data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(1), "{source}\n{data}");
        data["diagnostics"][0].take()
    }
    fn accepts(&self, source: &str) {
        self.put("main.test.kscript", source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(0), "{source}\n{data}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn app(declarations: &str, route: &str) -> String {
    format!(
        "import './orm.kscript' as orm\nimport './routes.kscript' as routes\n\
         import './models.kscript' as models\n{declarations}\n\
         fn serve(): string {{\n    return routes(\"/a\") {{\n        {route}\n    }}\n}}\necho serve()\n"
    )
}

const BOOK: &str = "orm Book { id: int, hash: string }\n";

#[test]
fn an_unexposed_model_cannot_be_returned() {
    let p = Project::new("refused");
    let one = "{id: 1, hash: 'x'}";
    for (declarations, model) in [
        (format!("fn show(): Book => {one}"), "Book"),
        (format!("fn show(): Book? => {one}"), "Book"),
        (format!("fn show(): list<Book> => [{one}]"), "Book"),
        (
            format!("struct Card {{ book: Book }}\nfn show(): Card => {{book: {one}}}"),
            "Book",
        ),
        (
            format!("struct Card {{ books: list<Book>? }}\nfn show(): Card => {{books: [{one}]}}"),
            "Book",
        ),
        (format!("fn show(): models.Secret => {one}"), "Secret"),
        (
            "enum Result { found(book: Book), missing }\nfn show(): Result => Result.missing"
                .to_owned(),
            "Book",
        ),
    ] {
        let source = app(&format!("{BOOK}{declarations}"), "get(\"/a\", show)");
        let d = p.diagnostic(&source);
        assert_eq!(d["code"], "KS_EXPOSE", "{source}\n{d}");
        assert_eq!(d["model"], model, "{source}\n{d}");
    }
}

#[test]
fn a_map_of_a_model_is_held_to_the_same_rule() {
    let p = Project::new("maps");
    let one = "{id: 1, hash: 'x'}";
    for declarations in [
        format!("fn show(): map<Book> => {{a: {one}}}"),
        format!("fn show(): map<list<Book>> => {{a: [{one}]}}"),
        format!("fn show(): list<map<Book>> => [{{a: {one}}}]"),
        format!("struct Card {{ books: map<Book> }}\nfn show(): Card => {{books: {{a: {one}}}}}"),
    ] {
        let source = app(&format!("{BOOK}{declarations}"), "get(\"/a\", show)");
        let d = p.diagnostic(&source);
        assert_eq!(d["code"], "KS_EXPOSE", "{source}\n{d}");
        assert_eq!(d["model"], "Book", "{source}\n{d}");
    }
    // A model that is left out stays out of each value of a map.
    let models = "orm Shelf(exposed) { id: int, book: Book }\n\
                  fn show(): map<Shelf> => {a: {id: 5, book: {id: 1, hash: 'x'}}}";
    let source = app(&format!("{BOOK}{models}"), "get(\"/a\", show)");
    let (json, notes) = sent(&p, &source);
    assert_eq!(
        (json, notes.len()),
        (serde_json::json!({"a": {"id": 5}}), 1)
    );
}

#[test]
fn a_result_the_compiler_cannot_see_through_is_refused() {
    let p = Project::new("opaque");
    for declarations in [
        "fn show(): any => {id: 1, hash: 'x'}",
        "fn show(): map => {id: 1, hash: 'x'}",
        "fn show(): list => Book->page()",
        "fn show() => Book->page()",
        "struct Card { extra: any }\nfn show(): Card => {extra: 1}",
    ] {
        let source = app(&format!("{BOOK}{declarations}"), "get(\"/a\", show)");
        let d = p.diagnostic(&source);
        assert_eq!(d["code"], "KS_EXPOSE", "{source}\n{d}");
    }
}

#[test]
fn an_inline_handler_is_held_to_the_same_rule_at_the_returned_value() {
    let p = Project::new("inline");
    let source = app(
        BOOK,
        "get(\"/a\") {\n            let secret: Book = {id: 1, hash: 'x'}\n            return secret\n        }",
    );
    let d = p.diagnostic(&source);
    assert_eq!(d["code"], "KS_EXPOSE", "{d}");
    let start = source.rfind("secret").unwrap();
    assert_eq!(d["start"], start, "{d}");
    assert_eq!(d["end"], start + "secret".len(), "{d}");
}

#[test]
fn only_a_written_constant_exposes_a_model() {
    let p = Project::new("flag");
    let show = "fn show(): Book => {id: 1}";
    let source = |header: &str| {
        app(
            &format!("orm Book{header} {{ id: int }}\n{show}"),
            "get(\"/a\", show)",
        )
    };
    for header in ["(exposed)", "(exposed: true)", "(\"books\", exposed)"] {
        p.accepts(&source(header));
    }
    for header in ["", "(not exposed)", "(exposed: false)", "(\"books\", true)"] {
        let d = p.diagnostic(&source(header));
        assert_eq!(d["code"], "KS_EXPOSE", "{header} {d}");
    }
    for (header, code) in [("(exposed: yes)", "KS_CONST"), ("(exposed)", "KS_ARGUMENT")] {
        let binding = if code == "KS_CONST" { "yes" } else { "exposed" };
        let text = app(
            &format!("let {binding} = false\norm Book{header} {{ id: int }}\n{show}"),
            "get(\"/a\", show)",
        );
        let d = p.diagnostic(&text);
        assert_eq!(d["code"], code, "{text}\n{d}");
    }
}

#[test]
fn an_add_on_around_a_handler_changes_no_exposure() {
    let p = Project::new("wrapped");
    let same = "modifier same<T> on fn(): T { return next() }\n";
    let route = "get(\"/a\", show)";
    let book = "{id: 1, hash: 'x'}";
    let source = format!("{same}{BOOK}fn show(): Book->same() => {book}");
    assert_eq!(p.diagnostic(&app(&source, route))["code"], "KS_EXPOSE");
    let source = format!(
        "{same}{BOOK}orm Shelf(exposed) {{ id: int, book: Book }}\n\
         fn show(): Shelf->same() => {{id: 5, book: {book}}}"
    );
    let (value, notes) = sent(&p, &app(&source, route));
    assert_eq!((value, notes.len()), (serde_json::json!({"id": 5}), 1));
}

#[test]
fn an_exposed_model_composes_only_exposed_ones() {
    let p = Project::new("composed");
    for (declarations, model) in [
        ("orm Admin(exposed) with [Book] { level: int }", "Book"),
        (
            "orm Admin(exposed: true) with [models.Secret] { level: int }",
            "Secret",
        ),
        // Through another record, and with no route returning it.
        (
            "interface Middle with [Book] { note: string }\norm Admin(exposed) with [Middle] { level: int }",
            "Book",
        ),
        (
            "export orm Admin(exposed) with [Book] { level: int }",
            "Book",
        ),
    ] {
        let d = p.diagnostic(&app(&format!("{BOOK}{declarations}"), "get(\"/a\") => 'a'"));
        assert_eq!(d["code"], "KS_EXPOSE", "{declarations}\n{d}");
        assert_eq!(d["model"], model, "{declarations}\n{d}");
    }
    for declarations in [
        "orm Admin(exposed) with [models.Post] { level: int }",
        "orm Admin with [Book] { level: int }",
        "interface Named { name: string }\norm Admin(exposed) with [Named] { level: int }",
    ] {
        p.accepts(&app(&format!("{BOOK}{declarations}"), "get(\"/a\") => 'a'"));
    }
}

#[test]
fn exposed_models_and_declared_shapes_are_returned() {
    let p = Project::new("allowed");
    for declarations in [
        "fn show(): models.Post => {id: 1, title: 't'}",
        "fn show(): list<models.Post> => [{id: 1, title: 't'}]",
        "struct Card { title: string, count?: int, tags: list<string> }\n\
         fn show(): Card => {title: 't', tags: ['a']}",
        "fn show(): int => 1",
        "type Name with [string] { max: 8 }\nenum State { open, closed }\n\
         struct Card { name: Name, state: State, price: money? }\n\
         fn show(): Card => {name: 'a', state: State.open, price: null}",
        "fn show(): string => 'ok'",
    ] {
        p.accepts(&app(&format!("{BOOK}{declarations}"), "get(\"/a\", show)"));
    }
    // A public view of an unexposed model carries only its own fields.
    p.put(
        "main.test.kscript",
        &app(
            &format!(
                "{BOOK}struct Public {{ id: int }}\nfn show(): Public {{\n    let book: Book = {{id: 7, hash: 'x'}}\n    return book\n}}"
            ),
            "get(\"/a\", show)",
        ),
    );
    let (status, data) = p.run(&["lock", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let (status, data) = p.run(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(status, Some(0), "{data}");
    assert_eq!(data["result"]["output"], "{\"id\":7}");
}

// The current catalogue has no `exposed` parameter, so nothing changes until
// the model library adds it.
#[test]
fn a_library_that_has_not_opted_in_is_unchanged() {
    let p = Project::new("old");
    p.accepts(
        "import './old.kscript' as old\nimport './routes.kscript' as routes\n\
         old Book { id: int }\nfn one(): Book => {id: 1}\nfn all(): any => [1]\n\
         fn serve(): string {\n    return routes(\"/a\") {\n        get(\"/a\", one)\n        get(\"/b\", all)\n    }\n}\necho serve()\n",
    );
}

/// The JSON a handler sends for `/a`, on the VM and as a standalone program,
/// and the warnings `check` gives.
fn sent(p: &Project, source: &str) -> (Value, Vec<Value>) {
    p.put("main.test.kscript", source);
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{source}\n{data}");
    let mut notes = data["result"]["diagnostics"].as_array().unwrap().clone();
    notes.retain(|n| n["code"] == "KS_SKIPPED");
    let (status, data) = p.run(&["run", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{source}\n{data}");
    let output = data["result"]["output"].as_str().unwrap().to_owned();
    let program = p.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let _ = fs::remove_file(&program);
    let (status, data) = p.run(&[
        "build",
        "main.test.kscript",
        "--out",
        program.to_str().unwrap(),
    ]);
    assert_eq!(status, Some(0), "{data}");
    let native = Command::new(&program).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), output);
    (serde_json::from_str(&output).unwrap(), notes)
}

#[test]
fn an_unexposed_model_inside_an_exposed_one_is_left_out() {
    let p = Project::new("nested");
    let models = "orm Shelf(exposed) { id: int, book: Book, books: list<Book>?, post: models.Post }\n\
                  struct Page { items: list<Shelf>, next: int? }\n\
                  fn shelf(): Shelf => {id: 5, book: {id: 1, hash: 'x'}, books: [{id: 2, hash: 'y'}], post: {id: 3, title: 't'}}\n";
    let kept = serde_json::json!({"id": 5, "post": {"id": 3, "title": "t"}});
    for (show, want) in [
        ("fn show(): Shelf => shelf()", kept.clone()),
        ("fn show(): Shelf? => shelf()", kept.clone()),
        ("fn show(): Shelf? => null", Value::Null),
        (
            "fn show(): list<Shelf> => [shelf(), shelf()]",
            serde_json::json!([kept, kept]),
        ),
        (
            "fn show(): Page => {items: [shelf()], next: null}",
            serde_json::json!({"items": [kept], "next": null}),
        ),
    ] {
        let source = app(&format!("{BOOK}{models}{show}"), "get(\"/a\", show)");
        let (json, notes) = sent(&p, &source);
        assert_eq!(json, want, "{source}");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(notes[0]["severity"], "warning");
        let start = source.rfind("show").unwrap();
        assert_eq!(notes[0]["start"], start, "{notes:?}");
    }
    // An inline handler is held to the same rule.
    let source = app(&format!("{BOOK}{models}"), "get(\"/a\") { return shelf() }");
    let (json, notes) = sent(&p, &source);
    assert_eq!((json, notes.len()), (kept, 1));
}

// Only a model's own field is left out. A struct that names an unexposed
// model, and a field the compiler cannot see through, are still refused.
// Many to many holds the other model's rows, so its mark decides. The link
// model's own fields are never part of a row.
#[test]
fn a_many_to_many_relation_follows_the_other_models_mark() {
    let p = Project::new("many");
    p.put(
        "orm.kscript",
        r#"
export interface Relation { kind: string, by: string, to?: string, model?: Model, through?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation }
export type Id with [int] { min: 1 }
export struct ManyToMany<T> { items: list<T>, loaded: bool = false }
export interface Model { table: string }
export fn block(name: string, exposed: bool = false): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self
"#,
    );
    let source = |tag: &str, options: &str| {
        format!(
            "import './orm.kscript' as orm\nimport './routes.kscript' as routes\n\
             orm Post(exposed) {{ id: orm.Id, tags: orm.ManyToMany<Tag>{options} }}\n\
             orm Tag{tag} {{ id: orm.Id, note: string }}\n\
             orm PostTag {{ id: orm.Id, post: Post.Id, tag: Tag.Id, secret: string }}\n\
             fn show(): Post => {{id: 1, tags: {{items: [{{id: 2, note: 'n'}}], loaded: true}}}}\n\
             fn serve(): string {{\n    return routes(\"/a\") {{\n        get(\"/a\", show)\n    }}\n}}\necho serve()\n"
        )
    };
    for options in ["", "(through: PostTag)"] {
        let (value, notes) = sent(&p, &source("", options));
        assert_eq!(value, serde_json::json!({"id": 1}), "{options}");
        assert_eq!(notes.len(), 1, "{options}");
        let (value, notes) = sent(&p, &source("(exposed)", options));
        assert_eq!(value["tags"]["items"][0]["note"], "n", "{options}");
        assert_eq!(notes.len(), 0, "{options}");
    }
}

#[test]
fn leaving_out_never_widens_what_may_be_returned() {
    let p = Project::new("nested-refused");
    for declarations in [
        "orm Shelf(exposed) { book: Book, extra: any }\nfn show(): Shelf => {book: {id: 1, hash: 'x'}, extra: 1}",
        "orm Shelf(exposed) { book: Book }\nstruct Card { shelf: Shelf, book: Book }\n\
         fn show(): Card => {shelf: {book: {id: 1, hash: 'x'}}, book: {id: 1, hash: 'x'}}",
        "orm Shelf { book: models.Post }\nfn show(): Shelf => {book: {id: 1, title: 'x'}}",
        "orm Shelf(exposed) { book: Book }\nenum Hit { found(shelf: Shelf), missing }\n\
         fn show(): Hit => Hit.missing",
    ] {
        let source = app(&format!("{BOOK}{declarations}"), "get(\"/a\", show)");
        let d = p.diagnostic(&source);
        assert_eq!(d["code"], "KS_EXPOSE", "{source}\n{d}");
    }
}

// Nothing can take a field out of a list of lists, so it is refused in every
// way a handler can come to one, never sent with the field.
#[test]
fn a_list_of_lists_of_a_model_is_refused() {
    let p = Project::new("nested-lists");
    let head = format!(
        "{BOOK}orm Shelf(exposed) {{ id: int, book: Book }}\nstruct Box<T> {{ item: T }}\n\
         fn shelf(): Shelf => {{id: 5, book: {{id: 1, hash: 'x'}}}}\n"
    );
    let show = "get(\"/a\", show)";
    for (declarations, route, code) in [
        ("", "get(\"/a\") { return [[shelf()]] }", "KS_EXPOSE"),
        (
            "fn shelves(): list<Shelf> => [shelf()]",
            "get(\"/a\") { return shelves()->chunk(1) }",
            "KS_EXPOSE",
        ),
        ("fn show() => [[shelf()]]", show, "KS_EXPOSE"),
        (
            "fn show(): list<list<Box<Shelf>>> {\n    let raw: any = [[{item: shelf()}]]\n    return raw\n}",
            show,
            "KS_EXPOSE",
        ),
        // No type holds these at all.
        (
            "fn show(): list<list<Shelf>> => [[shelf()]]",
            show,
            "KS_TYPE",
        ),
        (
            "struct Page<T> { rows: list<T> }\nfn show(): Page<list<Shelf>> => {rows: [[shelf()]]}",
            show,
            "KS_TYPE",
        ),
    ] {
        let source = app(&format!("{head}{declarations}"), route);
        let d = p.diagnostic(&source);
        assert_eq!(d["code"], code, "{source}\n{d}");
    }
}

const WEB: &str = r#"
export interface Response { body: string, headers?: map }
export interface State { url: string, path: string }
export fn block(url: string): State => {url: url, path: ""}
export fn get(self: State, path: string): State => {url: self.url, path: path}
export fn matches(self: State): bool => self.url == self.path
export fn handle(self: State, value: Response): string => value.body
export fn finish(self: State): string => "miss"
"#;

// A response record with a header map stays usable beside unexposed models.
#[test]
fn the_librarys_response_type_is_still_returned() {
    let p = Project::new("reply");
    p.put("web.kscript", WEB);
    let head = "import './orm.kscript' as orm\nimport './web.kscript' as web\n\
                orm Book { id: int }\n";
    for route in ["get(\"/a\", show)", "get(\"/a\") { return {body: 'ok'} }"] {
        p.accepts(&format!(
            "{head}fn show(): web.Response => {{body: 'ok'}}\nfn serve(): string {{\n    return web(\"/a\") {{\n        {route}\n    }}\n}}\necho serve()\n"
        ));
    }
}

// A program's own `declare` can make a model the "view" type, which would be
// rendered instead of serialised.
#[test]
fn a_model_posing_as_a_view_is_refused() {
    let p = Project::new("view");
    p.put(
        "html.kscript",
        "export interface State { url: string, path: string }\n\
         export fn block(url: string): State => {url: url, path: ''}\n\
         export fn get(self: State, path: string): State => {url: self.url, path: path}\n\
         export fn matches(self: State): bool => true\n\
         export fn handle(self: State, value: string): string => value\n\
         export fn handleHtml(self: State, value: string): string => value\n\
         export fn finish(self: State): string => 'miss'\n",
    );
    p.put(
        "view.kscript",
        "import './orm.kscript' as orm\n\
         export orm Page { id: int }\n\
         export fn declare(a: any, b: any, c: any): Page => {id: 1}\n\
         export fn render(v: Page): string => v->toJson()\n",
    );
    let d = p.diagnostic(
        "import './html.kscript' as html\nimport './view.kscript' as view\n\
         fn show(): view.Page => {id: 1}\n\
         fn serve(): string {\n    return html('/a') {\n        get('/a', show)\n    }\n}\necho serve()\n",
    );
    assert_eq!(d["code"], "KS_EXPOSE", "{d}");
}

// A library that also takes methods lowers its blocks to declarations only.
// The model behind such a block is still one.
#[test]
fn a_library_with_methods_keeps_the_rule_wherever_the_model_is_declared() {
    let p = Project::new("members");
    let member = "export fn member(self: Model, name: string): Model => self\n";
    p.put("orm.kscript", &format!("{ORM}{member}"));
    let serve = "fn serve(): string {\n    return routes('/a') {\n        get('/a', show)\n    }\n}\necho serve()\n";
    let imported = |name: &str| {
        format!(
            "import './models.kscript' as models\nimport './routes.kscript' as routes\nfn show(): models.{name} => {{id: 1, {}}}\n{serve}",
            if name == "Post" {
                "title: 'x'"
            } else {
                "hash: 'x'"
            }
        )
    };
    assert_eq!(p.diagnostic(&imported("Secret"))["code"], "KS_EXPOSE");
    p.accepts(&imported("Post"));
    let own = format!(
        "import './orm.kscript' as orm\nimport './routes.kscript' as routes\norm Book {{ id: int }}\nfn show(): Book => {{id: 1}}\n{serve}"
    );
    assert_eq!(p.diagnostic(&own)["code"], "KS_EXPOSE");
    p.accepts(&own.replace("orm Book {", "orm Book(exposed) {"));
}

// JSON in a page is data for a client, like a handler's result.
#[test]
fn page_data_holds_only_exposed_models() {
    let p = Project::new("page");
    p.put(
        "view.kscript",
        "export sealed type Html with [string] {}\nexport fn escapeValue(value: any): string => \"\"\n",
    );
    let page = |ty: &str, slot: &str| {
        format!(
            "import './orm.kscript' as orm\nimport './view.kscript' as view\nimport './models.kscript' as models\n{BOOK}\
             struct Card {{ book: Book }}\nview Page(x: {ty}) {{\n```html\n<script type=\"application/json\">{{{slot}}}</script>\n```\n}}\n"
        )
    };
    for ty in ["Book", "list<Book>", "Card", "models.Secret", "map"] {
        for slot in ["x", "x->toJson()"] {
            let d = p.diagnostic(&page(ty, slot));
            assert_eq!(d["code"], "KS_EXPOSE", "{ty}: {d}");
        }
    }
    // Neither a struct derived from one nor a JSON mapping gets past it.
    for shape in ["Derived", "BookApi"] {
        let source = page("Card", &format!("x->toJson({shape})")).replace(
            "view Page",
            "struct Derived { book from Card }\njson BookApi for Card { book: \"b\" }\nview Page",
        );
        assert_eq!(p.diagnostic(&source)["code"], "KS_VIEW", "{shape}");
    }
    for ty in ["models.Post", "list<models.Post>", "string"] {
        p.accepts(&page(ty, "x"));
    }
}
