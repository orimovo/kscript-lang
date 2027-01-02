//! A syntax error of a line that stops short is reported on that line, at its
//! last word, and not at whatever the next line starts with.
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn at(source: &str) -> (u64, u64) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!(
        "ks-unfinished-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("main.kscript"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["check", "main.kscript", "--json"])
        .current_dir(&folder)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let span = &report["diagnostics"][0]["span"];
    (
        span["line"].as_u64().unwrap(),
        span["column"].as_u64().unwrap(),
    )
}

#[test]
fn the_mistake_is_on_the_line_that_stops() {
    assert_eq!(at("let p = { a: 1 }\necho p.\n"), (2, 7));
    assert_eq!(at("let total = 5 +\necho total\n"), (1, 15));
    assert_eq!(at("let p = 'abc'\necho p->\n"), (2, 7));
    // A closing brace goes on a line of its own.
    assert_eq!(at("for i in 0..3 {\n  echo i\n"), (3, 1));
    // A whole word at the start of the next line stays where it is.
    assert_eq!(at("let a = 1\n)\n"), (2, 1));
}
