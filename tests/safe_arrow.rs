//! `x?->upper()` calls a method only on a value that is there.
use crate::support::program::{Program, rejects};

#[test]
fn a_method_is_called_only_on_a_value() {
    Program::new(
        r#"struct User { name: string, fn greet(): string => "hi {this.name}" }
fn find(n: int): string? => n > 0 ? " Ann " : null
fn user(n: int): User? => n > 0 ? User(name: "Bo") : null
fn main() {
var calls = 0
fn counted(): string? {
    calls += 1
    return "x"
}
echo [find(1)?->trim()?->upper(), find(0)?->trim()?->upper() ?? "-"]
echo [user(1)?->greet(), user(0)?->greet()]
echo counted()?->upper()
echo calls
let spread = find(1)
    ?->trim()
echo "{spread}!"
}"#,
    )
    .prints("[ANN, -]\n[hi Bo, null]\nX\n1\nAnn!");
}

#[test]
fn the_result_may_be_null() {
    rejects(
        "let a: string? = null\nlet b = a?->upper()\necho b->lower()",
        "KS_NULLABLE",
        "b",
    );
}

#[test]
fn alone_on_a_line_it_updates_the_var() {
    Program::new(
        r#"fn main() {
var list: list<int>? = [1]
list?->push(2)
var none: list<int>? = null
none?->push(2)
var name: string = " a "
name?->trim()
echo "{list} {none} {name}!"
}"#,
    )
    .prints("[1, 2] null a!");
    rejects(
        "let t: string? = \"a\"\nt?->upper()",
        "KS_IMMUTABLE",
        "t?->upper()",
    );
}
