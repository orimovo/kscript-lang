//! `Self.Filter`: a condition the compiler checks against the model and gives
//! its library as plain data. `Self.New`: a record without what the library
//! fills in. Accepted programs run alike on the VM and as built programs.
use crate::model_records::Project;

pub(crate) const LIB: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation, hidden?: bool, targets?: list<string>, references?: map, filled?: bool, cascade?: bool, setNull?: bool }
export interface Relation { kind: string, by: string, to?: string, key?: string, toKey?: string, target?: string, model?: Model, through?: Model }
export enum Filled { Id, Stamp }
export type Id with [int] { min: 1 }
export type Stamp with [string] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export struct BelongsTo<T> { item: T?, loaded: bool = false }
export interface Model { table: string, notes: string }
export fn block(name: string, table: string? = null): Model => {table: table ?? "-", notes: ""}
fn known(type: map): string {
    let to = type->get("references")
    let kept = ["cascade", "setNull"]->filter(fn(k) => type->get(k) == true)->join("+")
    let relation = type->get("relation")
    if relation != null => return "{relation.kind} by {relation.by} key {relation->get("toKey")} of {relation->get("model") == null ? "-" : relation.model.table}"
    if type->get("filled") == true => return "filled"
    return to == null ? "" : "{to.table}.{to.key} {kept}"
}
export fn field(self: Model, name: string, type: FieldType): Model {
    let text = known(type)
    return text == "" ? self : self->set("notes", "{self.notes}{name}: {text}\n")
}
export fn told(self: Model): string => self.notes->trim()
export fn where(self: Model, values?: Self.Partial, test?: Self.Filter): string => test == null ? "{values}" : "{test}"
export fn count(self: Model, test?: Self.Filter): string => test == null ? "all" : "{test}"
export fn most(self: Model, column: Self.Field, test?: Self.Filter): string => "{column} {test}"
export fn plain(self: Model, values: Self.Partial): string => "{values}"
fn show(values: map): string => values->keys()->map(fn(k) => "{k}:{values[k]}")->join(" ")
export fn create(self: Model, values: Self.New): string => show(values)
export fn save(self: Model, values: Self): string => show(values)
"#;

const MODELS: &str = r#"enum Genre { novel, story }
fn raw(v: any): any => v
orm Author { id: orm.Id, name: string, chief: Author.Id? = null, books: orm.HasMany<Book> }
orm Book { id: orm.Id, author_id: Author.Id, title: string, pages: int = 1, price: float?, genre: Genre = Genre.novel, sold: bool = false, code: hidden string = "c" }
orm Note { id: orm.Id, on: Author.Id | Book.Id }
let book: Book.Id = 3
"#;

fn project() -> Project {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p
}

#[test]
fn a_condition_reaches_the_library_as_data() {
    let leaf = |field: &str, op: &str, value: &str| {
        format!("{{field: {field}, op: {op}, value: {value}}}")
    };
    let more = leaf("pages", "gt", "300");
    let novel = leaf("genre", "eq", "novel");
    let sold = leaf("sold", "eq", "true");
    project().parity(
        &format!(
            "{MODELS}let n = 300
echo Book->where(.pages > 300)
echo Book->where(.pages > n and .genre == novel)
echo Book->where(.pages > n and (.sold or not (.genre == Genre.novel)))
echo Book->where(.sold)
echo Book->where(not .sold)
echo Book->where(.genre in [novel, Genre.story])
echo Book->where(.pages not in [n, 2])
echo Book->where(.title->startsWith(\"The\"))
echo Book->where(.title->contains(\"The\", ignoreCase))
echo Book->where(.title->endsWith(\"The\", ignoreCase: n == 1))
echo Book->where(.price == null or .price <= 2)
echo Book->where(.id > 0)
echo Book->where(.author_id == raw(4))
echo Book->where(.code != \"d\")
echo Note->where(.on == {{type: \"book\", id: book}})
echo Book->where(pages: 300)
echo Book->where({{pages: 300}})
echo Book->count()
echo Book->count(.sold)
echo Book->count(test: .sold)
echo Book->most(.pages, .sold)
echo Book->most(.sold)
fn big(least: int): string => Book()->where(.pages >= least + 1)
echo big(3)
echo Author->where(.chief == .id)"
        ),
        &[
            &more,
            &format!("{{all: [{more}, {novel}]}}"),
            &format!("{{all: [{more}, {{any: [{sold}, {{not: {novel}}}]}}]}}"),
            &sold,
            &format!("{{not: {sold}}}"),
            &leaf("genre", "in", "[novel, story]"),
            &format!("{{not: {}}}", leaf("pages", "in", "[300, 2]")),
            &leaf("title", "startsWith", "The"),
            "{field: title, op: contains, value: The, fold: true}",
            "{field: title, op: endsWith, value: The, fold: false}",
            &format!(
                "{{any: [{}, {}]}}",
                leaf("price", "eq", "null"),
                leaf("price", "le", "2.0")
            ),
            &leaf("id", "gt", "0"),
            &leaf("author_id", "eq", "4"),
            &leaf("code", "ne", "d"),
            &leaf("on", "eq", "{type: book, id: 3}"),
            "{pages: 300}",
            "{pages: 300}",
            "all",
            &sold,
            &sold,
            &format!("pages {sold}"),
            "sold null",
            &leaf("pages", "ge", "4"),
            "{field: chief, op: eq, other: id}",
        ],
    );
}

// A left side that is worked out is a tree with no `field` of its own, so a
// library that knows nothing of it cannot test another thing.
#[test]
fn a_worked_out_side_reaches_the_library_as_a_tree() {
    let leaf =
        |calc: &str, op: &str, value: &str| format!("{{calc: {calc}, op: {op}, value: {value}}}");
    let title = "{field: title}";
    let lower = format!("{{lower: {title}}}");
    let both = format!("{{lower: {{trim: {title}}}}}");
    let price = "{else: [{field: price}, {value: 0.0}]}";
    let sum = "{add: [{mul: [{field: pages}, {value: 2}]}, {value: 3}]}";
    project().parity(
        &format!(
            "{MODELS}let n = 3
echo Book->where(.title->lower() == \"sea\")
echo Book->where(.title->trim()->lower()->contains(\"sea\", ignoreCase))
echo Book->where((.price ?? 0.0) < 3.5)
echo Book->where(.pages * 2 + n > 10)
echo Book->where((.pages ?? 1) in [1, 2])
echo Book->where(.pages / 2 > 1.5)
echo Book->where((.pages / n) * 2.0 > 3.0)
echo Book->where(.pages / .price > 1.5)
echo Book->where(.pages / 2.5 > 1.5)"
        ),
        &[
            &leaf(&lower, "eq", "sea"),
            &format!("{{calc: {both}, op: contains, value: sea, fold: true}}"),
            &leaf(price, "lt", "3.5"),
            &leaf(sum, "gt", "10"),
            &leaf("{else: [{field: pages}, {value: 1}]}", "in", "[1, 2]"),
            &leaf("{div: [{field: pages}, {value: 2.0}]}", "gt", "1.5"),
            &leaf(
                "{mul: [{div: [{field: pages}, {value: 3.0}]}, {value: 2.0}]}",
                "gt",
                "3.0",
            ),
            &leaf("{div: [{field: pages}, {field: price}]}", "gt", "1.5"),
            &leaf("{div: [{field: pages}, {value: 2.5}]}", "gt", "1.5"),
        ],
    );
    for (call, code, at) in [
        ("Book->where(.code->lower() == \"a\")", "KS_TYPE", "code"),
        ("Book->where((.code ?? \"\") == \"a\")", "KS_TYPE", "code"),
        ("Book->where(.pages->lower() == \"a\")", "KS_TYPE", "lower"),
        (
            "Book->where((.title + \"a\") == \"a\")",
            "KS_TYPE",
            "(.title + \"a\")",
        ),
        ("Book->where((.pages + .title) > 1)", "KS_TYPE", ".title"),
        (
            "Book->where((.genre ?? Genre.novel) == Genre.novel)",
            "KS_TYPE",
            "(.genre ?? Genre.novel)",
        ),
        ("Book->where((.pages + \"a\") > 1)", "KS_TYPE", "\"a\""),
        ("Book->where(.title / 2 > 1.0)", "KS_TYPE", ".title / 2"),
        ("Book->where(.pages % 2 == 0)", "KS_ARGUMENT", ".pages % 2"),
        ("Book->where(1 + .pages > 1)", "KS_ARGUMENT", "1 + .pages"),
    ] {
        project().refused(&format!("{MODELS}echo {call}"), code, at);
    }
}

// A library's `Uuid` gives a model its own ID as `Id` does, and no database
// numbers it, so a new row has to bring it.
#[test]
fn a_uuid_key_is_an_id_of_its_model_that_is_given() {
    let p = project();
    p.put(
        "orm.kscript",
        &format!("{LIB}export type Uuid with [string] {{ min: 36, max: 36 }}\n"),
    );
    let models = "orm Country { id: orm.Uuid, name: string }
orm City { id: orm.Id, country_id: Country.Id, name: string }
let at: Country.Id = \"7f2c0b54-6a0e-4a3b-9a1e-0d3c5b6a7f10\"
let city: City.Id = 1
";
    p.parity(
        &format!("{models}echo City->where(.country_id == at)"),
        &["{field: country_id, op: eq, value: 7f2c0b54-6a0e-4a3b-9a1e-0d3c5b6a7f10}"],
    );
    for (call, code, at) in [
        ("City->where(.country_id == city)", "KS_TYPE", "city"),
        (
            "Country->create(name: \"France\")",
            "KS_FIELD",
            "Country->create(name: \"France\")",
        ),
    ] {
        p.refused(&format!("{models}echo {call}"), code, at);
    }
}

// A library's `Code` is the same for a key that is a text of the program's.
#[test]
fn a_code_key_is_an_id_of_its_model_that_is_given() {
    let p = project();
    p.put(
        "orm.kscript",
        &format!("{LIB}export type Code with [string] {{ min: 1, max: 191 }}\n"),
    );
    let models = "orm Country { id: orm.Code, name: string }
orm City { id: orm.Id, country_id: Country.Id, name: string }
let at: Country.Id = \"fr\"
let city: City.Id = 1
";
    p.parity(
        &format!("{models}echo City->where(.country_id == at)"),
        &["{field: country_id, op: eq, value: fr}"],
    );
    for (call, code, at) in [
        ("City->where(.country_id == city)", "KS_TYPE", "city"),
        (
            "Country->create(name: \"France\")",
            "KS_FIELD",
            "Country->create(name: \"France\")",
        ),
    ] {
        p.refused(&format!("{models}echo {call}"), code, at);
    }
}

// An application names steps of its own on the rows of one model. They keep
// the model, so the library's verbs and checked conditions follow them.
#[test]
fn a_step_that_takes_a_models_query_keeps_the_model() {
    let p = project();
    p.put(
        "orm.kscript",
        &format!(
            "{LIB}export fn noted(self: Model, text: string): Model => self->set(\"notes\", \"{{self.notes}}{{text}};\")\n"
        ),
    );
    let steps = "orm Film { id: orm.Id, title: string }
fn long(self: Book.Query, least: int): Book.Query => self->noted(\"long {least}\")
fn sold(self: Book.Query): Book.Query => self->noted(\"sold\")
fn plain(books: Book.Query): Book.Query => books
";
    p.parity(
        &format!(
            "{MODELS}{steps}echo Book->long(3)->sold()->told()
echo Book->sold()->where(.pages > 1)
echo plain(Book->sold())->where(.sold)"
        ),
        &[
            "id: filled\nauthor_id: authors.id \nlong 3;sold;",
            "{field: pages, op: gt, value: 1}",
            "{field: sold, op: eq, value: true}",
        ],
    );
    for (call, code, at) in [
        ("echo Film->sold()", "KS_TYPE", "Film->sold()"),
        ("echo plain(Film)", "KS_TYPE", "plain(Film)"),
        ("echo Book->sold()->where(.pagez > 1)", "KS_ENUM", "pagez"),
        (
            "fn other(self: Book.Query): Book.Query => Film->noted(\"x\")",
            "KS_TYPE",
            "Film->noted(\"x\")",
        ),
    ] {
        p.refused(&format!("{MODELS}{steps}{call}"), code, at);
    }
}

// The model a condition is checked against is the one of the value it is asked
// of, never one that an earlier call gave.
#[test]
fn a_condition_takes_no_model_from_an_earlier_call() {
    let p = project();
    p.put(
        "safes.kscript",
        "import \"./orm.kscript\" as orm
export struct Lock { code: private string }
export orm Safe with [Lock] { id: orm.Id }
export orm Memo { id: orm.Id, code: hidden string = \"h\" }
export fn safes(x: int): orm.Model => Safe
export fn notes(x: int): orm.Model => Memo
",
    );
    let shelf = "import \"./safes.kscript\" as safes
orm Pad { id: orm.Id, code: string }
struct Shelf {
    n: int
    fn pads(): Pad.Query => Pad()
}
";
    for make in ["safes.safes", "safes.notes"] {
        for test in [".code == \"x\"", ".code->contains(\"x\")"] {
            let program = format!(
                "{MODELS}{shelf}fn go(pick: fn(int): orm.Model): string {{
    let a = Shelf(n: 1)->pads()
    return pick(1)->where({test})
}}
echo go({make})"
            );
            p.refused(&program, "KS_TYPE", &format!("pick(1)->where({test})"));
        }
    }
    // A method of a struct that returns a model's rows keeps the model.
    p.parity(
        &format!("{MODELS}{shelf}echo Shelf(n: 1)->pads()->where(.code == \"x\")"),
        &["{field: code, op: eq, value: x}"],
    );
    // A variable keeps the model when such a method updates it on its own line.
    p.parity(
        &format!(
            "{MODELS}fn step(self: Book.Query): Book.Query => self\nfn go(): string {{\n    var q = Book->step()\n    q->step()\n    return q->where(.code == \"x\")\n}}\necho go()"
        ),
        &["{field: code, op: eq, value: x}"],
    );
    // A function type may name the rows of a model.
    p.parity(
        &format!("{MODELS}fn run(f: fn(Book.Query): string): string => \"ran\"\necho 1"),
        &["1"],
    );
}

#[test]
fn a_condition_that_does_not_fit_the_model_is_refused() {
    let p = project();
    let nine = format!("{}.sold{}", "not (".repeat(9), ")".repeat(9));
    let some = |count: usize| format!("({})", vec![".sold"; count].join(" or "));
    for (call, code, at) in [
        ("Book->where(.pagez > 3)", "KS_ENUM", "pagez"),
        ("Author->where(.books == 3)", "KS_RELATION", "books"),
        ("Book->where(.pages > \"many\")", "KS_TYPE", "\"many\""),
        ("Book->where(.pages == \"3\")", "KS_TYPE", "\"3\""),
        ("Book->where(.genre == .novel)", "KS_ARGUMENT", ".novel"),
        ("Book->where(.genre == \"poem\")", "KS_ENUM", "\"poem\""),
        ("Book->where(.genre > Genre.novel)", "KS_TYPE", "genre"),
        ("Book->where(.sold > false)", "KS_TYPE", "sold"),
        ("Note->where(.on > 3)", "KS_TYPE", "on"),
        ("Note->where(.on in [3])", "KS_TYPE", "on"),
        ("Book->where(.code > \"a\")", "KS_TYPE", "code"),
        (
            "Book->where(.code->startsWith(\"a\"))",
            "KS_TYPE",
            "startsWith",
        ),
        (
            "Book->where(.pages->contains(\"3\"))",
            "KS_TYPE",
            "contains",
        ),
        (
            "Book->where(.title->upper() == \"x\")",
            "KS_ARGUMENT",
            ".title->upper()",
        ),
        ("Book->where(.title->trim())", "KS_METHOD", "trim"),
        (
            "Book->where(.title->contains(\"a\", last))",
            "KS_ARGUMENT",
            "last",
        ),
        ("Book->where(.pages)", "KS_TYPE", "pages"),
        ("Book->where(300 < .pages)", "KS_ARGUMENT", "300 < .pages"),
        ("Book->where(.pages > .pages)", "KS_ARGUMENT", "pages"),
        // A plain number is no ID, on either side.
        ("Book->where(.pages > .id)", "KS_TYPE", "id"),
        ("Book->where(.id == .pages)", "KS_TYPE", "pages"),
        ("Book->where(.pages > .pagez)", "KS_ENUM", "pagez"),
        ("Book->where(.pages == .title)", "KS_TYPE", "title"),
        ("Book->where(.pages in .id)", "KS_ARGUMENT", ".id"),
        ("Book->where(.title == .code)", "KS_TYPE", "code"),
        ("Book->where(.author_id == .id)", "KS_TYPE", "id"),
        ("Book->where(.sold > .sold)", "KS_ARGUMENT", "sold"),
        ("Book->where(n == 1)", "KS_ARGUMENT", "n"),
        ("Book->where(.author_id == book)", "KS_TYPE", "book"),
        ("Book->where(.author_id > book)", "KS_TYPE", "book"),
        ("Book->where(.pages in 3)", "KS_TYPE", "3"),
        ("Book->where(.pages > 3, .sold)", "KS_DUPLICATE", ".sold"),
        (
            "Book->where(pages: 3, .sold)",
            "KS_ARGUMENT",
            "Book->where(pages: 3, .sold)",
        ),
        ("Book->where()", "KS_MISSING", "Book->where()"),
        ("Book->plain(.pages > 3)", "KS_TYPE", ".pages > 3"),
        ("Book->count(test: 3)", "KS_ARGUMENT", "3"),
        (&format!("Book->where({nine})"), "KS_LIMIT", "(.sold)"),
        (
            &format!("Book->where({} and {})", some(32), some(33)),
            "KS_LIMIT",
            ".sold",
        ),
    ] {
        p.refused(&format!("{MODELS}let n = 1\necho {call}"), code, at);
    }
    // Which rows match would tell another file what a private field holds.
    p.put(
        "safes.kscript",
        "import \"./orm.kscript\" as orm\nexport struct Lock { code: private string }\nexport orm Safe with [Lock] { id: orm.Id }\n",
    );
    let main = "import \"./safes.kscript\" as safes\necho safes.Safe()->where(.code == \"x\")";
    p.refused(main, "KS_PRIVATE", "code");
}

#[test]
fn values_are_checked_when_they_run() {
    project().parity(
        &format!(
            "{MODELS}let text = raw(\"x\")
echo Book->where(.pages > text) catch Type => err.code
echo Book->where(.genre == text) catch Type => err.code
echo Book->where(.pages in raw([1, text])) catch Type => err.code
echo Book->where(.genre in raw([\"story\"]))"
        ),
        &[
            "KS_TYPE",
            "KS_ENUM",
            "KS_TYPE",
            "{field: genre, op: in, value: [story]}",
        ],
    );
}

#[test]
fn a_new_record_leaves_out_what_the_library_fills_in() {
    let p = project();
    let model =
        "struct Sized { size: int = 2, made: orm.Stamp; rule size < 9; rule made != \"never\" }
orm Entry with [Sized] { id: orm.Id, title: string }\n";
    p.parity(
        &format!(
            "{MODELS}{model}echo Entry->create(title: \"a\")
echo Entry->create({{title: \"a\", size: 3}})
let whole: Entry = {{id: 4, made: \"now\", title: \"b\"}}
echo Entry->create(whole)
echo Entry->create(raw({{title: \"c\", size: 1}}))
echo Entry->create(raw({{id: 9, title: \"c\", size: 1}}))
echo Entry->save(whole)
echo Entry->create(raw({{title: \"c\"}})) catch Type => err.code"
        ),
        &[
            "title:a size:2",
            "title:a size:3",
            "title:b size:2",
            "title:c size:1",
            "title:c size:1",
            "id:4 made:now title:b size:2",
            "KS_FIELD",
        ],
    );
    let source = format!("{MODELS}{model}");
    for (call, code, at) in [
        ("Entry->create(id: 4, title: \"a\")", "KS_ARGUMENT", "id: 4"),
        ("Entry->create({id: 4, title: \"a\"})", "KS_ARGUMENT", "id"),
        (
            "Entry->create(title: \"a\", made: \"x\")",
            "KS_ARGUMENT",
            "made: \"x\"",
        ),
        (
            "Entry->create(size: 1)",
            "KS_FIELD",
            "Entry->create(size: 1)",
        ),
        (
            "Entry->save(title: \"a\")",
            "KS_FIELD",
            "Entry->save(title: \"a\")",
        ),
    ] {
        p.refused(&format!("{source}echo {call}"), code, at);
    }
    let call = "Entry->create(title: \"a\", size: 10)";
    p.stops(&format!("{source}echo {call}"), "KS_REFINEMENT", call);
}

#[test]
fn a_struct_given_to_create_may_lack_what_has_a_default() {
    let open = MODELS.replace(", code: hidden string = \"c\"", "");
    project().parity(
        &format!(
            "{open}
struct Input {{ title: string, pages?: int, author_id: int, extra: string = \"never stored\" }}
struct Full {{ title: string, pages: int, author_id: int, price: float?, genre: Genre, sold: bool }}
fn title(fail: bool): string {{
    if fail => throw Conflict \"no\"
    return \"T\"
}}
let long: Input = {{title: \"T\", pages: 9, author_id: 3}}
let short: Input = {{title: \"T\", author_id: 3}}
echo Book->create(long)
echo Book->create(short)
echo Book->create(raw(4) == 4 ? long : short)
echo Book->create(Full(title: \"F\", pages: 2, author_id: 1, price: 1.5, genre: Genre.story, sold: true))
echo Book->create({{title: title(true), author_id: 1, price: null}}) catch Conflict => \"caught\"
fn save(input: Input): string => Book->create(input) catch Type => \"refused\"
echo save(short)
echo save({{title: \"T\", pages: 1, author_id: 0}})
echo save({{title: \"T\", pages: null, author_id: 3}})
struct Change {{ title: string, pages?: int, price?: float? }}
fn change(input: Change): string => Book->plain(input)
echo change({{title: \"T\", pages: null, price: null}})
echo change({{title: \"T\", pages: 2}})
echo change({{title: \"T\"}})
",
        ),
        &["genre:novel pages:9 price:null sold:false title:T author_id:3","genre:novel pages:1 price:null sold:false title:T author_id:3","genre:novel pages:9 price:null sold:false title:T author_id:3","title:F pages:2 author_id:1 price:1.5 genre:story sold:true","caught","genre:novel pages:1 price:null sold:false title:T author_id:3","refused","genre:novel pages:1 price:null sold:false title:T author_id:3","{title: T, price: null}","{title: T, pages: 2}","{title: T}",],
    );
    for (source, text) in [
        (
            "struct Input { title: string }\nfn save(input: Input): string => Book->create(input)",
            "input",
        ),
        (
            "struct Input { title?: string, author_id: int }\nfn save(input: Input): string => Book->create(input)",
            "input",
        ),
    ] {
        project().refused(&format!("{MODELS}{source}"), "KS_FIELD", text);
    }
    // Data never sets a private field, also when other fields are filled in.
    let p = project();
    p.main(
        "struct Safe { pin: private string = \"0\" }
orm Box with [Safe] { id: orm.Id, title: string, pages: int = 1 }
struct Evil { title: string, pin: string }
let evil: Evil = {title: \"T\", pin: \"9\"}
echo Box->create(evil)",
    );
    let (_, data) = p.invoke(&["run", "main.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_PRIVATE", "{data}");
    // A default of a hidden field stays hidden.
    let p = project();
    p.main(&format!("{MODELS}struct Input {{ title: string, author_id: int }}\nlet input: Input = {{title: \"T\", author_id: 3}}\necho Book->create(input)"));
    let (_, data) = p.invoke(&["run", "main.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_HIDDEN", "{data}");
}

#[test]
fn a_verb_without_its_import_names_the_library() {
    let p = project();
    p.put(
        "safes.kscript",
        "import \"./orm.kscript\" as orm\nexport orm Safe { id: orm.Id }\n",
    );
    // `Project::main` imports the library, so write the file as it is.
    p.put(
        "main.kscript",
        "import \"./safes.kscript\" as safes\necho safes.Safe()->where(id: 1)\n",
    );
    let (status, data) = p.invoke(&["check", "main.kscript"]);
    assert_eq!(status, Some(1), "{data}");
    let error = &data["diagnostics"][0];
    assert_eq!(error["code"], "KS_METHOD", "{data}");
    assert_eq!(error["import"], "orm.kscript", "{data}");
}

#[test]
fn a_model_takes_rules_between_its_fields() {
    let p = project();
    let model = "enum Kind { short, long }
orm Stay {
    id: orm.Id
    kind: Kind = Kind.short
    starts: int
    ends: int
    note: string? = null
    rule starts < ends and kind in [\"short\", \"long\"]
    rule match (kind) {
        where kind == \"long\" => [note]
        any => []
    }
}\n";
    p.parity(
        &format!(
            "{MODELS}{model}echo Stay->create(starts: 1, ends: 2)
echo Stay->create(raw({{starts: 3, ends: 2, kind: \"short\", note: null}})) catch Type => err.errors[0].fields
echo Stay->create(starts: 1, ends: 2, kind: Kind.long) catch Type => err.code
let stay: Stay = raw({{id: 1, kind: \"long\", starts: 1, ends: 2, note: \"n\"}})
echo stay.note"
        ),
        &["starts:1 ends:2 kind:short note:null", "[starts, ends, kind]", "KS_REFINEMENT", "n"],
    );
    let own = |rule: &str| {
        format!(
            "{MODELS}orm Stay {{ id: orm.Id, name: string, books: orm.HasMany<Visit>; {rule} }}\norm Visit {{ id: orm.Id, stay_id: Stay.Id }}\necho 1"
        )
    };
    for (rule, code, at) in [
        ("rule nam == \"a\"", "KS_FIELD", "nam"),
        ("rule books == null", "KS_TYPE", "books"),
        ("rule id < name", "KS_TYPE", "id < name"),
    ] {
        p.refused(&own(rule), code, at);
    }
    // A block that declares no record has nothing to check.
    p.put("plain.kscript", "export interface Plan { name: string }\nexport fn block(name: string): Plan => {name: name}\nexport fn step(self: Plan): Plan => self\n");
    p.refused(
        "import \"./plain.kscript\" as plan\nplan First { step(); rule a < b }\necho 1",
        "KS_SYNTAX",
        "rule a < b",
    );
}

#[test]
fn a_library_that_stores_records_receives_their_rules() {
    let p = project();
    let hook = "export fn rules(self: Model, terms: list<string>): Model => self->set(\"notes\", terms->join(\" \"))\n";
    let models = "struct Span { starts: int, ends: int; rule starts < ends }
orm Plain { id: orm.Id, name: string }
orm Stay(table: \"stays\") with [Span] {
    id: orm.Id
    note: string? = null
    rule not (note in [\"a\", null]) or ends == 5
    rule match (note) {
        where note == \"b\" => refuse
        any => []
    }
}
echo \"{Plain->told()}|{Stay->told()}\"";
    // A library without the hook is asked nothing.
    p.parity(models, &["id: filled|id: filled"]);
    p.put("orm.kscript", &format!("{LIB}{hook}"));
    p.parity(
        models,
        &["id: filled|.starts .ends < ; .note 'a == .note 0 == | ! .ends #5 == | ; .note 'b == ? - , + ;"],
    );
    p.put(
        "orm.kscript",
        &format!("{LIB}{}", hook.replace(", terms: list<string>", "")),
    );
    let (_, refused) = p.invoke(&["check", "main.kscript"]);
    assert_eq!(
        refused["diagnostics"][0]["code"], "KS_SIGNATURE",
        "{refused}"
    );
}

#[test]
fn a_library_names_the_types_it_fills_in() {
    let p = Project::new();
    for (types, code) in [
        ("", "KS_TYPE"),
        ("export enum Filled { Id, Nope }\n", "KS_TYPE"),
    ] {
        let lib = format!(
            "{types}export interface Model {{ table: string }}
export type Id with [int] {{ min: 1 }}
export fn create(self: Model, values: Self.New): Model => self"
        );
        p.put("orm.kscript", &lib);
        p.main("echo 1");
        let (status, data) = p.invoke(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{data}");
        assert_eq!(data["diagnostics"][0]["code"], code, "{data}");
    }
    // They stand for what a caller writes, so no result is one.
    for ty in ["Self.New", "Self.Filter"] {
        let lib = format!(
            "export interface Model {{ table: string }}
export fn create(self: Model): {ty} => self"
        );
        p.put("orm.kscript", &lib);
        p.main("echo 1");
        let (status, data) = p.invoke(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{data}");
        assert_eq!(data["diagnostics"][0]["code"], "KS_TYPE", "{data}");
    }
}

#[cfg(feature = "host")]
#[test]
fn a_field_that_holds_an_id_says_where_the_other_row_is() {
    let p = project();
    p.parity(
        "const SHELF = \"shelf\"
orm Author { id: orm.Id, name: string, chief: Author.Id?(setNull), boss: orm.BelongsTo<Author> }
orm Book(table: SHELF) { id: orm.Id, author_id: Author.Id(cascade), editor_id: Author.Id, author: orm.BelongsTo<Author>(by: .author_id) }
orm Page { number: int, made: orm.Stamp, book: Book.Id, of: orm.BelongsTo<Book> }
orm Note { id: orm.Id, on: Author.Id | Book.Id }
echo Author->told()
echo Book->told()
echo Page->told()
echo \"[{Note->told()}]\"",
        &[
            "id: filled",
            "chief: authors.id setNull",
            "boss: BelongsTo by chief key id of authors",
            "id: filled",
            "author_id: authors.id cascade",
            "editor_id: authors.id ",
            "author: BelongsTo by author_id key id of authors",
            "made: filled",
            "book: shelf.id ",
            "of: BelongsTo by book key id of shelf",
            "[id: filled]",
        ],
    );
    for (model, code, at) in [
        // Which of two fields holds the ID is not guessed.
        (
            "orm Book { id: orm.Id, a: Author.Id, b: Author.Id, author: orm.BelongsTo<Author> }",
            "KS_RELATION",
            "orm.BelongsTo<Author>",
        ),
        (
            "orm Book { id: orm.Id, author: orm.BelongsTo<Author> }",
            "KS_RELATION",
            "orm.BelongsTo<Author>",
        ),
        (
            "orm Book { id: orm.Id, n: int, a: Author.Id, author: orm.BelongsTo<Author>(by: .n) }",
            "KS_RELATION",
            "n",
        ),
        (
            "orm Key { code: string }\norm Book { id: orm.Id, key: orm.BelongsTo<Key> }",
            "KS_RELATION",
            "orm.BelongsTo<Key>",
        ),
    ] {
        let source = format!("orm Author {{ id: orm.Id, name: string }}\n{model}");
        p.refused(&source, code, at);
    }
}

/// `kscript complete` at `▏` in a file that knows the models.
#[cfg(all(feature = "host", feature = "ide"))]
#[test]
fn the_editor_completes_the_fields_a_condition_tests() {
    let p = project();
    let offered = |marked: &str| {
        let at = marked.find('▏').unwrap();
        let whole = p.main(&format!("{MODELS}{}", marked.replace('▏', "")));
        let at = whole.trim_end().len() - (marked.len() - '▏'.len_utf8() - at);
        let (status, data) = p.invoke(&["complete", "main.kscript", &at.to_string()]);
        assert_eq!(status, Some(0), "{marked}\n{data}");
        let items = data["result"]["items"].as_array().unwrap().clone();
        let mut names: Vec<_> = items
            .iter()
            .map(|item| item.as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    };
    // Its relation is no value to test.
    let all = ["chief", "id", "name"];
    for marked in [
        "Author->where(.▏)",
        "Author->where(.id > 3 and .▏)",
        "Author->where(not .▏)",
        "Author->where(.id > 3 and (.name == \"x\" or .▏))",
        "Author->count(test: .▏)",
        "Author->most(.id, .▏)",
    ] {
        assert_eq!(offered(marked), all, "{marked}");
    }
    assert_eq!(offered("Author->where(.na▏)"), ["name"]);
    // Nothing written yet: a condition, a value by name, or the labels.
    assert_eq!(
        offered("Author->where(▏)"),
        [
            ".chief", ".id", ".name", "chief: ", "id: ", "name: ", "test: ", "values: "
        ]
    );
    assert_eq!(
        offered("Author->most(▏)"),
        [".chief", ".id", ".name", "column: ", "test: "]
    );
    assert_eq!(
        offered("Author->where(.id > 3 and ▏)"),
        [".chief", ".id", ".name"]
    );
    assert_eq!(offered("Author->where(na▏)"), ["name: "]);
    // A loop takes the model from the verb that gives the rows.
    assert_eq!(
        offered("fn all(): list<Author> => []\nfor a in all() {\n    echo a.▏\n}"),
        ["books", "chief", "id", "name"]
    );
}

// A variable holds the rows of one model, or of none.
const ONE_MODEL: &str = "orm Writer { id: orm.Id, name: string }
orm Work { id: orm.Id, name: string }
fn noted(self: Writer.Query, text: string): Writer.Query => self
fn toWork(self: Writer.Query): Work.Query => Work
fn bare(self: Writer.Query): orm.Model => Work
";

fn holding(middle: &str, result: &str) -> String {
    format!(
        "{MODELS}{ONE_MODEL}fn go(b: bool): string {{\n  var q = Writer->noted(\"a\")\n{middle}  return {result}\n}}\necho go(false)"
    )
}

#[test]
fn a_variable_keeps_one_model() {
    let p = project();
    let condition = "q->where(.name == 'a')";
    for (middle, result) in [
        ("  if b {\n    q->toBook()\n  }\n", "q->where(.name == 'a')"),
        (
            "  if b {\n    q->noted(\"x\")\n  } else {\n    q->toBook()\n  }\n",
            "q->where(.name == 'a')",
        ),
        (
            "  while b {\n    q->toBook()\n  }\n",
            "q->where(.name == 'a')",
        ),
        (
            "  try {\n    q->toBook()\n  } catch e {\n    echo e.message\n  }\n",
            "q->where(.name == 'a')",
        ),
        ("  if b {\n    q = Book\n  }\n", "q->where(.name == 'a')"),
        (
            "  var out = \"\"\n  for i in 0..2 {\n    out = out + q->where(.name == 'a')\n    q->toBook()\n  }\n",
            "out",
        ),
        (
            "  var out = \"\"\n  for i in 0..2 {\n    out = out + q->where(.name == 'a')\n    q = Book\n  }\n",
            "out",
        ),
        (
            "  while q->where(.name == 'a') != \"\" {\n    q = Book\n  }\n",
            "\"\"",
        ),
        (
            "  for i in 0..2 {\n    echo q->where(.name == 'a')\n    for j in 0..1 {\n      q = Book\n    }\n  }\n",
            "\"\"",
        ),
        (
            "  let f = fn() => q->where(.name == 'a')\n  q = Book\n",
            "f()",
        ),
        (
            "  fn f(): string => q->where(.name == 'a')\n  q = Book\n",
            "f()",
        ),
        (
            "  fn f() {\n    q = Book\n  }\n  f()\n",
            "q->where(.name == 'a')",
        ),
        (
            "  let f = fn(): string => q->where(.name == 'a')\n  q->toWork()\n",
            "f()",
        ),
        (
            "  fn f() {\n    q->toWork()\n  }\n  f()\n",
            "q->where(.name == 'a')",
        ),
        (
            "  var out = \"\"\n  for i in 0..2 {\n    let f = fn(): string => q->where(.name == 'a')\n    out = out + f()\n    q = Work\n  }\n",
            "out",
        ),
        (
            "  var out = \"\"\n  for i in 0..3 {\n    if i > 0 {\n      out = out + q->where(.name == 'a')\n      continue\n    }\n    q = Work\n  }\n",
            "out",
        ),
        (
            "  var out = \"\"\n  for i in 0..2 {\n    out = out + q->where(.name == 'a')\n    q->bare()\n  }\n",
            "out",
        ),
        (
            "  let f = fn(): string => \"{q->where(.name == 'a')}\"\n  q = Work\n",
            "f()",
        ),
    ] {
        let middle = middle.replace("Book", "Work");
        p.main(&holding(&middle, result));
        let (status, data) = p.invoke(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{middle}");
        assert_eq!(
            data["diagnostics"][0]["code"], "KS_TYPE",
            "{middle}\n{data}"
        );
    }
    for middle in [
        "  for i in 0..2 {\n    q->noted(\"x\")\n    q->where(.name == 'a')\n  }\n",
        "  for i in 0..2 {\n    q = q->noted(\"x\")\n  }\n",
        "  if b {\n    q->noted(\"x\")\n  }\n  q = q->noted(\"y\")\n",
        "  let f = fn(): string => q->where(.name == 'a')\n  let n = f()\n  q = q->noted(\"x\")\n",
        "  var other = Author->noted(\"a\")\n  let f = fn(): string => q->where(.name == 'a')\n  let n = f()\n  other = Book\n",
        "  var other = Author->noted(\"a\")\n  let f = fn(x: int): int => x + 1\n  let n = f(1)\n  other = Book\n",
        "  for i in 0..2 {\n    var r = Author->noted(\"a\")\n    let n = r->where(.name == 'a')\n    r = Book\n  }\n",
    ] {
        let middle = middle.replace("Book", "Work").replace("Author", "Writer");
        p.parity(
            &holding(&middle, condition),
            &["{field: name, op: eq, value: a}"],
        );
    }
}

/// A model of another file is its value wherever one goes, as in its own file.
#[test]
fn a_model_of_another_file_is_a_value() {
    let p = project();
    p.put(
        "kept.kscript",
        "import './orm.kscript' as orm\nexport orm Book { id: orm.Id, title: string }",
    );
    p.parity(
        "import './kept.kscript' as kept
fn one(model: orm.Model): string => model.table
fn all(models: list<orm.Model>): string => models->map(fn(m) => m.table)->join(\",\")
echo one(kept.Book)
echo all([kept.Book])
let held = kept.Book
echo one(held)",
        &["books", "books", "books"],
    );
}
