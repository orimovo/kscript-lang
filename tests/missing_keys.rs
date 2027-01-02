//! `check` tells of a `.name` read of a key that a `let` map does not have.
#![cfg(feature = "lsp")]
use crate::support::program::Program;

/// The warnings of `check`, each as its message and the source it is about.
fn told(source: &str) -> Vec<(String, String)> {
    let found = Program::new(source).run(&["check", "main.kscript"]);
    let list = found["result"]["diagnostics"].as_array();
    let list = list.unwrap_or_else(|| panic!("{source}: {found}"));
    list.iter()
        .filter(|d| d["code"] == "KS_KEY")
        .map(|d| {
            assert_eq!(d["severity"], "warning", "{d}");
            let at = |key: &str| d[key].as_u64().unwrap() as usize;
            let said = d["message"].as_str().unwrap().to_owned();
            (said, source[at("start")..at("end")].to_owned())
        })
        .collect()
}

#[test]
fn a_read_of_a_key_that_is_not_written_is_a_warning() {
    for (source, message, at) in [
        (
            "let m = {name: \"a\", size: 1}\necho m.nme",
            "The map m has no key nme. Did you mean name?",
            "m.nme",
        ),
        (
            "let m = {first: 1, second: 2}\necho \"${m.total}\"",
            "The map m has no key total. Its keys are first, second",
            "m.total",
        ),
        (
            "let m = {}\nif true {\n    echo m?.x ?? 1\n}",
            "The map m has no key x. It has no keys",
            "m?.x",
        ),
        // A catch with no name does not take it.
        (
            "let m = {name: \"a\"}\necho m.nme catch => 1",
            "The map m has no key nme. Did you mean name?",
            "m.nme",
        ),
    ] {
        assert_eq!(told(source), [(message.into(), at.into())], "{source}");
        // Running that line does fail, with this code.
        let failed = Program::new(source).invoke("run", &[], 3);
        assert_eq!(failed["code"], "KS_KEY", "{source}: {failed}");
    }
}

#[test]
fn what_can_work_or_is_not_known_is_not_told() {
    for source in [
        "let m = {name: \"a\"}\necho m.name\necho m.length",
        "let m = {name: \"a\"}\necho m->get(\"nme\", 1)",
        "let m = {name: \"a\"}\necho m.nme catch Key => 1",
        "let m = {name: \"a\"}\ntry {\n    echo m.nme\n} catch Key {\n    echo 1\n}",
        "let m = {name: \"a\"}\nif \"nme\" in m {\n    echo m.nme\n}",
        "let m = {name: \"a\"}\nif m->has(\"nme\") {\n    echo m.nme\n}",
        "let m = {name: \"a\"}\necho m.nme catch Key | Index => 0",
        "let m = {name: \"a\"}\ntry {\n    echo m.nme\n} catch Key | Index {\n    echo 1\n}",
        "var m = {name: \"a\"}\nm.nme = 2\necho m.nme",
        // The name is declared twice, so which map is read is not looked at.
        "let m = {name: \"a\"}\nfn f(m: any) { echo m.nme }\nf({nme: 1})",
        // Not found: the key is in a text, which `check` does not follow.
        "let m = {name: \"a\"}\nlet key = \"nme\"\necho m[key] catch Key => 1",
    ] {
        assert_eq!(told(source), [], "{source}");
    }
}

#[test]
fn a_project_can_switch_the_warning_off() {
    let program = Program::new("let m = {name: \"a\"}\necho m.nme");
    let config = "{\"schemaVersion\": 1, \"check\": {\"KS_KEY\": \"off\"}}";
    std::fs::write(program.0.join("kscript.json"), config).unwrap();
    let found = program.run(&["check", "main.kscript"]);
    assert_eq!(
        found["result"]["diagnostics"].as_array().map(Vec::len),
        Some(0),
        "{found}"
    );
}
