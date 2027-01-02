//! What `check` tells of a callback that gives nothing, and of a value that is
//! no list where one is taken.
use crate::support::program::Program;

fn refused(source: &str, code: &str, message: &str, at: &str) {
    let failed = Program::new(source).invoke("check", &[], 1);
    assert_eq!(failed["code"], code, "{source}: {failed}");
    assert_eq!(failed["message"], message, "{source}");
    let place = |key: &str| failed[key].as_u64().unwrap() as usize;
    assert!(
        source[place("start")..place("end")].starts_with(at),
        "{failed}"
    );
}

#[cfg(feature = "lsp")]
fn told(source: &str) -> Vec<(String, String)> {
    let found = Program::new(source).run(&["check", "main.kscript"]);
    let list = found["result"]["diagnostics"].as_array();
    let list = list.unwrap_or_else(|| panic!("{source}: {found}"));
    list.iter()
        .filter(|d| d["code"] == "KS_RETURN")
        .map(|d| {
            assert_eq!(d["severity"], "warning", "{d}");
            let at = |key: &str| d[key].as_u64().unwrap() as usize;
            let said = d["message"].as_str().unwrap().to_owned();
            (said, source[at("start")..at("end")].to_owned())
        })
        .collect()
}

#[cfg(feature = "lsp")]
#[test]
fn a_block_that_returns_nothing_is_told_where_its_value_is_used() {
    for (name, source) in [
        ("map", "echo [\"a\"]->map(fn(w) {})"),
        (
            "map",
            "echo [\"a\"]->map(fn(w) {\n    let u = w->upper()\n})",
        ),
        (
            "map",
            "echo [\"a\"]->map(fn(w) {\n    echo w\n    return\n})",
        ),
        ("sortBy", "echo [\"a\"]->sortBy(fn(w) {})"),
        ("max", "echo [\"a\"]->max(fn(w) {})"),
    ] {
        let found = told(source);
        let said = format!("This fn block never returns a value, and {name} uses what it gives");
        assert_eq!(found.len(), 1, "{source}: {found:?}");
        assert_eq!(found[0].0, said);
        assert!(found[0].1.starts_with("fn(w)"), "{found:?}");
        // It is a warning: the program runs.
        Program::new(source).invoke("run", &[], 0);
    }
    for source in [
        "echo [\"a\"]->map(fn(w) => w)",
        "echo [\"a\"]->map(fn(w) { return w })",
        "echo [\"a\"]->map(fn(w) { if w == \"x\" { return 1 } })",
        "echo [\"a\"]->map(fn(w) { throw \"no\" }) catch => []",
    ] {
        assert_eq!(told(source), [], "{source}");
    }
}

#[test]
fn a_value_that_is_never_a_list_is_refused() {
    let refused_of = |name: &str, value: &str, said: &str| {
        let source = format!("if false {{\n    echo [\"f\"]->{name}({value})\n}}");
        refused(&source, "KS_ARGUMENT", said, value);
    };
    for name in ["union", "difference", "intersect"] {
        for (value, kind) in [("3", "int"), ("\"a\"", "string"), ("{a: 1}", "map")] {
            refused_of(
                name,
                value,
                &format!("{name} takes a list, and this is {kind}"),
            );
        }
    }
    refused_of(
        "common",
        "\"1\"",
        "common takes a count, and this is string",
    );
    Program::new("echo [1, 1, 2]->common(1)").prints("[1]");
    Program::new("let more: any = [\"b\"]\necho [\"a\"]->union(more)").prints("[a, b]");
}
