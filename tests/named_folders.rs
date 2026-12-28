//! `--read NAME=DIR` and its neighbours: several folders in one run, each
//! granted by its own flag and reached as `NAME:file`.
#![cfg(all(unix, feature = "host"))]

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

/// A package delegated the raw operations stands in for `kscript/io`.
const LIBRARY: &str = r#"
export fn text(name: string): string => hostRead(name)
export fn create(name: string, text: string): bool => hostWrite(name, text)
export fn copy(from: string, to: string): bool => hostCopy(from, to)
export fn move(from: string, to: string): bool => hostMove(from, to)
export fn delete(name: string, all: bool): bool => hostDelete(name, all)
"#;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("kscript-folders-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for folder in ["data", "photos", "out", "kept", "other", "files"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let folder = Self(root.canonicalize().unwrap());
        folder.put("data/a.txt", "data");
        folder.put("photos/a.txt", "photos");
        folder.put("other/a.txt", "other");
        folder.put("outside.txt", "outside");
        folder.put("files/index.kscript", LIBRARY);
        folder.put(
            "files/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/files","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"}}"#,
        );
        folder.put(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/files":{"path":"files",
            "host":["read","write","edit"]}}}"#,
        );
        folder.put("main.kscript", "import \"acme/files\" as files\n");
        let locked = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(["lock", "main.kscript"])
            .current_dir(&folder.0)
            .output()
            .unwrap();
        assert!(locked.status.success(), "{locked:?}");
        folder
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn run(&self, flags: &[&str], body: &str) -> Output {
        let main = format!("import \"acme/files\" as files\n{body}\n");
        self.put("main.kscript", &main);
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(["run", "main.kscript"])
            .args(flags)
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .output()
            .unwrap()
    }

    fn says(&self, flags: &[&str], body: &str) -> String {
        let output = self.run(flags, body);
        let said = [&output.stdout[..], &output.stderr[..]].concat();
        String::from_utf8_lossy(&said).into_owned()
    }

    fn prints(&self, flags: &[&str], body: &str, expected: &str) {
        let output = self.run(flags, body);
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{body}: {output:?}");
        assert!(said.contains(expected), "{body}: {said}");
    }

    fn refuses(&self, flags: &[&str], body: &str, code: &str) {
        let output = self.run(flags, body);
        let said = self.says(flags, body);
        assert!(!output.status.success(), "{body}: {said}");
        assert!(said.contains(code), "{body} {flags:?}: {said}");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const TWO: [&str; 4] = ["--read", "data", "--read", "photos=photos"];

#[test]
fn each_folder_is_reached_by_its_own_name() {
    let folder = Folder::new("names");
    folder.prints(
        &TWO,
        "echo \"{files.text(\"a.txt\")} {files.text(\"photos:a.txt\")}\"",
        "data photos",
    );
    // A named folder alone is no folder without a name, and the other way.
    folder.refuses(
        &["--read", "photos=photos"],
        "echo files.text(\"a.txt\")",
        "KS_GRANT",
    );
    folder.refuses(
        &["--read", "data"],
        "echo files.text(\"photos:a.txt\")",
        "KS_GRANT",
    );
    // A name that no flag gave, and nothing outside its folder.
    for name in [
        "other:a.txt",
        "photos:../outside.txt",
        "photos:/etc/passwd",
        "photos:photos:a.txt",
        "temp:photos:a.txt",
        "known:a.txt",
        "p:a.txt",
    ] {
        folder.refuses(&TWO, &format!("echo files.text(\"{name}\")"), "KS_GRANT");
    }
    // The right to read is that of this name only.
    let flags = ["--read", "data", "--write", "out=out"];
    folder.refuses(&flags, "echo files.text(\"out:a.txt\")", "KS_GRANT");
    folder.refuses(&flags, "files.create(\"new.txt\", \"x\")", "KS_GRANT");
    folder.prints(
        &flags,
        "files.create(\"out:new.txt\", files.text(\"a.txt\"))\necho 1",
        "1",
    );
    assert_eq!(
        fs::read_to_string(folder.0.join("out/new.txt")).unwrap(),
        "data"
    );
    assert!(!folder.0.join("data/new.txt").exists());
}

#[test]
fn a_copy_crosses_folders_and_a_move_does_not() {
    let folder = Folder::new("move");
    let flags = [
        "--read",
        "photos=photos",
        "--edit",
        "kept=kept",
        "--write",
        "out=out",
    ];
    folder.prints(
        &flags,
        "files.copy(\"photos:a.txt\", \"out:b.txt\")\necho 1",
        "1",
    );
    assert_eq!(
        fs::read_to_string(folder.0.join("out/b.txt")).unwrap(),
        "photos"
    );
    folder.put("kept/c.txt", "c");
    for body in [
        "files.move(\"kept:c.txt\", \"out:c.txt\")",
        "files.move(\"kept:c.txt\", \"c.txt\")",
        // `out` may get new files only.
        "files.move(\"out:b.txt\", \"out:d.txt\")",
        "files.delete(\"photos:a.txt\", false)",
    ] {
        let output = folder.run(&flags, body);
        assert!(!output.status.success(), "{body}: {output:?}");
    }
    assert!(folder.0.join("kept/c.txt").exists() && folder.0.join("photos/a.txt").exists());
    folder.prints(
        &flags,
        "files.move(\"kept:c.txt\", \"kept:d.txt\")\necho 1",
        "1",
    );
    assert!(folder.0.join("kept/d.txt").exists());
}

#[test]
fn no_granted_folder_is_moved_from_the_folder_that_holds_it() {
    let folder = Folder::new("holds");
    let flags = ["--edit", ".", "--read", "photos=photos"];
    for body in [
        "files.move(\"photos\", \"gone\")",
        "files.delete(\"photos\", true)",
    ] {
        folder.refuses(&flags, body, "KS_GRANT");
    }
    assert!(folder.0.join("photos/a.txt").exists());
}

#[test]
fn a_flag_that_says_two_things_is_refused() {
    let folder = Folder::new("flags");
    for flags in [
        &["--read", "data", "--read", "photos"][..],
        &["--read", "one=data", "--read", "one=photos"],
        &["--edit", "one=kept", "--write", "one=out"],
        &["--read", "temp=data"],
        &["--read", "a=data"],
        &["--read", "one=missing"],
    ] {
        folder.refuses(flags, "echo 1", "KS_GRANT");
    }
    // A path with `=` that is no name stays a path.
    fs::create_dir(folder.0.join("x=y")).unwrap();
    folder.put("x=y/a.txt", "path");
    folder.prints(&["--read", "./x=y"], "echo files.text(\"a.txt\")", "path");
}

#[test]
fn a_built_program_takes_the_same_flags() {
    let folder = Folder::new("built");
    let body = "echo files.text(\"photos:a.txt\")\necho files.text(\"other:a.txt\")";
    folder.put(
        "main.kscript",
        &format!("import \"acme/files\" as files\n{body}\n"),
    );
    let built = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["build", "main.kscript", "--out", "app"])
        .current_dir(&folder.0)
        .env("KSCRIPT_TEST_DENY_WARNINGS", "1")
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let output = Command::new(folder.0.join("app"))
        .args(["--read", "photos=photos"])
        .current_dir(&folder.0)
        .output()
        .unwrap();
    let said = [&output.stdout[..], &output.stderr[..]].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(!output.status.success(), "{said}");
    assert!(
        said.contains("photos") && said.contains("KS_GRANT"),
        "{said}"
    );
}
