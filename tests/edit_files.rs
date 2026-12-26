#![cfg(feature = "host")]
//! Looking at files under `--read` and changing them under `--edit`, on the VM
//! and in a standalone program. A package delegated the raw operations stands
//! in for `kscript/io`.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const LIBRARY: &str = r#"
export fn info(name: string): map? => hostStat(name)
export fn list(folder: string, deep: bool): map => hostList(folder, deep)
export fn text(name: string): string => hostRead(name)
export fn create(name: string, text: string): bool => hostWrite(name, text)
export fn folder(name: string): bool => hostCreateFolder(name)
export fn copy(from: string, to: string): bool => hostCopy(from, to)
export fn replace(name: string, text: string): bool => hostReplace(name, text)
export fn append(name: string, text: string): bool => hostAppend(name, text)
export fn move(from: string, to: string): bool => hostMove(from, to)
export fn delete(name: string, all: bool): bool => hostDelete(name, all)
export fn link(name: string, to: string): bool => hostLink(to, name)
export fn running(task: string) { hostRunning(task, 1h) }
"#;

pub(crate) struct Project(pub(crate) PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    pub(crate) fn new(label: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-edit-{}-{label}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("files")).unwrap();
        let project = Self(root);
        project.write("files/index.kscript", LIBRARY);
        project.write(
            "files/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/files","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
        );
        project.grant(json!(["read", "write", "edit"]));
        project
    }

    pub(crate) fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    pub(crate) fn grant(&self, grants: Value) {
        let manifest = json!({"schemaVersion":1,"dependencies":{
            "acme/files":{"path":"files","host":grants}}});
        self.write("kscript.json", &manifest.to_string());
    }

    pub(crate) fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }

    pub(crate) fn ok(&self, args: &[&str]) {
        let output = self.cli(args);
        assert!(output.status.success(), "{args:?} {output:?}");
    }

    pub(crate) fn main(&self, main: &str) {
        let main = format!("import \"acme/files\" as files\n{main}\n");
        self.write("main.kscript", &main);
        self.ok(&["lock", "main.kscript"]);
    }

    /// Runs `main.kscript`, on the VM without `app`, from the folder that
    /// `before` makes, and gives the result to `after`.
    pub(crate) fn run(
        &self,
        app: Option<&Path>,
        flags: &[&str],
        before: impl Fn(&Path),
        after: impl Fn(Result<Vec<String>, String>, &Path),
    ) {
        let data = self.0.join("data");
        let _ = fs::remove_dir_all(&data);
        fs::create_dir(&data).unwrap();
        before(&data);
        let output = match app {
            None => self.cli(&[&["run", "main.kscript"], flags].concat()),
            Some(app) => {
                let mut command = Command::new(app);
                command.current_dir(&self.0).args(flags).output().unwrap()
            }
        };
        after(result(&output, app.is_none()), &data);
    }

    /// Runs `main` on the VM and as a program of its own.
    pub(crate) fn both(
        &self,
        main: &str,
        flags: &[&str],
        before: impl Fn(&Path),
        after: impl Fn(Result<Vec<String>, String>, &Path),
    ) {
        self.main(main);
        let app = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let _ = fs::remove_file(&app);
        self.ok(&["build", "main.kscript", "--out", app.to_str().unwrap()]);
        for app in [None, Some(&*app)] {
            self.run(app, flags, &before, &after);
        }
    }

    /// Runs `main`, which fails and changes nothing. On the VM: a build for
    /// each line of a table takes long, and both have the same host.
    fn refused(&self, main: &str, flags: &[&str], code: &str) {
        let before = |data: &Path| {
            fs::write(data.join("a.txt"), "old").unwrap();
            fs::create_dir(data.join("full")).unwrap();
            fs::write(data.join("full/b.txt"), "b").unwrap();
        };
        self.main(main);
        self.run(None, flags, before, |result, data| {
            assert_eq!(result, Err(code.to_owned()), "{main} {flags:?}");
            assert_eq!(names(data), ["a.txt", "full", "full/b.txt"], "{main}");
            assert_eq!(read(data, "a.txt"), "old", "{main}");
        });
    }
}

pub(crate) fn result(output: &Output, vm: bool) -> Result<Vec<String>, String> {
    if output.status.success() {
        let text = if vm {
            let result: Value = serde_json::from_slice(&output.stdout).unwrap();
            result["result"]["output"].as_str().unwrap().to_owned()
        } else {
            String::from_utf8(output.stdout.clone()).unwrap()
        };
        return Ok(text.lines().map(str::to_owned).collect());
    }
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    Err(if vm {
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        result["diagnostics"][0]["code"].as_str().unwrap().into()
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        error.split_whitespace().next().unwrap().into()
    })
}

fn read(data: &Path, name: &str) -> String {
    fs::read_to_string(data.join(name)).unwrap()
}

/// Everything below `folder`, so a file that should not be there shows.
pub(crate) fn names(folder: &Path) -> Vec<String> {
    fn visit(folder: &Path, prefix: &str, found: &mut Vec<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_str().unwrap());
            found.push(name.clone());
            if entry.file_type().unwrap().is_dir() {
                visit(&entry.path(), &format!("{name}/"), found);
            }
        }
    }
    let mut found = Vec::new();
    visit(folder, "", &mut found);
    found.sort();
    found
}

const READ: [&str; 2] = ["--read", "data"];
const WRITE: [&str; 2] = ["--write", "data"];
const EDIT: [&str; 2] = ["--edit", "data"];

#[test]
fn edit_replaces_appends_moves_and_deletes() {
    let project = Project::new("edit");
    project.both(
        r#"files.replace("a.txt", "new")
files.replace("made.txt", "made")
files.append("log.txt", "one\n")
files.append("log.txt", "two\n")
files.create("first.txt", "first")
files.folder("sub")
files.move("a.txt", "sub/b.txt")
files.move("sub", "moved")
echo files.delete("made.txt", false)
echo files.delete("made.txt", false)
echo files.delete("nowhere/made.txt", false)
files.folder("empty")
echo files.delete("empty", false)
echo files.delete("full", true)"#,
        &EDIT,
        |data| {
            fs::write(data.join("a.txt"), "a longer old text").unwrap();
            fs::create_dir_all(data.join("full/deep")).unwrap();
            fs::write(data.join("full/deep/c.txt"), "c").unwrap();
        },
        |result, data| {
            let words = ["true", "false", "false", "true", "true"];
            assert_eq!(result, Ok(words.map(str::to_owned).to_vec()));
            // Nothing is left of the way a file is replaced.
            let left = ["first.txt", "log.txt", "moved", "moved/b.txt"];
            assert_eq!(names(data), left);
            assert_eq!(read(data, "moved/b.txt"), "new");
            assert_eq!(read(data, "log.txt"), "one\ntwo\n");
        },
    );
}

#[test]
fn write_alone_still_creates_and_never_changes() {
    let project = Project::new("write");
    let changes = [
        r#"files.replace("a.txt", "x")"#,
        r#"files.replace("new.txt", "x")"#,
        r#"files.append("a.txt", "x")"#,
        r#"files.move("a.txt", "b.txt")"#,
        r#"files.delete("a.txt", false)"#,
        r#"files.delete("full", true)"#,
    ];
    for change in changes {
        project.refused(change, &[&READ[..], &WRITE].concat(), "KS_EDIT");
    }
    project.refused(changes[0], &[], "KS_EDIT");
    let old = |data: &Path| fs::write(data.join("a.txt"), "old").unwrap();
    project.both(changes[0], &WRITE, old, |result, data| {
        assert_eq!(result, Err("KS_EDIT".into()));
        assert_eq!(read(data, "a.txt"), "old");
    });
    project.refused(r#"files.create("a.txt", "x")"#, &WRITE, "KS_EXISTS");
    // Holding more does not turn creating into replacing.
    project.refused(r#"files.create("a.txt", "x")"#, &EDIT, "KS_EXISTS");
    project.refused(
        r#"files.create("no/a.txt", "x")"#,
        &WRITE,
        "KS_FILE_MISSING",
    );
    project.both(
        r#"files.folder("new")
files.create("new/a.txt", "x")
echo files.folder("new")"#,
        &WRITE,
        |_| {},
        |result, data| {
            assert_eq!(result, Ok(vec!["false".to_owned()]));
            assert_eq!(names(data), ["new", "new/a.txt"]);
        },
    );
}

#[test]
fn a_refused_change_leaves_everything_as_it_was() {
    let project = Project::new("refused");
    for (main, code) in [
        (r#"files.delete("full", false)"#, "KS_NOT_EMPTY"),
        (r#"files.move("a.txt", "full/b.txt")"#, "KS_EXISTS"),
        (r#"files.move("full", "full/inside")"#, "KS_DESTINATION"),
        (r#"files.move("gone", "b.txt")"#, "KS_FILE_MISSING"),
        (r#"files.move("a.txt", "gone/b.txt")"#, "KS_FILE_MISSING"),
        (r#"files.folder("a.txt")"#, "KS_EXISTS"),
        (r#"files.folder("one/two")"#, "KS_FILE_MISSING"),
        (r#"files.replace("full", "x")"#, "KS_GRANT"),
        (r#"files.append("full", "x")"#, "KS_GRANT"),
        (
            r#"files.replace("a.txt", "x"->repeat(1048576) + "x")"#,
            "KS_VALUE_LIMIT",
        ),
    ] {
        project.refused(main, &EDIT, code);
    }
}

#[test]
fn a_path_outside_is_refused_at_both_ends_and_says_nothing() {
    let project = Project::new("outside");
    project.write("secret.txt", "secret");
    let all = [&READ[..], &EDIT].concat();
    // The first is there and the second is not. Neither answer may show it.
    for outside in [
        "../secret.txt",
        "../nothing.txt",
        "/etc/hosts",
        "/etc/nothing",
    ] {
        for call in [
            format!(r#"files.info("{outside}")"#),
            format!(r#"files.list("{outside}", true)"#),
            format!(r#"echo files.text("{outside}")"#),
            format!(r#"files.folder("{outside}")"#),
            format!(r#"files.replace("{outside}", "x")"#),
            format!(r#"files.append("{outside}", "x")"#),
            format!(r#"files.delete("{outside}", true)"#),
            format!(r#"files.move("{outside}", "b.txt")"#),
            format!(r#"files.move("a.txt", "{outside}")"#),
            format!(r#"files.copy("{outside}", "b.txt")"#),
            format!(r#"files.copy("a.txt", "{outside}")"#),
        ] {
            project.refused(&call, &all, "KS_GRANT");
        }
    }
    assert_eq!(read(&project.0, "secret.txt"), "secret");
}

#[test]
fn looking_needs_read_and_a_missing_file_is_an_answer() {
    let project = Project::new("look");
    let main = r#"
let found = files.info("a.txt")
echo "{found?.name} {found?.folder} {found?.size}"
echo (found?.changed ?? 0) > 1600000000000
echo files.info("full")?.folder
echo files.info("gone.txt") == null
echo files.info("gone/a.txt") == null
echo files.info("a.txt/b") == null"#;
    let before = |data: &Path| {
        fs::write(data.join("a.txt"), "é!").unwrap();
        fs::create_dir(data.join("full")).unwrap();
    };
    project.both(main, &READ, before, |result, _| {
        let lines = result.unwrap();
        assert_eq!(lines[0], "a.txt false 3");
        assert!(lines[1..].iter().all(|line| line == "true"), "{lines:?}");
    });
    // Not every disk keeps when a file was made.
    let dated = fs::metadata(&project.0).unwrap().created().is_ok();
    let main = r#"
let found: map = files.info("a.txt") ?? {}
let listed: map = files.list("", false)
let first: map = listed.items[0]
echo found->has("created")
echo (found->get("created") ?? found.changed) > 1600000000000
echo found->get("created") == first->get("created")"#;
    project.both(main, &READ, before, |result, _| {
        let lines = result.unwrap();
        assert_eq!(lines, [dated.to_string(), "true".into(), "true".into()]);
    });
    for call in [
        r#"files.info("a.txt")"#,
        r#"files.info("gone.txt")"#,
        r#"files.list("", true)"#,
        r#"files.list("gone", true)"#,
        r#"files.copy("a.txt", "b.txt")"#,
        r#"files.copy("gone.txt", "b.txt")"#,
    ] {
        project.refused(call, &EDIT, "KS_GRANT");
    }
    project.refused(r#"echo files.text("gone.txt")"#, &READ, "KS_FILE_MISSING");
    project.refused(r#"files.list("gone", false)"#, &READ, "KS_FILE_MISSING");
}

#[test]
fn a_listing_is_sorted_and_says_what_it_left_out() {
    let project = Project::new("list");
    let main = r#"
fn show(folder: string, deep: bool) {
    let found = files.list(folder, deep)
    echo "{found.items->map(fn(item) => item.folder ? item.name + "/" : "{item.name}={item.size}")->join(" ")} {found.more} {found.skipped}"
}
show("", false)
show("", true)
show("sub", true)"#;
    let before = |data: &Path| {
        fs::create_dir_all(data.join("sub/deep")).unwrap();
        for (name, text) in [
            ("b.txt", "bb"),
            ("a.txt", "a"),
            ("sub/deep/c.txt", ""),
            ("sub/a", ""),
        ] {
            fs::write(data.join(name), text).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("b.txt", data.join("link")).unwrap();
    };
    let skipped = usize::from(cfg!(unix));
    project.both(main, &READ, before, |result, _| {
        assert_eq!(
            result.unwrap(),
            [
                format!("a.txt=1 b.txt=2 sub/ false {skipped}"),
                format!("a.txt=1 b.txt=2 sub/ sub/a=0 sub/deep/ sub/deep/c.txt=0 false {skipped}"),
                "sub/a=0 sub/deep/ sub/deep/c.txt=0 false 0".to_owned(),
            ]
        );
    });
}

#[test]
fn copy_reads_one_folder_and_creates_in_another() {
    let project = Project::new("copy");
    fs::create_dir(project.0.join("input")).unwrap();
    let bytes = [0, 159, 146, 150, 10];
    fs::write(project.0.join("input/image"), bytes).unwrap();
    let main = r#"echo files.copy("image", "image")"#;
    for flag in ["--write", "--edit"] {
        let flags = ["--read", "input", flag, "data"];
        project.both(
            main,
            &flags,
            |_| {},
            |result, data| {
                assert_eq!(result, Ok(vec!["true".to_owned()]));
                assert_eq!(fs::read(data.join("image")).unwrap(), bytes);
            },
        );
        let old = |data: &Path| fs::write(data.join("image"), "old").unwrap();
        project.both(main, &flags, old, |result, data| {
            assert_eq!(result, Err("KS_EXISTS".into()));
            assert_eq!(read(data, "image"), "old");
        });
    }
    project.refused(main, &["--read", "input"], "KS_GRANT");
}

#[test]
fn a_granted_folder_is_never_deleted_or_moved() {
    let project = Project::new("granted");
    let before = |data: &Path| {
        fs::create_dir_all(data.join("in/deep")).unwrap();
        fs::write(data.join("in/deep/a.txt"), "a").unwrap();
    };
    for call in [
        r#"files.delete("in", true)"#,
        r#"files.delete("in/deep", true)"#,
        r#"files.move("in", "out")"#,
        r#"files.move("in/deep", "out")"#,
    ] {
        let flags = ["--read", "data/in/deep", "--edit", "data"];
        project.main(call);
        project.run(None, &flags, before, |result, data| {
            assert_eq!(result, Err("KS_GRANT".into()), "{call}");
            assert_eq!(names(data), ["in", "in/deep", "in/deep/a.txt"], "{call}");
        });
    }
    // The folder itself has no name that a call accepts.
    for name in ["", ".", "./", "in/..", "/"] {
        for call in [
            format!(r#"files.delete("{name}", true)"#),
            format!(r#"files.move("{name}", "out")"#),
            format!(r#"files.replace("{name}", "x")"#),
        ] {
            project.refused(&call, &EDIT, "KS_GRANT");
        }
    }
}

#[test]
fn flags_that_would_contradict_each_other_are_refused() {
    let project = Project::new("flags");
    fs::create_dir(project.0.join("other")).unwrap();
    let main = r#"echo files.replace("a.txt", "new")"#;
    for flags in [
        &["--edit", "data", "--edit", "data"][..],
        // Two folders: a new file and a changed one would not be the same file.
        &["--write", "other", "--edit", "data"],
        &["--public", "data", "--edit", "data"],
        &["--edit", "missing"],
        &["--edit"],
    ] {
        project.refused(main, flags, "KS_GRANT");
    }
    let flags = [&WRITE[..], &EDIT].concat();
    project.both(
        main,
        &flags,
        |_| {},
        |result, data| {
            assert_eq!(result, Ok(vec!["true".to_owned()]));
            assert_eq!(names(data), ["a.txt"]);
        },
    );
}

#[test]
fn a_package_needs_the_delegation_for_each_operation() {
    let project = Project::new("delegation");
    project.write(
        "main.kscript",
        "import \"acme/files\" as files\nfiles.go()\n",
    );
    for (right, others, call) in [
        ("read", json!(["write", "edit"]), "hostStat(\"a\")"),
        (
            "read",
            json!(["write", "edit"]),
            "hostReadOrNull(\"a\", false)",
        ),
        ("read", json!(["write", "edit"]), "hostList(\"\", true)"),
        ("write", json!(["read", "edit"]), "hostCreateFolder(\"a\")"),
        (
            "edit",
            json!(["read", "write"]),
            "hostReplace(\"a\", \"b\")",
        ),
        ("edit", json!(["read", "write"]), "hostAppend(\"a\", \"b\")"),
        ("edit", json!(["read", "write"]), "hostMove(\"a\", \"b\")"),
        ("edit", json!(["read", "write"]), "hostDelete(\"a\", true)"),
    ] {
        project.write(
            "files/index.kscript",
            &format!("export fn go(): any => {call}\n"),
        );
        project.grant(json!([right]));
        project.ok(&["lock", "main.kscript"]);
        project.grant(others);
        let output = project.cli(&["lock", "main.kscript"]);
        assert_eq!(result(&output, true), Err("KS_GRANT".into()), "{call}");
    }
    // A copy reads and creates.
    project.write(
        "files/index.kscript",
        "export fn go(): any => hostCopy(\"a\", \"b\")\n",
    );
    for (grants, allowed) in [
        (json!(["read"]), false),
        (json!(["write", "edit"]), false),
        (json!(["read", "write"]), true),
    ] {
        project.grant(grants.clone());
        let output = project.cli(&["lock", "main.kscript"]);
        assert_eq!(output.status.success(), allowed, "{grants}");
    }
    // Adding the right to change files needs another look at the lock.
    project.grant(json!(["read", "write", "edit"]));
    let output = project.cli(&["check", "main.kscript"]);
    assert_eq!(result(&output, true), Err("KS_LOCK_DRIFT".into()));
}

/// `io.link`: one step from the old target to the new, and never a way out.
#[cfg(unix)]
#[test]
fn a_link_leads_down_only_and_turns_in_one_step() {
    let project = Project::new("link");
    let before = |data: &Path| {
        for folder in ["releases/v1", "releases/v2", "site"] {
            fs::create_dir_all(data.join(folder)).unwrap();
        }
        fs::write(data.join("releases/v1/page"), "one").unwrap();
        fs::write(data.join("releases/v2/page"), "two").unwrap();
    };
    let main = r#"
echo files.link("current", "releases/v1")
echo files.link("current", "releases/v2")
echo files.link("releases/last", "releases/v1/page")
files.move("releases", "old")
let listed: map = files.list("", false)
echo listed.skipped"#;
    let flags = ["--read", "data", "--edit", "data"];
    project.both(main, &flags, before, |result, data| {
        assert_eq!(result.unwrap(), ["true", "true", "true", "1"]);
        let way = |link: &str| fs::read_link(data.join(link)).unwrap();
        assert_eq!(way("current"), Path::new("releases/v2"));
        // Moved with its folder, it still leads below it.
        assert_eq!(way("old/last"), Path::new("v1/page"));
        assert_eq!(read(data, "old/last"), "one");
    });
}

#[cfg(unix)]
#[test]
fn a_link_is_refused_out_of_its_folder_and_over_what_is_there() {
    use std::os::unix::fs::symlink;
    let project = Project::new("link-refused");
    project.write("secret.txt", "secret");
    for (main, code) in [
        // Up and aside, the link itself, and inside itself.
        (r#"files.link("full/up", "a.txt")"#, "KS_DESTINATION"),
        (r#"files.link("full", "full")"#, "KS_DESTINATION"),
        (r#"files.link("full", "full/b.txt")"#, "KS_DESTINATION"),
        (r#"files.link("out", "../secret.txt")"#, "KS_GRANT"),
        (r#"files.link("out", "/etc/hosts")"#, "KS_GRANT"),
        (r#"files.link("../out", "a.txt")"#, "KS_DESTINATION"),
        (
            r#"files.link("full/.kscript-app", "full/b.txt")"#,
            "KS_GRANT",
        ),
        (r#"files.link("gone", "nothing.txt")"#, "KS_FILE_MISSING"),
        (r#"files.link("a.txt", "full/b.txt")"#, "KS_EXISTS"),
        (r#"files.link("full", "a.txt")"#, "KS_EXISTS"),
    ] {
        project.refused(main, &EDIT, code);
    }
    project.refused(r#"files.link("new", "a.txt")"#, &WRITE, "KS_EDIT");
    project.refused(r#"files.link("new", "a.txt")"#, &READ, "KS_EDIT");
    // A link that somebody else made to elsewhere is not turned, and no link
    // is a way to a target.
    project.main(r#"files.link("out", "a.txt")"#);
    for (to, over) in [
        ("../secret.txt", "out"),
        ("/etc/hosts", "out"),
        ("a.txt", "other"),
    ] {
        let before = |data: &Path| {
            fs::write(data.join("a.txt"), "old").unwrap();
            symlink(to, data.join(over)).unwrap();
        };
        let main = match over {
            "out" => r#"files.link("out", "a.txt")"#,
            _ => r#"files.link("out", "other")"#,
        };
        project.main(main);
        project.run(None, &EDIT, before, |result, data| {
            assert_eq!(result, Err("KS_GRANT".to_owned()), "{to} {over}");
            assert_eq!(fs::read_link(data.join(over)).unwrap(), Path::new(to));
        });
    }
}

/// `--read known:downloads` grants the folder of that name, wherever it is.
#[cfg(unix)]
#[test]
fn a_folder_that_a_person_knows_by_name_is_granted_by_that_name() {
    let project = Project::new("known");
    let home = project.0.join("home");
    // On Linux the desktop's own settings say where it is.
    let downloads = if cfg!(target_os = "macos") {
        "Downloads"
    } else {
        "Geladen"
    };
    fs::create_dir_all(home.join(downloads)).unwrap();
    fs::create_dir(home.join(".config")).unwrap();
    fs::write(
        home.join(".config/user-dirs.dirs"),
        "XDG_DOWNLOAD_DIR=\"$HOME/Geladen\"\nXDG_DESKTOP_DIR=\"$HOME/\"\n",
    )
    .unwrap();
    fs::write(home.join(downloads).join("a.txt"), "got").unwrap();
    project.main(r#"echo files.text("a.txt")"#);
    let run = |flag: &str, folder: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .env("HOME", &home)
            .args(["run", "main.kscript", flag, folder])
            .output()
            .unwrap();
        result(&output, true)
    };
    let got = Ok(vec!["got".to_owned()]);
    assert_eq!(run("--read", "known:downloads"), got);
    let refused = Err("KS_GRANT".to_owned());
    // No name, no such folder, and one that is switched off on Linux, which
    // would grant the whole home folder.
    for folder in ["known:", "known:secrets", "known:music", "known:desktop"] {
        assert_eq!(run("--read", folder), refused, "{folder}");
    }
}

/// `--read logs=DIR` and `logs:name`: more folders than one, each on its own.
#[test]
fn more_folders_have_a_name_that_the_script_says() {
    let project = Project::new("named");
    let before = |data: &Path| {
        for folder in ["one", "two", "three/sub"] {
            fs::create_dir_all(data.join(folder)).unwrap();
        }
        fs::write(data.join("one/a.txt"), "first").unwrap();
        fs::write(data.join("two/a.txt"), "second").unwrap();
    };
    let main = r#"
echo files.text("a.txt")
echo files.text("b:a.txt")
echo files.info("b:a.txt")?.name
let top: map = files.list("b:", false)
let first: map = top.items[0]
echo first.name
files.create("b:made.txt", "x")
files.folder("c:sub/new")
files.move("b:made.txt", "c:sub/moved.txt")
let below: map = files.list("c:sub", false)
let moved: map = below.items[0]
let made: map = below.items[1]
echo moved.name
echo made.name"#;
    let flags = [
        "--read",
        "data/one",
        "--read",
        "b=data/two",
        "--read",
        "c=data/three",
        "--edit",
        "b=data/two",
        "--edit",
        "c=data/three",
    ];
    project.both(main, &flags, before, |result, data| {
        let lines = [
            "first",
            "second",
            "b:a.txt",
            "b:a.txt",
            "c:sub/moved.txt",
            "c:sub/new",
        ];
        assert_eq!(result.unwrap(), lines);
        assert_eq!(read(data, "three/sub/moved.txt"), "x");
    });
}

#[test]
fn a_folder_with_a_name_gives_no_more_than_that_folder() {
    let project = Project::new("named-refused");
    project.write("secret.txt", "secret");
    let named = ["--read", "b=data/full", "--edit", "b=data/full"];
    // Nothing is granted without a name, under another name or above it.
    for main in [
        r#"echo files.text("b.txt")"#,
        r#"echo files.text("c:b.txt")"#,
        r#"echo files.text("b:../a.txt")"#,
        r#"echo files.text("b:/etc/hosts")"#,
        r#"echo files.text("b::b.txt")"#,
        r#"files.create("made.txt", "x")"#,
        r#"files.delete("b:", true)"#,
        r#"files.move("b:", "b:other")"#,
        r#"files.move("b:b.txt", "made.txt")"#,
    ] {
        project.refused(main, &named, "KS_GRANT");
    }
    // A link leads below its own folder, not into another one.
    let both = ["--edit", "data", "--edit", "b=data/full"];
    #[cfg(unix)]
    for main in [
        r#"files.link("now", "b:b.txt")"#,
        r#"files.link("b:now", "a.txt")"#,
    ] {
        project.refused(main, &both, "KS_DESTINATION");
    }
    // A folder that holds a granted one stays where it is.
    project.refused(r#"files.move("full", "else")"#, &both, "KS_GRANT");
    project.main(r#"echo "ran""#);
    let before = |data: &Path| fs::create_dir(data.join("full")).unwrap();
    // The same name twice, two folders without a name, one name for two
    // folders that are written, and a public folder that is written.
    for flags in [
        ["--read", "b=data", "--read", "b=data/full"],
        ["--read", "data", "--read", "data/full"],
        ["--write", "b=data", "--edit", "b=data/full"],
        ["--edit", "b=data/full", "--public", "data"],
    ] {
        project.run(None, &flags, before, |result, _| {
            assert_eq!(result, Err("KS_GRANT".to_owned()), "{flags:?}");
        });
    }
    // Eight of them, and no ninth.
    let many: Vec<String> = (0..9).map(|n| format!("f{n}=data")).collect();
    let flags: Vec<&str> = many.iter().flat_map(|one| ["--read", one]).collect();
    project.run(None, &flags[..16], before, |result, _| {
        assert_eq!(result.unwrap(), ["ran"]);
    });
    project.run(None, &flags, before, |result, _| {
        assert_eq!(result, Err("KS_VALUE_LIMIT".to_owned()));
    });
}
