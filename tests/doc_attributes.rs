//! F19: `///` docs and the closed attribute set.
#![cfg(feature = "lsp")]
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Dir(PathBuf);

impl Dir {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-doc-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        for (name, text) in files {
            fs::write(root.join(name), text).unwrap();
        }
        Self(root)
    }

    fn run(&self, args: &[&str], file: &str) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .arg(self.0.join(file))
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const LIBRARY: &str = r#"/// Adds one.
/// - x: the number
@example("basic") {
    assert(lib.inc(1) == 2)
}
@category("Math")
@see(older)
@throws(Failure)
export fn inc(x: int): int => x + 1
@deprecated(use: inc)
export fn older(x: int): int => x + 1
@experimental
export const limit = 3
export interface Box {
    /// the identifier
    id: int,
    @deprecated
    old?: string
}
"#;

fn codes(value: &Value) -> Vec<String> {
    value["diagnostics"]
        .as_array()
        .or(value["result"]["diagnostics"].as_array())
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn describe_lists_docs_examples_and_attributes_as_data() {
    let dir = Dir::new(&[("lib.kscript", LIBRARY)]);
    let out = dir.run(&["describe"], "lib.kscript");
    let docs = out["result"]["docs"].as_array().unwrap();
    let find = |name: &str| docs.iter().find(|d| d["name"] == name).unwrap();
    let inc = find("inc");
    assert_eq!(inc["category"], "Math");
    assert_eq!(inc["throws"][0], "Failure");
    assert_eq!(inc["see"][0], "older");
    assert_eq!(inc["parameters"][0]["name"], "x");
    assert_eq!(inc["examples"][0]["title"], "basic");
    assert!(!inc["examples"][0]["code"].as_str().unwrap().is_empty());
    assert!(!inc["docs"].as_str().unwrap().contains("- x:"));
    assert_eq!(find("older")["deprecated"]["use"], "inc");
    assert_eq!(find("limit")["experimental"], true);
    let members = find("Box")["members"].as_array().unwrap();
    assert!(!members[0]["docs"].as_str().unwrap().is_empty());
    assert!(members[1]["deprecated"].is_object());
}

#[test]
fn deprecated_and_experimental_uses_warn_with_the_replacement() {
    let dir = Dir::new(&[
        ("lib.kscript", LIBRARY),
        (
            "main.kscript",
            "import \"./lib.kscript\" as lib\necho lib.older(1)\necho lib.limit\n",
        ),
    ]);
    let out = dir.run(&["check"], "main.kscript");
    let found = out["result"]["diagnostics"].as_array().unwrap();
    let old = found.iter().find(|d| d["code"] == "KS_DEPRECATED").unwrap();
    assert_eq!(old["use"], "inc");
    assert_eq!(old["severity"], "warning");
    let experimental = found
        .iter()
        .find(|d| d["code"] == "KS_EXPERIMENTAL")
        .unwrap();
    assert_eq!(experimental["severity"], "information");
    assert!(
        dir.run(&["check"], "lib.kscript")["result"]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn invalid_placement_names_and_links_are_errors_with_spans() {
    for (source, code) in [
        ("/// - nope: x\nexport fn f(a: int): int => a\n", "KS_DOC"),
        (
            "@deprecated(use: missing)\nexport fn f(a: int): int => a\n",
            "KS_DOC_LINK",
        ),
        (
            "@see(missing)\nexport fn f(a: int): int => a\n",
            "KS_DOC_LINK",
        ),
        ("@throws(Oops)\nexport const c = 1\n", "KS_DOC"),
        ("@internal\nfn f(a: int): int => a\n", "KS_DOC"),
        (
            "@experimental\n@experimental\nexport fn f(a: int): int => a\n",
            "KS_DOC",
        ),
        ("@category(1, 2)\nexport fn f(a: int): int => a\n", "KS_DOC"),
        ("@unknown\nexport fn f(a: int): int => a\n", "KS_ATTRIBUTE"),
        ("export fn f(a: int): int => a\n@see(f)\n", "KS_ATTRIBUTE"),
        (
            "interface B {\n    @example {\n        echo 1\n    }\n    id: int\n}\n",
            "KS_DOC",
        ),
    ] {
        let dir = Dir::new(&[("bad.kscript", source)]);
        let out = dir.run(&["check"], "bad.kscript");
        assert_eq!(codes(&out), [code], "{source}");
        let d = &out["diagnostics"][0];
        assert!(d["end"].as_u64() > d["start"].as_u64(), "{source}");
    }
}

#[test]
fn undeclared_throws_warn() {
    let dir = Dir::new(&[(
        "t.kscript",
        "@throws(Failure)\nexport fn f(a: int): int {\n    throw Other \"x\"\n}\n",
    )]);
    assert_eq!(codes(&dir.run(&["check"], "t.kscript")), ["KS_THROWS"]);
}

#[cfg(feature = "testing")]
#[test]
fn examples_run_in_kscript_test_and_report_failures() {
    let passing = Dir::new(&[("lib.kscript", LIBRARY)]);
    let out = passing.run(&["test"], "lib.kscript");
    assert_eq!(out["result"]["passed"], 1, "{out}");
    assert_eq!(out["result"]["failed"], 0);
    let failing = Dir::new(&[(
        "lib.kscript",
        "@example {\n    assert(lib.f() == 2)\n}\nexport fn f(): int => 1\n",
    )]);
    let out = failing.run(&["test"], "lib.kscript");
    assert_eq!(out["result"]["failed"], 1);
    assert!(out["result"]["cases"][0]["diagnostic"]["code"].is_string());
}

#[cfg(all(feature = "testing", unix))]
#[test]
fn examples_never_write_beside_the_source_even_when_it_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new(&[("lib.kscript", LIBRARY)]);
    let before = fs::read_dir(&dir.0).unwrap().count();
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o555)).unwrap();
    let out = dir.run(&["test"], "lib.kscript");
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out["result"]["passed"], 1, "{out}");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), before);
}

#[cfg(feature = "testing")]
#[test]
fn examples_get_no_host_access() {
    let dir = Dir::new(&[(
        "lib.kscript",
        "@example {\n    echo hostRead(\"/etc/hosts\")\n}\nexport fn f(): int => 1\n",
    )]);
    let out = dir.run(&["test"], "lib.kscript");
    assert_eq!(out["result"]["failed"], 1, "{out}");
}

#[test]
fn hostile_attribute_and_doc_input_fails_cheaply() {
    let deep = "(".repeat(5000);
    let many = "@see(a)\n".repeat(20_000);
    let huge_doc = format!("/// {}\nexport fn f(): int => 1\n", "x".repeat(2_000_000));
    for source in [
        format!("@see{deep}\nexport fn f(): int => 1\n"),
        format!(
            "@example {{ {} }}\nexport fn f(): int => 1\n",
            "{ ".repeat(5000)
        ),
        "@see(\nexport fn f(): int => 1\n".to_owned(),
        "@example {\nexport fn f(): int => 1\n".to_owned(),
        format!("{many}export fn f(): int => 1\n"),
        "@deprecated(use: a.b.c.d.e)\nexport fn f(): int => 1\n".to_owned(),
        "@internal\n".to_owned(),
        "@@\nexport fn f(): int => 1\n".to_owned(),
    ] {
        let dir = Dir::new(&[("h.kscript", &source)]);
        let out = dir.run(&["check"], "h.kscript");
        assert!(
            out["diagnostics"].is_array() || out["result"].is_object(),
            "{out}"
        );
    }
    let dir = Dir::new(&[("h.kscript", &huge_doc)]);
    let out = dir.run(&["describe"], "h.kscript");
    let docs = out["result"]["docs"][0]["docs"].as_str().unwrap();
    assert!(docs.len() <= 16 * 1024);
}

#[test]
fn control_characters_in_docs_are_dropped() {
    let dir = Dir::new(&[(
        "c.kscript",
        "/// bad \u{1b}[2J <script>x</script>\nexport fn f(): int => 1\n",
    )]);
    let out = dir.run(&["describe"], "c.kscript");
    let docs = out["result"]["docs"][0]["docs"].as_str().unwrap();
    assert!(!docs.contains('\u{1b}'));
}

#[cfg(feature = "testing")]
#[test]
fn an_example_file_that_does_not_parse_fails_the_suite() {
    let dir = Dir::new(&[(
        "broken.kscript",
        "@example {\n    echo (\n}\nexport fn f(): int => 1\n",
    )]);
    let out = dir.run(&["test"], "broken.kscript");
    assert_eq!(out["result"]["failed"], 1, "{out}");
}

// `--fix` writes the replacement only for a function that does nothing but
// call it with what it was given. Everything else stays a suggestion.
#[test]
fn a_deprecated_call_is_rewritten_only_when_the_old_function_just_forwards() {
    let fix = |dir: &Dir| {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .current_dir(&dir.0)
            .args(["check", "main.kscript", "--fix"])
            .output()
            .unwrap();
        assert!(!out.stdout.is_empty(), "{out:?}");
    };
    let fixed = |source: &str| {
        let dir = Dir::new(&[("main.kscript", source)]);
        fix(&dir);
        fs::read_to_string(dir.0.join("main.kscript")).unwrap() != source
    };
    let old = "@deprecated(use: inc)\nfn plusOne(x: int): int => inc(x)\n";
    let new = "fn inc(x: int): int => x + 1\n";
    assert!(fixed(&format!("{old}{new}echo plusOne(1)\n")));
    assert!(fixed(&format!(
        "@deprecated(use: inc)\nfn plusOne(x: int): int {{\n    return inc(x)\n}}\n{new}echo plusOne(1)\n"
    )));
    for (old, rest) in [
        // It does more than forward, or other than as given.
        ("fn plusOne(x: int): int => x + 1", new),
        ("fn plusOne(x: int): int => inc(x + 0)", new),
        // Other arguments or another result.
        (
            "fn plusOne(x: int): int => inc(x)",
            "fn inc(x: int, by: int = 1): int => x + by\n",
        ),
        // A rule on either of the two.
        (
            "fn plusOne(x: int): int->can(may) => inc(x)",
            "fn may(): bool => true\nfn inc(x: int): int => x + 1\n",
        ),
        (
            "fn plusOne(x: int): int => inc(x)",
            "fn may(): bool => true\nfn inc(x: int): int->can(may) => x + 1\n",
        ),
        // A second declaration of either name.
        (
            "fn plusOne(x: int): int => inc(x)",
            "fn inc(x: int): int => x + 1\nfn f(): int {\n    fn inc(x: int): int => x\n    return plusOne(1)\n}\necho f()\n",
        ),
        // The name is a binding somewhere.
        (
            "fn plusOne(x: int): int => inc(x)",
            "fn inc(x: int): int => x + 1\nfn f(inc: int): int => plusOne(inc)\necho f(1)\n",
        ),
        // The new one comes back to the old one, also through a default.
        (
            "fn plusOne(x: int): int => inc(x)",
            "fn inc(x: int): int => other(x)\nfn other(x: int, y: int = plusOne(1)): int => x + y\n",
        ),
        // Not the call itself, or the call only in a comment.
        (
            "fn plusOne(x: int): any => fn() => inc(x)",
            "fn inc(x: int): any => x + 1\n",
        ),
        ("fn plusOne(x: int): int => x + 1 // was =>inc(x)", new),
        // A second declaration that a comment or a new line sets apart.
        (
            "fn plusOne(x: int): int => inc(x)",
            "fn inc(x: int): int => x + 1\nfn f(): int {\n    fn // near\n        inc(x: int): int => x\n    return plusOne(1)\n}\necho f()\n",
        ),
        // A parameter on the line of an attribute binds the name as well.
        (
            "fn plusOne(x: int): int => inc(x)",
            "fn inc(x: int): int => x + 1\n@deprecated fn f(inc: int): int => plusOne(inc)\necho f(1)\n",
        ),
        // The replacement is deprecated too.
        (
            "fn plusOne(x: int): int => inc(x)",
            "@deprecated(use: plusOne)\nfn inc(x: int): int => x + 1\n",
        ),
    ] {
        let source = format!("@deprecated(use: inc)\n{old}\n{rest}echo plusOne(1)\n");
        assert!(!fixed(&source), "{source}");
    }
    let lib = "@deprecated(use: inc)\nexport fn plusOne(x: int): int => inc(x)\nexport fn inc(x: int): int => x + 1\n";
    let dir = Dir::new(&[
        ("lib.kscript", lib),
        (
            "main.kscript",
            "import \"./lib.kscript\" as lib\necho lib.plusOne(1)\n",
        ),
    ]);
    fix(&dir);
    let text = fs::read_to_string(dir.0.join("main.kscript")).unwrap();
    assert!(text.ends_with("echo lib.inc(1)\n"), "{text}");
    // A name from an import list stays, as the list would not follow it, also
    // behind the dots of a range.
    for listed in [
        "import \"./lib.kscript\" { plusOne }\necho plusOne(1)\n",
        "import \"./lib.kscript\" as lib { plusOne }\necho plusOne(1)\n",
        "import \"./lib.kscript\" { plusOne }\nfor i in 0..plusOne(1) {\n    echo i\n}\n",
    ] {
        let dir = Dir::new(&[("lib.kscript", lib), ("main.kscript", listed)]);
        fix(&dir);
        let text = fs::read_to_string(dir.0.join("main.kscript")).unwrap();
        assert_eq!(text, listed);
    }
}
