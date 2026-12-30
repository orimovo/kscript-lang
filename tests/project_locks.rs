//! One lock for a project: the version and digests of each package file, and
//! the digest of kscript.json. A plain run writes it and `--locked` wants it
//! exact. It holds no right.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const LOCK: &str = "kscript.lock";
const DEV: &str = "kscript.dev.lock";
const DISK: &str = "import \"acme/disk\" as disk\necho disk.one()\n";

struct Project(PathBuf);

/// What a command answered, and what it said on standard error.
struct Answer {
    data: Value,
    said: String,
}

impl Answer {
    fn code(&self) -> &str {
        self.data["diagnostics"][0]["code"].as_str().unwrap_or("")
    }
    fn fault(&self) -> &Value {
        &self.data["diagnostics"][0]
    }
    fn ok(self) -> Self {
        assert_eq!(self.data["diagnostics"], Value::Null, "{}", self.data);
        self
    }
}

impl Project {
    /// `main.kscript` uses acme/plain. `scripts/import.kscript` uses acme/disk,
    /// which may read files. acme/mid imports acme/disk and holds no right.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-locks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.manifest(json!(["read"]));
        for (name, source, dependencies) in [
            ("plain", "export fn one(): int => 1\n", json!({})),
            ("other", "export fn one(): int => 2\n", json!({})),
            (
                "disk",
                "export fn load(): string => hostRead('a')\nexport fn one(): int => 3\n",
                json!({}),
            ),
            (
                "mid",
                "import \"acme/disk\" as disk\nexport fn one(): int => 4\n",
                json!({"acme/disk":{"shared":true}}),
            ),
        ] {
            p.library(name, dependencies);
            p.write(&format!("libs/{name}/index.kscript"), source);
        }
        p.write(
            "main.kscript",
            "import \"acme/plain\" as plain\necho plain.one()\n",
        );
        p.write("scripts/import.kscript", DISK);
        p
    }

    fn library(&self, name: &str, dependencies: Value) {
        let manifest = json!({"schemaVersion":1,"name":format!("acme/{name}"),"kind":"library",
            "version":"1.0.0","exports":{".":"index.kscript"},"dependencies":dependencies});
        self.write(&format!("libs/{name}/kscript.json"), &manifest.to_string());
    }

    /// The project's manifest, with the rights of acme/disk.
    fn manifest(&self, host: Value) {
        self.write(
            "kscript.json",
            &json!({"schemaVersion":1,"dependencies":{
                "acme/plain":{"path":"libs/plain"},"acme/other":{"path":"libs/other"},
                "acme/disk":{"path":"libs/disk","host":host},"acme/mid":{"path":"libs/mid"}
            }})
            .to_string(),
        );
    }

    fn write(&self, file: &str, source: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn run(&self, args: &[&str]) -> Answer {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        Answer {
            data: serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}")),
            said: String::from_utf8(out.stderr).unwrap(),
        }
    }

    fn text(&self, lock: &str) -> String {
        fs::read_to_string(self.0.join(lock)).unwrap()
    }

    fn lock(&self, lock: &str) -> Value {
        serde_json::from_str(&self.text(lock)).unwrap()
    }

    /// The command that a refusal names, as arguments.
    fn advised(fault: &Value) -> Vec<String> {
        let help = fault["help"].as_str().unwrap();
        let (_, rest) = help.rsplit_once(" kscript ").unwrap();
        rest.split_whitespace().map(str::to_owned).collect()
    }

    fn follow(&self, fault: &Value) {
        let advised = Self::advised(fault);
        let args: Vec<&str> = advised.iter().map(String::as_str).collect();
        self.run(&args).ok();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<_> = value.as_object().unwrap().keys().collect();
    keys.sort();
    keys.into_iter().map(String::as_str).collect()
}

const IMPORT: &str = "scripts/import.kscript";

fn files(lock: &Value) -> Vec<&str> {
    keys(&lock["files"])
}

#[test]
fn a_lock_holds_versions_and_digests_and_no_right() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let lock = p.lock(LOCK);
    assert_eq!(keys(&lock), ["files", "manifest", "schemaVersion"]);
    assert_eq!(lock["schemaVersion"], 3);
    assert_eq!(files(&lock), ["libs/plain/index.kscript"]);
    p.run(&["lock", IMPORT]).ok();
    let lock = p.lock(LOCK);
    let disk = &lock["files"]["libs/disk/index.kscript"];
    assert_eq!(keys(disk), ["manifestSha256", "name", "sha256", "version"]);
    assert_eq!(disk["name"], "acme/disk");
    assert_eq!(disk["version"], "1.0.0");
    assert!(!p.text(LOCK).contains("Delegated"));
    p.run(&["lock", "--env", "dev"]).ok();
    let dev = p.lock(DEV);
    assert_eq!(dev["environment"], "dev");
    assert_eq!(dev["manifest"], lock["manifest"]);
}

#[test]
fn a_plain_run_writes_the_lock_and_keeps_what_other_programs_load() {
    let p = Project::new();
    let answer = p.run(&["run", "main.kscript"]).ok();
    assert_eq!(answer.said, "");
    assert_eq!(files(&p.lock(LOCK)), ["libs/plain/index.kscript"]);
    p.run(&["run", IMPORT]).ok();
    let both = ["libs/disk/index.kscript", "libs/plain/index.kscript"];
    assert_eq!(files(&p.lock(LOCK)), both);
    let written = p.text(LOCK);
    for file in ["main.kscript", IMPORT] {
        p.run(&["run", file]).ok();
        p.run(&["run", file, "--locked"]).ok();
    }
    assert_eq!(p.text(LOCK), written);
}

#[test]
fn a_project_that_loads_no_package_gets_no_lock_from_a_run() {
    let p = Project::new();
    p.write("main.kscript", "echo 1\n");
    p.run(&["run", "main.kscript"]).ok();
    assert!(!p.0.join(LOCK).exists());
    let answer = p.run(&["run", "main.kscript", "--locked"]);
    assert_eq!(answer.code(), "KS_LOCK_MISSING");
    p.follow(answer.fault());
    p.run(&["run", "main.kscript", "--locked"]).ok();
}

#[test]
fn locked_refuses_a_changed_package_and_a_plain_run_takes_it() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let before = p.text(LOCK);
    p.write("libs/plain/index.kscript", "export fn one(): int => 7\n");
    let refused = p.run(&["run", "main.kscript", "--locked"]);
    assert_eq!(refused.code(), "KS_LOCK_DRIFT");
    assert_eq!(refused.fault()["fix"], "package-changed");
    assert_eq!(refused.fault()["package"], "libs/plain/index.kscript");
    assert_eq!(p.text(LOCK), before);
    p.run(&["run", "main.kscript"]).ok();
    assert_ne!(p.text(LOCK), before);
    p.run(&["run", "main.kscript", "--locked"]).ok();
}

#[test]
fn locked_refuses_a_package_that_the_lock_does_not_list() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let refused = p.run(&["run", IMPORT, "--locked"]);
    assert_eq!(refused.fault()["fix"], "package-unlisted");
    assert_eq!(Project::advised(refused.fault()), ["lock", IMPORT]);
    p.follow(refused.fault());
    p.run(&["run", IMPORT, "--locked"]).ok();
}

// The lock holds no right, so kscript.json is where a grant is reviewed.
#[test]
fn locked_refuses_a_widened_grant_and_a_missing_grant_is_refused_always() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    p.run(&["lock", IMPORT]).ok();
    p.manifest(json!(["read", "write"]));
    let before = p.text(LOCK);
    for file in ["main.kscript", IMPORT] {
        let refused = p.run(&["run", file, "--locked"]);
        assert_eq!(refused.fault()["fix"], "manifest-changed", "{file}");
    }
    assert_eq!(p.text(LOCK), before);
    p.run(&["run", "main.kscript"]).ok();
    assert_ne!(p.text(LOCK), before);
    p.run(&["run", IMPORT, "--locked"]).ok();
    p.manifest(json!(["write"]));
    for args in [&["run", IMPORT][..], &["run", IMPORT, "--locked"]] {
        assert_eq!(p.run(args).code(), "KS_GRANT", "{args:?}");
    }
}

#[test]
fn a_lock_changed_by_hand_is_refused_by_locked_and_written_again_by_a_run() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let written = p.text(LOCK);
    let minified = p.lock(LOCK).to_string();
    for text in ["{}", "", "<<<<<<< ours\n", &minified] {
        p.write(LOCK, text);
        let refused = p.run(&["run", "main.kscript", "--locked"]);
        assert_eq!(refused.code(), "KS_LOCK_DRIFT", "{text}");
        assert_eq!(p.text(LOCK), text);
        p.run(&["run", "main.kscript"]).ok();
        assert_eq!(p.text(LOCK), written, "{text}");
    }
}

// The lock is text, so a path in it may lead anywhere.
#[test]
fn a_file_that_is_gone_or_outside_the_project_leaves_the_lock() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    p.run(&["lock", IMPORT]).ok();
    let mut lock = p.lock(LOCK);
    lock["files"]["../outside.kscript"] = json!({});
    fs::write(p.0.join(LOCK), format!("{lock:#}\n")).unwrap();
    fs::remove_dir_all(p.0.join("libs/disk")).unwrap();
    let manifest = p.text("kscript.json");
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    for gone in ["acme/disk", "acme/mid"] {
        manifest["dependencies"]
            .as_object_mut()
            .unwrap()
            .remove(gone);
    }
    p.write("kscript.json", &manifest.to_string());
    p.run(&["run", "main.kscript"]).ok();
    assert_eq!(files(&p.lock(LOCK)), ["libs/plain/index.kscript"]);
}

#[test]
fn a_program_outside_the_project_is_not_in_its_lock() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let before = p.text(LOCK);
    p.write(
        "site/kscript.json",
        "{\"schemaVersion\":1,\"dependencies\":{}}",
    );
    p.write("site/page.kscript", "echo 1\n");
    p.run(&["lock", "site/page.kscript"]).ok();
    assert_eq!(p.text(LOCK), before);
    assert_eq!(files(&p.lock("site/kscript.lock")), Vec::<&str>::new());
}

#[test]
fn one_lock_command_renews_the_development_lock_too() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    p.run(&["lock", "--env", "dev"]).ok();
    p.write("libs/plain/index.kscript", "export fn one(): int => 8\n");
    let reply = p.run(&["lock"]).ok();
    assert_eq!(reply.data["result"]["development"]["renewed"], DEV);
    p.run(&["run", "main.kscript", "--env", "dev", "--locked"])
        .ok();
}

#[cfg(feature = "testing")]
mod tests {
    use super::*;

    const TEST: &str =
        "import \"acme/other\" as other\nfn testTwo() { assert(other.one() == 2) }\n";

    impl Project {
        fn passed(&self, args: &[&str]) -> Answer {
            let answer = self.run(args);
            assert_eq!(answer.data["result"]["failed"], 0, "{}", answer.data);
            assert_ne!(answer.data["result"]["passed"], 0, "{}", answer.data);
            answer
        }
        fn refused(&self, args: &[&str]) -> Value {
            let answer = self.run(args);
            answer.data["result"]["cases"][0]["diagnostic"].clone()
        }
    }

    // The packages of a project further down need not be installed.
    #[test]
    fn a_project_further_down_does_not_stop_the_lock_of_the_tests() {
        let p = Project::new();
        p.write("tests/a.test.kscript", DISK);
        p.write(
            "demo/kscript.json",
            &json!({"schemaVersion":1,"dependencies":{"acme/none":{"path":"libs/none"}}})
                .to_string(),
        );
        p.write(
            "demo/tests/b.test.kscript",
            "import \"acme/none\" as none\nassert(1 == 1)\n",
        );
        let answer = p.run(&["lock", "--tests"]).ok();
        assert_eq!(answer.data["result"]["tests"], json!(["acme/disk"]));
    }

    #[test]
    fn a_test_writes_the_development_lock_and_no_other() {
        let p = Project::new();
        p.write("tests/other.test.kscript", TEST);
        p.run(&["lock"]).ok();
        let production = p.text(LOCK);
        let fault = p.refused(&["test", "--locked"]);
        assert_eq!(fault["code"], "KS_LOCK_MISSING", "{fault}");
        assert_eq!(Project::advised(&fault), ["lock", "--tests"]);
        p.passed(&["test"]);
        assert_eq!(files(&p.lock(DEV)), ["libs/other/index.kscript"]);
        p.passed(&["test", "--locked"]);
        assert_eq!(p.text(LOCK), production);

        p.write(
            "libs/other/index.kscript",
            "export fn one(): int => 2 + 0\n",
        );
        let fault = p.refused(&["test", "--locked"]);
        assert_eq!(fault["fix"], "package-changed", "{fault}");
        p.follow(&fault);
        p.passed(&["test", "--locked"]);
    }

    #[test]
    fn the_tests_of_a_library_leave_the_lock_of_the_project_exact() {
        let p = Project::new();
        let mut manifest: Value = serde_json::from_str(&p.text("kscript.json")).unwrap();
        manifest["dependencies"]["acme/part"] = json!({"path":"libs/part"});
        p.write("kscript.json", &manifest.to_string());
        p.write(
            "libs/part/kscript.json",
            &json!({"schemaVersion":1,"name":"acme/part","kind":"library","version":"1.0.0",
                "exports":{".":"index.kscript"},
                "dependencies":{"acme/other":{"shared":true}}})
            .to_string(),
        );
        p.write("libs/part/index.kscript", "export fn two(): int => 2\n");
        p.write("libs/part/a.test.kscript", TEST);
        p.run(&["lock", "--env", "dev"]).ok();
        let manifest = p.lock(DEV)["manifest"].clone();
        p.passed(&["test", "libs/part"]);
        assert_eq!(p.lock(DEV)["manifest"], manifest);
        p.passed(&["test", "libs/part", "--locked"]);
        p.run(&["run", "main.kscript", "--env", "dev", "--locked"])
            .ok();
    }
}

#[test]
fn tests_that_run_side_by_side_all_stay_in_the_development_lock() {
    let p = Project::new();
    let mut dependencies = json!({});
    for at in 0..8 {
        let name = format!("part{at}");
        p.library(&name, json!({}));
        p.write(
            &format!("libs/{name}/index.kscript"),
            "export fn one(): int => 1\n",
        );
        dependencies[format!("acme/{name}")] = json!({"path":format!("libs/{name}")});
        p.write(
            &format!("{name}.test.kscript"),
            &format!(
                "import \"acme/{name}\" as part\nfn testLoads() {{ assert(part.one() == 1) }}\n"
            ),
        );
    }
    p.write(
        "kscript.json",
        &json!({"schemaVersion":1,"dependencies":dependencies}).to_string(),
    );
    for _ in 0..5 {
        let _ = fs::remove_file(p.0.join(DEV));
        for how in ["--parallel", "--locked"] {
            let answer = p.run(&["test", ".", how]).ok();
            assert_eq!(answer.data["result"]["failed"], 0, "{how}: {}", answer.data);
            assert_eq!(files(&p.lock(DEV)).len(), 8, "{how}");
        }
    }
}

#[test]
fn a_plain_run_says_which_package_record_it_replaced() {
    let p = Project::new();
    let first = p.run(&["run", "main.kscript"]).ok();
    assert!(!first.said.contains("other contents"), "{}", first.said);
    p.write("libs/plain/index.kscript", "export fn one(): int => 9\n");
    let next = p.run(&["run", "main.kscript"]).ok();
    assert!(
        next.said
            .contains("kscript.lock now holds other contents of acme/plain"),
        "{}",
        next.said
    );
    let again = p.run(&["run", "main.kscript"]).ok();
    assert!(!again.said.contains("other contents"), "{}", again.said);
}

/// Every text file of the project, as a checkout with `core.autocrlf` has it.
fn as_crlf(root: &std::path::Path) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            as_crlf(&path);
        } else {
            let text = fs::read_to_string(&path).unwrap();
            fs::write(&path, text.replace('\n', "\r\n")).unwrap();
        }
    }
}

/// A project of several lines a file, with a contract file and every lock.
fn checked_in() -> Project {
    let p = Project::new();
    let manifest: Value = serde_json::from_str(&p.text("kscript.json")).unwrap();
    let mut dependencies = manifest["dependencies"].clone();
    dependencies["acme/typed"] = json!({"path":"libs/typed"});
    let manifest = json!({"schemaVersion":1,"dependencies":dependencies});
    p.write("kscript.json", &pretty(&manifest));
    let library = json!({"schemaVersion":1,"name":"acme/typed","kind":"library","version":"1.0.0",
        "exports":{".":"src/index.kscript"},"parts":["src/types.kscript"],"dependencies":{}});
    p.write("libs/typed/kscript.json", &pretty(&library));
    p.write(
        "libs/typed/src/types.kscript",
        "export enum Kind {\n    one,\n    two\n}\n",
    );
    p.write(
        "libs/typed/src/index.kscript",
        "export fn five(): int => 5\n",
    );
    p.write(
        "main.kscript",
        "import \"acme/plain\" as plain\nimport \"acme/typed\" as typed\necho plain.one() + typed.five()\n",
    );
    p.run(&["lib", "get"]).ok();
    p.run(&["lock"]).ok();
    p.run(&["lock", "--env", "dev"]).ok();
    p
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap() + "\n"
}

#[test]
fn a_checkout_with_crlf_line_ends_keeps_its_locks() {
    let p = checked_in();
    let locks = [LOCK, DEV, "kscript.libs.lock"];
    let made = locks.map(|lock| p.lock(lock));
    assert!(made[0]["files"]["libs/typed/src/index.kscript"]["parts"].is_object());
    as_crlf(&p.0);
    p.run(&["run", "main.kscript", "--locked"]).ok();
    p.run(&["check", "main.kscript", "--locked"]).ok();
    p.run(&["check", "main.kscript", "--env", "dev", "--locked"])
        .ok();
    // And a lock made from such a checkout is the one the others have.
    p.run(&["lib", "get"]).ok();
    p.run(&["lock"]).ok();
    p.run(&["lock", "--env", "dev"]).ok();
    assert_eq!(locks.map(|lock| p.lock(lock)), made);
}

#[test]
fn a_file_with_both_line_ends_matches_when_nothing_else_differs() {
    let p = checked_in();
    for file in ["kscript.json", "libs/typed/src/types.kscript", LOCK] {
        p.write(file, &p.text(file).replacen('\n', "\r\n", 1));
    }
    p.run(&["run", "main.kscript", "--locked"]).ok();
}

#[test]
fn only_crlf_counts_as_lf_in_what_a_lock_holds() {
    let files = [
        "kscript.json",
        "libs/typed/kscript.json",
        "libs/plain/index.kscript",
        "libs/typed/src/types.kscript",
    ];
    // A second CR, a CR alone, a space at the end of a line and a line more.
    for (from, to) in [
        ("\n", "\r\r\n"),
        ("\n", "\r"),
        ("\n", " \n"),
        ("\n", "\n\n"),
    ] {
        for file in files {
            let p = checked_in();
            p.write(file, &p.text(file).replacen(from, to, 1));
            let refused = p.run(&["run", "main.kscript", "--locked"]);
            let code = refused.code();
            // A CR alone does not end a line of code.
            assert!(
                code == "KS_LOCK_DRIFT" || to == "\r" && code == "KS_SYNTAX",
                "{file} with {to:?}: {}",
                refused.data
            );
        }
    }
}
