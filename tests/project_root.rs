//! A program belongs to the nearest folder that holds a kscript.json, so a
//! test in `tests/` and a script in `scripts/` import the project's files.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

fn library(name: &str, dependencies: Value) -> String {
    json!({"schemaVersion":1,"name":name,"kind":"library","version":"1.0.0",
        "exports":{".":"src/index.kscript"},"dependencies":dependencies})
    .to_string()
}

fn application(dependencies: Value) -> String {
    json!({"schemaVersion":1,"dependencies":dependencies}).to_string()
}

impl Project {
    fn empty() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-root-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    /// A project with a library, a module and a program in a folder.
    fn new() -> Self {
        let p = Self::empty();
        p.write(
            "kscript.json",
            &application(json!({"acme/math":{"path":"libs/math"}})),
        );
        p.write("libs/math/kscript.json", &library("acme/math", json!({})));
        p.write(
            "libs/math/src/index.kscript",
            "export fn double(n: int): int => n * 2\n",
        );
        p.write(
            "lib/text.kscript",
            "import \"acme/math\" as math\nexport fn four(): int => math.double(2)\n",
        );
        p.write("main.kscript", "echo 'main'\n");
        p
    }

    fn write(&self, file: &str, source: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    /// Runs a command in a folder of the project.
    fn at(&self, folder: &str, args: &[&str]) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(self.0.join(folder))
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"))
    }

    fn code(&self, args: &[&str]) -> Value {
        self.at(".", args)["diagnostics"][0]["code"].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

const SCRIPT: &str = "import \"../lib/text.kscript\" as text\nimport \"acme/math\" as math\necho text.four() + math.double(1)\n";

#[test]
fn a_script_in_a_folder_imports_the_projects_files_and_libraries() {
    let p = Project::new();
    p.write("scripts/seed.kscript", SCRIPT);
    // From the project, from its own folder and by a path from elsewhere.
    for (folder, file) in [
        (".", "scripts/seed.kscript"),
        ("scripts", "seed.kscript"),
        ("scripts", "./seed.kscript"),
        ("lib", "../scripts/seed.kscript"),
    ] {
        for command in ["check", "run"] {
            let data = p.at(folder, &[command, file]);
            assert_eq!(data["diagnostics"], Value::Null, "{folder} {file} {data}");
        }
        let ran = p.at(folder, &["run", file]);
        assert_eq!(ran["result"]["output"], "6", "{ran}");
    }
    // Several folders down is no different.
    p.write(
        "scripts/data/2026/seed.kscript",
        &SCRIPT.replace("../lib", "../../../lib"),
    );
    let deep = p.at(".", &["run", "scripts/data/2026/seed.kscript"]);
    assert_eq!(deep["result"]["output"], "6", "{deep}");
}

#[cfg(windows)]
#[test]
fn a_script_is_found_by_a_path_with_backslashes() {
    let p = Project::new();
    p.write("scripts/seed.kscript", SCRIPT);
    for file in [
        "scripts\\seed.kscript".to_owned(),
        p.0.join("scripts\\seed.kscript").display().to_string(),
    ] {
        let ran = p.at(".", &["run", &file]);
        assert_eq!(ran["result"]["output"], "6", "{ran}");
    }
}

#[cfg(feature = "testing")]
#[test]
fn a_test_in_a_folder_imports_the_projects_files_and_libraries() {
    let p = Project::new();
    p.write(
        "tests/text.test.kscript",
        "import \"../lib/text.kscript\" as text\nimport \"acme/math\" as math\nfn testFour() { assert(text.four() == math.double(2)) }\n",
    );
    for (folder, args) in [
        (".", &["test"][..]),
        (".", &["test", "tests"]),
        ("tests", &["test"]),
        ("tests", &["test", "text.test.kscript"]),
    ] {
        let data = p.at(folder, args);
        assert_eq!(data["result"]["passed"], 1, "{folder} {data}");
        assert_eq!(data["result"]["failed"], 0, "{folder} {data}");
    }
}

#[cfg(feature = "testing")]
#[test]
fn an_example_in_a_folder_imports_the_projects_libraries() {
    let p = Project::new();
    p.write(
        "lib/sum.kscript",
        "@example {\n    import \"acme/math\" as math\n    import \"./text.kscript\" as text\n    assert(sum.one() * 4 == math.double(2))\n    assert(text.four() == 4)\n}\nexport fn one(): int => 1\n",
    );
    let data = p.at(".", &["test"]);
    assert_eq!(data["result"]["passed"], 1, "{data}");
}

#[test]
fn a_program_does_not_import_past_its_project() {
    let p = Project::empty();
    p.write("shared.kscript", "export fn one(): int => 1\n");
    p.write("app/kscript.json", &application(json!({})));
    p.write("app/lib/a.kscript", "export fn two(): int => 2\n");
    for (spec, code) in [
        ("../../shared.kscript", "KS_IMPORT_PATH"),
        ("../../../shared.kscript", "KS_IMPORT_PATH"),
        ("../../app/lib/a.kscript", "KS_IMPORT_PATH"),
        ("../lib/../lib/a.kscript", "KS_IMPORT_PATH"),
    ] {
        let source = format!("echo 1\nimport \"{spec}\" as x\n");
        p.write("app/scripts/a.kscript", &source);
        let data = p.at(".", &["check", "app/scripts/a.kscript"]);
        let found = &data["diagnostics"][0];
        assert_eq!(found["code"], code, "{spec} {data}");
        // The place is the import, in the file that holds it.
        assert_eq!(found["span"]["line"], 2, "{data}");
        assert!(found["file"].as_str().unwrap().ends_with("a.kscript"));
    }
}

#[test]
fn a_relative_import_does_not_enter_a_library_or_another_project() {
    let p = Project::new();
    p.write("site/kscript.json", &application(json!({})));
    p.write("site/page.kscript", "export fn one(): int => 1\n");
    for spec in ["../libs/math/src/index.kscript", "../site/page.kscript"] {
        p.write(
            "scripts/a.kscript",
            &format!("import \"{spec}\" as x\necho 1\n"),
        );
        assert_eq!(p.code(&["check", "scripts/a.kscript"]), "KS_IMPORT_PATH");
    }
}

#[test]
fn a_nested_project_takes_nothing_from_the_one_above() {
    let p = Project::new();
    p.write("site/kscript.json", &application(json!({})));
    for (spec, code) in [
        ("acme/math", "KS_IMPORT"),
        ("../lib/text.kscript", "KS_IMPORT_PATH"),
        ("../../lib/text.kscript", "KS_IMPORT_PATH"),
    ] {
        p.write(
            "site/pages/a.kscript",
            &format!("import \"{spec}\" as x\necho 1\n"),
        );
        assert_eq!(p.code(&["check", "site/pages/a.kscript"]), code, "{spec}");
    }
}

#[test]
fn a_file_without_a_project_keeps_its_own_folder() {
    let p = Project::empty();
    p.write("lib/a.kscript", "export fn one(): int => 1\n");
    p.write("app/b.kscript", "export fn two(): int => 2\n");
    p.write(
        "app/main.kscript",
        "import \"./b.kscript\" as b\necho b.two()\n",
    );
    assert_eq!(
        p.at(".", &["run", "app/main.kscript"])["result"]["output"],
        "2"
    );
    p.write(
        "app/main.kscript",
        "import \"../lib/a.kscript\" as a\necho 1\n",
    );
    assert_eq!(p.code(&["check", "app/main.kscript"]), "KS_IMPORT_PATH");
}

#[test]
fn the_search_for_a_project_goes_up_eight_folders() {
    let p = Project::empty();
    p.write(
        "kscript.json",
        &application(json!({"acme/math":{"path":"math"}})),
    );
    p.write("math/kscript.json", &library("acme/math", json!({})));
    p.write("math/src/index.kscript", "export fn one(): int => 1\n");
    let source = "import \"acme/math\" as math\necho math.one()\n";
    p.write("1/2/3/4/5/6/7/8/a.kscript", source);
    p.write("1/2/3/4/5/6/7/8/9/a.kscript", source);
    let near = p.at(".", &["check", "1/2/3/4/5/6/7/8/a.kscript"]);
    assert_eq!(near["diagnostics"], Value::Null, "{near}");
    assert_eq!(
        p.code(&["check", "1/2/3/4/5/6/7/8/9/a.kscript"]),
        "KS_IMPORT"
    );
}

#[test]
fn a_project_above_with_a_broken_manifest_is_reported_there() {
    let p = Project::empty();
    p.write("kscript.json", "{\"schemaVersion\":1,\"oops\":1}");
    p.write("scripts/a.kscript", "echo 1\n");
    let data = p.at(".", &["check", "scripts/a.kscript"]);
    let found = &data["diagnostics"][0];
    assert_eq!(found["code"], "KS_MANIFEST", "{data}");
    assert!(found["file"].as_str().unwrap().ends_with("kscript.json"));
}

#[cfg(unix)]
#[test]
fn links_do_not_widen_a_project() {
    use std::os::unix::fs::symlink;
    let p = Project::new();
    p.write("scripts/seed.kscript", SCRIPT);
    p.write("outside/a.kscript", "export fn one(): int => 1\n");
    p.write("outside/b.kscript", "import \"../lib/text.kscript\" as t\n");
    // A folder reached by a link is where the link goes.
    let q = Project::empty();
    symlink(p.0.join("scripts"), q.0.join("linked")).unwrap();
    let data = q.at(".", &["run", "linked/seed.kscript"]);
    assert_eq!(data["result"]["output"], "6", "{data}");
    // An import never follows one.
    symlink(p.0.join("outside"), p.0.join("scripts/more")).unwrap();
    p.write(
        "scripts/a.kscript",
        "import \"./more/a.kscript\" as x\necho 1\n",
    );
    assert_eq!(p.code(&["check", "scripts/a.kscript"]), "KS_IMPORT_PATH");
    // Nor is a linked manifest a project's.
    let r = Project::empty();
    symlink(p.0.join("kscript.json"), r.0.join("kscript.json")).unwrap();
    r.write("scripts/a.kscript", "echo 1\n");
    assert_eq!(r.code(&["check", "scripts/a.kscript"]), "KS_IMPORT_PATH");
}

/// A project that uses a library which has a test of its own.
#[cfg(feature = "testing")]
fn library_with_a_test(test: &str) -> Project {
    let p = Project::empty();
    p.write(
        "kscript.json",
        &application(json!({
            "acme/base":{"path":"libs/base"},
            "acme/math":{"path":"libs/math"},
            "acme/other":{"path":"libs/other"}
        })),
    );
    p.write(
        "libs/math/kscript.json",
        &library("acme/math", json!({"acme/base":{"shared":true}})),
    );
    p.write(
        "libs/math/src/index.kscript",
        "import \"acme/base\" as base\nexport fn two(): int => base.one() + 1\n",
    );
    for name in ["base", "other"] {
        p.write(
            &format!("libs/{name}/kscript.json"),
            &library(&format!("acme/{name}"), json!({})),
        );
        p.write(
            &format!("libs/{name}/src/index.kscript"),
            "export fn one(): int => 1\n",
        );
    }
    p.write("app.kscript", "export fn one(): int => 1\n");
    p.write("libs/math/tests/sum.test.kscript", test);
    p
}

#[cfg(feature = "testing")]
#[test]
fn a_librarys_test_imports_its_files_and_what_it_declares() {
    let p = library_with_a_test(
        "import \"../src/index.kscript\" as math\nimport \"acme/base\" as base\nfn testTwo() { assert(math.two() == base.one() + 1) }\n",
    );
    for (folder, args) in [
        (".", &["test", "libs/math"][..]),
        ("libs/math", &["test"]),
        ("libs/math/tests", &["test", "sum.test.kscript"]),
    ] {
        let data = p.at(folder, args);
        assert_eq!(data["result"]["passed"], 1, "{folder} {data}");
        assert_eq!(data["result"]["failed"], 0, "{folder} {data}");
    }
    // The project's own run leaves its libraries' tests to them.
    p.write("a.test.kscript", "fn testOne() { assert(1 == 1) }\n");
    let own = p.at(".", &["test"]);
    assert_eq!(own["result"]["passed"], 1, "{own}");
}

#[cfg(feature = "testing")]
#[test]
fn a_librarys_test_sees_nothing_else_of_the_project() {
    for (spec, code) in [
        ("../../../app.kscript", "KS_IMPORT_PATH"),
        ("../../other/src/index.kscript", "KS_IMPORT_PATH"),
        ("acme/other", "KS_IMPORT"),
    ] {
        let p = library_with_a_test(&format!(
            "import \"{spec}\" as x\nfn testOne() {{ assert(x.one() == 1) }}\n"
        ));
        let data = p.at(".", &["test", "libs/math"]);
        let found = &data["result"]["cases"][0]["diagnostic"];
        assert_eq!(found["code"], code, "{spec} {data}");
        assert_eq!(found["span"]["line"], 1, "{data}");
    }
}

#[cfg(feature = "testing")]
#[test]
fn a_library_on_its_own_tests_its_own_files() {
    let p = Project::empty();
    p.write("kscript.json", &library("acme/math", json!({})));
    p.write("src/index.kscript", "export fn two(): int => 2\n");
    p.write(
        "tests/sum.test.kscript",
        "import \"../src/index.kscript\" as math\nfn testTwo() { assert(math.two() == 2) }\n",
    );
    let data = p.at(".", &["test"]);
    assert_eq!(data["result"]["passed"], 1, "{data}");
}

#[cfg(feature = "testing")]
#[test]
fn a_nested_project_found_by_discovery_runs_in_its_own_root() {
    let p = Project::new();
    p.write(
        "site/kscript.json",
        &application(json!({"acme/math":{"path":"math"}})),
    );
    p.write("site/math/kscript.json", &library("acme/math", json!({})));
    p.write(
        "site/math/src/index.kscript",
        "export fn double(n: int): int => n * 3\n",
    );
    p.write(
        "site/tests/a.test.kscript",
        "import \"acme/math\" as math\nfn testOwn() { assert(math.double(1) == 3) }\n",
    );
    let data = p.at(".", &["test"]);
    assert_eq!(data["result"]["passed"], 1, "{data}");
    assert_eq!(data["result"]["failed"], 0, "{data}");
}
