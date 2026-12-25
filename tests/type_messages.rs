//! What a rule of a type says, and the functions a type runs.
use crate::support::program::{Program, documented, rejects};

const USERNAME: &str = r#"
fn withoutSpaces(value: string): string => value->replace(" ", "")
fn free(value: string): string? => value == "admin" ? "This name is taken" : null
type Username with [string] {
    tidy: withoutSpaces
    trim
    lower
    min: 3, "Use at least 3 characters"
    max: 12
    pattern: /[a-z0-9_]+/, "Use letters, digits and _"
    check: free
}
fn tell(input: string): string {
    let name: Username = input catch Type => return err.errors->toJson()
    return name
}
"#;

#[test]
fn a_rule_says_what_is_wrong_and_which_one_it_was() {
    let line = |rule: &str, message: Option<&str>| {
        let message = message.map_or(String::new(), |m| format!(r#""message":"{m}","#));
        format!(
            r#"[{{"code":"KS_REFINEMENT","expected":"Username",{message}"path":"","rule":"{rule}"}}]"#
        )
    };
    let expected = [
        "ann_1".to_owned(),
        line("min", Some("Use at least 3 characters")),
        line("max", None),
        line("pattern", Some("Use letters, digits and _")),
        line("check", Some("This name is taken")),
    ];
    Program::new(&format!(
        r#"{USERNAME}
for text in [" An n_1 ", "a b", "abcdefghijklm", "a-b-c", "A d m i n"] {{
    echo tell(text)
}}"#
    ))
    .prints(&expected.join("\n"));
}

#[test]
fn check_and_tidy_run_wherever_a_value_becomes_the_type() {
    Program::new(&format!(
        r#"{USERNAME}
fn even(n: int): string? => n % 2 == 0 ? null : "Use an even number"
type Even with [int] {{ min: 2, check: even }}
struct Player {{ name: Username, size: Even, pin: hidden Even, more?: hidden Extra }}
struct Extra {{ size: Even }}
fn read(text: string): string {{
    let p: Player = text->parseJson() catch Type => return err.errors->map(fn(e) => "{{e.path}} {{e.rule}} {{e->get("message") ?? "-"}}")->join(", ")
    return p.name
}}
let fixed: Username = "B o b"
echo fixed
echo read('{{"name": "A n n", "size": 4, "pin": 6}}')
echo read('{{"name": "admin", "size": 3, "pin": 7}}')
echo read('{{"name": "ann", "size": 4, "pin": 4, "more": {{"size": 5}}}}')
fn greet(name: Username): string => "Hi {{name}}"
echo greet("C a r l")
let names: list<Username> = ["d a n a", "erin"]
echo names->join(",")
"#
    ))
    .prints("bob\nann\nname check This name is taken, pin check -, size check Use an even number\nmore.size check -\nHi carl\ndana,erin");
}

#[test]
fn a_rule_line_has_a_place_and_a_message() {
    Program::new(
        r#"
struct Leave {
    from: date
    until: date
    days: int = 1
    rule until >= from, "The last day is before the first"
    rule days > 0
}
fn read(text: string): string {
    let leave: Leave = text->parseJson() catch Type => return err.errors->map(fn(e) => "{e.rule} {e->get("message") ?? "-"}")->join(", ")
    return "{leave.until}"
}
echo read('{"from": "2026-07-02", "until": "2026-07-01", "days": 1}')
echo read('{"from": "2026-07-01", "until": "2026-07-01", "days": 0}')
"#,
    )
    .prints("rule 1 The last day is before the first\nrule 2 -");
}

#[test]
fn a_failure_nobody_catches_stops_the_program() {
    Program::new(&format!(
        "{USERNAME}\nlet text = \"ad min\"\nlet n: Username = text\necho n"
    ))
    .stops("KS_REFINEMENT");
}

#[test]
fn a_function_that_never_ends_is_stopped() {
    Program::new(
        r#"
fn slow(value: string): string? {
    var n = 0
    while true { n += 1 }
    return null
}
type Slow with [string] { check: slow }
let text = "a"
let value: Slow = text
echo value
"#,
    )
    .stops("KS_STEP_LIMIT");
}

#[test]
fn a_type_takes_only_functions_that_look_at_the_value() {
    let typed = |function: &str, line: &str| {
        format!(
            "{function}\ntype Name with [string] {{ {line} }}\nlet t = \"a\"\nlet n: Name = t\necho n"
        )
    };
    for (function, line, code) in [
        ("fn f(v: string): string? => null", "check: g", "KS_NAME"),
        ("fn f(v: int): string? => null", "check: f", "KS_TYPE"),
        ("fn f(v: string): bool => true", "check: f", "KS_TYPE"),
        (
            "fn f(v: string, w: string): string? => null",
            "check: f",
            "KS_TYPE",
        ),
        ("fn f(v: string): string? => v", "tidy: f", "KS_TYPE"),
        (
            "fn f(v: string): string? => uuid.v7()",
            "check: f",
            "KS_TYPE",
        ),
        (
            "fn f(v: string): string? => \"{datetime.now()}\"",
            "check: f",
            "KS_TYPE",
        ),
        (
            "fn f(v: string): string? { echo v\n return null }",
            "check: f",
            "KS_TYPE",
        ),
        (
            "error Bad { }\nfn f(v: string): string? { throw Bad \"no\" }",
            "check: f",
            "KS_TYPE",
        ),
        (
            "fn g(v: string): string => uuid.v7()\nfn f(v: string): string => g(v)",
            "tidy: f",
            "KS_TYPE",
        ),
        (
            "fn f(v: string): string? { let n: Name = v\n return n }",
            "check: f",
            "KS_CYCLE",
        ),
    ] {
        // A command without a host has no clock and no ids at all.
        let hosted = ["uuid.v7()", "datetime.now()"];
        if !cfg!(feature = "host") && hosted.iter().any(|call| function.contains(call)) {
            continue;
        }
        let name = line.split(' ').next_back().unwrap();
        rejects(&typed(function, line), code, name);
    }
}

#[test]
fn the_documented_example_runs() {
    documented("native-types.md", "### Say what is wrong");
}

/// The functions of a type have steps of their own. What a pattern cost before
/// they ran still counts for the run.
#[cfg(feature = "host")]
#[test]
fn a_pattern_costs_the_run_its_steps_when_a_function_follows() {
    let program = Program::new(
        r#"
fn fine(value: string): string? => null
type Odd with [string] { pattern: /(?:[a-z]*[0-9]*){100}/, check: fine }
let started = datetime.now()
let text = "a"->repeat(500)
for i in 0..40 { let o: Odd = text }
"#,
    );
    let budget = ["--steps", "50000"];
    assert_eq!(program.invoke("run", &budget, 3)["code"], "KS_STEP_LIMIT");
    let binary = program
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    program.invoke("build", &["--out", binary.to_str().unwrap()], 0);
    let ran = std::process::Command::new(binary).args(budget).output();
    let said = String::from_utf8(ran.unwrap().stderr).unwrap();
    assert_eq!(said.split_whitespace().next(), Some("KS_STEP_LIMIT"));
}
