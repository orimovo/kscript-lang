//! A library's `@example` resolves imports as the library's own source does:
//! the package, what it declares and what those declare, from the nearest
//! enclosing project. Nothing else in that project is visible.
#![cfg(feature = "testing")]
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

fn library(name: &str, dependencies: &str) -> String {
    format!(
        r#"{{"schemaVersion":1,"name":"{name}","kind":"library","version":"0.1.0","exports":{{".":"src/index.kscript"}},"dependencies":{{{dependencies}}},"capabilities":[]}}"#
    )
}

impl Project {
    fn new(project: &str, packages: &[(&str, String, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-env-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("kscript.json"), project).unwrap();
        for (dir, manifest, source) in packages {
            fs::create_dir_all(root.join(dir).join("src")).unwrap();
            fs::write(root.join(dir).join("kscript.json"), manifest).unwrap();
            fs::write(root.join(dir).join("src/index.kscript"), source).unwrap();
        }
        Self(root)
    }

    fn examples(&self, dir: &str) -> Value {
        self.run(&self.0.join(dir).join("src/index.kscript"))
    }

    fn run(&self, file: &Path) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .arg("test")
            .arg(file)
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const ENVIRONMENT: &str = r#"{"schemaVersion":1,"dependencies":{
    "acme/base":{"path":"base"},
    "acme/lib":{"path":"lib"},
    "acme/other":{"path":"other"}}}"#;

const BASE: &str = "export fn one(): int => 1\n";
const OTHER: &str = "export fn three(): int => 3\n";

fn lib(examples: &str) -> String {
    format!("import \"acme/base\" as base\n{examples}\nexport fn two(): int => base.one() + 1\n")
}

fn project(examples: &str) -> Project {
    Project::new(
        ENVIRONMENT,
        &[
            ("base", library("acme/base", ""), BASE),
            (
                "lib",
                library("acme/lib", r#""acme/base":{"shared":true}"#),
                &lib(examples),
            ),
            ("other", library("acme/other", ""), OTHER),
        ],
    )
}

fn failure(out: &Value) -> &str {
    out["result"]["cases"][0]["diagnostic"]["code"]
        .as_str()
        .unwrap_or("")
}

#[test]
fn an_example_runs_against_its_own_package_and_the_dependencies_its_source_imports() {
    let out = project("@example {\n    assert(lib.two() == 2)\n}").examples("lib");
    assert_eq!(out["result"]["passed"], 1, "{out}");
    assert_eq!(out["result"]["failed"], 0, "{out}");
}

#[test]
fn an_example_can_import_a_declared_dependency_itself() {
    let source =
        "@example {\n    import \"acme/base\" as base\n    assert(base.one() + lib.two() == 3)\n}";
    let out = project(source).examples("lib");
    assert_eq!(out["result"]["passed"], 1, "{out}");
}

#[test]
fn an_example_can_import_its_own_package_by_name() {
    let source = "@example {\n    import \"acme/lib\" as lib\n    assert(lib.two() == 2)\n}";
    let out = project(source).examples("lib");
    assert_eq!(out["result"]["passed"], 1, "{out}");
}

#[test]
fn a_package_the_library_does_not_declare_stays_denied_even_if_the_project_lists_it() {
    let source =
        "@example {\n    import \"acme/other\" as other\n    assert(other.three() == 3)\n}";
    let out = project(source).examples("lib");
    assert_eq!(out["result"]["failed"], 1, "{out}");
    assert_eq!(failure(&out), "KS_IMPORT", "{out}");
}

#[test]
fn a_declared_dependency_the_project_does_not_list_is_denied() {
    let packages = [(
        "lib",
        library("acme/lib", r#""acme/base":{"shared":true}"#),
        lib("@example {\n    assert(lib.two() == 2)\n}"),
    )];
    let project = Project::new(
        r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib"}}}"#,
        &[(packages[0].0, packages[0].1.clone(), &packages[0].2)],
    );
    let out = project.examples("lib");
    assert_eq!(out["result"]["failed"], 1, "{out}");
    assert_eq!(failure(&out), "KS_IMPORT", "{out}");
}

#[test]
fn a_dependency_of_a_dependency_resolves_and_nothing_sideways_does() {
    // lib declares mid and mid declares base, so base is visible. other is
    // listed by the project but declared by neither.
    let env = r#"{"schemaVersion":1,"dependencies":{
        "acme/base":{"path":"base"},"acme/mid":{"path":"mid"},
        "acme/other":{"path":"other"},"acme/lib":{"path":"lib"}}}"#;
    let mid = "import \"acme/base\" as base\nexport fn one(): int => base.one()\n";
    let lib = concat!(
        "@example(\"declared\") {\n    import \"acme/base\" as base\n    assert(base.one() == 1)\n}\n",
        "@example(\"sideways\") {\n    import \"acme/other\" as other\n    assert(other.three() == 3)\n}\n",
        "export fn two(): int => 2\n"
    );
    let project = Project::new(
        env,
        &[
            ("base", library("acme/base", ""), BASE),
            (
                "mid",
                library("acme/mid", r#""acme/base":{"shared":true}"#),
                mid,
            ),
            ("other", library("acme/other", ""), OTHER),
            (
                "lib",
                library("acme/lib", r#""acme/mid":{"shared":true}"#),
                lib,
            ),
        ],
    );
    let out = project.examples("lib");
    assert_eq!(out["result"]["passed"], 1, "{out}");
    assert_eq!(out["result"]["failed"], 1, "{out}");
    let denied = out["result"]["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["passed"] == false)
        .unwrap();
    assert_eq!(denied["name"], "example:two:sideways", "{out}");
    assert_eq!(denied["diagnostic"]["code"], "KS_IMPORT", "{out}");
}

#[test]
fn a_library_outside_any_project_gets_no_dependencies() {
    let dir = std::env::temp_dir().join(format!("ks-env-bare-{}", std::process::id()));
    fs::create_dir_all(dir.join("lib/src")).unwrap();
    fs::write(
        dir.join("lib/kscript.json"),
        library("acme/lib", r#""acme/base":{"shared":true}"#),
    )
    .unwrap();
    fs::write(
        dir.join("lib/src/index.kscript"),
        lib("@example {\n    assert(lib.two() == 2)\n}"),
    )
    .unwrap();
    let out = Project(dir.clone()).examples("lib");
    assert_eq!(out["result"]["failed"], 1, "{out}");
    assert_eq!(failure(&out), "KS_IMPORT", "{out}");
}

#[cfg(unix)]
#[test]
fn examples_in_a_library_never_write_beside_the_source() {
    use std::os::unix::fs::PermissionsExt;
    let project = project("@example {\n    assert(lib.two() == 2)\n}");
    let src = project.0.join("lib/src");
    let before = fs::read_dir(&src).unwrap().count();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o555)).unwrap();
    let out = project.examples("lib");
    fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out["result"]["passed"], 1, "{out}");
    assert_eq!(fs::read_dir(&src).unwrap().count(), before);
}

fn only(out: &Value) -> &Value {
    &out["result"]["cases"][0]["diagnostic"]
}

#[test]
fn a_relative_import_cannot_reach_loose_files_in_the_project() {
    let project = project(
        "@example {\n    import \"../../app/helper.kscript\" as helper\n    assert(helper.five() == 5)\n}",
    );
    fs::create_dir_all(project.0.join("app")).unwrap();
    fs::write(
        project.0.join("app/helper.kscript"),
        "export fn five(): int => 5\n",
    )
    .unwrap();
    let out = project.examples("lib");
    assert_eq!(out["result"]["failed"], 1, "{out}");
    assert!(
        only(&out)["code"]
            .as_str()
            .unwrap()
            .starts_with("KS_IMPORT"),
        "{out}"
    );
}

#[test]
fn a_project_that_lists_a_different_copy_of_the_package_is_not_its_environment() {
    let project = project("@example {\n    assert(lib.two() == 2)\n}");
    fs::create_dir_all(project.0.join("copy/src")).unwrap();
    fs::copy(
        project.0.join("lib/kscript.json"),
        project.0.join("copy/kscript.json"),
    )
    .unwrap();
    fs::copy(
        project.0.join("lib/src/index.kscript"),
        project.0.join("copy/src/index.kscript"),
    )
    .unwrap();
    fs::write(
        project.0.join("kscript.json"),
        r#"{"schemaVersion":1,"dependencies":{"acme/base":{"path":"base"},"acme/lib":{"path":"copy"}}}"#,
    )
    .unwrap();
    let out = project.examples("lib");
    assert_eq!(out["result"]["failed"], 1, "{out}");
    assert_eq!(only(&out)["code"], "KS_IMPORT", "{out}");
}

#[test]
fn a_library_manifest_above_a_package_is_not_a_project() {
    let project = project("@example {\n    assert(lib.two() == 2)\n}");
    fs::write(project.0.join("kscript.json"), library("acme/root", "")).unwrap();
    let out = project.examples("lib");
    assert_eq!(out["result"]["failed"], 1, "{out}");
    assert_eq!(only(&out)["code"], "KS_IMPORT", "{out}");
}

#[test]
fn a_package_declaring_too_many_dependencies_is_refused() {
    let many: Vec<String> = (0..70)
        .map(|n| format!(r#""acme/d{n}":{{"shared":true}}"#))
        .collect();
    let project = Project::new(
        ENVIRONMENT,
        &[
            ("base", library("acme/base", ""), BASE),
            (
                "lib",
                library("acme/lib", &many.join(",")),
                &lib("@example {\n    assert(lib.two() == 2)\n}"),
            ),
        ],
    );
    let out = project.examples("lib");
    assert_eq!(out["result"]["failed"], 1, "{out}");
    assert_eq!(only(&out)["code"], "KS_MODULE_LIMIT", "{out}");
}
