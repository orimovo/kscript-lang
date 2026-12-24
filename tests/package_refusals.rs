//! What the resolver and the library commands refuse when a file is not the
//! one that was reviewed: an edited lock, a folder with two names, a folder
//! outside the project, a changed part of a package and a changed editor tool.
#![cfg(feature = "ide")]
use crate::support;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-refusals-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, file: &str, contents: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }

    fn library(&self, folder: &str, name: &str, extra: Value) {
        let mut manifest = json!({"schemaVersion":1,"name":name,"kind":"library","version":"1.0.0",
            "exports":{".":"src/index.kscript"},"dependencies":{},"capabilities":[]});
        manifest
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.write(&format!("{folder}/kscript.json"), &manifest.to_string());
        self.write(
            &format!("{folder}/src/index.kscript"),
            "export fn one(): int => 1\n",
        );
    }

    /// The result, or the code of the refusal.
    fn run(&self, catalogue: &Path, args: &[&str]) -> Result<Value, String> {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_CATALOG", catalogue)
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("KSCRIPT_CODE", self.0.join("no-editor"))
            .args(args)
            .output()
            .unwrap();
        let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        if output.status.success() {
            return Ok(reply["result"].take());
        }
        let code = reply["diagnostics"][0]["code"].as_str().unwrap();
        Err(code.to_owned())
    }

    fn check(&self) -> Result<Value, String> {
        self.run(Path::new("none"), &["check", "main.kscript"])
    }
}

fn refused(code: &str) -> Result<Value, String> {
    Err(code.to_owned())
}

fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

// The lock repeats what the manifest pins. Another version or digest in it is
// not what anyone reviewed, even while the package folder is unchanged.
#[test]
fn a_library_lock_with_other_pins_than_the_manifest_is_refused() {
    let package = |name: &str| {
        support::Package::new(name, "0.1.0").file("src/index.kscript", "export fn one(): int => 1")
    };
    let catalogue = support::Catalogue::new()
        .add(package("kscript/one"))
        .add(package("kscript/two"))
        .build();
    let project = Project::new("pins");
    for name in ["kscript/one", "kscript/two"] {
        project.run(&catalogue, &["lib", "add", name]).unwrap();
    }
    project.write(
        "main.kscript",
        "import \"kscript/one\" as one\necho one.one()\n",
    );
    let lock = project.read("kscript.libs.lock");
    let reviewed: Value = serde_json::from_str(&lock).unwrap();
    let edited = |change: &dyn Fn(&mut Value)| {
        let mut data = reviewed.clone();
        change(&mut data["packages"]);
        data
    };
    let other = json!(hash("other"));
    for (case, data) in [
        (
            "a digest",
            edited(&|p| p["kscript/one"]["sourceSha256"] = other.clone()),
        ),
        (
            // The program does not even import it.
            "another package",
            edited(&|p| p["kscript/two"]["manifestSha256"] = other.clone()),
        ),
        (
            "a version",
            edited(&|p| p["kscript/one"]["version"] = json!("0.2.0")),
        ),
        (
            "one less",
            edited(&|p| drop(p.as_object_mut().unwrap().remove("kscript/two"))),
        ),
        (
            "one more",
            edited(&|p| p["kscript/three"] = p["kscript/two"].clone()),
        ),
        ("none", edited(&|p| *p = json!({}))),
    ] {
        project.write("kscript.libs.lock", &data.to_string());
        for args in [
            &["check", "main.kscript"][..],
            &["run", "main.kscript"],
            &["lock", "main.kscript"],
            &["lib", "list"],
        ] {
            let result = project.run(&catalogue, args);
            assert_eq!(result, refused("KS_LOCK"), "{case}: {args:?}");
        }
        assert!(!project.0.join("kscript.lock").exists(), "{case}");
    }
    // Only a deliberate `lib get` writes it again.
    project.run(&catalogue, &["lib", "get"]).unwrap();
    assert_eq!(project.read("kscript.libs.lock"), lock);
    let output = project.run(&catalogue, &["run", "main.kscript"]);
    assert_eq!(output.unwrap()["output"], "1");
}

// A project without pinned packages has no list of them.
#[test]
fn a_library_lock_cannot_name_packages_that_nothing_pins() {
    let project = Project::new("unpinned");
    project.library("lib", "acme/one", json!({}));
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/one":{"path":"lib"}}}"#,
    );
    project.write(
        "main.kscript",
        "import \"acme/one\" as one\necho one.one()\n",
    );
    project
        .run(Path::new("none"), &["lib", "get", "--omit=dev"])
        .unwrap();
    let mut lock: Value = serde_json::from_str(&project.read("kscript.libs.lock")).unwrap();
    project.check().unwrap();
    let pin = json!({"version":"1.0.0","sourceSha256":hash("a"),"manifestSha256":hash("b")});
    lock["packages"] = json!({"acme/one":pin});
    project.write("kscript.libs.lock", &lock.to_string());
    assert_eq!(project.check(), refused("KS_LOCK"));
}

// One folder under two names would be reviewed, granted and omitted twice.
#[test]
fn two_dependencies_cannot_share_a_folder() {
    let project = Project::new("shared");
    project.library("lib", "acme/one", json!({}));
    project.library("other", "acme/two", json!({}));
    project.write(
        "main.kscript",
        "import \"acme/one\" as one\necho one.one()\n",
    );
    let folder = |path: &str| json!({"path":path});
    for (dependencies, dev, expected) in [
        (json!({"acme/two":folder("lib")}), json!({}), false),
        (json!({}), json!({"acme/two":folder("lib")}), false),
        // Under a name that was already declared, the folder is not the point.
        (json!({}), json!({"acme/one":folder("other")}), false),
        (json!({"acme/two":folder("other")}), json!({}), true),
        (json!({}), json!({"acme/two":folder("other")}), true),
    ] {
        let mut manifest =
            json!({"schemaVersion":1,"dependencies":dependencies,"devDependencies":dev});
        manifest["dependencies"]["acme/one"] = folder("lib");
        project.write("kscript.json", &manifest.to_string());
        let result = project.check();
        if expected {
            result.unwrap();
        } else {
            let code = if manifest["devDependencies"]["acme/one"].is_null() {
                "KS_IMPORT_PATH"
            } else {
                "KS_MANIFEST"
            };
            assert_eq!(result, refused(code), "{manifest}");
        }
    }
}

/// A second way into a folder. On Windows a junction, which anyone can make.
fn link(link: &Path, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        // `cmd` cannot take the `\\?\` form.
        let plain = |path: &Path| path.to_str().unwrap().replace(r"\\?\", "");
        let made = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J", &plain(link), &plain(target)])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

// The folder itself is no link, but one above it is.
#[test]
fn a_library_folder_cannot_be_reached_through_a_linked_parent() {
    let project = Project::new("folder");
    let outside = Project::new("folder-outside");
    project.library("lib", "acme/jobs", json!({"folders":["jobs"]}));
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"paths":{"jobs":"work/jobs"},"dependencies":{"acme/jobs":{"path":"lib"}}}"#,
    );
    project.write(
        "main.kscript",
        "import \"acme/jobs\" as jobs\nfn main(): int => jobs.one()\n",
    );
    let job = "export fn job(): string => \"outside\"\n";
    outside.write("jobs/send.kscript", job);
    link(&project.0.join("work"), &outside.0);
    assert!(project.0.join("work/jobs/send.kscript").exists());
    assert_eq!(project.check(), refused("KS_FOLDER"));

    // The same files in a folder of its own are fine.
    #[cfg(unix)]
    fs::remove_file(project.0.join("work")).unwrap();
    #[cfg(windows)]
    fs::remove_dir(project.0.join("work")).unwrap();
    project.write("work/jobs/send.kscript", job);
    let loaded = project.check().unwrap()["loaded"].take();
    assert_eq!(loaded.as_array().unwrap().len(), 1, "{loaded}");
}

// `lib add` for a package that is there already compares every file of it.
#[test]
fn adding_a_library_again_refuses_a_changed_part() {
    let manifest = json!({"schemaVersion":1,"name":"kscript/parts","kind":"library",
        "version":"0.1.0","exports":{".":"src/index.kscript"},
        "parts":["src/first.kscript","src/second.kscript"],"dependencies":{},"capabilities":[]});
    let files = json!({
        "kscript-parts/kscript.json": manifest.to_string(),
        "kscript-parts/src/index.kscript": "export fn total(): int => 1\n",
        "kscript-parts/src/first.kscript": "export enum First { ready }\n",
        "kscript-parts/src/second.kscript": "export enum Second { ready }\n",
    });
    let project = Project::new("part");
    let catalogue = project.0.join("libraries-v1.json");
    let data = json!({"schemaVersion":1,"fixture":true,"files":files});
    fs::write(&catalogue, data.to_string()).unwrap();
    let add = || project.run(&catalogue, &["lib", "add", "kscript/parts"]);
    // The second time it is there already, with the same pins.
    let (first, again) = (add().unwrap(), add().unwrap());
    for key in ["package", "version", "sourceSha256", "manifestSha256"] {
        assert!(first[key].is_string() && again[key] == first[key], "{key}");
    }
    let manifest = project.read("kscript.json");
    for part in ["first", "second"] {
        let file = format!("libraries/kscript-parts/src/{part}.kscript");
        let reviewed = project.read(&file);
        let edited = reviewed.replace("ready", "ready, other");
        project.write(&file, &edited);
        assert_eq!(add(), refused("KS_PACKAGE_CONFLICT"), "{part}");
        // It neither accepts the edit nor writes over it.
        assert_eq!(project.read(&file), edited);
        assert_eq!(project.read("kscript.json"), manifest);
        project.write(&file, &reviewed);
        add().unwrap();
    }
}

// The editor command runs code that was copied when it was added. Only the
// copy that this catalogue holds may run.
#[test]
fn the_editor_command_runs_only_the_code_of_its_catalogue() {
    let ide = support::stand_in::ide();
    let catalogue = support::Catalogue::new().add(ide.clone()).build();
    let project = Project::new("editor");
    let install = |catalogue: &Path| project.run(catalogue, &["ide", "install"]);
    project
        .run(&catalogue, &["lib", "add", "kscript/ide"])
        .unwrap();
    // Past every check, there is only no editor on this machine.
    let accepted = refused("KS_EDITOR_MISSING");
    assert_eq!(install(&catalogue), accepted);
    let file = "home/tools/ide.json";
    let text = project.read(file);
    let stored: Value = serde_json::from_str(&text).unwrap();
    let source = stored["source"].as_str().unwrap();
    let changed = format!("{source}\nexport fn other(args: list): map => command(args)\n");
    for (case, edits) in [
        (
            "code",
            json!({"source":changed,"sourceSha256":hash(&changed)}),
        ),
        ("manifest", json!({"manifestSha256":hash("other")})),
        ("export", json!({"export":"other"})),
    ] {
        let mut edited = stored.clone();
        edited
            .as_object_mut()
            .unwrap()
            .extend(edits.as_object().unwrap().clone());
        project.write(file, &edited.to_string());
        assert_eq!(install(&catalogue), refused("KS_LOCK_DRIFT"), "{case}");
    }
    project.write(file, &text);
    assert_eq!(install(&catalogue), accepted);
    // A newer catalogue needs the package to be added again.
    let newer = support::Package::new("kscript/ide", "0.5.3")
        .file("src/index.kscript", &changed)
        .command("ide", "command");
    let newer = support::Catalogue::new().add(newer).build();
    assert_eq!(install(&newer), refused("KS_LOCK_DRIFT"));
    project.run(&newer, &["lib", "add", "kscript/ide"]).unwrap();
    assert_eq!(install(&newer), accepted);
}
