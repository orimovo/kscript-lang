//! A line that starts with `+ ` or `- ` goes on from the line before, and a
//! line that is only a value is a mistake.
use crate::support::program::{Program, rejects};

#[test]
fn a_spaced_sign_continues_the_line_before() {
    Program::new(
        r#"let total = 10
    + 5
    - 3
echo total
let after = 1
    // a note between
    + 2
echo after
echo [total
    - 2, 1]
echo match total {
    12 => 100
        - 1
    any => 0
}
fn net(a: int): int => a
    - 1
echo net(5)"#,
    )
    .prints("12\n3\n[10, 1]\n99\n4");
}

#[test]
fn a_line_that_is_only_a_value_is_refused() {
    for (source, at) in [
        ("let a = 1\n-2\necho a", "-2"),
        ("let a = 1\n+a\necho a", "+a"),
        ("let a = 1\na", "a"),
        ("1 == 2", "1 == 2"),
        ("let a = [1]\na[0]", "a[0]"),
        ("let m = {k: 1}\nm.k", "m.k"),
        ("\"text\"", "\"text\""),
        ("[1, 2]", "[1, 2]"),
        ("fn f() {\n    true\n}\nf()", "true"),
        ("if 1 < 2 {\n    5\n}", "5"),
        ("for x in [1] {\n    x * 2\n}", "x * 2"),
    ] {
        rejects(source, "KS_NO_EFFECT", at);
    }
}

#[test]
fn a_line_that_does_something_stays() {
    Program::new(
        r#"fn say(s: string) => echo s
let name: string? = "a"
name ?? throw NotFound "x"
true ? say("yes") : say("no")
[say("in a list")]"#,
    )
    .prints("yes\nin a list");
}
