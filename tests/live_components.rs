//! A component whose library draws live pages keeps its own state (`Counter()`
//! in a page), and a page can send only what the component offers. The library
//! here is a stand-in: signing, pages and browsers belong to the real one.
#![cfg(feature = "host")]

use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

const VIEW: &str = r#"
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
            r#"{"exact":"true","query":"\"te\""}"#,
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

#[test]
fn the_markup_carries_the_calls_and_kinds_that_the_library_writes() {
    let p = Project::new("markup");
    let printed = p.both(&(SHOP.to_owned()
        + "component.send(\"\", {}, {}, {count: 2, gone: [2]})\necho page()->replace(\"\\n\", \"\")\n"));
    let html = &printed[0];
    for part in [
        // Only what is on the page now, with the values that it chose.
        r#"<button data-call="drop {&quot;id&quot;:1}">Tea</button>"#,
        r#"data-kind="text" data-value="&quot;&quot;" data-words="live 500ms address" name="_set.query""#,
        r#"type="checkbox" data-kind="flag" data-value="false" name="_set.exact""#,
        r#"data-call="add" data-off>2</button>"#,
        r#"<button data-call="draw">Go</button>"#,
        r#"<input type="hidden" name="_call" value="order">"#,
        r#"data-kind="text" data-value="null" data-words="blur" name="name"><i>name</i>"#,
        r#"<option value="small" data-choice="small" data-kind="option""#,
        r#"data-choice="a" data-kind="many" data-value="null" name="tags""#,
    ] {
        assert!(html.contains(part), "{part}\n{html}");
    }
    assert!(!html.contains("Milk"), "{html}");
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
    // The page may pass one in, as long as nothing changes it.
    let kept = "component Safe {\n    pin: hidden string\n    n: int = 0\n    action add() => {n: n + 1}\n    ```html\n<button on:click={add}>{n}</button>\n    ```\n}\ncomponent.send(\"add\", {}, {}, {})\nlet html: string = Safe(pin: \"4711\")\necho \"{html} {component.said()}\"\n";
    let printed = p.both(kept);
    assert!(printed[0].ends_with(r#" {"n":"1"}"#), "{printed:?}");
    assert!(!printed[0].contains("4711"), "{printed:?}");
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
