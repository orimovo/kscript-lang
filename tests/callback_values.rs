//! What `check` tells of a callback that gives nothing, and of a value that is
//! no list where one is taken.
use crate::support::program::Program;

fn refused(source: &str, code: &str, message: &str, at: &str) {
    let failed = Program::new(source).invoke("check", &[], 1);
    assert_eq!(failed["code"], code, "{source}: {failed}");
    assert_eq!(failed["message"], message, "{source}");
    let place = |key: &str| failed[key].as_u64().unwrap() as usize;
    assert!(
        source[place("start")..place("end")].starts_with(at),
        "{failed}"
    );
}

fn said(name: &str) -> String {
    format!(
        "This callback gives nothing back; {name} needs a value for each item. To do something for each item, use for"
    )
}

#[test]
fn a_block_that_gives_nothing_is_refused_for_each_built_in_that_uses_it() {
    for (name, call) in [
        ("map", "[\"a\"]->map(fn(w) {})"),
        ("filter", "[\"a\"]->filter(fn(w) {})"),
        ("count", "[\"a\"]->count(fn(w) {})"),
        ("countOf", "[\"a\"]->countOf(fn(w) {})"),
        ("indexOf", "[\"a\"]->indexOf(fn(w) {})"),
        ("split", "[\"a\"]->split(fn(w) {})"),
        ("sortBy", "[\"a\"]->sortBy(fn(w) {})"),
        ("max", "[\"a\"]->max(fn(w) {})"),
        ("min", "[\"a\"]->min(fn(w) {})"),
        ("replace", "\"a\"->replace(/a/, fn(w) {})"),
    ] {
        // It is a matter of the types, so it holds in a branch too.
        let source = format!("if false {{\n    echo {call}\n}}");
        refused(&source, "KS_RETURN", &said(name), "fn(w)");
    }
}

#[test]
fn the_path_that_ends_without_a_value_is_pointed_at() {
    for (body, at) in [
        ("\n    echo w\n", "echo w"),
        // `break` can leave the loop, also from inside an `if`.
        (
            "\n    while true {\n        if w == \"x\" {\n            break\n        }\n    }\n",
            "while true",
        ),
        ("\n    let u = w->upper()\n", "let u"),
        ("\n    echo w\n    return\n", "echo w"),
        ("\n    if w == \"x\" {\n        return 1\n    }\n", "if w"),
        (
            "\n    if w == \"x\" {\n        return\n    }\n    return 1\n",
            "return",
        ),
    ] {
        let source = format!("echo [\"a\"]->map(fn(w) {{{body}}})");
        refused(&source, "KS_RETURN", &said("map"), at);
    }
}

#[test]
fn a_block_that_always_gives_a_value_and_a_function_by_name_are_taken() {
    Program::new(
        r#"fn nothing(w: string) { echo w }
echo ["a"]->map(fn(w) => w)
echo ["a"]->map(fn(w) { return w })
echo ["a"]->map(fn(w) { if w == "x" { return 1 } else { return 2 } })
echo ["a"]->map(nothing)
let held = fn(w: string) { echo w }
echo ["a"]->map(held)"#,
    )
    .prints("[a]\n[a]\n[2]\na\n[null]\na\n[null]");
    let thrown =
        "echo [\"a\"]->map(fn(w) { if w == \"a\" { throw \"no\" } else { return w } }) catch => []";
    Program::new(thrown).prints("[]");
}

#[test]
fn a_method_of_your_own_takes_a_block_for_what_it_does() {
    Program::new(
        r#"struct Bag { items: list<string> }
fn map(self: Bag, each: fn(string)) { for item in self.items { each(item) } }
fn max(self: Bag, each: fn(string)) { self->map(each) }
let bag = Bag(items: ["a"])
bag->map(fn(w) { echo w })
bag->max(fn(w) { echo w })"#,
    )
    .prints("a\na");
}

#[cfg(feature = "lsp")]
#[test]
fn on_a_value_of_no_known_type_it_is_only_a_warning() {
    let source = "fn f(xs: any): any => xs->map(fn(w) { let u = w })\necho f([1])";
    let program = Program::new(source);
    let found = program.run(&["check", "main.kscript"]);
    let list = found["result"]["diagnostics"].as_array().unwrap();
    let told: Vec<_> = list.iter().filter(|d| d["code"] == "KS_RETURN").collect();
    assert_eq!(told.len(), 1, "{found}");
    assert_eq!(told[0]["severity"], "warning");
    program.prints("[null]");
}

#[test]
fn a_value_that_is_never_a_list_is_refused() {
    let refused_of = |name: &str, value: &str, said: &str| {
        let source = format!("if false {{\n    echo [\"f\"]->{name}({value})\n}}");
        refused(&source, "KS_ARGUMENT", said, value);
    };
    for name in ["union", "difference", "intersect"] {
        for (value, kind) in [("3", "int"), ("\"a\"", "string"), ("{a: 1}", "map")] {
            refused_of(
                name,
                value,
                &format!("{name} takes a list, and this is {kind}"),
            );
        }
    }
    refused_of(
        "common",
        "\"1\"",
        "common takes a count, and this is string",
    );
    Program::new("echo [1, 1, 2]->common(1)").prints("[1]");
    Program::new("let more: any = [\"b\"]\necho [\"a\"]->union(more)").prints("[a, b]");
}
