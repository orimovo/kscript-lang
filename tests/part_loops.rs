//! `for` over a struct that comes in parts: the loop asks `part()` until it is
//! null and holds one part at a time.
use crate::typed_readers::Script;

const PAGES: &str = r#"struct Batch { items: list<string>, rest: Pages }
struct Pages {
    at: int = 1
    last: int = 3
    fn part(): Batch? {
        if this.at > this.last => return null
        if this.at == 2 => return Batch(items: [], rest: Pages(at: 3, last: this.last))
        return Batch(items: ["{this.at}a", "{this.at}b"], rest: Pages(at: this.at + 1, last: this.last))
    }
}
"#;

fn run(source: &str, expected: &[&str]) {
    Script::with(&[], &format!("{PAGES}{source}")).both(Ok(expected));
}

#[test]
fn every_item_of_every_part_in_order() {
    run(
        r#"for row in Pages() { echo row }
for row in Pages(last: 0) { echo "never {row}" }
let pages = Pages(last: 1)
for row in pages { echo row->upper() }
for row in pages { echo row }"#,
        &["1a", "1b", "3a", "3b", "1A", "1B", "1a", "1b"],
    );
}

#[test]
fn break_ends_the_whole_loop_and_continue_only_the_item() {
    run(
        r#"var seen = 0
for row in Pages(last: 9) {
    seen += 1
    if row == "3a" => continue
    if row == "4b" => break
    echo row
}
echo seen
for row in Pages() {
    for other in Pages() {
        if other == "1b" => break
        echo "{row} {other}"
    }
    if row == "3a" => break
}
fn found(want: string): string? {
    for row in Pages() { if row == want => return "found {row}" }
    return null
}
echo found("3b")
echo found("4a")"#,
        &[
            "1a", "1b", "3b", "4a", "6", "1a 1a", "1b 1a", "3a 1a", "found 3b", "null",
        ],
    );
}

#[test]
fn a_loop_can_leave_through_try_and_call_functions_with_the_item() {
    run(
        r#"var kept: list<string> = []
for row in Pages(last: 5) {
    try {
        if row == "4a" => break
        if row == "1b" => throw Odd "odd"
        kept->push(row)
    } catch Odd => continue
    finally { echo "after {row}" }
}
echo kept->join(" ")
var tasks: list<function> = []
for row in Pages() { tasks->push(fn() => row) }
echo tasks->map(fn(task) => task())->join(" ")"#,
        &[
            "after 1a",
            "after 1b",
            "after 3a",
            "after 3b",
            "after 4a",
            "1a 3a 3b",
            "1a 1b 3a 3b",
        ],
    );
}

#[test]
fn a_library_gives_it_and_the_file_with_the_loop_names_no_type() {
    let library = PAGES
        .replace("struct", "export struct")
        .replace("fn part", "/// Asked by a loop.\n    fn part");
    Script::with(
        &[(
            "pages.kscript",
            &format!("{library}export fn all(): Pages => Pages(last: 1)"),
        )],
        r#"import "./pages.kscript" as pages
for row in pages.all() { echo row }"#,
    )
    .both(Ok(&["1a", "1b"]));
}

#[test]
fn a_struct_without_parts_and_untyped_data_keep_their_loop() {
    run(
        r#"struct Point { x: int, y: int }
for name in Point(x: 1, y: 2) { echo name }
let raw: any = Pages(last: 1)
for name in raw { echo name }
for key, value in Point(x: 1, y: 2) { echo "{key}{value}" }"#,
        &["x", "y", "at", "last", "x1", "y2"],
    );
}

#[test]
fn another_shape_is_refused_at_the_loop() {
    for (kind, body) in [
        ("part(size: int): Batch?", "return null"),
        ("part(): Batch", "return Batch(items: [], rest: this)"),
        ("part(): string?", "return null"),
        ("part(): Other?", "return null"),
        ("part()", "return null"),
    ] {
        let source = format!(
            "struct Other {{ items: list<string>, rest: int }}
struct Batch {{ items: list<string>, rest: Pages }}
struct Pages {{
    at: int = 1
    fn {kind} {{ {body} }}
}}
for row in Pages() {{ echo row }}"
        );
        let failure = Script::with(&[], &source).cli("check", &[], 3);
        assert_eq!(failure["code"], "KS_TYPE", "{kind}: {failure}");
        assert_eq!(
            failure["start"],
            source.rfind("Pages()").unwrap(),
            "{failure}"
        );
    }
    for (code, source) in [
        ("KS_TYPE", "for key, value in Pages() { echo key }"),
        (
            "KS_NULLABLE",
            "let pages: Pages? = Pages()\nfn maybe(): Pages? => null\nfor row in maybe() { echo row }",
        ),
    ] {
        let failure = Script::with(&[], &format!("{PAGES}{source}")).cli("check", &[], 3);
        assert_eq!(failure["code"], code, "{failure}");
    }
}
