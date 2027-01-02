//! A function value with no written result may end without one.
use crate::support::program::Program;

#[test]
fn a_callback_ends_without_a_value() {
    Program::new(
        r#"fn each(items: list<int>, f: fn(int)) { for i in items { f(i) } }
fn main() {
    var total = 0
    each([1, 2], fn(x) { echo x })
    each([3], fn(x) => echo x)
    each([4, 5], fn(x) {
        if x == 4 { return }
        echo "more {x}"
    })
    fn hi() { echo "hi" }
    hi()
    fn count(n: int) { total += n }
    count(10)
    let show = fn(x: int) { echo "show {x}" }
    show(6)
    echo total
}"#,
    )
    .prints("1\n2\n3\nmore 5\nhi\nshow 6\n10");
}

#[test]
fn a_block_that_map_uses_has_to_give_a_value() {
    let program = Program::new("echo [1]->map(fn(x) { let y = x })");
    let found = program.invoke("check", &[], 1);
    assert_eq!(found["code"], "KS_RETURN", "{found}");
}

#[test]
fn a_written_result_is_still_given_on_every_path() {
    let program = Program::new("let f = fn(x: int): int { echo x }\necho f(1)");
    let found = program.invoke("check", &[], 1);
    assert_eq!(found["code"], "KS_RETURN", "{found}");
}
