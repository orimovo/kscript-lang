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
    seal: hidden string = made("s")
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
        "40 a+b! 20\n1 a+b! 20\n40  20\n0 [new] large p20 2 s!\n{\"from\":{\"x\":0,\"y\":0},\"meta\":{\"a\":[1,2]},\"note\":\"p20\",\"size\":\"large\",\"tags\":[]}\n2 1 1",
    );
}

#[test]
fn the_default_of_another_file_means_what_it_meant_there() {
    let library = r#"export const BASE = 7
export struct Base { id: int = BASE + 1, list: list<int> = [BASE] }
fn twice(n: int): int => n * 2
export struct Wide with [Base] { name: string }
export fn size(of: int = twice(BASE)): int => of
"#;
    Program::new(
        r#"import "./library.kscript" as lib
const BASE = 100
fn twice(n: int): int => 0
struct Own with [lib.Base] { more: int = twice(BASE) }
echo lib.size()
echo lib.Wide(name: "x")->toJson()
let own: Own = {}
echo own->toJson()"#,
    )
    .file("library.kscript", library)
    .prints("14\n{\"id\":8,\"list\":[7],\"name\":\"x\"}\n{\"id\":8,\"list\":[7],\"more\":0}");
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
fn main_takes_one_too() {
    let program = Program::new(
        "fn main(count: int = [1, 2].length, name: string = \"a\" + \"b\") { echo \"{count} {name}\" }",
    );
    program.prints("2 ab");
    assert_eq!(
        program.invoke("run", &["--count", "5"], 0)["output"],
        "5 ab"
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
            "fn area(w: int, h: int = w + 1): int => w",
            "KS_DEFAULT",
            "w",
        ),
        ("fn area(w: int, h: int = w): int => 1", "KS_DEFAULT", "w"),
        (
            "struct P { x: int }\nfn area(p: P, h: int = p.x): int => 1",
            "KS_DEFAULT",
            "p.x",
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
    rejects(
        "fn area(w: int, h: int = w + 1): int => 1",
        "KS_DEFAULT",
        "w",
    );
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
