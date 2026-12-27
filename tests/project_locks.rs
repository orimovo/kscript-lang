//! One lock for a project: each program has a list of the packages it reaches
//! and holds the rights of those only.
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
    fn notice(&self) -> Value {
        serde_json::from_str(self.said.trim()).unwrap_or_else(|_| panic!("{}", self.said))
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

#[test]
fn a_lock_with_one_program_keeps_the_first_schema() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let lock = p.lock(LOCK);
    assert_eq!(keys(&lock), ["entry", "files", "schemaVersion"]);
    assert_eq!(lock["schemaVersion"], 1);
    assert_eq!(
        keys(&lock["files"]),
        ["libs/plain/index.kscript", "main.kscript"]
    );
    p.run(&["lock", "--env", "dev"]).ok();
    let dev = p.lock(DEV);
    assert_eq!(
        keys(&dev),
        ["entry", "environment", "files", "schemaVersion"]
    );
    assert_eq!(dev["files"], lock["files"]);
}

#[test]
fn each_program_has_a_list_and_a_package_one_record() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let main = p.lock(LOCK);
    let import = "scripts/import.kscript";
    let answer = p.run(&["lock", import]).ok();
    assert_eq!(
        answer.data["result"]["programs"],
        json!([{"program":import,"added":["acme/disk"],"rights":{"acme/disk":["host:read"]}}])
    );
    let lock = p.lock(LOCK);
    assert_eq!(lock["schemaVersion"], 2);
    assert_eq!(lock["entry"], "main.kscript");
    assert_eq!(
        lock["programs"],
        json!({"main.kscript":["acme/plain"],"scripts/import.kscript":["acme/disk"]})
    );
    // The files are the main program's as before and the other's packages.
    let mut files = lock["files"].clone();
    let disk = files
        .as_object_mut()
        .unwrap()
        .remove("libs/disk/index.kscript")
        .unwrap();
    assert_eq!(disk["manifest"]["hostDelegated"], json!(["read"]));
    assert_eq!(files, main["files"]);
    // Both are exact, from the project's folder and from their own.
    for file in ["main.kscript", import] {
        p.run(&["check", file, "--locked"]).ok();
        assert_eq!(p.run(&["check", file]).ok().said, "");
    }
    // The order they were written in does not show.
    let q = Project::new();
    q.run(&["lock", import]).ok();
    q.run(&["lock"]).ok();
    assert_eq!(q.text(LOCK), p.text(LOCK));
    // Writing the main one again keeps the other's list.
    p.run(&["lock"]).ok();
    assert_eq!(q.text(LOCK), p.text(LOCK));
}

#[test]
fn a_program_holds_the_rights_of_its_own_list_only() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    p.run(&["lock", "scripts/import.kscript"]).ok();
    let before = p.text(LOCK);
    // The record is there, for the other program.
    p.write("main.kscript", DISK);
    for args in [
        &["check", "main.kscript"][..],
        &["check", "main.kscript", "--locked"],
    ] {
        let answer = p.run(args);
        assert_eq!(answer.code(), "KS_LOCK_DRIFT", "{args:?}");
        assert_eq!(p.text(LOCK), before);
    }
    let answer = p.run(&["check", "main.kscript"]);
    let fault = answer.fault();
    assert_eq!(fault["fix"], "grant-widened");
    assert_eq!(fault["package"], "acme/disk");
    assert_eq!(fault["grant"], json!(["host:read"]));
    assert_eq!(Project::advised(fault), ["lock"]);
    p.follow(fault);
    p.run(&["check", "main.kscript", "--locked"]).ok();
    // Nor does a recorded program take from the main one's list on a run.
    p.write(
        "scripts/import.kscript",
        "import \"acme/plain\" as plain\necho plain.one()\n",
    );
    p.run(&["lock"]).ok();
    p.write("scripts/import.kscript", DISK);
    let answer = p.run(&["check", "scripts/import.kscript"]);
    assert_eq!(answer.fault()["fix"], "grant-widened");
    assert_eq!(
        Project::advised(answer.fault()),
        ["lock", "scripts/import.kscript"]
    );
}

#[test]
fn a_program_without_rights_joins_the_lock_on_its_own() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let script = "scripts/a.kscript";
    p.write(script, "import \"acme/other\" as other\necho other.one()\n");
    let answer = p.run(&["run", script]).ok();
    assert_eq!(answer.data["result"]["output"], "2");
    let notice = answer.notice();
    assert_eq!(notice["notice"], "KS_LOCK_UPDATED");
    assert_eq!(notice["program"], script);
    assert_eq!(notice["added"], json!(["acme/other"]));
    assert_eq!(p.lock(LOCK)["programs"][script], json!(["acme/other"]));
    assert_eq!(p.run(&["run", script]).ok().said, "");
    p.run(&["run", script, "--locked"]).ok();
    p.run(&["run", "main.kscript", "--locked"]).ok();
    // Its own edits refresh its own list. The main one's stays.
    p.write(script, "import \"acme/plain\" as plain\necho plain.one()\n");
    let notice = p.run(&["run", script]).ok().notice();
    assert_eq!(notice["added"], json!(["acme/plain"]));
    assert_eq!(notice["removed"], json!(["acme/other"]));
    let lock = p.lock(LOCK);
    assert_eq!(lock["programs"]["main.kscript"], json!(["acme/plain"]));
    // Nothing uses acme/other any more.
    assert_eq!(
        keys(&lock["files"]),
        ["libs/plain/index.kscript", "main.kscript"]
    );
}

/// A lock is text that anybody can write. The order of its names must not
/// decide how long it takes to refuse it.
#[test]
fn a_lock_with_very_many_names_in_falling_order_is_refused_at_once() {
    let p = Project::new();
    let names: Vec<String> = (0..450_000).rev().map(|n| format!("{n:06}")).collect();
    let lock = json!({"schemaVersion":2,"entry":"main.kscript","files":{},
        "programs":{"main.kscript":names}});
    p.write(LOCK, &lock.to_string());
    let start = std::time::Instant::now();
    assert_eq!(p.run(&["check", "main.kscript"]).code(), "KS_LOCK_DRIFT");
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn a_program_that_uses_only_the_main_ones_packages_writes_nothing() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    let before = p.text(LOCK);
    p.write(
        "scripts/a.kscript",
        "import \"acme/plain\" as plain\necho plain.one()\n",
    );
    assert_eq!(p.run(&["run", "scripts/a.kscript"]).ok().said, "");
    assert_eq!(p.text(LOCK), before);
    // `--locked` wants a list of its own, and names the command.
    let answer = p.run(&["run", "scripts/a.kscript", "--locked"]);
    assert_eq!(answer.code(), "KS_LOCK_DRIFT");
    p.follow(answer.fault());
    p.run(&["run", "scripts/a.kscript", "--locked"]).ok();
}

#[test]
fn a_right_stops_a_program_however_deep_it_is() {
    for package in ["disk", "mid"] {
        let p = Project::new();
        p.run(&["lock"]).ok();
        let before = p.text(LOCK);
        p.write(
            "scripts/a.kscript",
            &format!("import \"acme/{package}\" as x\necho x.one()\n"),
        );
        let answer = p.run(&["run", "scripts/a.kscript"]);
        assert_eq!(answer.code(), "KS_LOCK_DRIFT", "{package}");
        let fault = answer.fault();
        assert_eq!(fault["package"], "acme/disk", "{package}");
        assert_eq!(fault["fix"], "grant-widened", "{package}");
        assert_eq!(p.text(LOCK), before);
        p.follow(fault);
        p.run(&["run", "scripts/a.kscript", "--locked"]).ok();
        p.run(&["run", "main.kscript", "--locked"]).ok();
    }
}

#[test]
fn another_program_cannot_change_a_record_the_main_one_relies_on() {
    let change = [
        // A byte, a right and a file of the package.
        ("libs/disk/index.kscript", "package-changed"),
        ("kscript.json", "grant-widened"),
    ];
    for (file, fix) in change {
        let p = Project::new();
        p.write("main.kscript", DISK);
        p.run(&["lock"]).ok();
        p.run(&["lock", "scripts/import.kscript"]).ok();
        let before = p.text(LOCK);
        if file == "kscript.json" {
            p.manifest(json!(["read", "write"]));
        } else {
            let source = p.text(file).replace('3', "4");
            p.write(file, &source);
        }
        // A run takes an edit of an own library, `lock FILE` does not.
        let commands = match fix {
            "grant-widened" => &["lock", "run"][..],
            _ => &["lock"],
        };
        for command in commands {
            let args = &[command, "scripts/import.kscript"];
            let answer = p.run(args);
            assert_eq!(answer.code(), "KS_LOCK_DRIFT", "{file} {args:?}");
            assert_eq!(answer.fault()["fix"], fix, "{file} {args:?}");
            assert_eq!(Project::advised(answer.fault()), ["lock"], "{file}");
            assert_eq!(p.text(LOCK), before);
        }
        // The main one writes every list again.
        p.run(&["lock"]).ok();
        for program in ["main.kscript", "scripts/import.kscript"] {
            p.run(&["check", program, "--locked"]).ok();
        }
    }
}

#[test]
fn a_record_only_one_program_uses_is_its_own_to_change() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    p.run(&["lock", "scripts/import.kscript"]).ok();
    p.manifest(json!(["read", "write"]));
    let answer = p.run(&["run", "scripts/import.kscript"]);
    assert_eq!(answer.fault()["grant"], json!(["host:write"]));
    assert_eq!(
        Project::advised(answer.fault()),
        ["lock", "scripts/import.kscript"]
    );
    let answer = p.run(&["lock", "scripts/import.kscript"]).ok();
    assert_eq!(
        answer.data["result"]["programs"],
        json!([{"program":"scripts/import.kscript","rights":{"acme/disk":["host:write"]}}])
    );
    // Less is refreshed, and told.
    p.manifest(json!(["read"]));
    let answer = p.run(&["check", "scripts/import.kscript"]).ok();
    assert_eq!(answer.notice()["grants"], json!(["acme/disk"]));
    // The main one pins the whole manifest, so its own run follows.
    p.run(&["check", "main.kscript"]).ok();
    p.run(&["check", "main.kscript", "--locked"]).ok();
}

#[test]
fn a_program_whose_file_is_gone_leaves_the_lock() {
    for command in [&["lock"][..], &["lock", "scripts/b.kscript"]] {
        let p = Project::new();
        p.run(&["lock"]).ok();
        p.run(&["lock", "scripts/import.kscript"]).ok();
        p.write("scripts/b.kscript", "echo 1\n");
        fs::remove_file(p.0.join("scripts/import.kscript")).unwrap();
        let answer = p.run(command).ok();
        let lines = answer.data["result"]["programs"].as_array().unwrap();
        let gone: Vec<_> = lines.iter().filter(|l| l["missing"] == true).collect();
        assert_eq!(gone.len(), 1, "{lines:?}");
        assert_eq!(gone[0]["program"], "scripts/import.kscript");
        assert_eq!(gone[0]["removed"], json!(["acme/disk"]));
        assert!(!p.text(LOCK).contains("acme/disk"));
        p.run(&["check", "main.kscript", "--locked"]).ok();
    }
}

// Before, `kscript lock FILE` made that file the lock's only program.
#[test]
fn an_older_lock_of_another_program_gives_the_main_one_nothing() {
    let p = Project::new();
    p.run(&["lock", "scripts/import.kscript"]).ok();
    let lock = p.lock(LOCK);
    assert_eq!(lock["schemaVersion"], 1);
    assert_eq!(lock["entry"], "scripts/import.kscript");
    p.run(&["run", "scripts/import.kscript", "--locked"]).ok();
    let before = p.text(LOCK);
    let main = p.text("main.kscript");
    p.write("main.kscript", DISK);
    let answer = p.run(&["run", "main.kscript"]);
    assert_eq!(answer.fault()["fix"], "grant-widened");
    assert_eq!(Project::advised(answer.fault()), ["lock"]);
    assert_eq!(p.text(LOCK), before);
    // One without rights joins it, and leads it from then on.
    p.write("main.kscript", &main);
    let notice = p.run(&["run", "main.kscript"]).ok().notice();
    assert_eq!(notice["program"], "main.kscript");
    let lock = p.lock(LOCK);
    assert_eq!(lock["entry"], "main.kscript");
    for program in ["main.kscript", "scripts/import.kscript"] {
        p.run(&["check", program, "--locked"]).ok();
    }
}

#[test]
fn a_lock_changed_by_hand_is_no_review() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    p.run(&["lock", "scripts/import.kscript"]).ok();
    let good = p.lock(LOCK);
    let edit = |change: &dyn Fn(&mut Value)| {
        let mut lock = good.clone();
        change(&mut lock);
        format!("{lock:#}\n")
    };
    let texts = [
        edit(&|l| l["schemaVersion"] = json!(3)),
        edit(&|l| l["schemaVersion"] = json!(1)),
        edit(&|l| l["note"] = json!("reviewed")),
        // A list names a package without a record, and the other way round.
        edit(&|l| l["programs"]["main.kscript"] = json!(["acme/other", "acme/plain"])),
        edit(&|l| l["programs"]["scripts/import.kscript"] = json!([])),
        edit(&|l| l["programs"]["main.kscript"] = json!(["acme/plain", "acme/plain"])),
        edit(&|l| l["programs"]["main.kscript"] = json!("acme/plain")),
        edit(&|l| {
            l["programs"]
                .as_object_mut()
                .unwrap()
                .remove("main.kscript");
        }),
        edit(&|l| l["tests"] = json!(["acme/disk"])),
        good.to_string(),
        format!("{good:#}"),
    ];
    for text in texts {
        fs::write(p.0.join(LOCK), &text).unwrap();
        for file in ["main.kscript", "scripts/import.kscript"] {
            for args in [&["check", file][..], &["check", file, "--locked"]] {
                assert_eq!(p.run(args).code(), "KS_LOCK_DRIFT", "{args:?} {text}");
            }
        }
        // It may hold another program's list, so only the main one replaces it.
        let answer = p.run(&["lock", "scripts/import.kscript"]);
        assert_eq!(answer.code(), "KS_LOCK_DRIFT", "{text}");
        assert_eq!(Project::advised(answer.fault()), ["lock"]);
        assert_eq!(p.text(LOCK), text);
    }
    p.run(&["lock"]).ok();
    p.run(&["check", "main.kscript", "--locked"]).ok();
}

#[test]
fn a_missing_lock_is_not_made_by_a_run() {
    let p = Project::new();
    let read = ["run", "scripts/import.kscript"];
    let answer = p.run(&read);
    assert_eq!(answer.code(), "KS_LOCK_MISSING");
    assert!(!p.0.join(LOCK).exists());
    p.follow(answer.fault());
    p.run(&read).ok();
    let q = Project::new();
    let answer = q.run(&["run", "main.kscript", "--locked"]);
    assert_eq!(answer.code(), "KS_LOCK_MISSING");
    assert_eq!(Project::advised(answer.fault()), ["lock"]);
}

// `kscript lock` alone starts from the main program.
#[test]
fn a_project_without_a_main_program_is_told_a_command_that_works() {
    let p = Project::new();
    p.write("tool.kscript", &p.text("main.kscript"));
    fs::remove_file(p.0.join("main.kscript")).unwrap();
    p.run(&["lock", "tool.kscript"]).ok();
    p.run(&["lock", "scripts/import.kscript"]).ok();
    p.write("tool.kscript", DISK);
    let answer = p.run(&["run", "tool.kscript"]);
    assert_eq!(answer.fault()["fix"], "grant-widened");
    p.follow(answer.fault());
    p.run(&["run", "tool.kscript", "--locked"]).ok();
    // One that both use is for the first program to accept.
    p.write("libs/disk/index.kscript", "export fn one(): int => 4\n");
    let answer = p.run(&["lock", "scripts/import.kscript"]);
    assert_eq!(answer.fault()["fix"], "package-changed");
    assert_eq!(Project::advised(answer.fault()), ["lock", "tool.kscript"]);
    p.run(&["lock", "tool.kscript"]).ok();
    p.run(&["run", "scripts/import.kscript", "--locked"]).ok();
    // Without that one, each is told its own.
    fs::remove_file(p.0.join("tool.kscript")).unwrap();
    p.write("libs/disk/index.kscript", "export fn one(): int => 5\n");
    let answer = p.run(&["run", "scripts/import.kscript", "--locked"]);
    assert_eq!(answer.fault()["fix"], "package-changed");
    p.follow(answer.fault());
    p.run(&["run", "scripts/import.kscript", "--locked"]).ok();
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
    assert_eq!(p.lock("site/kscript.lock")["entry"], "page.kscript");
}

// `kscript lock` reads each program again that the lock names, and the lock is
// a file of the project: it may name one that is not in the project any more.
#[test]
fn a_lock_does_not_reach_a_program_outside_the_project() {
    let gone = |answer: &Answer, program: &str| {
        let lines = answer.data["result"]["programs"].as_array().unwrap();
        let line = lines.iter().find(|line| line["program"] == program);
        assert_eq!(line.unwrap()["missing"], true, "{lines:?}");
    };
    let p = Project::new();
    p.run(&["lock"]).ok();
    p.run(&["lock", "scripts/import.kscript"]).ok();
    // The folder becomes a project of its own, with another acme/disk.
    p.write(
        "scripts/kscript.json",
        &json!({"schemaVersion":1,"dependencies":{"acme/disk":{"path":"libs/disk"}}}).to_string(),
    );
    p.write(
        "scripts/libs/disk/kscript.json",
        &p.text("libs/disk/kscript.json"),
    );
    p.write(
        "scripts/libs/disk/index.kscript",
        "export fn one(): int => 9\n",
    );
    gone(&p.run(&["lock"]).ok(), "scripts/import.kscript");
    assert!(!p.text(LOCK).contains("acme/disk"), "{}", p.text(LOCK));
    // A path that leaves the project is not even read.
    let q = Project::new();
    q.write("app/kscript.json", "{\"schemaVersion\":1}");
    q.write("app/main.kscript", "echo 1\n");
    q.write("app/more.kscript", "echo 1\n");
    q.write("outside.kscript", "echo \"not closed\n");
    for file in ["app/main.kscript", "app/more.kscript"] {
        q.run(&["lock", file]).ok();
    }
    let mut lock = q.lock("app/kscript.lock");
    lock["programs"]["../outside.kscript"] = json!([]);
    q.write("app/kscript.lock", &format!("{lock:#}\n"));
    let answer = q.run(&["lock", "app/main.kscript"]).ok();
    gone(&answer, "../outside.kscript");
    let lock = q.lock("app/kscript.lock");
    assert_eq!(keys(&lock["programs"]), ["main.kscript", "more.kscript"]);
}

// A file system that folds case opens a program under any spelling.
#[test]
fn a_program_is_in_the_lock_once_under_any_spelling() {
    let p = Project::new();
    if !p.0.join("MAIN.kscript").exists() {
        return;
    }
    p.run(&["lock"]).ok();
    p.run(&["lock", "scripts/import.kscript"]).ok();
    let before = p.text(LOCK);
    for file in ["MAIN.kscript", "Scripts/Import.kscript"] {
        p.run(&["run", file, "--locked"]).ok();
        p.run(&["run", file]).ok();
        p.run(&["lock", file]).ok();
        assert_eq!(p.text(LOCK), before, "{file}");
    }
}

#[cfg(feature = "testing")]
mod tests {
    use super::*;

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

    #[test]
    fn a_test_uses_a_development_package_that_the_main_program_does_not() {
        let p = Project::new();
        p.write(
            "kscript.json",
            &json!({"schemaVersion":1,"dependencies":{"acme/plain":{"path":"libs/plain"}},
                "devDependencies":{"acme/other":{"path":"libs/other"}}})
            .to_string(),
        );
        p.write("tests/other.test.kscript", TEST);
        fs::remove_dir_all(p.0.join("scripts")).unwrap();
        // Without a lock nothing is needed. With the main one the test joins it.
        p.passed(&["test"]);
        assert!(!p.0.join(DEV).exists());
        p.run(&["lock"]).ok();
        p.run(&["lock", "--env", "dev"]).ok();
        let production = p.text(LOCK);
        let notice = p.passed(&["test"]).notice();
        assert_eq!(notice["program"], "tests");
        assert_eq!(notice["added"], json!(["acme/other"]));
        assert_eq!(p.passed(&["test"]).said, "");
        p.passed(&["test", "--locked"]);
        let lock = p.lock(DEV);
        assert_eq!(lock["schemaVersion"], 2);
        assert_eq!(lock["tests"], json!(["acme/other"]));
        assert_eq!(lock["programs"], json!({"main.kscript":["acme/plain"]}));
        // Production knows nothing of it.
        assert_eq!(p.text(LOCK), production);
        p.run(&["check", "main.kscript", "--locked"]).ok();
        p.run(&["check", "main.kscript", "--env", "dev", "--locked"])
            .ok();
        // And refuses a lock that does.
        let mut lock = p.lock(LOCK);
        lock["schemaVersion"] = json!(2);
        lock["programs"] = json!({"main.kscript":["acme/plain"]});
        lock["tests"] = json!([]);
        fs::write(p.0.join(LOCK), format!("{lock:#}\n")).unwrap();
        assert_eq!(p.run(&["check", "main.kscript"]).code(), "KS_LOCK_DRIFT");
    }

    #[test]
    fn production_refuses_a_lock_with_a_development_package() {
        let p = Project::new();
        p.run(&["lock"]).ok();
        p.write(
            "scripts/b.kscript",
            "import \"acme/other\" as o\necho o.one()\n",
        );
        p.run(&["lock", "scripts/b.kscript"]).ok();
        // Same bytes and digests, but the package is a development one now.
        let manifest: Value = serde_json::from_str(&p.text("kscript.json")).unwrap();
        let mut manifest = manifest.clone();
        manifest["dependencies"]["acme/other"]["labels"] = json!(["dev"]);
        p.write("kscript.json", &manifest.to_string());
        for file in ["main.kscript", "scripts/import.kscript"] {
            assert_eq!(p.run(&["check", file]).code(), "KS_LOCK_DRIFT", "{file}");
        }
    }

    #[test]
    fn the_tests_of_a_project_share_one_list() {
        let p = Project::new();
        p.write("tests/a.test.kscript", TEST);
        p.write(
            "tests/deep/b.test.kscript",
            "import \"acme/disk\" as disk\nfn testThree() { assert(disk.one() == 3) }\n",
        );
        p.write(
            "lib/sum.kscript",
            "@example {\n    import \"acme/plain\" as plain\n    assert(plain.one() == sum.one())\n}\nexport fn one(): int => 1\n",
        );
        // A right needs a command, and the command is the tests' own.
        p.run(&["lock", "--env", "dev"]).ok();
        let before = p.text(DEV);
        let fault = p.refused(&["test", "tests/deep"]);
        assert_eq!(fault["code"], "KS_LOCK_DRIFT", "{fault}");
        assert_eq!(fault["fix"], "grant-widened");
        assert_eq!(Project::advised(&fault), ["lock", "--tests"]);
        assert_eq!(p.text(DEV), before);
        let answer = p.run(&["lock", "--tests"]).ok();
        let all = json!(["acme/disk", "acme/other", "acme/plain"]);
        assert_eq!(answer.data["result"]["tests"], all);
        assert_eq!(p.lock(DEV)["tests"], all);
        assert_eq!(p.lock(DEV)["entry"], "main.kscript");
        assert_eq!(p.passed(&["test", "--locked"]).data["result"]["passed"], 3);
        // From a folder it is the same lock.
        let written = p.text(DEV);
        p.run(&["lock", "--tests"]).ok();
        assert_eq!(p.text(DEV), written);
        // The list is read again with everything else.
        fs::remove_dir_all(p.0.join("tests/deep")).unwrap();
        p.run(&["lock", "--env", "dev"]).ok();
        assert_eq!(p.lock(DEV)["tests"], json!(["acme/other", "acme/plain"]));
        assert!(!p.text(DEV).contains("acme/disk"));
    }

    #[test]
    fn the_tests_need_no_main_program_and_no_production_lock() {
        let p = Project::new();
        fs::remove_file(p.0.join("main.kscript")).unwrap();
        p.write(
            "a.test.kscript",
            "import \"acme/disk\" as disk\nfn testThree() { assert(disk.one() == 3) }\n",
        );
        let fault = p.refused(&["test"]);
        assert_eq!(fault["code"], "KS_LOCK_MISSING");
        assert_eq!(Project::advised(&fault), ["lock", "--tests"]);
        p.run(&["lock"]);
        assert!(!p.0.join(DEV).exists());
        p.follow(&fault);
        assert!(!p.0.join(LOCK).exists());
        p.passed(&["test", "--locked"]);
        assert_eq!(
            p.run(&["lock", "--tests", "--env", "prod"]).code(),
            "KS_TEST_ENVIRONMENT"
        );
        // A program that joins afterwards leads the lock.
        p.write("main.kscript", "import \"acme/plain\" as x\necho x.one()\n");
        p.run(&["lock", "--env", "dev"]).ok();
        p.run(&["run", "main.kscript", "--env", "dev", "--locked"])
            .ok();
        p.passed(&["test", "--locked"]);
    }

    // What the tests may reach is no program's, and a test file started as a
    // program is a program.
    #[test]
    fn no_program_takes_from_the_list_of_the_tests() {
        let p = Project::new();
        p.write(
            "a.test.kscript",
            "import \"acme/disk\" as disk\nassert(disk.one() == 3)\n",
        );
        p.run(&["lock", "--env", "dev"]).ok();
        p.run(&["lock", "--tests"]).ok();
        p.passed(&["test"]);
        let before = p.text(DEV);
        p.write("main.kscript", DISK);
        for file in ["main.kscript", "a.test.kscript"] {
            let answer = p.run(&["run", file, "--env", "dev"]);
            assert_eq!(answer.code(), "KS_LOCK_DRIFT", "{file}");
            assert_eq!(answer.fault()["fix"], "grant-widened", "{file}");
            let answer = p.run(&["run", file, "--env", "dev", "--locked"]);
            assert_eq!(answer.code(), "KS_LOCK_DRIFT", "{file}");
        }
        assert_eq!(p.text(DEV), before);
    }

    // They are the library's own, so `kscript lock --tests` leaves them out.
    // A command that is advised has to help all the same.
    #[test]
    fn the_tests_of_a_library_are_locked_by_their_own_file() {
        let p = Project::new();
        let mut manifest: Value = serde_json::from_str(&p.text("kscript.json")).unwrap();
        manifest["dependencies"]["acme/part"] = json!({"path":"libs/part"});
        p.write("kscript.json", &manifest.to_string());
        p.write(
            "libs/part/kscript.json",
            &json!({"schemaVersion":1,"name":"acme/part","kind":"library","version":"1.0.0",
                "exports":{".":"index.kscript"},
                "dependencies":{"acme/disk":{"shared":true},"acme/other":{"shared":true}}})
            .to_string(),
        );
        p.write(
            "libs/part/index.kscript",
            "import \"acme/disk\" as disk\n@example {\n    assert(part.two() == 2)\n}\nexport fn two(): int => 2\n",
        );
        p.run(&["lock", "--env", "dev"]).ok();
        let before = p.text(DEV);
        // An example has no access to this machine, whatever it imports.
        p.passed(&["test", "libs/part"]);
        p.passed(&["test", "libs/part", "--locked"]);
        assert_eq!(p.text(DEV), before);
        // A test may use the rights of the run. It is on no list of the project.
        p.write("libs/part/a.test.kscript", TEST);
        p.passed(&["test", "libs/part"]);
        assert_eq!(p.text(DEV), before);
        let fault = p.refused(&["test", "libs/part/a.test.kscript", "--locked"]);
        assert_eq!(fault["code"], "KS_LOCK_DRIFT", "{fault}");
        p.follow(&fault);
        p.passed(&["test", "libs/part", "--locked"]);
        let file = "libs/part/b.test.kscript";
        p.write(
            file,
            "import \"acme/disk\" as disk\nfn testThree() { assert(disk.one() == 3) }\n",
        );
        let fault = p.refused(&["test", file]);
        assert_eq!(fault["fix"], "grant-widened", "{fault}");
        p.follow(&fault);
        // The project's own commands keep it.
        for args in [&["lock", "--env", "dev"][..], &["lock", "--tests"]] {
            p.run(args).ok();
            p.passed(&["test", "libs/part", "--locked"]);
        }
        fs::remove_file(p.0.join(DEV)).unwrap();
        let fault = p.refused(&["test", file]);
        assert_eq!(fault["code"], "KS_LOCK_MISSING", "{fault}");
        p.follow(&fault);
        p.passed(&["test", file, "--locked"]);
    }

    #[test]
    fn an_older_lock_of_a_test_file_covers_the_tests() {
        let p = Project::new();
        p.write(
            "a.test.kscript",
            "import \"acme/disk\" as disk\nfn testThree() { assert(disk.one() == 3) }\n",
        );
        p.run(&["lock", "a.test.kscript", "--env", "dev"]).ok();
        assert_eq!(p.lock(DEV)["schemaVersion"], 1);
        p.passed(&["test", "--locked"]);
    }

    #[test]
    fn a_test_never_uses_a_changed_package() {
        let p = Project::new();
        p.write("a.test.kscript", TEST);
        p.run(&["lock", "--env", "dev"]).ok();
        p.run(&["lock", "--tests"]).ok();
        let before = p.text(DEV);
        let source = "export fn one(): int => 2 + 0\n";
        p.write("libs/other/index.kscript", source);
        let fault = p.refused(&["test", "--locked"]);
        assert_eq!(fault["code"], "KS_LOCK_DRIFT");
        assert_eq!(fault["fix"], "package-changed");
        assert_eq!(p.text(DEV), before);
        p.run(&["lock", "--tests"]).ok();
        p.passed(&["test", "--locked"]);
        // One the main program relies on too is the main one's to accept.
        p.write(
            "a.test.kscript",
            &TEST.replace("other", "plain").replace("== 2", "== 1"),
        );
        p.write(
            "libs/plain/index.kscript",
            "export fn one(): int => 1 + 0\n",
        );
        let answer = p.run(&["lock", "--tests"]);
        assert_eq!(answer.fault()["fix"], "package-changed");
        assert_eq!(Project::advised(answer.fault()), ["lock", "--env", "dev"]);
    }
}

#[test]
fn an_edit_of_an_own_library_renews_the_lock_and_a_wider_right_does_not() {
    let p = Project::new();
    p.run(&["lock"]).ok();
    p.write("libs/plain/index.kscript", "export fn one(): int => 7\n");
    let refused = p.run(&["run", "main.kscript", "--locked"]);
    assert_eq!(refused.fault()["fix"], "package-changed");
    let before = p.text(LOCK);
    p.run(&["run", "main.kscript"]).ok();
    assert_ne!(p.text(LOCK), before);
    p.run(&["run", "main.kscript", "--locked"]).ok();

    // It now reaches one that may read files.
    p.library("plain", json!({"acme/disk":{"shared":true}}));
    p.write(
        "libs/plain/index.kscript",
        "import \"acme/disk\" as disk\nexport fn one(): int => disk.one()\n",
    );
    let before = p.text(LOCK);
    let refused = p.run(&["run", "main.kscript"]);
    assert_eq!(refused.fault()["fix"], "grant-widened");
    assert_eq!(p.text(LOCK), before);
}

#[test]
fn one_lock_command_renews_the_development_lock_too() {
    let p = Project::new();
    p.write(
        "kscript.json",
        &json!({"schemaVersion":1,"main":"main.kscript","dependencies":{
            "acme/plain":{"path":"libs/plain"}}})
        .to_string(),
    );
    p.run(&["lock"]).ok();
    p.run(&["lock", "--env", "dev"]).ok();
    p.write("libs/plain/index.kscript", "export fn one(): int => 8\n");
    let reply = p.run(&["lock"]).ok();
    let development = &reply.data["result"]["development"];
    assert!(development["programs"].is_array(), "{}", reply.data);
    p.run(&["run", "main.kscript", "--env", "dev", "--locked"])
        .ok();
}

#[test]
fn a_carried_library_is_not_the_own_one_of_the_same_name() {
    let p = Project::new();
    p.library("carrier", json!({"acme/other":{"path":"vendor"}}));
    p.write(
        "libs/carrier/index.kscript",
        "import \"acme/other\" as other\nexport fn one(): int => other.one()\n",
    );
    let carried = json!({"schemaVersion":1,"name":"acme/other","kind":"library",
        "version":"1.0.0","exports":{".":"index.kscript"}});
    p.write("libs/carrier/vendor/kscript.json", &carried.to_string());
    let vendor = "libs/carrier/vendor/index.kscript";
    p.write(vendor, "export fn one(): int => 5\n");
    p.write(
        "kscript.json",
        &json!({"schemaVersion":1,"dependencies":{
            "acme/carrier":{"path":"libs/carrier"},"acme/other":{"path":"libs/other"}}})
        .to_string(),
    );
    p.write(
        "main.kscript",
        "import \"acme/carrier\" as carrier\necho carrier.one()\n",
    );
    p.run(&["lock"]).ok();
    let before = p.text(LOCK);
    p.write(vendor, "export fn one(): int => 6\n");
    let refused = p.run(&["run", "main.kscript"]);
    assert_eq!(refused.fault()["fix"], "package-changed");
    assert_eq!(p.text(LOCK), before);
}

#[test]
fn an_edit_is_named_and_a_development_lock_that_stays_is_too() {
    let p = Project::new();
    p.write(
        "kscript.json",
        &json!({"schemaVersion":1,"main":"main.kscript","dependencies":{
            "acme/plain":{"path":"libs/plain"}}})
        .to_string(),
    );
    p.run(&["lock"]).ok();
    p.write("libs/plain/index.kscript", "export fn one(): int => 9\n");
    let answer = p.run(&["run", "main.kscript"]).ok();
    assert_eq!(answer.notice()["edited"], json!(["acme/plain"]));
    p.write(DEV, "{}");
    let reply = p.run(&["lock"]).ok();
    assert_eq!(reply.data["result"]["development"]["kept"], DEV);
    assert_eq!(p.text(DEV), "{}");
}

#[test]
fn an_edited_own_library_that_holds_a_right_is_named_and_locked_refuses_it() {
    let p = Project::new();
    // The shell holds what the main program holds.
    p.write("main.kscript", DISK);
    p.run(&["lock"]).ok();
    p.write(
        "libs/disk/index.kscript",
        "export fn load(): string => hostRead('a')\nexport fn one(): int => 30\n",
    );
    let before = p.text(LOCK);
    let refused = p.run(&["run", "main.kscript", "--locked"]);
    assert_eq!(refused.fault()["fix"], "package-changed");
    assert_eq!(p.text(LOCK), before);

    // The shell writes no lock, and still says whose code changed.
    #[cfg(all(feature = "host", feature = "ide"))]
    {
        let code = "import \"acme/disk\" as disk; echo disk.one()";
        let answer = p.run(&["-r", code]).ok();
        assert_eq!(answer.notice()["edited"], json!(["acme/disk"]));
        assert_eq!(answer.notice()["kept"], LOCK);
        assert_eq!(p.text(LOCK), before);
    }

    let answer = p.run(&["run", "main.kscript"]).ok();
    assert_eq!(answer.notice()["edited"], json!(["acme/disk"]));
    p.run(&["run", "main.kscript", "--locked"]).ok();

    // A new right still needs `kscript lock`.
    p.manifest(json!(["read", "write"]));
    let before = p.text(LOCK);
    let refused = p.run(&["run", "main.kscript"]);
    assert_eq!(refused.code(), "KS_LOCK_DRIFT");
    assert_eq!(refused.fault()["fix"], "grant-widened");
    assert_eq!(p.text(LOCK), before);
}
