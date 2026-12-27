//! A component whose library draws live pages keeps its own state (`Counter()`
//! in a page), and a page can send only what the component offers. The library
//! here is a stand-in: signing, pages and browsers belong to the real one.
#![cfg(feature = "host")]

use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

pub(crate) const VIEW: &str = r#"
export sealed type Html with [string] {}
export fn escapeValue(value: any): string => "{value}"->replace("&", "&amp;")->replace("<", "&lt;")->replace("\"", "&quot;")
export fn escapeUrl(value: any, attribute: string, next: string): string => "{value}"
export fn escapePath(value: any): string => "{value}"
export fn attributes(values: map): string {
    var text = ""
    for name, value in values { if value != null and value != false { text += value == true ? " " + name : " " + name + '="' + escapeValue(value) + '"' } }
    return text
}
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-live-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let p = Self(root);
        let library = include_str!("support/stand_ins/live.kscript")
            .replace("\"./view.kscript\"", "\"kscript/view\"");
        let shared = json!({"kscript/view": {"shared": true}});
        for (package, source, dependencies) in
            [("view", VIEW, json!({})), ("component", &library, shared)]
        {
            fs::create_dir_all(p.0.join(package).join("src")).unwrap();
            let manifest = json!({"schemaVersion": 1, "name": format!("kscript/{package}"), "kind": "library",
                "version": "0.1.0", "exports": {".": "src/index.kscript"}, "dependencies": dependencies, "capabilities": []});
            p.put(&format!("{package}/kscript.json"), &manifest.to_string());
            p.put(&format!("{package}/src/index.kscript"), source);
        }
        let manifest = json!({"schemaVersion": 1, "main": "main.kscript", "dependencies": {
            "kscript/component": {"path": "component"}, "kscript/view": {"path": "view"}}});
        p.put("kscript.json", &manifest.to_string());
        p
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn run(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
    /// What the program prints on the VM, which a built program repeats.
    fn both(&self, source: &str) -> Vec<String> {
        self.put("main.kscript", &format!("{IMPORTS}{source}"));
        let ok = |args: &[&str]| {
            let (code, mut data) = self.run(args);
            assert_eq!(code, Some(0), "{data}");
            data["result"].take()
        };
        ok(&["lock", "main.kscript"]);
        let vm = ok(&["run", "main.kscript", "--locked"]);
        let vm = vm["output"].as_str().unwrap().to_owned();
        let exe = format!("live{}", std::env::consts::EXE_SUFFIX);
        let _ = fs::remove_file(self.0.join(&exe));
        ok(&["build", "main.kscript", "--out", &exe, "--locked"]);
        let built = Command::new(self.0.join(&exe)).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&built.stdout).trim_end(),
            vm,
            "{built:?}"
        );
        vm.lines().map(str::to_owned).collect()
    }
    /// The code of the first diagnostic and the text it points at.
    fn refused(&self, source: &str) -> (String, String) {
        let source = format!("{IMPORTS}{source}");
        self.put("main.kscript", &source);
        let (code, data) = self.run(&["lock", "main.kscript"]);
        assert_eq!(code, Some(3), "{source}\n{data}");
        let d = &data["diagnostics"][0];
        let at = |key: &str| d[key].as_u64().unwrap_or_default() as usize;
        let text = source.get(at("start")..at("end")).unwrap_or_default();
        (d["code"].as_str().unwrap().to_owned(), text.to_owned())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const IMPORTS: &str =
    "import \"kscript/component\" as component\nimport \"kscript/view\" as view\n";

const SHOP: &str = r#"type Name with [string] { min: 2, max: 9 }
enum Size { small, large }
struct Row { id: int, name: string }
component Shop {
    owner: string
    count: int = 0
    gone: list<int> = []
    query: string = ""
    exact: bool = false
    computed rows(): list<Row> => [Row(id: 1, name: "Tea"), Row(id: 2, name: "Milk")]->filter(fn(row) => not (row.id in gone))
    action add() => {count: count + 1}
    action drop(id: int, why: string = "gone") => {gone: gone->push(id), query: why}
    action order(name: Name, size: Size, many: int?, gift: bool, tags: list<string>) {
        if name == "Closed" { throw Forbidden "closed" }
        return {query: "{name} {size} {many} {gift} {tags->join("+")}"}
    }
    action nothing() {}
    ```html
<k:for row in rows()><button on:click={drop(row.id)}>{row.name}</button></k:for><input bind.live.500ms={query} bind.address><input type="checkbox" bind={exact}><button on:click={add} disabled={count > 1}>{count}</button><button on:click={draw}>Go</button><b>{owner} {query}</b>
<form on:submit={order}><input bind.blur={name}>{error(name)}<select bind={size}><option value="small">S</option></select><input type="number" bind={many}><input type="checkbox" bind={gift}><input type="checkbox" value="a" bind={tags}></form>
    ```
}
fn page(): string => Shop(owner: "Ann")
fn sent(call: string, inputs: map, fields: map, kept: map): string {
    component.send(call, inputs, fields, kept)
    let _ = page()
    return component.said()
}
"#;

#[test]
fn a_press_changes_only_the_fields_that_its_action_returns() {
    let p = Project::new("press");
    let printed = p.both(
        &(SHOP.to_owned()
            + r#"echo sent("add", {}, {}, {})
echo sent("add", {}, {}, {count: 4})
echo sent("drop", {id: 1}, {}, {})
echo sent("drop", {id: 2, why: "sold"}, {}, {gone: [1]})
echo sent("nothing", {}, {}, {count: 4})
echo sent("draw", {}, {query: "te", exact: "on"}, {})
echo sent("", {}, {}, {})
"#),
    );
    assert_eq!(
        printed,
        [
            // Each changed field is the JSON that the page keeps, "" for none.
            r#"{"count":"1"}"#,
            r#"{"count":"5"}"#,
            r#"{"gone":"[1]","query":"\"gone\""}"#,
            r#"{"gone":"[1,2]","query":"\"sold\""}"#,
            r#"{}"#,
            r#"{"query":"\"te\"","exact":"true"}"#,
            r#"{}"#,
        ]
    );
}

#[test]
fn a_form_is_read_by_the_types_of_its_action() {
    let p = Project::new("form");
    let printed = p.both(&(SHOP.to_owned()
        + r#"echo sent("order", {name: "Tea", size: "small", many: "", gift: "on", tags: ["a", "b"]}, {}, {})
echo sent("order", {name: "Tea", size: "large", many: "4", tags: "a"}, {}, {})
echo sent("order", {name: "T", size: "tiny", many: "x"}, {}, {})
echo sent("order", {name: "Closed", size: "small", many: "1"}, {}, {})
echo sent("order", {name: "Tea", size: "small", many: "1", owner: "Eve"}, {}, {})
echo sent("gone", {}, {}, {})
echo sent("add", {}, {count: "abc"}, {})
"#));
    assert_eq!(
        printed[..2],
        [
            r#"{"query":"\"Tea small null true a+b\""}"#,
            r#"{"query":"\"Tea large 4 false a\""}"#
        ]
    );
    let said: Vec<Value> = printed[2..]
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let wrong = ["many:KS_TYPE", "name:KS_REFINEMENT", "size:KS_ENUM"];
    assert_eq!(said[0]["paths"], json!(wrong), "{}", said[0]);
    assert_eq!(said[1]["refused"], "Forbidden");
    // An input or an action that does not exist.
    for refused in &said[2..4] {
        assert_eq!(refused["refused"], "Validation", "{refused}");
    }
    // No control of the page binds `count`, so nobody sets it.
    assert_eq!(said[4], json!({"count": "1"}));
}

/// The same as in any other form: an input left blank is no value.
#[test]
fn a_blank_input_is_null_only_where_its_type_allows_it() {
    let p = Project::new("blank");
    let source = r#"type Name with [string] { min: 2 }
component Form {
    note: string? = "old"
    kept: string = ""
    action save(name: Name, note: string?, count: int?, more?: string, words: list<string>, sizes: list<int>) {
        return {kept: "{note == null} {count == null} {more == null} {words->toJson()} {sizes->toJson()}"}
    }
    ```html
<input bind={note}><form on:submit={save}><input bind={name}><input bind={note}><input type="number" bind={count}><input bind={more}><input type="checkbox" value="a" bind={words}><input type="checkbox" value="1" bind={sizes}></form>
    ```
}
fn sent(call: string, inputs: map, fields: map): string {
    component.send(call, inputs, fields, {})
    let _: string = Form()
    return component.said()
}
"#;
    let printed = p.both(
        &(source.to_owned()
            + r#"echo sent("save", {name: "Tea", note: "", count: " ", more: "", words: ["a", "b"], sizes: "1"}, {})
echo sent("save", {name: "Tea", note: "x", count: "0", more: "y"}, {})
echo sent("save", {name: "", note: "", count: "", words: "a", sizes: ["1", ""]}, {})
echo sent("save", {note: "", count: ""}, {})
echo sent("", {}, {note: ""})
"#),
    );
    let said: Vec<Value> = printed
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let kept = |at: usize| said[at]["kept"].as_str().unwrap().replace('\\', "");
    assert_eq!(kept(0), r#""true true true ["a","b"] [1]""#);
    assert_eq!(kept(1), r#""false false false [] []""#);
    // A required one has a problem beside it, and so has a blank item of a list.
    let paths = |at: usize| said[at]["paths"].clone();
    assert_eq!(paths(2), json!(["name:KS_REFINEMENT", "sizes[1]:KS_TYPE"]));
    assert_eq!(paths(3), json!(["name:KS_FIELD"]));
    // The same for a field that the page itself changes.
    assert_eq!(said[4], json!({"note": "null"}));
}

#[test]
fn the_markup_carries_the_calls_and_kinds_that_the_library_writes() {
    let p = Project::new("markup");
    let printed = p.both(&(SHOP.to_owned()
        + "component.send(\"\", {}, {}, {count: 2, gone: [2]})\necho page()->replace(\"\\n\", \"\")\n"));
    let html = &printed[0];
    for part in [
        // Only what is on the page now, with the values that it chose.
        r#"<button data-call="drop {&quot;id&quot;:1}">Tea</button>"#,
        r#"name="_set.query" data-kind="text" data-value="&quot;&quot;" data-words="live 500ms address""#,
        r#"type="checkbox" name="_set.exact" data-kind="flag" data-value="false""#,
        r#"data-call="add" data-off>2</button>"#,
        r#"<button data-call="draw">Go</button>"#,
        r#"<input type="hidden" name="_call" value="order">"#,
        r#"name="name" data-kind="text" data-value="null" data-words="blur"><i>name</i>"#,
        r#"<option value="small" name="size" data-kind="option" data-value="null" data-choice="small">"#,
        r#"name="tags" data-kind="many" data-value="null" data-choice="a""#,
    ] {
        assert!(html.contains(part), "{part}\n{html}");
    }
    assert!(!html.contains("Milk"), "{html}");
}

/// Everything but `click`, `submit` and `bind` that an element may hold.
const BOARD: &str = r#"struct Card { id: int, name: string }
component Row {
    card: Card
    more: int = 0
    action add(times: int, note?: string) => {more: more + times}
    ```html
<li drag={card.id}><button on:click.limit.1s={add(1)}>{card.name}</button></li>
    ```
}
component Board {
    column: string
    changes: int = 0
    text: string = ""
    action place(item: int, at: int, column: string) => {changes: changes + 1}
    action find(value: string) => {text: value}
    action keys(key: string) => {text: key}
    action changed(times: int, why: string = "") => {changes: changes + times}
    action save(text: string) => {text: text}
    ```html
<ol on:sort.row={place(column: column)} on:done.Row.add={changed} on:done.Row.add.page={changed(times: 3)}>{Row(card: Card(id: 7, name: "Tea"))}</ol>
<input on:input.300ms={find} on:keydown.escape={draw} on:keydown.k.page={keys}>
<div on:drop.row={place(at: 0, column: "x")} on:every.5s={draw} drag.board={column}></div>
<form on:submit={save} on:input.1s={save} on:keydown.escape={draw}><input bind={text}></form>
    ```
}
"#;

#[test]
fn events_and_drags_reach_the_library_with_what_they_fill() {
    let p = Project::new("events");
    let page = p
        .both(&format!(
            "{BOARD}let a: string = Board(column: \"new\")\necho a\n"
        ))
        .join("\n");
    let page = page.replace("&quot;", "\"").replace(r#"\""#, "\"");
    for expected in [
        r#"data-on="[["sort","place {"at":null,"column":"new"}","item at","row"]]""#,
        r#"data-on="[["input.300ms","find","value","-"],["keydown.escape","draw","","-"],["keydown.k.page","keys","key","-"]]""#,
        // What the call gives itself, the event does not fill.
        r#"[["drop","place {"at":0,"column":"x"}","item","row"],["every.5s","draw","","-"]]"#,
        r#"data-drag="row" data-item="7""#,
        r#"data-drag="board" data-item=""new"""#,
        r#"data-call="add {"times":1}" data-words="limit.1s""#,
        r#"data-hears="Row|add|changed|times why|false""#,
        r#"data-hears="Row|add|changed {"times":3}|why|true""#,
        r#"data-files="0" data-save="input.1s""#,
        r#"data-on="[["keydown.escape","draw","","-"]]"><input"#,
    ] {
        assert!(page.contains(expected), "{expected} in {page}");
    }
}

#[test]
fn an_event_is_checked_against_the_library_the_action_and_the_component() {
    let p = Project::new("event-errors");
    let row = "struct Key { code: hidden string }\ncomponent Row {\n    n: int = 0\n    fn own() => {n: 2}\n    action add(times: int) => {n: times}\n    action some(item: int = 1) => {n: item}\n    action sign(code: hidden string, item: Key) => {n: 1}\n    ```html\n<b>{n}</b>\n    ```\n}\n";
    for (markup, code, at) in [
        ("<p on:hover={go}>x</p>", "KS_VIEW", "on:hover={go}"),
        (
            "<p on:keydown.shout={go}>x</p>",
            "KS_VIEW",
            "on:keydown.shout=",
        ),
        (
            "<p on:keydown.500ms={go}>x</p>",
            "KS_VIEW",
            "on:keydown.500ms=",
        ),
        ("<p on:every={go}>x</p>", "KS_VIEW", "on:every="),
        ("<p on:every.900ms={go}>x</p>", "KS_VIEW", "on:every.900ms="),
        (
            "<button on:click.limit={go}>x</button>",
            "KS_VIEW",
            "on:click.limit=",
        ),
        (
            "<p on:click.once={go}>x</p>",
            "KS_VIEW",
            "on:click.once={go}",
        ),
        ("<p on:drop.a.b={take}>x</p>", "KS_VIEW", "on:drop.a.b="),
        (
            "<p on:keydown={go} on:keydown={go}>x</p>",
            "KS_VIEW",
            "on:keydown={go}",
        ),
        ("<p on:keydown=\"go\">x</p>", "KS_VIEW", "on:keydown"),
        ("<p on:keydown={gone}>x</p>", "KS_NAME", "{gone}"),
        ("<p on:keydown={take}>x</p>", "KS_ARGUMENT", "take"),
        (
            "<svg on:keydown={go}></svg><svg><g on:keydown={go}/></svg>",
            "KS_VIEW",
            "on:keydown={go}",
        ),
        ("<form on:input={go}></form>", "KS_VIEW", "on:input={go}"),
        (
            "<form on:submit={go} on:input={take(1)}></form>",
            "KS_VIEW",
            "on:input={take(1)}",
        ),
        ("<p drag={n}></p><p drag={n}></p>", "KS_VIEW", "drag={n}"),
        ("<p drag.A={n}></p>", "KS_VIEW", "drag.A={n}"),
        ("<p drag={Row}></p>", "KS_SIGNATURE", "Row"),
        ("<p on:done.Row={go}></p>", "KS_VIEW", "on:done.Row={go}"),
        ("<p on:done.Row.own={go}></p>", "KS_NAME", "Row.own"),
        ("<p on:done.Lost.add={go}></p>", "KS_NAME", "Lost.add"),
        ("<p on:done.Row.add={take}></p>", "KS_ARGUMENT", "Row.add"),
        ("<p on:done.Row.some={take}></p>", "KS_ARGUMENT", "Row.some"),
        ("<p on:done.Row.sign={say}></p>", "KS_HIDDEN", "Row.sign"),
        ("<p on:done.Row.sign={take}></p>", "KS_HIDDEN", "Row.sign"),
        ("<p on:done.Row.add={tell}></p>", "KS_TYPE", "Row.add"),
        ("<p drag={key().code}></p>", "KS_HIDDEN", "key().code"),
    ] {
        let source = format!(
            "{row}fn key(): Key => {{code: \"x\"}}\ncomponent Card {{\n    n: int = 0\n    action go() => {{n: 1}}\n    action take(item: int) => {{n: item}}\n    action say(code?: string) => {{n: 1}}\n    action tell(times?: string) => {{n: 1}}\n    ```html\n{markup}\n    ```\n}}\n"
        );
        assert_eq!(p.refused(&source), (code.into(), at.into()), "{markup}");
    }
    let later =
        "component Card {\n    later: string = \"\"\n    ```html\n<b>{later}</b>\n    ```\n}\n";
    assert_eq!(p.refused(later).0, "KS_DUPLICATE");
}

/// All that it shows is read when it is drawn.
#[test]
fn a_component_needs_no_field() {
    let p = Project::new("no-field");
    let printed = p.both(
        "component Now {\n    action go() {}\n    ```html\n<button on:click={go}>x</button>\n    ```\n}\nlet state: Now = {}\nlet page: string = Now()\necho page->contains(\"go\")\necho Now.apply(state, Now.Action.go, {})->toJson()\n",
    );
    assert_eq!(printed.join("\n").trim(), "true\n{}");
}

/// Its text stands there until the library says that the part is due, and until
/// then nothing of it runs, not even its arguments.
#[test]
fn a_part_that_loads_later_runs_only_when_it_is_due() {
    let p = Project::new("later");
    let source = "component Sales {\n    year: int\n    ```html\n<b>{year}</b>\n    ```\n}\nfn slow(): int {\n    echo \"slow\"\n    return 2026\n}\nview Page() {\n    ```html\n{Sales(year: slow(), later: \"Wait\")}\n    ```\n}\n";
    let printed = p.both(&format!(
        "{source}let a: string = Page()\necho a\ncomponent.hold()\nlet b: string = Page()\necho b\n"
    ));
    let text: Vec<&str> = printed
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(text, ["slow", "<div><b>2026</b></div>", "<u>Wait</u>"]);
    let (code, at) = p.refused("view Other(year: int) {\n    ```html\n<b>{year}</b>\n    ```\n}\nview Page() {\n    ```html\n{Other(year: 1, later: \"Wait\")}\n    ```\n}\n");
    assert_eq!(
        (code.as_str(), at.as_str()),
        ("KS_ARGUMENT", "Other(year: 1, later: \"Wait\")")
    );
}

/// The library hears that a component is over, also when the page catches what
/// failed in it.
#[test]
fn a_component_that_fails_is_over_too() {
    let p = Project::new("over");
    let printed = p.both("fn at(n: int): int {\n    if n > 1 { throw Odd \"x\" }\n    return n\n}\ncomponent One {\n    n: int\n    ```html\n<b>{at(n)}</b>\n    ```\n}\nlet a: string = One(n: 0)\nlet b: string = One(n: 7) catch => One(n: 0)\necho a == b\necho component.over()\n");
    assert_eq!(printed, ["true", r#"["One","One","One"]"#]);
}

/// The IDs of its records tell a component from the others of its kind. They
/// reach the library, which never writes them.
#[test]
fn a_component_is_known_by_the_records_that_it_got() {
    let p = Project::new("records");
    let source = "struct Card { id: int, name: string }\nstruct Safe { id: hidden string, name: string }\ncomponent One {\n    card: Card\n    other: Card? = null\n    cards: list<Card> = []\n    ownerId: string = \"ann\"\n    name: string = \"x\"\n    safe: Safe\n    ```html\n<b>{card.name}</b>\n    ```\n}\n";
    let printed = p.both(&format!(
        "{source}let a: string = One(card: Card(id: 7, name: \"Tea\"), safe: Safe(id: \"s-9\", name: \"n\"))\necho component.records()\necho component.named(\"a\") == component.named(\"a\")\necho component.named(\"a\") == component.named(\"b\")\necho component.seal(\"a\", component.named(\"a\")) == null\n"
    ));
    assert_eq!(
        printed,
        [r#"[7,null,null,"ann",null,"s-9"]"#, "true", "false", "true"]
    );
}

#[test]
fn a_state_that_no_longer_fits_starts_again() {
    let p = Project::new("stale");
    let printed = p.both(&(SHOP.to_owned()
        + "component.send(\"\", {}, {}, {count: \"many\"})\nlet html = page()\necho html->contains(\">0</button>\")\n"));
    assert_eq!(printed, ["true"]);
}

/// `Shop(..)` draws. A literal is the state, and takes the defaults it leaves out.
#[test]
fn a_literal_is_a_state_with_its_defaults() {
    let p = Project::new("literal");
    let printed = p.both(&(SHOP.to_owned()
        + "let now: Shop = {owner: \"Ann\", count: 3}\nlet next = Shop.apply(now, Shop.Action.add, {})\necho \"{next.owner} {next.count} {next.gone.length} {next.exact}\"\n"));
    assert_eq!(printed, ["Ann 4 0 false"]);
}

// Filling a `{..}` default took it for the literal that left the field out, and
// filled it with the same default again until the stack ran out.
#[test]
fn a_component_starts_with_the_entries_it_names() {
    let p = Project::new("entries");
    let board = "struct Place { row: int }
export component Board {
    todos: list<string> = [\"tea\"]
    settings: map = {sort: \"name\"}
    place: Place = {row: 2}
    action add(todo: string) => {todos: todos->push(todo)}
    ```html
<button on:click={add(\"bread\")}>Add</button>
    ```
}
";
    let show = |name: &str| {
        format!(
            "let board: {name} = {{}}\necho \"{{board.todos}} {{board.settings}} {{board.place.row}}\"\n"
        )
    };
    let printed = p.both(&(board.to_owned() + &show("Board")));
    assert_eq!(printed, ["[tea] {sort: name} 2"]);
    p.put("cards.kscript", &format!("{IMPORTS}{board}"));
    let printed = p.both(&format!(
        "import \"./cards.kscript\" as cards\n{}",
        show("cards.Board")
    ));
    assert_eq!(printed, ["[tea] {sort: name} 2"]);
}

// A default is filled in wherever a field is left out, so what one means cannot
// depend on which literal the compiler came to first.
#[test]
fn a_default_is_the_same_in_any_order() {
    let p = Project::new("ordered");
    let declared = "struct Place { row: int, col: int = 7 }
export component Board {
    place: Place = {row: 2}
    places: list<Place> = [{row: 3}]
    action nop() => {}
    ```html
<button on:click={nop()}>{place}</button>
    ```
}
";
    let parts = [
        "let a: Board = {}\necho \"{a.place.col} {a.places[0].col}\"\n",
        "if 1 == 2 {\n    let b: Board = {}\n    echo \"{b.place}\"\n}\n",
        "fn unused(): Board {\n    let c: Board = {}\n    return c\n}\n",
        "fn page(): string => Board()\necho page()->contains(\"col: 7\")\n",
    ];
    for i in 0..24 {
        let mut left: Vec<_> = parts.to_vec();
        let order: String = [(i / 6, 4), (i / 2 % 3, 3), (i % 2, 2), (0, 1)]
            .iter()
            .map(|&(at, _)| left.remove(at))
            .collect();
        p.put("main.kscript", &format!("{IMPORTS}{declared}{order}"));
        if i == 0 {
            let (code, data) = p.run(&["lock", "main.kscript"]);
            assert_eq!(code, Some(0), "{data}");
        }
        let (code, data) = p.run(&["run", "main.kscript"]);
        assert_eq!(code, Some(0), "{order}\n{data}");
        let printed = data["result"]["output"].as_str().unwrap();
        let mut lines: Vec<_> = printed.lines().collect();
        lines.sort_unstable();
        assert_eq!(lines, ["7 7", "true"], "{order}");
    }
}

fn holds(name: &str, fields: &str) -> String {
    format!(
        "export component {name} {{\n    {fields}\n    action nop() => {{}}\n    ```html\n<button on:click={{nop()}}>x</button>\n    ```\n}}\n"
    )
}

#[test]
fn a_default_that_leads_back_to_itself_is_named() {
    let p = Project::new("circle");
    let used = "let b: Board = {}\necho \"{b}\"\n";
    let one = |field: &str| holds("Board", field) + used;
    let two = holds("Board", "other: Side? = {name: \"a\"}")
        + &holds(
            "Side",
            "name: string = \"s\"\n    back: Board? = {other: null}\n    next: Board? = {}",
        );
    for (source, at) in [
        (
            one("kid: Board? = {title: \"leaf\"}\n    title: string = \"t\""),
            "{title: \"leaf\"}",
        ),
        (
            one("kids: list<Board> = [{title: \"leaf\"}]\n    title: string = \"t\""),
            "[{title: \"leaf\"}]",
        ),
        // The literal can be behind a branch.
        (
            one(
                "kids: list<Board> = [true ? {title: \"leaf\"} : {title: \"other\"}]\n    title: string = \"t\"",
            ),
            "[true ? {title: \"leaf\"} : {title: \"other\"}]",
        ),
        (
            one("kids: list<Board> = [null ?? {title: \"leaf\"}]\n    title: string = \"t\""),
            "[null ?? {title: \"leaf\"}]",
        ),
        (
            holds(
                "Board",
                "kids: list<Board> = [true ? {title: \"leaf\"} : {title: \"other\"}]\n    title: string = \"t\"",
            ),
            "[true ? {title: \"leaf\"} : {title: \"other\"}]",
        ),
        // Nothing has to use the component.
        (
            holds(
                "Board",
                "kid: Board? = {title: \"leaf\"}\n    title: string = \"t\"",
            ),
            "{title: \"leaf\"}",
        ),
        (
            holds("Board", "other: Side? = {name: \"a\"}")
                + &holds(
                    "Side",
                    "name: string = \"s\"\n    back: Board? = {}\n    all: list<Board> = [{}]",
                ),
            "{name: \"a\"}",
        ),
    ] {
        let (code, text) = p.refused(&source);
        assert_eq!(
            (code.as_str(), text.as_str()),
            ("KS_DEFAULT", at),
            "{source}"
        );
    }
    // One behind something worked out is met where it is built.
    for field in [
        "kids: list<int> = [count({title: \"leaf\"})]",
        "kids: map = {a: {b: count({title: \"leaf\"})}}",
        "kids: list<string> = [\"n{count({title: \"leaf\"})}\"]",
        "kids: list<int> = [1 + [count({title: \"leaf\"})][0]]",
        "kids: map = {a: Side(kid: {title: \"leaf\"})}",
    ] {
        let asked = holds("Board", &format!("{field}\n    title: string = \"t\""))
            + "struct Side { kid: Board? = null }\nfn count(b: Board): int => 1\n";
        // Used or not: the component's own function fills it in.
        for source in [asked.clone() + used, asked.clone() + "echo \"ran\"\n"] {
            let (code, _) = p.refused(&source);
            assert_eq!(code, "KS_DEFAULT", "{source}");
        }
    }
    // Naming the field that goes back ends the circle.
    let printed = p.both(&(two.replace("next: Board? = {}", "next: Board? = null") + used));
    assert_eq!(printed.len(), 1);
    p.put(
        "cards.kscript",
        &format!(
            "{IMPORTS}{}",
            holds(
                "Board",
                "kid: Board? = {title: \"leaf\"}\n    title: string = \"t\""
            )
        ),
    );
    p.put(
        "main.kscript",
        &format!("{IMPORTS}import \"./cards.kscript\" as cards\nlet b: cards.Board = {{}}\n"),
    );
    let (code, data) = p.run(&["check", "main.kscript"]);
    assert_eq!(code, Some(3), "{data}");
    // The file that wrote the default is named, not the one that used it.
    let told = &data["diagnostics"][0];
    assert_eq!(told["code"], "KS_DEFAULT", "{data}");
    assert!(
        told["file"].as_str().unwrap().ends_with("cards.kscript"),
        "{data}"
    );
}

#[test]
fn defaults_that_fill_defaults_end() {
    let p = Project::new("nested");
    // `C0` holds a `C1`, which holds a `C2`, and so on to a last one.
    let chain = |levels: usize, fields: usize| {
        let mut source = holds(&format!("C{levels}"), "n: int = 1");
        for i in (0..levels).rev() {
            let held: String = (0..fields)
                .map(|f| format!("kid{f}: C{}? = {{n: 2}}\n    ", i + 1))
                .collect();
            source += &holds(&format!("C{i}"), &(held + "n: int = 1"));
        }
        source + "let c: C0 = {}\necho \"{c.n}\"\n"
    };
    assert_eq!(p.both(&chain(8, 2)), ["1"]);
    assert_eq!(p.both(&chain(31, 1)), ["1"]);
    // A chain near the longest that compiles, which the stack has to hold. A
    // value this deep is past what a run holds.
    p.put("main.kscript", &format!("{IMPORTS}{}", chain(47, 1)));
    let (code, data) = p.run(&["lock", "main.kscript"]);
    assert_eq!(code, Some(0), "{data}");
    // Too long a chain, too many fields in one that is short enough, and a
    // short chain whose literals are deep.
    let mut deep = holds("C31", "up: C31? = null\n    n: int = 1");
    for i in (0..31).rev() {
        let next = i + 1;
        let lit = "{up: ".repeat(10) + "{n: 2}" + &"}".repeat(10);
        deep += &holds(
            &format!("C{i}"),
            &format!("up: C{i}? = null\n    kid: C{next}? = {lit}\n    n: int = 1"),
        );
    }
    deep += "let c: C0 = {}\n";
    // Calls take the most stack, and a chain can go through them.
    let mut calls = String::from("fn id(n: int): int => n\n") + &holds("C8", "n: int = 1");
    for i in (0..8).rev() {
        let next = i + 1;
        let lit = "id(".repeat(20) + &format!("f{next}({{}})") + &")".repeat(20);
        calls += &format!("fn f{next}(c: C{next}): int => c.n\n");
        calls += &holds(
            &format!("C{i}"),
            &format!("k: list<int> = [{lit}]\n    n: int = 1"),
        );
    }
    calls += "let c: C0 = {}\n";
    for source in [chain(100, 1), chain(24, 2), deep, calls] {
        let (code, _) = p.refused(&source);
        assert_eq!(code, "KS_LIMIT", "{source}");
    }
}

// Names in a default are bound where the component is built, so nothing may
// build it where it is only declared. Every line here ran on 0.17.0.
#[test]
fn a_default_with_names_in_it_still_runs() {
    let p = Project::new("named");
    let fields = "calls: list<any> = [{a: three()}]
    ahead: map = {a: after()}
    named: map = {a: LIMIT, b: Color.red}
    place: map = {a: Place(row: 1)}
    places: list<Place> = [Place(row: 1), {row: 2}]
    held: map = {a: Other()}
    worked: map = {a: 1 + 2, b: true ? 1 : 2, c: \"x\"->upper(), d: \"n{LIMIT}\"}
    asked: list<int> = [rowOf({row: 9})]";
    let shown = "{calls} {ahead} {named} {place} {places} {held.length} {worked} {asked}";
    let source = format!(
        "struct Place {{ row: int, col: int = 7 }}
enum Color {{ red, blue }}
const LIMIT = 4
fn three(): int => 3
{}{}{}fn after(): int => 5
fn rowOf(p: Place): int => p.row + p.col
fn page(): string => Board()
let drawn = page()
echo drawn->contains(\"a: 5\") and drawn->contains(\"b: red\") and drawn->contains(\"row: 1, col: 7\")
",
        holds("Other", "title: string = \"t\""),
        holds("Board", fields).replace(">x</button>", &format!(">{shown}</button>")),
        holds("Unused", fields),
    );
    assert_eq!(p.both(&source), ["true"]);
}

#[test]
fn a_control_and_a_call_are_checked_against_the_action() {
    let p = Project::new("checked");
    for (from, to, code, at) in [
        // A control that cannot send what its input takes.
        (
            "<input type=\"checkbox\" bind={gift}>",
            "<input bind={gift}>",
            "KS_TYPE",
            "gift",
        ),
        (
            "<input bind.blur={name}>",
            "<input type=\"checkbox\" bind={name}>",
            "KS_TYPE",
            "name",
        ),
        (
            "<input bind.blur={name}>",
            "<input type=\"file\" bind={name}>",
            "KS_TYPE",
            "name",
        ),
        (
            "<input type=\"checkbox\" value=\"a\" bind={tags}>",
            "<input bind={tags}>",
            "KS_TYPE",
            "tags",
        ),
        (
            "<input type=\"number\" bind={many}>",
            "<input type=\"checkbox\" value=\"1\" bind={many}>",
            "KS_TYPE",
            "many",
        ),
        (
            "<input type=\"checkbox\" bind={exact}>",
            "<input bind={exact}>",
            "KS_TYPE",
            "exact",
        ),
        // A call with the wrong values.
        ("drop(row.id)", "drop(row.name)", "KS_TYPE", "row.name"),
        ("drop(row.id)", "drop(row)", "KS_TYPE", "row"),
        ("drop(row.id)", "drop()", "KS_ARGUMENT", "drop()"),
        (
            "drop(row.id)",
            "drop(row.id, id: 2)",
            "KS_ARGUMENT",
            "id: 2",
        ),
        (
            "drop(row.id)",
            "drop(row.id, much: 2)",
            "KS_ARGUMENT",
            "much: 2",
        ),
        ("drop(row.id)", "add(1)", "KS_ARGUMENT", "1"),
        ("<input bind.blur={name}>", "", "KS_ARGUMENT", "order"),
        (
            "on:submit={order}",
            "on:submit={order(\"Tea\")}",
            "KS_ARGUMENT",
            "\"Tea\"",
        ),
        // Words that the library does not know, and fields that are no state.
        ("bind.live.500ms", "bind.soon", "KS_VIEW", "bind.soon="),
        (
            "bind.blur={name}>{error(name)}",
            "bind.blur={name}>{error(nope)}",
            "KS_NAME",
            "(nope)",
        ),
        ("bind={exact}", "bind={rows}", "KS_VIEW", "{rows}"),
    ] {
        let source = SHOP.replacen(from, to, 1);
        assert_ne!(source, SHOP, "{from}");
        assert_eq!(p.refused(&source), (code.into(), at.into()), "{to}");
    }
}

#[test]
fn what_a_visitor_may_not_see_never_travels() {
    let p = Project::new("secret");
    for field in ["hidden string", "Card", "Open"] {
        let types = "struct Card {\n    name: string\n    pin?: private string\n}\nstruct Open { note: hidden string }\n";
        let source = format!(
            "{types}component Safe {{\n    held: {field}\n    action set() => {{held: held}}\n    ```html\n<button on:click={{set}}>x</button>\n    ```\n}}\n"
        );
        assert_eq!(p.refused(&source).0, "KS_HIDDEN", "{field}");
    }
    // The list names the type of its items without the mark. A `private set`
    // field does not come back from data.
    for (held, code) in [("list<Pin>", "KS_HIDDEN"), ("Seat", "KS_PRIVATE")] {
        let types = "type Pin with [string] { hidden: true }\nstruct Seat { number: private set int = 4 }\n";
        let source = format!(
            "{types}component Safe {{\n    held: {held}\n    action set() => {{held: held}}\n    ```html\n<button on:click={{set}}>x</button>\n    ```\n}}\n"
        );
        assert_eq!(p.refused(&source).0, code, "{held}");
    }
    // The page may pass one in, as long as nothing changes it.
    let kept = "component Safe {\n    pin: hidden string\n    n: int = 0\n    action add() => {n: n + 1}\n    ```html\n<button on:click={add}>{n}</button>\n    ```\n}\ncomponent.send(\"add\", {}, {}, {})\nlet html: string = Safe(pin: \"4711\")\necho \"{html} {component.said()}\"\n";
    let printed = p.both(kept);
    assert!(printed[0].ends_with(r#" {"n":"1"}"#), "{printed:?}");
    assert!(!printed[0].contains("4711"), "{printed:?}");
}

/// A page keeps what a control outside a form holds, and a visitor can read it.
#[test]
fn what_is_typed_in_secret_is_not_written_back() {
    let p = Project::new("typed");
    let source = |view: &str| {
        format!(
            "type Pin with [string] {{ hidden: true }}\ncomponent Door {{\n    code: string = \"\"\n    action enter(pin: Pin, why: hidden string, name: string) => {{code: name}}\n    ```html\n{view}\n    ```\n}}\n"
        )
    };
    let outside = source("<input type=\"password\" bind={code}>");
    assert_eq!(p.refused(&outside), ("KS_VIEW".into(), "code".into()));
    let form = "<form on:submit={enter}><input bind={pin}><textarea bind={why}></textarea><input bind={name}></form>";
    let printed = p.both(&(source(form) + "echo Door()\n"));
    let html = printed.join("");
    assert_eq!(html.matches("data-kind=\"secret\"").count(), 2, "{html}");
    assert_eq!(html.matches("data-kind=\"text\"").count(), 1, "{html}");
}

/// What an action reads names the record that it changes. The library signs it,
/// so that a press does not reach the record that took its place.
#[test]
fn the_library_gets_what_the_page_passed_in_and_an_action_reads() {
    let p = Project::new("passed");
    let types = "struct Tag {\n    id: int\n    note: hidden string\n    fn shown(): int => 1\n}\nstruct Deep { tag: Tag, open: bool }\nstruct Row {\n    id: int\n    likes: int\n    fn price(): int => 2\n}\n";
    let component = |action: &str| {
        format!(
            "component One {{\n    row: Row\n    other: Row?\n    tag: Tag\n    tags: list<Tag>\n    deep: Deep\n    key: string\n    seen: int\n    n: int = 0\n    {action}\n    ```html\n<button on:click={{go}}>{{seen}}</button>\n    ```\n}}\n"
        )
    };
    let shown = "let row: Row = {id: 7, likes: 3}\nlet tag: Tag = {id: 9, note: \"4711\"}\nlet html: string = One(row: row, other: null, tag: tag, tags: [tag], deep: {tag: tag, open: true}, key: \"k\", seen: 5)\necho component.passed()\n";
    for (action, given) in [
        ("action go() => {n: 1}", json!({})),
        (
            "action go() => {n: row.id + n}",
            json!({"row.id": 7, "n": 0}),
        ),
        // All of what is used as a whole.
        (
            "action go() => {n: \"{row}\".length}",
            json!({"row": {"id": 7, "likes": 3}}),
        ),
        (
            "action go() => {n: row->price()}",
            json!({"row": {"id": 7, "likes": 3}}),
        ),
        (
            "action go() => {n: other?.id ?? 0}",
            json!({"other.id": null}),
        ),
        // A whole value that stays on the server is named by its ID.
        (
            "action go() => {n: \"{tag->shown()}\".length}",
            json!({"tag": {"id": 9}}),
        ),
        (
            "action go() => {n: tags->map(fn(t) => t->shown()).length}",
            json!({"tags": [9]}),
        ),
        // Of a longer path, only where it ends.
        ("action go() => {n: deep.tag.id}", json!({"deep.tag.id": 9})),
        (
            "action go() => {n: deep.tag.id + deep.tag->shown()}",
            json!({"deep.tag": {"id": 9}}),
        ),
        // An input of the same name is not the field. A hidden value can name
        // the record too, and only the signature takes it.
        (
            "action go(key: string = \"\") => {n: key.length}",
            json!({}),
        ),
        (
            "action go() => {n: tag.id + tag.note->reveal().length}",
            json!({"tag.id": 9, "tag.note": "4711"}),
        ),
    ] {
        let printed = p.both(&format!("{types}{}{shown}", component(action)));
        let passed: Value = serde_json::from_str(&printed[0]).unwrap();
        assert_eq!(passed["given"], given, "{action}");
    }
}

/// A model that is not exposed is named by its ID too.
#[test]
fn a_press_on_a_model_is_bound_to_its_id() {
    let p = Project::new("model");
    p.put(
        "orm.kscript",
        r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export fn block(name: string, table: string = "t", exposed: bool = false): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
"#,
    );
    for exposed in ["", "(exposed)"] {
        let source = format!(
            "import \"./orm.kscript\" as orm\norm Post{exposed} {{ id: int, title: string }}\nfn drop(post: Post): string => \"dropped {{post.id}}\"\ncomponent One {{\n    post: Post\n    posts: list<Post>\n    done: string = \"\"\n    action go() => {{done: drop(post) + \"{{posts.length}}\"}}\n    ```html\n<button on:click={{go}}>x</button>\n    ```\n}}\nlet post: Post = {{id: 7, title: \"a\"}}\nlet html: string = One(post: post, posts: [post])\necho component.passed()\n"
        );
        let printed = p.both(&source);
        let passed: Value = serde_json::from_str(&printed[0]).unwrap();
        assert_eq!(passed["given"]["post"], json!({"id": 7}), "{exposed}");
    }
}

/// Another package may declare a component. It may not say what was pressed or
/// what a page keeps, which would sign a state that no visitor reached.
#[test]
fn another_package_draws_components_but_does_not_steer_them() {
    let p = Project::new("steer");
    let card = "import \"kscript/component\" as component\nimport \"kscript/view\" as view\nexport component Card {\n    n: int = 0\n    action done() => {n: n + 1}\n    ```html\n<button on:click={done}>{n}</button>\n    ```\n}\n";
    fs::create_dir_all(p.0.join("widgets/src")).unwrap();
    let shared = json!({"kscript/view": {"shared": true}, "kscript/component": {"shared": true}});
    p.put(
        "widgets/kscript.json",
        &json!({"schemaVersion": 1, "name": "acme/widgets", "kind": "library", "version": "1.0.0",
            "exports": {".": "src/index.kscript"}, "dependencies": shared, "capabilities": []})
        .to_string(),
    );
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    manifest["dependencies"]["acme/widgets"] = json!({"path": "widgets"});
    p.put("kscript.json", &manifest.to_string());
    let own = "import \"acme/widgets\" as widgets\ncomponent Card {\n    n: int = 0\n    action done() => {n: n + 1}\n    ```html\n<button on:click={done}>{n}</button>\n    ```\n}\n";
    p.put("widgets/src/index.kscript", card);
    let printed = p.both(&format!(
        "{own}component.send(\"done\", {{}}, {{}}, {{}})\nlet a: string = widgets.Card()\necho component.said()\necho component.passed()\nlet b: string = Card()\necho component.passed()\n"
    ));
    assert_eq!(printed[0], r#"{"n":"1"}"#);
    // Two of one name and shape are still two.
    let version = |line: &str| serde_json::from_str::<Value>(line).unwrap()["version"].clone();
    assert_ne!(version(&printed[1]), version(&printed[2]));
    for (body, named) in [
        ("component.send(\"done\", {}, {}, {})", ""),
        ("send(\"done\", {}, {}, {})", " { send }"),
        ("[\"a\"]->map(component.passed)", ""),
        ("let f = component.send\n f(\"done\", {}, {}, {})", ""),
    ] {
        let card = card.replacen("as component", &format!("as component{named}"), 1);
        p.put(
            "widgets/src/index.kscript",
            &format!("{card}export fn act() {{ {body} }}\n"),
        );
        assert_eq!(p.refused(own).0, "KS_GRANT", "{body}");
    }
}

/// `kscript/http` holds the wider policy of a live page and the one script that
/// a program sends. Only `kscript/routes` knows when a page needs them.
#[test]
fn only_routes_sends_a_live_page_or_its_script() {
    let p = Project::new("policy");
    let http = "export fn respondLive(body: string): string => body\nexport fn respondScript(body: string): string => body\nexport fn respond(body: string): string => respondLive(body)\n";
    let routes = "import \"kscript/http\" as http\nexport fn page(): string => http.respondLive(\"page\") + http.respondScript(\" and script\")\n";
    // The names stay free for any other package.
    let pages = "import \"kscript/http\" as http\nexport fn respondLive(): string => http.respond(\"own\")\n";
    let mut dependencies = json!({});
    for (name, folder, source) in [
        ("kscript/http", "http", http),
        ("kscript/routes", "routes", routes),
        ("acme/pages", "pages", pages),
    ] {
        fs::create_dir_all(p.0.join(folder).join("src")).unwrap();
        let shared = if folder == "http" {
            json!({})
        } else {
            json!({"kscript/http": {"shared": true}})
        };
        let manifest = json!({"schemaVersion": 1, "name": name, "kind": "library", "version": "0.1.0",
            "exports": {".": "src/index.kscript"}, "dependencies": shared, "capabilities": []});
        p.put(&format!("{folder}/kscript.json"), &manifest.to_string());
        p.put(&format!("{folder}/src/index.kscript"), source);
        dependencies[name] = json!({"path": folder});
    }
    dependencies["kscript/component"] = json!({"path": "component"});
    dependencies["kscript/view"] = json!({"path": "view"});
    let manifest =
        json!({"schemaVersion": 1, "main": "main.kscript", "dependencies": dependencies});
    p.put("kscript.json", &manifest.to_string());
    let own = "import \"kscript/http\" as http\nimport \"kscript/routes\" as routes\nimport \"acme/pages\" as pages\n";
    let used = format!("{own}echo routes.page()\necho pages.respondLive()\n");
    assert_eq!(p.both(&used), ["page and script", "own"]);
    for name in ["respondLive", "respondScript"] {
        for body in [
            format!("echo http.{name}(\"x\")"),
            format!("let send = http.{name}\necho send(\"x\")"),
            format!("echo [\"x\"]->map(http.{name})"),
        ] {
            assert_eq!(p.refused(&format!("{own}{body}\n")).0, "KS_GRANT", "{body}");
            let act = format!("{pages}export fn act() {{\n{body}\n}}\n");
            p.put("pages/src/index.kscript", &act);
            assert_eq!(p.refused(&used).0, "KS_GRANT", "{body}");
            p.put("pages/src/index.kscript", pages);
        }
    }
}

/// Any library can bring a package called `kscript/routes`. Only the one that
/// the application itself names has the rights of that name.
#[test]
fn a_routes_package_that_a_library_brings_sends_and_steers_nothing() {
    let p = Project::new("brought");
    let http = "export fn respondLive(body: string): string => body\nexport fn respondScript(body: string): string => body\n";
    let bodies = [
        "import \"kscript/http\" as http\nexport fn page(): string => http.respondLive(\"x\")\n",
        "import \"kscript/http\" as http\nexport fn page(): string => http.respondScript(\"x\")\n",
        "import \"kscript/component\" as component\nexport fn page() { component.send(\"done\", {}, {}, {}) }\n",
    ];
    let pages = "import \"kscript/routes\" as routes\nexport fn page() { let _ = routes.page() }\n";
    let shared = json!({"kscript/http": {"shared": true}, "kscript/component": {"shared": true}});
    for (name, folder, source, dependencies) in [
        ("kscript/http", "http", http, json!({})),
        ("kscript/routes", "pages/routes", bodies[0], shared),
        (
            "acme/pages",
            "pages",
            pages,
            json!({"kscript/routes": {"path": "routes"}}),
        ),
    ] {
        fs::create_dir_all(p.0.join(folder).join("src")).unwrap();
        let manifest = json!({"schemaVersion": 1, "name": name, "kind": "library", "version": "0.1.0",
            "exports": {".": "src/index.kscript"}, "dependencies": dependencies, "capabilities": []});
        p.put(&format!("{folder}/kscript.json"), &manifest.to_string());
        p.put(&format!("{folder}/src/index.kscript"), source);
    }
    let project = |routes: bool| {
        let mut dependencies = json!({"kscript/component": {"path": "component"}, "kscript/view": {"path": "view"},
            "kscript/http": {"path": "http"}, "acme/pages": {"path": "pages"}});
        if routes {
            dependencies["kscript/routes"] = json!({"path": "pages/routes"});
        }
        let manifest =
            json!({"schemaVersion": 1, "main": "main.kscript", "dependencies": dependencies});
        p.put("kscript.json", &manifest.to_string());
    };
    let used = "import \"acme/pages\" as pages\npages.page()\n";
    for body in bodies {
        p.put("pages/routes/src/index.kscript", body);
        project(false);
        assert_eq!(p.refused(used).0, "KS_GRANT", "{body}");
        // The application names that very folder.
        project(true);
        p.both(used);
    }
}

#[test]
fn only_the_component_package_signs_and_keeps_notes() {
    let p = Project::new("host");
    let printed = p.both(
        r#"let stamp = component.seal("a", null) ?? ""
echo component.seal("a", stamp) != null
echo component.seal("b", stamp) != null
echo component.seal("a", stamp + "0") != null
echo component.seal("a", "") != null
"#,
    );
    assert_eq!(printed, ["true", "false", "false", "false"]);
    for call in ["hostNote(\"press\", null)", "hostSeal(\"a\", null, 60)"] {
        assert_eq!(p.refused(&format!("let taken = {call}\n")).0, "KS_CALL");
        p.put(
            "view/src/index.kscript",
            &format!("{VIEW}export fn taken(): any => {call}\n"),
        );
        assert_eq!(p.refused("echo 1\n").0, "KS_CALL", "{call}");
        p.put("view/src/index.kscript", VIEW);
    }
}

/// One process, one key. A short one is no key, so nothing starts with it.
#[test]
fn a_short_secret_stops_the_program_and_a_shared_one_lets_two_processes_agree() {
    let p = Project::new("key");
    p.put(
        "main.kscript",
        &format!("{IMPORTS}let stamp = component.seal(\"a\", null) ?? \"\"\necho component.seal(\"a\", \"STAMP\") != null\necho stamp\n"),
    );
    let run = |secret: Option<&str>, stamp: &str| {
        let source = fs::read_to_string(p.0.join("main.kscript")).unwrap();
        p.put("again.kscript", &source.replace("STAMP", stamp));
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(&p.0)
            .env_remove("KSCRIPT_ENV")
            .env_remove("KSCRIPT_SECRET");
        command.envs(secret.map(|secret| ("KSCRIPT_SECRET", secret)));
        let output = command.args(["run", "again.kscript"]).output().unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let lines = |data: Value| -> Vec<String> {
        let output = data["result"]["output"]
            .as_str()
            .unwrap_or_else(|| panic!("{data}"));
        output.lines().map(str::to_owned).collect()
    };
    assert_eq!(
        run(Some("short"), "")["diagnostics"][0]["code"],
        "KS_SECRET"
    );
    let shared = "k".repeat(32);
    let stamp = lines(run(Some(&shared), "")).remove(1);
    assert_eq!(lines(run(Some(&shared), &stamp))[0], "true");
    assert_eq!(lines(run(Some(&"q".repeat(32)), &stamp))[0], "false");
    // Each start makes its own key.
    assert_eq!(lines(run(None, &stamp))[0], "false");
}
