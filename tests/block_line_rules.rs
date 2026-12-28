#![cfg(feature = "lsp")]
use serde_json::{Value, json};
use std::{fs, process::Command};

// A library that says what the lines of its block look like.
const LIB: &str = "fn docblockLines(): string => ```text
! An arrow needs a node on each side /\\s*\\w+\\s*->\\s*/
one-way /\\s*\\w+\\s*->\\s*\\w+/
two-way /\\s*\\w+\\s*--\\s*\\w+/
not a rule
```

export fn docblock(source: string): string => source
";

fn warnings(library: &str, body: &str) -> Vec<Value> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
        "ks-line-rules-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("roads.kscript"), library).unwrap();
    let source = format!("import './roads.kscript' as roads\necho ```roads\n{body}\n```\n");
    fs::write(root.join("main.kscript"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&root)
        .env_remove("KSCRIPT_ENV")
        .args(["check", "main.kscript"])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&root);
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    let found = data["result"]["diagnostics"].as_array();
    let found = found.into_iter().flatten();
    found
        .filter(|d| d["code"] == "KS_BAD_BLOCK")
        .map(|d| d["message"].clone())
        .collect()
}

#[test]
fn a_librarys_line_rules_report_the_line() {
    for (body, expected) in [
        (
            "a -> b\nc ->",
            "Line 2 of this roads block: An arrow needs a node on each side",
        ),
        (
            "a -> b\n\nc -- d",
            "Line 3 of this roads block: A block does not mix one-way and two-way lines",
        ),
    ] {
        assert_eq!(warnings(LIB, body), [json!(expected)], "{body}");
    }
    // A line that no rule matches is the library's to judge.
    assert_eq!(warnings(LIB, "a -> b\n??\n"), Vec::<Value>::new());
    let silent = "export fn docblock(source: string): string => source\n";
    assert_eq!(warnings(silent, "c ->"), Vec::<Value>::new());
}

// One limit of work covers all the blocks of a check, and each library is read
// once, so neither many blocks nor many rows that are no rules add up.
#[test]
fn many_blocks_and_many_rows_stay_quick() {
    let rows = "k /(/\n".repeat(40_000);
    let broken = format!(
        "fn docblockLines(): string => ```text\n{rows}```\nexport fn docblock(source: string): string => source\n"
    );
    let wide: String = (0..16)
        .map(|i| format!("k{i} /(?:a?){{300}}b{i}/\n"))
        .collect();
    let wide = format!(
        "fn docblockLines(): string => ```text\n{wide}```\nexport fn docblock(source: string): string => source\n"
    );
    let long = "a".repeat(4_000);
    for (library, body) in [
        (&broken, "x\n```\necho ```roads\n".repeat(500) + "x"),
        (&wide, format!("{long}\n").repeat(15)),
        (
            &wide,
            format!("{}```\necho ```roads\n", format!("{long}\n").repeat(15)).repeat(20) + "x",
        ),
    ] {
        let started = std::time::Instant::now();
        assert_eq!(warnings(library, &body), Vec::<Value>::new());
        assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
    }
}
