//! `kscript serve --migrate` and `KSCRIPT_SERVE_MIGRATE` run the migrations
//! that wait. Nothing else does with a service that the person names.
#![cfg(all(unix, feature = "ide"))]

use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Output},
};

struct Project(PathBuf);

impl Project {
    /// `command` is the body of `db`, in a package that stands in for
    /// `kscript/database`.
    fn new(name: &str, package: &str, command: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("kscript-migrate-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tool")).unwrap();
        fs::create_dir_all(root.join("database/migrations")).unwrap();
        let project = Self(root.canonicalize().unwrap());
        let mut manifest = json!({"schemaVersion": 1, "dependencies": {}});
        manifest["dependencies"][package] = json!({"path": "tool"});
        project.put("kscript.json", &manifest.to_string());
        let tool = json!({"schemaVersion": 1, "kind": "library", "name": package,
            "version": "1.0.0", "exports": {".": "index.kscript"},
            "commands": {"db": {"program": "command"}}});
        project.put("tool/kscript.json", &tool.to_string());
        project.put(
            "tool/index.kscript",
            &format!("export fn command(words: list<string>): map {{\n    {command}\n}}\n"),
        );
        project.put(
            "database/migrations/0001_one.kscript",
            "export fn one(): int => 1\n",
        );
        project.put("main.kscript", "echo \"ready\"\n");
        project.put("provider", "#!/bin/sh\nexit 1\n");
        let mode = fs::Permissions::from_mode(0o700);
        fs::set_permissions(project.0.join("provider"), mode).unwrap();
        project
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn serve(&self, words: &[&str], variable: Option<&str>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .args(["serve", "main.kscript", "--port", "0"])
            // `--service` takes a full path only.
            .args(words.iter().map(|word| match *word {
                "provider" => self.0.join("provider").into_os_string(),
                word => word.into(),
            }))
            .current_dir(&self.0)
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            .env_remove("KSCRIPT_SERVE_MIGRATE");
        if let Some(value) = variable {
            command.env("KSCRIPT_SERVE_MIGRATE", value);
        }
        command.output().unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SAYS: &str = r#"return {text: "Ran " + words->join(" ")}"#;
const RAN: &str = "Ran migrate --production";
/// The entry never listens, so `serve` ends by itself once the program ran.
const STARTED: &str = "did not listen";
const SERVICE: [&str; 2] = ["--service", "provider"];

fn text(output: &Output) -> String {
    let both = [&output.stdout[..], &output.stderr[..]].concat();
    String::from_utf8_lossy(&both).into_owned()
}

#[test]
fn migrations_run_only_when_asked_for() {
    let project = Project::new("asked", "kscript/database", SAYS);
    for variable in [None, Some(""), Some("0")] {
        let output = project.serve(&SERVICE, variable);
        let said = text(&output);
        assert!(said.contains(STARTED) && !said.contains(RAN), "{said}");
    }
    // A file of the project does not ask, only the flag or the process.
    project.put(".env", "KSCRIPT_SERVE_MIGRATE=1\n");
    let output = project.serve(&SERVICE, None);
    assert!(!text(&output).contains(RAN), "{}", text(&output));
    fs::remove_file(project.0.join(".env")).unwrap();

    for (words, variable) in [
        (&["--service", "provider", "--migrate"][..], None),
        (&SERVICE[..], Some("1")),
    ] {
        let output = project.serve(words, variable);
        let said = text(&output);
        assert!(said.contains(RAN) && said.contains(STARTED), "{said}");
    }
}

#[test]
fn what_cannot_be_migrated_starts_no_server() {
    let refused = |project: &Project, words: &[&str], variable, why: &str| {
        let output = project.serve(words, variable);
        let said = text(&output);
        assert!(!output.status.success(), "{said}");
        assert!(said.contains(why) && !said.contains(STARTED), "{said}");
    };
    let project = Project::new("refused", "kscript/database", SAYS);
    refused(&project, &["--migrate"], None, "needs the service");
    refused(
        &project,
        &["--migrate", "--service", "desktop=/bin/true"],
        None,
        "needs the service",
    );
    refused(
        &project,
        &SERVICE,
        Some("yes"),
        "KSCRIPT_SERVE_MIGRATE is 1 or 0",
    );
    let other = Project::new("other", "acme/database", SAYS);
    refused(&other, &SERVICE, Some("1"), "needs kscript/database");
    let failing = Project::new(
        "failing",
        "kscript/database",
        r#"return {text: "a column is missing", exitCode: 1}"#,
    );
    refused(&failing, &SERVICE, Some("1"), "a migration failed");
}

/// `serve --locked` migrates against the lock as it is, and writes none.
#[test]
fn a_locked_serve_checks_the_lock_for_the_migration() {
    let project = Project::new("locked", "kscript/database", SAYS);
    let kscript = |words: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(words)
            .current_dir(&project.0)
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            .output()
            .unwrap()
    };
    // The served file is not the main program, whose package changes.
    project.put("web.kscript", "echo 1\n");
    fs::create_dir(project.0.join("other")).unwrap();
    let library = json!({"schemaVersion": 1, "kind": "library", "name": "acme/other",
        "version": "1.0.0", "exports": {".": "index.kscript"}});
    project.put("other/kscript.json", &library.to_string());
    project.put("other/index.kscript", "export fn one(): int => 1\n");
    let manifest = json!({"schemaVersion": 1, "dependencies": {
        "kscript/database": {"path": "tool"}, "acme/other": {"path": "other", "pin": null}}});
    let manifest = manifest.to_string().replace(",\"pin\":null", "");
    project.put("kscript.json", &manifest);
    project.put(
        "main.kscript",
        "import \"acme/other\" as other\necho other.one()\n",
    );
    // `serve` reads the lock of development.
    for entry in ["main.kscript", "web.kscript"] {
        for flags in [&[][..], &["--env", "dev"]] {
            assert!(
                kscript(&[&["lock", entry], flags].concat())
                    .status
                    .success()
            );
        }
    }
    let locks =
        || ["kscript.lock", "kscript.dev.lock"].map(|f| fs::read(project.0.join(f)).unwrap());
    let lock = locks();
    let serve = || {
        let service = project.0.join("provider");
        let service = service.to_str().unwrap();
        let words = [
            "serve",
            "web.kscript",
            "--port",
            "0",
            "--migrate",
            "--service",
            service,
            "--locked",
        ];
        text(&kscript(&words))
    };
    let said = serve();
    assert!(said.contains(RAN) && said.contains(STARTED), "{said}");
    project.put("other/index.kscript", "export fn one(): int => 2\n");
    let said = serve();
    assert!(!said.contains(RAN) && !said.contains(STARTED), "{said}");
    assert!(said.contains("KS_LOCK_DRIFT"), "{said}");
    assert_eq!(locks(), lock);
}

/// A production image often has `kscript.lock` alone.
#[test]
fn the_migration_checks_the_lock_of_the_environment() {
    let project = Project::new("production", "kscript/database", SAYS);
    let locked = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["lock", "main.kscript"])
        .current_dir(&project.0)
        .env_remove("KSCRIPT_ENV")
        .output()
        .unwrap();
    assert!(locked.status.success(), "{locked:?}");
    let lock = fs::read(project.0.join("kscript.lock")).unwrap();
    let words = [
        "--migrate",
        "--service",
        "provider",
        "--env",
        "prod",
        "--locked",
    ];
    let said = text(&project.serve(&words, None));
    assert!(said.contains(RAN) && said.contains(STARTED), "{said}");
    assert!(!project.0.join("kscript.dev.lock").exists(), "{said}");
    assert_eq!(fs::read(project.0.join("kscript.lock")).unwrap(), lock);
}
