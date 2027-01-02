//! `s += x` on a `var` of text grows the text where it stands, and nothing
//! else that holds it sees the change.
use crate::support::program::Program;

#[test]
fn appending_to_a_var_changes_no_other_holder() {
    Program::new(
        r#"var s = "abcdefghijklmnopqrstuvwxyz"
let held = s
let list = [s]
s += "!"
s += "?"
var t = s
t += "t"
s += "s"
echo held
echo list
echo s
echo t
s = s + s
echo s.length"#,
    )
    .prints(
        "abcdefghijklmnopqrstuvwxyz\n[abcdefghijklmnopqrstuvwxyz]\nabcdefghijklmnopqrstuvwxyz!?s\nabcdefghijklmnopqrstuvwxyz!?t\n58",
    );
}

#[test]
fn the_left_side_is_the_text_that_was_read_before_the_right_side_ran() {
    Program::new(
        r#"fn run() {
    var s: string = "a text that is long enough to be shared"
    fn change(): string {
        s = "another one, also long enough to be shared"
        return "+end"
    }
    s += change()
    echo s
    var other = "x"
    other = s + "!"
    s += "?"
    echo other
    echo s
    s += true
    s += "" + 2->toString()
    echo s
}
run()"#,
    )
    .prints(
        "a text that is long enough to be shared+end\na text that is long enough to be shared+end!\na text that is long enough to be shared+end?\na text that is long enough to be shared+end?true2",
    );
}

#[test]
fn a_text_built_by_many_appends_is_whole() {
    Program::new(
        r#"var s = ""
for i in 0..100000 { s += "0123456789ü" }
echo s.length
echo s->slice(0, 13)"#,
    )
    .prints("1100000\n0123456789ü01");
}

#[test]
fn a_branch_beside_a_sum_is_still_stored() {
    Program::new(
        r#"var s = "start"
var on = true
s = on ? "yes" : s + "no"
echo s
on = false
s = on ? "yes" : s + "no"
echo s
s = on ? s + "a" : "plain"
echo s
var t: string? = "kept"
s = t ?? s + "b"
echo s
s += on ? "x" : "y"
s = on ? s : s + (on ? "p" : "q")
echo s
for i in 0..3 { s = i == 1 ? "one" : s + "." }
echo s"#,
    )
    .prints("yes\nyesno\nplain\nkept\nkeptyq\none.");
}

#[test]
fn a_local_function_that_appends_gives_the_text_back() {
    Program::new(
        r#"fn main() {
    var log = ""
    var tail = ""
    fn note(n: int): int {
        log += "<{n}>"
        return n > 0 ? note(n - 1) : 0
    }
    fn fails(n: int): int {
        tail += "{n}"
        if n == 0 { throw "stop" }
        return fails(n - 1)
    }
    echo note(2)
    echo log
    try { echo fails(2) } catch e { echo tail }
}"#,
    )
    .prints("0\n<2><1><0>\n210");
}

#[test]
fn a_parallel_entry_appends_to_no_var_outside_it() {
    let source =
        "var s = \"\"\nlet r = parallel { a: [1]->map(fn(v) {\n  s += \"x\"\n  return v\n}) }\n";
    let refused = Program::new(source).invoke("check", &[], 1);
    assert_eq!(refused["code"], "KS_PARALLEL", "{refused}");
}

#[test]
fn an_error_on_the_right_side_leaves_the_text_as_it_was() {
    Program::new(
        r#"fn fails(text: string): string { throw "no {text.length}" }
fn twice(text: string): string => text + text
fn inner(): string {
    var s = "a text that is long enough to be shared"
    s += "!"
    for i in 0..3 {
        try { s += fails(s) } catch e { s += "[{e.message}]" }
    }
    echo s
    s += fails("")
    return s
}
var s = "ab"
s += "c"
try { s += fails(s) } catch e { echo s }
try { s = s + fails(s) } catch e { echo s }
s += s
echo s
s += twice(s)
echo s
s = s + s
echo s.length
try { echo inner() } catch e { echo e.message }
var kept = "start"
kept += "-more"
kept += fails(kept) catch => "-caught"
echo kept"#,
    )
    .prints(
        "abc\nabc\nabcabc\nabcabcabcabcabcabc\n36\na text that is long enough to be shared![no 40][no 47][no 54]\nno 0\nstart-more-caught",
    );
}
