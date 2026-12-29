//! `map<V>`: text keys and values of `V`.
use crate::support::program::{Program, documented, rejects};

#[test]
fn every_method_keeps_the_type_of_the_values() {
    Program::new(
        r#"var ages: map<int> = {bob: 4, "a b": 5}
ages["cat"] = 6
ages.dog = 7
ages->set("eel", 8)
ages = ages->merge({fox: 9})
ages->remove("eel")
echo ages
echo ages["bob"] + ages.bob
echo ages->get("zed", 0) + 1
echo ages->get("zed")
echo ages->values()->sum()
echo ages->sortKeys()->keys()
for key, age in ages { echo "{key}={age + 1}" }
let plain: map = ages
let loose: any = ages
echo plain.length + loose.length"#,
    )
    .prints(
        "{bob: 4, a b: 5, cat: 6, dog: 7, fox: 9}\n8\n1\nnull\n31\n[a b, bob, cat, dog, fox]\nbob=5\na b=6\ncat=7\ndog=8\nfox=10\n10",
    );
}

#[test]
fn values_of_a_declared_type_are_checked_where_they_enter() {
    Program::new(
        r#"struct Book { title: string }
struct Shelf<T> { items: map<T> }
let books: map<Book> = '{"a": {"title": "Dune", "extra": 1}}'->parseJson()
echo books
echo books["a"].title + books.a.title
let deep: map<list<Book>> = {a: [{title: "A"}]}
let many: list<map<Book>> = [{a: {title: "B"}}]
let twice: map<map<int>> = {a: {b: 1}}
echo "{deep} {many[0]["a"].title} {twice}"
let shelf: Shelf<Book> = Shelf(items: books)
echo shelf.items.a.title
fn first<T>(of: map<T>): T? => of->values()[0]
echo first(books)?.title
echo books->toJson()"#,
    )
    .prints(
        "{a: {title: Dune}}\nDuneDune\n{a: [{title: A}]} B {a: {b: 1}}\nDune\nDune\n{\"a\":{\"title\":\"Dune\"}}",
    );
}

#[test]
fn a_failure_names_the_place_of_a_value_and_never_its_key() {
    Program::new(
        r#"struct Book { title: string }
struct Library { books: map<Book> }
fn report<T>(failure: map, other: T): T {
    echo "{failure.code} {failure.path} {failure.expected}"
    return other
}
let none: map<Book> = {}
let numbers: map<int> = {}
let lists: map<list<int>> = {}
let a: map<Book> = '{"q": {"title": "ok"}, "secret": {"title": 3}}'->parseJson() catch Type => report(err, none)
let b: Library = '{"books": {"secret": {}}}'->parseJson() catch Type => report(err, Library(books: {}))
let c: map<int> = '{"secret": "x"}'->parseJson() catch Type => report(err, numbers)
let d: map<list<int>> = '{"k": [1], "l": [1, "x"]}'->parseJson() catch Type => report(err, lists)
let e: map<int> = '[1]'->parseJson() catch Type => report(err, numbers)"#,
    )
    .prints(
        "KS_TYPE [1].title string\nKS_FIELD books[0].title string\nKS_TYPE [0] int\nKS_TYPE [1][1] int\nKS_TYPE  map<int>",
    );
}

#[test]
fn a_map_of_a_contract_holds_different_structs() {
    Program::new(
        r#"interface Store { fn read(): string }
struct Real { n: int
    fn read(): string => "real {this.n}" }
struct Fake { n: int
    fn read(): string => "fake {this.n}" }
var stores: map<Store> = {a: Real(n: 1), b: Fake(n: 2)}
stores["c"] = Real(n: 3)
stores.d = Fake(n: 4)
stores->set("e", Real(n: 5))
stores = stores->merge({f: Fake(n: 6)})
for name, store in stores { echo "{name} {store->read()}" }
echo stores["a"]->read()
echo stores->get("b")?->read()
echo stores->get("z", Fake(n: 7))->read()
let listed: list<map<Store>> = [{a: Real(n: 8)}]
echo listed[0]["a"]->read()"#,
    )
    .prints(
        "a real 1\nb fake 2\nc real 3\nd fake 4\ne real 5\nf fake 6\nreal 1\nfake 2\nfake 7\nreal 8",
    );
}

#[test]
fn a_wrong_value_is_refused_where_it_is_written() {
    let book = "struct Book { title: string }\n";
    for (source, code, offending) in [
        ("let a: map<int> = {b: \"x\"}", "KS_TYPE", "\"x\""),
        ("let a: map<int> = {b: 1, b: 2}", "KS_DUPLICATE", "2"),
        ("let a: map<string, int> = {}", "KS_TYPE", ","),
        ("let a: map<int?> = {}", "KS_SYNTAX", "int"),
        (
            "var a: map<int> = {}\na[\"x\"] = \"no\"",
            "KS_TYPE",
            "\"no\"",
        ),
        ("var a: map<int> = {}\na.x = \"no\"", "KS_TYPE", "\"no\""),
        (
            "var a: map<int> = {}\na->set(\"x\", \"no\")",
            "KS_TYPE",
            "\"no\"",
        ),
        (
            "let a: map<int> = {}\necho a->get(\"x\", \"no\")",
            "KS_TYPE",
            "\"no\"",
        ),
        (
            "let a: map<int> = {}\necho a->merge({x: \"no\"})",
            "KS_TYPE",
            "\"no\"",
        ),
        (
            "let a: map<int> = {}\nlet b: string = a.x",
            "KS_TYPE",
            "a.x",
        ),
        ("let a: map<list<int>> = {k: [\"x\"]}", "KS_TYPE", "\"x\""),
        ("let a: set<map<int>> = []", "KS_TYPE", "[]"),
        (
            "struct S { n: int }\nlet s = S(n: 1)\nlet a: map<int> = s",
            "KS_TYPE",
            "s",
        ),
    ] {
        rejects(source, code, offending);
    }
    for (source, code, offending) in [
        ("let a: map<Book> = {x: {title: 1}}", "KS_TYPE", "1"),
        (
            "let a: map<Book> = {}\necho a[\"x\"].nope",
            "KS_FIELD",
            "nope",
        ),
    ] {
        rejects(&format!("{book}{source}"), code, offending);
    }
    let store = "interface Store { fn read(): string }\nstruct Other { n: int }\n";
    for (source, offending) in [
        ("let a: map<Store> = {a: Other(n: 1)}", "Other(n: 1)"),
        ("let m: map = {}\nlet a: map<Store> = m", "m"),
    ] {
        rejects(&format!("{store}{source}"), "KS_CONTRACT", offending);
    }
}

#[test]
fn untyped_data_cannot_become_a_map_of_structs_that_look_alike() {
    let types = "struct Cat { name: string }\nstruct Dog { name: string }\ntype Pet = Cat | Dog\n";
    let source = format!("{types}let raw: any = {{}}\nlet pets: map<Pet> = raw");
    rejects(&source, "KS_TYPE", "raw");
}

#[test]
fn an_untyped_value_is_checked_when_it_runs() {
    for source in [
        "let raw: any = {a: \"x\"}\nlet ages: map<int> = raw",
        "let raw: map = {a: \"x\"}\nfn f(ages: map<int>) => ages\necho f(raw)",
        "let raw: any = [1]\nlet ages: map<int> = raw",
        "struct B { n: int }\nlet raw: any = {a: {n: \"x\"}}\nlet all: map<B> = raw",
    ] {
        Program::new(source).stops("KS_TYPE");
    }
}

#[test]
fn a_built_in_type_is_a_value_like_any_other() {
    Program::new(
        r#"struct Plan { after: map<duration>, price: map<money> }
let plan = Plan(after: {a: "5m"}, price: {b: GBP1})
echo plan
echo plan.after["a"] + 1s"#,
    )
    .prints("{after: {a: 5m}, price: {b: GBP1.00}}\n5m1s");
}

#[test]
fn a_value_of_a_hidden_type_stays_covered_however_it_enters() {
    Program::new(
        r#"type Token with [string] { min: 1, hidden: true }
struct Keys { of: map<Token> }
var written: map<Token> = {a: "s1"}
written.b = "s2"
written["c"] = "s3"
written->set("d", "s4")
written = written->merge({e: "s5"})
echo written
echo written->get("a")
echo written->get("z", "s6")
echo written->values()
for key, token in written->merge({}) { echo token }
let raw: any = {a: "s7"}
let read: map<Token> = raw
echo read
echo Keys(of: {a: "s8"})
let listed: list<map<Token>> = [{a: "s9"}]
echo listed
struct Held<T> { of: map<T> }
let held: Held<Token> = Held(of: {a: "s10"})
echo held
echo written.a->reveal()"#,
    )
    .prints(
        "{a: <hidden>, b: <hidden>, c: <hidden>, d: <hidden>, e: <hidden>}\n<hidden>\n<hidden>\n[<hidden>, <hidden>, <hidden>, <hidden>, <hidden>]\n<hidden>\n<hidden>\n<hidden>\n<hidden>\n<hidden>\n{a: <hidden>}\n{of: {a: <hidden>}}\n[{a: <hidden>}]\n{of: {a: <hidden>}}\ns1",
    );
}

#[test]
fn the_documented_example_prints_what_it_says() {
    documented("language.md", "### Typed maps");
}
