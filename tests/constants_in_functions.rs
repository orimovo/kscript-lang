//! A top-level constant that a function reads.
use crate::support::program::Program;

#[test]
fn a_function_sees_a_constant_of_any_literal() {
    Program::new(
        r#"const wait = 70ms
const price = GBP12.50
const owner = @ann
const banner = ```
    two
    lines
```
const day: date = "2027-01-01"
export const limit = 5s
fn show() {
    echo wait + wait
    echo price
    echo owner.name
    echo banner
    echo day
    echo limit
}
show()
echo wait
"#,
    )
    .prints("0.14s\nGBP12.50\nann\n    two\n    lines\n2027-01-01\n5s\n0.07s");
    let program = Program::new("import \"./lib.kscript\" as lib\necho lib.pause + lib.pause");
    std::fs::write(
        program.0.join("lib.kscript"),
        "export const pause = 2s\nexport fn own(): duration => pause\n",
    )
    .unwrap();
    program.prints("4s");
}

#[test]
fn a_top_level_name_that_a_function_cannot_see_says_why() {
    const WHY: &str = "is a value of the script body, which a function cannot see";
    for (source, part) in [
        ("let size = 2\nfn f() { echo size }\nf()", None),
        ("var size = 2\nfn f() { echo size }\nf()", None),
        (
            "const size = [1 + 2]\nfn f() { echo size }\nf()",
            Some("[1 + 2]"),
        ),
        (
            "const n = 1\nconst size = \"n {n}\"\nfn f() { echo size }\nf()",
            Some("\"n {n}\""),
        ),
    ] {
        let failed = Program::new(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], "KS_NAME", "{source}");
        let message = failed["message"].as_str().unwrap();
        assert!(
            message.starts_with("size ") && message.contains(WHY),
            "{message}"
        );
        let at = |of: &serde_json::Value| {
            let at = |key: &str| of[key].as_u64().unwrap() as usize;
            source[at("start")..at("end")].to_owned()
        };
        assert!(at(&failed).contains("size"), "{failed}");
        let declared = at(&failed["related"]);
        match part {
            Some(part) => assert_eq!(declared, part, "{source}"),
            None => assert!(declared.contains("size"), "{declared}"),
        }
    }
}

#[test]
fn a_function_sees_lists_maps_structs_and_sets() {
    let program = Program::new(
        r#"import "./lib.kscript" as lib
struct Point { x: int, y: int = 0 }
enum Colour { red, green }
const size = 2
const primes = [2, 3, 5]
const grid: list<list<int>> = [[1], [2, 3]]
const ports = {web: [80, 443], mail: [25]}
const origin = Point(x: 1)
const corners = [origin, Point(x: 2, y: -3)]
const ids: set<int> = [1, 2, 1]
const favourite = Colour.green
const same = size
const both = [primes, [size, lib.size], lib.list]
fn show() {
    echo primes->sum()
    echo grid[1][1] + 1
    echo ports.web[1]
    echo origin.x + corners[1].y
    echo ids
    echo favourite
    echo same + size
    echo both
    var copy = primes
    copy->push(7)
    echo copy
    echo primes
    for p in primes->map(fn(p) => p * size) { echo p }
    echo lib.list->sum()
}
show()
echo primes->sum() + ports.mail[0]
"#,
    );
    std::fs::write(
        program.0.join("lib.kscript"),
        "const base = 4\nexport const size = 9\nexport const list = [base, size]\n",
    )
    .unwrap();
    program.prints(
        "10\n4\n443\n-2\n[1, 2]\ngreen\n4\n[[2, 3, 5], [2, 9], [4, 9]]\n[2, 3, 5, 7]\n[2, 3, 5]\n4\n6\n10\n13\n35",
    );
}

/// The code and message of the one diagnostic of `source`.
fn refused(source: &str) -> (String, String) {
    let failed = Program::new(source).invoke("check", &[], 1);
    let text = |key: &str| failed[key].as_str().unwrap().to_owned();
    (text("code"), text("message"))
}

#[test]
fn a_constant_has_the_same_type_inside_a_function() {
    for (constant, used) in [
        ("[1, 2]", "let s: string = it"),
        ("[[1]]", "let s: string = it[0][0]\n_ = s"),
        ("{port: 80}", "let s: string = it.port\n_ = s"),
        ("[{at: 70ms}]", "let s: string = it[0].at\n_ = s"),
        ("P(n: 1)", "echo it.m"),
        ("[P(n: 1)]", "echo it[0].n->upper()"),
    ] {
        let declared = format!("struct P {{ n: int }}\nconst it = {constant}\n");
        let top = format!("{declared}{used}\n");
        let inside = format!("{declared}fn f() {{\n{used}\n}}\nf()\n");
        let codes = |source: &str| {
            let out = Program::new(source).run(&["check", "main.kscript"]);
            let found = if out["result"].is_object() {
                &out["result"]["diagnostics"]
            } else {
                &out["diagnostics"]
            };
            let all = found.as_array().unwrap().iter();
            all.map(|d| d["code"].to_string()).collect::<Vec<_>>()
        };
        assert_eq!(codes(&top), codes(&inside), "{constant}");
    }
}

#[test]
fn a_constant_names_only_what_is_above_it_and_is_never_changed() {
    let (code, message) = refused("const b = [a]\nconst a = [1]\necho b\n");
    assert_eq!(code, "KS_NAME");
    assert!(message.contains("a is declared below"), "{message}");
    let (code, message) = refused("const b = [a]\nconst a = [1]\nfn f() { echo b }\nf()\n");
    assert_eq!(code, "KS_NAME", "{message}");
    for change in ["xs->push(1)", "xs[0] = 2", "xs = [1]"] {
        let (code, message) = refused(&format!("const xs = [1]\nfn f() {{ {change} }}\nf()\n"));
        assert_eq!(code, "KS_IMMUTABLE", "{change}: {message}");
    }
    // A call, an operator or a check that runs is no constant.
    for value in ["[\"a\"->upper()]", "[1 + 2]", "[T(n: 1)]", "[x]"] {
        let source = format!(
            "struct T {{ n: int\n check: ok }}\nfn ok(t: T): bool => true\nlet x = 1\nconst c = {value}\nfn f() {{ echo c }}\nf()\n"
        );
        let out = Program::new(&source).run(&["check", "main.kscript"]);
        assert!(
            !out.to_string().contains("\"diagnostics\":[]"),
            "{value}: {out}"
        );
    }
}

#[test]
fn a_constant_built_once_is_never_changed_by_a_copy() {
    // The same value is read in a loop, by two functions, in a callback and in
    // a recursion. A copy that changes leaves it as it was.
    let program = Program::new(
        r#"const xs = [1, 2]
const tree = {left: [xs], right: xs}
fn change(n: int): int {
    var copy = tree
    copy.left[0][0] = 100 + n
    copy.right[0] = n
    var mine = xs
    mine->push(n)
    return copy.left[0][0] + mine->sum()
}
fn read(): string => "{xs} {tree}"
fn deep(n: int): int => n == 0 ? xs->sum() : deep(n - 1) + xs[0]
var total = 0
for i in 0..3 { total += change(i) }
echo total
echo read()
echo deep(3)
echo [1, 2]->map(fn(i) => xs[i - 1] * 10)
echo read()
"#,
    );
    let expected = "315\n[1, 2] {left: [[1, 2]], right: [1, 2]}\n6\n[10, 20]\n[1, 2] {left: [[1, 2]], right: [1, 2]}";
    program.prints(expected);
    // Only the developer command builds without Rust.
    if !cfg!(feature = "fast-build") {
        return;
    }
    let fast = program.0.join("fast.exe");
    program.invoke("build", &["--out", fast.to_str().unwrap(), "--fast"], 0);
    let output = std::process::Command::new(fast).output().unwrap();
    assert_eq!(
        output.stdout,
        format!("{expected}\n").as_bytes(),
        "{output:?}"
    );
}

#[test]
fn a_copy_of_a_constant_changes_alone_in_methods_and_in_tasks() {
    Program::new(
        r#"const NAMES = ["a", "b"]
struct Team { base: list<string>
    fn grown(name: string): string {
        var list = NAMES
        list->push(name)
        return "{this.base} {list} {NAMES}"
    }
}
fn add(name: string): list<string> {
    var list = NAMES
    list->push(name)
    return list
}
fn own(): list<string> => NAMES
var first = NAMES
first->push("z")
echo first
echo Team(base: NAMES)->grown("c")
echo parallel { one: add("d"), two: add("e"), three: own() }
echo add("f")
echo NAMES
echo own()
"#,
    )
    .prints(
        "[a, b, z]\n[a, b] [a, b, c] [a, b]\n{one: [a, b, d], two: [a, b, e], three: [a, b]}\n[a, b, f]\n[a, b]\n[a, b]",
    );
}

#[test]
fn a_chain_of_constants_that_double_is_made_once_each() {
    // Each names the one above twice. Built again on every name, 22 lines took
    // many seconds; made once each they take no time, and a longer chain meets
    // the limit of one value at once.
    let chain = |lines: usize| {
        let mut source = String::from("const a0 = [1]\n");
        for i in 1..lines {
            source += &format!("const a{i} = [a{0}, a{0}]\n", i - 1);
        }
        source + &format!("fn f() {{ echo a{}.length }}\nf()\n", lines - 1)
    };
    let started = std::time::Instant::now();
    Program::new(&chain(22)).prints("2");
    let failed = Program::new(&chain(60)).invoke("run", &["--memory", "64MB"], 3);
    assert_eq!(failed["code"], "KS_VALUE_LIMIT", "{failed}");
    assert!(started.elapsed().as_secs() < 120);
}

#[test]
fn an_exported_constant_of_a_name_is_held_to_its_type_unused() {
    let program = Program::new("import \"./lib.kscript\" as lib\necho 1");
    for source in [
        "type Small with [int] { max: 5 }\nconst big = 99\nexport const s: Small = big\n",
        "type Small with [int] { max: 5 }\nconst big = 99\nconst same = big\nexport const s: Small = same\n",
    ] {
        std::fs::write(program.0.join("lib.kscript"), source).unwrap();
        let failed = program.invoke("check", &[], 1);
        assert_eq!(failed["code"], "KS_REFINEMENT", "{failed}");
    }
}

#[test]
fn an_operation_on_constants_that_always_fails_is_told_by_check() {
    for (source, code) in [
        ("echo 1 / 0", "KS_DIV_ZERO"),
        ("echo 1 % 0", "KS_DIV_ZERO"),
        ("const z = 0\nfn f() { echo 1 / z }\nf()", "KS_DIV_ZERO"),
        ("echo 9223372036854775807 + 1", "KS_OVERFLOW"),
        ("echo GBP1 + USD1", "KS_CURRENCY"),
        ("echo GBP1 + \" left\"", "KS_CURRENCY"),
        ("echo [1][5]", "KS_INDEX"),
        ("const xs = [1]\necho xs[1]", "KS_INDEX"),
        ("const xs = [1]\nfn f() { echo xs[-1] }\nf()", "KS_INDEX"),
        // A catch that does not take it leaves it sure to fail.
        ("echo 1 / 0 catch => 2", "KS_DIV_ZERO"),
        ("echo 1 / 0 catch Key => 2", "KS_DIV_ZERO"),
        ("echo GBP1 + USD1 catch Math => GBP0", "KS_CURRENCY"),
        ("if 1 / 0 > 1 { echo 2 }", "KS_DIV_ZERO"),
        (
            "fn f(x: int): int {\n    let y = 1 / 0\n    return x\n}\necho f(1)",
            "KS_DIV_ZERO",
        ),
    ] {
        let failed = Program::new(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], code, "{source}: {failed}");
        let at = |key: &str| failed[key].as_u64().unwrap() as usize;
        assert!(at("start") < at("end") && at("end") <= source.len());
    }
    // A `let` is no constant.
    for source in [
        "let z = 0\necho 1 / z",
        "echo 1 / (1 - 1)",
        "let xs = [1]\necho xs[5]",
    ] {
        Program::new(source).invoke("check", &[], 0);
    }
}

#[test]
fn a_catch_of_many_names_over_many_operations_is_checked_in_little_memory() {
    // A list of the names for each operation took gigabytes.
    let sums = vec!["1+2"; 4000].join(", ");
    let names: Vec<_> = (0..4000).map(|i| format!("E{i}")).collect();
    let source = format!("echo ([{sums}].length) catch {} => 1", names.join(" | "));
    let started = std::time::Instant::now();
    Program::new(&source).invoke("check", &[], 0);
    assert!(started.elapsed().as_secs() < 20);
}

#[test]
fn what_may_never_run_is_not_judged() {
    for source in [
        "const M = {a: 1}\nif \"b\" in M { echo M[\"b\"] }",
        "const PER_PAGE = 0\nif PER_PAGE > 0 { echo 100 / PER_PAGE }",
        "if true { echo 1 } else if 1 / 0 > 1 { echo 2 } else { echo 1 / 0 }",
        "let x = 1\necho match x {\n    2 => 1 / 0\n    _ => 5\n}",
        "while false { echo 1 / 0 }",
        "for i in 0..0 { echo 1 / 0 }",
        "echo false and 1 / 0 == 0",
        "echo true or 1 / 0 == 0",
        "let a: int? = 1\necho a ?? 1 / 0",
        "let on = false\necho on ? 1 / 0 : 2",
        "let f = fn() => 1 / 0\necho 1",
        "echo [1]->map(fn(x) => x / 0) catch => []",
        "fn f(done: bool) {\n    if done { return }\n    echo 1 / 0\n}\nf(true)",
        "let on = true\nif on { throw \"no\" }\necho 1 / 0",
        "try { echo 1 / 0 } catch { echo 2 }",
        "try { echo 1 } catch { echo 1 / 0 }",
        "echo 1 / 0 catch Math => 2",
        "echo [1][5] catch Index => 2",
        "echo (1 + 1 / 0) catch Math | Key => 2",
    ] {
        Program::new(source).invoke("check", &[], 0);
    }
}
