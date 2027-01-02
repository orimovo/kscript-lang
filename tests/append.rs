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
