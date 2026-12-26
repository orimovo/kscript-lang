//! `->extension()` of a text block: the file extension of what its fence says it
//! holds. The text itself does not carry it, so it is known only where the
//! block is written, or held under a `let` or `const` name.
use std::{fs, process::Command};

fn kscript(source: &str, label: &str) -> (bool, String) {
    let root = std::env::temp_dir().join(format!("ks-fence-{}-{label}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("main.kscript"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&root)
        .env_remove("KSCRIPT_ENV")
        .args(["run", "main.kscript"])
        .output()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (output.status.success(), text)
}

#[test]
fn a_text_block_says_which_file_it_would_be() {
    let source = r#"
let notes = ```markdown
# Notes
```
const SETUP = ```bash
ls
```
let data = ```yaml
a: 1
```
echo "{notes->extension()} {SETUP->extension()} {data->extension()}"
echo ```python
print(1)
```->extension()
"#;
    let (ok, text) = kscript(source, "labels");
    assert!(ok, "{text}");
    assert!(text.contains(r#""md sh yaml\npy""#), "{text}");
}

/// A text that did not come from a block with a label has no extension, and a
/// function of the file keeps the name.
#[test]
fn only_a_labelled_block_has_an_extension() {
    for (label, source) in [
        ("plain", "let a = \"x\"\necho a->extension()"),
        ("unlabelled", "let a = ```\nx\n```\necho a->extension()"),
        ("var", "var a = ```json\n{}\n```\necho a->extension()"),
        (
            "parameter",
            "fn f(a: string): string => a->extension()\necho f(\"x\")",
        ),
    ] {
        let (ok, text) = kscript(source, label);
        assert!(!ok && text.contains("KS_METHOD"), "{label}: {text}");
    }
    let source = "fn extension(self: string): string => \"own\"\n\
        let a = ```json\n{}\n```\necho a->extension()";
    let (ok, text) = kscript(source, "own");
    assert!(ok && text.contains(r#""output":"own""#), "{text}");
}
