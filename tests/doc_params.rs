//! `check` warns of `@param` with a name that the function does not have.
#![cfg(feature = "lsp")]
use crate::support::program::Program;

fn told(source: &str) -> Vec<(String, String)> {
    let found = Program::new(source).run(&["check", "main.kscript"]);
    let list = found["result"]["diagnostics"].as_array();
    let list = list.unwrap_or_else(|| panic!("{source}: {found}"));
    list.iter()
        .filter(|d| d["code"] == "KS_DOC")
        .map(|d| {
            assert_eq!(d["severity"], "warning", "{d}");
            let at = |key: &str| d[key].as_u64().unwrap() as usize;
            let said = d["message"].as_str().unwrap().to_owned();
            (said, source[at("start")..at("end")].to_owned())
        })
        .collect()
}

#[test]
fn a_param_that_the_function_does_not_have_is_a_warning() {
    let source = "/// Greets.\n/// @param whom Who to greet.\nfn greet(who: string) => who\necho greet(\"x\")";
    assert_eq!(
        told(source),
        [(
            "greet has no parameter whom. Its parameters: who".into(),
            "@param whom Who to greet.".into()
        )]
    );
    Program::new(source).prints("x");
    let none = "/// @param a: x\nfn f() => 1\necho f()";
    assert_eq!(
        told(none)[0].0,
        "f has no parameter a. Its parameters: none"
    );
}

#[test]
fn a_param_that_it_has_is_not_told() {
    for source in [
        "/// @param who Who.\nfn greet(who: string) => who\necho greet(\"x\")",
        "/// @param `who`: Who.\nfn greet(who: string) => who\necho greet(\"x\")",
        "/// Write @param name in a comment.\nfn f() => 1\necho f()",
        "/// ```\n/// @param x\n/// ```\nfn f() => 1\necho f()",
        "/// @param a? x\n/// @param [b] x\n/// @param {list<int>} c x\n/// @param [d=1] x\nfn f(a: int, b: int, c: list<int>, d: int) => a\necho f(1, 2, [], 4)",
    ] {
        assert_eq!(told(source), [], "{source}");
    }
}

#[test]
fn a_project_can_switch_it_off() {
    let program = Program::new("/// @param b x\nfn f(a: int) => a\necho f(1)");
    let config = r#"{"schemaVersion": 1, "check": {"KS_DOC": "off"}}"#;
    std::fs::write(program.0.join("kscript.json"), config).unwrap();
    let found = program.run(&["check", "main.kscript"]);
    assert_eq!(
        found["result"]["diagnostics"],
        serde_json::json!([]),
        "{found}"
    );
}
