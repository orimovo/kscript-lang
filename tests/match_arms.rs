//! Several values, ranges, blocks and statements in the arms of `match`.
use crate::support::program::{Program, documented, rejects};

#[test]
fn an_arm_takes_several_values_a_range_and_a_block() {
    Program::new(
        r#"fn size(count: int): string {
    let name = match count {
        0 => "none"
        1, 2 => "few"
        3..=9, -5..0 => "some"
        any => {
            let extra = count - 9
            "many, {extra} over"
        }
    }
    return name
}
for count in [0, 1, 2, 3, 9, 10, -5, -1, -6] => echo size(count)
fn kind(value: any): string => match value {
    1..3, "x" => "one"
    2.5..3 => "never"
    any => "other"
}"#
        .replace("    2.5..3 => \"never\"\n", "")
        .as_str(),
    )
    .prints("none\nfew\nfew\nsome\nsome\nmany, 1 over\nsome\nsome\nmany, -15 over");
}

#[test]
fn a_range_takes_only_numbers_of_an_open_value() {
    Program::new(
        r#"fn kind(value: any): string => match value {
    1..3, "x" => "one"
    null, 3..=3 => "two"
    any => "other"
}
for value in [1, 2.5, 3, "x", "2", null, true, [1], 0] => echo kind(value)
fn part(value: float?): bool => match value { 0..1 => true, any => false }
echo part(0.5)
echo part(1.0)
echo part(null)"#,
    )
    .prints("one\none\ntwo\none\nother\ntwo\nother\nother\nother\ntrue\nfalse\nfalse");
}

#[test]
fn a_match_that_stands_alone_runs_statements() {
    Program::new(
        r#"fn run(words: list<string>): int {
    var tries = 0
    var said: list<string> = []
    for word in words {
        match word {
            "skip" => continue
            "end" => break
            "stop" => return -1
            "help", "?" => echo "usage"
            "say" => said->push(word)
            "odd" => if tries % 2 == 1 { echo "odd" } else { echo "even" }
            any => {
                tries = tries + 1
                echo "Unknown {word}"
            }
        }
    }
    echo said.length
    return tries
}
echo run(["help", "a", "odd", "skip", "say", "?", "b", "odd", "end", "c"])
echo run(["a", "stop", "b"])"#,
    )
    .prints("usage\nUnknown a\nodd\nusage\nUnknown b\neven\n1\n2\nUnknown a\n-1");
}

#[test]
fn enums_and_unions_take_several_names() {
    Program::new(
        r#"enum Day { mon, tue, sat, sun }
enum Event { Paid(amount: int, by: string), Due(amount: int), Gone }
struct Cat { name: string }
struct Dog { name: string }
struct Fish { fins: int }
type Pet = Cat | Dog | Fish
fn rest(day: Day): bool => match day { sat, sun => true, mon, tue => false }
fn open(event: Event): string => match event {
    Event.Paid(_, _), Event.Gone => "closed"
    Event.Due(amount) => { let left = amount - 1; "due {left}" }
}
fn pet(pet: Pet): string => match pet {
    Cat, Dog => "legs"
    Fish => { "{pet.fins} fins" }
}
echo rest(Day.sun)
echo rest(Day.mon)
echo open(Event.Paid(5, "x"))
echo open(Event.Gone)
echo open(Event.Due(5))
echo pet(Cat(name: "a"))
echo pet(Dog(name: "a"))
echo pet(Fish(fins: 2))"#,
    )
    .prints("true\nfalse\nclosed\nclosed\ndue 4\nlegs\nlegs\n2 fins");
}

#[test]
fn a_block_can_leave_the_function_and_nest() {
    Program::new(
        r#"fn f(a: int, b: int): string {
    let first = match a {
        0 => { return "zero" }
        1 => {
            for i in 0..3 { if i == b { return "loop {i}" } }
            "none"
        }
        2 => {
            if b > 1 { "big" } else if b == 1 { "one" } else {
                match b { 0 => { let z = "nil"; z }, any => { return "less" } }
            }
        }
        any => {
            let part = "x" + match b { 1 => { var s = ""; for i in 0..4 { if i == 2 { break }; s = s + "{i}" }; s } any => "-" }
            part
        }
    }
    return "first {first}"
}
for a in 0..4 { for b in 0..3 => echo f(a, b) }
echo f(2, -1)
let twice = fn(x) => match x { 1 => { let y = x + 1; y * 2 } any => 0 }
echo 10 + twice(1)"#,
    )
    .prints(
        "zero\nzero\nzero\nloop 0\nloop 1\nloop 2\nfirst nil\nfirst one\nfirst big\nfirst x-\nfirst x01\nfirst x-\nless\n14",
    );
}

#[test]
fn a_brace_with_a_name_is_still_a_map() {
    Program::new(
        r#"let x = 1
let a = match x { 1 => { a: 1, "b": 2 }, any => {} }
let b = match x { 1 => { x }, any => 0 }
echo a.b + b"#,
    )
    .prints("3");
}

#[test]
fn what_an_arm_learns_ends_with_it() {
    let source = |last: &str| {
        format!(
            "fn f(n: int, a: string?): int {{\n var s = a\n match n {{\n 1 => s = \"x\"\n 2 => return 0\n {last}\n }}\n return s.length\n}}\necho f(1, null)"
        )
    };
    Program::new(&source("any => s = \"yy\"")).prints("1");
    let error = Program::new(&source("any => echo n")).invoke("check", &[], 3);
    assert_eq!(error["code"], "KS_NULLABLE");
    // Every arm leaves, so nothing has to follow.
    Program::new(
        "fn f(n: int): int { match n { 1 => return 1, any => { return 2 } } }\necho f(1) + f(5)",
    )
    .prints("3");
}

#[test]
fn mistakes_are_found_where_they_are() {
    let arm = |arm: &str| format!("let n = 5\nlet x = match n {{\n{arm}\nany => 0\n}}");
    rejects(&arm("1 => { let y = 2 }"), "KS_TYPE", "let y = 2");
    rejects(&arm("1 => { if n > 1 { 2 } }"), "KS_TYPE", "if n > 1 { 2 }");
    rejects(&arm("1, 2 => 1\n2 => 3"), "KS_UNREACHABLE", "2");
    rejects(&arm("1..=5 => 1\n4 => 3"), "KS_UNREACHABLE", "4");
    rejects(&arm("7..2 => 1"), "KS_UNREACHABLE", "7..2");
    rejects(&arm("1..\"5\" => 1"), "KS_TYPE", "\"5\"");
    rejects(
        "let s = 'a'\necho match s { /a+/ => 1, _ => 2 }",
        "KS_TYPE",
        "/a+/",
    );
    rejects(
        "let n = 'a'\necho match n { 1..5 => 1, any => 2 }",
        "KS_TYPE",
        "1..5",
    );
    rejects(
        "fn f(n: int): int => 1 + match n { 1 => { return 5 } any => 2 }\necho f(1)",
        "KS_RETURN",
        "return 5",
    );
    rejects(
        "for n in 0..2 { echo 1 + match n { 1 => { break } any => 2 } }",
        "KS_LOOP",
        "break",
    );
    rejects(
        "let n = 1\nlet x = match n { 1 => echo 2, any => 2 }",
        "KS_SYNTAX",
        "echo",
    );
    rejects(
        "enum E { A(n: int), B(n: int) }\nfn f(e: E): int => match e { E.A(n), E.B(_) => 1 }",
        "KS_ARGUMENT",
        "E.A(n)",
    );
}

#[test]
fn the_documented_arms_run() {
    documented(
        "language.md",
        "#### Several values, ranges and blocks in an arm",
    );
}

#[test]
fn completion_knows_the_names_of_a_block() {
    let source = "let n = 1\nlet x = match n {\n    1 => {\n        let county = 'a'\n        county->tit\n    }\n    any => 0\n}";
    let caret = source.find("->tit").unwrap() + 5;
    let found = Program::new(source).invoke("complete", &[&caret.to_string()], 0);
    assert_eq!(found["items"], serde_json::json!(["title()"]));
}

#[test]
fn an_arm_updates_a_variable_as_its_own_line_does() {
    Program::new("var xs = [1]\nmatch 1 { 1 => xs->push(2), any => xs->push(3) }\necho xs")
        .prints("[1, 2]");
    rejects(
        "let xs = [1]\nmatch 1 { 1 => xs->push(2), any => null }",
        "KS_IMMUTABLE",
        "xs->push(2)",
    );
}
