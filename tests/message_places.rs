//! Where a message points (docs/errors.md, "Where a message points"): at the
//! text that has to change, or at the word that opened what is unfinished.
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A folder of its own for each case, whatever two cases are called.
fn scratch(name: &str) -> std::path::PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("ks-place-{}-{next}-{name}", std::process::id()))
}

/// `check` of these files, whose `main.kscript` has the mistake: the first
/// message, its line and columns.
fn checked(name: &str, files: &[(&str, &str)]) -> (String, u64, u64, u64) {
    let folder = scratch(name);
    std::fs::create_dir_all(&folder).unwrap();
    for (file, source) in files {
        std::fs::write(folder.join(file), source).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["check", "main.kscript", "--json"])
        .current_dir(&folder)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{name}: {}", String::from_utf8_lossy(&output.stderr)));
    let first = &report["diagnostics"][0];
    let number = |key: &str| first["span"][key].as_u64().unwrap();
    (
        first["message"].as_str().unwrap().to_owned(),
        number("line"),
        number("column"),
        number("endColumn"),
    )
}

/// The messages of `check`, together.
fn said(name: &str, source: &str) -> String {
    let folder = scratch(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("main.kscript"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["check", "main.kscript", "--json"])
        .current_dir(&folder)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let messages = report["diagnostics"].as_array().into_iter().flatten();
    messages.filter_map(|d| d["message"].as_str()).collect()
}

fn place(name: &str, source: &str) -> (u64, u64, u64) {
    let found = checked(name, &[("main.kscript", source)]);
    (found.1, found.2, found.3)
}

#[test]
fn a_type_that_nothing_declares_at_its_name() {
    let field = "struct A {\n  owner: Usr\n}\necho 1\n";
    assert_eq!(place("field", field), (2, 10, 13));
    let with = "struct A with [Summry] {\n  b: int\n}\necho 1\n";
    assert_eq!(place("with", with), (1, 16, 22));
    assert_eq!(place("bound", "let r: Rpo = 1\necho r\n"), (1, 8, 11));
    let parameter = "fn show(repo: Repoo) { echo repo }\necho 1\n";
    assert_eq!(place("parameter", parameter), (1, 15, 20));
}

#[test]
fn an_import_at_its_quoted_path() {
    let missing = "import './none.kscript' as n\necho 1\n";
    assert_eq!(place("missing", missing), (1, 8, 24));
    let found = checked(
        "cycle",
        &[
            ("main.kscript", "\nimport './other.kscript' as o\necho 1\n"),
            ("other.kscript", "import './main.kscript' as m\n"),
        ],
    );
    assert_eq!((found.1, found.2), (1, 8));
    assert_eq!(
        found.0,
        "Cyclic module import: main.kscript imports this file at line 2"
    );
}

#[test]
fn a_name_that_is_declared_twice_at_the_second() {
    let functions = "fn greet() => 'a'\nfn greet() => 'b'\necho greet()\n";
    let found = checked("functions", &[("main.kscript", functions)]);
    assert_eq!((found.1, found.2, found.3), (2, 4, 9));
    assert!(found.0.ends_with("greet is first declared at line 1"));
    let member = "struct Job {\n  run: bool = true\n  fn run(): string => 'a'\n}\necho 1\n";
    let found = checked("member", &[("main.kscript", member)]);
    assert_eq!((found.1, found.2, found.3), (3, 6, 9));
    assert!(found.0.ends_with("run is first declared at line 2"));
}

#[test]
fn a_member_that_an_import_does_not_have() {
    let found = checked(
        "member-of",
        &[
            (
                "main.kscript",
                "import './lib.kscript' as lib\necho lib.gret()\n",
            ),
            ("lib.kscript", "export fn greet() => 'a'\n"),
        ],
    );
    assert_eq!((found.1, found.2, found.3), (2, 10, 14));
}

#[test]
fn a_statement_word_of_another_language() {
    for (word, source, ours) in [
        ("foreach", "foreach x in [1] { echo x }\n", "for"),
        ("print", "print 'a'\n", "echo"),
        ("switch", "switch 1 {\n  1 => 'a'\n}\n", "match"),
    ] {
        let found = checked(word, &[("main.kscript", source)]);
        assert_eq!((found.1, found.2), (1, 1), "{word}");
        assert!(
            found.0.starts_with(&format!("Write {ours}")),
            "{word}: {}",
            found.0
        );
    }
    // A variable of one's own stays a variable.
    let own = "var print = 1\nprint += 1\nprint\n  ->abs()\necho print\n";
    assert_eq!(said("own", own), "");
}

#[test]
fn a_missing_condition_at_the_brace() {
    assert_eq!(place("if", "if {\n  echo 1\n}\n"), (1, 4, 5));
    assert_eq!(place("while", "while {\n  echo 1\n}\n"), (1, 7, 8));
    assert_eq!(place("for", "for x in {\n  echo x\n}\n"), (1, 10, 11));
}

#[test]
fn a_match_and_its_arms() {
    assert_eq!(place("empty", "let s = 1\necho match s {\n}\n"), (2, 6, 11));
    assert_eq!(place("arrow", "match 1 {\n  1 echo 'a'\n}\n"), (2, 3, 4));
}

#[test]
fn a_literal_that_cannot_be_read_at_its_start() {
    assert_eq!(place("dots", "let v = 1.2.3\n"), (1, 9, 14));
    assert_eq!(place("open", "let v = 'Joan\necho v\n"), (1, 9, 14));
    assert_eq!(place("digit", "let 1abc = 2\n"), (1, 5, 9));
    let unit = checked("unit", &[("main.kscript", "let d = 5q\n")]);
    assert_eq!((unit.1, unit.2, unit.3), (1, 9, 11));
    assert_eq!(unit.0, "`q` is not a unit. Units are ms, s, m, h, d and w");
}

#[test]
fn what_is_unfinished_at_the_word_that_opened_it() {
    assert_eq!(place("try", "try {\n  echo 1\n}\necho 2\n"), (1, 1, 4));
    let arrow = "let s = [2].sort(x => {\n  let y = x\n  return y\n})\n";
    assert_eq!(place("block", arrow), (1, 20, 22));
}

#[test]
fn a_function_without_a_value_at_its_name() {
    let source = "fn one(a: int): int {\n  if a > 0 {\n    return 1\n  }\n}\necho one(1)\n";
    let found = checked("value", &[("main.kscript", source)]);
    assert_eq!((found.1, found.2, found.3), (1, 4, 7));
    assert!(
        found.0.ends_with("one ends without it at line 4"),
        "{}",
        found.0
    );
}

#[test]
fn a_method_without_a_value_at_its_name() {
    let source = "struct P {\n  fn f(): int {\n    if true { return 1 }\n  }\n}\necho 1\n";
    let found = checked("method", &[("main.kscript", source)]);
    assert_eq!((found.1, found.2, found.3), (2, 6, 7));
    assert!(
        found.0.ends_with("one ends without it at line 3"),
        "{}",
        found.0
    );
}

#[test]
fn a_line_that_stops_says_what_is_missing() {
    let found = checked("stops", &[("main.kscript", "let a = 1 +\n\necho a\n")]);
    assert_eq!((found.1, found.2), (1, 11));
    assert_eq!(found.0, "A value is missing after `+`");
}

#[test]
fn the_line_of_the_first_member_is_not_that_of_the_same_word_elsewhere() {
    for (name, source) in [
        (
            "used",
            "struct P {\n  fn f() => this.a\n  b: int\n  a: int\n  a: int\n}\n",
        ),
        (
            "default",
            "enum C { a }\nstruct P {\n  b: C = a\n  a: int\n  a: int\n}\n",
        ),
        (
            "in-a-map",
            "struct P {\n  b: map = {\n    a: 1\n  }\n  a: int\n  a: int\n}\n",
        ),
    ] {
        let found = checked(name, &[("main.kscript", source)]);
        let line = source.lines().position(|l| l == "  a: int").unwrap() + 1;
        assert!(
            found.0.ends_with(&format!("first declared at line {line}")),
            "{name}: {}",
            found.0
        );
    }
}

#[test]
fn the_unknown_name_of_a_union() {
    assert_eq!(
        place("bound", "let x: int | Nope = 1\necho x\n"),
        (1, 14, 18)
    );
    let field = "struct A {\n  a: Nope | string\n}\necho 1\n";
    assert_eq!(place("union-field", field), (2, 6, 10));
}
