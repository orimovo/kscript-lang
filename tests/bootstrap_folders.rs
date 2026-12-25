//! F23: `bootstrap {}` is universal and a library's `folders` load by
//! convention. Nothing here is a web application.
#![cfg(feature = "host")]
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Project(PathBuf);

impl Project {
    fn new(name: &str, manifest_extra: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-folders-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let p = Self(root);
        p.put(
            "kscript.json",
            &format!(
                r#"{{"schemaVersion":1{manifest_extra},"dependencies":{{"acme/cmds":{{"path":"libs/cmds"}}}}}}"#
            ),
        );
        p.put(
            "libs/cmds/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/cmds","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"},"folders":["commands"],"dependencies":{},"capabilities":[]}"#,
        );
        p.put(
            "libs/cmds/src/index.kscript",
            "export fn name(): string => \"cmds\"",
        );
        p
    }
    fn put(&self, path: &str, source: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    fn check(&self) -> (Option<i32>, Value) {
        self.checked("main.kscript")
    }
    fn checked(&self, file: &str) -> (Option<i32>, Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(["check", file])
            .output()
            .unwrap();
        let data = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        (out.status.code(), data)
    }
    fn loaded(&self) -> Vec<String> {
        self.loaded_by("main.kscript")
    }
    fn loaded_by(&self, file: &str) -> Vec<String> {
        let (code, data) = self.checked(file);
        assert_eq!(code, Some(0), "{data}");
        data["result"]["loaded"]
            .as_array()
            .map(|l| {
                l.iter()
                    .map(|e| {
                        // `file` is a native path, so the separator varies.
                        let file = Path::new(e["file"].as_str().unwrap());
                        file.file_name().unwrap().to_str().unwrap().to_owned()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    fn code(&self) -> String {
        let (code, data) = self.check();
        assert_eq!(code, Some(3), "{data}");
        data["diagnostics"][0]["code"].as_str().unwrap().to_owned()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const ENTRY: &str = "import \"acme/cmds\" as cmds\nfn main(): string => cmds.name()\n";

#[test]
fn a_non_web_bootstrap_lists_a_library_folder_file() {
    let p = Project::new("listing", "");
    p.put(
        "main.kscript",
        &format!("{ENTRY}bootstrap {{\n    commands(\"cli/hello.kscript\")\n}}\n"),
    );
    p.put("cli/hello.kscript", "export fn hello(): string => \"hi\"");
    assert_eq!(p.loaded(), ["hello.kscript"]);
    // An unlisted name is not a folder of any imported library.
    p.put(
        "main.kscript",
        &format!("{ENTRY}bootstrap {{\n    workers(\"cli/hello.kscript\")\n}}\n"),
    );
    assert_eq!(p.code(), "KS_BOOTSTRAP");
}

#[test]
fn default_folders_load_sorted_without_a_listing() {
    let p = Project::new("convention", "");
    p.put("main.kscript", ENTRY);
    // A missing default folder is fine.
    assert!(p.loaded().is_empty());
    for name in ["b", "a", "c"] {
        p.put(
            &format!("commands/{name}.kscript"),
            "export fn f(): int => 1",
        );
    }
    p.put("commands/notes.txt", "ignored");
    p.put("commands/x.test.kscript", "export fn t(): int => 1");
    assert_eq!(p.loaded(), ["a.kscript", "b.kscript", "c.kscript"]);
}

#[test]
fn another_program_loads_the_folders_from_the_project() {
    let p = Project::new("other", r#","paths":{"commands":"tools/cli"}"#);
    p.put("main.kscript", ENTRY);
    p.put("tools/cli/run.kscript", "export fn f(): int => 1");
    p.put("scripts/a.kscript", ENTRY);
    assert_eq!(p.loaded_by("scripts/a.kscript"), ["run.kscript"]);
    // One of the files on its own does not load itself again.
    p.put("tools/cli/run.kscript", ENTRY);
    assert!(p.loaded_by("tools/cli/run.kscript").is_empty());
    // A program that does not use the library needs none of its folders.
    p.put("scripts/b.kscript", "echo 1");
    assert!(p.loaded_by("scripts/b.kscript").is_empty());
    // The main one still reports a name that no library declares.
    p.put("main.kscript", "echo 1");
    assert_eq!(p.code(), "KS_FOLDER");
}

#[test]
fn paths_move_a_folder_and_a_missing_configured_folder_is_an_error() {
    let p = Project::new("paths", r#","paths":{"commands":"tools/cli"}"#);
    p.put("main.kscript", ENTRY);
    assert_eq!(p.code(), "KS_FOLDER");
    p.put("tools/cli/run.kscript", "export fn f(): int => 1");
    p.put("commands/ignored.kscript", "export fn f(): int => 1");
    assert_eq!(p.loaded(), ["run.kscript"]);
}

#[test]
fn paths_cannot_leave_the_project_or_name_an_undeclared_folder() {
    for paths in [
        r#","paths":{"commands":"../outside"}"#,
        r#","paths":{"commands":"/etc"}"#,
        r#","paths":{"commands":"a/../b"}"#,
    ] {
        let p = Project::new("escape", paths);
        p.put("main.kscript", ENTRY);
        assert_eq!(p.code(), "KS_MANIFEST", "{paths}");
    }
    let p = Project::new("undeclared", r#","paths":{"queues":"q"}"#);
    p.put("main.kscript", ENTRY);
    p.put("q/a.kscript", "export fn f(): int => 1");
    assert_eq!(p.code(), "KS_FOLDER");
}

#[cfg(unix)]
#[test]
fn symlinks_are_ignored_and_a_linked_configured_folder_is_refused() {
    use std::os::unix::fs::symlink;
    let outside = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-folders-outside-{}", std::process::id()));
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("evil.kscript"), "export fn f(): int => 1").unwrap();
    let p = Project::new("links", "");
    p.put("main.kscript", ENTRY);
    p.put("commands/real.kscript", "export fn f(): int => 1");
    symlink(
        outside.join("evil.kscript"),
        p.0.join("commands/link.kscript"),
    )
    .unwrap();
    assert_eq!(p.loaded(), ["real.kscript"]);
    // A linked default folder is skipped, never followed.
    fs::remove_dir_all(p.0.join("commands")).unwrap();
    symlink(&outside, p.0.join("commands")).unwrap();
    assert!(p.loaded().is_empty());
    // A configured one must be a plain directory.
    let q = Project::new("linked", r#","paths":{"commands":"linked"}"#);
    q.put("main.kscript", ENTRY);
    symlink(&outside, q.0.join("linked")).unwrap();
    assert_eq!(q.code(), "KS_FOLDER");
    fs::remove_dir_all(outside).unwrap();
}

#[test]
fn the_app_section_of_a_c_sharp_manifest_is_renamed() {
    let p = Project::new("manifest", r#","app":{"main":"main.kscript"}"#);
    p.put("main.kscript", ENTRY);
    assert_eq!(p.code(), "KS_RENAMED");
}

#[test]
fn a_listed_file_and_a_folder_file_are_both_kept() {
    let p = Project::new("collide", "");
    p.put(
        "main.kscript",
        &format!("{ENTRY}bootstrap {{\n    commands(\"cli/z.kscript\")\n}}\n"),
    );
    p.put("cli/z.kscript", "export fn z(): int => 1");
    p.put("commands/a.kscript", "export fn a(): int => 1");
    let mut loaded = p.loaded();
    loaded.sort();
    assert_eq!(loaded, ["a.kscript", "z.kscript"]);
}

/// The names of the libraries put the shared folder first and last.
#[test]
fn libraries_that_share_a_folder_load_it_once() {
    let p = Project::new("shared", "");
    let mut dependencies = vec![];
    let mut main = String::new();
    for (name, folder) in [("a", "steps"), ("b", "jobs"), ("c", "steps")] {
        p.put(
            &format!("libs/{name}/kscript.json"),
            &format!(
                r#"{{"schemaVersion":1,"name":"acme/{name}","kind":"library","version":"1.0.0","exports":{{".":"index.kscript"}},"folders":["{folder}"],"dependencies":{{}},"capabilities":[]}}"#
            ),
        );
        p.put(
            &format!("libs/{name}/index.kscript"),
            "export fn f(): int => 1",
        );
        dependencies.push(format!(r#""acme/{name}":{{"path":"libs/{name}"}}"#));
        main.push_str(&format!("import \"acme/{name}\" as {name}\n"));
    }
    p.put(
        "kscript.json",
        &format!(
            r#"{{"schemaVersion":1,"dependencies":{{{}}}}}"#,
            dependencies.join(",")
        ),
    );
    p.put("main.kscript", &main);
    p.put("steps/one.kscript", "export fn f(): int => 1");
    p.put("jobs/two.kscript", "export fn f(): int => 1");
    assert_eq!(p.loaded(), ["two.kscript", "one.kscript"]);
}

#[test]
fn a_library_cannot_claim_a_reserved_folder_name() {
    for name in ["routes", "policies", "bootstrap", "tests", "src"] {
        let p = Project::new("reserved", "");
        p.put("main.kscript", ENTRY);
        p.put(
            "libs/cmds/kscript.json",
            &format!(
                r#"{{"schemaVersion":1,"name":"acme/cmds","kind":"library","version":"1.0.0","exports":{{".":"src/index.kscript"}},"folders":["{name}"],"dependencies":{{}},"capabilities":[]}}"#
            ),
        );
        assert_eq!(p.code(), "KS_MANIFEST", "{name}");
    }
}
