//! A value that a program makes has the room of the memory budget.
use crate::support::program::{Program, documented};
use std::process::Command;

/// The same in the VM and in both kinds of built program.
fn prints(source: &str, expected: &str) {
    let program = Program::new(source);
    program.prints(expected);
    let binary = program.0.join("native.exe");
    program.invoke("build", &["--out", binary.to_str().unwrap(), "--native"], 0);
    let output = Command::new(binary).output().unwrap();
    assert_eq!(
        output.stdout,
        format!("{expected}\n").as_bytes(),
        "{output:?}"
    );
}

/// The code of the VM and of the built program with `flags`.
fn stops(source: &str, flags: &[&str]) -> [String; 2] {
    let program = Program::new(source);
    let failed = program.invoke("run", flags, 3);
    let binary = program.0.join("app.exe");
    program.invoke("build", &["--out", binary.to_str().unwrap()], 0);
    let output = Command::new(binary).args(flags).output().unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    let code = said
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned();
    [failed["code"].as_str().unwrap().to_owned(), code]
}

#[test]
fn a_list_grows_as_far_as_the_budget() {
    prints(
        r#"var squares: list<int> = []
for i in 0..200000 { squares->push(i * i) }
echo squares.length
echo squares[199999]
var last = 0
for n in squares { last = n }
echo last
squares[200000] = 1
squares->removeAt(0)
echo squares->sum()
let many = (0..120000)->map(fn(n) => n % 7)
echo many->unique()
echo many->sortBy(fn(n) => 0 - n)->first()
echo many->chunk(50000)->map(fn(part) => part.length)
echo [many, many]->flatten().length
echo many->common(1)
echo ((many)->reverse() == many)
fn total(xs: list<int>): int => xs->sum()
let again = fn() => many.length
echo total(many) + again()"#,
        "200000\n39999600001\n39999600001\n2666646666700001\n[0, 1, 2, 3, 4, 5, 6]\n6\n\
         [50000, 50000, 20000]\n240000\n[0]\nfalse\n479997",
    );
}

#[test]
fn a_map_and_a_text_grow_too() {
    prints(
        r#"var seen = {}
for i in 0..30000 { seen["k{i}"] = i }
echo seen->keys().length
echo seen["k29999"]
echo seen->set("extra", 1)->keys().length
let text = "ab,"->repeat(1000000)
echo text.length
echo text->split(",").length
echo text->replace("ab", "c").length
echo text->upper()->endsWith("AB,")
echo (text + text).length
echo "{text}{text}".length
echo text[2999999]
echo text->toBytes().length
let rows = (0..60000)->map(fn(i) => "row {i}")->join("\n")
echo rows->lines().length
let json = (0..150000)->toJson()
echo (json->parseJson()).length"#,
        "30000\n29999\n30001\n3000000\n1000001\n2000000\ntrue\n6000000\n6000000\n,\n3000000\n\
         60000\n150000",
    );
}

#[test]
fn one_operation_asks_before_it_takes_the_memory() {
    let small = &["--memory", "24MB"];
    for source in [
        "echo ('a'->repeat(500000000) catch => 'taken').length",
        "echo ((0..50000000) catch => []).length",
        "let x = 'ab'->repeat(6000000)\necho (x->chars() catch => []).length",
        "let x = (0..100000)\necho (x->window(500) catch => []).length",
        "let x = 'a'->repeat(8000000)\necho ((x + x) catch => '').length",
        "let x = 'a,'->repeat(1000000)\necho (x->replace(',', 'xxxxxxxxxxxxxxxxxxxxx') catch => '').length",
        "let x = (0..100)->map(fn(i) => 'a'->repeat(1000000))\necho x.length",
        // What comes out is longer than what goes in, and would just fit.
        "let x = 'ΐ'->repeat(1500000)\necho x->upper().length",
        "let x = '\"'->repeat(5000000)\necho x->toJson().length",
        "let x = 'x'->repeat(3600000)\necho x->mask('€').length",
        "let x = 'A'->repeat(9000000)\necho (x->fromBase64Url() ?? '').length",
        "let x = 'a'->repeat(6000000)\nlet y = x->toJson()\necho (y->parseJson() catch => '').length + x.length",
    ] {
        assert_eq!(stops(source, small), ["KS_MEMORY", "KS_MEMORY"], "{source}");
    }
}

#[test]
fn a_program_without_room_says_how_much_it_had() {
    let program = Program::new("let x = (0..100)->map(fn(i) => 'a'->repeat(1000000))");
    let failed = program.invoke("run", &["--memory", "48MB"], 3);
    // The number and the option, whatever the words around them.
    let message = failed["message"].as_str().unwrap();
    assert!(message.contains("48") && message.contains("--memory"));
    let app = program
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    program.invoke("build", &["--out", app.to_str().unwrap()], 0);
    let built = std::process::Command::new(app)
        .args(["--memory", "48MB"])
        .output()
        .unwrap();
    let text = String::from_utf8(built.stderr).unwrap();
    assert!(text.starts_with("KS_MEMORY ") && text.contains("48") && text.contains("--memory"));
}

#[test]
fn no_single_value_is_larger_than_two_gigabytes() {
    let source = "echo 'ab'->repeat(2000000000).length";
    assert_eq!(stops(source, &[]), ["KS_VALUE_LIMIT", "KS_VALUE_LIMIT"]);
}

#[test]
fn work_on_a_large_value_counts_as_steps() {
    let text = "let a = 'a'->repeat(8000000)\nlet b = 'a'->repeat(8000000)\n";
    let list = "let a = (0..200000)->map(fn(n) => 'a{n}')\n";
    for work in [
        format!("{text}for i in 0..1000 {{ if a != b => echo 1 }}"),
        format!("{text}for i in 0..1000 {{ if a->contains('b') => echo 1 }}"),
        format!("{text}var n = 0\nwhile n < 1000 {{ n += 1\n    if a[7000000] == 'b' => echo 1 }}"),
        format!("{list}for i in 0..1000 {{ if a->sortBy(fn(x) => x).length == 0 => echo 1 }}"),
        "for i in 0..1000 { if (0..1000000).length == 0 => echo 1 }".to_owned(),
        "for i in 0..1000 { if 'a'->repeat(8000000).length == 0 => echo 1 }".to_owned(),
        "let a = 'ab'->repeat(400000)\nfor i in 0..1000 { if a->replace('b', 'cccccccccccccccccccc').length == 0 => echo 1 }".to_owned(),
        "let a = (0..60000)->map(fn(n) => n * 1.5)\nif a->unique().length == 0 => echo 1"
            .to_owned(),
        "let a = (0..6000)->map(fn(n) => n * 1.5)\nfor i in 0..10 { if a->unique() == [] => echo 1 }"
            .to_owned(),
    ] {
        let source = &format!("import './wait.kscript' as wait\n{work}");
        let program = Program::new(source).file("wait.kscript", "export fn idle() {}\n");
        let failed = program.invoke("run", &["--steps", "20000000"], 3);
        assert_eq!(failed["code"], "KS_STEP_LIMIT", "{source}");
    }
    // As before for a value that is not large.
    let small = "let a = (0..10000)->map(fn(n) => n)\n\
                 for i in 0..20 { if a->contains(0 - 1) => echo 1 }\necho 'end'";
    let program = Program::new(small);
    assert_eq!(
        program.invoke("run", &["--steps", "200000"], 0)["output"],
        "end"
    );
}

#[test]
fn the_example_of_the_chapter_runs() {
    documented("collections.md", "## Limits");
}

/// A list that holds itself twice, again and again, is small and reads as a
/// huge value. No walk through one outlives the deadline.
#[cfg(feature = "host")]
#[test]
fn a_shared_value_does_not_hold_up_the_deadline() {
    for (depth, work) in [
        (26, "x == x"),
        (26, "x === x"),
        (26, "x == y"),
        (26, "[x]->contains(y)"),
        (26, "[x, y]->unique().length == 1"),
        (26, "x->toJson().length == 0"),
        (28, "'{x}'.length == 0"),
    ] {
        let source = format!(
            "import './wait.kscript' as wait\nvar x = [1]\nvar y = [1]\n\
             for i in 0..{depth} {{\n    x = [x, x]\n    y = [y, y]\n}}\n\
             while true {{ if {work} {{ wait.idle() }} else {{ wait.idle() }} }}"
        );
        let program = Program::new(&source).file("wait.kscript", "export fn idle() {}\n");
        let begun = std::time::Instant::now();
        let failed = program.invoke("run", &["--deadline", "1"], 3);
        let code = failed["code"].as_str().unwrap();
        assert!(
            ["KS_TIMEOUT", "KS_VALUE_LIMIT", "KS_MEMORY"].contains(&code),
            "{work} {failed}"
        );
        assert!(
            begun.elapsed().as_secs() < 8,
            "{work} {:?}",
            begun.elapsed()
        );
    }
}
