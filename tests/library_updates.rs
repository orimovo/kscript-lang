//! `kscript lib update`, `lib add --allow` and the version that `lib add`
//! takes, against catalogues of stand-ins. No command here uses a network.
#![cfg(feature = "ide")]
use crate::support::{Catalogue, Package};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const PAGE: &str = "kscript/page";
const WIRE: &str = "kscript/wire";
const TINT: &str = "kscript/tint";

fn library(name: &str, version: &str, source: &str, shared: &[&str]) -> Package {
    let package = Package::new(name, version).shared(shared);
    package.file("src/index.kscript", source)
}

const OLD: &str = "export fn one(): int => 1";

fn old_wire() -> Package {
    library(WIRE, "0.1.0-rc.1", OLD, &[])
}

/// A second function, and a package it needs now.
fn new_wire() -> Package {
    let source = "import \"kscript/tint\" as tint\nexport fn one(): int => 11\nexport fn two(): int => tint.shade()";
    library(WIRE, "0.1.0-rc.2", source, &[TINT])
}

fn tint() -> Package {
    library(TINT, "1.0.0", "export fn shade(): int => 2", &[])
}

fn new_page() -> Package {
    let source = "import \"kscript/wire\" as wire\nexport fn send(): int => wire.two()";
    library(PAGE, "1.0.0", source, &[WIRE])
}

fn before() -> Catalogue {
    Catalogue::new().add(old_wire())
}

fn after() -> Catalogue {
    Catalogue::new().add(new_wire()).add(tint()).add(new_page())
}

const USES: &str = "import \"kscript/wire\" as wire\necho wire.one()";

struct App {
    root: PathBuf,
    catalogue: PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl App {
    fn new(catalogue: Catalogue) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-lib-update-{}-{next}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let catalogue = catalogue.build();
        Self { root, catalogue }
    }
    /// With the old wire, and the release that has the new one.
    fn behind() -> Self {
        let mut app = Self::new(before());
        app.ok(&["lib", "add", WIRE]);
        app.put("main.kscript", USES);
        app.catalogue = after().build();
        app
    }
    fn output(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.root)
            .env("KSCRIPT_CATALOG", &self.catalogue)
            .env("KSCRIPT_HOME", self.root.join("home"))
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        let output = self.output(args);
        assert!(output.status.success(), "{args:?} {output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].take()
    }
    fn fails(&self, args: &[&str], code: &str) -> Value {
        let output = self.output(args);
        assert!(!output.status.success(), "{args:?} {output:?}");
        let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(reply["diagnostics"][0]["code"], code, "{reply}");
        reply["diagnostics"].take()
    }
    fn put(&self, path: &str, text: &str) {
        fs::write(self.root.join(path), text).unwrap();
    }
    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }
    fn dependency(&self, id: &str) -> Value {
        let manifest: Value = serde_json::from_str(&self.text("kscript.json")).unwrap();
        manifest["dependencies"][id].clone()
    }
    fn declare(&self, id: &str, field: &str, value: Value) {
        let mut manifest: Value = serde_json::from_str(&self.text("kscript.json")).unwrap();
        manifest["dependencies"][id][field] = value;
        self.put("kscript.json", &manifest.to_string());
        self.ok(&["lib", "get"]);
    }
    /// Every file of the project but the home folder, with its text.
    fn state(&self) -> Vec<(PathBuf, String)> {
        fn walk(dir: &Path, found: &mut Vec<(PathBuf, String)>) {
            for item in fs::read_dir(dir).unwrap() {
                let path = item.unwrap().path();
                match path.is_dir() {
                    true => walk(&path, found),
                    false => found.push((path.clone(), fs::read_to_string(&path).unwrap())),
                }
            }
        }
        let mut found = vec![];
        walk(&self.root, &mut found);
        found.retain(|(path, _)| !path.starts_with(self.root.join("home")));
        found.sort();
        found
    }
    /// The program prints this on the VM and as a built program.
    fn prints(&self, expected: &str) {
        self.ok(&["lock", "main.kscript"]);
        assert_eq!(self.ok(&["run", "main.kscript"])["output"], expected);
        let exe = format!("app{}", std::env::consts::EXE_SUFFIX);
        let mode = match cfg!(feature = "fast-build") {
            true => "--fast",
            false => "--native",
        };
        let _ = fs::remove_file(self.root.join(&exe));
        self.ok(&["build", "main.kscript", "--out", &exe, mode]);
        let output = Command::new(self.root.join(&exe)).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), expected);
        fs::remove_file(self.root.join(exe)).unwrap();
    }
}

fn reason<'a>(reply: &'a Value, id: &str) -> &'a Value {
    let kept = reply["kept"].as_array().unwrap();
    &kept.iter().find(|item| item["package"] == id).unwrap()["reason"]
}

/// What Git does with the line ends of a file: `unset` keeps its bytes.
fn text_of(app: &App, file: &str) -> String {
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&app.root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &app.root)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q"]);
    let said = git(&["check-attr", "text", "--", file]);
    said.trim().rsplit(' ').next().unwrap().to_owned()
}

#[test]
fn a_copy_that_lib_add_or_update_writes_keeps_its_bytes_in_git() {
    const ALL: &str = "* text=auto eol=lf\n";
    const OURS: &str = "libraries/** -text\n";
    let copy = "libraries/kscript-wire/src/index.kscript";
    // A new file, the line of a new project, and both in the order that would
    // turn conversion on again.
    let after_ours = |all: &str| Some(format!("{OURS}{all}"));
    for held in [
        None,
        Some(ALL.to_owned()),
        after_ours(ALL),
        after_ours("*\ttext=auto\n"),
        after_ours("** text\n"),
    ] {
        let app = App::new(before());
        if let Some(held) = &held {
            app.put(".gitattributes", held);
        }
        app.ok(&["lib", "add", WIRE]);
        assert_eq!(text_of(&app, copy), "unset", "{held:?}");
        let written = app.text(".gitattributes");
        app.ok(&["lib", "add", WIRE]);
        assert_eq!(app.text(".gitattributes"), written);
    }
    // A project that keeps a library beside its libraries folder.
    let mut app = App::new(before());
    app.put(".gitattributes", ALL);
    app.ok(&["lib", "add", WIRE]);
    app.put("main.kscript", USES);
    let (from, to) = ("libraries/kscript-wire", "kscript-wire");
    fs::rename(app.root.join(from), app.root.join(to)).unwrap();
    app.declare(WIRE, "path", json!(to));
    app.put(".gitattributes", ALL);
    app.catalogue = after().build();
    app.ok(&["lib", "update"]);
    assert_eq!(text_of(&app, "kscript-wire/src/index.kscript"), "unset");
}

/// The project's commands move before its libraries, so what stops the lines
/// for Git has to stop the update before either of them.
#[cfg(feature = "host")]
#[test]
fn an_update_that_cannot_write_the_lines_for_git_changes_nothing() {
    let greet = |version| tool("greet", version, "{said: 1}");
    let mut app = App::new(before().add(greet("1.0.0")));
    app.put("kscript.json", r#"{"schemaVersion":1}"#);
    app.ok(&["lib", "add", WIRE]);
    app.ok(&["lib", "add", "kscript/greet"]);
    app.catalogue = after().add(greet("1.1.0")).build();
    fs::remove_file(app.root.join(".gitattributes")).unwrap();
    fs::create_dir(app.root.join(".gitattributes")).unwrap();
    let state = app.state();
    let error = app.fails(&["lib", "update"], "KS_PACKAGE_CONFLICT");
    assert_eq!(error[0]["file"], ".gitattributes", "{error}");
    assert_eq!(app.state(), state);
}

#[test]
fn without_a_selector_the_only_version_is_taken_and_named_a_candidate() {
    let app = App::new(before().add(tint()));
    for selector in ["@stable", "@latest", "@beta", "@0.2.0"] {
        let error = app.fails(
            &["lib", "add", &format!("{WIRE}{selector}")],
            "KS_PACKAGE_VERSION",
        );
        assert_eq!(error[0]["available"], "0.1.0-rc.1");
        assert_eq!(error[0]["package"], WIRE);
        assert!(!app.root.join("libraries").exists());
    }
    assert_eq!(app.ok(&["lib", "add", WIRE])["prerelease"], true);
    assert!(app.ok(&["lib", "add", TINT]).get("prerelease").is_none());
    // Somebody who asks for one knows.
    let asked = app.ok(&["lib", "add", "kscript/wire@rc"]);
    assert!(asked.get("prerelease").is_none());
    app.put("main.kscript", USES);
    app.prints("1");
}

#[test]
fn an_older_copy_that_does_not_fit_stops_the_add_and_an_update_repairs_it() {
    let app = App::behind();
    let state = app.state();
    let error = app.fails(&["lib", "add", PAGE], "KS_PACKAGE_CONFLICT");
    assert_eq!(error[0]["outdated"], json!([WIRE]));
    // The cause is told too, at the place the file would have.
    assert!(error.as_array().unwrap().len() > 1, "{error}");
    assert_eq!(app.state(), state);
    app.ok(&["lib", "update", WIRE]);
    app.ok(&["lib", "add", PAGE]);
    app.put(
        "main.kscript",
        "import \"kscript/page\" as page\necho page.send()",
    );
    app.prints("2");
}

#[test]
fn an_update_replaces_the_folder_brings_new_packages_and_leaves_the_lock() {
    let app = App::behind();
    app.prints("1");
    let lock = app.text("kscript.lock");
    app.declare(WIRE, "listen", json!(true));
    app.declare(WIRE, "labels", json!(["dev"]));
    let reply = app.ok(&["lib", "update"]);
    let moved = json!([{"package": WIRE, "from": "0.1.0-rc.1", "to": "0.1.0-rc.2"}]);
    assert_eq!(reply["updated"], moved);
    assert_eq!(
        reply["added"],
        json!([{"package": TINT, "version": "1.0.0"}])
    );
    assert_eq!(reply["changed"], true);
    let wire = app.dependency(WIRE);
    assert_eq!(wire["pin"]["version"], "0.1.0-rc.2");
    assert_eq!(
        (&wire["listen"], &wire["labels"]),
        (&json!(true), &json!(["dev"]))
    );
    assert!(app.dependency(TINT).get("listen").is_none());
    assert_eq!(app.text("kscript.lock"), lock);
    let folders = fs::read_dir(app.root.join("libraries")).unwrap().count();
    assert_eq!(folders, 2);
    // Twice changes nothing.
    let state = app.state();
    let again = app.ok(&["lib", "update"]);
    assert_eq!(again["changed"], false);
    assert_eq!(reason(&again, WIRE), "current");
    assert_eq!(app.state(), state);
    app.declare(WIRE, "labels", json!([]));
    app.fails(&["run", "main.kscript", "--locked"], "KS_LOCK_DRIFT");
    app.prints("11");
}

const TESTS: &str =
    "import \"kscript/wire\" as wire\n\nfn testOne() {\n    assert(wire.one() > 0)\n}";

/// Locked with the old wire, the main program and the tests.
fn locked() -> App {
    let mut app = App::new(before());
    app.ok(&["lib", "add", WIRE]);
    app.put("main.kscript", USES);
    app.put("one.test.kscript", TESTS);
    app.ok(&["lock"]);
    app.ok(&["lock", "--env", "dev"]);
    app.ok(&["lock", "--tests"]);
    app.catalogue = after().build();
    app
}

fn locks(app: &App) -> [String; 2] {
    ["kscript.lock", "kscript.dev.lock"].map(|name| app.text(name))
}

#[test]
fn an_update_renews_both_locks_and_the_tests_run() {
    let app = locked();
    let old = locks(&app);
    let reply = app.ok(&["lib", "update"]);
    let both = json!(["kscript.lock", "kscript.dev.lock"]);
    assert_eq!(reply["locks"], json!({"renewed": both}));
    let new = locks(&app);
    assert!(old[0] != new[0] && old[1] != new[1]);
    let run = app.ok(&["run", "main.kscript", "--locked"]);
    assert_eq!(run["output"], "11");
    app.ok(&["test", "--locked"]);
    // Both are what kscript lock writes.
    app.ok(&["lock"]);
    app.ok(&["lock", "--env", "dev"]);
    assert_eq!(locks(&app), new);
}

#[test]
fn an_update_makes_no_lock() {
    let app = App::behind();
    let reply = app.ok(&["lib", "update"]);
    assert!(reply.get("locks").is_none(), "{reply}");
    assert!(!app.root.join("kscript.lock").exists());
    assert!(!app.root.join("kscript.dev.lock").exists());
}

/// A program that does not compile, taken anyway, keeps both locks.
#[test]
fn an_update_that_breaks_a_program_keeps_both_locks() {
    let app = locked();
    app.put(
        "main.kscript",
        "import \"kscript/wire\" as wire\necho wire.none()",
    );
    let old = locks(&app);
    let state = app.state();
    app.fails(&["lib", "update"], "KS_PACKAGE_CONFLICT");
    assert_eq!(app.state(), state);
    let reply = app.ok(&["lib", "update", "--anyway"]);
    assert_eq!(reply["locks"]["why"], "compile", "{reply}");
    let run = json!(["kscript lock", "kscript lock --env dev"]);
    assert_eq!(reply["locks"]["run"], run);
    assert_eq!(locks(&app), old);
}

/// Locked with programs that import no library, so that only a library itself
/// can tell what is wrong with it.
fn unused(old: &str, new: &str) -> App {
    let tint = library(TINT, "1.0.0", "export fn mix(): int => 2", &[]);
    let wire = library(WIRE, "0.1.0-rc.1", old, &[]);
    let mut app = App::new(Catalogue::new().add(wire).add(tint));
    app.ok(&["lib", "add", WIRE]);
    app.put("main.kscript", "echo 1");
    app.ok(&["lock"]);
    app.ok(&["lock", "--env", "dev"]);
    let wire = library(WIRE, "0.1.0-rc.2", new, &[]);
    app.catalogue = Catalogue::new().add(wire).build();
    app
}

const SOUND: &str = "export fn one(): int => 1";
const WRONG: &str = "export fn one(): int => \"two\"";

#[test]
fn a_library_that_does_not_compile_stops_the_update_and_is_named() {
    let app = unused(SOUND, WRONG);
    let state = app.state();
    let refused = app.fails(&["lib", "update"], "KS_PACKAGE_CONFLICT");
    assert_eq!(refused[1]["package"], WIRE, "{refused}");
    assert_eq!(app.state(), state);
    // Taken anyway, no lock vouches for it.
    let old = locks(&app);
    let reply = app.ok(&["lib", "update", "--anyway"]);
    assert_eq!(reply["compiles"], false, "{reply}");
    assert_eq!(reply["problems"]["package"], WIRE, "{reply}");
    assert_eq!(reply["locks"]["why"], "compile", "{reply}");
    assert_eq!(locks(&app), old);
}

/// Some libraries compile only inside a program. One that the project does not
/// reach and that failed alone before the move holds nothing back.
#[test]
fn a_library_that_never_compiled_alone_does_not_stop_the_update() {
    let app = unused(WRONG, &format!("{WRONG}\nexport fn two(): int => 2"));
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reply["compiles"], true, "{reply}");
    assert!(reply["locks"]["renewed"].is_array(), "{reply}");
}

#[test]
fn a_dry_run_says_the_same_and_writes_nothing() {
    let app = App::behind();
    let state = app.state();
    let dry = app.ok(&["lib", "update", "--dry-run"]);
    assert_eq!(app.state(), state);
    assert_eq!(dry["changed"], false);
    let real = app.ok(&["lib", "update"]);
    for key in ["updated", "added", "kept", "needs", "compiles"] {
        assert_eq!(dry[key], real[key]);
    }
}

#[test]
fn a_program_that_would_not_compile_stops_the_update_unless_it_is_taken_anyway() {
    let mut app = App::new(before());
    app.ok(&["lib", "add", WIRE]);
    app.put("main.kscript", USES);
    let gone = library(WIRE, "0.2.0", "export fn three(): int => 3", &[]);
    app.catalogue = Catalogue::new().add(gone).build();
    let state = app.state();
    for more in [&[][..], &["--dry-run"]] {
        let error = app.fails(&[&["lib", "update"], more].concat(), "KS_PACKAGE_CONFLICT");
        let cause = &error[1];
        assert!(cause["file"].as_str().unwrap().ends_with("main.kscript"));
        assert_eq!(app.state(), state);
    }
    let reply = app.ok(&["lib", "update", "--anyway"]);
    assert_eq!(reply["compiles"], false);
    assert_eq!(app.dependency(WIRE)["pin"]["version"], "0.2.0");
    app.put(
        "main.kscript",
        "import \"kscript/wire\" as wire\necho wire.three()",
    );
    app.prints("3");
}

#[test]
fn a_changed_folder_and_a_package_of_your_own_stay_as_they_are() {
    let app = App::behind();
    Package::new("acme/own", "1.0.0")
        .file("src/index.kscript", OLD)
        .write_to(&app.root.join("own"));
    app.declare("acme/own", "path", json!("own"));
    let file = "libraries/kscript-wire/notes.txt";
    app.put(file, "mine");
    let state = app.state();
    app.fails(&["lib", "update"], "KS_PACKAGE_CONFLICT");
    for id in [WIRE, "acme/own"] {
        let error = app.fails(&["lib", "update", id], "KS_PACKAGE_CONFLICT");
        assert_eq!(error[0]["package"], id);
    }
    // A name that is refused stops the others too.
    fs::remove_file(app.root.join(file)).unwrap();
    app.fails(&["lib", "update", WIRE, "acme/own"], "KS_PACKAGE_CONFLICT");
    app.fails(&["lib", "update", "kscript/nope"], "KS_PACKAGE_NOT_FOUND");
    app.fails(&["lib", "update", "--force"], "KS_USAGE");
    app.put(file, "mine");
    assert_eq!(app.state(), state);
    // Your own package stops no update.
    fs::remove_file(app.root.join(file)).unwrap();
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reason(&reply, "acme/own"), "elsewhere");
}

#[test]
fn a_version_never_goes_down() {
    let mut app = App::new(after());
    app.ok(&["lib", "add", WIRE]);
    app.catalogue = before().build();
    let state = app.state();
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reason(&reply, WIRE), "newer");
    assert_eq!(reason(&reply, TINT), "absent");
    app.fails(&["lib", "update", WIRE], "KS_PACKAGE_CONFLICT");
    assert_eq!(app.state(), state);
}

#[test]
fn an_update_needs_a_project_and_a_development_command() {
    let app = App::new(before());
    app.fails(&["lib", "update"], "KS_MANIFEST");
    assert!(!app.root.join("libraries").exists());
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&app.root)
        .env("KSCRIPT_CATALOG", &app.catalogue)
        .env("KSCRIPT_ENV", "prod")
        .args(["lib", "update"])
        .output()
        .unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["diagnostics"][0]["code"], "KS_TOOL_ENVIRONMENT");
}

/// One name moves alone, and what it needs then does not come along silently.
#[test]
fn an_update_of_one_library_that_needs_a_newer_other_says_so() {
    let page = library(PAGE, "0.9.0", OLD, &[WIRE]);
    let mut app = App::new(before().add(page));
    app.ok(&["lib", "add", PAGE]);
    app.catalogue = after().build();
    let state = app.state();
    // There is no main program that could show it.
    let error = app.fails(&["lib", "update", PAGE], "KS_PACKAGE_CONFLICT");
    assert_eq!(error[0]["package"], WIRE);
    assert_eq!(error[0]["outdated"], json!([WIRE]));
    assert_eq!(app.state(), state);
    let reply = app.ok(&["lib", "update", PAGE, "--anyway"]);
    assert_eq!(reply["compiles"], false);
    app.ok(&["lib", "update", WIRE]);
    app.put(
        "main.kscript",
        "import \"kscript/page\" as page\necho page.send()",
    );
    app.prints("2");
}

/// A second command waits for nobody, and a change that was cut short is
/// repaired by the next one.
#[test]
fn a_change_that_was_cut_short_is_taken_back_or_finished() {
    let app = App::behind();
    let work = app.root.join("libraries/.change");
    let place = app.root.join("libraries/kscript-wire");
    let before = app.state();
    let old_manifest = app.text("kscript.json");
    // What the update makes of the folders, to rebuild every state between.
    let done = App::behind();
    done.ok(&["lib", "update"]);
    let plan = json!([
        {"id": WIRE, "pin": done.dependency(WIRE)["pin"]},
        {"id": TINT, "pin": done.dependency(TINT)["pin"]},
    ]);
    let begin = || {
        for name in ["old", "new"] {
            fs::create_dir_all(work.join(name)).unwrap();
        }
        fs::write(work.join("lock"), "").unwrap();
        fs::write(work.join("plan.json"), plan.to_string()).unwrap();
        fs::rename(&place, work.join("old/kscript-wire")).unwrap();
    };
    let new = |package: Package, name: &str| {
        package.write_to(&app.root.join("libraries").join(name));
    };
    // Killed with the old folder moved, then with new ones in place too.
    begin();
    app.ok(&["lib", "get"]);
    assert_eq!(app.state(), before);
    begin();
    new(new_wire(), "kscript-wire");
    new(tint(), "kscript-tint");
    app.ok(&["lib", "why", WIRE]);
    assert_eq!(app.state(), before);
    // Killed after the manifest was written: the new state is the true one.
    begin();
    new(new_wire(), "kscript-wire");
    new(tint(), "kscript-tint");
    app.put("kscript.json", &done.text("kscript.json"));
    app.ok(&["lib", "get"]);
    let names = |app: &App| -> Vec<(PathBuf, String)> {
        let state = app.state().into_iter();
        state
            .map(|(path, text)| (path.strip_prefix(&app.root).unwrap().to_owned(), text))
            .collect()
    };
    assert_eq!(names(&app), names(&done));
    // A folder that somebody changed since is not thrown away.
    fs::rename(
        app.root.join("libraries/kscript-tint"),
        app.root.join("tint"),
    )
    .unwrap();
    app.put("kscript.json", &old_manifest);
    begin();
    new(new_wire(), "kscript-wire");
    app.put("libraries/kscript-wire/notes.txt", "mine");
    app.fails(&["lib", "get"], "KS_PACKAGE_CONFLICT");
    assert_eq!(app.text("libraries/kscript-wire/notes.txt"), "mine");
    // Another command holds the lock.
    let held = fs::File::open(work.join("lock")).unwrap();
    held.lock().unwrap();
    app.fails(&["lib", "update"], "KS_PACKAGE_CONFLICT");
    assert!(work.join("old/kscript-wire").exists());
}

/// Whatever stands where a library goes stays, and the command changes nothing.
fn keeps(app: &App, args: &[&str]) {
    let state = app.state();
    let error = app.fails(args, "KS_PACKAGE_CONFLICT");
    assert_eq!(error[0]["package"], TINT, "{args:?}");
    assert_eq!(error[0]["file"], "libraries/kscript-tint", "{args:?}");
    assert_eq!(app.state(), state, "{args:?}");
}

fn mine(app: &App) {
    fs::create_dir_all(app.root.join("libraries/kscript-tint")).unwrap();
    app.put("libraries/kscript-tint/notes.txt", "mine");
}

#[test]
fn an_update_keeps_a_folder_of_your_own_where_a_new_library_goes() {
    let app = App::behind();
    mine(&app);
    for args in [
        &["lib", "update"][..],
        &["lib", "update", "--dry-run"],
        &["lib", "update", "--anyway"],
        &["lib", "update", WIRE],
    ] {
        keeps(&app, args);
    }
    // Also when your own declaration points at it.
    Package::new("acme/own", "1.0.0")
        .file("src/index.kscript", OLD)
        .write_to(&app.root.join("libraries/kscript-tint"));
    app.declare("acme/own", "path", json!("libraries/kscript-tint"));
    keeps(&app, &["lib", "update"]);
    // A file of that name is kept as well.
    fs::remove_dir_all(app.root.join("libraries/kscript-tint")).unwrap();
    let mut manifest: Value = serde_json::from_str(&app.text("kscript.json")).unwrap();
    manifest["dependencies"]
        .as_object_mut()
        .unwrap()
        .remove("acme/own");
    app.put("kscript.json", &manifest.to_string());
    app.put("libraries/kscript-tint", "mine");
    keeps(&app, &["lib", "update"]);
}

/// A second way into a folder. On Windows a junction, which anyone can make.
fn link(at: &Path, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, at).unwrap();
    #[cfg(windows)]
    {
        // `cmd` cannot take the `\\?\` form.
        let plain = |path: &Path| path.to_str().unwrap().replace(r"\\?\", "");
        let made = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J", &plain(at), &plain(target)])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// Every way of asking for an update stops at what stands in `libraries/`, a
/// dry run too, and names it.
fn every_update_keeps(app: &App, id: &str) {
    let folder = format!("libraries/{}", id.replace('/', "-"));
    for args in [
        &["lib", "update"][..],
        &["lib", "update", "--anyway"],
        &["lib", "update", "--dry-run"],
        &["lib", "update", WIRE],
        &["lib", "update", WIRE, "--anyway"],
        &["lib", "update", WIRE, "--dry-run"],
    ] {
        let state = app.state();
        let error = app.fails(args, "KS_PACKAGE_CONFLICT");
        assert_eq!(error[0]["package"], id, "{args:?}");
        assert_eq!(error[0]["file"], folder.as_str(), "{args:?}");
        assert_eq!(app.state(), state, "{args:?}");
    }
}

/// The place of a library that the update would bring, then of one that it
/// would move.
#[test]
fn an_update_keeps_a_repository_of_your_own() {
    for id in [TINT, WIRE] {
        let app = App::behind();
        let folder = app.root.join("libraries").join(id.replace('/', "-"));
        fs::create_dir_all(folder.join(".git")).unwrap();
        fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        every_update_keeps(&app, id);
    }
}

#[test]
fn an_update_keeps_a_file_of_your_own() {
    for id in [TINT, WIRE] {
        let app = App::behind();
        let place = app.root.join("libraries").join(id.replace('/', "-"));
        if place.exists() {
            fs::remove_dir_all(&place).unwrap();
        }
        fs::write(&place, "mine").unwrap();
        every_update_keeps(&app, id);
        assert_eq!(fs::read_to_string(&place).unwrap(), "mine");
    }
}

/// What it leads to is left alone too, also when that is what was installed.
#[test]
fn an_update_keeps_a_link_of_your_own() {
    for id in [TINT, WIRE] {
        let app = App::behind();
        let place = app.root.join("libraries").join(id.replace('/', "-"));
        let target = app.root.join("elsewhere");
        if place.exists() {
            fs::rename(&place, &target).unwrap();
        } else {
            fs::create_dir(&target).unwrap();
            fs::write(target.join("notes.txt"), "mine").unwrap();
        }
        link(&place, &target);
        every_update_keeps(&app, id);
        assert!(place.symlink_metadata().unwrap().file_type().is_symlink());
    }
}

#[test]
fn an_add_keeps_a_folder_of_your_own_where_a_library_goes() {
    let app = App::new(after());
    mine(&app);
    keeps(&app, &["lib", "add", TINT]);
    // Also a library that another one brings.
    keeps(&app, &["lib", "add", WIRE]);
    assert!(!app.root.join("libraries/kscript-wire").exists());
}

/// Two libraries have newer releases. One folder was edited, so neither moves
/// until that one is left out.
#[test]
fn an_update_keeps_an_edited_library_and_moves_nothing_else_with_it() {
    let was = library(TINT, "0.9.0", "export fn shade(): int => 1", &[]);
    let mut app = App::new(before().add(was));
    app.ok(&["lib", "add", WIRE]);
    app.ok(&["lib", "add", TINT]);
    let apart = || library(WIRE, "0.1.0-rc.2", "export fn one(): int => 11", &[]);
    app.catalogue = Catalogue::new().add(apart()).add(tint()).build();
    app.put(
        "libraries/kscript-tint/src/index.kscript",
        "export fn shade(): int => 9",
    );
    for args in [
        &["lib", "update"][..],
        &["lib", "update", "--dry-run"],
        &["lib", "update", "--anyway"],
        &["lib", "update", TINT],
        &["lib", "update", WIRE, TINT],
    ] {
        keeps(&app, args);
    }
    // Nothing newer goes there, so it stops nothing.
    let same = before().add(library(TINT, "0.9.0", "export fn shade(): int => 1", &[]));
    let now = std::mem::replace(&mut app.catalogue, same.build());
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reason(&reply, TINT), "changed");
    app.catalogue = now;
    // With only a file of your own beside it, the other one can move alone.
    fs::remove_file(app.root.join("libraries/kscript-tint/src/index.kscript")).unwrap();
    app.put(
        "libraries/kscript-tint/src/index.kscript",
        "export fn shade(): int => 1",
    );
    app.put("libraries/kscript-tint/notes.txt", "mine");
    app.ok(&["lib", "update", WIRE]);
    assert_eq!(app.text("libraries/kscript-tint/notes.txt"), "mine");
}

/// A change was cut short before the first folder moved. What came to stand
/// there since is not the update's to take away.
#[test]
fn a_cut_short_change_keeps_a_folder_of_your_own() {
    let app = App::behind();
    let done = App::behind();
    done.ok(&["lib", "update"]);
    let plan = json!([{"id": TINT, "pin": done.dependency(TINT)["pin"]}]);
    let work = app.root.join("libraries/.change");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("lock"), "").unwrap();
    fs::write(work.join("plan.json"), plan.to_string()).unwrap();
    mine(&app);
    app.fails(&["lib", "update"], "KS_PACKAGE_CONFLICT");
    app.fails(&["lib", "get"], "KS_PACKAGE_CONFLICT");
    assert_eq!(app.text("libraries/kscript-tint/notes.txt"), "mine");
}

/// A repair works with real folders of the project only.
#[cfg(unix)]
#[test]
fn a_repair_moves_real_folders_only() {
    use std::os::unix::fs::symlink;
    let app = App::behind();
    let outside = App::new(before());
    let theirs = outside.root.join("kscript-wire");
    fs::create_dir(&theirs).unwrap();
    fs::write(theirs.join("notes.txt"), "theirs").unwrap();
    let work = app.root.join("libraries/.change");
    let place = app.root.join("libraries/kscript-wire");
    fs::create_dir_all(&work).unwrap();
    let pin = json!({"version": "0.1.0-rc.2"});
    let plan = json!([{"id": WIRE, "pin": pin}]).to_string();
    fs::write(work.join("plan.json"), plan).unwrap();
    fs::remove_dir_all(&place).unwrap();
    let commands: [&[&str]; 3] = [
        &["lib", "get"],
        &["lib", "why", WIRE],
        &["lib", "update", "--dry-run"],
    ];
    let refused = |at: &Path, target: &Path| {
        symlink(target, at).unwrap();
        for args in commands {
            app.fails(args, "KS_IMPORT_PATH");
            assert!(theirs.join("notes.txt").is_file(), "{args:?} {at:?}");
            assert!(place.symlink_metadata().is_err(), "{args:?} {at:?}");
        }
        fs::remove_file(at).unwrap();
    };
    // The folder of what was there before, and the one of what was to come.
    refused(&work.join("old"), &outside.root);
    refused(&work.join("new"), &outside.root);
    // One package in a real folder.
    fs::create_dir(work.join("old")).unwrap();
    refused(&work.join("old/kscript-wire"), &theirs);
}

/// `make` adds the libraries that its new file imports.
#[test]
fn make_keeps_a_folder_of_your_own_where_a_library_goes() {
    let routes = library("kscript/docker", "1.0.0", OLD, &[]);
    let app = App::new(Catalogue::new().add(routes));
    app.put(
        "kscript.json",
        r#"{"schemaVersion":1,"main":"main.kscript"}"#,
    );
    app.put("main.kscript", "echo 1");
    fs::create_dir_all(app.root.join("libraries/kscript-docker")).unwrap();
    app.put("libraries/kscript-docker/notes.txt", "mine");
    let state = app.state();
    for args in [
        &["make", "docker", "--add", "--dry-run"][..],
        &["make", "docker", "--add"],
    ] {
        let output = app.output(args);
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(!output.status.success(), "{reply}");
        assert_eq!(
            reply["diagnostics"][0]["code"], "KS_PACKAGE_CONFLICT",
            "{reply}"
        );
        assert_eq!(reply["diagnostics"][0]["file"], "libraries/kscript-docker");
        assert_eq!(app.state(), state);
    }
}

/// A project as `kscript make app` leaves it: the old wire at `at`, with no
/// pin, and a catalogue whose list of releases names those bytes.
fn starter(at: &str) -> App {
    let mut app = App::behind();
    let pin = app.dependency(WIRE)["pin"].clone();
    let part = |key: &str| pin[key].as_str().unwrap().to_owned();
    let both = part("manifestSha256") + &part("sourceSha256");
    let released = format!("{WIRE} 0.1.0-rc.1 {:x}\n", Sha256::digest(both));
    fs::rename(app.root.join("libraries/kscript-wire"), app.root.join(at)).unwrap();
    let manifest = json!({"schemaVersion": 1, "dependencies": {WIRE: {"path": at}}});
    app.put("kscript.json", &manifest.to_string());
    app.ok(&["lib", "get"]);
    app.catalogue = after().file("released.txt", &released).build();
    app
}

/// Where `lib add` puts a copy, and where the web starter does.
const HOMES: [&str; 2] = ["libraries/kscript-wire", "kscript-wire"];

#[test]
fn a_copy_without_a_pin_moves_up_while_it_holds_what_a_release_had() {
    for at in HOMES {
        let app = starter(at);
        let reply = app.ok(&["lib", "update"]);
        assert_eq!(reply["updated"][0]["from"], "0.1.0-rc.1", "{reply}");
        assert_eq!(reply["compiles"], true);
        // It stays where it was, and has a pin from now on.
        assert_eq!(app.dependency(WIRE)["path"], at);
        assert_eq!(app.dependency(WIRE)["pin"]["version"], "0.1.0-rc.2");
        assert!(app.text(&format!("{at}/src/index.kscript")).contains("two"));
        assert_eq!(
            app.root.join("libraries/kscript-wire").exists(),
            at == HOMES[0]
        );
        assert_eq!(reason(&app.ok(&["lib", "update"]), WIRE), "current");
        app.prints("11");
    }
}

#[test]
fn a_copy_without_a_pin_that_somebody_changed_stays() {
    for at in HOMES {
        let app = starter(at);
        let file = format!("{at}/src/index.kscript");
        app.put(&file, &format!("{OLD}\nexport fn mine(): int => 7"));
        // The program wants what only the new one has.
        app.put(
            "main.kscript",
            "import \"kscript/wire\" as wire\necho wire.two()",
        );
        let state = app.state();
        for args in [
            &["lib", "update"][..],
            &["lib", "update", "--dry-run"],
            &["lib", "update", "--anyway"],
            &["lib", "update", WIRE],
        ] {
            let error = app.fails(args, "KS_PACKAGE_CONFLICT");
            assert_eq!(error[0]["file"], at, "{args:?}");
        }
        assert_eq!(app.state(), state);
    }
}

#[test]
fn a_reply_without_a_main_program_does_not_say_that_it_compiles() {
    let app = starter(HOMES[0]);
    fs::remove_file(app.root.join("main.kscript")).unwrap();
    assert_eq!(app.ok(&["lib", "update"])["compiles"], Value::Null);
}

/// The old manifest has no pin, so the plan says what it replaced.
#[test]
fn a_cut_short_update_of_a_copy_without_a_pin_puts_it_back() {
    for at in HOMES {
        let app = starter(at);
        let before = app.state();
        let done = starter(at);
        done.ok(&["lib", "update"]);
        let pin = done.dependency(WIRE)["pin"].clone();
        let work = app.root.join("libraries/.change");
        let plan = json!([{"id": WIRE, "pin": pin, "loose": true}]);
        fs::create_dir_all(work.join("old")).unwrap();
        fs::write(work.join("lock"), "").unwrap();
        fs::write(work.join("plan.json"), plan.to_string()).unwrap();
        fs::rename(app.root.join(at), work.join("old/kscript-wire")).unwrap();
        app.ok(&["lib", "get"]);
        assert_eq!(app.state(), before);
    }
}

#[test]
fn a_fresh_copy_gets_its_libraries_back_with_one_command() {
    let app = App::new(after());
    app.ok(&["lib", "add", WIRE]);
    app.put("main.kscript", USES);
    let state = app.state();
    // As after a clone that did not take libraries/.
    fs::remove_dir_all(app.root.join("libraries")).unwrap();
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reply["updated"], json!([]));
    assert_eq!(app.state(), state);
    app.prints("11");
}

/// A library of your own stays where it is, and gets nothing by being added.
#[test]
fn a_folder_of_your_own_is_added_by_its_path() {
    let app = App::new(before());
    Package::new("acme/conf", "0.1.0")
        .file("src/index.kscript", OLD)
        .write_to(&app.root.join("conf"));
    let added = app.ok(&["lib", "add", "./conf"]);
    assert_eq!(added["installed"][0]["status"], "added");
    assert_eq!(app.dependency("acme/conf"), json!({"path": "conf"}));
    assert_eq!(
        app.ok(&["lib", "add", "./conf/"])["installed"][0]["status"],
        "present"
    );
    app.put(
        "main.kscript",
        "import \"acme/conf\" as conf\necho conf.one()",
    );
    app.prints("1");
    // Its changes count at once: nothing was copied.
    app.put("conf/src/index.kscript", "export fn one(): int => 5");
    app.prints("5");
}

#[test]
fn a_folder_that_cannot_be_added_changes_nothing() {
    let app = App::new(before());
    let folder = |at: &str, source: &str| {
        Package::new("acme/conf", "0.1.0")
            .file("src/index.kscript", source)
            .write_to(&app.root.join(at));
    };
    folder("conf", OLD);
    folder("other", OLD);
    folder("broken", "export fn one(): int => \"no\"");
    app.put("kscript.json", "{\"schemaVersion\": 1}");
    let manifest = app.text("kscript.json");
    // It does not compile, it leaves the project, or it is a link.
    app.fails(&["lib", "add", "./broken"], "KS_TYPE");
    app.fails(&["lib", "add", "./../conf"], "KS_IMPORT_PATH");
    let inside = app.root.join("conf").to_str().unwrap().to_owned();
    app.fails(&["lib", "add", &inside], "KS_USAGE");
    app.fails(&["lib", "add", "./conf", "--allow", "write"], "KS_USAGE");
    assert_eq!(app.text("kscript.json"), manifest);
    app.ok(&["lib", "add", "./conf"]);
    app.fails(&["lib", "add", "./other"], "KS_PACKAGE_CONFLICT");
    assert_eq!(app.dependency("acme/conf"), json!({"path": "conf"}));
}

#[cfg(unix)]
#[test]
fn a_link_in_the_libraries_is_never_followed() {
    use std::os::unix::fs::symlink;
    let app = App::behind();
    let place = app.root.join("libraries/kscript-wire");
    let away = app.root.join("away");
    fs::rename(&place, &away).unwrap();
    symlink(&away, &place).unwrap();
    app.fails(&["lib", "update", WIRE], "KS_PACKAGE_CONFLICT");
    assert!(away.join("src/index.kscript").exists());
    fs::remove_file(&place).unwrap();
    fs::rename(&away, &place).unwrap();
    // The place where the new folders wait, too.
    let other = app.root.join("other");
    fs::create_dir(&other).unwrap();
    symlink(&other, app.root.join("libraries/.change")).unwrap();
    app.fails(&["lib", "update"], "KS_IMPORT_PATH");
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
}

#[cfg(feature = "host")]
mod rights {
    use super::*;

    /// Page needs `listen`, because it calls a package that has it.
    fn app() -> App {
        let app = App::new(before().add(library(
            PAGE,
            "1.0.0",
            "import \"kscript/wire\" as wire\nexport fn send(): int => wire.one()",
            &[WIRE],
        )));
        app.ok(&["lib", "add", WIRE]);
        app.declare(WIRE, "listen", json!(true));
        app
    }

    #[test]
    fn a_typed_right_goes_to_the_packages_that_ask_for_it_and_no_other() {
        let app = app();
        let state = app.state();
        // Nobody asks for this one, or it is no right.
        app.fails(&["lib", "add", PAGE, "--allow", "service"], "KS_USAGE");
        app.fails(&["lib", "add", PAGE, "--allow", "listen,write"], "KS_USAGE");
        app.fails(&["lib", "add", PAGE, "--allow", "everything"], "KS_USAGE");
        app.fails(&["lib", "add", PAGE, "--allow"], "KS_USAGE");
        app.fails(&["lib", "add", PAGE, PAGE], "KS_USAGE");
        assert_eq!(app.state(), state);
        // Not typed: asked for, and not given.
        let reply = app.ok(&["lib", "add", PAGE]);
        assert_eq!(reply["needs"][0]["package"], PAGE);
        assert!(app.dependency(PAGE).get("listen").is_none());
        let reply = app.ok(&["lib", "add", PAGE, "--allow", "listen"]);
        assert_eq!(
            reply["allowed"],
            json!([{"package": PAGE, "right": "listen"}])
        );
        assert_eq!(reply["needs"], json!([]));
        assert_eq!(app.dependency(PAGE)["listen"], true);
        // Again it changes nothing.
        let state = app.state();
        app.ok(&["lib", "add", PAGE, "--allow", "listen"]);
        assert_eq!(app.state(), state);
        app.put(
            "main.kscript",
            "import \"kscript/page\" as page\necho page.send()",
        );
        app.prints("1");
    }

    #[test]
    fn a_right_that_a_new_version_asks_for_is_told_and_not_given() {
        let mut app = App::new(Catalogue::new().add(old_wire()).add(library(
            PAGE,
            "1.0.0",
            OLD,
            &[],
        )));
        app.ok(&["lib", "add", WIRE]);
        app.ok(&["lib", "add", PAGE]);
        app.declare(WIRE, "listen", json!(true));
        app.put(
            "main.kscript",
            "import \"kscript/page\" as page\necho page.one()",
        );
        app.ok(&["lock"]);
        app.ok(&["lock", "--env", "dev"]);
        let source = "import \"kscript/wire\" as wire\nexport fn one(): int => wire.one()";
        app.catalogue = Catalogue::new()
            .add(old_wire())
            .add(library(PAGE, "1.1.0", source, &[WIRE]))
            .build();
        let reply = app.ok(&["lib", "update"]);
        let needs = json!([{"package": PAGE, "needs": ["listen"], "allow": {"listen": true}}]);
        assert_eq!(reply["needs"], needs);
        assert!(app.dependency(PAGE).get("listen").is_none());
        let renewed = json!(["kscript.lock", "kscript.dev.lock"]);
        assert_eq!(reply["locks"]["renewed"], renewed, "{reply}");
        app.fails(&["lock", "main.kscript"], "KS_GRANT");
    }
}

/// A library with one command, `name`, whose export returns `body`.
fn tool(name: &str, version: &str, body: &str) -> Package {
    let source = format!("export fn run(args: list): map => {body}");
    Package::new(&format!("kscript/{name}"), version)
        .file("src/index.kscript", &source)
        .command(name, "run")
}

/// Two user-wide tools and one from a folder, then a release where `greet` is
/// newer.
fn tooled(greet: &str) -> App {
    let old = tool("greet", "1.0.0", "{said: 1}");
    let shout = tool("shout", "1.0.0", "{said: 1}");
    let mut app = App::new(Catalogue::new().add(old).add(shout));
    app.ok(&["lib", "add", "kscript/greet", "--global"]);
    app.ok(&["lib", "add", "kscript/shout", "--global"]);
    fs::create_dir_all(app.root.join("own/src")).unwrap();
    let manifest = r#"{"schemaVersion":1,"kind":"library","name":"acme/own","version":"1.0.0","exports":{".":"src/index.kscript"},"commands":{"own":"run"}}"#;
    app.put("own/kscript.json", manifest);
    let source = "export fn run(args: list): map => {said: 1}";
    app.put("own/src/index.kscript", source);
    app.ok(&["lib", "add", "./own", "--global"]);
    let new = tool("greet", "1.1.0", greet);
    let same = tool("shout", "1.0.0", "{said: 1}");
    app.catalogue = Catalogue::new().add(new).add(same).build();
    app
}

fn tools(app: &App) -> [String; 3] {
    ["greet+kscript+greet", "shout+kscript+shout", "own+acme+own"]
        .map(|name| app.text(&format!("home/tools/{name}.json")))
}

#[test]
fn a_global_update_moves_the_tools_and_leaves_the_project() {
    let app = tooled("{said: 2}");
    app.put("main.kscript", "echo 1");
    let (project, before) = (app.state(), tools(&app));
    let dry = app.ok(&["lib", "update", "--global", "--dry-run"]);
    assert_eq!(dry["updated"][0]["to"], "1.1.0", "{dry}");
    assert_eq!(dry["changed"], false);
    assert_eq!(tools(&app), before);

    let reply = app.ok(&["lib", "update", "--global"]);
    assert_eq!(reply["updated"].as_array().unwrap().len(), 1, "{reply}");
    assert_eq!(reply["changed"], true);
    assert_eq!(reason(&reply, "kscript/shout"), "current");
    assert_eq!(reason(&reply, "acme/own"), "local");
    assert_eq!(app.ok(&["greet"])["said"], 2);
    assert_eq!(tools(&app)[1..], before[1..]);
    assert_eq!(app.state(), project);

    let fails = |more: &[&str], code: &str| {
        let args = [&["lib", "update", "--global"], more].concat();
        app.fails(&args, code);
    };
    fails(&["acme/own"], "KS_PACKAGE_CONFLICT");
    fails(&["kscript/none"], "KS_PACKAGE_NOT_FOUND");
    fails(&["--anyway"], "KS_USAGE");
    fails(&["--env", "prod"], "KS_TOOL_ENVIRONMENT");
}

#[cfg(feature = "host")]
#[test]
fn a_tool_that_needs_a_right_stays() {
    let mut app = tooled("{said: 2}");
    // The new one runs inside a project, with the rights of that project.
    let greet = tool("greet", "1.1.0", "{said: 2}").program("greet", "run");
    let same = tool("shout", "1.0.0", "{said: 1}");
    app.catalogue = Catalogue::new().add(greet).add(same).build();
    let before = tools(&app);
    let reply = app.ok(&["lib", "update", "--global"]);
    assert_eq!(reason(&reply, "kscript/greet"), "right", "{reply}");
    assert_eq!(reply["changed"], false);
    assert_eq!(tools(&app), before);
}

#[test]
fn a_global_update_that_fails_changes_nothing() {
    let mut app = tooled("{said: 2}");
    let greet = tool("greet", "1.1.0", "{said: 2}");
    let broken = tool("shout", "1.1.0", "{said: missing}");
    app.catalogue = Catalogue::new().add(greet).add(broken).build();
    let before = tools(&app);
    let output = app.output(&["lib", "update", "--global"]);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(tools(&app), before);
}

/// A tool that comes with kscript is declared by its version.
#[test]
fn a_global_update_keeps_a_declared_tool_that_is_current() {
    let app = App::new(Catalogue::new());
    fs::create_dir_all(app.root.join("home")).unwrap();
    let declared = r#"{"schemaVersion":1,"dependencies":{"kscript/fmt":{"version":"0.1.0"}}}"#;
    app.put("home/kscript.json", declared);
    let reply = app.ok(&["lib", "update", "--global"]);
    assert_eq!(reason(&reply, "kscript/fmt"), "current");
    assert_eq!(app.text("home/kscript.json"), declared);
}

/// A library with the command `name` that runs in a project.
#[cfg(feature = "host")]
fn runs(id: &str, version: &str, name: &str, shared: &[&str]) -> Package {
    let source = "export fn run(): int => 1";
    library(id, version, source, shared).program(name, "run")
}

#[cfg(feature = "host")]
#[test]
fn every_command_that_comes_into_a_project_is_told() {
    let page = runs(PAGE, "1.0.0", "page", &[WIRE]);
    let wire = runs(WIRE, "1.0.0", "wire", &[]);
    let mut app = App::new(Catalogue::new().add(page).add(wire));
    let reply = app.ok(&["lib", "add", PAGE]);
    assert_eq!(reply["commands"], json!(["page", "wire"]), "{reply}");
    // A new version brings one command more, and a package with another.
    let wire = runs(WIRE, "1.1.0", "wire", &[TINT]).program("more", "run");
    let tint = runs(TINT, "1.0.0", "tint", &[]);
    let page = runs(PAGE, "1.0.0", "page", &[WIRE]);
    app.catalogue = Catalogue::new().add(page).add(wire).add(tint).build();
    let dry = app.ok(&["lib", "update", "--dry-run"]);
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reply["commands"], json!(["more", "tint"]), "{reply}");
    assert_eq!(dry["commands"], reply["commands"]);
    assert!(app.ok(&["lib", "update"]).get("commands").is_none());
}

#[cfg(feature = "host")]
#[test]
fn a_package_that_comes_along_takes_no_name_that_add_refuses() {
    for name in ["ide", "new", "lib"] {
        let page = library(PAGE, "1.0.0", OLD, &[WIRE]);
        let wire = runs(WIRE, "1.0.0", name, &[]);
        let app = App::new(Catalogue::new().add(page).add(wire));
        let state = app.state();
        let error = app.fails(&["lib", "add", PAGE], "KS_MANIFEST");
        assert_eq!(error[0]["package"], WIRE, "{error}");
        assert_eq!(app.state(), state);
    }
    // And with an update, for the one that moves and the one it brings.
    for (moved, brought) in [("ide", "tint"), ("wire", "ide")] {
        let mut app = App::new(before());
        app.ok(&["lib", "add", WIRE]);
        let wire = runs(WIRE, "0.2.0", moved, &[TINT]);
        let tint = runs(TINT, "1.0.0", brought, &[]);
        app.catalogue = Catalogue::new().add(wire).add(tint).build();
        let state = app.state();
        app.fails(&["lib", "update"], "KS_MANIFEST");
        assert_eq!(app.state(), state);
    }
}

#[cfg(feature = "host")]
#[test]
fn a_bundle_tells_the_commands_of_what_it_brings() {
    let wire = runs(WIRE, "1.0.0", "wire", &[]);
    let listed = Catalogue::new().add(kit("1.0.0", &[WIRE])).add(wire);
    let mut app = App::new(listed);
    let reply = app.ok(&["lib", "add", BUNDLE]);
    assert_eq!(reply["commands"], json!(["wire"]), "{reply}");
    // One that the bundle lists only now is told by the update.
    let wire = runs(WIRE, "1.0.0", "wire", &[]);
    let tint = runs(TINT, "1.0.0", "tint", &[]);
    let listed = Catalogue::new().add(kit("1.1.0", &[WIRE, TINT]));
    app.catalogue = listed.add(wire).add(tint).build();
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reply["commands"], json!(["tint"]), "{reply}");
}

/// A command of one export is kept beside the project. A release that changes
/// the form of one stops neither the others nor the next update.
#[cfg(feature = "host")]
#[test]
fn a_project_command_that_changes_its_form_stays_and_the_others_move() {
    let old = |name: &str| tool(name, "1.0.0", "{said: 1}");
    let mut app = App::new(Catalogue::new().add(old("greet")).add(old("shout")));
    app.put("kscript.json", r#"{"schemaVersion":1}"#);
    app.ok(&["lib", "add", "kscript/greet"]);
    app.ok(&["lib", "add", "kscript/shout"]);
    let greet = tool("greet", "1.1.0", "{said: 2}");
    let shout = runs("kscript/shout", "1.1.0", "shout", &[]);
    app.catalogue = Catalogue::new().add(greet).add(shout).build();
    let files = |app: &App| {
        ["greet+kscript+greet", "shout+kscript+shout"]
            .map(|name| app.text(&format!(".kscript-tools/{name}.json")))
    };
    let before = files(&app);
    let state = app.state();
    app.fails(&["lib", "update", "kscript/shout"], "KS_PACKAGE_CONFLICT");
    app.fails(
        &["lib", "update", "kscript/greet", "kscript/shout"],
        "KS_PACKAGE_CONFLICT",
    );
    assert_eq!(app.state(), state);
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reply["updated"].as_array().unwrap().len(), 1, "{reply}");
    assert_eq!(reason(&reply, "kscript/shout"), "right");
    assert_eq!(app.ok(&["greet"])["said"], 2);
    assert_eq!(files(&app)[1], before[1]);
}

/// The words of the help menu, the commands that it names to a program, and
/// the help of `command`.
#[cfg(feature = "host")]
fn menu(app: &App, command: &str) -> (String, bool, String) {
    let text = |args: &[&str]| String::from_utf8(app.output(args).stdout).unwrap();
    let named = app.ok(&["context"])["commands"].as_array().unwrap().clone();
    let named = named.iter().any(|name| name == command);
    (text(&["help"]), named, text(&["help", command]))
}

#[cfg(feature = "host")]
#[test]
fn a_command_of_a_package_is_listed_only_with_the_package() {
    let app = App::new(Catalogue::new());
    let listed = |menu: &str| menu.lines().any(|line| line.starts_with("  schedule "));
    let (menu_text, named, help) = menu(&app, "schedule");
    assert!(!listed(&menu_text) && !named, "{menu_text}");
    assert!(help.contains("kscript lib add kscript/schedule"), "{help}");

    fs::create_dir_all(app.root.join("own/src")).unwrap();
    app.put("own/src/index.kscript", "export fn one(): int => 1");
    let manifest = |menu: &str| {
        format!(
            r#"{{"schemaVersion":1,"kind":"library","name":"kscript/schedule","version":"1.0.0","exports":{{".":"src/index.kscript"}}{menu}}}"#
        )
    };
    app.put("own/kscript.json", &manifest(""));
    app.put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"kscript/schedule":{"path":"own"}}}"#,
    );
    // Without a declared entry it is named with its package.
    let (menu_text, named, help) = menu(&app, "schedule");
    assert!(listed(&menu_text) && named, "{menu_text}");
    assert!(!help.contains("kscript lib add"), "{help}");

    let declared = r#","menu":{"schedule":{"summary":"Marker","group":"Inspect"}}"#;
    app.put("own/kscript.json", &manifest(declared));
    app.put(
        "uses.kscript",
        "import \"kscript/schedule\" as own\necho own.one()",
    );
    app.ok(&["lock", "uses.kscript"]);
    let (menu_text, ..) = menu(&app, "schedule");
    let (_, inspect) = menu_text.split_once("\nInspect\n").unwrap();
    let inspect = inspect.split_once("\n\n").unwrap().0;
    assert!(listed(inspect) && inspect.contains("Marker"), "{menu_text}");
    assert!(inspect.contains("(kscript/schedule)"), "{menu_text}");
}

const BUNDLE: &str = "kscript/kit";

/// A bundle: nothing but the packages it lists.
fn kit(version: &str, members: &[&str]) -> Package {
    let listed: serde_json::Map<String, Value> = members
        .iter()
        .map(|id| (id.to_string(), json!({"shared": true})))
        .collect();
    let labels = ["dev", "local", "ci"];
    let manifest = json!({"schemaVersion":1,"kind":"library","name":BUNDLE,"version":version,
        "exports":{".":"src/index.kscript"},"dependencies":listed,"bundle":{"labels":labels}});
    Package::new(BUNDLE, version)
        .file("src/index.kscript", "// A bundle holds no code.\n")
        .file("kscript.json", &manifest.to_string())
}

fn bundled(version: &str, members: &[&str]) -> Catalogue {
    let greet = tool("greet", "1.0.0", "{said: 1}");
    let shout = tool("shout", "1.0.0", "{said: 1}");
    Catalogue::new()
        .add(kit(version, members))
        .add(greet)
        .add(shout)
        .add(tint())
}

#[test]
fn a_bundle_adds_what_it_lists_and_an_update_follows_it() {
    let mut app = App::new(bundled("1.0.0", &["kscript/greet", TINT]));
    app.fails(&["lib", "add", BUNDLE, "--allow", "service"], "KS_USAGE");
    let reply = app.ok(&["lib", "add", BUNDLE]);
    assert_eq!(reply["members"].as_array().unwrap().len(), 2, "{reply}");
    assert_eq!(
        app.dependency(BUNDLE)["labels"],
        json!(["dev", "local", "ci"])
    );
    assert!(app.dependency(TINT)["pin"].is_object());
    assert_eq!(app.ok(&["greet"])["said"], 1);

    // The bundle gains one and drops one. Nothing is taken away.
    app.catalogue = bundled("1.1.0", &["kscript/shout", TINT]).build();
    let dry = app.ok(&["lib", "update", "--dry-run"]);
    assert_eq!(dry["added"][0]["package"], "kscript/shout", "{dry}");
    app.fails(&["shout"], "KS_USAGE");
    let reply = app.ok(&["lib", "update"]);
    assert_eq!(reply["added"][0]["package"], "kscript/shout", "{reply}");
    assert_eq!(reason(&reply, "kscript/greet"), "dropped");
    assert_eq!(app.ok(&["shout"])["said"], 1);
    assert_eq!(app.ok(&["greet"])["said"], 1);
    // What it lists can be removed: the bundle does not hold it.
    app.ok(&["lib", "remove", TINT]);
}

#[test]
fn a_user_wide_bundle_adds_the_tools_and_names_the_rest() {
    let mut app = App::new(bundled("1.0.0", &["kscript/greet", TINT]));
    let project = app.state();
    let reply = app.ok(&["lib", "add", BUNDLE, "--global"]);
    assert_eq!(reply["members"][0]["package"], "kscript/greet", "{reply}");
    assert_eq!(reply["skipped"][0]["package"], TINT, "{reply}");
    app.catalogue = bundled("1.1.0", &["kscript/greet", "kscript/shout"]).build();
    let reply = app.ok(&["lib", "update", "--global"]);
    assert_eq!(reply["added"][0]["package"], "kscript/shout", "{reply}");
    assert_eq!(app.ok(&["shout"])["said"], 1);
    assert_eq!(app.state(), project);
}

#[test]
fn a_bundle_lists_plain_package_names_only() {
    let app = App::new(bundled("1.0.0", &[TINT]));
    let outside = app.root.join("elsewhere").display().to_string();
    let shared = json!({"shared": true});
    for (name, listed) in [
        ("../elsewhere", &shared),
        (outside.as_str(), &shared),
        ("acme/kit", &shared),
        (".", &shared),
        ("kscript/greet@1.0.0", &shared),
        ("kscript/greet", &json!({"shared": true, "path": "../x"})),
    ] {
        let manifest = json!({"schemaVersion":1,"kind":"library","name":"acme/kit",
            "version":"1.0.0","exports":{".":"src/index.kscript"},
            "dependencies":{name: listed},"bundle":{}});
        let kit = app.root.join("kit");
        fs::create_dir_all(kit.join("src")).unwrap();
        fs::write(kit.join("kscript.json"), manifest.to_string()).unwrap();
        fs::write(
            kit.join("src/index.kscript"),
            "// A bundle holds no code.\n",
        )
        .unwrap();
        let before = app.state();
        app.fails(&["lib", "add", "./kit"], "KS_MANIFEST");
        assert_eq!(app.state(), before, "{name}");
    }
}

/// A right that the project says `false` to is refused by name, and nothing
/// turns it into `true`.
#[cfg(all(feature = "host", feature = "ide"))]
#[test]
fn a_right_that_the_project_switched_off_is_said_to_be_off() {
    crate::support::needs_released_catalogue!();
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-off-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kscript.json"), r#"{"schemaVersion":1}"#).unwrap();
    std::fs::write(
        dir.join("main.kscript"),
        "import \"kscript/client\" as client\necho client.get(\"https://a.test/\").text()\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&dir)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    run(&["lib", "add", "kscript/client"]);
    let manifest = std::fs::read_to_string(dir.join("kscript.json")).unwrap();
    let mut data: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    data["dependencies"]["kscript/client"]["service"] = serde_json::json!(false);
    std::fs::write(dir.join("kscript.json"), data.to_string()).unwrap();
    run(&["lib", "get"]);
    let said = run(&["check", "main.kscript"]);
    assert!(said.contains(r#"says \"service\": false"#), "{said}");
    let said = run(&["lib", "add", "kscript/client", "--allow", "service"]);
    assert!(said.contains("switched this right off"), "{said}");
    let after = std::fs::read_to_string(dir.join("kscript.json")).unwrap();
    assert!(after.contains(r#""service":false"#), "{after}");
    std::fs::remove_dir_all(dir).unwrap();
}
