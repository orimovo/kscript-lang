//! A type rule that names a const, of this file or an imported one.
use crate::support::program::Program;

const LIMITS: &str = r#"export const longest = 3
export const low = 1
export const names = ["s", "m"]
export const code = /[a-z]+/
const hidden = 5
export const below = -5
"#;

const TYPES: &str = r#"import "./limits.kscript" as limits { longest, names, code }
const sizes = ["s", "m"]
const short = /a+/
const most = 2
type Size with [string] { oneOf: sizes }
type Other with [string] { not: sizes }
type Name with [string] { oneOf: names }
type Short with [string] { pattern: short }
type Code with [string] { pattern: limits.code }
type Listed with [string] { pattern: code }
type Two with [string] { max: most }
type Three with [string] { min: limits.low, max: longest }
fn size(v: any): Size => v
fn other(v: any): Other => v
fn named(v: any): Name => v
fn short(v: any): Short => v
fn coded(v: any): Code => v
fn listed(v: any): Listed => v
fn two(v: any): Two => v
fn three(v: any): Three => v
"#;

fn program(body: &str) -> Program {
    Program::new(&format!("{TYPES}{body}")).file("limits.kscript", LIMITS)
}

#[test]
fn a_rule_that_names_a_const_checks_as_one_written_in_place() {
    program(
        r#"echo size("s")
echo other("l")
echo named("m")
echo short("aa")
echo coded("zz")
echo listed("zz")
echo two("ab")
echo three("abc")
for f in [fn() => size("l"), fn() => other("s"), fn() => named("l"), fn() => short("b"), fn() => coded("1"), fn() => listed("1"), fn() => two("abc"), fn() => three("abcd")] {
    try { echo f() } catch Type { echo "no" }
}"#,
    )
    .prints("s\nl\nm\naa\nzz\nzz\nab\nabc\nno\nno\nno\nno\nno\nno\nno\nno");
}

#[test]
fn a_name_that_is_no_written_const_is_refused() {
    for (body, code) in [
        ("type Z with [string] { pattern: nope }", "KS_SYNTAX"),
        (
            "type Z with [string] { oneOf: late }\nconst late = [\"a\"]",
            "KS_REFINEMENT",
        ),
        ("type Z with [string] { pattern: most }", "KS_SYNTAX"),
        ("type Z with [string] { max: nope }", "KS_SYNTAX"),
        ("type Z with [string] { max: limits.hidden }", "KS_SYNTAX"),
        ("var m = 2\ntype Z with [string] { max: m }", "KS_SYNTAX"),
        ("type Z with [string] { oneOf: nope }", "KS_REFINEMENT"),
        (
            "const none = []\ntype Z with [string] { oneOf: none }",
            "KS_SYNTAX",
        ),
    ] {
        let failed = program(body).invoke("check", &[], 1);
        assert_eq!(failed["code"], code, "{body}: {failed}");
    }
}

#[test]
fn a_negative_const_is_a_bound() {
    program(
        r#"const lowest = -5
type Near with [int] { min: lowest }
type Far with [int] { min: limits.below }
fn near(v: any): Near => v
fn far(v: any): Far => v
echo near(-5)
echo far(-5)
try { echo near(-6) } catch Type { echo "no" }
try { echo far(-6) } catch Type { echo "no" }"#,
    )
    .prints("-5\n-5\nno\nno");
}

/// The refusal stands at the name, not at the first place of its letters.
#[test]
fn a_refused_bound_points_at_its_name() {
    for (rules, name) in [
        ("min: 0,\n    max: in", "in"),
        ("min: 0, max: a", "a"),
        ("pattern: /^a+$/, max: a", "a"),
    ] {
        let source = format!("type A with [string] {{\n    {rules}\n}}\n");
        let failed = Program::new(&source).invoke("check", &[], 1);
        let at = source.rfind(name).unwrap();
        assert_eq!(failed["start"], at, "{rules}: {failed}");
        assert_eq!(failed["end"], at + name.len(), "{rules}: {failed}");
    }
}
