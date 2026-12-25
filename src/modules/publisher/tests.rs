use super::super::*;

const ID: &str = "acme/slugs";
const FOLDER: &str = "libraries/acme.slugs";
const COMMIT: &str = "7d24e702aa11bb22cc33dd44ee55ff6677889900";
const ENTRY: &str = "export fn make(): string => 'a-b'";
const USES: &str = "import \"acme/slugs\" as slugs\necho slugs.make()";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest_of(id: &str) -> Value {
    json!({"schemaVersion":1,"name":id,"kind":"library","version":"1.2.0",
        "exports":{".":"src/index.kscript"}})
}

/// The `sha256` of a line, worked out apart from the code under test.
fn locked(manifest: &str, entry: &str, parts: &[&str]) -> String {
    let mut code = digest(entry);
    if !parts.is_empty() {
        for part in parts {
            code.push_str(&digest(part));
        }
        code = digest(&code);
    }
    digest(&format!("{}{code}", digest(manifest)))
}

fn line(manifest: &str, entry: &str, parts: &[&str]) -> Value {
    json!({"version":"1.2.0","commit":COMMIT,"sha256":locked(manifest, entry, parts)})
}

impl Project {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "kscript-publisher-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// A project that has one package of another publisher.
    fn installed() -> Self {
        let project = Self::new();
        project.package(FOLDER, &manifest_of(ID), ENTRY);
        let line = line(&manifest_of(ID).to_string(), ENTRY, &[]);
        project.dependencies(json!({ID: line}));
        project
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn package(&self, folder: &str, manifest: &Value, entry: &str) {
        self.write(&format!("{folder}/kscript.json"), &manifest.to_string());
        self.write(&format!("{folder}/src/index.kscript"), entry);
    }

    fn dependencies(&self, dependencies: Value) {
        let manifest = json!({"schemaVersion":1,"dependencies":dependencies});
        self.write(MANIFEST, &manifest.to_string());
    }

    /// Installs `manifest` and `entry` as the package, with a line that
    /// matches them, and the rights the application writes beside it.
    fn holds(&self, manifest: &Value, entry: &str, rights: Value) {
        self.package(FOLDER, manifest, entry);
        let mut line = line(&manifest.to_string(), entry, &[]);
        for (right, value) in rights.as_object().into_iter().flatten() {
            line[right] = value.clone();
        }
        self.dependencies(json!({ID: line}));
    }

    fn load(&self, main: &str) -> Result<Vec<Module>> {
        self.write("main.kscript", main);
        load(&self.0.join("main.kscript"), false)
    }

    fn compile(&self, main: &str) -> Result<()> {
        crate::compiler::compile(&self.load(main)?).map(|_| ())
    }

    fn refused(&self, main: &str, code: &str) {
        let diagnostic = self.compile(main).expect_err(code);
        assert_eq!(diagnostic["code"], code, "{diagnostic}");
    }
}

#[test]
fn a_package_that_matches_its_line_loads() {
    let project = Project::installed();
    project.compile(USES).unwrap();
}

#[test]
fn a_changed_byte_of_any_code_file_is_refused() {
    let project = Project::installed();
    project.write(
        &format!("{FOLDER}/src/index.kscript"),
        "export fn make(): string => 'x'",
    );
    project.refused(USES, "KS_LOCK_DRIFT");

    let project = Project::installed();
    let spaced = format!("{} ", manifest_of(ID));
    project.write(&format!("{FOLDER}/kscript.json"), &spaced);
    project.refused(USES, "KS_LOCK_DRIFT");

    let project = Project::new();
    let mut manifest = manifest_of(ID);
    manifest["parts"] = json!(["src/types.kscript"]);
    let part = "export const size = 1";
    project.package(FOLDER, &manifest, ENTRY);
    project.write(&format!("{FOLDER}/src/types.kscript"), part);
    let line = line(&manifest.to_string(), ENTRY, &[part]);
    project.dependencies(json!({ID: line}));
    project.compile(USES).unwrap();
    project.write(
        &format!("{FOLDER}/src/types.kscript"),
        "export const size = 2",
    );
    project.refused(USES, "KS_LOCK_DRIFT");
}

#[test]
fn a_digest_or_version_that_is_not_the_folders_is_refused() {
    let project = Project::installed();
    let manifest = manifest_of(ID).to_string();
    let good = line(&manifest, ENTRY, &[]);
    for (key, value) in [("sha256", "0".repeat(64)), ("version", "1.2.1".into())] {
        let mut wrong = good.clone();
        wrong[key] = json!(value);
        project.dependencies(json!({ID: wrong}));
        project.refused(USES, "KS_LOCK_DRIFT");
    }
}

#[test]
fn a_line_must_be_whole_and_exact() {
    let project = Project::installed();
    let good = line(&manifest_of(ID).to_string(), ENTRY, &[]);
    let sha = good["sha256"].as_str().unwrap().to_owned();
    let mut wrong = vec![
        json!({}),
        json!({"version":"1.2.0"}),
        json!({"version":"1.2.0","sha256":sha}),
        json!({"version":"1.2.0","commit":COMMIT}),
        json!({"commit":COMMIT,"sha256":sha}),
    ];
    let mut changed = |key: &str, value: Value| {
        let mut line = good.clone();
        line[key] = value;
        wrong.push(line);
    };
    for bad in [
        json!(""),
        json!(sha.to_uppercase()),
        json!(&sha[..63]),
        json!(format!("{sha}0")),
        json!("g".repeat(64)),
        json!(format!("{} ", &sha[..63])),
        json!(1),
        Value::Null,
        json!("0".repeat(10_000)),
    ] {
        changed("sha256", bad);
    }
    for bad in [
        json!(""),
        json!("7d24e70"),
        json!(COMMIT.to_uppercase()),
        json!("main"),
        json!("v1.2.0"),
        json!("g".repeat(40)),
        json!(true),
    ] {
        changed("commit", bad);
    }
    for bad in ["", "v1.2.0", "1.2", "^1.2.0", "latest"] {
        changed("version", json!(bad));
    }
    for (key, value) in [
        ("path", json!(FOLDER)),
        ("shared", json!(true)),
        (
            "pin",
            json!({"version":"1.2.0","manifestSha256":sha,"sourceSha256":sha}),
        ),
        ("publisher", json!("acme")),
        ("listen", json!(false)),
    ] {
        changed(key, value);
    }
    for line in wrong {
        project.dependencies(json!({ID: line}));
        project.refused(USES, "KS_MANIFEST");
    }
    // A manifest of more than 64 KiB is not read at all.
    let mut endless = good.clone();
    endless["sha256"] = json!("0".repeat(100_000));
    project.dependencies(json!({ID: endless}));
    project.refused(USES, "KS_MODULE_LIMIT");
}

#[test]
fn a_name_that_is_no_account_and_repository_is_refused() {
    let project = Project::new();
    let good = line(&manifest_of(ID).to_string(), ENTRY, &[]);
    let long = format!("{}/x", "a".repeat(40));
    let wide = format!("x/{}", "a".repeat(101));
    for name in [
        "",
        "/",
        "acme",
        "acme/",
        "/slugs",
        "../slugs",
        "acme/..",
        "acme/.",
        "../../etc",
        "acme/slugs/more",
        "acme\\slugs",
        "acme/sl\\ugs",
        "acme/slugs ",
        " acme/slugs",
        "acme/sl\u{0}ugs",
        "Acme/slugs",
        "acme/Slugs",
        "\u{430}cme/slugs",
        "acme.io/slugs",
        "acme/slugs.git",
        "-acme/slugs",
        "acme-/slugs",
        "std/slugs",
        "con/slugs",
        "nul/slugs",
        "com1/slugs",
        "lpt9/slugs",
        long.as_str(),
        wide.as_str(),
    ] {
        project.dependencies(json!({name: good}));
        project.refused("echo 1", "KS_MANIFEST");
    }
}

#[test]
fn kscript_names_and_look_alikes_are_ours() {
    let project = Project::new();
    let good = line(&manifest_of(ID).to_string(), ENTRY, &[]);
    for owner in [
        "kscript",
        "kscripts",
        "kscript-lang",
        "k-script",
        "kscrpt",
        "kcsript",
        "kscr1pt",
        "kscrlpt",
        "k5cript",
        "script",
        "jscript",
    ] {
        project.dependencies(json!({(format!("{owner}/html")): good}));
        project.refused("echo 1", "KS_MANIFEST");
    }
}

#[test]
fn ordinary_names_are_accepted() {
    let project = Project::new();
    let good = line(&manifest_of(ID).to_string(), ENTRY, &[]);
    let longest = format!("{}/{}", "a".repeat(39), "b".repeat(100));
    for name in [
        "a/b",
        "acme/kscript",
        "console/x",
        "com10/x",
        "scripting/x",
        "acme/con",
        longest.as_str(),
    ] {
        // The folder is not there, and nothing imports it.
        project.dependencies(json!({name: good}));
        project.compile("echo 1").expect(name);
    }
}

#[test]
fn only_an_application_writes_such_a_line() {
    let project = Project::new();
    let good = line(&manifest_of(ID).to_string(), ENTRY, &[]);
    let mut library = manifest_of("me/lib");
    library["dependencies"] = json!({ID: good});
    project.package("mine", &library, ENTRY);
    project.dependencies(json!({"me/lib":{"path":"mine"}}));
    project.refused("import \"me/lib\" as lib", "KS_MANIFEST");
}

#[test]
fn a_dash_in_an_owner_or_a_name_gives_another_folder() {
    let project = Project::new();
    let mut dependencies = json!({});
    for (id, folder) in [("a-b/c", "libraries/a-b.c"), ("a/b-c", "libraries/a.b-c")] {
        project.package(folder, &manifest_of(id), ENTRY);
        dependencies[id] = line(&manifest_of(id).to_string(), ENTRY, &[]);
    }
    project.dependencies(dependencies);
    project
        .compile("import \"a-b/c\" as one\nimport \"a/b-c\" as two\necho one.make() + two.make()")
        .unwrap();
}

#[test]
fn a_folder_of_another_repository_is_refused() {
    let project = Project::new();
    let other = manifest_of("bob/slugs");
    project.holds(&other, ENTRY, json!({}));
    project.refused(USES, "KS_PACKAGE_ID");
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_a_folder_or_a_file_is_refused() {
    use std::os::unix::fs::symlink;
    for link in [
        "libraries",
        FOLDER,
        "libraries/acme.slugs/src",
        "libraries/acme.slugs/src/index.kscript",
        "libraries/acme.slugs/kscript.json",
    ] {
        let project = Project::installed();
        let real = project.0.join("real");
        fs::rename(project.0.join(link), &real).unwrap();
        symlink(&real, project.0.join(link)).unwrap();
        let diagnostic = project.compile(USES).expect_err(link);
        assert_eq!(diagnostic["code"], "KS_IMPORT_PATH", "{link} {diagnostic}");
    }
}

#[test]
fn it_reads_no_file_beside_the_locked_ones() {
    let project = Project::new();
    let entry = "import \"./more.kscript\" as more\nexport fn make(): string => more.text()";
    project.holds(&manifest_of(ID), entry, json!({}));
    project.write(
        &format!("{FOLDER}/src/more.kscript"),
        "export fn text(): string => 'x'",
    );
    project.refused(USES, "KS_IMPORT_PATH");
}

#[test]
fn it_adds_no_command_or_folder_and_brings_no_package() {
    let project = Project::new();
    for (key, value) in [
        ("commands", json!({"x":{"program":"make"}})),
        ("commands", json!({"x":"make"})),
        ("folders", json!(["jobs"])),
        ("dependencies", json!({"kscript/html":{"path":"copy"}})),
        ("dependencies", json!({"bob/text":{"path":"copy"}})),
    ] {
        let mut manifest = manifest_of(ID);
        manifest[key] = value;
        project.holds(&manifest, ENTRY, json!({}));
        project.refused(USES, "KS_MANIFEST");
    }
}

#[test]
fn it_shares_kscript_packages_and_publishers_packages_only() {
    let project = Project::new();
    let entry = "import \"me/own\" as own\nexport fn make(): string => own.text()";
    let mut manifest = manifest_of(ID);
    manifest["dependencies"] = json!({"me/own":{"shared":true}});
    project.package(FOLDER, &manifest, entry);
    let text = "export fn text(): string => 'x'";
    let own = manifest_of("me/own");
    project.package("own", &own, text);
    let published = line(&manifest.to_string(), entry, &[]);
    // The project's own library, and the rights it may have, are not for it.
    project.dependencies(json!({ID: published, "me/own":{"path":"own"}}));
    project.refused(USES, "KS_MANIFEST");
    // Chosen as a publisher's package, it is.
    project.package("libraries/me.own", &own, text);
    project.dependencies(json!({ID: published, "me/own": line(&own.to_string(), text, &[])}));
    project.compile(USES).unwrap();
}

#[cfg(feature = "host")]
#[test]
fn it_borrows_no_right_of_another_package() {
    let project = Project::new();
    let entry = "import \"bob/reader\" as reader\nexport fn make(): string => reader.load()";
    let mut manifest = manifest_of(ID);
    manifest["dependencies"] = json!({"bob/reader":{"shared":true}});
    let text = "export fn load(): string => hostRead('sample')";
    let other = manifest_of("bob/reader");
    project.package(FOLDER, &manifest, entry);
    project.package("libraries/bob.reader", &other, text);
    let mut reader = line(&other.to_string(), text, &[]);
    reader["host"] = json!(["read"]);
    project.dependencies(json!({
        ID: line(&manifest.to_string(), entry, &[]),
        "bob/reader": reader,
    }));
    project.refused(USES, "KS_GRANT");
}

#[cfg(feature = "host")]
#[test]
fn it_finds_no_blocks_of_the_project() {
    let project = Project::new();
    let entry = "import \"bob/job\" as job\nfn all(): list<map> => projectBlocks(\"bob/job\")\nexport fn make(): string => 'x'";
    let mut manifest = manifest_of(ID);
    manifest["dependencies"] = json!({"bob/job":{"shared":true}});
    let text = "export fn text(): string => 'x'";
    let other = manifest_of("bob/job");
    project.package(FOLDER, &manifest, entry);
    project.package("libraries/bob.job", &other, text);
    project.dependencies(json!({
        ID: line(&manifest.to_string(), entry, &[]),
        "bob/job": line(&other.to_string(), text, &[]),
    }));
    project.refused(USES, "KS_MANIFEST");
}

#[cfg(feature = "host")]
#[test]
fn it_gets_the_rights_on_its_line_and_no_others() {
    let project = Project::new();
    let entry = "export fn make(): string => hostRead('sample')";
    // Without the right the operation does not exist for it.
    project.holds(&manifest_of(ID), entry, json!({}));
    project.refused(USES, "KS_CALL");
    project.holds(&manifest_of(ID), entry, json!({"host":["clock"]}));
    project.refused(USES, "KS_GRANT");
    project.holds(&manifest_of(ID), entry, json!({"host":["read"]}));
    project.compile(USES).unwrap();
    // Its own manifest gives it nothing.
    let mut manifest = manifest_of(ID);
    manifest["dependencies"] = json!({"bob/text":{"shared":true,"host":["read"]}});
    project.holds(&manifest, ENTRY, json!({}));
    project.refused(USES, "KS_MANIFEST");
}

#[cfg(feature = "testing")]
#[test]
fn its_tests_are_not_the_projects() {
    let project = Project::installed();
    let real = project.0.join(FOLDER).canonicalize().unwrap();
    assert!(package_folders(&project.0).contains(&real));
}

#[cfg(feature = "lsp")]
#[test]
fn no_tool_of_ours_rewrites_it() {
    let project = Project::installed();
    let real = project.0.join(FOLDER).canonicalize().unwrap();
    assert!(
        crate::in_place::installed(&project.0)
            .unwrap()
            .contains(&real)
    );
    let graph = project.load(USES).unwrap();
    assert!(graph[1].pinned);
}
