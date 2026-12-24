//! What the person who runs a program is told when nothing catches a
//! `Validation` or a failed document.
use crate::support::program::Program;
use serde_json::{Value, json};
use std::process::Command;

const ORDER: &str = r#"fn save(card: hidden string) {
    throw Validation "The order is not valid" {
        value: "s3cret",
        cause: {type: "Type", message: "s3cret"},
        errors: [
            {path: "items[0].price", code: "KS_TYPE", expected: "float", value: "s3cret"},
            {path: "email", code: "", expected: "email", message: "That address is taken"},
            {path: "name", code: "unique", expected: "string"},
            {path: "pin", code: "KS_PRIVATE", expected: "Pin"},
            {path: "", code: "KS_REFINEMENT", expected: "", fields: ["from", "to"]},
            {path: "", code: "KS_TYPE", expected: "map", message: card},
            "s3cret"
        ]
    }
}
save("s3cret")"#;

const MAPPED: &str = r#"struct Repo { name: string, owner: string, stars: int }
json RepoApi for Repo { owner: "owner.login" }
let repo: Repo = '{"name":"k","stars":"s3cret","owner":{}}'->parseJson(RepoApi)
echo repo.name"#;

/// The lines that a terminal shows, without the box around them.
fn terminal(program: &Program, flags: &[&str]) -> Vec<String> {
    let binary = program.0.join(format!(
        "app{}{}",
        flags.len(),
        std::env::consts::EXE_SUFFIX
    ));
    let args = [&["--out", binary.to_str().unwrap()], flags].concat();
    program.invoke("build", &args, 0);
    let output = Command::new(binary).output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    let text = String::from_utf8(output.stderr).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// Each `path: text` line, and that none has the value.
fn listed(lines: &[String]) -> Vec<&str> {
    assert!(
        !lines.iter().any(|line| line.contains("s3cret")),
        "{lines:?}"
    );
    let own = lines.iter().filter_map(|line| line.strip_prefix("  = "));
    own.filter(|line| !line.starts_with("called at")).collect()
}

#[test]
fn a_validation_lists_its_problems_and_never_a_value() {
    let program = Program::new(ORDER);
    let failed = program.invoke("run", &[], 3);
    assert_eq!(failed["code"], "KS_THROW");
    assert!(!failed.to_string().contains("s3cret"), "{failed}");
    assert_eq!(
        failed["problems"],
        json!([
            {"path": "items[0].price", "code": "KS_TYPE", "expected": "float"},
            {"path": "email", "code": "", "expected": "email", "message": "That address is taken"},
            {"path": "name", "code": "unique", "expected": "string"},
            {"path": "pin", "code": "KS_PRIVATE"},
            {"path": "", "code": "KS_REFINEMENT", "fields": ["from", "to"]},
            {"path": "", "code": "KS_TYPE", "expected": "map"},
        ])
    );
    let lines = terminal(&program, &[]);
    assert_eq!(terminal(&program, &["--native"]), lines);
    let paths: Vec<_> = listed(&lines)
        .iter()
        .map(|l| l.split_once(": ").unwrap().0)
        .collect();
    assert_eq!(
        paths[..5],
        ["items[0].price", "email", "name", "pin", "from, to"]
    );
    assert_eq!(paths.len(), 6);
    assert!(lines.last().unwrap().contains("called at"), "{lines:?}");
}

#[test]
fn a_document_that_does_not_fit_lists_each_place() {
    let program = Program::new(MAPPED);
    let failed = program.invoke("run", &[], 3);
    let paths = |all: &Value| -> Vec<String> {
        let all = all.as_array().unwrap().iter();
        all.map(|p| p["path"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(paths(&failed["problems"]), ["owner.login", "stars"]);
    assert!(!failed.to_string().contains("s3cret"), "{failed}");
    for flags in [&[][..], &["--native"]] {
        assert_eq!(listed(&terminal(&program, flags)).len(), 2);
    }
}

#[test]
fn many_problems_are_counted() {
    let program = Program::new(
        r#"var all = []
for n in 1..=70 { all = all->push({path: "a{n}", code: "KS_TYPE"}) }
throw Validation "Many" { errors: all }"#,
    );
    let failed = program.invoke("run", &[], 3);
    assert_eq!(failed["problems"].as_array().unwrap().len(), 64);
    assert_eq!(failed["problemsLeftOut"], 6);
    let lines = terminal(&program, &[]);
    let found = listed(&lines);
    assert_eq!(found.len(), 17);
    assert!(found[16].starts_with("54 "), "{found:?}");
}

/// A failure that was caught says nothing about the one that ends the run.
#[test]
fn only_the_failure_that_ends_a_run_is_told() {
    for end in [
        "throw Validation \"new\"",
        "echo [1][5]",
        "throw Other \"new\" { errors: [{path: \"a\", code: \"b\"}] }",
    ] {
        let source = format!(
            "try {{ throw Validation \"old\" {{ errors: [{{path: \"old\", code: \"KS_TYPE\"}}] }} }} catch e {{ echo 1 }}\n{end}"
        );
        let program = Program::new(&source);
        let failed = program.invoke("run", &[], 3);
        assert!(failed.get("problems").is_none(), "{end} {failed}");
        assert!(listed(&terminal(&program, &[])).is_empty(), "{end}");
    }
}

/// A branch of `parallel` finds no handler of its own, but its failure does.
#[test]
fn a_failure_of_a_branch_that_was_caught_is_not_told_later() {
    let program = Program::new(
        r#"struct Repo { stars: int }
json RepoApi for Repo { stars: "a.b" }
fn stars(): int {
    let repo: Repo = '{"a":{"b":"x"}}'->parseJson(RepoApi)
    return repo.stars
}
fn both(): int {
    let all = parallel { a: stars(), b: stars() }
    return all.a
}
echo both() catch Type => 0
let row: map = {n: "x"}
let n: int = row.n
echo n"#,
    );
    let (failed, native) = program.stops("KS_TYPE");
    assert!(failed.get("problems").is_none(), "{failed}");
    assert_eq!(String::from_utf8(native.stderr).unwrap().lines().count(), 1);
}

/// A key that a strict mapping does not know has no type to expect.
#[test]
fn an_unknown_key_is_not_told_as_a_missing_field() {
    let program = Program::new(
        r#"struct Repo { stars: int, name: string }
json Exact for Repo strict { stars: "n.stars" }
let repo: Repo = '{"n":{"stars":1,"size":2}}'->parseJson(Exact)
echo repo.name"#,
    );
    let failed = program.invoke("run", &[], 3);
    assert_eq!(
        failed["problems"],
        json!([
            {"path": "name", "code": "KS_FIELD", "expected": "string"},
            {"path": "n.size", "code": "KS_FIELD"},
        ])
    );
    let lines = terminal(&program, &[]);
    let found = listed(&lines);
    assert_eq!(found.len(), 2);
    assert!(!found[1].contains("Repo") && !found[1].contains("KS_FIELD"));
}
