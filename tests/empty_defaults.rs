//! `= []` and `= {}` as the default of a field or a parameter.
use crate::support::program::{Program, rejects};

const TYPES: &str = "struct Board { title: string, todos: list<string> = [], settings: map = {} }
";

fn source(rest: &str) -> String {
    format!("{TYPES}{rest}")
}

#[test]
fn a_struct_starts_with_an_empty_list_and_map() {
    let source = source(
        r#"struct Task { done: bool }
struct Wide with [Board] { kids?: list<Task> = [], notes: hidden list<int> = [] }
let built = Board(title: "Home")
let typed: Board = {title: "Home"}
echo built->toJson()
echo built == typed
echo Wide(title: "x")->toJson()
let filled: list<Board> = [{title: "a", todos: ["one"]}, {title: "b"}]
echo filled->map(fn(b) => b.todos.length)
// Each value has a list of its own.
let one = built.todos->push("tea")
echo "{one.length} {built.todos.length} {Board(title: "two").todos.length}""#,
    );
    let empty = r#"{"title":"Home","todos":[],"settings":{}}"#;
    let wide = r#"{"kids":[],"title":"x","todos":[],"settings":{}}"#;
    Program::new(&source).prints(&format!("{empty}\ntrue\n{wide}\n[1, 0]\n1 0 0"));
}

#[test]
fn a_parameter_starts_empty() {
    Program::new(
        r#"fn names(only: list<string> = []): int => only.length
fn keys(of: map = {}, seen: list<int>? = []): string => "{of.length} {seen == null}"
echo names()
echo names(only: ["a", "b"])
echo keys()
echo keys({a: 1}, null)"#,
    )
    .prints("0\n2\n0 false\n1 true");
}

#[test]
fn a_field_for_anything_takes_both() {
    Program::new(
        "struct Any { a: any = [], b: any = {} }
fn f(x: any = []): any => x
echo Any()->toJson()
echo f() == []",
    )
    .prints("{\"a\":[],\"b\":{}}\ntrue");
}

#[test]
fn structs_that_agree_on_an_empty_default_compose() {
    Program::new(
        "struct A { list: list<int> = [] }
struct B { list: list<int> = [] }
struct Both with [A, B] { name: string }
echo Both(name: \"x\").list.length",
    )
    .prints("0");
}

#[test]
fn an_empty_value_of_another_type_is_refused_where_it_is_written() {
    let refused = [
        ("struct S { a: map = [] }", "KS_TYPE", "[]"),
        ("struct S { a: list<int> = {} }", "KS_TYPE", "{}"),
        ("struct S { a: int = [] }", "KS_TYPE", "[]"),
        (
            "struct T { b?: int }\nstruct S { a: T = {} }",
            "KS_TYPE",
            "{}",
        ),
        ("fn f(a: string = []) => 1", "KS_TYPE", "[]"),
        (
            "struct A { a: list<int>? = [] }\nstruct B { a: list<int>? = null }\nstruct S with [A, B] { b: int }",
            "KS_DUPLICATE",
            "struct S with [A, B] { b: int }",
        ),
    ];
    for (source, code, offending) in refused {
        rejects(&format!("{source}\necho 1"), code, offending);
    }
}

/// A library of components has `member`, and one of tables has not.
#[cfg(feature = "host")]
const FIELDS: &str =
    "export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Block { fields: int }
export fn block(name: string): Block => {fields: 0}
export fn field(self: Block, name: string, type: FieldType): Block => self
";

#[cfg(feature = "host")]
#[test]
fn a_component_starts_with_an_empty_list() {
    let library = format!(
        "{FIELDS}export fn member(self: Block, name: string): Block => self
export fn view(self: Block, source: string, refs: list): Block => self
"
    );
    Program::new(
        r#"import "./cards.kscript" as component
component Board {
    title: string
    todos: list<string> = []
    settings: map = {}
    action add(todo: string) => {todos: todos->push(todo)}
}
let board: Board = {title: "Home"}
let more = Board.add(board, "tea")
echo "{board.todos.length} {more.todos.length} {more.settings.length}""#,
    )
    .file("cards.kscript", &library)
    .prints("0 1 0");
}

#[cfg(feature = "host")]
#[test]
fn a_column_of_a_model_has_no_empty_default() {
    for source in [
        "model Note { tags: list<string> = [] }",
        "struct Tagged { tags: list<string> = [] }\nmodel Note with [Tagged] { id: int }",
    ] {
        let source = format!("import './rows.kscript' as model\n{source}\necho 1");
        let found = Program::new(&source)
            .file("rows.kscript", FIELDS)
            .invoke("check", &[], 1);
        assert_eq!(found["code"], "KS_CONST", "{found}");
        let said = found["message"].as_str().unwrap();
        assert!(
            said.starts_with("A column cannot start with an empty"),
            "{said}"
        );
    }
}
