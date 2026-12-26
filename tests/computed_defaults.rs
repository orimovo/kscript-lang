//! Defaults that run: lists, maps, constants, structs and calls.
use crate::support::program::{Program, documented, rejects};
use serde_json::json;

#[test]
fn a_default_is_any_value_the_file_can_build() {
    Program::new(
        r#"const PAGE = 20
enum Kind { small, large }
struct Point { x: int, y: int }
struct Box {
    from: Point = Point(x: 0, y: 0)
    tags: list<string> = ["new"]
    size: Kind = if PAGE > 10 { Kind.large } else { Kind.small }
    note?: string = "p" + "{PAGE}"
    seal: hidden string = "{PAGE}!"
    meta: map = {a: [1, 2]}
}
fn made(text: string): string => text + "!"
fn page(size: int = PAGE * 2, names: list<string> = ["a", made("b")], to: Point = {x: 1, y: PAGE}): string {
    return "{size} {names->join("+")} {to.y}"
}
echo page()
echo page(1)
echo page(names: [])
let a = Box()
let b: Box = {tags: []}
echo "{a.from.y} {a.tags} {a.size} {a.note} {a.meta["a"][1]} {a.seal->reveal()}"
echo b->toJson()
let more = a.tags->push("x")
echo "{more.length} {a.tags.length} {Box().tags.length}""#,
    )
    .prints(
        "40 a+b! 20\n1 a+b! 20\n40  20\n0 [new] large p20 2 20!\n{\"from\":{\"x\":0,\"y\":0},\"meta\":{\"a\":[1,2]},\"note\":\"p20\",\"size\":\"large\",\"tags\":[]}\n2 1 1",
    );
}

#[test]
fn the_default_of_another_file_means_what_it_meant_there() {
    let library = r#"export const BASE = 7
export struct Base { id: int = BASE + 1, list: list<int> = [BASE] }
fn twice(n: int): int => n * 2
export struct Wide with [Base] { name: string }
export fn size(of: int = twice(BASE), more: int = twice(of)): int => of + more
"#;
    Program::new(
        r#"import "./library.kscript" as lib
const BASE = 100
fn twice(n: int): int => 0
struct Own with [lib.Base] { more: int = BASE * 2 }
echo lib.size()
echo lib.Wide(name: "x")->toJson()
let own: Own = {}
echo own->toJson()"#,
    )
    .file("library.kscript", library)
    .prints("42\n{\"id\":8,\"list\":[7],\"name\":\"x\"}\n{\"id\":8,\"list\":[7],\"more\":200}");
}

#[test]
fn it_runs_only_when_the_value_is_left_out() {
    Program::new(
        r#"fn tell(text: string): string { echo "made {text}"; return text }
fn greet(name: string = tell("name")): string => "hi {name}"
echo greet("you")
echo greet()
echo greet()"#,
    )
    .prints("hi you\nmade name\nhi name\nmade name\nhi name");
}

#[test]
fn a_default_reads_the_parameters_before_it() {
    Program::new(
        r#"struct P { x: int }
fn area(w: int, h: int = w): string => "{w}x{h}"
fn chain(a: int = 2, b: int = a * 10, c: list<int> = [a, b]): string => "{a} {b} {c}"
fn deep(p: P, more: int = p.x + 1): int => more
fn maybe(name: string? = null, shown: string = name ?? "nobody"): string => shown
fn left(note?: string, shown: string = note ?? "none"): string => shown
fn own(items: list<int>, sum: int = items->map(fn(items: int) => items * 2)->sum()): int => sum
echo area(3)
echo area(h: 5, w: 4)
echo chain()
echo chain(b: 7)
echo chain(c: [], a: 1)
echo deep(P(x: 4))
echo "{maybe()} {maybe("Ann")} {left()} {left(note: "x")}"
echo own([1, 2])
fn twice(n: int): int { echo "once"; return n }
echo area(twice(9))
echo area(area(1).length)"#,
    )
    .prints("3x3\n4x5\n2 20 [2, 20]\n2 7 [2, 7]\n1 10 []\n5\nnobody Ann none x\n6\nonce\n9x9\n3x3");
}

#[test]
fn what_a_default_reads_keeps_its_type_and_secret() {
    Program::new(
        "fn f(key: hidden string, copy: hidden string = key): int => copy->reveal().length\necho f(\"abc\")",
    )
    .prints("3");
    let leak = "fn f(key: hidden string, copy: string = key): string => copy\necho f(\"abc\")";
    let found = Program::new(leak).invoke("check", &[], 3);
    assert!(
        ["KS_HIDDEN", "KS_TYPE"].contains(&found["code"].as_str().unwrap()),
        "{found}"
    );
    rejects("fn f(a: string, b: int = a): int => b", "KS_TYPE", "a");
}

#[test]
fn a_field_named_as_a_member_leaves_the_default_alone() {
    Program::new(
        "enum State { open, shut }\nstruct Door { open: bool, state: State = open }\necho Door(open: false).state",
    )
    .prints("open");
}

#[test]
fn main_takes_one_too() {
    let program = Program::new(
        "fn main(count: int = [1, 2].length, half: int = count->divFloor(2), name: string = \"a\" + \"b\") { echo \"{count} {half} {name}\" }",
    );
    program.prints("2 1 ab");
    assert_eq!(
        program.invoke("run", &["--count", "8"], 0)["output"],
        "8 4 ab"
    );
}

#[test]
fn data_never_gets_one() {
    Program::new(
        r#"struct Box { tags: list<string> = ["new"] }
fn read(data: any): Box => data
echo read('{}'->parseJson())->toJson()"#,
    )
    .stops("KS_FIELD");
}

#[test]
fn what_a_default_cannot_do_is_refused_where_it_is_written() {
    let refused = [
        (
            "fn area(h: int = w + 1, w: int = 1): int => h",
            "KS_DEFAULT",
            "w",
        ),
        ("fn area(w: int = w): int => w", "KS_DEFAULT", "w"),
        (
            "fn f((id: int | name: string), n: int = id): int => n",
            "KS_DEFAULT",
            "id",
        ),
        (
            "fn one(): int => 1\nstruct S { n: int = one() }",
            "KS_DEFAULT",
            "one()",
        ),
        (
            "struct S { n: list<string> = [\"a\"->upper()] }",
            "KS_DEFAULT",
            "\"a\"->upper()",
        ),
        (
            "struct S { a: int, b: int = [a].length }",
            "KS_DEFAULT",
            "a",
        ),
        (
            "fn f(a: int = throw \"no\"): int => a",
            "KS_DEFAULT",
            "throw \"no\"",
        ),
        ("fn f(a: int = [\"x\"]): int => a", "KS_TYPE", "[\"x\"]"),
        ("fn f(a: list<int> = [\"x\"]): int => 1", "KS_TYPE", "\"x\""),
        ("struct Node { next: Node = Node() }", "KS_CYCLE", "Node()"),
        ("fn f(n: int = f()): int => n", "KS_CYCLE", "f()"),
        (
            "struct A { n: int = [1].length }\nstruct B { n: int = [1].length }\nstruct S with [A, B] { b: int }",
            "KS_DUPLICATE",
            "struct S with [A, B] { b: int }",
        ),
        ("var n = 1\nfn f(a: int = n + 1): int => a", "KS_NAME", "n"),
    ];
    for (source, code, offending) in refused {
        let program = Program::new(&format!("{source}\necho 1"));
        let found = program.invoke("check", &[], 3);
        assert_eq!(found["code"], code, "{source}\n{found}");
        let place = |key: &str| found[key].as_u64().unwrap() as usize;
        assert_eq!(&source[place("start")..place("end")], offending, "{found}");
    }
    rejects("struct S { n: S = S() }\necho 1", "KS_CYCLE", "S()");
}

#[test]
fn describe_and_completion_do_not_show_the_hidden_function() {
    let program = Program::new("export fn f(tags: list<string> = [\"a\"]): int => 1\necho f()");
    let shown = program.invoke("describe", &[], 0).to_string();
    assert!(!shown.contains("#default"), "{shown}");
    assert_eq!(program.invoke("check", &[], 0)["warnings"], json!(null));
}

#[test]
fn the_documented_defaults_run() {
    documented("language.md", "#### Defaults that run");
}
