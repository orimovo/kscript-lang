//! Ordering a list: several keys at once, and the keys that have no order.
use crate::support::program::Program;

#[test]
fn a_list_of_keys_is_compared_item_by_item() {
    // The first items that differ decide, and a list that runs out first is
    // smaller. Numbers are not compared as text. Equal keys keep their order.
    Program::new(
        r#"let rows = [{score: 10, name: "a"}, {score: 9, name: "b"}, {score: 9, name: "a"}]
let line = fn(row) => "{row.score}{row.name}"
echo rows->sortBy(fn(r) => [r.score, r.name])->map(line)
echo rows->sortBy(fn(r) => [r.score, r.name], descending)->map(line)
echo rows->sortBy(fn(r) => [r.score])->map(line)
echo [[-12, 0], [-18, 1], [-18], []]->sortBy(fn(x) => x)
echo [2, 1]->sortBy(fn(x) => [[x % 2, x], x])
"#,
    )
    .prints("[9a, 9b, 10a]\n[10a, 9b, 9a]\n[9b, 9a, 10a]\n[[], [-18], [-18, 1], [-12, 0]]\n[2, 1]");
}

#[test]
fn keys_without_an_order_say_what_to_write() {
    const SAID: &str = "Give every item the same kind of key: a number, a text, a date or a \
        list of these, such as fn(x) => [x.name, x.age]";
    for source in [
        "echo [1, \"a\"]->sortBy(fn(x) => x)",
        "echo [1, 2]->sortBy(fn(x) => {at: x})",
        "echo [1, 2]->sortBy(fn(x) => [x == 1])",
        "echo [1, 2]->sortBy(fn(x) => [x > 1 ? x : \"one\"])",
    ] {
        let program = Program::new(source);
        let failed = program.invoke("run", &[], 3);
        assert_eq!(failed["code"], "KS_TYPE", "{source}");
        let message = failed["message"].as_str().unwrap();
        assert!(
            message.starts_with("A key cannot be ordered (") && message.ends_with(SAID),
            "{message}"
        );
        let at = |key: &str| failed[key].as_u64().unwrap() as usize;
        assert!(
            source[at("start")..at("end")].contains("sortBy"),
            "{failed}"
        );
        let built = program.native();
        assert_eq!(built.status.code(), Some(3), "{built:?}");
        let said = String::from_utf8(built.stderr).unwrap();
        assert!(
            said.starts_with("KS_TYPE ") && said.contains(SAID),
            "{said}"
        );
    }
}

#[test]
fn min_and_max_take_the_first_item_that_a_sort_would() {
    // Two items share the largest and two the smallest key. The first of them
    // is taken, as `sortBy(key)->first()` and `sortBy(key, descending)->first()`.
    Program::new(
        r#"let rows = [{n: 1, id: "a"}, {n: 9, id: "b"}, {n: 1, id: "c"}, {n: 9, id: "d"}]
echo rows->min(.n).id
echo rows->max(.n).id
echo rows->sortBy(.n)->first()->get("id")
echo rows->sortBy(.n, descending)->first()->get("id")
echo rows->max(fn(r) => [r.n, r.id]).id
let last = fn(r) => r.id
echo rows->max(last).id
let dec: list<int> = [3, 9, 2, 9]
echo [dec->min(), dec->max()]
echo ["b", "a", "c"]->max()
echo [[1, 2], [1], [0, 5]]->min()
echo [[1, 2], [1]]->max()
var none: list<int> = []
echo none->max()
echo none->min(fn(n) => n)
let loose: any = [4, 7]
echo loose->max()
echo loose->min(fn(n) => 0 - n)
let number: any = 3
echo number->max(5)
echo 3->min(1)
"#,
    )
    .prints("a\nb\na\nb\nd\nd\n[2, 9]\nc\n[0, 5]\n[1, 2]\nnull\nnull\n7\n7\n5\n1");
}

#[test]
fn min_and_max_refuse_what_they_cannot_take() {
    for (source, code) in [
        ("echo [1]->max(5)", "KS_ARGUMENT"),
        ("echo [1]->min(fn(a, b) => a)", "KS_ARGUMENT"),
        ("echo [1]->max(fn(x) => x, descending)", "KS_METHOD"),
        ("echo [1]->min(key: fn(x) => x)", "KS_LABEL"),
        ("echo {a: 1}->max()", "KS_METHOD"),
        ("echo \"ab\"->min()", "KS_METHOD"),
    ] {
        let failed = Program::new(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], code, "{source}");
    }
    for (source, types) in [
        ("echo [1, \"a\"]->max()", "string and int"),
        ("echo [{a: 1}, {a: 2}]->min()", "map and map"),
        ("echo [1, 2]->max(fn(x) => [null])", "null and null"),
    ] {
        let program = Program::new(source);
        let failed = program.invoke("run", &[], 3);
        assert_eq!(failed["code"], "KS_TYPE", "{source}");
        let said = failed["message"].as_str().unwrap();
        assert!(said.contains(types), "{source}: {said}");
        let at = |key: &str| failed[key].as_u64().unwrap() as usize;
        assert!(source[at("start")..at("end")].contains("->m"), "{failed}");
    }
    let failed = Program::new("echo [\"x\"->hide()]->max()").invoke("run", &[], 3);
    assert_eq!(failed["code"], "KS_HIDDEN");
}

#[test]
fn the_editor_offers_min_and_max_of_a_list() {
    for (typed, item) in [("xs->ma", "max()"), ("xs->mi", "min()")] {
        let source = format!("let xs = [1]\necho {typed}");
        let program = Program::new(&source);
        let found = program.invoke("complete", &[&source.len().to_string()], 0);
        let items = found["items"].as_array().unwrap();
        assert!(items.iter().any(|found| found == item), "{found}");
    }
}
