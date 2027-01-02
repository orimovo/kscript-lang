//! `--service local`: which program it starts, and what it writes. The real
//! `kscript-services` behind it is tested in kscript-libraries.
#![cfg(all(feature = "host", feature = "ide", unix))]
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Place(PathBuf);

fn asset() -> String {
    let cpu = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    format!("kscript-services-{}-{cpu}", std::env::consts::OS)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Place {
    /// A folder with `kscript`, the program beside it, and a project.
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let root = root.join(format!("ks-local-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("app/deep")).unwrap();
        let place = Self(root);
        crate::support::copy_program(env!("CARGO_BIN_EXE_kscript"), place.at("bin/kscript"));
        place.release(b"provider");
        fs::create_dir(place.at("app/clock")).unwrap();
        place.put(
            "app/kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/clock":{"path":"clock","host":["clock"]}}}"#,
        );
        place.put(
            "app/clock/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/clock","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
        );
        // Only a program that asks something of its host takes host options.
        place.put(
            "app/clock/index.kscript",
            "export fn now(): int => hostClock()\n",
        );
        for main in ["app/main.kscript", "app/deep/main.kscript"] {
            place.put(
                main,
                "import \"acme/clock\" as clock\necho clock.now() > 0\n",
            );
        }
        for folder in ["app", "app/deep"] {
            let output = Command::new(place.at("bin/kscript"))
                .current_dir(place.at(folder))
                .env_remove("KSCRIPT_ENV")
                .args(["lock", "main.kscript"])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        place
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn made(&self) -> PathBuf {
        self.at("app/.kscript/services")
    }

    fn put(&self, path: &str, text: &str) {
        fs::write(self.at(path), text).unwrap();
    }

    /// The program, and a release that lists it.
    fn release(&self, program: &[u8]) {
        fs::write(self.at("bin/kscript-services"), program).unwrap();
        let catalogue = json!({"schemaVersion":1,"files":{}}).to_string();
        self.put("bin/kscript-libraries-v1.json", &catalogue);
        let index = json!({"schemaVersion":1,"registry":"orimovo/kscript-libraries","channel":"stable",
            "tag":"catalog/1.1","sha256":{"kscript-libraries-v1.json":digest(catalogue.as_bytes()),asset():digest(program)}});
        self.put("bin/kscript-registry-v1.json", &index.to_string());
    }

    fn run(&self, folder: &str, args: &[&str]) -> Output {
        Command::new(self.at("bin/kscript"))
            .current_dir(self.at(folder))
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .args(["--service", "local"])
            .output()
            .unwrap()
    }

    fn ok(&self) -> Output {
        let output = self.run("app", &["run", "main.kscript"]);
        assert!(output.status.success(), "{output:?}");
        output
    }

    fn refused(&self, args: &[&str]) {
        let output = self.run("app", args);
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(data["diagnostics"][0]["code"], "KS_LOCAL_SERVICE", "{data}");
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

const RUN: [&str; 2] = ["run", "main.kscript"];

/// The tests of a library read every source file of the folder, so a folder
/// named like one, `.kscript`, must not appear in it.
#[test]
fn a_test_run_with_the_installed_program_writes_nothing_into_the_project() {
    let place = Place::new("test-writes");
    place.run("app", &["test", "--service", "local"]);
    assert!(!place.at("app/.kscript").exists());
}

#[test]
fn a_project_gets_one_store_that_only_its_owner_can_open() {
    let place = Place::new("made");
    assert!(!place.ok().stderr.is_empty());
    // Said once, and the same store from every folder of the project.
    assert!(place.ok().stderr.is_empty());
    for (folder, args) in [("app/deep", RUN), (".", ["run", "app/main.kscript"])] {
        let output = place.run(folder, &args);
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
    }
    let made = place.made();
    assert!(!place.at("app/deep/.kscript").exists());
    let settings = fs::read(made.join("kscript-services.json")).unwrap();
    let settings: Value = serde_json::from_slice(&settings).unwrap();
    assert_eq!(settings, json!({"jobs":made.join("jobs.sqlite")}));
    assert_eq!(
        fs::read(made.join("kscript-services")).unwrap(),
        b"provider"
    );
    assert_eq!(fs::read_to_string(made.join(".gitignore")).unwrap(), "*\n");
    assert_eq!(mode(&made), 0o700);
    for file in fs::read_dir(&made).unwrap() {
        let file = file.unwrap();
        let program = file.file_name() == "kscript-services";
        assert_eq!(mode(&file.path()), if program { 0o700 } else { 0o600 });
    }
}

#[test]
fn a_program_that_the_release_does_not_list_never_starts() {
    let place = Place::new("other");
    fs::write(place.at("bin/kscript-services"), b"other").unwrap();
    place.refused(&RUN);
    fs::remove_file(place.at("bin/kscript-services")).unwrap();
    // Neither one of the project, nor one on the path.
    place.put("app/kscript-services", "provider");
    place.refused(&RUN);
    symlink(
        place.at("app/kscript-services"),
        place.at("bin/kscript-services"),
    )
    .unwrap();
    place.refused(&RUN);
    fs::remove_file(place.at("bin/kscript-services")).unwrap();
    place.release(b"provider");
    fs::remove_file(place.at("bin/kscript-registry-v1.json")).unwrap();
    place.refused(&RUN);
    assert!(!place.at("app/.kscript").exists());
    // An index of another catalogue says nothing.
    place.release(b"provider");
    place.put(
        "bin/kscript-libraries-v1.json",
        r#"{"schemaVersion":1,"files":{"a":"b"}}"#,
    );
    assert!(!place.run("app", &RUN).status.success());
}

#[test]
fn what_a_project_brings_along_is_replaced_or_refused() {
    let place = Place::new("brought");
    place.ok();
    let made = place.made();
    let read = |name: &str| fs::read(made.join(name)).unwrap();
    let settings = read("kscript-services.json");
    fs::write(made.join("kscript-services"), b"#!/bin/sh\n").unwrap();
    fs::write(
        made.join("kscript-services.json"),
        br#"{"database":"/etc/x"}"#,
    )
    .unwrap();
    for (path, mode) in [
        ("", 0o755),
        ("jobs.sqlite", 0o644),
        ("kscript-services.json", 0o666),
    ] {
        fs::set_permissions(made.join(path), fs::Permissions::from_mode(mode)).unwrap();
    }
    place.ok();
    assert_eq!(read("kscript-services"), b"provider");
    assert_eq!(read("kscript-services.json"), settings);
    assert_eq!(
        (mode(&made), mode(&made.join("jobs.sqlite"))),
        (0o700, 0o600)
    );
    // A link to a file, to a folder, and a second name of a file.
    let aside = place.at("aside");
    let outer = place.at("app/.kscript");
    for name in [
        "jobs.sqlite",
        "jobs.sqlite-wal",
        "kscript-services",
        "kscript-services.json",
        ".gitignore",
    ] {
        let path = made.join(name);
        fs::write(&path, b"").unwrap();
        fs::rename(&path, &aside).unwrap();
        symlink(&aside, &path).unwrap();
        place.refused(&RUN);
        fs::remove_file(&path).unwrap();
        fs::hard_link(&aside, &path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().nlink(), 2);
        place.refused(&RUN);
        fs::remove_file(&aside).unwrap();
    }
    for path in [&made, &outer] {
        fs::rename(path, &aside).unwrap();
        symlink(&aside, path).unwrap();
        place.refused(&RUN);
        fs::remove_file(path).unwrap();
        fs::write(path, b"").unwrap();
        place.refused(&RUN);
        fs::remove_file(path).unwrap();
        fs::rename(&aside, path).unwrap();
    }
    place.ok();
}

#[test]
fn it_is_for_development_and_out_of_reach_of_an_edit() {
    let place = Place::new("where");
    let production = |shell: Option<&str>, args: &[&str]| {
        let mut command = Command::new(place.at("bin/kscript"));
        command.current_dir(place.at("app"));
        command.env_remove("KSCRIPT_ENV");
        if let Some(name) = shell {
            command.env("KSCRIPT_ENV", name);
        }
        let output = command.args([&RUN[..], args].concat()).output().unwrap();
        let data: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
        let refused = data["diagnostics"][0]["code"] == "KS_LOCAL_SERVICE";
        // Refused before anything of it is there.
        assert_eq!(refused, !place.made().exists(), "{args:?} {data}");
        let _ = fs::remove_dir_all(place.at("app/.kscript"));
        refused
    };
    let local = ["--service", "local"];
    let with = |name: &'static str| ["--service", "local", "--env", name];
    assert!(production(Some("prod"), &local));
    assert!(production(None, &with("prod")));
    assert!(production(None, &["--env", "prod", "--service", "local"]));
    // One name does not take back the other.
    assert!(production(Some("prod"), &with("dev")));
    assert!(!production(Some("dev"), &local) && !production(None, &with("dev")));
    assert!(!production(None, &["--env", "dev", "--service", "local"]));
    // The settings of the project choose it too.
    values(&place, "KSCRIPT_ENV=prod\n", 0o600);
    assert!(production(None, &local));
    assert!(!production(None, &with("dev")));
    let plain = fs::read_to_string(place.at("app/kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&plain).unwrap();
    manifest["environments"] = json!({"production":{},"staging":{}});
    place.put("app/kscript.json", &manifest.to_string());
    values(&place, "KSCRIPT_ENV=production\n", 0o600);
    assert!(production(None, &local));
    fs::remove_file(place.at("app/.env")).unwrap();
    assert!(production(None, &with("production")));
    assert!(production(Some("production"), &local));
    assert!(!production(Some("staging"), &local) && !production(None, &with("staging")));
    place.put("app/kscript.json", &plain);
    // `queue` takes no `--env`, and says so before it makes a file.
    place.refused(&["queue", "failed", "--env", "dev", "--service", "local"]);
    // Before anything is prepared, and also for a program that another one starts.
    for name in ["prod", "production"] {
        fs::write(place.at("app/.env"), format!("KSCRIPT_ENV={name}\n")).unwrap();
        place.refused(&RUN);
        place.refused(&["schedule"]);
        // A word of the scheduled program is no environment.
        place.refused(&["schedule", "--service", "local", "--", "--env", "x"]);
    }
    fs::remove_file(place.at("app/.env")).unwrap();
    place.refused(&["build", "main.kscript", "--out", "x"]);
    for folder in ["app", "."] {
        let folder = place.at(folder);
        place.refused(&["run", "main.kscript", "--edit", folder.to_str().unwrap()]);
    }
    assert!(!place.at("app/.kscript").exists());
    // Behind `--` it is a word of the script, which takes none.
    let output = place.run("app", &["run", "main.kscript", "--"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!place.at("app/.kscript").exists());
    let deep = place.at("app/deep");
    let output = place.run(
        "app",
        &["run", "main.kscript", "--edit", deep.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
}

/// Two more packages, which only the manifest names.
fn with_stores(place: &Place) {
    for name in ["sql", "shared"] {
        let folder = format!("app/{name}");
        fs::create_dir_all(place.at(&folder)).unwrap();
        let manifest = json!({"schemaVersion":1,"name":format!("kscript/{name}"),"kind":"library",
            "version":"1.0.0","exports":{".":"index.kscript"}});
        place.put(&format!("{folder}/kscript.json"), &manifest.to_string());
        place.put(
            &format!("{folder}/index.kscript"),
            "export fn one(): int => 1\n",
        );
    }
    place.put(
        "app/kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/clock":{"path":"clock","host":["clock"]},
            "kscript/sql":{"path":"sql"},"kscript/shared":{"path":"shared"}}}"#,
    );
}

fn values(place: &Place, text: &str, mode: u32) {
    let path = place.at("app/.env");
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
}

fn settings(place: &Place) -> Value {
    serde_json::from_slice(&fs::read(place.made().join("kscript-services.json")).unwrap()).unwrap()
}

#[test]
fn a_project_gets_the_stores_that_its_packages_need() {
    let place = Place::new("stores");
    with_stores(&place);
    place.ok();
    let made = place.made();
    let expected = json!({"jobs":made.join("jobs.sqlite"),"database":made.join("database.sqlite"),
        "shared":{"path":made.join("shared.sqlite")}});
    assert_eq!(settings(&place), expected);
    for name in ["jobs", "database", "shared"] {
        assert_eq!(mode(&made.join(format!("{name}.sqlite"))), 0o600);
    }
    // A variable of the shell never names a database.
    let output = Command::new(place.at("bin/kscript"))
        .current_dir(place.at("app"))
        .env("DATABASE_URL", "postgresql://app@127.0.0.1:1/shell")
        .args(["run", "main.kscript", "--service", "local"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(settings(&place), expected);
}

/// `--service local` offered no `kscript/crypto`, so a program could hash no
/// password outside `kscript test`.
#[test]
fn a_project_that_hashes_gets_the_crypto_of_the_service() {
    for package in ["kscript/crypto", "kscript/orm"] {
        let place = Place::new(if package.ends_with("orm") {
            "orm"
        } else {
            "crypto"
        });
        let folder = package.replace('/', "-");
        fs::create_dir_all(place.at(&format!("app/{folder}"))).unwrap();
        place.put(
            &format!("app/{folder}/kscript.json"),
            &json!({"schemaVersion":1,"name":package,"kind":"library",
                "version":"1.0.0","exports":{".":"index.kscript"}})
            .to_string(),
        );
        place.put(
            &format!("app/{folder}/index.kscript"),
            "export fn on(): bool => true\n",
        );
        place.put(
            "app/kscript.json",
            &format!(
                r#"{{"schemaVersion":1,"dependencies":{{"acme/clock":{{"path":"clock","host":["clock"]}},
                    "{package}":{{"path":"{folder}"}}}}}}"#
            ),
        );
        let lock = Command::new(place.at("bin/kscript"))
            .current_dir(place.at("app"))
            .env_remove("KSCRIPT_ENV")
            .args(["lock", "main.kscript"])
            .output()
            .unwrap();
        assert!(lock.status.success(), "{lock:?}");
        place.ok();
        assert_eq!(settings(&place)["crypto"], true, "{package}");
    }
}

#[test]
fn only_a_private_file_names_a_database_and_only_on_this_machine() {
    let place = Place::new("env");
    with_stores(&place);
    let secret = "a\"b%c@d/e:f";
    let good = "DATABASE_URL=postgresql://app@127.0.0.1:5432/shop?sslmode=disable\n";
    let password = format!("DATABASE_PASSWORD='{secret}'\n");
    values(&place, &format!("{good}{password}"), 0o600);
    let output = place.ok();
    let written = "postgresql://app:a%22b%25c%40d%2Fe%3Af@127.0.0.1:5432/shop?sslmode=disable";
    assert_eq!(settings(&place)["database"], written);
    let shown = |output: &Output| {
        let text = [&output.stdout[..], &output.stderr[..]].concat();
        let text = String::from_utf8(text).unwrap();
        text.contains("%22b") || text.contains("a\"b") || text.contains("a\\\"b")
    };
    assert!(!shown(&output) && !output.stderr.is_empty());
    assert_eq!(mode(&place.made().join("kscript-services.json")), 0o600);
    assert!(!place.made().join("database.sqlite").exists());
    assert!(place.ok().stderr.is_empty());
    // A failure names the case by its number: the text of the file holds a password.
    let mut case = 0;
    let mut refused = |text: &str, mode: u32| {
        case += 1;
        values(&place, text, mode);
        let output = place.run("app", &RUN);
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            data["diagnostics"][0]["code"], "KS_LOCAL_SERVICE",
            "case {case}"
        );
        assert!(!shown(&output), "case {case}");
    };
    for mode in [0o644, 0o640, 0o604] {
        refused(&format!("{good}{password}"), mode);
    }
    for address in [
        "postgresql://app@db.example.org:5432/shop",
        "postgresql://app@10.0.0.1:5432/shop",
        "postgresql://app@0.0.0.0:5432/shop",
        "postgresql://app@localhost:5432/shop",
        "postgresql://app@127.0.0.1/shop",
        "postgresql://app@127.0.0.1:5432@db.example.org/shop",
        "postgresql://app:own@127.0.0.1:5432/shop",
        "postgresql://127.0.0.1:5432/shop",
        "postgresql:///shop?host=db.example.org",
        "postgresql://app@127.0.0.1:5432/shop?host=db.example.org",
        "postgresql://app@127.0.0.1:5432/shop?hostaddr=10.0.0.1&sslmode=disable",
        "postgresql://app@127.0.0.1:5432/shop?sslmode=disable&password=a%22b",
        "postgresql://app@127.0.0.1:5432/shop?user=a%22b",
        "mysql://app@db.example.org:3306/shop",
        "mariadb://app@10.0.0.1:3306/shop",
        "mysql://app@127.0.0.1/shop",
        "mysql://app@127.0.0.1:3306/shop?ssl-mode=disabled",
        "mysql://app:own@127.0.0.1:3306/shop",
        "redis://app@127.0.0.1:6379/shop",
        "\"postgresql://app@127.0.0.1:5432/shop",
    ] {
        refused(&format!("DATABASE_URL={address}\n{password}"), 0o600);
    }
    // A second name of the file, and a link to it.
    values(&place, &format!("{good}{password}"), 0o600);
    fs::hard_link(place.at("app/.env"), place.at("aside")).unwrap();
    place.refused(&RUN);
    fs::remove_file(place.at("app/.env")).unwrap();
    symlink(place.at("aside"), place.at("app/.env")).unwrap();
    // Neither a link nor a folder is passed over for another database.
    let made = fs::read(place.made().join("kscript-services.json")).unwrap();
    let stopped = || {
        let output = place.run("app", &RUN);
        assert!(!output.status.success() && !shown(&output), "{output:?}");
        let now = fs::read(place.made().join("kscript-services.json")).unwrap();
        assert!(now == made);
    };
    stopped();
    fs::remove_file(place.at("app/.env")).unwrap();
    fs::create_dir(place.at("app/.env")).unwrap();
    stopped();
    fs::remove_dir(place.at("app/.env")).unwrap();
    symlink(place.at("nowhere"), place.at("app/.env")).unwrap();
    stopped();
    // Without a name the project has its own file again.
    fs::remove_file(place.at("app/.env")).unwrap();
    values(&place, "DATABASE_URL=\n", 0o644);
    place.ok();
    assert_eq!(
        settings(&place)["database"],
        json!(place.made().join("database.sqlite"))
    );
}

#[test]
fn a_project_with_accounts_gets_a_private_store_and_outbox_for_them() {
    let place = Place::new("accounts");
    fs::create_dir(place.at("app/auth")).unwrap();
    place.put(
        "app/auth/kscript.json",
        r#"{"schemaVersion":1,"name":"kscript/auth","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    );
    place.put("app/auth/index.kscript", "export fn on(): bool => true\n");
    place.put(
        "app/kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/clock":{"path":"clock","host":["clock"]},"kscript/auth":{"path":"auth"}}}"#,
    );
    let lock = Command::new(place.at("bin/kscript"))
        .current_dir(place.at("app"))
        .env_remove("KSCRIPT_ENV")
        .args(["lock", "main.kscript"])
        .output()
        .unwrap();
    assert!(lock.status.success(), "{lock:?}");
    place.ok();
    let made = place.made();
    let settings = fs::read(made.join("kscript-services.json")).unwrap();
    let settings: Value = serde_json::from_slice(&settings).unwrap();
    assert_eq!(settings["identity"], json!(made.join("identity.sqlite")));
    assert_eq!(settings["recoveryOutbox"], json!(made.join("outbox")));
    // It mails nobody, and its links open on this computer.
    assert_eq!(settings["accountMail"]["site"], "http://localhost");
    assert!(settings["accountMail"].get("mailer").is_none());
    // Without servers of its own the provider only shows the other letters.
    assert!(settings.get("mail").is_none());
    assert_eq!(settings["passkeys"], json!({ "recoveryHours": 0 }));
    assert_eq!(mode(&made.join("outbox")), 0o700);
    fs::set_permissions(made.join("outbox"), fs::Permissions::from_mode(0o755)).unwrap();
    place.ok();
    assert_eq!(mode(&made.join("outbox")), 0o700);
    // Whoever is not on this computer has no use of them.
    place.refused(&["serve", "main.kscript", "--listen-public", "0.0.0.0:0"]);
    // A folder or a store of somebody else's choice.
    let aside = place.at("aside");
    fs::create_dir(&aside).unwrap();
    fs::remove_dir(made.join("outbox")).unwrap();
    symlink(&aside, made.join("outbox")).unwrap();
    place.refused(&RUN);
    fs::remove_file(made.join("outbox")).unwrap();
    symlink(aside.join("store"), made.join("identity.sqlite")).unwrap();
    place.refused(&RUN);
    fs::remove_file(made.join("identity.sqlite")).unwrap();
    place.ok();
}

#[test]
fn production_gets_none_wherever_its_name_stands() {
    let place = Place::new("production");
    for name in ["prod", "production"] {
        place.refused(&["run", "main.kscript", "--env", name]);
        let output = Command::new(place.at("bin/kscript"))
            .current_dir(place.at("app"))
            .env("KSCRIPT_ENV", name)
            .args(["run", "main.kscript", "--service", "local", "--env", "dev"])
            .output()
            .unwrap();
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(data["diagnostics"][0]["code"], "KS_LOCAL_SERVICE", "{data}");
    }
    // The flag may stand before the service or behind it.
    let lock = Command::new(place.at("bin/kscript"))
        .current_dir(place.at("app"))
        .env_remove("KSCRIPT_ENV")
        .args(["lock", "main.kscript", "--env", "local"])
        .output()
        .unwrap();
    assert!(lock.status.success(), "{lock:?}");
    let output = place.run("app", &["run", "main.kscript", "--env", "local"]);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn an_environment_that_extends_production_is_production() {
    crate::support::needs_released_catalogue!();
    let place = Place::new("extends");
    place.put(
        "app/environments.kscript",
        r#"import "kscript/run" as environment
environment here(default) { run(as: script) }
environment production { run(as: script) }
environment live(extends: production) { run(as: script) }
environment later(extends: live) { run(as: script) }"#,
    );
    for words in [
        &["lib", "add", "kscript/run"][..],
        &["deploy", "--lock"],
        &["lock", "main.kscript"],
    ] {
        // The one of the test has the real packages.
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        let output = command.current_dir(place.at("app")).args(words).output();
        assert!(output.as_ref().unwrap().status.success(), "{output:?}");
    }
    // `schedule` hands the file to another program, and reads no launch setup.
    for words in [&RUN[..], &["schedule"], &["schedule", "main.kscript"]] {
        for name in ["live", "later"] {
            place.refused(&[words, &["--env", name]].concat());
            place.put("app/.env", &format!("KSCRIPT_ENV={name}\n"));
            place.refused(words);
            fs::remove_file(place.at("app/.env")).unwrap();
            assert!(!place.at("app/.kscript").exists(), "{words:?} {name}");
        }
    }
    place.put("app/.env", "KSCRIPT_ENV=here\n");
    place.ok();
    fs::remove_file(place.at("app/.env")).unwrap();
    fs::remove_dir_all(place.at("app/.kscript")).unwrap();
    let all = [&["schedule"][..], &["shell"], &["worker"], &RUN];
    // The shell of a production host cannot be talked into another one.
    for words in all {
        let output = Command::new(place.at("bin/kscript"))
            .current_dir(place.at("app"))
            .env("KSCRIPT_ENV", "live")
            .args([words, &["--service", "local", "--env", "here"]].concat())
            .output()
            .unwrap();
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(data["diagnostics"][0]["code"], "KS_LOCAL_SERVICE", "{data}");
    }
    // Its file is here, so it runs without being named.
    place.put("app/.env.live", "");
    for words in all {
        place.refused(words);
    }
    assert!(!place.at("app/.kscript").exists());
}

// `config({jobs: "NAME"})` of an environment picks the file of its queue, for
// the commands that a launch setup starts and for the others.
#[test]
fn an_environment_names_the_queue_file_it_uses() {
    crate::support::needs_released_catalogue!();
    let place = Place::new("queue");
    place.put(
        "app/environments.kscript",
        r#"import "kscript/run" as environment
environment here(default) { run(as: script) }
environment mail { run(as: script); config({jobs: "mail"}) }
environment path { run(as: script); config({jobs: "../mail"}) }
environment address { run(as: script); config({jobs: "redis://127.0.0.1:6379"}) }
environment taken { run(as: script); config({jobs: "identity"}) }
environment theirs { run(as: script); config({jobs: "kscript-services-state"}) }"#,
    );
    for words in [
        &["lib", "add", "kscript/run"][..],
        &["deploy", "--lock"],
        &["lock", "main.kscript"],
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        let output = command.current_dir(place.at("app")).args(words).output();
        assert!(output.as_ref().unwrap().status.success(), "{output:?}");
    }
    place.ok();
    let made = place.made();
    assert_eq!(settings(&place), json!({"jobs": made.join("jobs.sqlite")}));
    let own = made.join("queue-mail");
    for words in [&RUN[..], &["schedule", "main.kscript"]] {
        let _ = fs::remove_dir_all(&own);
        let words = [words, &["--env", "mail", "--service", "local"]].concat();
        place.run("app", &words);
        let read = fs::read(own.join("kscript-services.json"));
        let read: Value = serde_json::from_slice(&read.expect("settings")).unwrap();
        assert_eq!(read, json!({"jobs": made.join("mail.sqlite")}), "{words:?}");
        assert_eq!(mode(&own), 0o700);
        assert_eq!(mode(&made.join("mail.sqlite")), 0o600);
    }
    // The one of the other environment is as it was.
    assert_eq!(settings(&place), json!({"jobs": made.join("jobs.sqlite")}));
    for name in ["path", "address", "taken", "theirs"] {
        place.refused(&[&RUN[..], &["--env", name]].concat());
    }
    // A service of your own has settings of its own, and the note says so.
    let note = "config({jobs: ..}) is not used";
    for (name, said) in [("mail", true), ("here", false)] {
        let output = Command::new(place.at("bin/kscript"))
            .current_dir(place.at("app"))
            .env_remove("KSCRIPT_ENV")
            .args(RUN)
            .args(["--env", name, "--service"])
            .arg(place.at("bin/kscript-services"))
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(errors.contains(note), said, "{name} {output:?}");
    }
    // `schedule` starts its program again for each round, and says it once.
    place.put("app/schedule.kscript", "echo 1\n");
    let output = Command::new(place.at("bin/kscript"))
        .current_dir(place.at("app"))
        .env_remove("KSCRIPT_ENV")
        .args(["schedule", "--env", "mail", "--service"])
        .arg(place.at("bin/kscript-services"))
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(errors.matches(note).count(), 1, "{output:?}");
}

// The provider itself keeps to the origins, so what it is started with is the
// guard.
#[test]
fn connect_host_starts_the_service_beside_kscript_for_those_hosts_only() {
    let place = Place::new("connect");
    let run = |more: &[&str]| {
        Command::new(place.at("bin/kscript"))
            .current_dir(place.at("app"))
            .env_remove("KSCRIPT_ENV")
            .args(["run", "main.kscript"])
            .args(more)
            .output()
            .unwrap()
    };
    let two = [
        "--connect-host",
        "b.example.com:8443",
        "--connect-host",
        "a.test",
    ];
    let output = run(&two);
    assert!(output.status.success(), "{output:?}");
    let made = fs::read_dir(place.at("app/.kscript"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("connect-")
        })
        .unwrap();
    let settings = fs::read_to_string(made.join("kscript-services.json")).unwrap();
    assert_eq!(
        settings,
        r#"{"origins":["https://a.test","https://b.example.com:8443"]}"#
    );
    assert_eq!(
        fs::read(made.join("kscript-services")).unwrap(),
        b"provider"
    );
    for refused in [
        &["--connect-host", "https://a.test"][..],
        &["--connect-host", "A.test"],
        &["--connect-host", "*.test"],
        &["--connect-host", "a.test/x"],
        &["--connect-host", "a.test@b.test"],
        &["--connect-host"],
        &["--connect-host", "a.test", "--service", "local"],
    ] {
        let output = run(refused);
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        let code = &data["diagnostics"][0]["code"];
        assert_eq!(code, "KS_LOCAL_SERVICE", "{refused:?} {data}");
    }
    let alone = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["--connect-host", "a.test"])
        .output()
        .unwrap();
    let data: Value = serde_json::from_slice(&alone.stdout).unwrap();
    assert_eq!(data["diagnostics"][0]["code"], "KS_USAGE", "{data}");
}
