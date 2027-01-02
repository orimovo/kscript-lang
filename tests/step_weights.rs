//! A step stands for about the same work, whatever one instruction does
//! (docs/security.md).
use crate::support::program::Program;

/// The run ends for its steps with `few`, and gives `printed` with `enough`,
/// interpreted and built.
fn costs(source: &str, few: &str, enough: &str, printed: &str) {
    let program = Program::new(source);
    let failed = program.invoke("run", &["--steps", few], 3);
    assert_eq!(failed["code"], "KS_STEP_LIMIT", "{source}: {failed}");
    let done = program.invoke("run", &["--steps", enough], 0);
    assert_eq!(done["output"], printed, "{source}");
    Program::new(source).prints(printed);
}

#[test]
fn searching_a_long_list_costs_by_its_items() {
    // 200 searches of 30,000 items: 750,000 steps and the loop.
    costs(
        "let xs = 0..30000\nvar n = 0\nfor i in 0..200 { if xs->contains(-1) { n += 1 } }\necho n",
        "100000",
        "1000000",
        "0",
    );
}

#[test]
fn text_and_new_values_cost_by_their_size() {
    // 100 copies of 1 MiB changed, a step for each 16 bytes.
    costs(
        "let s = \"a\"->repeat(1048576)\nvar n = 0\nfor i in 0..100 { n += s->upper()->startsWith(\"A\") ? 1 : 0 }\necho n",
        "1000000",
        "20000000",
        "100",
    );
    // Each character is a value.
    costs(
        "let s = \"a\"->repeat(100000)\necho s->chars().length",
        "50000",
        "200000",
        "100000",
    );
    // Text that interpolation builds.
    costs(
        "let s = \"a\"->repeat(1048576)\nvar n = 0\nfor i in 0..100 { n += \"{s}{s}\"->startsWith(\"a\") ? 1 : 0 }\necho n",
        "100000",
        "20000000",
        "100",
    );
}

#[test]
fn finding_a_value_where_it_stands_costs_nothing_more() {
    costs(
        "let xs = 0..30000\nvar m: map = {a: 1}\nvar n = 0\nfor i in 0..1000 { n += xs[i] + m->get(\"a\", 0) }\necho n",
        "1000",
        "80000",
        "500500",
    );
}
