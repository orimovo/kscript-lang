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

#[test]
fn a_search_costs_by_the_bytes_it_may_compare() {
    // 10 searches of 1,000 texts of 100,000 bytes: near 7,000,000 steps.
    costs(
        "let s = \"a\"->repeat(100000)\nlet xs = (0..1000)->map(fn(i) => s + \"x\")\nlet w = s + \"y\"\nvar n = 0\nfor i in 0..10 { if xs->contains(w) { n += 1 } }\necho n",
        "1000000",
        "10000000",
        "0",
    );
}

#[test]
fn a_run_that_joining_text_used_up_says_so() {
    let source = "let s = \"a\"->repeat(1048576)\nfor i in 0..100000 { let r = s + \"b\" }";
    let failed = Program::new(source).invoke("run", &["--steps", "11000000"], 3);
    assert_eq!(failed["code"], "KS_STEP_LIMIT", "{failed}");
    let said = failed["message"].as_str().unwrap();
    assert!(
        said.starts_with("Out of steps. Joining and comparing text took "),
        "{said}"
    );
    assert!(said.ends_with("join them once"), "{said}");
}

#[test]
fn a_run_that_one_call_used_up_names_it() {
    // One list of six million ends a run that has no loop to look at.
    let source = "let xs = 0..6000000\necho xs.length";
    let failed = Program::new(source).invoke("run", &["--steps", "1000000"], 3);
    assert_eq!(failed["code"], "KS_STEP_LIMIT", "{failed}");
    let said = failed["message"].as_str().unwrap();
    assert_eq!(
        said,
        "Out of steps. A range on 6000000 items took 6000000 of them"
    );
    let source = "let s = \"secret\"->repeat(1000000)\necho s->chars().length";
    let failed = Program::new(source).invoke("run", &["--steps", "1000000"], 3);
    let said = failed["message"].as_str().unwrap();
    assert!(
        said.starts_with("Out of steps. ->chars on 6000000 bytes of text took "),
        "{said}"
    );
    assert!(!said.contains("secret"), "{said}");
}
