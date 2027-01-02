// Every emitted code has registry text, and the JSON form carries it with
// resolved positions. Assertions use codes and structured fields only.
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path, process::Command};

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn every_emitted_code_has_a_complete_registry_entry() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let registry = fs::read_to_string(root.join("src/codes.tsv")).unwrap();
    let mut entries = BTreeSet::new();
    for line in registry.lines() {
        let f: Vec<_> = line.split('\t').collect();
        assert_eq!(f.len(), 4, "{line}");
        assert!(f.iter().all(|x| !x.trim().is_empty()), "{}", f[0]);
        assert!(
            f[1].len() <= 60 && f[2].len() <= 160 && f[3].len() <= 320,
            "{}",
            f[0]
        );
        assert!(entries.insert(f[0].to_owned()), "duplicate {}", f[0]);
    }
    let mut files = Vec::new();
    walk(&root.join("src"), &mut files);
    let mut missing = BTreeSet::new();
    for file in files {
        let text = fs::read_to_string(file).unwrap();
        let mut rest = text.as_str();
        while let Some(i) = rest.find("\"KS_") {
            let tail = &rest[i + 1..];
            let end = tail.find('"').unwrap_or(0);
            let code = &tail[..end];
            if code.len() > 3
                && code
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                && !entries.contains(code)
            {
                missing.insert(code.to_owned());
            }
            rest = &rest[i + 1 + end.max(1)..];
        }
    }
    assert!(
        missing.is_empty(),
        "codes without a registry entry: {missing:?}"
    );
}

fn cli(args: &[&str], dir: &Path) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        serde_json::from_slice(&out.stdout).unwrap(),
    )
}

#[test]
fn explain_prints_a_code_and_rejects_an_unknown_one() {
    let dir = std::env::temp_dir();
    let (status, v) = cli(&["explain", "KS_GRANT", "--json"], &dir);
    assert_eq!(status, 0);
    for key in ["title", "why", "help"] {
        assert!(
            v["result"][key].as_str().is_some_and(|s| !s.is_empty()),
            "{key}"
        );
    }
    let (status, v) = cli(&["explain", "KS_NO_SUCH_CODE", "--json"], &dir);
    assert_eq!(status, 3);
    assert_eq!(v["diagnostics"][0]["code"], "KS_CODE_UNKNOWN");
}

#[test]
fn errors_carry_registry_text_and_a_resolved_position() {
    let dir = std::env::temp_dir().join(format!("ks-diag-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("main.kscript"), "let a = 1\nlet b = 2 +\n").unwrap();
    let (status, v) = cli(&["check", "main.kscript", "--json"], &dir);
    assert_eq!(status, 1);
    let d = &v["diagnostics"][0];
    assert!(d["code"].as_str().unwrap().starts_with("KS_"));
    assert_eq!(
        d["explain"],
        format!("kscript explain {}", d["code"].as_str().unwrap())
    );
    for key in ["title", "why", "help"] {
        assert!(d[key].as_str().is_some_and(|s| !s.is_empty()), "{key}");
    }
    assert!(d["span"]["line"].as_u64().unwrap() >= 1);
    assert!(d["span"]["column"].as_u64().unwrap() >= 1);
    fs::remove_dir_all(dir).unwrap();
}

// A fault inside a package names the application's own call.
#[cfg(feature = "host")]
#[test]
fn a_fault_in_a_package_reports_the_applications_call_site() {
    let dir = std::env::temp_dir().join(format!("ks-diag-pkg-{}", std::process::id()));
    fs::create_dir_all(dir.join("lib")).unwrap();
    fs::write(
        dir.join("kscript.json"),
        r#"{"schemaVersion":1,"dependencies":{"acme/reader":{"path":"lib"}}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("lib/kscript.json"),
        r#"{"schemaVersion":1,"name":"acme/reader","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("lib/index.kscript"),
        "export fn load(): string {\n    throw Boom 'x'\n}",
    )
    .unwrap();
    fs::write(
        dir.join("main.kscript"),
        "import 'acme/reader' as reader\n\necho reader.load()",
    )
    .unwrap();
    let (_, locked) = cli(&["lock", "main.kscript", "--json"], &dir);
    let _ = locked;
    let (status, v) = cli(&["run", "main.kscript", "--json"], &dir);
    assert_eq!(status, 3);
    let d = &v["diagnostics"][0];
    assert_eq!(d["code"], "KS_THROW", "{v}");
    // `file` is a native path, so compare components, not text.
    assert!(std::path::Path::new(d["file"].as_str().unwrap()).ends_with("lib/index.kscript"));
    assert!(
        d["callSite"]["file"]
            .as_str()
            .unwrap()
            .ends_with("main.kscript")
    );
    assert_eq!(d["callSite"]["span"]["line"], 3);
    fs::remove_dir_all(dir).unwrap();
}

// A mistyped name of a short list says which one is near and offers it.
#[test]
fn a_mistyped_enum_member_or_label_offers_the_near_one() {
    let dir = std::env::temp_dir().join(format!("ks-diag-near-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (source, code, written, near) in [
        (
            "enum Color { red, green }\necho Color.gren\n",
            "KS_ENUM",
            "gren",
            "green",
        ),
        (
            "fn greet(who: string) => who\necho greet(whom: 'x')\n",
            "KS_LABEL",
            "whom",
            "who",
        ),
    ] {
        fs::write(dir.join("main.kscript"), source).unwrap();
        let (_, v) = cli(&["check", "main.kscript", "--json"], &dir);
        let d = &v["diagnostics"][0];
        assert_eq!(d["code"], code, "{v}");
        assert!(
            d["message"]
                .as_str()
                .unwrap()
                .ends_with(&format!("Did you mean {near}?")),
            "{v}"
        );
        let edit = &d["edits"][0];
        let start = source.find(written).unwrap();
        assert_eq!(edit["start"], start, "{v}");
        assert_eq!(edit["end"], start + written.len(), "{v}");
        assert_eq!(edit["text"], near, "{v}");
        assert_eq!(d["certain"], false, "{v}");
        let fix = &d["fixes"][0];
        assert_eq!(fix["title"], format!("Change to {near}"), "{v}");
        assert_eq!(fix["certain"], false, "{v}");
        assert_eq!(fix["edits"][0]["text"], near, "{v}");
        assert_eq!(fix["edits"][0]["file"], d["file"], "{v}");
    }
    fs::remove_dir_all(dir).unwrap();
}
