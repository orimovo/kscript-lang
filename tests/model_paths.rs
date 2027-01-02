//! What a model library learns of a model: the relations a caller names one
//! after another, whether a field has a default, and records inside a generic
//! result. Accepted programs run alike on the VM and as built programs.
use crate::model_records::Project;
#[cfg(feature = "host")]
use crate::support::Package;
#[cfg(feature = "host")]
use serde_json::json;

const LIB: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, hasDefault?: bool, relation?: Relation, targets?: list<string> }
export interface Relation { kind: string, by: string, to?: string, key?: string, toKey?: string, target?: string, model?: Model, through?: Model }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export struct ManyToMany<T> { items: list<T>, loaded: bool = false }
export struct Paged<T> { items: list<T>, first: T?, pages: int = 1, more: Paged<T>? = null }
export struct Pair<A, B> { a: A, b: B }
export interface Model { table: string, columns: string, relations: map, rows: list<map> }
export fn block(name: string, exposed: bool = false): Model => {table: name, columns: "", relations: {}, rows: []}
export fn field(self: Model, name: string, type: FieldType): Model {
    if type.relation != null => return self->set("relations", self.relations->set(name, type.relation))
    return self->set("columns", "{self.columns}{name}={type.default}/{type.hasDefault} ")
}
fn inner(m: map): string => m.relations->keys()->map(fn(k) => m.relations[k]->get("model") == null ? k : "{k}!")->join(",")
fn known(m: any): string => m == null ? "-" : "{m.table}({inner({relations: m.relations})})"
fn relation(step: map): map => step.relation
fn line(step: map): string {
    let r = relation(step)
    let words = ["kind", "by", "to", "target"]->map(fn(k) => r->get(k) ?? "-")->join(" ")
    return "{step.name}: {words} {known(r->get("model"))} {known(r->get("through"))}"
}
fn shown(path: list): string => path->map(fn(step) => line(step))->join(" > ")
export fn load(self: Model, relations: list<Self.Path>, times: int = 1): string => relations->map(fn(path) => shown(path))->join("\n")
export fn one(self: Model, relation?: Self.Path): string => relation == null ? "none" : shown(relation)
export fn told(self: Model, relations: list<Self.Path>): bool => relations->filter(fn(path) => path[0].relation->toJson() != self.relations[path[0].name]->toJson()).length == 0
export fn flat(self: Model, relations: list<Self.Field>): string => "{relations}"
export fn sort(self: Model, column: Self.Field): string => column
export fn add(self: Model, values: Self): string => values->keys()->join(" ")
export fn give(self: Model, row: map): Model => self->set("rows", self.rows->push(row))
export fn first(self: Model): Self => self.rows[0]
export fn page(self: Model): Paged<Self> => {items: self.rows, first: self.rows->first(), more: {items: self.rows, first: null}}
export fn some(self: Model): Paged<Self>? => self.rows.length == 0 ? null : {items: self.rows, first: self.rows->first()}
export fn pair(self: Model): Pair<Self, int> => {a: self.rows[0], b: 2}
export fn beside<T>(self: Model, other: T): Pair<Self, T> => {a: self.rows[0], b: other}
"#;

#[cfg(feature = "host")]
const MODELS: &str = "orm Author { id: orm.Id, name: string, books: orm.HasMany<Book>, boss: Author.Id, team: orm.HasMany<Author>(by: .boss) }
orm Book { id: orm.Id, author: Author.Id, notes: orm.HasMany<Note>(by: .on), tags: orm.ManyToMany<Tag>(through: BookTag) }
orm Note { id: orm.Id, on: Book.Id | Tag.Id }
orm Tag { id: orm.Id }
orm BookTag { id: orm.Id, book: Book.Id, tag: Tag.Id }
";

fn project() -> Project {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p
}

/// Relations need the `host` feature.
#[cfg(feature = "host")]
#[test]
fn a_path_carries_each_relation_as_its_own_model_has_it() {
    let books = "books: HasMany author - - Book(notes,tags) -";
    let team = "team: HasMany boss - - Author(books,team) -";
    project().parity(
        &format!(
            "{MODELS}echo Author->load([.books, .books.notes])
echo Author->load([.team.team.books.tags, books], times: 3)
echo Author->one(.books.notes)
echo Author->one(relation: .books)
echo Author->one()
echo Author->load([])
echo Author->told([.books, .team, .books.notes])
echo Author->flat([.books, team])
fn query(): string => Book()->load([.notes])
echo query()"
        ),
        &[
            books,
            &format!("{books} > notes: HasMany on - book Note() -"),
            &format!("{team} > {team} > {books} > tags: ManyToMany book tag - Tag() BookTag()"),
            books,
            &format!("{books} > notes: HasMany on - book Note() -"),
            books,
            "none",
            "",
            "true",
            "[books, team]",
            "notes: HasMany on - book Note() -",
        ],
    );
}

#[cfg(feature = "host")]
#[test]
fn every_word_of_a_path_is_a_relation() {
    let p = project();
    let eight = ".team.team.team.team.team.team.team.team";
    p.parity(
        &format!("{MODELS}echo Author->load([{eight}]).length > 0"),
        &["true"],
    );
    let nine = format!("{eight}.team");
    let long = format!("Author->load([{nine}])");
    let shadowed = "let books = [1]\necho Author->load([books])";
    for (call, code, at) in [
        // The word itself is named, wherever it stands.
        ("Author->load([.bookz.notes])", "KS_ENUM", "bookz"),
        ("Author->load([.books.nots])", "KS_ENUM", "nots"),
        ("Author->one(.books.nots)", "KS_ENUM", "nots"),
        ("Author->load([.name])", "KS_RELATION", "name"),
        ("Author->load([.books.author])", "KS_RELATION", "author"),
        (&long, "KS_LIMIT", &nine),
        // A verb that takes one level says so.
        ("Author->flat([.books.notes])", "KS_RELATION", "notes"),
        ("Author->sort(.name.length)", "KS_RELATION", "length"),
        ("Author->flat([.bookz.notes])", "KS_ENUM", "bookz"),
        // Paths are written, so the compiler can follow them.
        ("Author->load([\"books\"])", "KS_ARGUMENT", "\"books\""),
        (
            "Author->load(Author->flat([]))",
            "KS_ARGUMENT",
            "Author->flat([])",
        ),
        ("Author->one(\"books\")", "KS_ARGUMENT", "\"books\""),
        (shadowed, "KS_ARGUMENT", "books"),
    ] {
        let body = format!("{MODELS}echo {call}").replace("echo let", "let");
        p.refused(&body, code, at);
    }
}

// The caller imports neither the file nor the package that a later word leads
// to.
#[cfg(feature = "host")]
#[test]
fn a_path_leads_through_files_the_caller_does_not_import() {
    let p = project();
    Package::new("acme/orm", "0.1.0")
        .file("src/index.kscript", LIB)
        .write_to(&p.0.join("vendor/orm"));
    let manifest = json!({"schemaVersion": 1, "main": "main.kscript",
        "dependencies": {"acme/orm": {"path": "vendor/orm"}}});
    p.put("kscript.json", &manifest.to_string());
    p.put(
        "tags.kscript",
        "import 'acme/orm' as db\nexport db Tag { id: db.Id }\n",
    );
    p.put(
        "books.kscript",
        "import 'acme/orm' as data\nimport './tags.kscript' as inner\nexport data Book { id: data.Id, tags: data.ManyToMany<inner.Tag> }\n",
    );
    p.put(
        "main.kscript",
        "import './shop.kscript' as shop\nimport 'acme/orm' as orm\necho shop.Shop()->load([.books.tags])\n",
    );
    p.put(
        "shop.kscript",
        "import 'acme/orm' as orm\nimport './books.kscript' as shelf\nexport orm Shop { id: orm.Id, books: orm.ManyToMany<shelf.Book> }\n",
    );
    let (status, data) = p.invoke(&["lock", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let (status, data) = p.invoke(&["run", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let text = data["result"]["output"].as_str().unwrap();
    assert_eq!(
        text,
        "books: ManyToMany shop book - Book(tags) - > tags: ManyToMany book tag - Tag() -"
    );
    let output = p.built();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{text}\n").as_bytes());
}

// A relation that its own file got wrong is reported there, not at the path.
#[cfg(feature = "host")]
#[test]
fn a_wrong_relation_is_reported_in_its_own_file() {
    let p = project();
    p.put(
        "books.kscript",
        "import './orm.kscript' as orm\nexport orm Book { id: orm.Id, notes: orm.HasMany<Note> }\nexport orm Note { id: orm.Id, book: Book.Id, second: Book.Id }\n",
    );
    p.main("import './books.kscript' as books\norm Shop { id: orm.Id, book: books.Book.Id }\necho books.Book()->load([.notes])");
    let (status, data) = p.invoke(&["check", "main.kscript"]);
    assert_eq!(status, Some(1), "{data}");
    let found = &data["diagnostics"][0];
    assert_eq!(found["code"], "KS_RELATION", "{found}");
    let file = found["file"].as_str().unwrap();
    assert!(file.ends_with("books.kscript"), "{found}");
}

#[test]
fn a_library_learns_which_fields_have_a_default() {
    let p = project();
    p.put(
        "parts.kscript",
        "export const START: int = 4
export enum Kind { cat, dog }
export struct Base { a: int = 1, kind: Kind = Kind.dog, start: int = START, note: string? = null, bare: string, cover: hidden string = \"cc\" }
export struct Left { both: int = 1 }
export struct Right { both: int = 1 }
",
    );
    p.parity(
        "import './parts.kscript' as parts
struct Seen { likes: int = 3 }
orm Own { id: orm.Id, title: string? = null, age: int?, b: int = 2 }
orm Taken with [parts.Base] { id: orm.Id }
orm Here with [Seen] { id: orm.Id }
orm Both with [parts.Left, parts.Right] { id: orm.Id }
echo Own.columns
echo Taken.columns
echo Here.columns
echo Both.columns
echo Own->add(id: 1, age: 2)
echo Here->add({id: 1})
echo Taken->add(id: 1, bare: \"b\")",
        &[
            "id=null/false title=null/true age=null/false b=2/true ",
            "a=1/true kind=dog/true start=4/true note=null/true bare=null/false cover=cc/true id=null/false ",
            "likes=3/true id=null/false ",
            "both=null/false id=null/false ",
            "id age title b",
            "id likes",
            "id bare a kind start note cover",
        ],
    );
    // Two structs that give a field leave it to the caller.
    let both = "import './parts.kscript' as parts\norm Both with [parts.Left, parts.Right] { id: orm.Id }\necho Both->add({id: 1})";
    p.refused(both, "KS_FIELD", "{id: 1}");
}

// A library that takes no `Self` parameter still hears of another file's
// fields, and never the default of a private one.
#[test]
fn another_files_private_default_is_not_told() {
    let p = Project::new();
    let columns = LIB
        .lines()
        .take_while(|line| !line.starts_with("fn inner"))
        .collect::<Vec<_>>()
        .join("\n");
    p.put("orm.kscript", &columns);
    p.put(
        "parts.kscript",
        "export struct Base { code: private string = \"zz\" }\n",
    );
    p.parity(
        "import './parts.kscript' as parts
orm Taken with [parts.Base] { id: orm.Id }
echo Taken.columns",
        &["code=null/false id=null/false "],
    );
}

const PEOPLE: &str = "orm Person(exposed) { id: orm.Id, name: string, code: hidden string }
let row = {id: 1, name: \"a\", code: \"s\", extra: 2}
";

#[test]
fn a_generic_record_holds_the_callers_records() {
    let p = project();
    p.grant();
    p.parity(
        &format!(
            "{PEOPLE}let people = Person->give(row)
let page = people->page()
let typed: orm.Paged<Person> = page
echo typed.items[0].name
echo typed.items[0].code
echo page.first?.name
echo page.more?.items?.length
echo page.items[0]->has(\"extra\")
echo Person->some() == null
echo people->some()?.pages
let pair = people->pair()
echo \"{{pair.a.name}} {{pair.b + 1}}\"
let beside: orm.Pair<Person, string> = people->beside(\"text\")
echo beside.b.length
fn names(page: orm.Paged<Person>): string => page.items->map(fn(p) => p.name)->join(\",\")
echo names(people->page())"
        ),
        &[
            "a", "<hidden>", "a", "1", "false", "true", "1", "a 3", "4", "a",
        ],
    );
}

#[test]
fn a_row_that_breaks_its_model_is_caught_like_a_record() {
    let p = project();
    p.parity(
        &format!(
            "{PEOPLE}fn seen(err: map): string => err.errors->map(fn(e) => \"{{e.path}} {{e.code}}\")->join(\",\")
let bad = Person->give({{id: 0, name: \"a\"}})
let page = bad->page() catch Type => seen(err)
echo page
echo bad->some()?.pages catch Type => \"broken\"
echo bad->first() catch Type => seen(err)
echo bad->first() catch => seen(err)"
        ),
        &[
            "first.code KS_FIELD,first.id KS_REFINEMENT,items[0].code KS_FIELD,items[0].id KS_REFINEMENT,more.items[0].code KS_FIELD,more.items[0].id KS_REFINEMENT",
            "broken",
            "code KS_FIELD,id KS_REFINEMENT",
            "code KS_FIELD,id KS_REFINEMENT",
        ],
    );
    let fatal = format!("{PEOPLE}let bad = Person->give({{id: 0, name: \"a\"}})\n");
    for call in ["bad->page()", "bad->first()"] {
        p.stops(&format!("{fatal}let got = {call}"), "KS_FIELD", call);
    }
}

#[test]
fn self_is_an_argument_only_of_a_generic_result() {
    let p = project();
    p.main("orm Person { id: orm.Id }\necho 1");
    for (member, at) in [
        ("fn bad(self: Model, page: Paged<Self>): int => 1", "page"),
        ("fn bad(self: Model): Paged<Self.Partial> => 1", ""),
        ("fn bad(self: Model): Paged<Self.Field> => 1", ""),
        ("fn bad(self: Model): Paged<Self?> => 1", "Self?"),
        ("fn bad(self: Model): Paged<list<Self>> => 1", ""),
        ("fn bad(self: Model): list<Paged<Self>> => 1", ""),
        ("fn bad(self: Model): Paged<Self, Self> => 1", ""),
        ("fn bad(self: Model): Model<Self> => 1", ""),
        ("fn bad(model: Model): Paged<Self> => 1", ""),
        ("fn bad(self: Model): list<Self.Path> => []", ""),
        ("fn bad(self: Model): Self.Path => []", ""),
    ] {
        let member = format!("export {member}");
        let source = format!("{LIB}{member}\n");
        p.put("orm.kscript", &source);
        let (status, data) = p.invoke(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{member}\n{data}");
        let found = &data["diagnostics"][0];
        assert_eq!(found["code"], "KS_TYPE", "{member}\n{found}");
        assert!(found["file"].as_str().unwrap().ends_with("orm.kscript"));
        let at = if at.is_empty() { &member } else { at };
        assert_eq!(
            found["start"],
            source.rfind(at).unwrap(),
            "{member}\n{found}"
        );
    }
    p.put("orm.kscript", LIB);
    let untracked =
        "orm Person { id: orm.Id }\nfn pages(m: orm.Model): int => m->page().pages\necho 1";
    p.refused(untracked, "KS_TYPE", "m->page()");
}

// Only a host build lets a library call its own `Self` verb.
#[cfg(feature = "host")]
#[test]
fn inside_the_library_a_page_holds_plain_maps() {
    let p = project();
    let own = "export fn counted(self: Model): int => page(self).items.length
export fn again(self: Model): Paged<Self> => page(self)
export fn other(self: Model): int => beside(self, \"text\").b.length
";
    p.put("orm.kscript", &format!("{LIB}{own}"));
    p.grant();
    p.parity(
        &format!(
            "{PEOPLE}let people = Person->give(row)
echo people->counted()
echo people->again().items[0].code
echo people->other()"
        ),
        &["1", "<hidden>", "4"],
    );
}

/// Relations need the `host` feature.
#[cfg(feature = "host")]
#[test]
fn rows_in_a_generic_record_may_lack_their_relations() {
    let p = project();
    p.parity(
        "orm Author { id: orm.Id, books: orm.HasMany<Book> }
orm Book { id: orm.Id, author: Author.Id }
let page = Author->give({id: 1})->page()
echo page->toJson()
echo page.items[0]->get(\"books\") == null
echo Author->give({id: 1, books: {items: [{id: 2, author: 1}], loaded: true}})->page().items[0].books.items.length",
        &[
            "{\"items\":[{\"id\":1}],\"first\":{\"id\":1},\"more\":{\"items\":[{\"id\":1}],\"first\":null,\"pages\":1,\"more\":null},\"pages\":1}",
            "true",
            "1",
        ],
    );
    // Data from outside still needs them.
    let outside = "orm Author { id: orm.Id, books: orm.HasMany<Book> }
orm Book { id: orm.Id, author: Author.Id }
fn raw(v: any): any => v
let data = raw({items: [{id: 1}], first: null})
let page: orm.Paged<Author> = data";
    p.stops(outside, "KS_FIELD", "data");
}

// A page is as open as the model it holds.
#[cfg(feature = "host")]
#[test]
fn a_handler_returns_a_page_only_of_an_exposed_model() {
    let p = project();
    p.put(
        "routes.kscript",
        "export interface State { path: string }
export fn block(): State => {path: ''}
export fn get(self: State, path: string): State => self
export fn matches(self: State): bool => true
export fn handle(self: State, value: any): string => value->toJson()
export fn finish(self: State): string => ''
",
    );
    let app = |header: &str, result: &str| {
        format!(
            "import './routes.kscript' as routes
orm Person{header} {{ id: orm.Id }}
fn show(){result} => Person->give({{id: 1}})->page()
echo routes {{ get('/a', show) }}"
        )
    };
    let typed = ": orm.Paged<Person>";
    p.parity(
        &app("(exposed)", typed),
        &["{\"items\":[{\"id\":1}],\"first\":{\"id\":1},\"more\":{\"items\":[{\"id\":1}],\"first\":null,\"pages\":1,\"more\":null},\"pages\":1}"],
    );
    p.refused(&app("", typed), "KS_EXPOSE", "show");
    p.refused(&app("", ""), "KS_EXPOSE", "show");
}

/// `kscript complete` at `▏` in a file that knows the models.
#[cfg(all(feature = "host", feature = "lsp"))]
#[test]
fn the_editor_completes_fields_and_relations_of_the_model() {
    let p = project();
    let offered = |marked: &str| {
        let at = marked.find('▏').unwrap();
        let whole = p.main(&format!("{MODELS}{}", marked.replace('▏', "")));
        let at = whole.trim_end().len() - (marked.len() - '▏'.len_utf8() - at);
        let (status, data) = p.invoke(&["complete", "main.kscript", &at.to_string()]);
        assert_eq!(status, Some(0), "{marked}\n{data}");
        data["result"]["items"].clone()
    };
    for (marked, expected) in [
        // Relations are not part of a record.
        ("echo Author->add({▏})", json!(["id: ", "name: ", "boss: "])),
        ("echo Author->add({", json!(["id: ", "name: ", "boss: "])),
        ("echo Author->add({na▏})", json!(["name: "])),
        (
            "echo Author->add({name: \"x\", ▏})",
            json!(["id: ", "boss: "]),
        ),
        ("echo Author->add(values: {id: 1, n▏})", json!(["name: "])),
        ("echo Author->give({▏})", json!([])),
        ("echo Author->load([.▏])", json!(["books", "team"])),
        ("echo Author->load([.books.▏])", json!(["notes", "tags"])),
        (
            "echo Author->give({id: 1})->load([.team, .team.b▏])",
            json!(["books"]),
        ),
        ("echo Author()->one(.books.no▏)", json!(["notes"])),
        ("echo Author->load([.name.▏])", json!([])),
        (
            "echo Author->sort(.▏)",
            json!(["id", "name", "books", "boss", "team"]),
        ),
    ] {
        let marked = match marked.contains('▏') {
            true => marked.to_owned(),
            false => format!("{marked}▏"),
        };
        assert_eq!(offered(&marked), expected, "{marked}");
    }
}

/// A page of records is not believed about a hidden field either, and nothing
/// catches that.
#[test]
fn a_page_from_a_library_without_the_right_takes_no_hidden_field() {
    let p = project();
    p.main(&format!(
        "{PEOPLE}let people = Person->give(row)\nlet page = people->page() catch Type => null\necho 1"
    ));
    let (status, said) = p.invoke(&["run", "main.kscript"]);
    let code = &said["diagnostics"][0]["code"];
    assert_eq!((status, code), (Some(3), &"KS_HIDDEN".into()), "{said}");
}
