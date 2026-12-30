#![cfg(feature = "ide")]

use crate::support;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
};

const FILE: &str = "kscript-libraries-v1.json";

// Give each candidate a distinct source so a successful add identifies its origin.
fn source(origin: &str) -> String {
    format!("export fn origin(): string => '{origin}'")
}

fn catalogue(origin: &str) -> String {
    let manifest = json!({
        "schemaVersion": 1, "kind": "library", "name": "kscript/probe",
        "version": "1.0.0", "exports": {".": "src/index.kscript"}
    });
    json!({"schemaVersion": 1, "files": {
        "kscript-probe/kscript.json": manifest.to_string(),
        "kscript-probe/src/index.kscript": source(origin)
    }})
    .to_string()
}

struct Sandbox(PathBuf);
impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn only_an_unmanaged_cli_without_a_sibling_accepts_an_absolute_catalogue() {
    let root = env::temp_dir().join(format!("ks-catalogue-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let _sandbox = Sandbox(root.clone());
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let cli = bin.join(format!("kscript{}", env::consts::EXE_SUFFIX));
    support::copy_program(env!("CARGO_BIN_EXE_kscript"), &cli);
    let external = root.join("external.json");
    fs::write(&external, catalogue("external")).unwrap();
    let sibling = bin.join(FILE);

    let probe = |case: &str, setting: Option<&Path>, expected: Option<&str>| {
        let cwd = root.join(case);
        fs::create_dir(&cwd).unwrap();
        fs::write(cwd.join(FILE), catalogue("project")).unwrap();
        let mut command = Command::new(&cli);
        command
            .current_dir(&cwd)
            .env("KSCRIPT_HOME", &root)
            .env_remove("KSCRIPT_ENV")
            .env_remove("KSCRIPT_CATALOG")
            .args(["lib", "add", "kscript/probe"]);
        if let Some(path) = setting {
            command.env("KSCRIPT_CATALOG", path);
        }
        let output = command.output().unwrap();
        assert_eq!(
            output.status.success(),
            expected.is_some(),
            "{case}: {output:?}"
        );
        if let Some(origin) = expected {
            let installed = cwd.join("libraries/kscript-probe/src/index.kscript");
            assert_eq!(
                fs::read_to_string(installed).unwrap(),
                source(origin),
                "{case}"
            );
        } else {
            let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(reply["diagnostics"][0]["code"], "KS_CATALOG", "{case}");
            for name in ["libraries", "kscript.json", "kscript.libs.lock"] {
                assert!(!cwd.join(name).exists(), "{case} wrote {name}");
            }
        }
    };

    probe("cwd", None, None);
    probe("relative", Some(Path::new(FILE)), None);
    probe("absolute", Some(&external), Some("external"));
    fs::write(&sibling, catalogue("sibling")).unwrap();
    probe("unmanaged", Some(&external), Some("sibling"));

    fs::write(bin.join(".kscript-install"), env!("CARGO_PKG_VERSION")).unwrap();
    probe("managed", Some(&external), Some("sibling"));
    fs::remove_file(&sibling).unwrap();
    probe("missing", Some(&external), None);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&external, &sibling).unwrap();
        probe("symlink", Some(&external), None);
        fs::remove_file(&sibling).unwrap();
    }
    for (case, contents) in [
        ("malformed", "{"),
        ("schema", r#"{"schemaVersion":2,"files":{}}"#),
        ("invalid-files", r#"{"schemaVersion":1,"files":[]}"#),
    ] {
        fs::write(&sibling, contents).unwrap();
        probe(case, Some(&external), None);
    }
    // Trailing whitespace keeps the JSON valid so only the size limit rejects it.
    let mut large = catalogue("large").into_bytes();
    large.resize(16 * 1024 * 1024, b' ');
    fs::write(&sibling, large).unwrap();
    probe("large", Some(&external), Some("large"));
    let mut oversized = catalogue("oversized").into_bytes();
    oversized.resize(16 * 1024 * 1024 + 1, b' ');
    fs::write(&sibling, oversized).unwrap();
    probe("oversized", Some(&external), None);
}

#[test]
fn lib_add_reports_an_unmet_compiler_range_before_writing() {
    let root = env::temp_dir().join(format!("ks-catalogue-range-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let _sandbox = Sandbox(root.clone());
    let add = |range: &str| {
        let manifest = json!({
            "schemaVersion": 1, "kind": "library", "name": "kscript/probe",
            "version": "1.0.0", "kscript": range, "exports": {".": "src/index.kscript"}
        });
        let data = json!({"schemaVersion": 1, "files": {
            "kscript-probe/kscript.json": manifest.to_string(),
            "kscript-probe/src/index.kscript": source("ranged")
        }});
        let cwd = root.join(range.replace(['>', '=', '<', ' ', '*', '.'], "_"));
        fs::create_dir(&cwd).unwrap();
        let catalogue = root.join(format!(
            "{}.json",
            cwd.file_name().unwrap().to_str().unwrap()
        ));
        fs::write(&catalogue, data.to_string()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&cwd)
            .env("KSCRIPT_HOME", &root)
            .env("KSCRIPT_CATALOG", &catalogue)
            .env_remove("KSCRIPT_ENV")
            .args(["lib", "add", "kscript/probe"])
            .output()
            .unwrap();
        (cwd, output)
    };
    let (cwd, output) = add(">=999.0.0");
    assert!(!output.status.success());
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let diagnostic = &reply["diagnostics"][0];
    assert_eq!(diagnostic["code"], "KS_PACKAGE_VERSION");
    assert_eq!(diagnostic["required"], ">=999.0.0");
    assert_eq!(diagnostic["compiler"], env!("CARGO_PKG_VERSION"));
    for name in ["libraries", "kscript.json", "kscript.libs.lock"] {
        assert!(!cwd.join(name).exists(), "wrote {name}");
    }
    let (cwd, output) = add(&format!(">={}", env!("CARGO_PKG_VERSION")));
    assert!(output.status.success(), "{output:?}");
    assert!(cwd.join("libraries/kscript-probe/kscript.json").is_file());
}
