//! An arm of `match` with several values, a range or statements.
use crate::support::program::{Program, rejects};

/// `check` reports `code`.
fn refuses(source: &str, code: &str) {
    let found = Program::new(source).invoke("check", &[], 3);
    assert_eq!(found["code"], code, "{source}\n{found}");
}

#[test]
fn an_arm_names_several_values() {
    Program::new(
        r#"enum Size { small, medium, large }
fn count(n: int): string => match n { 1, 2 => "few", 3 => "three", any => "many" }
fn wide(s: Size): bool => match s {
    Size.small, Size.medium => false,
    large => true,
}
echo [count(1), count(2), count(3), count(4)]
echo [wide(Size.medium), wide(Size.large)]"#,
    )
    .prints("[few, few, three, many]\n[false, true]");
}

#[test]
fn an_arm_takes_a_range() {
    Program::new(
        r#"const HIGH = 100
fn band(n: int): string => match n {
    0..3 => "low",
    3..=9, 20..30 => "middle",
    HIGH..200 => "high",
    any => "other",
}
fn half(n: float?): string => match n { 0..0.5 => "under", 0.5..=1 => "over", any => "none" }
echo [0, 2, 3, 9, 10, 25, 100, 200, -1]->map(band(_))
echo [half(0.25), half(0.5), half(1.0), half(2.0), half(null)]"#
            .replace("map(band(_))", "map(fn(n) => band(n))")
            .as_str(),
    )
    .prints("[low, low, middle, middle, other, middle, high, other, other]\n[under, over, over, none, none]");
}

#[test]
fn a_range_arm_needs_a_number() {
    rejects(
        "let x = true\necho match x { 1..3 => 1, any => 2 }",
        "KS_TYPE",
        "1..3",
    );
    rejects(
        "echo match 1 { \"a\"..3 => 1, any => 2 }",
        "KS_TYPE",
        "\"a\"",
    );
}

#[test]
fn an_arm_runs_statements() {
    Program::new(
        r#"fn name(n: int): string {
    var seen: list<int> = []
    let word = match n {
        1 => {
            seen->push(n)
            "one {seen.length}"
        }
        2 => {a: 1}.a->toString()
        any => {
            let twice = n * 2
            "{twice}"
        }
    }
    return word
}
var total = 0
var names: list<string> = []
for n in 1..=5 {
    match n {
        1 => echo "first",
        2 => total += n,
        3 => {
            total += n
            names->push(name(n))
        }
        4 => continue,
        any => {}
    }
    echo "after {n}"
}
echo total
echo names
echo [name(1), name(2), name(3)]"#,
    )
    .prints("first\nafter 1\nafter 2\nafter 3\nafter 5\n5\n[6]\n[one 1, 1, 6]");
}

#[test]
fn an_arm_leaves_the_function_or_the_loop() {
    Program::new(
        r#"fn pick(n: int?): string {
    let value = match n {
        null => return "none",
        any => "some"
    }
    match value {
        "some" => {
            return "{value} {n}"
        }
        any => { return "other" }
    }
}
fn upTo(limit: int): int {
    var sum = 0
    for i in 1..100 {
        match i > limit { true => break, any => sum += i }
    }
    return sum
}
fn first(x: bool): string {
    return match x { true => return "early", any => "late" }
}
echo [pick(null), pick(1)]
echo upTo(3)
echo [first(true), first(false)]"#,
    )
    .prints("[none, some 1]\n6\n[early, late]");
}

#[test]
fn an_arm_of_a_tagged_enum_or_union_takes_statements_and_several_names() {
    Program::new(
        r#"enum Found { one(id: int), none, gone }
struct Cat { lives: int }
struct Dog { name: string }
struct Fish { fins: int }
type Pet = Cat | Dog | Fish
fn say(f: Found): string {
    match f {
        Found.one(id) => { return "one {id}" }
        Found.none, Found.gone => return "nothing",
    }
}
fn legs(p: Pet): int => match p {
    Cat, Dog => 4,
    Fish => {
        let fins = p.fins
        fins - fins
    }
}
echo [say(Found.one(2)), say(Found.none), say(Found.gone)]
let pets: list<Pet> = [Cat(lives: 9), Dog(name: "a"), Fish(fins: 2)]
echo pets->map(fn(p) => legs(p))"#,
    )
    .prints("[one 2, nothing, nothing]\n[4, 4, 0]");
}

#[test]
fn what_an_arm_assigns_is_no_longer_known() {
    refuses(
        "var x: string? = \"a\"\nif x != null {\n  match 1 { 1 => { x = null }, any => {} }\n  echo x->upper()\n}",
        "KS_NULLABLE",
    );
    // What one arm learns does not hold after the match.
    refuses(
        "fn f(x: string?, n: int): string {\n  match n { 1 => { if x == null { return \"\" } }, any => {} }\n  return x->upper()\n}",
        "KS_NULLABLE",
    );
    // What every arm learns does.
    Program::new(
        "fn f(x: string?, n: int): string {
  match n {
    1 => { if x == null { return \"\" } }
    any => { if x == null { return \"\" } }
  }
  return x->upper()
}
echo f(\"a\", 1)",
    )
    .prints("A");
}

#[test]
fn an_arm_in_a_value_gives_a_value() {
    rejects(
        "let a = match 1 { 1 => echo \"x\", any => \"y\" }",
        "KS_TYPE",
        "echo \"x\"",
    );
}

#[test]
fn an_arm_with_values_around_it_cannot_leave() {
    rejects(
        "fn f(n: int): int {\n  return n + match n { 1 => return 2, any => 3 }\n}",
        "KS_RETURN",
        "return 2",
    );
    rejects(
        "for i in 1..3 {\n  echo [i, match i { 1 => { break }, any => 3 }]\n}",
        "KS_LOOP",
        "break",
    );
}

#[test]
fn several_patterns_bind_nothing_and_repeat_nothing() {
    rejects(
        "enum F { a(x: int), b(x: int) }\nlet f = F.a(1)\necho match f { F.a(x), F.b(x) => 1 }",
        "KS_ARGUMENT",
        "F.a(x)",
    );
    for arms in [
        "1, 2 => 1, 2 => 2",
        "1..5 => 1, 4 => 2",
        "1..5 => 1, 3..=9 => 2",
        "5 => 1, 1..=5 => 2",
        "1..1 => 1",
        "5..3 => 1",
        "-3..0 => 1, -1 => 2",
        "\"1\" => 1",
    ] {
        refuses(
            &format!("let n = 1\necho match n {{ {arms}, any => 3 }}"),
            "KS_UNREACHABLE",
        );
    }
    refuses(
        "const LOW = 2\necho match 1 { LOW..5 => 1, 2 => 2, any => 3 }",
        "KS_UNREACHABLE",
    );
    // Ranges that only touch do not overlap.
    Program::new(
        "echo [1, 3, 5]->map(fn(n) => match n { 1..3 => 1, 3..5 => 2, 5 => 3, any => 4 })",
    )
    .prints("[1, 2, 3]");
    rejects(
        "enum E { a, b }\nlet e = E.a\necho match e { E.a, E.a => 1, any => 2 }",
        "KS_UNREACHABLE",
        "E.a",
    );
}

#[test]
fn values_that_are_never_equal_are_refused() {
    for test in [
        "let n = 1\necho n == \"1\"",
        "let id: string = \"1\"\necho id != 1",
        "let l = [1]\necho l == {a: 1}",
        "let b = true\necho b == 1",
        "let n: int? = 1\necho n == \"1\"",
    ] {
        refuses(test, "KS_TYPE");
    }
    Program::new(
        "let data: any = 1
let n: int? = 1
echo [1 == 1.0, data == \"1\", n == null, n == 1, \"a\" != \"b\"]",
    )
    .prints("[true, false, false, true, true]");
}

// Both sides may be null, and null equals null.
#[test]
fn two_optional_values_of_other_types_are_compared() {
    Program::new(
        "fn same(a: int?, b: string?): bool => a == b
fn differ(a: bool?, b: int?): bool => a != b
echo [same(null, null), same(1, null), same(1, \"1\"), differ(null, null)]",
    )
    .prints("[true, false, false, false]");
}

#[test]
fn a_block_that_ends_in_if_else_gives_its_value() {
    Program::new(
        r#"fn name(n: int, x: int?): string => match n {
    1 => {
        let big = n > 0
        if big { "one" } else { "none" }
    }
    2 => {
        if x == null {
            "no x"
        } else if x > 1 {
            "x is {x + 1}"
        } else {
            return "left early"
        }
    }
    any => if n > 2 { "more" } else { "less" }
}
struct Page { title: string, body: string = "" }
fn page(n: int): Page {
    let p: Page = match n {
        1 => { if n > 0 { {title: "a"} } else { {title: "b"} } }
        any => { {title: "c"} }
    }
    return p
}
echo [name(1, null), name(2, null), name(2, 4), name(2, 0), name(3, null), name(0, null)]
echo page(1).title"#,
    )
    .prints("[one, no x, x is 5, left early, more, less]\na");
    for (source, code) in [
        (
            "let s = match 1 { 1 => { if true { 2 } }, any => 0 }",
            "KS_NO_EFFECT",
        ),
        (
            "let s = match 1 { 1 => { if true { 2 } else { echo 3 } }, any => 0 }",
            "KS_TYPE",
        ),
    ] {
        refuses(source, code);
    }
}

#[test]
fn an_arm_of_a_match_that_is_a_line_takes_if_without_braces() {
    Program::new(
        r#"var seen: list<int> = []
for n in [1, 2, 3, 4] {
    match n {
        1 => if n > 0 { seen->push(10) } else { echo "never" }
        2 => if n > 5 { echo "never" }
        3 => if n > 2 {
            echo "three"
            seen->push(30)
        } else {
            echo "never"
        }
        any => if n > 3 { "a value" } else { "another" },
    }
}
echo seen"#,
    )
    .prints("three\n[10, 30]");
}

#[test]
fn an_arm_of_a_match_that_is_a_line_updates_a_var() {
    Program::new(
        r#"var xs = [1]
var word = "a"
var rows: list<list<int>> = [[1]]
var none: list<int>? = null
for n in [1, 2, 3, 4] {
    match n {
        1 => xs->push(2),
        2 => word->upper()
        3 => rows[0]->push(3)
        any => none?->push(4)
    }
}
echo xs
echo word
echo rows"#,
    )
    .prints("[1, 2]\nA\n[[1, 3]]");
    for (source, code) in [
        (
            "let xs = [1]\nmatch 1 { 1 => xs->push(2), any => {} }",
            "KS_IMMUTABLE",
        ),
        (
            "var xs = [1]\nlet n = match 1 { 1 => xs->push(2), any => [0] }\necho n\necho xs",
            "",
        ),
        (
            "var xs = [1]\nmatch 1 { 1 => true ? xs->push(2) : xs, any => {} }",
            "KS_UNUSED_RESULT",
        ),
    ] {
        match code {
            "" => Program::new(source).prints("[1, 2]\n[1]"),
            code => refuses(source, code),
        }
    }
}

#[test]
fn a_bare_update_ends_what_a_null_check_proved() {
    const USER: &str = r#"struct User {
    tenant: string?
    fn leave(): User => User(tenant: null)
}
fn scope(tenant: string): string => tenant
"#;
    // What can run again, or after a failure, keeps no proof of the field.
    for body in [
        "for n in [1, 2] {\n echo scope(user.tenant)\n match n { 1 => user->leave(), any => {} }\n }",
        "for n in [1, 2] {\n echo scope(user.tenant)\n match n { 2 => {} any => user->leave() }\n }",
        "for n in [1, 2] {\n echo scope(user.tenant)\n match n { 1 => match n { 1 => user->leave(), any => {} }, any => {} }\n }",
        "for n in [1, 2] {\n echo scope(user.tenant)\n match n { 1 => user?->leave(), any => {} }\n }",
        "for n in [1, 2] {\n echo scope(user.tenant)\n user?->leave()\n }",
        "var n = 0\n while n < 2 {\n echo scope(user.tenant)\n match n { 1 => user->leave(), any => {} }\n n += 1\n }",
        "try {\n match 1 { 1 => user->leave(), any => {} }\n throw State \"no\"\n } catch State {\n echo scope(user.tenant)\n }",
    ] {
        let source = format!(
            "{USER}var user = User(tenant: \"a\")\nif user.tenant != null {{\n {body}\n}}"
        );
        refuses(&source, "KS_NULLABLE");
    }
    // A match whose value is used updates nothing, so its proof stays.
    Program::new(&format!(
        "{USER}var user = User(tenant: \"a\")\nif user.tenant != null {{\n for n in [1] {{\n  let left = match n {{ 1 => user->leave(), any => user }}\n  echo scope(user.tenant)\n  echo left.tenant\n }}\n}}"
    ))
    .prints("a\nnull");
}
