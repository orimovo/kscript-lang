//! `Size.values` lists the members of an enum.
use crate::support::program::{Program, rejects};

#[test]
fn an_enum_lists_its_members_in_the_order_written() {
    Program::new(
        r#"import "./colour.kscript" as colour
enum Size { small, large, medium }
fn label(s: Size): string => "{s}"
let all: list<Size> = Size.values
for s in Size.values { echo label(s) }
echo all.length
echo colour.Colour.values
echo Size.values->map(fn(s) => s == Size.large)"#,
    )
    .file("colour.kscript", "export enum Colour { red, green }\n")
    .prints("small\nlarge\nmedium\n3\n[red, green]\n[false, true, false]");
}

#[test]
fn a_member_has_a_value_of_its_own_from_a_method() {
    Program::new(
        r#"enum Size { small, large }
fn price(self: Size): int => match self {
    Size.small => 200,
    Size.large => 350
}
for s in Size.values { echo s->price() }"#,
    )
    .prints("200\n350");
}

#[test]
fn no_member_is_called_values() {
    rejects("enum E { values }", "KS_SYNTAX", "values");
}
