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
        ("\"text\"", "\"text\""),
        ("let a = 1\nlet b = 2\na ?? b", "a ?? b"),
        ("for x in [1] {\n    \"item {x}\"\n}", "\"item {x}\""),
        ("[1, 2]", "[1, 2]"),
        ("fn f() {\n    true\n}\nf()", "true"),
        ("if 1 < 2 {\n    5\n}", "5"),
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

// Such a line can stop the run, so it does work: it built before and still does.
#[test]
fn a_line_that_can_fail_stays() {
    Program::new(
        r#"fn check(m: map, a: list<int>, x: int) {
    m["a"]
    a[0]
    m.a
    1 / x
    x + 1
    "v {m["a"]}"
    try { echo "ran" } catch => null
    null
}
check({a: 1}, [1], 1)"#,
    )
    .prints("ran");
    Program::new("let a = [1]\na[3]").stops("KS_INDEX");
}

#[test]
fn the_value_of_an_arm_block_is_no_line_of_its_own() {
    Program::new(
        r#"let n = 1
match n {
    1 => {
        echo "a"
        1
    }
    any => 0
}
var seen: list<int> = []
match n { 1 => { seen->push(n) }, any => {} }
echo seen"#,
    )
    .prints("a\n[1]");
    rejects(
        "match 1 { 1 => { 5\n echo 1 }, any => {} }",
        "KS_NO_EFFECT",
        "5",
    );
}
