//! A map keeps the order its keys were written in, on every backend. `==` does
//! not look at it, and `sortKeys` gives the sorted one.
use crate::support::program::{Program, documented};

#[test]
fn the_documented_example_keeps_the_written_order() {
    documented("collections.md", "## Maps");
}

#[test]
fn literals_writes_copies_and_json_keep_the_written_order() {
    Program::new(
        r#"
fn must(ok: bool) { if not ok => throw "not so" }
var held = {b: 1, a: 2}
let old = held
held->set("c", 3)
held->set("b", 4)
must(held->keys() == ["b", "a", "c"] and old->keys() == ["b", "a"])
must(held->values() == [4, 2, 3])
must(held->entries()->map(fn(e) => e.key) == ["b", "a", "c"])
var seen: list<string> = []
for key, value in held { seen->push("{key}{value}") }
must(seen == ["b4", "a2", "c3"])
held->remove("b")
must(held->keys() == ["a", "c"])
held->set("b", 5)
must(held->keys() == ["a", "c", "b"])
must({z: 1, a: 2}->merge({m: 3, z: 4})->keys() == ["z", "a", "m"])
let text = '{"z":1,"a":{"y":2,"b":3}}'
must(text->parseJson()->toJson() == text)
echo "done"
"#,
    )
    .prints("done");
}

#[test]
fn equality_ignores_the_order_and_sort_keys_gives_the_sorted_map() {
    Program::new(
        r#"
fn must(ok: bool) { if not ok => throw "not so" }
let one = {b: {d: 1, c: 2}, a: 3}
let two = {a: 3, b: {c: 2, d: 1}}
must(one == two and not (one != two))
must(one != {a: 3, b: {c: 2, d: 2}} and one != {a: 3})
must(two in [one] and [one]->contains(two) and [one]->indexOf(two) == 0)
must([one, two]->unique().length == 1)
let sorted = one->sortKeys()
must(sorted->keys() == ["a", "b"] and sorted == one)
must(one->keys() == ["b", "a"])
// Only the map itself is sorted, not the maps in it.
must(sorted.b->keys() == ["d", "c"])
must({}->sortKeys() == {})
echo "done"
"#,
    )
    .prints("done");
}

#[test]
fn a_struct_keeps_the_order_of_the_value_it_was_made_from() {
    Program::new(
        r#"
fn must(ok: bool) { if not ok => throw "not so" }
struct Book { title: string, pages: int, note?: string }
let book: Book = '{"title":"Dune","pages":412,"extra":1}'->parseJson()
must(book->toJson() == '{"title":"Dune","pages":412}')
must(book->keys() == ["title", "pages"])
must(book->sortKeys()->keys() == ["pages", "title"])
// The order of the value, not of the declaration or of the alphabet.
let other: Book = '{"pages":1,"note":"n","title":"Emma"}'->parseJson()
must(other->toJson() == '{"pages":1,"note":"n","title":"Emma"}')
let made = Book(pages: 2, title: "Ulysses", note: null)
// A constructor fills the fields as the type declares them.
must(made->keys() == ["title", "pages", "note"])
echo "done"
"#,
    )
    .prints("done");
}

#[test]
fn forms_and_json_mappings_keep_the_order_sent() {
    Program::new(
        r#"
struct Note { title: string, count: int, pinned: bool }
json NoteApi for Note { title: "name" }
let note: Note = Note.fromForm({title: "Tea", count: "2"})
echo note->toJson()
let read: Note = '{"pinned":true,"name":"Tea","count":2}'->parseJson(NoteApi)
echo read->toJson()
echo read->toJson(NoteApi)
"#,
    )
    .prints(concat!(
        // What the form did not send comes last.
        r#"{"title":"Tea","count":2,"pinned":false}"#,
        "\n",
        r#"{"pinned":true,"title":"Tea","count":2}"#,
        "\n",
        r#"{"pinned":true,"name":"Tea","count":2}"#,
    ));
}

/// A library creates a table from `columns`, so their order is the order of the
/// fields in the model, and no other.
#[test]
fn a_model_lists_its_columns_in_the_order_declared() {
    Program::new(
        r#"
import './orm.kscript' as model
model Zed { zeta: int, mid: string, alpha: int }
echo Zed.columns->keys()
"#,
    )
    .file(
        "orm.kscript",
        r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { columns: map }
export fn block(name: string): Model => {columns: {}}
export fn field(self: Model, name: string, type: FieldType): Model => {columns: self.columns->set(name, type)}
"#,
    )
    .prints("[zeta, mid, alpha]");
}

/// The lock file, the catalogue and the protocol replies are written through
/// `serde_json`, which lists keys sorted unless a feature says otherwise.
#[test]
fn json_that_is_hashed_and_locked_still_sorts_its_keys() {
    let written = serde_json::json!({"b": 1, "a": {"d": 2, "c": 3}}).to_string();
    assert_eq!(written, r#"{"a":{"c":3,"d":2},"b":1}"#);
}

#[test]
fn deleting_and_reinserting_across_compactions_keeps_values_and_order() {
    Program::new(
        r#"
fn must(ok: bool) { if not ok => throw "incorrect map after removal" }
var m = {}
for i in 0..256 { m["k{i}"] = i }
let original = m
for i in 0..256 {
    if i % 2 == 0 { m->remove("k{i}") }
}
let odds = m
for i in 0..256 {
    if i % 2 == 0 { m["k{i}"] = i + 1000 }
}
m->remove("absent")
var expected: list<string> = []
for i in 0..256 {
    if i % 2 == 1 { expected->push("k{i}") }
}
must(odds->keys() == expected)
for i in 0..256 {
    if i % 2 == 0 { expected->push("k{i}") }
}
must(m->keys() == expected)
for i in 0..256 {
    must(original["k{i}"] == i)
    if i % 2 == 0 { must(m["k{i}"] == i + 1000) }
    else { must(m["k{i}"] == i) }
}
for key in expected { m->remove(key) }
must(m == {})
m["first"] = 1
must(m->keys() == ["first"])
echo "done"
"#,
    )
    .prints("done");
}
