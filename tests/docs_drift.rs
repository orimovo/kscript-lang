//! Documentation drift. The hand-written chapters may name only what the
//! code defines, and every runnable example must still check. Generated
//! pages are never committed, so they cannot differ from the code.
#![cfg(feature = "docs")]
use crate::support;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
}

/// `kscript docs --reference`, the same data the generated pages use.
fn reference() -> Value {
    let mut command = cli();
    command.args(["docs", "--reference", "--env", "dev", "--json"]);
    // The reference needs the catalogue only to start the renderer.
    if let Some((path, _)) = support::catalogue() {
        command.env("KSCRIPT_CATALOG", path);
    }
    let output = command.output().unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    assert!(output.status.success(), "{value}");
    value["result"].clone()
}

fn names(list: &Value, key: &str) -> BTreeSet<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| item[key].as_str().unwrap().to_owned())
        .collect()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every quoted `PREFIX…` literal in the compiler sources and build script,
/// found the way build.rs finds the error table.
fn literals(prefix: &str) -> BTreeSet<String> {
    let mut files = vec![root().join("build.rs")];
    rust_files(&root().join("src"), &mut files);
    let mut found = BTreeSet::new();
    for file in files {
        let text = fs::read_to_string(file).unwrap();
        let mut at = 0;
        while let Some(start) = text[at..].find(&format!("\"{prefix}")) {
            let from = at + start + 1;
            let Some(len) = text[from..].find('"') else {
                break;
            };
            let word = &text[from..from + len];
            at = from + len + 1;
            if word.len() > prefix.len()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            {
                found.insert(word.to_owned());
            }
        }
    }
    found
}

/// The chapter files: README.md and every docs/*.md.
fn chapter_files() -> Vec<(String, PathBuf)> {
    let mut files = vec![("README".to_owned(), root().join("README.md"))];
    for entry in fs::read_dir(root().join("docs")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "md") {
            files.push((
                path.file_stem().unwrap().to_string_lossy().into_owned(),
                path,
            ));
        }
    }
    files.sort();
    files
}

#[test]
fn embedded_chapters_are_the_docs_folder() {
    let listing = {
        let output = cli()
            .args(["docs", "--print", "--env", "dev", "--json"])
            .output()
            .unwrap();
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        value["result"]["pages"].as_str().unwrap().to_owned()
    };
    for (slug, _) in chapter_files() {
        let slug = if slug == "README" {
            "overview".to_owned()
        } else {
            slug
        };
        assert!(
            listing.contains(&slug),
            "{slug} is not embedded: add it to CHAPTERS"
        );
        for reserved in ["lib", "reference", "assets"] {
            assert_ne!(slug, reserved);
        }
    }
}

#[test]
fn every_error_code_in_the_source_is_documented_and_the_reverse() {
    let documented = names(&reference()["errors"], "code");
    assert_eq!(documented, literals("KS_"));
}

#[test]
fn every_environment_variable_in_the_source_is_documented_and_the_reverse() {
    let documented = names(&reference()["environment"], "name");
    assert_eq!(documented, literals("KSCRIPT_"));
}

#[test]
fn manifest_settings_match_the_validator() {
    let text = fs::read_to_string(root().join("src/modules/manifest.rs")).unwrap();
    let table = text.split("const KEYS: &str = \"").nth(1).unwrap();
    let table = table.split('"').next().unwrap().replace('\\', " ");
    // An entry is a type, who may set the key, and the key.
    let accepted: BTreeSet<String> = table
        .split_ascii_whitespace()
        .map(|entry| entry[2..].to_owned())
        .collect();
    assert!(accepted.len() > 8, "{accepted:?}");
    assert_eq!(names(&reference()["settings"], "name"), accepted);
}

/// Names the prose uses that are not commands or flags of this build. Each
/// is a planned command, a feature-gated tool or an example's own command or
/// argument.
const PLANNED: &[&str] = &[
    "ide",
    "chrome",
    "fmt",
    "add",
    "audit",
    "deploy",
    "pack",
    "publish",
    "queue",
    "restore",
    "db",
    "greet",
    "inspect",
    "--all",
    "--at",
    "--lock",
    // Of `kscript db`, which a library reads.
    "--seed",
    "--offline",
    "--release",
    "--compiler",
    // Of `kscript ide`, a feature-gated tool.
    "--editor",
    "--vsix",
    // Of `codesign` on a Mac.
    "--sign",
    "--who",
    "--template",
    "--loud",
    "--name",
    "--seats",
    "--style",
    "--times",
    "--yearly",
];

/// Design records and the delivery plan describe what is not built yet.
const HISTORY: &[&str] = &["roadmap", "docs-parity"];

#[test]
fn prose_names_only_codes_commands_and_flags_that_exist() {
    let data = reference();
    let codes = names(&data["errors"], "code");
    let commands = names(&data["commands"], "name");
    let flags: BTreeSet<String> = data["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap().to_owned())
        .collect();
    let mut failures = Vec::new();
    for (slug, path) in chapter_files() {
        if HISTORY.contains(&slug.as_str()) || slug.starts_with("performance-") {
            continue;
        }
        let text = fs::read_to_string(path).unwrap();
        for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            if word.starts_with("KS_")
                && word.len() > 3
                && word
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                && !codes.contains(word)
            {
                failures.push(format!("{slug}: {word}"));
            }
        }
        for line in text.lines().filter(|l| !l.starts_with("```")) {
            let Some(at) = line.find("kscript ") else {
                continue;
            };
            let rest = &line[at + "kscript ".len()..];
            // Only a command line: inline code or a shell example.
            let before = line[..at].trim_end();
            if !(before.is_empty()
                || before.ends_with('`')
                || before.ends_with('$')
                || before.ends_with('|'))
            {
                continue;
            }
            let mut words = rest.split_whitespace();
            if let Some(command) = words.next() {
                let command =
                    command.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
                let plain = !command.is_empty()
                    && command.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
                if plain
                    && !command.starts_with('-')
                    && !commands.contains(command)
                    && !PLANNED.contains(&command)
                    && command.len() > 1
                    && rest.starts_with(command)
                    && KNOWN_PROSE.iter().all(|w| *w != command)
                {
                    failures.push(format!("{slug}: kscript {command}"));
                }
            }
            for flag in rest
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .filter(|w| w.starts_with("--") && w.len() > 2)
            {
                if !flags.contains(flag) && !PLANNED.contains(&flag) {
                    failures.push(format!("{slug}: {flag}"));
                }
            }
        }
    }
    failures.sort();
    failures.dedup();
    assert!(
        failures.is_empty(),
        "documentation names what the code does not define: {failures:#?}"
    );
}

/// Ordinary words that follow "kscript" in a sentence.
const KNOWN_PROSE: &[&str] = &[
    "is",
    "on",
    "to",
    "the",
    "and",
    "or",
    "with",
    "will",
    "can",
    "has",
    "as",
    "for",
    "in",
    "at",
    "a",
    "an",
    "files",
    "file",
    "code",
    "source",
    "program",
    "programs",
    "script",
    "scripts",
    "package",
    "packages",
    "library",
    "libraries",
    "test",
    "tests",
];

/// Examples that illustrate a design or a planned form are tagged
/// `kscript fragment` and are not checked. The count may only fall.
const FRAGMENT_CEILING: usize = 31;
/// Libraries that reach a service program, which a project grants by name.
const SERVICES: &[&str] = &[
    "ai",
    "auth",
    "cache",
    "client",
    "crypto",
    "database",
    "desktop",
    "job",
    "mail",
    "oidc",
    "orm",
    "queue",
    "redis",
    "search-server",
    "session",
    "shared",
    "sql",
    "worker",
];

/// Libraries the pinned catalogue does not hold yet. Their examples are
/// checked from the first catalogue that does. Then take the name out.
const NEXT: &[&str] = &["log", "search-server"];
/// Versions that a `kscript next` example needs. It is checked from the first
/// catalogue that holds them. Then change its tag and take the line out.
const NEWER: &[(&str, &str)] = &[
    ("client", "0.1.0-rc.8"),
    ("client", "0.1.0-rc.11"),
    ("crypto", "0.1.0-rc.8"),
    ("test", "0.1.6"),
    ("http", "0.3.0-rc.10"),
    ("orm", "0.1.0-rc.33"),
    ("routes", "0.6.0-rc.18"),
    ("test-app", "0.1.5"),
];

/// As `NEWER`, for a newer spelling: only an example that writes it waits, and
/// the other examples of that library are still checked.
const NEWER_SPELLING: &[(&str, &str, &str)] = &[
    ("->timeout(", "routes", "0.6.0-rc.25"),
    // The published 0.2.0 has no `replace`.
    ("test.replace(", "test", "0.2.1"),
];

/// `0.6.0-rc.10` in the order of versions. The catalogue has no other form.
fn order(version: &str) -> Vec<u64> {
    let parts = version.split(|c: char| !c.is_ascii_digit());
    let mut parts: Vec<u64> = parts.filter_map(|part| part.parse().ok()).collect();
    if parts.len() == 3 {
        parts.push(u64::MAX);
    }
    parts
}

struct Block {
    chapter: String,
    index: usize,
    tag: String,
    source: String,
}

fn blocks() -> Vec<Block> {
    let mut found = Vec::new();
    for (slug, path) in chapter_files() {
        let text = fs::read_to_string(path).unwrap();
        let mut lines = text.lines().peekable();
        let mut index = 0;
        while let Some(line) = lines.next() {
            let ticks = line.bytes().take_while(|b| *b == b'`').count();
            let Some(tag) = (ticks >= 3)
                .then(|| line[ticks..].trim())
                .filter(|t| t.split(' ').next() == Some("kscript"))
            else {
                continue;
            };
            index += 1;
            let mut source = String::new();
            for body in lines.by_ref() {
                let closes = body.trim().bytes().all(|b| b == b'`') && body.trim().len() >= ticks;
                if closes {
                    break;
                }
                source.push_str(body);
                source.push('\n');
            }
            found.push(Block {
                chapter: slug.clone(),
                index,
                tag: tag["kscript".len()..].trim().to_owned(),
                source,
            });
        }
    }
    found
}

fn import_names(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter_map(|l| l.trim().strip_prefix("import \"kscript/"))
        .filter_map(|r| r.split('"').next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn kscript_examples_check_and_fragments_do_not_grow() {
    let all = blocks();
    assert!(all.len() > 50, "{}", all.len());
    let fragments = all.iter().filter(|b| b.tag == "fragment").count();
    assert!(
        fragments <= FRAGMENT_CEILING,
        "{fragments} fragments: fix an example before adding one"
    );
    for block in &all {
        assert!(
            matches!(
                block.tag.as_str(),
                "" | "fragment" | "error" | "service" | "test" | "more" | "next"
            ),
            "{} block {}: unknown tag",
            block.chapter,
            block.index
        );
    }
    let catalogue = support::catalogue();
    let live = catalogue.as_ref().is_some_and(|(_, data)| {
        let library = data["files"]["kscript-component/src/index.kscript"].as_str();
        library.is_some_and(|text| text.contains("export fn begin("))
    });
    let mut failures = Vec::new();
    // A `more` example continues the ones above it, so it is checked with them.
    let mut above = (String::new(), String::new());
    for block in all.iter().filter(|b| b.tag != "fragment") {
        let source = if block.tag == "more" && above.0 == block.chapter {
            format!("{}{}", above.1, block.source)
        } else {
            block.source.clone()
        };
        if block.tag != "error" && block.tag != "test" {
            above = (block.chapter.clone(), source.clone());
        }
        let mut imports = import_names(&source);
        // `kscript lib add` brings the libraries that a library imports, and a
        // reader gives the grants that `service` and `test` examples need.
        let granted = matches!(block.tag.as_str(), "service" | "test" | "more" | "next");
        if let Some((_, data)) = &catalogue {
            let mut waiting: Vec<String> = imports.iter().cloned().collect();
            while let Some(name) = waiting.pop() {
                let prefix = format!("kscript-{name}/src/");
                for (key, value) in data["files"].as_object().unwrap() {
                    if key.starts_with(&prefix) {
                        for next in import_names(value.as_str().unwrap()) {
                            if imports.insert(next.clone()) {
                                waiting.push(next);
                            }
                        }
                    }
                }
            }
        }
        // Blocks that use a library need the released catalogue.
        if !imports.is_empty() && !support::released() {
            continue;
        }
        let waits = |name: &str| {
            let files = catalogue.as_ref().map(|(_, data)| &data["files"]);
            files.is_none_or(|files| files[format!("kscript-{name}/kscript.json")].is_null())
        };
        let older = |(name, needs): &(&str, &str)| {
            let manifest = catalogue.as_ref().and_then(|(_, data)| {
                data["files"][format!("kscript-{name}/kscript.json")].as_str()
            });
            let manifest: Value = serde_json::from_str(manifest.unwrap_or("")).unwrap_or_default();
            let has = manifest["version"].as_str().unwrap_or("0");
            imports.contains(*name) && order(has) < order(needs)
        };
        let spelled = |(spelling, name, needs): &(&str, &str, &str)| {
            source.contains(spelling) && older(&(*name, *needs))
        };
        if block.tag == "next" && (NEWER.iter().any(older) || NEWER_SPELLING.iter().any(spelled)) {
            continue;
        }
        // The pinned component package is from before components kept their own state.
        if imports.contains("component") && !live
            || NEXT
                .iter()
                .any(|name| imports.contains(*name) && waits(name))
        {
            continue;
        }
        let dir = std::env::temp_dir().join(format!(
            "kscript-drift-{}-{}-{}",
            std::process::id(),
            block.chapter,
            block.index
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut dependencies = serde_json::Map::new();
        for name in &imports {
            let Some((_, data)) = &catalogue else {
                continue;
            };
            let prefix = format!("kscript-{name}/");
            for (key, value) in data["files"].as_object().unwrap() {
                if let Some(rest) = key
                    .strip_prefix(&prefix)
                    .filter(|r| !r.starts_with("tests/") && !r.starts_with("README"))
                {
                    let target = dir.join(name).join(rest);
                    fs::create_dir_all(target.parent().unwrap()).unwrap();
                    fs::write(target, value.as_str().unwrap()).unwrap();
                }
            }
            let mut record = serde_json::json!({"path": name});
            if granted && ["routes", "session"].contains(&name.as_str()) {
                record["listen"] = true.into();
            }
            if granted && SERVICES.contains(&name.as_str()) {
                record["service"] = true.into();
                // A download also needs the right to write files.
                if name == "client" && source.contains("client.download(") {
                    record["write"] = true.into();
                }
            }
            dependencies.insert(format!("kscript/{name}"), record);
        }
        fs::write(
            dir.join("kscript.json"),
            serde_json::json!({"schemaVersion": 1, "dependencies": dependencies}).to_string(),
        )
        .unwrap();
        let asserts = matches!(block.tag.as_str(), "more" | "next") && source.contains("assert(");
        let entry = if block.tag == "test" || asserts {
            "main.test.kscript"
        } else {
            "main.kscript"
        };
        fs::write(dir.join(entry), &source).unwrap();
        let run = |args: &[&str]| {
            cli()
                .current_dir(&dir)
                .env("KSCRIPT_HOME", dir.join("home"))
                .args(args)
                .output()
                .unwrap()
        };
        if granted {
            run(&["lock", entry]);
        }
        let output = run(&["check", entry, "--json"]);
        let value: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        // An example can declare a name only to show how it is written.
        let clean = output.status.success()
            && value["result"]["diagnostics"]
                .as_array()
                .is_some_and(|found| found.iter().all(|w| w["code"] == "KS_UNUSED"));
        let expected_error = block.tag == "error";
        if clean == expected_error {
            failures.push(format!(
                "{} block {} ({})",
                block.chapter,
                block.index,
                if expected_error {
                    "should fail"
                } else {
                    "fails"
                }
            ));
        }
        let _ = fs::remove_dir_all(&dir);
    }
    assert!(
        failures.is_empty(),
        "examples drifted from the compiler: {failures:#?}"
    );
}

/// Code is coloured on the server with the editor's grammar. A block with no
/// coloured token means the grammar was not applied.
#[test]
fn kscript_blocks_are_coloured_from_the_editor_grammar() {
    let Some((path, _)) = support::catalogue() else {
        return;
    };
    let local = crate::docs::scratch("drift-colour");
    let dir = crate::docs::real_site(&path, &local);
    let mut blocks = 0;
    for page in ["language", "quickstart", "guide", "packages", "lib/html"] {
        let text = fs::read_to_string(dir.join(page).join("index.html")).unwrap();
        assert!(!text.trim().is_empty(), "{page}: empty documentation page");
        for part in text
            .split("<div class=\"code\" data-lang=\"kscript\">")
            .skip(1)
        {
            let code = &part[..part.find("</code>").unwrap()];
            blocks += 1;
            assert!(
                code.contains("class=\"hl-"),
                "{page}: an uncoloured kscript block"
            );
        }
    }
    assert!(blocks > 10, "{blocks}");
    fs::remove_dir_all(local).unwrap();
}

/// The docs library refuses a chapter over 262,144 characters, and a checkout
/// with CRLF once put the language chapter over it on Windows alone.
#[test]
fn every_document_fits_the_docs_library() {
    let docs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");
    for entry in std::fs::read_dir(docs).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "md") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains('\r'), "{} has CRLF", path.display());
        let length = text.chars().count();
        assert!(length <= 262_144, "{}: {length} characters", path.display());
    }
}
