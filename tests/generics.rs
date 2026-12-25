// F20 phase 2: `list<T>` and generics.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?} {out:?}");
    let mut doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    if status == 0 {
        doc["result"].take()
    } else {
        doc["diagnostics"][0].take()
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-generics-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.test.kscript"), source).unwrap();
        Self(dir)
    }
    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let path = self.0.join("main.test.kscript");
        cli(&[&[action, path.to_str().unwrap()], args].concat(), status)
    }
    fn native(&self) -> Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }
}

fn parity(source: &str, expected: &str) {
    let script = Script::new(source);
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    let native = script.native();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), expected);
}

fn fails(source: &str, code: &str) -> Value {
    let error = Script::new(source).invoke("check", &[], 3);
    assert_eq!(error["code"], code, "{error}");
    error
}

#[test]
fn list_of_t_is_the_canonical_list_type() {
    parity(
        r#"
fn sum(xs: list<int>): int {
    var total = 0
    for x in xs => total += x
    return total
}
let names: list<string> = ["a", "b"]
let grid: list<list<int>> = [[1], [2, 3]]
echo sum([1, 2, 3])
echo names.length
echo grid[1].length
"#,
        "6\n2\n2",
    );
}

#[test]
fn list_element_types_are_checked() {
    fails("let xs: list<int> = [\"a\"]", "KS_TYPE");
    fails("let xs: list<Missing> = []", "KS_TYPE");
}

#[test]
fn malformed_list_types_are_syntax_errors() {
    fails("let xs: list<int|string> = []", "KS_SYNTAX");
    fails("let xs: list<> = []", "KS_SYNTAX");
    fails("let xs: list<int = []", "KS_SYNTAX");
}

#[test]
fn refinements_with_brackets_keep_working() {
    parity(
        "type Seats with [int] { min: 1 }\nlet s: Seats = 2\necho s",
        "2",
    );
}

#[test]
fn generic_functions_infer_their_result_from_arguments() {
    parity(
        r#"
fn first<T>(xs: list<T>): T? => xs.length > 0 ? xs[0] : null
fn pick<T>(a: T, b: T): T => a
let n: int? = first([4, 5])
let s: string? = first(["x"])
echo n
echo s
echo pick(1, 2)
echo [7, 8]->first()
"#,
        "4\nx\n1\n7",
    );
}

#[test]
fn an_inferred_result_type_is_checked_where_it_is_used() {
    fails(
        "fn pick<T>(a: T, b: T): T => a\nlet x = pick(1, \"a\")",
        "KS_TYPE",
    );
    fails("fn first<T>(xs: list<T>): T? => xs[0]\nfirst(5)", "KS_TYPE");
}

#[test]
fn a_bound_limits_the_type_argument_and_the_body_sees_it() {
    parity(
        r#"
interface Named { name: string }
interface Pet with [Named] { age: int }
fn names<T: Named>(items: list<T>): list<string> => items->map(fn(item) => item.name)
echo names([Pet(name: "a", age: 1), Pet(name: "b", age: 2)])
"#,
        "[a, b]",
    );
    fails(
        "interface Named { name: string }\nfn names<T: Named>(items: list<T>): int => items.length\nlet xs: list<int> = [1]\necho names(xs)",
        "KS_TYPE",
    );
}

#[test]
fn lists_of_declared_types_are_checked_element_by_element() {
    parity(
        "interface Named { name: string }\nfn count(xs: list<Named>): int => xs.length\necho count([{name: \"a\"}, {name: \"b\"}])",
        "2",
    );
    let bad = "interface Named { name: string }\nfn count(xs: list<Named>): int => xs.length\necho count([{name: \"a\"}, {nam: \"b\"}])";
    let script = Script::new(bad);
    assert_eq!(script.invoke("run", &[], 3)["code"], "KS_FIELD");
    // A record field can hold a list of another record.
    parity(
        "interface Tag { label: string }\ninterface Post { tags: list<Tag> }\nlet p: Post = {tags: [{label: \"x\"}]}\necho p.tags[0].label",
        "x",
    );
}

#[test]
fn malformed_type_parameters_are_syntax_errors() {
    fails("fn f<>(x: int) => x", "KS_SYNTAX");
    fails("fn f<t>(x: int) => x", "KS_NAMING");
    fails("fn f<T, T>(x: T) => x", "KS_SYNTAX");
}

#[test]
fn a_generic_result_is_checked_against_the_inferred_type() {
    // The body only proves the erased result, so the caller re-checks it.
    let seats = "type Seats with [int] { min: 1, max: 9 }\nfn launder<T>(x: T, y: any): T => y\nlet s: Seats = 2\nlet bad: Seats = launder(s, 500)\necho bad\n";
    let out = Script::new(seats).invoke("run", &[], 3);
    assert_eq!(out["code"], "KS_REFINEMENT", "{out}");
    let user = "interface User { name: string, admin: bool }\nfn launder<T>(x: T, y: any): T => y\nlet u = User(name: \"a\", admin: false)\nlet bad: User = launder(u, {name: 1})\necho bad\n";
    let out = Script::new(user).invoke("run", &[], 3);
    assert!(
        out["code"].as_str().is_some_and(|c| c.starts_with("KS_")),
        "{out}"
    );
}

#[test]
fn a_generic_method_on_an_interface_is_checked_without_panicking() {
    parity(
        "interface Box { v: int\n    fn wrap<T>(x: T): T => x\n}\nlet b = Box(v: 1)\necho b->wrap(\"s\")\n",
        "s",
    );
}

#[test]
fn a_boundary_accepts_a_valid_list_of_declared_types() {
    parity(
        "interface Named { name: string }\nfn raw(x: any): any => x\nfn go(): string {\n    let xs: list<Named> = raw([{name: \"a\"}]) catch Type => return \"bad\"\n    return \"ok {xs.length}\"\n}\necho go()\n",
        "ok 1",
    );
}

#[test]
fn the_bracket_spelling_is_renamed_with_a_fix_for_the_whole_type() {
    for (source, fix) in [
        ("let xs: int[] = []", "list<int>"),
        ("fn f(a: string[][]?) => a", "list<list<string>>"),
        ("fn f(a: int|text[]) => a", "list<text>"),
        ("interface A { m: lib.Type[] }", "list<lib.Type>"),
    ] {
        let error = fails(source, "KS_RENAMED");
        assert_eq!(error["fix"], fix, "{source}");
        let (start, end) = (
            error["start"].as_u64().unwrap() as usize,
            error["end"].as_u64().unwrap() as usize,
        );
        assert!(source[start..end].ends_with("[]"), "{source}");
    }
}

#[test]
fn list_types_work_inside_unions() {
    parity(
        "fn count(x: string|list<string>): int => 1\nfn maybe(x: int|list<int>?): int => 2\necho count(\"a\")\necho count([\"a\"])\necho maybe(null)\n",
        "1\n1\n2",
    );
}

#[test]
fn deeply_nested_list_types_are_a_syntax_error_not_a_crash() {
    let source = format!(
        "let xs: {}int{} = []",
        "list<".repeat(10_000),
        ">".repeat(10_000)
    );
    let script = Script::new(&source);
    let out = script.invoke("check", &[], 3);
    assert!(
        out["code"].as_str().is_some_and(|c| c.starts_with("KS_")),
        "{out}"
    );
}

const FIND: &str = "interface Issue { id: int, closed: bool }\nfn find<T>(self: list<T>, test: fn(T): bool): T? {\n    for item in self {\n        if test(item) => return item\n    }\n    return null\n}\nlet issues: list<Issue> = [{id: 1, closed: true}, {id: 2, closed: false}]\n";

#[test]
fn a_callback_takes_the_type_the_earlier_arguments_fixed() {
    parity(
        &format!(
            "{FIND}fn open(i: Issue): bool => not i.closed\nlet hit: Issue? = find(issues, fn(i) => not i.closed)\necho hit?.id\necho find(issues, open)?.id\necho find(issues, fn(i: Issue) => i.id == 9)\nlet numbers: list<int> = [1, 2, 3]\necho find(numbers, fn(n) => n > 1)"
        ),
        "2\n2\nnull\n2",
    );
}

#[test]
fn an_unrelated_callback_fails_at_the_argument() {
    for (call, code) in [
        ("find(issues, fn(i: string) => true)", "KS_TYPE"),
        ("find(issues, fn(i) => i.id)", "KS_TYPE"),
        ("find(issues, fn(i) => i.nope)", "KS_FIELD"),
        ("find(issues, fn(a, b) => true)", "KS_TYPE"),
        ("find(issues, fn(n: int) => true)", "KS_TYPE"),
    ] {
        let error = fails(&format!("{FIND}echo {call}"), code);
        // The report lands inside the callback, not on the call.
        let source = format!("{FIND}echo {call}");
        let callback = source.rfind("fn(").unwrap();
        let start = error["start"].as_u64().unwrap() as usize;
        assert!(start >= callback, "{call} {error}");
    }
    fails(
        &format!("{FIND}fn wrong(i: int): bool => true\necho find(issues, wrong)"),
        "KS_TYPE",
    );
}

#[test]
fn a_list_method_over_any_element_type_works_as_an_import() {
    let script = Script::new(
        "import \"./lib.kscript\" as lib\ninterface Issue { id: int }\nlet issues: list<Issue> = [{id: 1}, {id: 2}]\necho issues->find(fn(i) => i.id == 2)?.id\nlet none: Issue? = issues->find(fn(i) => i.id == 7)\necho none == null\n",
    );
    std::fs::write(
        script.0.join("lib.kscript"),
        "export fn find<T>(self: list<T>, test: fn(T): bool): T? {\n    for item in self {\n        if test(item) => return item\n    }\n    return null\n}\n",
    )
    .unwrap();
    assert_eq!(script.invoke("run", &[], 0)["output"], "2\ntrue");
}

#[test]
fn a_contract_bound_accepts_a_real_and_a_fake_and_keeps_the_contract_result() {
    parity(
        "interface Labelled { fn label(): string }\nstruct Real {\n    n: string\n    fn label(): string => \"real {this.n}\"\n}\nstruct Fake { fn label(): string => \"fake\" }\nfn name<T: Labelled>(item: T): string => item->label()\nfn same<T: Labelled>(item: T): T => item\nfn each<T: Labelled>(item: T, f: fn(T): string): string => f(item)\necho name(Real(n: \"a\"))\necho name(Fake())\necho same(Real(n: \"b\"))->label()\necho each(Fake(), fn(t) => t->label())",
        "real a\nfake\nreal b\nfake",
    );
    fails(
        "interface Labelled { fn label(): string }\nstruct Bad { fn label(): int => 1 }\nfn name<T: Labelled>(item: T): string => item->label()\necho name(Bad())",
        "KS_CONTRACT",
    );
}

// Generic records (plan step 05 part 2).
const PAGE: &str = "struct Issue { title: string, closed: bool = false }\nstruct Summary { title: string }\nstruct Tag { pinned: bool }\nstruct Page<T> {\n    items: list<T>\n    next: string? = null\n    fn size(): int => this.items.length\n    fn first(): T? => this.items.length > 0 ? this.items[0] : null\n}\n";
const FIND_LIB: &str = "export fn find<T>(self: list<T>, test: fn(T): bool): T? {\n    for item in self {\n        if test(item) => return item\n    }\n    return null\n}\n";

fn with_lib(source: &str) -> Script {
    let script = Script::new(&format!("import \"./lib.kscript\" as lib\n{source}"));
    std::fs::write(script.0.join("lib.kscript"), FIND_LIB).unwrap();
    script
}

fn text_at(source: &str, error: &Value) -> String {
    let (start, end) = (
        error["start"].as_u64().unwrap() as usize,
        error["end"].as_u64().unwrap() as usize,
    );
    source[start..end].to_owned()
}

#[test]
fn a_generic_record_takes_its_arguments_from_the_slot_or_the_values() {
    parity(
        &format!(
            "{PAGE}let issues: list<Issue> = [Issue(title: \"a\"), Issue(title: \"b\", closed: true)]\nlet page: Page<Issue> = Page(items: issues)\nlet same = Page(items: issues)\nfn latest(): Page<Issue> => Page(items: [])\nfn keep(p: Page<Issue>): int => p->size()\necho page->size()\necho same->first()?.title\necho latest()->size()\necho latest()->first() == null\necho keep(Page(items: issues))\nlet nested: list<Page<Issue>> = [page, same]\necho nested[1].items[0].title"
        ),
        "2\na\n0\ntrue\n2\na",
    );
}

#[test]
fn a_typed_page_search_yields_the_item_or_null() {
    let source = format!(
        "{PAGE}let issues: list<Issue> = [Issue(title: \"a\"), Issue(title: \"b\", closed: true)]\nlet page: Page<Issue> = Page(items: issues)\nlet hit: Issue? = page.items->find(fn(i) => i.closed)\necho hit?.title\nlet none: Issue? = page.items->find(fn(i) => i.title == \"z\")\necho none == null"
    );
    let script = with_lib(&source);
    assert_eq!(script.invoke("run", &[], 0)["output"], "b\ntrue");
    let binary = script
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    script.invoke("build", &["--out", binary.to_str().unwrap()], 0);
    let out = Command::new(binary).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), "b\ntrue");
    // The result is an Issue?, never a Tag?.
    let wrong = with_lib(&source.replace("let hit: Issue?", "let hit: int"));
    assert!(matches!(
        wrong.invoke("check", &[], 3)["code"].as_str(),
        Some("KS_TYPE" | "KS_NULLABLE")
    ));
    // An unrelated callback fails at the callback.
    let source = source.replace("fn(i) => i.closed", "fn(t: Tag) => t.pinned");
    let error = with_lib(&source).invoke("check", &[], 3);
    assert_eq!(error["code"], "KS_TYPE");
    let shown = format!("import \"./lib.kscript\" as lib\n{source}");
    assert!(text_at(&shown, &error).contains("fn(t: Tag)"), "{error}");
}

#[test]
fn nested_items_fail_the_same_way_on_both_backends() {
    parity(
        &format!(
            "{PAGE}fn raw(v: any): any => v\nfn load(): string {{\n    let data = {{items: [{{title: \"a\", closed: false}}, {{closed: true}}]}}\n    let p: Page<Issue> = raw(data) catch Type => return \"{{err.path}}|{{err.expected}}|{{err.code}}\"\n    return \"ok\"\n}}\necho load()"
        ),
        "items[1].title|string|KS_FIELD",
    );
    parity(
        &format!(
            "{PAGE}fn raw(v: any): any => v\nfn load(): string {{\n    let p: Page<Issue> = raw({{items: [{{title: \"a\", closed: false}}], next: 4}}) catch Type => return \"{{err.path}}|{{err.code}}\"\n    return \"ok\"\n}}\necho load()"
        ),
        "next|KS_TYPE",
    );
}

#[test]
fn misusing_a_generic_record_is_a_type_error_at_its_own_span() {
    for (tail, shown) in [
        ("let a = Page(items: [])", "Page(items: [])"),
        (
            "let a: Page = Page(items: [])",
            "let a: Page = Page(items: [])",
        ),
        (
            "let a: Page<Issue, Tag> = Page(items: [])",
            "let a: Page<Issue, Tag> = Page(items: [])",
        ),
        (
            "let a: Page<Issue> = Page(items: [])\nlet b: Page<Summary> = a",
            "a",
        ),
        ("let a: Page<Issue?> = Page(items: [])", "Issue?"),
        ("let a: Page<Issue | Tag> = Page(items: [])", "Issue | Tag"),
        ("let a: Page<Nope> = Page(items: [])", "let a: Page<Nope>"),
        ("let a: Page<int> = Page(items: [\"x\"])", "\"x\""),
        ("fn f(p: Page<fn(): int>) => 1", "fn(): int"),
    ] {
        let source = format!("{PAGE}{tail}");
        let error = fails(&source, "KS_TYPE");
        assert!(text_at(&source, &error).contains(shown), "{tail} {error}");
    }
}

#[test]
fn a_chained_comparison_is_a_syntax_error_and_ordinary_ones_still_parse() {
    for (tail, second) in [
        ("let a = 1\necho a < 2 > (3)", ">"),
        ("let a = 1\necho a <= 2 < 3", "<"),
        (
            "struct Page<T> { items: list<T> }\nlet x = [1]\necho Page<int>(items: x)",
            ">",
        ),
    ] {
        let error = fails(tail, "KS_SYNTAX");
        assert_eq!(text_at(tail, &error), second, "{tail}");
    }
    parity(
        "let a = 1\nlet b = 2\nlet flags = [true]\necho a < b\necho (a < b) in flags\necho a < b in flags\nlet l: list<list<int>> = [[1]]\nfn first<T>(xs: list<T>): T? => xs[0]\necho first(l)",
        "true\ntrue\ntrue\n[1]",
    );
}

// Only the using file writes this instance, so nothing else interns it.
#[test]
fn an_imported_generic_takes_a_type_of_the_using_file() {
    let script = Script::new(
        "import \"./orm.kscript\" as orm\nstruct Issue { title: string }\nstruct Box { page: orm.Page<Issue> }\nfn count(p: orm.Page<Issue>): int => p.items.length\nlet b: Box = {page: orm.Page(items: [{title: \"a\"}])}\necho count(b.page)\n",
    );
    std::fs::write(
        script.0.join("orm.kscript"),
        "export struct Page<T> { items: list<T>, next: string? = null }\n",
    )
    .unwrap();
    assert_eq!(script.invoke("run", &[], 0)["output"], "1");
}

#[test]
fn one_instance_is_one_rule_across_modules_and_meets_one_contract() {
    let script = Script::new(
        "import \"./orm.kscript\" as orm\nimport \"./other.kscript\" as other\nstruct Real { fn list(): orm.Page<orm.Issue> => other.make() }\nstruct Fake {\n    n: int = 0\n    fn list(): orm.Page<orm.Issue> => orm.Page(items: [{title: \"f\"}, {title: \"g\"}])\n}\nlet p: orm.Page<orm.Issue> = other.make()\necho p->size()\necho orm.count(Real())\necho orm.count(Fake())\n",
    );
    std::fs::write(
        script.0.join("orm.kscript"),
        "export struct Issue { title: string }\nexport struct Page<T> {\n    items: list<T>\n    next: string? = null\n    fn size(): int => this.items.length\n}\nexport interface Store { fn list(): Page<Issue> }\nexport fn count(s: Store): int => s->list()->size()\n",
    )
    .unwrap();
    std::fs::write(
        script.0.join("other.kscript"),
        "import \"./orm.kscript\" as orm\nexport fn make(): orm.Page<orm.Issue> => orm.Page(items: [{title: \"o\"}])\n",
    )
    .unwrap();
    assert_eq!(script.invoke("run", &[], 0)["output"], "1\n1\n2");
    let native = script.native();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(
        String::from_utf8_lossy(&native.stdout).trim_end(),
        "1\n1\n2"
    );
    let described = script.invoke("describe", &[], 0);
    let ids: Vec<_> = described["types"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["name"] == "Page<Issue>")
        .collect();
    assert_eq!(ids.len(), 1, "{described}");
    assert_eq!(ids[0]["generic"], "Page");
    assert_eq!(ids[0]["fields"]["items"], "Issue[]");
    let generic = described["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Page" && t["parameters"].is_array())
        .unwrap();
    assert_eq!(generic["parameters"][0], "T");
}

#[test]
fn a_generic_function_matches_and_returns_an_instance() {
    parity(
        "struct Issue { title: string }\nstruct Page<T> { items: list<T>, next: string? = null }\nfn firstOf<T>(p: Page<T>): T? => p.items[0]\nfn single<T>(x: T): Page<T> => Page(items: [x])\nlet a: Page<Issue> = Page(items: [{title: \"q\"}])\necho firstOf(a)?.title\nlet b = single(5)\necho b.items[0]\nlet c: Page<int> = Page(items: [1, 2])\necho firstOf(c)",
        "q\n5\n1",
    );
    fails(
        "struct Page<T> { items: list<T> }\nstruct Box<T> { items: list<T> }\nfn firstOf<T>(p: Page<T>): T? => p.items[0]\nlet b: Box<int> = Box(items: [1])\necho firstOf(b)",
        "KS_TYPE",
    );
}

#[test]
fn instances_nest_and_may_name_themselves_with_the_same_arguments() {
    parity(
        "struct Issue { title: string }\nstruct Page<T> { items: list<T> }\nstruct Box<T> { page: Page<T>, label: string = \"x\" }\nstruct Node<T> { value: T, next: Node<T>? = null }\nlet issues: list<Issue> = [{title: \"a\"}]\nlet b: Box<Issue> = Box(page: Page(items: issues))\necho b.page.items[0].title\nlet n = Node(value: 1, next: Node(value: 2))\necho n.next?.value\nlet q: Node<string> = Node(value: \"s\")\necho q.value",
        "a\n2\ns",
    );
    fails(
        "struct Node<T> { value: T, next: Node<list<T>>? = null }\nlet n: Node<int>? = null",
        "KS_TYPE",
    );
}

#[test]
fn instances_are_bounded_per_declaration() {
    let make = |count: usize| {
        let mut source = String::from("struct Page<T> { items: list<T> }\n");
        for i in 0..count {
            source += &format!("struct T{i} {{ v: int }}\nlet a{i}: Page<T{i}>? = null\n");
        }
        source
    };
    Script::new(&make(256)).invoke("check", &[], 0);
    fails(&make(257), "KS_LIMIT");
}

#[test]
fn generic_records_report_spans_after_multibyte_text_and_crlf() {
    let source =
        format!("// 🧭 日本語\r\n{}", PAGE.replace('\n', "\r\n")) + "let a = Page(items: [])\r\n";
    let error = fails(&source, "KS_TYPE");
    assert!(
        text_at(&source, &error).starts_with("Page(items"),
        "{error}"
    );
    assert_eq!(error["span"]["line"], 11);
    let source = "// 🧭 日本語\r\nlet a = 1\r\nlet b = a < 2 > 3\r\n".to_owned();
    let error = fails(&source, "KS_SYNTAX");
    assert_eq!(text_at(&source, &error), ">");
    assert_eq!(error["span"]["line"], 3);
}

#[test]
fn a_generic_record_cannot_yet_compose_or_be_a_contract() {
    fails(
        "struct Base { a: int }\nstruct Page<T> with [Base] { items: list<T> }\n",
        "KS_SYNTAX",
    );
    fails(
        "interface Store<T> { fn read(key: string): string }\n",
        "KS_SYNTAX",
    );
    fails(
        "struct Page<T> { items: list<T>, each: fn(T): bool }\nlet p: Page<int>? = null\n",
        "KS_TYPE",
    );
}

// Names may use any Unicode letter. Type strings are scanned for generic
// spellings, which used to slice inside such a letter and panic.
#[test]
fn a_type_name_may_hold_non_ascii_letters() {
    parity(
        r#"
struct É { a: int }
struct Café { e: É, all: list<É> }
enum Été { chaud, froid }
struct Other { b: int }
type Ü = É | Other
fn first(c: Café): É { return c.e }
let c: Café = {e: {a: 1}, all: [{a: 2}]}
let season: Été = Été.froid
let either: Ü = first(c)
let kind = match either { É => "é"  Other => "other" }
echo "{first(c).a} {c.all[0].a} {season} {kind}"
"#,
        "1 2 froid é",
    );
}

#[test]
fn a_generic_record_name_may_hold_non_ascii_letters() {
    let source = r#"
struct É { a: int }
struct Écran<T> { items: list<T> }
struct Paγe<É> { item: É }
let screens: Écran<É> = {items: [{a: 1}]}
let page: Paγe<int> = {item: 2}
echo "{screens.items[0].a} {page.item}"
"#;
    parity(source, "1 2");
    // The instance is checked, so its argument is not erased to `any`.
    fails(
        "struct Écran<T> { item: T }\nlet s: Écran<int> = {item: 'x'}\n",
        "KS_TYPE",
    );
}

const STORE: &str = r#"
enum Pay { card(last4: string), cash }
enum Size { Small, Large }
struct Basket { items: list<int>, note?: string }
struct Secret { name: string, key: hidden string = "k" }
struct Store {
    text: string
    fn value<T>(key: string, fallback: T): T catch fallback {
        if this.text == "" { return fallback }
        return this.text->parseJson()
    }
}
fn at(text: string): Store => Store(text: text)
"#;

// `T catch fallback` reads the result as a request body, and gives back the
// argument when it does not fit. A caller never sees an error or a wrong type.
#[test]
fn a_result_that_does_not_fit_is_the_fallback() {
    let mut source = STORE.to_owned();
    let mut expected = vec![];
    for (call, shown) in [
        (r#"at('{"items":[7]}')->value("k", none).items"#, "[7]"),
        (r#"at('{"items":["x"]}')->value("k", none).items"#, "[1]"),
        (r#"at('{"note":"x"}')->value("k", none).items"#, "[1]"),
        (r#"at('')->value("k", none).items"#, "[1]"),
        // Never converted.
        (r#"at('5')->value("k", 1) + 1"#, "6"),
        (r#"at('"5"')->value("k", 1) + 1"#, "2"),
        (r#"at('5')->value("k", "none")"#, r#""none""#),
        (r#"at('1.5')->value("k", 0.5)"#, "1.5"),
        (r#"at('null')->value("k", "none")"#, r#""none""#),
        (r#"at('[1,2]')->value("k", [3])"#, "[1,2]"),
        (r#"at('{"a":1}')->value("k", [3])"#, "[3]"),
        (r#"at('"Large"')->value("k", Size.Small)"#, r#""Large""#),
        (r#"at('"Huge"')->value("k", Size.Small)"#, r#""Small""#),
        (
            r##"at('{"#tag":"card","last4":"42"}')->value("k", Pay.cash)"##,
            r##"{"#tag":"card","last4":"42"}"##,
        ),
        (
            r##"at('{"#tag":"card"}')->value("k", Pay.cash)"##,
            r##"{"#tag":"cash"}"##,
        ),
        // A list is checked item by item.
        (r#"at('[{"items":[4]}]')->value("k", many)[0].items"#, "[4]"),
        (r#"at('[{"items":4}]')->value("k", many)[0].items"#, "[1]"),
        (r#"at('null')->value("k", maybe) ?? "null""#, r#""null""#),
        (r#"at('5')->value("k", maybe) ?? "null""#, r#""given""#),
        // What it reads is as hidden as the field says.
        (
            r#"at('{"name":"n","key":"zz"}')->value("k", Secret(name: "f"))"#,
            r#"{"name":"n"}"#,
        ),
    ] {
        source += &format!("echo ({call})->toJson()\n");
        expected.push(shown);
    }
    let lets = "let none = Basket(items: [1])\nlet many: list<Basket> = [none]\nlet maybe: string? = 'given'\n";
    let source = source.replacen("echo", &format!("{lets}echo"), 1);
    parity(&source, &expected.join("\n"));
}

// The declared type of the caller counts, not the one of the argument alone.
// Without that a stored text would end the program at the binding.
#[test]
fn a_declared_result_is_what_a_fallback_reads() {
    let mut source = format!("{STORE}type Port with [int] {{ min: 1, max: 9 }}\n");
    source += "struct Seen { n: int?, at: Port }\nfn show(n: int?): string => \"{n ?? -1}\"\n";
    source += "fn back(text: string): int? => at(text)->value(\"k\", null)\n";
    let mut expected = vec![];
    for (n, (ty, fallback, stored, shown)) in [
        ("int?", "null", "5", "5"),
        ("int?", "null", r#""5""#, "null"),
        ("int?", "null", "[5]", "null"),
        ("int?", "null", r#"{"a":1}"#, "null"),
        ("int?", "null", "1.5", "null"),
        ("int?", "null", "null", "null"),
        ("int?", "null", "", "null"),
        ("Basket?", "null", r#"{"items":["x"]}"#, "null"),
        ("list<int>", "[]", "[1,2]", "[1,2]"),
        ("list<int>", "[]", r#"["x"]"#, "[]"),
        ("list<int>", "[3]", "5", "[3]"),
        ("Port", "3", "9", "9"),
        ("Port", "3", "10", "3"),
        ("Size", "'Small'", r#""Huge""#, r#""Small""#),
        ("email", "'a@example.test'", r#""x""#, r#""a@example.test""#),
        ("float", "1", "1.5", "1.5"),
        // A value stays the fallback, also where null would fit.
        ("int?", "3", "null", "3"),
        ("any", "null", r#""x""#, r#""x""#),
        ("any", "1", r#""x""#, "1"),
    ]
    .into_iter()
    .enumerate()
    {
        source += &format!(
            "let v{n}: {ty} = at('{stored}')->value(\"k\", {fallback})\necho [v{n}]->toJson()\n"
        );
        expected.push(format!("[{shown}]"));
    }
    for (call, shown) in [
        (r#"show(at('"x"')->value("k", null))"#, "-1"),
        (r#"show(back('"x"'))"#, "-1"),
        (r#"show(back('5'))"#, "5"),
        (
            r#"Seen(n: at('[1]')->value("k", null), at: at('10')->value("k", 3))->toJson()"#,
            r#"{"at":3,"n":null}"#,
        ),
    ] {
        source += &format!("echo {call}\n");
        expected.push(shown.into());
    }
    parity(&source, &expected.join("\n"));
    for bad in [
        r#"echo at("5")->value("k", null) ?? 1"#,
        r#"let n = at("5")->value("k", null)"#,
        r#"let n: int = at("5")->value("k", null)"#,
        r#"let n: int? = at("5")->value("k", "x")"#,
    ] {
        fails(&format!("{STORE}{bad}"), "KS_TYPE");
    }
    let unknown = r#"let n: Size = at("5")->value("k", "Huge")"#;
    fails(&format!("{STORE}{unknown}"), "KS_ENUM");
}

// It is no error handler. What the body throws reaches the caller.
#[test]
fn an_error_in_the_body_is_not_a_fallback() {
    let source = "error Lost { key: string }
fn read<T>(text: string, fallback: T): T catch fallback {
    if text == '' => throw Lost(message: 'gone', key: 'k')
    return text->parseJson()
}
fn json(text: string): string => \"{read(text, 1)}\" catch Type => 'not json'
fn go(text: string): string => json(text) catch Lost => \"lost {err.key}\"
echo go('')
echo go('{')
echo go('\"x\"')
echo go('5')";
    parity(source, "lost k\nnot json\n1\n5");
}

#[test]
fn a_fallback_is_a_parameter_of_the_same_free_type() {
    for bad in [
        "fn f<T>(x: T): T catch y => x",
        "fn f<T>(x: string): T catch x => x",
        "fn f<T>(x: T = 1): T catch x => x",
        "fn f<T>(x?: T): T catch x => x",
        "fn f<T>(x: T): T? catch x => x",
        "fn f<T>(x: T): list<T> catch x => [x]",
        "interface N { a: int }\nfn f<T: N>(x: T): T catch x => x",
        "interface N { fn f<T>(x: T): T catch x }",
        "fn f(x: int): int catch x => x",
    ] {
        fails(bad, "KS_SYNTAX");
    }
    // The caller's type has to be one that data can become.
    let union =
        "struct A { a: int }\nstruct B { a: int }\ntype Both = A | B\nlet both: Both = A(a: 1)\n";
    fails(
        &format!("{STORE}{union}echo at('')->value('k', both)"),
        "KS_TYPE",
    );
}

// What was kept or sent as untyped data. The place says what it should be.
const READ: &str = r#"
struct Cart { items: list<int>, note?: string }
fn read<T>(text: string): T? => text->parseJson()
"#;

#[test]
fn a_result_no_argument_fixes_takes_the_type_of_its_place() {
    parity(
        &format!(
            r#"{READ}
fn same<T>(item: T): T? => item
fn cart(text: string): Cart => read(text) ?? {{items: [0]}}
fn size(cart: Cart?): int => cart == null ? -1 : cart.items.length
let full = {{items: [1, 2]}}->toJson()
let one: Cart? = read({{items: [7], other: 1}}->toJson())
let old: Cart? = read({{items: "seven"}}->toJson())
let none: Cart? = read("null")
let count: int = read("3") ?? 1
let wrong: int = read("true") ?? 1
let names: list<string>? = read("[1]")
let plain = read("4.5")
// An argument says what this one is, so another type stays a mistake.
let fixed: int? = same("a") catch Type => 9
echo "{{size(one)}} {{old == null}} {{none == null}} {{count}} {{wrong}} {{names == null}} {{plain}} {{fixed}}"
echo "{{cart(full).items.length}} {{cart("5").items[0]}} {{size(read(full))}} {{size(read("1"))}}"
"#
        ),
        "1 true true 3 1 true 4.5 9\n2 0 2 -1",
    );
    // A literal beside it is checked as the type of the place.
    fails(
        &format!("{READ}let c: Cart = read(\"1\") ?? {{item: []}}\n"),
        "KS_FIELD",
    );
}
