//! A provider starts with an empty environment. It gets the variables that its
//! settings name and that `--read-env` names, and no other. Rules:
//! docs/security.md, "Optional service processes". Rows 15-062 and 11-033.
#![cfg(all(feature = "host", unix))]
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const LIBRARY: &str = r#"
export fn features() => hostService(["features"])
export fn read(field: string): any => hostServiceRead(["sql.query", field])
"#;

/// Every one holds `value-of-` and its own name.
const SET: [&str; 6] = [
    "DATABASE_URL",
    "SHOP_KEY",
    "PLAIN",
    "UNFLAGGED",
    "UNNAMED",
    "GCONV_PATH",
];
const FLAGGED: [&str; 6] = [
    "DATABASE_URL",
    "SHOP_KEY",
    "PLAIN",
    "UNNAMED",
    "GCONV_PATH",
    "NOT_SET",
];

/// Runs `main` with a provider that writes down what it was given and ends.
/// Returns what each started provider saw, and everything that the run said.
fn run(label: &str, settings: &str, main: &str, answers: bool) -> (Vec<String>, String) {
    let root = std::env::temp_dir().canonicalize().unwrap();
    let folder = Folder(root.join(format!("ks-given-{label}-{}", std::process::id())));
    let _ = fs::remove_dir_all(&folder.0);
    fs::create_dir_all(folder.0.join("bin")).unwrap();
    let provider = folder.0.join("bin/provider");
    // It answers each request with nothing and no error, or ends at once.
    let script = if answers {
        "printf '\\004\\000\\000\\000\\000\\000\\000\\000%.0s' 1 2 3 4 5 6\nexec /bin/cat >/dev/null\n"
    } else {
        ""
    };
    let script = format!("#!/bin/sh\n/usr/bin/env > \"$0.seen.$$\"\n{script}");
    fs::write(&provider, script).unwrap();
    fs::set_permissions(&provider, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(folder.0.join("bin/kscript-services.json"), settings).unwrap();
    fs::create_dir(folder.0.join("lib")).unwrap();
    let put = |file: &str, text: &str| fs::write(folder.0.join(file), text).unwrap();
    put(
        "lib/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    );
    put("lib/index.kscript", LIBRARY);
    put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib","host":["service"]}}}"#,
    );
    put(
        "main.kscript",
        &format!("import \"acme/lib\" as lib\n{main}\n"),
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command.current_dir(&folder.0).env_clear();
    command.envs(SET.map(|name| (name, format!("value-of-{name}"))));
    let locked = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&folder.0)
        .args(["lock", "main.kscript"])
        .output()
        .unwrap();
    assert!(locked.status.success(), "{locked:?}");
    command.args(["main.kscript", "--service"]).arg(&provider);
    for name in FLAGGED {
        command.args(["--read-env", name]);
    }
    let output = command.output().unwrap();
    let said = [&output.stdout[..], &output.stderr].concat();
    let seen: Vec<String> = fs::read_dir(folder.0.join("bin"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains(".seen."))
        .map(|path| fs::read_to_string(path).unwrap())
        .collect();
    assert!(!seen.is_empty(), "the provider did not start: {output:?}");
    (seen, String::from_utf8_lossy(&said).into_owned())
}

/// The set values that one provider saw.
fn values(seen: &str) -> Vec<&str> {
    let mut lines: Vec<_> = seen.lines().filter(|l| l.contains("value-of-")).collect();
    lines.sort_unstable();
    lines
}

const BOTH: [&str; 2] = [
    "DATABASE_URL=value-of-DATABASE_URL",
    "SHOP_KEY=value-of-SHOP_KEY",
];

const SETTINGS: &str = r#"{"databaseEnv": "DATABASE_URL", "plain": "PLAIN",
    "ai": {"models": {"main": {"keyEnv": "SHOP_KEY", "modelEnv": "UNFLAGGED"}}},
    "other": [{"originEnv": "GCONV_PATH", "tokenEnv": "NOT_SET"}]}"#;

#[test]
fn only_what_the_settings_and_the_flag_both_name_reaches_the_provider() {
    let (seen, said) = run("both", SETTINGS, "lib.features()", true);
    assert_eq!(values(&seen[0]), BOTH);
    assert!(!said.contains("value-of-"), "{said}");
    // A provider that ends fails the run, which says no value.
    let (_, said) = run("ends", SETTINGS, "lib.features()", false);
    assert!(said.contains("KS_SERVICE"), "{said}");
    assert!(!said.contains("value-of-"), "{said}");
}

#[test]
fn a_provider_without_settings_that_name_one_gets_none() {
    for (label, settings) in [("none", "{}"), ("broken", "{\"keyEnv\": \"SHOP_KEY\"")] {
        let (seen, said) = run(label, settings, "lib.features()", true);
        assert_eq!(values(&seen[0]), [""; 0], "{label}");
        assert!(!said.contains("value-of-"), "{said}");
    }
}

/// A helper of a `parallel` block has a provider of its own.
#[test]
fn a_helper_of_a_parallel_block_gives_the_same() {
    let main = "let r = parallel { a: lib.read(\"a\"), b: lib.read(\"b\") }";
    let (seen, said) = run("helpers", SETTINGS, main, true);
    assert!(seen.len() > 1, "no helper started a provider: {said}");
    for seen in &seen {
        assert_eq!(values(seen), BOTH);
    }
}
