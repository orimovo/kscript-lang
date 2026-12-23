//! F8: receiver-bound `Self` forms on library exports, bound to the model a
//! named block declared. Valid chains run alike on the VM and standalone.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export interface Query { table: string, filters: map, order: string, limit: int }
export fn block(name: string, table: string): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn where(self: Model, values: Self.Partial): Query => {table: self.table, filters: values, order: "", limit: 0}
export fn sortBy(self: Query, column: Self.Field, descending?: bool): Query {
    let dir = descending == true ? " DESC" : ""
    return {table: self.table, filters: self.filters, order: "{column}{dir}", limit: self.limit}
}
export fn take(self: Query, count: int): Query => {table: self.table, filters: self.filters, order: self.order, limit: count}
export fn page(self: Model, size: int, values: Self.Partial): Query => {table: self.table, filters: values, order: "", limit: size}
export fn describe(self: Query): string => "{self.table} {self.filters} {self.order} {self.limit}"
export fn first(self: Query): Self? => null
export fn rows(self: Query): list<Self> => [{id: 7, owner: "ann", pages: self.limit, note: "x"}]
export fn broken(self: Query): list<Self> => [{id: "7", owner: "ann", pages: 1}]
export fn scoped(self: Model, values: Self.Partial, owner?: string): Query => {table: self.table, filters: values, order: "", limit: 0}
export fn tag(self: Model, label: string): Model => self
export fn search(self: Model, values?: Self.Partial): string => values == null ? "all" : "{values}"
export fn create(self: Model, values: Self, times: int = 1): string {
    return values->keys()->map(fn(k) => values[k]->isHidden() ? "{k}:hidden" : "{k}:{values[k]}")->join(" ")
}
"#;
const MODEL: &str = "import './orm.kscript' as model
model Book(table: \"books\") {
    id: int,
    owner: string,
    pages: int
}
";

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-query-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("orm.kscript"), ORM).unwrap();
        Self(root)
    }
    fn invoke(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), data)
    }
    fn parity(&self, body: &str, expected: &str) {
        fs::write(self.0.join("main.kscript"), format!("{MODEL}{body}")).unwrap();
        let (code, data) = self.invoke(&["run", "main.kscript"]);
        assert_eq!(code, Some(0), "{data}");
        assert_eq!(data["result"]["output"], expected);
        let exe = format!("queries{}", std::env::consts::EXE_SUFFIX);
        let mode = if cfg!(feature = "fast-build") {
            "--fast"
        } else {
            "--native"
        };
        let (code, data) = self.invoke(&["build", "main.kscript", "--out", &exe, mode]);
        assert_eq!(code, Some(0), "{data}");
        let output = Command::new(self.0.join(&exe)).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
    }
    /// Check `body` and expect `code` exactly at `offending` in main.kscript.
    fn reject(&self, body: &str, code: &str, offending: &str) {
        let source = format!("{MODEL}{body}");
        fs::write(self.0.join("main.kscript"), &source).unwrap();
        let (status, mut data) = self.invoke(&["check", "main.kscript"]);
        assert_eq!(status, Some(3), "{data}");
        let d = data["diagnostics"][0].take();
        assert_eq!(d["code"], code, "{d}: {body}");
        assert!(d["file"].as_str().unwrap().ends_with("main.kscript"), "{d}");
        let start = source.rfind(offending).unwrap();
        assert_eq!(d["start"], start, "{d}: {body}");
        assert_eq!(d["end"], start + offending.len(), "{d}: {body}");
    }
    fn reject_library(&self, orm: &str, code: &str) {
        fs::write(self.0.join("orm.kscript"), orm).unwrap();
        fs::write(self.0.join("main.kscript"), format!("{MODEL}echo 1\n")).unwrap();
        let (status, data) = self.invoke(&["check", "main.kscript"]);
        assert_eq!(status, Some(3), "{data}");
        assert_eq!(data["diagnostics"][0]["code"], code, "{data}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn self_forms_bind_fields_field_words_and_records_to_the_model() {
    Project::new("valid").parity(
        "let owner = \"ann\"
let id = 7
let recent = Book->where(owner: owner, pages: 3)->sortBy(.id, descending)->take(10)
echo recent->describe()
echo Book->where(owner: null)->sortBy(pages)->describe()
echo Book->page(5, id: id)->describe()
let found: Book? = Book->where(id: id)->first()
echo found == null",
        "books {owner: ann, pages: 3} id DESC 10\nbooks {owner: null} pages 0\nbooks {id: 7}  5\ntrue",
    );
}

#[test]
fn a_query_updated_on_its_own_line_keeps_its_model() {
    let p = Project::new("bare");
    p.parity(
        "var query = Book->scoped(pages: 1)
query->take(3)
if true { query->sortBy(.id) }
let books: list<Book> = query->rows()
echo books[0].pages
echo query->describe()",
        "3\nbooks {pages: 1} id 3",
    );
    p.reject("Book->tag(\"a\")", "KS_IMMUTABLE", "Book->tag(\"a\")");
}

#[test]
fn a_list_of_self_holds_checked_records() {
    let p = Project::new("rows");
    p.parity(
        "let rows = Book->where(id: 7)->take(3)->rows()
fn pages(books: list<Book>): int => books.length
echo pages(rows)
for book in rows { echo \"{book.owner} {book.pages}\" }
echo rows->toJson()
fn refused(): bool {
    let rows: list<Book> = Book->where(id: 7)->broken() catch Type => return true
    return false
}
echo refused()",
        "1\nann 3\n[{\"id\":7,\"owner\":\"ann\",\"pages\":3}]\ntrue",
    );
    // The rows have the model's type, so a wrong field is found here.
    p.reject(
        "for book in Book->where(id: 7)->rows() { echo book.colour }",
        "KS_FIELD",
        "colour",
    );
}

#[test]
fn self_forms_reject_wrong_fields_values_words_and_receivers() {
    let p = Project::new("invalid");
    p.reject("echo Book->where(pages: \"x\")", "KS_TYPE", "\"x\"");
    p.reject("echo Book->where(colour: 1)", "KS_LABEL", "colour: 1");
    p.reject(
        "echo Book->where(id: 1)->sortBy(.colour)",
        "KS_ENUM",
        "colour",
    );
    // A local binding wins over a bare word; `.pages` never does.
    p.reject(
        "let pages = 1\necho Book->where(id: 1)->sortBy(pages)",
        "KS_TYPE",
        "pages",
    );
    p.reject("echo Book->where()", "KS_MISSING", "Book->where()");
    // Model fields stay together around the verb's own parameters.
    p.reject(
        "echo Book->page(id: 1, size: 2, pages: 3)",
        "KS_ARGUMENT",
        "pages: 3",
    );
    // The record result is the declared record, not any map.
    p.reject(
        "let found = Book->where(id: 1)->first()\necho found?.colour",
        "KS_FIELD",
        "colour",
    );
    // A receiver without a declared model cannot bind Self.
    p.reject(
        "let plain = model.block(name: \"x\", table: \"x\")\necho plain->where(id: 1)",
        "KS_LABEL",
        "id: 1",
    );
}

#[test]
fn model_fields_cannot_be_smuggled_rebound_or_ambiguous() {
    let p = Project::new("review");
    // Only named model fields reach `values`; a built map never does.
    p.reject(
        "let m: any = {id: 1, owner: \"a\", pages: 2}\necho Book->where(values: m)",
        "KS_ARGUMENT",
        "values: m",
    );
    p.reject("echo Book->where({id: 1})", "KS_ARGUMENT", "{id: 1}");
    // Reassignment drops the model instead of keeping a stale one.
    p.reject(
        "var q = Book\nq = model.block(name: \"x\", table: \"x\")\necho q->where(id: 1)",
        "KS_LABEL",
        "id: 1",
    );
    // A block in a function never inherits the top-level model's name.
    p.reject(
        "fn f() {\n    let Book = model(name: \"Users\", table: \"users\") {\n        tag(label: \"x\")\n    }\n    echo Book->where(owner: \"x\")\n}\nf()",
        "KS_LABEL",
        "owner: \"x\"",
    );
    // A field named like a verb parameter is an error, not a dropped filter.
    p.reject(
        "echo Book->scoped(id: 1, owner: \"a\")",
        "KS_ARGUMENT",
        "owner: \"a\"",
    );
    p.reject(
        "echo Book->where(owner: \"a\", owner: \"b\")",
        "KS_DUPLICATE",
        "owner: \"b\"",
    );
}

#[test]
fn self_forms_are_only_for_receiver_exports_without_defaults() {
    let p = Project::new("library");
    p.reject_library(
        &format!("{ORM}export fn loose(values: Self): int => 1\n"),
        "KS_TYPE",
    );
    p.reject_library(
        &format!("{ORM}export interface Self {{ a: int }}\n"),
        "KS_DUPLICATE",
    );
    // A whole record is never optional, and neither form is a choice.
    for verb in [
        "a(self: Model, values?: Self): int => 1",
        "a(self: Model, values: Self?): int => 1",
        "a(self: Model, (values: Self | other: int)): int => 1",
        "a(self: Model, (values: Self.Partial | other: int)): int => 1",
    ] {
        p.reject_library(&format!("{ORM}export fn {verb}\n"), "KS_TYPE");
    }
    p.reject_library(
        &format!("{ORM}export fn part(self: Query): Self.Partial => {{}}\n"),
        "KS_TYPE",
    );
    p.reject_library(
        &format!("{ORM}export fn defaulted(self: Query, column: Self.Field = id): Query => self\n"),
        "KS_DEFAULT",
    );
}

const NOTE: &str = "enum Mode { slow, fast }
model Note(table: \"notes\") {
    id: int,
    text: string?,
    mode: Mode = Mode.fast,
    old: string? = null,
    code: hidden string = \"d\"
}
model Tick(table: \"ticks\") { count: int = 3 }
";

// A plain `Self` is the whole record: a default fills a field left out, and a
// hidden field stays hidden inside the library.
#[test]
fn self_takes_every_field_and_writes_the_defaults() {
    Project::new("every").parity(
        &format!(
            "{NOTE}let fast = 1
echo Note->create(id: 1, text: null)
echo Note->create(times: 2, id: 2, text: \"t\", mode: slow, code: \"s\")
fn tick(): string => Tick->create()
echo tick()
echo Tick->create(count: 4)
echo Tick->search()
echo Tick->search(count: 4)"
        ),
        "code:hidden id:1 mode:fast old:null text:null\ncode:hidden id:2 mode:slow old:null text:t\ncount:3\ncount:4\nall\n{count: 4}",
    );
}

#[test]
fn self_refuses_a_record_with_a_field_missing_or_null() {
    let p = Project::new("missing");
    let refuse = |call: &str, code: &str, at: &str| {
        p.reject(&format!("{NOTE}echo {call}"), code, at);
    };
    // A nullable field is written too, as in a record literal.
    for call in [
        "Note->create(id: 1)",
        "Note->create()",
        "Note->create(times: 2)",
    ] {
        refuse(call, "KS_FIELD", call);
    }
    refuse("Note->create(text: null, id: null)", "KS_TYPE", "null");
    refuse("Note->create(id: 1, text: 2)", "KS_TYPE", "2");
    refuse("Note->create(id: 1, text: null, x: 1)", "KS_LABEL", "x: 1");
    refuse("Note->create({id: 1})", "KS_ARGUMENT", "{id: 1}");
}
