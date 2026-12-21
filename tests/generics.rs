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
