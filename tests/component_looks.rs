//! `look ui => …` draws a component for the library imported as `ui`. The
//! library opts in with `look(value)`. Needs no view library.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const COMPONENT: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Comp { members: int }
export fn block(name: string): Comp => {members: 0}
export fn field(self: Comp, name: string, type: FieldType): Comp => self
export fn member(self: Comp, name: string): Comp => {members: self.members + 1}
"#;

const VIEW: &str = r#"
export sealed type Html with [string] {}
export fn escapeValue(value: any): string => "{value}"
export fn control(action: string): string => 'value="' + action + '"'
"#;

/// A window library: an element is data and a handler returns the next state.
const UI: &str = r#"
export struct Element { label: string, press?: function, change?: function }
export fn button(label: string, press: fn(): any): Element => Element(label: label, press: press)
export fn slider(label: string, change: fn(int): any): Element => Element(label: label, change: change)
export fn look(value: Element): Element => value
export fn window<T>(state: T, view: fn(T): Element): T {
    let press = view(state).press
    return press == null ? state : press()
}
"#;

/// A terminal library cleans what it is given.
const TERMINAL: &str = r#"
export fn look(value: string): string => value->replace("\t", " ")
export fn plain(value: string): string => value
"#;

const CARD: &str = "import './component.kscript' as component\nimport './view.kscript' as view\nimport './ui.kscript' as ui\nimport './terminal.kscript' as terminal\n\ncomponent Card {\n    title: string\n    count: int = 0\n    computed line(): string => \"{title}: {count}\"\n    action up() => {count: count + 1}\n    action add(by: int) => {count: count + by}\n    fn clear() => {count: 0}\n    ```html\n<p>{title}</p><button on={up}>+</button>\n```\n    look ui => count < 9 ? ui.button(line(), up) : ui.slider(line(), add)\n    look terminal {\n        if count == 0 => return \"{title}\\tis new\"\n        return line()\n    }\n}\n";

const STATE: &str = "let s: Card = {title: \"Tea\", count: 1}\n";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-looks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        for (file, source) in [
            ("component", COMPONENT),
            ("view", VIEW),
            ("ui", UI),
            ("terminal", TERMINAL),
        ] {
            fs::write(p.0.join(format!("{file}.kscript")), source).unwrap();
        }
        p
    }
    fn put(&self, source: &str) {
        fs::write(self.0.join("main.kscript"), source).unwrap();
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
    fn ok(&self, args: &[&str]) -> Value {
        let (code, mut data) = self.run(args);
        assert_eq!(code, Some(0), "{data}");
        data["result"].take()
    }
    /// The code of the first diagnostic and the text it points at.
    fn refused(&self, source: &str) -> (String, String) {
        self.put(source);
        let (status, data) = self.run(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{source}\n{data}");
        let d = &data["diagnostics"][0];
        let at = |key: &str| d[key].as_u64().unwrap() as usize;
        let text = source[at("start")..at("end")].to_owned();
        (d["code"].as_str().unwrap().to_owned(), text)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const APP: &str = "let next = ui.window(s, Card.ui)\necho next.count\necho Card.ui(next).label\nlet slide = Card.ui({title: \"Tea\", count: 9}).change\nif slide != null { let moved: Card = slide(4)\necho moved.count }\necho Card.terminal(next)\necho Card.terminal({title: \"Tea\", count: 0})\necho Card.view(next)\n";

const EXPECTED: &str =
    "2\nTea: 2\n13\nTea: 2\nTea is new\n<p>Tea</p><button value=\"up\">+</button>";

#[test]
fn one_component_draws_on_each_surface_with_the_same_actions_on_both_backends() {
    let p = Project::new("parity");
    p.put(&format!("{CARD}{STATE}{APP}"));
    p.ok(&["lock", "main.kscript"]);
    assert_eq!(
        p.ok(&["run", "main.kscript", "--locked"])["output"],
        EXPECTED
    );
    let exe = format!("looks{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    p.ok(&["build", "main.kscript", "--out", &exe, mode, "--locked"]);
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{EXPECTED}\n").as_bytes());
}

#[test]
fn a_component_may_have_only_looks() {
    let p = Project::new("only");
    let from = CARD.find("    ```html").unwrap();
    let to = CARD.find("    look ui").unwrap();
    let card = format!("{}{}", &CARD[..from], &CARD[to..])
        .replace("import './view.kscript' as view\n", "");
    p.put(&format!("{card}{STATE}echo Card.ui(s).label\n"));
    assert_eq!(p.ok(&["run", "main.kscript"])["output"], "Tea: 1");
}

#[test]
fn another_file_draws_an_exported_component() {
    let p = Project::new("export");
    let cards = CARD.replace("component Card {", "export component Card {");
    fs::write(p.0.join("cards.kscript"), &cards).unwrap();
    let head = "import './cards.kscript' as cards\nimport './ui.kscript' as ui\n";
    let state = "let s: cards.Card = {title: \"Tea\", count: 1}\n";
    p.put(&format!(
        "{head}{state}echo ui.window(s, cards.Card.ui).count\necho cards.Card.terminal(s)\n"
    ));
    assert_eq!(p.ok(&["run", "main.kscript"])["output"], "2\nTea: 1");
    // One that is not exported stays in its file.
    fs::write(p.0.join("cards.kscript"), CARD).unwrap();
    let (code, _) = p.refused(&format!("{head}echo cards.Card.ui({{}})\n"));
    assert_eq!(code, "KS_PRIVATE");
}

#[test]
fn a_look_is_checked_where_it_is_written() {
    let p = Project::new("checks");
    let case = |from: &str, to: &str| {
        assert!(CARD.contains(from), "{from}");
        p.refused(&CARD.replacen(from, to, 1))
    };
    let ui = "look ui => count < 9 ? ui.button(line(), up) : ui.slider(line(), add)";
    // What the library draws is its own type.
    assert_eq!(case(ui, "look ui => \"text\"").0, "KS_TYPE");
    // A handler is an action or a method of this component.
    assert_eq!(case(ui, "look ui => ui.button(title, down)").0, "KS_NAME");
    // The name is that of an imported library, and it draws components.
    assert_eq!(
        case("look ui =>", "look window =>"),
        ("KS_IMPORT".into(), "window".into())
    );
    assert_eq!(
        case(ui, "look view => title"),
        ("KS_SIGNATURE".into(), "view".into())
    );
    // One look for each library, and no member hides it.
    assert_eq!(case("look terminal {", "look ui {").0, "KS_DUPLICATE");
    assert_eq!(
        case("title: string", "title: string\n    ui: int").0,
        "KS_DUPLICATE"
    );
    assert_eq!(case("fn clear()", "fn ui()").0, "KS_DUPLICATE");
    // `Card.Field` is the component's own type.
    let own = CARD
        .replace("' as ui\n", "' as Field\n")
        .replace("look ui", "look Field")
        .replace("ui.button", "Field.button")
        .replace("ui.slider", "Field.slider");
    assert_eq!(p.refused(&own), ("KS_DUPLICATE".into(), "Field".into()));
}

#[test]
fn a_member_a_look_cannot_name_is_refused_at_its_name() {
    let p = Project::new("members");
    let card = CARD.replace("ui.kscript' as ui", "ui.kscript' as ui { button }");
    for (member, name) in [
        ("action terminal() => {count: 0}", "terminal"),
        ("computed terminal(): string => title", "terminal"),
        ("action button() => {count: 0}", "button"),
        ("computed button(): string => title", "button"),
        ("fn this() => {count: 0}", "this"),
    ] {
        let source = card.replace("    action up()", &format!("    {member}\n    action up()"));
        // Only the `ui` look is left, so the name is no look's own.
        let source = format!(
            "{}}}\n",
            &source[..source.find("    look terminal").unwrap()]
        );
        let expected = ("KS_DUPLICATE".to_owned(), name.to_owned());
        assert_eq!(p.refused(&source), expected, "{member}");
    }
    // A method with a type parameter is no handler, so it hides nothing.
    let generic = "    fn component<T>(by: T) => {count: 0}\n    action up()";
    p.put(&CARD.replace("    action up()", generic));
    p.ok(&["check", "main.kscript"]);
}

#[test]
fn a_block_that_lifts_nothing_refuses_a_look() {
    let p = Project::new("lower");
    let source = "import './component.kscript' as component\ncomponent card {\n    title: string\n    look nope => zzz\n}\n";
    assert_eq!(p.refused(source), ("KS_SIGNATURE".into(), "nope".into()));
}

#[test]
fn a_large_look_uses_many_handlers() {
    let p = Project::new("large");
    let actions: String = (0..20)
        .map(|i| format!("    action a{i}() => {{count: {i}}}\n"))
        .collect();
    let buttons: String = (0..200)
        .map(|i| {
            format!(
                "            ui.button(\"button number {i} of {{count}}\", a{}),\n",
                i % 20
            )
        })
        .collect();
    p.put(&format!(
        "import './component.kscript' as component\nimport './ui.kscript' as ui\ncomponent Card {{\n    count: int\n{actions}    look ui {{\n        let all = [\n{buttons}        ]\n        return all[7]\n    }}\n}}\nlet s: Card = {{count: 1}}\necho ui.window(s, Card.ui).count\n"
    ));
    assert_eq!(p.ok(&["run", "main.kscript"])["output"], "7");
}

#[test]
fn a_page_reaches_no_look() {
    let p = Project::new("page");
    for (use_, name) in [
        ("Card.Action.ui", "ui"),
        ("Card.apply(s, \"ui\", {})", "\"ui\""),
    ] {
        let (code, at) = p.refused(&format!("{CARD}{STATE}echo {use_}\n"));
        assert_eq!((code.as_str(), at.as_str()), ("KS_ENUM", name));
    }
    let (code, _) = p.refused(&CARD.replace("on={up}", "on={ui}"));
    assert_eq!(code, "KS_NAME");
}

/// `[lib.Outer.Token]` once gave a constructor that set a `private set` field.
#[test]
fn a_nested_struct_with_private_fields_has_no_constructor_value() {
    let p = Project::new("private");
    let lib = "export struct Outer {\n    x: int\n    struct Token {\n        ok: private set bool\n    }\n}\nexport fn check(t: Outer.Token): bool => t.ok\n";
    fs::write(p.0.join("lib.kscript"), lib).unwrap();
    for (head, name) in [
        ("import './lib.kscript' as lib", "lib.Outer.Token"),
        ("import './lib.kscript' { Outer }", "Outer.Token"),
    ] {
        assert_eq!(
            p.refused(&format!(
                "{head}\nlet make = [{name}]\necho make[0](true, 1)\n"
            )),
            ("KS_PRIVATE".into(), name.into())
        );
    }
    assert_eq!(
        p.refused(&format!("{lib}let make = [Outer.Token]\n")),
        ("KS_PRIVATE".into(), "Outer.Token".into())
    );
}

#[test]
fn a_library_with_a_malformed_look_is_refused_where_it_is_used() {
    let p = Project::new("contract");
    for look in [
        "export fn look(): Element => Element(label: \"\")",
        "export fn look(value: Element) => value",
        "export fn look(value: Element, more: int): Element => value",
        "fn look(value: Element): Element => value",
    ] {
        let ui = UI.replace("export fn look(value: Element): Element => value", look);
        fs::write(p.0.join("ui.kscript"), ui).unwrap();
        assert_eq!(
            p.refused(CARD),
            ("KS_SIGNATURE".into(), "ui".into()),
            "{look}"
        );
    }
}

#[test]
fn look_is_a_word_only_before_a_library_and_a_body() {
    let p = Project::new("word");
    let source = "import './component.kscript' as component\ncomponent Card {\n    look: string\n    action change(look: string) => {look: look}\n}\nlet look: Card = {look: \"new\"}\necho Card.change(look, \"old\").look\n";
    p.put(source);
    assert_eq!(p.ok(&["run", "main.kscript"])["output"], "old");
}

#[test]
fn only_a_component_has_a_look() {
    let p = Project::new("model");
    let source = "import './component.kscript' as component\nimport './ui.kscript' as ui\nimport './view.kscript' as view\nview Card(title: string) {\n    look ui => ui.button(title, fn() => 1)\n    ```html\n<p>{title}</p>\n```\n}\n";
    p.put(source);
    let (status, data) = p.run(&["check", "main.kscript"]);
    assert_eq!(status, Some(1), "{data}");
}

#[test]
fn a_function_named_as_a_value_keeps_its_guard_and_its_privacy() {
    let p = Project::new("values");
    let guarded = CARD
        .replace(
            "component Card {",
            "fn closed(): bool => false\nexport component Card {",
        )
        .replace("action up()", "action up()->can(closed)");
    fs::write(p.0.join("cards.kscript"), &guarded).unwrap();
    let head = "import './cards.kscript' as cards\nimport './ui.kscript' as ui\nlet s: cards.Card = {title: \"Tea\", count: 1}\n";
    // The handler a look hands out, and the action itself as a value.
    p.put(&format!(
        "{head}echo ui.window(s, cards.Card.ui).count catch Forbidden => \"no\"\nlet up = [cards.Card.up]\necho up[0](s).count catch Forbidden => \"no\"\nlet add = [cards.Card.add]\necho add[0](s, 2).count\n"
    ));
    assert_eq!(p.ok(&["run", "main.kscript"])["output"], "no\nno\n3");
    for hidden in ["clear", "line"] {
        let (code, _) = p.refused(&format!("{head}let f = [cards.Card.{hidden}]\n"));
        assert_eq!(code, "KS_PRIVATE", "{hidden}");
    }
    assert_eq!(
        p.refused(&format!("{head}let f = [cards.Card.nope]\n")).0,
        "KS_PRIVATE"
    );
}

#[test]
fn an_action_with_a_default_is_a_handler_of_its_required_inputs() {
    let p = Project::new("defaults");
    let source = CARD
        .replace("action add(by: int)", "action add(by: int, times: int = 2)")
        .replace("{count: count + by}", "{count: count + by * times}")
        .replace("action up()", "action up(by: int = 1)")
        .replace("{count: count + 1}", "{count: count + by}");
    p.put(&format!("{source}{STATE}{APP}"));
    assert_eq!(
        p.ok(&["run", "main.kscript"])["output"],
        EXPECTED.replace("13", "17")
    );
}

/// Each look is a function of its own, listed before the function that makes
/// the whole component, so a name read in one look is not read in another.
#[cfg(feature = "lsp")]
#[test]
fn a_name_that_one_look_reads_is_still_unused_in_another() {
    let p = Project::new("unused");
    p.put(
        r#"import './component.kscript' as component
import './ui.kscript' as ui
import './terminal.kscript' as terminal

component Card {
    title: string
    count: int = 0
    action up() => {count: count + 1}
    look ui {
        let shade = count
        return ui.button("{title} {shade}", up)
    }
    look terminal {
        let shade = 1
        return title
    }
}
let s: Card = {title: "Tea", count: 1}
echo Card.ui(s).label
echo Card.terminal(s)
"#,
    );
    let data = p.ok(&["check", "main.kscript"]);
    let found: Vec<_> = data["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["span"]["line"].as_u64(), d["code"].as_str()))
        .collect();
    assert_eq!(found, [(Some(14), Some("KS_UNUSED"))]);
}
