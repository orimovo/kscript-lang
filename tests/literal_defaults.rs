//! A struct literal may leave out a field that has a default, on the VM and in
//! a standalone build. Data from outside must still have every field.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Project(PathBuf);

impl Project {
    fn new(label: &str) -> Self {
        let name = format!("ks-literal-defaults-{label}-{}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn kscript(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }

    /// What `source` prints, the same on the VM and in a standalone build.
    fn prints(&self, source: &str) -> String {
        self.put("main.kscript", source);
        let run = self.kscript(&["run", "main.kscript"]);
        let result: Value = serde_json::from_slice(&run.stdout).unwrap();
        assert!(run.status.success(), "{source}\n{result}");
        let printed = result["result"]["output"].as_str().unwrap().to_owned();
        let binary = format!("app{}", std::env::consts::EXE_SUFFIX);
        let build = self.kscript(&["build", "main.kscript", "--out", &binary]);
        assert!(build.status.success(), "{source}\n{build:?}");
        let native = Command::new(self.0.join(&binary)).output().unwrap();
        assert!(native.status.success(), "{source}\n{native:?}");
        let native = String::from_utf8(native.stdout).unwrap();
        assert_eq!(native.trim_end(), printed.trim_end(), "{source}");
        printed.trim_end().to_owned()
    }

    /// The code `source` is refused with, and the text it points at.
    fn refused(&self, source: &str) -> (String, String) {
        self.put("main.kscript", source);
        let run = self.kscript(&["run", "main.kscript"]);
        assert!(!run.status.success(), "{source}\n{run:?}");
        let result: Value = serde_json::from_slice(&run.stdout).unwrap();
        let first = &result["diagnostics"][0];
        let at = |end: &str| first[end].as_u64().unwrap_or(0) as usize;
        let text = source.get(at("start")..at("end")).unwrap_or("");
        (first["code"].as_str().unwrap().to_owned(), text.to_owned())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const CARD: &str = r#"
struct Card { title: string, likes: int = 3, note?: string, tag?: string = "new" }
"#;

const COMPONENT: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Comp { members: int }
export fn block(name: string): Comp => {members: 0}
export fn field(self: Comp, name: string, type: FieldType): Comp => self
export fn member(self: Comp, name: string): Comp => {members: self.members + 1}
"#;

const FILLED: &str = r#"{"likes":3,"tag":"new","title":"a"}"#;

#[test]
fn a_literal_takes_the_defaults_it_leaves_out() {
    let p = Project::new("fills");
    let source = format!(
        r#"{CARD}
let short: Card = {{title: "a"}}
echo short->toJson()
let written: Card = {{title: "a", likes: 9, tag: null}}
echo written->toJson()
"#
    );
    let written = r#"{"likes":9,"tag":null,"title":"a"}"#;
    assert_eq!(p.prints(&source), format!("{FILLED}\n{written}"));
}

/// Every place a literal meets a declared type, one line each.
#[test]
fn every_typed_position_fills_defaults() {
    let p = Project::new("positions");
    let source = format!(
        r#"{CARD}
struct Deck {{ first: Card, rest: list<Card>, spare?: Card }}
struct Page<T> {{ item: T, size: int = 5 }}
struct Blank {{ n: int = 2 }}
let yes = true
let kind = "b"
let none: Card? = null
fn result(): Card => {{title: "a"}}
fn block(): Card {{
    return {{title: "a"}}
}}
fn param(card: Card): string => card->toJson()
let lambda = fn(card: Card): string => card->toJson()
var changed: Card = {{title: "b", likes: 0}}
changed = {{title: "a"}}
echo changed->toJson()
echo result()->toJson()
echo block()->toJson()
echo param({{title: "a"}})
echo lambda({{title: "a"}})
let ternary: Card = yes ? {{title: "a"}} : {{title: "c"}}
echo ternary->toJson()
let arm: Card = match kind {{ "b" => {{title: "a"}}, any => {{title: "c"}} }}
echo arm->toJson()
let other: Card = none ?? {{title: "a"}}
echo other->toJson()
let list: list<Card> = [{{title: "a"}}]
echo list->toJson()
let deck: Deck = {{first: {{title: "a"}}, rest: [{{title: "a"}}]}}
echo deck->toJson()
let decks: list<Deck> = [{{first: {{title: "a"}}, rest: []}}]
echo decks->toJson()
let page: Page<Card> = {{item: {{title: "a"}}}}
echo page->toJson()
let blank: Blank = {{}}
echo blank->toJson()
let blanks: list<Blank> = [{{}}]
echo blanks->toJson()
"#
    );
    let mut wanted = vec![FILLED.to_owned(); 8];
    wanted.push(format!("[{FILLED}]"));
    wanted.push(format!(r#"{{"first":{FILLED},"rest":[{FILLED}]}}"#));
    wanted.push(format!(r#"[{{"first":{FILLED},"rest":[]}}]"#));
    wanted.push(format!(r#"{{"item":{FILLED},"size":5}}"#));
    wanted.push(r#"{"n":2}"#.into());
    wanted.push(r#"[{"n":2}]"#.into());
    let printed = p.prints(&source);
    let printed: Vec<&str> = printed.lines().collect();
    assert_eq!(printed, wanted);
}

/// `push` on its own line stores the list again, so its literal is a `Card`.
#[test]
fn an_item_added_to_a_typed_list_takes_its_defaults() {
    let p = Project::new("items");
    let source = format!(
        r#"{CARD}
var cards: list<Card> = []
cards->push({{title: "a"}})
cards->prepend({{title: "b", likes: 0}})
cards->insert(1, {{title: "c"}})
cards->replaceAt(0, {{title: "d"}})
for card in cards {{ echo "{{card.title}} {{card.likes}} {{card.tag}}" }}
let plain = cards->push({{title: "e"}})
echo plain->last()->toJson()
"#
    );
    let wanted = "d 3 new\nc 3 new\na 3 new\n{\"title\":\"e\"}";
    assert_eq!(p.prints(&source), wanted);
    let source = format!("{CARD}var cards: list<Card> = []\ncards->push({{likes: 5}})\n");
    let literal = "{likes: 5}";
    assert_eq!(p.refused(&source), ("KS_FIELD".into(), literal.into()));
}

/// The default means what it meant in the file that declared it.
#[test]
fn a_default_comes_from_its_own_file() {
    let p = Project::new("files");
    p.put(
        "lib.kscript",
        r#"export const start = 9
export enum Size { small, large }
export interface Base { size: Size = Size.large }
export struct Far with [Base] { name: string, n: int = start }
"#,
    );
    let source = r#"import "./lib.kscript" as lib
const start = 1
enum Size { small, large }
struct Near with [lib.Base] { name: string }
let far: lib.Far = {name: "x"}
echo far->toJson()
let near: Near = {name: "x"}
echo near->toJson()
let many: list<Near> = [{name: "x"}]
echo many->toJson()
"#;
    let near = r#"{"name":"x","size":"large"}"#;
    let far = r#"{"n":9,"name":"x","size":"large"}"#;
    assert_eq!(p.prints(source), format!("{far}\n{near}\n[{near}]"));
}

#[test]
fn a_union_literal_fills_the_struct_its_label_names() {
    let p = Project::new("unions");
    let source = r#"struct Cat { kind: "cat", lives: int = 9 }
struct Dog { kind: "dog", lives: int = 1, name: string }
type Pet = Cat | Dog
struct Home { pet: Pet }
let cat: Pet = {kind: "cat"}
echo cat->toJson()
let pets: list<Pet> = [{kind: "dog", name: "Rex"}, {kind: "cat"}]
echo pets->toJson()
let home: Home = {pet: {kind: "cat"}}
echo home->toJson()
"#;
    let cat = r#"{"kind":"cat","lives":9}"#;
    let dog = r#"{"kind":"dog","lives":1,"name":"Rex"}"#;
    let wanted = format!("{cat}\n[{dog},{cat}]\n{{\"pet\":{cat}}}");
    assert_eq!(p.prints(source), wanted);
}

/// The first state of a component needs only the fields without a default.
#[test]
fn a_component_state_takes_its_defaults() {
    let p = Project::new("component");
    p.put("component.kscript", COMPONENT);
    p.put(
        "cards.kscript",
        r#"import "./component.kscript" as component
export component Counter {
    title: string
    likes: int = 4
}
"#,
    );
    let source = r#"import "./cards.kscript" as cards
let one: cards.Counter = {title: "a"}
echo one->toJson()
let all: list<cards.Counter> = [{title: "b", likes: 1}, {title: "c"}]
echo all->toJson()
"#;
    let wanted = "{\"likes\":4,\"title\":\"a\"}\n[{\"likes\":1,\"title\":\"b\"},{\"likes\":4,\"title\":\"c\"}]";
    assert_eq!(p.prints(source), wanted);
}

#[test]
fn a_field_without_a_default_is_still_needed() {
    let p = Project::new("required");
    let literal = "{likes: 5}";
    for place in [
        "let c: Card = {likes: 5}",
        "let c: list<Card> = [{likes: 5}]",
        "let c: Card = true ? {likes: 5} : {title: 'a'}",
        "fn f(): Card => {likes: 5}",
        "fn f(c: Card) => c\nf({likes: 5})",
    ] {
        let refused = p.refused(&format!("{CARD}{place}\n"));
        assert_eq!(refused, ("KS_FIELD".into(), literal.into()), "{place}");
    }
    // A label says which struct this is, so a literal writes it.
    for place in ["let a: A = {n: 2}", "let a: list<A> = [{n: 2}]"] {
        let label = format!("struct A {{ kind: \"a\", n: int = 1 }}\n{place}\n");
        assert_eq!(p.refused(&label).0, "KS_FIELD", "{place}");
    }
    // One choice with a written default is an ordinary field.
    let one = "type Only with [string] { oneOf: ['a'] }\nstruct A { kind: Only = 'a', n: int }\nlet a: A = {n: 2}\necho a->toJson()\n";
    assert_eq!(p.prints(one), r#"{"kind":"a","n":2}"#);
    let (code, _) = p.refused("struct A { n: int }\nlet a: list<A> = [{}]\n");
    assert_eq!(code, "KS_FIELD");
    // A misspelt field is named, not covered up by its default.
    let (code, at) = p.refused(&format!("{CARD}let c: Card = {{title: 'a', likse: 5}}\n"));
    assert_eq!((code.as_str(), at.as_str()), ("KS_FIELD", "likse"));
}

/// Only a literal written against the type is filled. Data is not.
#[test]
fn data_from_outside_is_not_filled() {
    let p = Project::new("data");
    for value in [
        "'{\"title\":\"a\"}'->parseJson()",
        "{title: 'a'}->merge({})",
        "loose",
    ] {
        let source = format!("{CARD}let loose = {{title: 'a'}}\nlet c: Card = {value}\n");
        assert_eq!(p.refused(&source).0, "KS_FIELD", "{value}");
    }
    // The same literal without a type keeps only what it says.
    let source = format!("{CARD}let loose = {{title: 'a'}}\necho loose->toJson()\n");
    assert_eq!(p.prints(&source), r#"{"title":"a"}"#);
}

/// Leaving a private field out must not let another file make the struct.
#[test]
fn a_private_default_is_filled_only_by_its_own_file() {
    let p = Project::new("private");
    let types = r#"export struct Account { name: string, admin: private bool = false }
export struct Count { name: string, n: private set int = 7 }
"#;
    p.put("lib.kscript", types);
    for name in ["Account", "Count"] {
        for place in [
            format!("let v: lib.{name} = {{name: 'x'}}"),
            format!("let v: list<lib.{name}> = [{{name: 'x'}}]"),
            format!("let v: lib.{name} = true ? {{name: 'x'}} : {{name: 'y'}}"),
        ] {
            let source = format!("import './lib.kscript' as lib\n{place}\n");
            assert_eq!(p.refused(&source).0, "KS_FIELD", "{place}");
        }
    }
    let source = format!(
        "{types}let a: Account = {{name: 'x'}}\necho a.admin->reveal()\nlet c: Count = {{name: 'x'}}\necho c.n\n"
    );
    assert_eq!(p.prints(&source), "false\n7");
    // The run-time check of these places knows only another file's literal.
    let nested = format!("{types}let v: list<Count> = [{{name: 'x'}}]\n");
    assert_eq!(p.refused(&nested).0, "KS_FIELD");
}

/// An action returns only the fields it changes. A default there would reset
/// the others.
#[test]
fn a_partial_result_is_not_filled() {
    let p = Project::new("partial");
    p.put("component.kscript", COMPONENT);
    let source = r#"import "./component.kscript" as component
component Counter {
    likes: int = 4
    views: int = 1
    action like() => {likes: likes + 1}
}
let state: Counter = {views: 8}
let next = Counter.apply(state, Counter.Action.like, {})
echo next->toJson()
"#;
    assert_eq!(p.prints(source), r#"{"likes":5,"views":8}"#);
}

/// The same literal text used for two types takes each one's own defaults.
#[test]
fn one_literal_can_be_two_types() {
    let p = Project::new("two");
    let source = r#"struct A { x: int, a: int = 1 }
struct B { x: int, b: int = 2 }
struct Box<T> { item: T, n: int = 3 }
fn wrap<T>(item: T): Box<T> => {item: item}
let a: A = {x: 0}
let b: B = {x: 0}
echo wrap(a)->toJson()
echo wrap(b)->toJson()
echo wrap(5)->toJson()
for i in [1, 2] {
    let each: list<A> = [{x: i}]
    echo each->toJson()
}
"#;
    let wanted = r#"{"item":{"a":1,"x":0},"n":3}
{"item":{"b":2,"x":0},"n":3}
{"item":5,"n":3}
[{"a":1,"x":1}]
[{"a":1,"x":2}]"#;
    assert_eq!(p.prints(source), wanted);
}

#[test]
fn a_rule_across_fields_sees_the_defaults() {
    let p = Project::new("rules");
    let range = "struct Range { low: int = 0, high: int = 5\n    rule low <= high\n}\n";
    let source = format!("{range}let r: Range = {{high: 2}}\necho r->toJson()\n");
    assert_eq!(p.prints(&source), r#"{"high":2,"low":0}"#);
    let source = format!("{range}let r: Range = {{low: 9}}\n");
    assert_eq!(p.refused(&source).0, "KS_REFINEMENT");
}

/// A handler catches what the value does, so its literals are typed ones.
#[test]
fn a_literal_before_and_after_catch_takes_its_defaults() {
    let p = Project::new("catch");
    let source = r#"struct A { x: int, a: int = 1 }
struct Holder { one: A, all: list<A>, z: int = 4 }
fn get(): A => {x: 5} catch => {x: 9}
fn take(a: A): string => a->toJson()
let one: A = {x: 1} catch Type => {x: 9}
echo one->toJson()
let other: A = {x: 2} catch Io => {x: 9}
echo other->toJson()
let all: list<A> = [{x: 3}] catch => [{x: 9}]
echo all->toJson()
let held: Holder = {one: {x: 4} catch => {x: 9}, all: [{x: 4}]} catch => {one: {x: 9}, all: []}
echo held->toJson()
echo get()->toJson()
echo take({x: 6} catch => {x: 9})
let bad: A = '{"x": 7}'->parseJson() catch => {x: 9}
echo bad->toJson()
"#;
    let wanted = r#"{"a":1,"x":1}
{"a":1,"x":2}
[{"a":1,"x":3}]
{"all":[{"a":1,"x":4}],"one":{"a":1,"x":4},"z":4}
{"a":1,"x":5}
{"a":1,"x":6}
{"a":1,"x":9}"#;
    assert_eq!(p.prints(source), wanted);
    // The literal is wrong, so its handler does not cover it up.
    let source = "struct A { x: int, a: int = 1 }\nlet a: A = {a: 2} catch => {x: 9}\n";
    let wanted = ("KS_FIELD".into(), "{a: 2}".into());
    assert_eq!(p.refused(source), wanted);
}

/// `row ?? {}` says "the record, or fail": the empty fallback is refused when
/// it is reached, and says nothing about a record that is there.
#[test]
fn an_empty_fallback_is_refused_only_when_it_is_used() {
    let types = "struct Book { id: int, n: int = 1 }\nstruct Shelf { top: Book }\nstruct Blank { n: int = 2 }\nfn row(there: bool): any => there ? {id: 7, n: 3} : null\nfn result(there: bool): Book => row(there) ?? {}\nfn take(book: Book): int => book.id\n";
    let places = [
        "let book: Book = row(THERE) ?? {}\necho book.id",
        "let book: Book = THERE ? {id: 7} : {}\necho book.id",
        "let book: Book = match THERE { true => {id: 7}, any => {} }\necho book.id",
        "echo result(THERE).id",
        "echo take(row(THERE) ?? {})",
        "let shelf: Shelf = {top: row(THERE) ?? {}}\necho shelf.top.id",
        "let all: list<Book> = THERE ? [{id: 7}] : [{}]\necho all->first().id",
        "struct Safe { c: hidden Book }\nlet safe: Safe = {c: row(THERE) ?? {}}\necho safe.c->reveal().id",
    ];
    for (i, place) in places.into_iter().enumerate() {
        let p = Project::new(&format!("fallback{i}"));
        let source = format!("{types}{place}\n");
        assert_eq!(p.prints(&source.replace("THERE", "true")), "7", "{place}");
        let (code, _) = p.refused(&source.replace("THERE", "false"));
        assert_eq!(code, "KS_FIELD", "{place}");
    }
    let p = Project::new("fallback");
    // Nothing is missing here, so the fallback is a whole record.
    let source = format!("{types}let blank: Blank = row(false) ?? {{}}\necho blank.n\n");
    assert_eq!(p.prints(&source), "2");
    // Before `catch` it fails as it runs, so the handler gives the record.
    let p = Project::new("fallback-caught");
    let source = format!("{types}let book: Book = {{}} catch => {{id: 9}}\necho book.id\n");
    assert_eq!(p.prints(&source), "9");
    // Alone it can only fail, so it never runs.
    let source = format!("{types}let book: Book = {{}}\n");
    assert_eq!(p.refused(&source), ("KS_FIELD".into(), "{}".into()));
}

/// A local function is compiled at each call. An untyped call must not take
/// the defaults an earlier call was given.
#[test]
fn a_local_function_forgets_the_types_of_other_calls() {
    let p = Project::new("inlined");
    let source = r#"struct A { x: int, a: int = 1 }
struct B { x: int, b: int = 2 }
fn go(a: A?, b: B?, data: map?) {
    let f = fn(c) => c ?? {x: 1}
    echo f(a)->toJson()
    echo f(data)->toJson()
    echo f(b)->toJson()
    echo f(data)->toJson()
}
go(null, null, null)
"#;
    let wanted = r#"{"a":1,"x":1}
{"x":1}
{"b":2,"x":1}
{"x":1}"#;
    assert_eq!(p.prints(source), wanted);
}

/// A struct with `requires` has no constructor. A function of its name says
/// nothing about its fields.
#[test]
fn a_function_with_the_name_of_a_struct_gives_no_defaults() {
    let p = Project::new("namesake");
    let types = "struct Req {\n    requires id: int\n    name: string\n}\nfn Req(name: string = \"wrong\"): string => name\n";
    for place in [
        "let r: Req = {}",
        "struct Full with [Req] { id: int = 5 }\nlet f: Full = {}",
        "struct Full with [Req] { id: int = 5 }\necho Full()->toJson()",
    ] {
        let source = format!("{types}{place}\n");
        assert_eq!(p.refused(&source).0, "KS_FIELD", "{place}");
    }
}

/// A literal inside a changed field is whole, while the change stays partial.
#[test]
fn a_literal_inside_an_action_result_takes_its_defaults() {
    let p = Project::new("nested-action");
    p.put("component.kscript", COMPONENT);
    let source = r#"import "./component.kscript" as component
struct Item { t: string, n: int = 3 }
component Counter {
    items: list<Item>
    last: Item? = null
    views: int = 1
    action add(t: string) => {items: [{t: t}]}
    action keep(on: bool) {
        if on { return {last: {t: "k"}} }
        return {}
    }
}
let state: Counter = {items: [], views: 8}
echo Counter.add(state, "a")->toJson()
echo Counter.keep(state, true)->toJson()
echo Counter.keep(state, false)->toJson()
"#;
    let wanted = r#"{"items":[{"n":3,"t":"a"}],"last":null,"views":8}
{"items":[],"last":{"n":3,"t":"k"},"views":8}
{"items":[],"last":null,"views":8}"#;
    assert_eq!(p.prints(source), wanted);
}

/// The value under a cover is checked when it runs, as in a list.
#[test]
fn a_private_default_under_a_cover_is_refused_before_it_runs() {
    let p = Project::new("covered");
    for cover in ["hidden", "private"] {
        let source = format!(
            "struct Count {{ name: string, n: private set int = 7 }}\nstruct Wallet {{ owner: string, c: {cover} Count }}\necho 'ran'\nlet w: Wallet = {{owner: 'a', c: {{name: 'x'}}}}\n"
        );
        let wanted = ("KS_FIELD".into(), "{name: 'x'}".into());
        assert_eq!(p.refused(&source), wanted, "{cover}");
        assert!(!p.kscript(&["check", "main.kscript"]).status.success());
    }
}

/// A component takes the defaults of the structs it is made of, each as its
/// own file means it. Two unrelated ones for a field give none.
#[test]
fn a_component_takes_composed_defaults() {
    let p = Project::new("composed");
    p.put("component.kscript", COMPONENT);
    p.put(
        "lib.kscript",
        "export const start = 9\nexport struct Far { n: int = start, s: string }\nexport struct Sealed { p: private set int = 5 }\n",
    );
    let head = r#"import "./component.kscript" as component
import "./lib.kscript" as lib
const start = 1
struct A { x: int = 1, y: int = 7 }
struct B with [A] { x: int = 2 }
struct D { x: int = 3 }
struct E { x: int }
"#;
    let source = format!(
        "{head}component Far with [lib.Far] {{ l: int = 1 }}
component Near with [A, B] {{ l: int = 4 }}
let far: Far = {{s: \"q\"}}
echo far->toJson()
let near: list<Near> = [{{}}, {{x: 5}}]
echo near->toJson()
"
    );
    let wanted = r#"{"l":1,"n":9,"s":"q"}
[{"l":4,"x":2,"y":7},{"l":4,"x":5,"y":7}]"#;
    assert_eq!(p.prints(&source), wanted);
    for with in ["A, D", "A, E", "lib.Sealed"] {
        let source = format!("{head}component C with [{with}] {{ l: int = 4 }}\nlet c: C = {{}}\n");
        let wanted = ("KS_FIELD".into(), "{}".into());
        assert_eq!(p.refused(&source), wanted, "{with}");
    }
}

/// A label in a constant names the struct as its text would.
#[test]
fn a_union_label_may_be_a_constant() {
    let p = Project::new("label");
    let source = r#"const cat = "cat"
struct Cat { kind: "cat", lives: int = 9 }
struct Dog { kind: "dog", lives: int = 1 }
type Pet = Cat | Dog
let a: Pet = {kind: cat}
echo a->toJson()
let all: list<Pet> = [{kind: "dog"}, {kind: cat, lives: 3}]
echo all->toJson()
"#;
    let wanted = "{\"kind\":\"cat\",\"lives\":9}\n[{\"kind\":\"dog\",\"lives\":1},{\"kind\":\"cat\",\"lives\":3}]";
    assert_eq!(p.prints(source), wanted);
}

/// What the compiler tells a library about a field is not a literal in the
/// source, so an absent key stays absent.
#[test]
fn a_map_the_compiler_makes_is_not_filled() {
    let p = Project::new("made");
    p.put(
        "lib.kscript",
        r#"export struct FieldType { name: string, nullable: bool, refinement: string?, default: any, unique?: bool = true }
export struct Comp { members: int }
export fn block(name: string): Comp => {members: 0}
export fn field(self: Comp, name: string, type: FieldType): Comp {
    echo "{name} {type.unique}"
    return self
}
"#,
    );
    let source = "import \"./lib.kscript\" as lib\nlib Counter { likes: int = 4 }\n";
    assert_eq!(p.prints(source), "likes null");
}
