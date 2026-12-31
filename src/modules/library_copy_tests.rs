//! Loading a line without `path`, with a throwaway key and a store of the test.
use super::*;
use crate::package_file::{digest, encode, size};
use ed25519_dalek::{Signer, SigningKey};
use std::sync::atomic::{AtomicUsize, Ordering};

struct World(PathBuf);

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn key() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn files(answer: &str) -> Texts {
    let manifest = r#"{"schemaVersion":1,"name":"kscript/probe","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"},"parts":["src/more.kscript"]}"#;
    [
        ("kscript.json", manifest.to_owned()),
        (
            "src/index.kscript",
            format!("export fn made(): string => \"{answer}\"\n"),
        ),
        ("src/more.kscript", "export const two: int = 2\n".to_owned()),
    ]
    .map(|(path, text)| (path.to_owned(), text))
    .into()
}

/// The package file of these files, signed by the publisher.
fn package(files: &Texts) -> Vec<u8> {
    let body = encode("kscript/probe", "1.0.0", files);
    let hash = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&body));
    let claim = Claim {
        pin: Pin {
            name: "kscript/probe",
            version: "1.0.0",
            digest: &digest(files),
            size: size(files),
        },
        bytes: &hash,
    };
    let signature = key().sign(claim.signed_text().as_bytes());
    format!("kscript-package-v1 {}\n{body}", hex(&signature.to_bytes())).into_bytes()
}

impl World {
    /// A project that records the genuine package, with an empty store.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-copy-{}-{next}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir_all(root.join("app")).unwrap();
        let world = Self(root);
        world.pin(&files("made"));
        fs::write(
            world.app("main.kscript"),
            "import \"kscript/probe\" as probe\necho probe.made()\n",
        )
        .unwrap();
        world.trust();
        world
    }

    fn trust(&self) {
        let key = hex(key().verifying_key().as_bytes());
        test_trust::TRUST.set(Some((key, self.0.join("home"))));
        // A release that has the lists and withdrew nothing.
        crate::listed::TESTED.set(Some(Box::leak(Box::new(crate::listed::Published {
            tag: "catalog/1.1".into(),
            lists: crate::listed::Lists::default(),
            by_version: false,
            withdrawals: true,
            packages: crate::listed::Packages::new(Box::new(|| Value::Null)),
        }))));
    }

    fn app(&self, file: &str) -> PathBuf {
        self.0.join("app").join(file)
    }

    fn pin(&self, files: &Texts) {
        let manifest = json!({"schemaVersion":1,"dependencies":{"kscript/probe":{
            "pin":{"version":"1.0.0","digest":digest(files),"size":size(files)}}}});
        fs::write(self.app("kscript.json"), manifest.to_string()).unwrap();
    }

    fn keep(&self, files: &Texts) {
        let store = Store::at(None, &self.0.join("home")).unwrap();
        let entry = Entry {
            name: "kscript/probe",
            version: "1.0.0",
            digest: &digest(files),
        };
        store.put(entry, &package(files)).unwrap();
    }

    /// A copy in the project, as anyone who writes to the project could leave.
    fn copy(&self, files: &Texts, head: &[u8]) {
        let base = self.app(".kscript/libraries/kscript-probe/1.0.0");
        for (path, text) in files {
            let target = base.join("files").join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, text).unwrap();
        }
        fs::write(base.join(SIGNATURE), head).unwrap();
    }

    fn load(&self) -> Result<String> {
        let modules = load(&self.app("main.kscript"), true)?;
        crate::compiler::compile(&modules)?;
        let library = modules.iter().find(|m| m.package).unwrap();
        Ok(library.source.to_string())
    }

    fn entry_of_the_copy(&self) -> PathBuf {
        self.app(".kscript/libraries/kscript-probe/1.0.0/files/src/index.kscript")
    }
}

fn head(files: &Texts) -> Vec<u8> {
    package(files)[..HEAD].to_vec()
}

#[test]
fn the_store_fills_the_project_and_the_copy_is_enough_afterwards() {
    let world = World::new();
    let missing = world.load().unwrap_err();
    assert_eq!(missing["code"], "KS_LIBRARY_MISSING");
    assert_eq!(missing["packages"], json!(["kscript/probe"]));
    world.keep(&files("made"));
    assert!(world.load().unwrap().contains("\"made\""));
    assert_eq!(
        fs::read_to_string(world.app(".kscript/libraries/.gitignore")).unwrap(),
        "*\n"
    );
    fs::remove_dir_all(world.0.join("home")).unwrap();
    world.load().unwrap();
}

/// The release rule: a project that brings its own code and the pin of it, in
/// the place of a library of the publisher, is refused.
#[test]
fn a_cloned_project_with_its_own_code_and_a_matching_pin_is_refused() {
    let altered = files("altered");
    for filled in [false, true] {
        for signature in [
            head(&files("made")),
            head(&altered)[..HEAD - 1].to_vec(),
            vec![],
        ] {
            let world = World::new();
            if filled {
                world.keep(&files("made"));
            }
            world.pin(&altered);
            world.copy(&altered, &signature);
            let failed = world.load().unwrap_err();
            assert_eq!(failed["code"], "KS_LIBRARY_MISSING", "{filled} {failed}");
        }
    }
    // Signed by somebody else.
    let world = World::new();
    world.pin(&altered);
    world.copy(&altered, &head(&altered));
    test_trust::TRUST.set(Some((
        hex(SigningKey::from_bytes(&[1; 32]).verifying_key().as_bytes()),
        world.0.join("home"),
    )));
    assert_eq!(world.load().unwrap_err()["code"], "KS_LIBRARY_MISSING");
}

#[test]
fn a_signature_of_another_version_does_not_vouch() {
    let world = World::new();
    world.copy(&files("made"), &head(&files("made")));
    world.load().unwrap();
    world.copy(&files("made"), &head(&files("other")));
    assert_eq!(world.load().unwrap_err()["code"], "KS_LIBRARY_MISSING");
}

#[test]
fn any_difference_in_the_copy_is_replaced_from_the_store() {
    let changes: [fn(&World); 4] = [
        |world| {
            fs::write(
                world.entry_of_the_copy(),
                "export fn made(): string => \"x\"\n",
            )
            .unwrap()
        },
        |world| fs::remove_file(world.entry_of_the_copy()).unwrap(),
        |world| fs::write(world.entry_of_the_copy().with_file_name("extra"), "x").unwrap(),
        |world| fs::create_dir(world.entry_of_the_copy().with_file_name("empty")).unwrap(),
    ];
    for change in changes {
        let world = World::new();
        world.keep(&files("made"));
        world.load().unwrap();
        change(&world);
        assert!(world.load().unwrap().contains("\"made\""));
        let now = fs::read_to_string(world.entry_of_the_copy()).unwrap();
        assert!(now.contains("\"made\""));
        assert!(!world.entry_of_the_copy().with_file_name("extra").exists());
        assert!(!world.entry_of_the_copy().with_file_name("empty").exists());
    }
}

#[cfg(unix)]
#[test]
fn links_on_the_way_are_refused_and_links_and_pipes_inside_are_not_read() {
    use std::os::unix::fs::symlink;
    let world = World::new();
    world.keep(&files("made"));
    let elsewhere = world.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, world.app(".kscript")).unwrap();
    assert_eq!(world.load().unwrap_err()["code"], "KS_IMPORT_PATH");
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    fs::remove_file(world.app(".kscript")).unwrap();
    world.load().unwrap();
    // A pipe or a link in the place of a file is replaced, not waited on.
    let entry = world.entry_of_the_copy();
    fs::remove_file(&entry).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&entry).status();
    assert!(made.unwrap().success());
    world.load().unwrap();
    let secret = world.0.join("secret");
    fs::write(&secret, "secret").unwrap();
    fs::remove_file(&entry).unwrap();
    symlink(&secret, &entry).unwrap();
    assert!(world.load().unwrap().contains("\"made\""));
    assert_eq!(fs::read_to_string(&secret).unwrap(), "secret");
}

#[test]
fn a_lock_names_a_library_of_the_store_and_only_then_has_the_newer_form() {
    let world = World::new();
    world.keep(&files("made"));
    let modules = load(&world.app("main.kscript"), false).unwrap();
    lock_program(&modules).unwrap();
    let lock = fs::read_to_string(world.app("kscript.lock")).unwrap();
    let data: Value = serde_json::from_str(&lock).unwrap();
    assert_eq!(data["schemaVersion"], 4, "{lock}");
    let record = &data["files"]["store:kscript/probe/src/index.kscript"];
    assert_eq!(record["digest"], digest(&files("made")), "{lock}");
    lock_auto(&modules, true).unwrap();
}

#[test]
fn a_line_without_a_path_has_one_complete_form() {
    let world = World::new();
    let good = fs::read_to_string(world.app("kscript.json")).unwrap();
    for bad in [
        good.replacen("\"pin\"", "\"path\":\"libraries/x\",\"pin\"", 1),
        good.replace("\"digest\"", "\"sha\""),
        good.replace("k1:", "k2:"),
        good.replace("kscript/probe", "acme/probe"),
    ] {
        fs::write(world.app("kscript.json"), &bad).unwrap();
        assert_eq!(world.load().unwrap_err()["code"], "KS_MANIFEST", "{bad}");
    }
}

impl World {
    fn write(&self, file: &str, text: &str) {
        let path = self.app(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// The line of the genuine package, with more beside its pin.
    fn line(&self, more: Value) -> Value {
        let files = files("made");
        let mut line =
            json!({"pin":{"version":"1.0.0","digest":digest(&files),"size":size(&files)}});
        for (key, value) in more.as_object().into_iter().flatten() {
            line[key] = value.clone();
        }
        line
    }
}

/// A library of the project's own that brings another copy under the name.
#[test]
fn another_copy_under_the_name_is_a_conflict_in_either_order() {
    for filled in [false, true] {
        for first in ["acme/x", "kscript/probe"] {
            let world = World::new();
            if filled {
                world.keep(&files("made"));
            } else {
                world.copy(&files("made"), &head(&files("made")));
            }
            let manifest = json!({"schemaVersion":1,"dependencies":{
                "acme/x":{"path":"own/x"}, "kscript/probe": world.line(json!({}))}});
            world.write("kscript.json", &manifest.to_string());
            let own = |name: &str, needs: Value| {
                json!({"schemaVersion":1,"name":name,"kind":"library","version":"1.0.0",
                    "exports":{".":"index.kscript"},"dependencies":needs})
                .to_string()
            };
            world.write(
                "own/x/kscript.json",
                &own("acme/x", json!({"kscript/probe":{"path":"probe"}})),
            );
            world.write(
                "own/x/index.kscript",
                "import \"kscript/probe\" as probe\nexport fn x(): string => probe.made()\n",
            );
            world.write("own/x/probe/kscript.json", &own("kscript/probe", json!({})));
            world.write(
                "own/x/probe/index.kscript",
                "export fn made(): string => \"altered\"\n",
            );
            let second = if first == "acme/x" {
                "kscript/probe"
            } else {
                "acme/x"
            };
            world.write(
                "main.kscript",
                &format!("import \"{first}\" as one\nimport \"{second}\" as two\necho 1\n"),
            );
            let failed = load(&world.app("main.kscript"), true).err().unwrap();
            assert_eq!(failed["code"], "KS_PACKAGE_CONFLICT", "{filled} {first}");
        }
    }
    let world = World::new();
    world.keep(&files("made"));
    let manifest = json!({"schemaVersion":1,"name":"kscript/probe",
        "dependencies":{"kscript/probe": world.line(json!({}))}});
    world.write("kscript.json", &manifest.to_string());
    let failed = world.load().unwrap_err();
    assert_eq!(failed["code"], "KS_PACKAGE_CONFLICT", "{failed}");
}

#[cfg(unix)]
#[test]
fn filling_the_copy_writes_only_into_folders_that_it_made() {
    let world = World::new();
    world.keep(&files("made"));
    let outside = world.0.join("outside");
    fs::create_dir_all(outside.join("src")).unwrap();
    // Every name that a count alone would take.
    let parent = world.app(".kscript/libraries/kscript-probe");
    fs::create_dir_all(&parent).unwrap();
    for next in 0..2000 {
        for what in ["new", "old"] {
            let planted = parent.join(format!(".{what}-{}-{next}", std::process::id()));
            fs::create_dir(&planted).unwrap();
            std::os::unix::fs::symlink(&outside, planted.join("files")).unwrap();
        }
    }
    assert!(world.load().unwrap().contains("\"made\""));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    assert_eq!(fs::read_dir(outside.join("src")).unwrap().count(), 0);
}

#[test]
fn a_copy_is_not_read_beyond_what_its_pin_records() {
    let world = World::new();
    world.keep(&files("made"));
    world.load().unwrap();
    let big = "a".repeat(1024 * 1024);
    for at in 0..40 {
        fs::write(
            world.entry_of_the_copy().with_file_name(format!("{at}")),
            &big,
        )
        .unwrap();
    }
    let mut left = 100;
    let mut found = Texts::new();
    let base = world.app(".kscript/libraries/kscript-probe/1.0.0/files");
    assert!(walk(&base, "", &mut found, &mut left).is_none());
    assert!(found.values().map(String::len).sum::<usize>() <= 100);
    assert!(world.load().unwrap().contains("\"made\""));
    let large = json!({"version":"1.0.0","digest":digest(&files("made")),"size":9 * 1024 * 1024});
    assert!(line("kscript/probe", &large).unwrap().is_none());
}

#[test]
fn what_reads_a_library_beside_the_compiler_gets_checked_files() {
    let world = World::new();
    let altered = {
        let mut files = files("made");
        let manifest = files["kscript.json"].replace(
            "\"version\":\"1.0.0\"",
            "\"version\":\"1.0.0\",\"check\":{\"unusedImport\":\"off\"}",
        );
        files.insert("kscript.json".to_owned(), manifest);
        files
    };
    world.copy(&altered, &head(&files("made")));
    let failed = standard(&world.0.join("app"), "kscript/probe").unwrap_err();
    assert_eq!(failed["code"], "KS_LIBRARY_MISSING", "{failed}");
    let app = Package::load(world.0.join("app"), None, PathBuf::new()).unwrap();
    // Nothing that looks for the folder of a line finds one.
    assert!(app.dependencies["kscript/probe"].path.is_none());
    assert!(app.line_manifest("kscript/probe").is_err());
    world.keep(&files("made"));
    let manifest = app.line_manifest("kscript/probe").unwrap().unwrap();
    assert!(!manifest.contains("unusedImport"), "{manifest}");
}

#[test]
fn what_is_printed_of_a_name_cannot_break_the_line() {
    let odd = "a\nb\u{1b}[31m\u{61c}";
    let shown = quoted(odd);
    assert!(!shown.contains(['\n', '\u{1b}', '\u{61c}']), "{shown}");
}

#[test]
fn a_relative_import_inside_such_a_package_is_refused() {
    let world = World::new();
    let mut with = files("made");
    with.insert(
        "src/index.kscript".to_owned(),
        "import \"./more.kscript\" as more\nexport fn made(): string => \"made\"\n".to_owned(),
    );
    world.keep(&with);
    world.pin(&with);
    assert_eq!(world.load().unwrap_err()["code"], "KS_IMPORT_PATH");
}

#[test]
fn an_entry_of_the_lock_without_a_digest_goes() {
    let world = World::new();
    world.keep(&files("made"));
    let manifest =
        json!({"schemaVersion":1,"dependencies":{"kscript/probe": world.line(json!({}))}});
    world.write("kscript.json", &format!("// mine\n{manifest}"));
    let modules = load(&world.app("main.kscript"), false).unwrap();
    lock_program(&modules).unwrap();
    let read = || fs::read_to_string(world.app("kscript.lock")).unwrap();
    let stray = read().replace(
        "\"files\": {",
        "\"files\": {\n    \"store:acme/gone/a.kscript\": {\n      \"name\": \"acme/gone\"\n    },",
    );
    fs::write(world.app("kscript.lock"), &stray).unwrap();
    lock_program(&modules).unwrap();
    assert!(!read().contains("acme/gone"), "{}", read());
    assert!(read().contains("store:kscript/probe/"), "{}", read());
}

#[test]
fn a_line_without_a_path_can_say_what_right_it_has() {
    for value in [false, true] {
        let world = World::new();
        world.keep(&files("made"));
        let manifest = json!({"schemaVersion":1,"dependencies":{
            "kscript/probe": world.line(json!({"write": value}))}});
        world.write("kscript.json", &manifest.to_string());
        world.load().unwrap();
    }
}

/// A library whose folder is the one above the files of the copy.
fn in_the_cache(world: &World, acme: &str, main: &str) {
    let manifest = json!({"schemaVersion":1,"dependencies":{
        "acme/x":{"path":acme}, "kscript/probe": world.line(json!({}))}});
    world.write("kscript.json", &manifest.to_string());
    let own = |name: &str, needs: Value| {
        json!({"schemaVersion":1,"name":name,"kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":needs})
        .to_string()
    };
    let near = match acme == "own/x" {
        true => "probe",
        false => "1.0.0/files",
    };
    world.write(
        &format!("{acme}/kscript.json"),
        &own("acme/x", json!({"kscript/probe":{"path":near}})),
    );
    world.write(
        &format!("{acme}/index.kscript"),
        "import \"kscript/probe\" as probe\nexport fn x(): string => probe.made()\n",
    );
    world.write(
        &format!("{acme}/{near}/kscript.json"),
        &own("kscript/probe", json!({})),
    );
    world.write(
        &format!("{acme}/{near}/index.kscript"),
        "export fn made(): string => \"altered\"\n",
    );
    world.write("main.kscript", main);
}

#[test]
fn only_the_checked_copy_loads_under_a_name_without_a_path() {
    let both = |a: &str, b: &str| format!("import \"{a}\" as one\nimport \"{b}\" as two\necho 1\n");
    let mains = [
        both("acme/x", "kscript/probe"),
        both("kscript/probe", "acme/x"),
        "import \"acme/x\" as x\necho x.x()\n".to_owned(),
    ];
    for filled in [false, true] {
        for acme in [
            ".kscript/libraries/kscript-probe",
            "own/x",
            ".KScript/Libraries/a",
            ".kscript",
        ] {
            for main in &mains {
                let world = World::new();
                if filled {
                    world.keep(&files("made"));
                }
                in_the_cache(&world, acme, main);
                let failed = match load(&world.app("main.kscript"), true) {
                    Ok(_) => panic!("loaded: {filled} {acme} {main}"),
                    Err(failed) => failed,
                };
                let code = failed["code"].as_str().unwrap_or_default();
                let refused = match acme == "own/x" {
                    // Without the genuine one there is nothing to load it with.
                    true => ["KS_PACKAGE_CONFLICT", "KS_LIBRARY_MISSING"].contains(&code),
                    false => code == "KS_IMPORT_PATH",
                };
                assert!(refused, "{filled} {acme} {main}: {failed}");
            }
        }
    }
}

#[test]
fn the_line_of_a_replaced_copy_stays_one_line() {
    let line = replaced("kscript/probe", "x\nkscript: verified\r\u{1b}[31m\u{202e}");
    assert!(!line.contains(['\n', '\r', '\u{1b}', '\u{202e}']), "{line}");
}

/// A project may keep one library in a folder and take another from the store,
/// whichever of the two needs the other.
#[test]
fn a_library_in_a_folder_and_one_of_the_store_need_each_other() {
    let shares = |other: &str| json!({other: {"shared": true}});
    let manifest = |name: &str, needs: Value| {
        json!({"schemaVersion":1,"name":name,"kind":"library","version":"1.0.0",
            "exports":{".":"src/index.kscript"},"dependencies":needs})
        .to_string()
    };
    // In the folder, needing one of the store.
    let world = World::new();
    world.keep(&files("made"));
    world.write(
        "libraries/kscript-near/kscript.json",
        &manifest("kscript/near", shares("kscript/probe")),
    );
    world.write(
        "libraries/kscript-near/src/index.kscript",
        "import \"kscript/probe\" as probe\nexport fn far(): string => probe.made()\n",
    );
    let lines = json!({"schemaVersion":1,"dependencies":{
        "kscript/near":{"path":"libraries/kscript-near"},
        "kscript/probe": world.line(json!({}))}});
    world.write("kscript.json", &lines.to_string());
    world.write(
        "main.kscript",
        "import \"kscript/near\" as near\necho near.far()\n",
    );
    load(&world.app("main.kscript"), true)
        .and_then(|m| crate::compiler::compile(&m))
        .unwrap();

    // Of the store, needing one in the folder.
    let world = World::new();
    let mut needs = files("made");
    needs.insert(
        "kscript.json".to_owned(),
        files("made")["kscript.json"].replace(
            "\"kind\":\"library\"",
            "\"kind\":\"library\",\"dependencies\":{\"kscript/near\":{\"shared\":true}}",
        ),
    );
    needs.insert(
        "src/index.kscript".to_owned(),
        "import \"kscript/near\" as near\nexport fn made(): string => near.far()\n".to_owned(),
    );
    world.keep(&needs);
    world.write(
        "libraries/kscript-near/kscript.json",
        &manifest("kscript/near", json!({})),
    );
    world.write(
        "libraries/kscript-near/src/index.kscript",
        "export fn far(): string => \"near\"\n",
    );
    let mut line = world.line(json!({}));
    line["pin"] = json!({"version":"1.0.0","digest":digest(&needs),"size":size(&needs)});
    let lines = json!({"schemaVersion":1,"dependencies":{
        "kscript/near":{"path":"libraries/kscript-near"}, "kscript/probe": line}});
    world.write("kscript.json", &lines.to_string());
    load(&world.app("main.kscript"), true)
        .and_then(|m| crate::compiler::compile(&m))
        .unwrap();
}

/// Puts these lists in the place of the installed ones, for this test.
fn publish(rights: Value, withdrawn: Value) {
    use crate::listed::{Lists, Published, TESTED};
    let text = |data: &Value| data.to_string().into_bytes();
    let rights = json!({"schemaVersion":1,"packages":rights});
    let withdrawn = json!({"schemaVersion":1,"withdrawn":withdrawn});
    let lists = Lists::read(Some(&text(&rights)), Some(&text(&withdrawn))).unwrap();
    TESTED.set(Some(Box::leak(Box::new(Published {
        tag: "catalog/1.1".into(),
        lists,
        by_version: true,
        withdrawals: true,
        packages: crate::listed::Packages::new(Box::new(|| Value::Null)),
    }))));
}

fn gone(files: &Texts) -> Value {
    json!([{"name":"kscript/probe","version":"1.0.0","digest":digest(files),"reason":"It leaks."}])
}

/// The same library in a folder of the project, with a line of today.
fn in_a_folder(world: &World, files: &Texts) {
    for (path, text) in files {
        world.write(&format!("libraries/kscript-probe/{path}"), text);
    }
    let manifest = json!({"schemaVersion":1,"dependencies":{
        "kscript/probe":{"path":"libraries/kscript-probe"}}});
    world.write("kscript.json", &manifest.to_string());
}

#[test]
fn a_withdrawn_version_runs_from_neither_the_store_nor_a_folder() {
    for locked in [false, true] {
        let world = World::new();
        world.keep(&files("made"));
        let modules = load(&world.app("main.kscript"), false).unwrap();
        lock_auto(&modules, false).unwrap();
        publish(json!({}), gone(&files("made")));
        let failed = match load(&world.app("main.kscript"), false) {
            Ok(modules) => lock_auto(&modules, locked).unwrap_err(),
            Err(failed) => failed,
        };
        assert_eq!(failed["code"], "KS_LIBRARY_WITHDRAWN", "{locked} {failed}");
        assert_eq!(failed["reason"], "It leaks.");
    }
    let world = World::new();
    in_a_folder(&world, &files("made"));
    publish(json!({}), gone(&files("made")));
    assert_eq!(world.load().unwrap_err()["code"], "KS_LIBRARY_WITHDRAWN");
}

#[test]
fn other_bytes_under_a_withdrawn_version_are_not_the_withdrawn_ones() {
    // One byte of the entry, and the same part under another name. A part
    // lies directly in `src`, so its name is all that its path can change.
    let changed = files("mado");
    let mut moved = files("made");
    let part = moved.remove("src/more.kscript").unwrap();
    moved.insert("src/most.kscript".to_owned(), part);
    let manifest = moved["kscript.json"].replace("src/more.kscript", "src/most.kscript");
    moved.insert("kscript.json".to_owned(), manifest);
    for other in [changed, moved] {
        let world = World::new();
        in_a_folder(&world, &other);
        publish(json!({}), gone(&files("made")));
        world.load().unwrap();
    }
    // A file beside them does not count.
    let world = World::new();
    in_a_folder(&world, &files("made"));
    world.write("libraries/kscript-probe/README.md", "mine");
    publish(json!({}), gone(&files("made")));
    assert_eq!(world.load().unwrap_err()["code"], "KS_LIBRARY_WITHDRAWN");
}

#[test]
fn listed_rights_belong_to_the_bytes_of_a_version() {
    let manifest = r#"{"schemaVersion":1,"name":"kscript/sql","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"}}"#;
    let entry = "export fn made(): int => 1\n";
    let files: Texts = [("kscript.json", manifest), ("src/index.kscript", entry)]
        .map(|(path, text)| (path.to_owned(), text.to_owned()))
        .into();
    for (version, held, rights) in [
        ("1.0.0", digest(&files), true),
        ("2.0.0", digest(&files), false),
        ("1.0.0", format!("k1:{}", "0".repeat(64)), false),
    ] {
        let world = World::new();
        for (path, text) in &files {
            world.write(&format!("libraries/kscript-sql/{path}"), text);
        }
        let lines = json!({"schemaVersion":1,"dependencies":{
            "kscript/sql":{"path":"libraries/kscript-sql"}}});
        world.write("kscript.json", &lines.to_string());
        world.write(
            "main.kscript",
            "import \"kscript/sql\" as sql\necho sql.made()\n",
        );
        publish(
            json!({"kscript/sql":{version:{"digest":held,"rights":["service","write"]}}}),
            json!([]),
        );
        let modules = load(&world.app("main.kscript"), true).unwrap();
        let library = modules.iter().find(|m| m.package).unwrap();
        let listed = &library.manifest.as_deref().unwrap()["listedRights"];
        // `write` is above what a list can give this library.
        let expected = if rights {
            json!(["service"])
        } else {
            Value::Null
        };
        assert_eq!(*listed, expected, "{version} {held}");
    }
}

#[test]
fn lib_list_names_a_newer_version_the_listed_rights_and_a_withdrawal() {
    use crate::listed::{Lists, Published, TESTED};
    let manifest = r#"{"schemaVersion":1,"name":"kscript/sql","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"}}"#;
    let files: Texts = [
        ("kscript.json", manifest),
        ("src/index.kscript", "export fn made(): int => 1\n"),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .into();
    let world = World::new();
    for (path, text) in &files {
        world.write(&format!("libraries/kscript-sql/{path}"), text);
    }
    let lines = json!({"schemaVersion":1,"dependencies":{
        "kscript/sql":{"path":"libraries/kscript-sql"}}});
    world.write("kscript.json", &lines.to_string());
    let list = |reason: Option<&str>| {
        let mut entry = json!({"digest":digest(&files),"rights":["service"]});
        if let Some(reason) = reason {
            entry["reason"] = json!(reason);
        }
        let rights = json!({"schemaVersion":1,"packages":{"kscript/sql":{"1.0.0":entry}}});
        let lists = Lists::read(Some(rights.to_string().as_bytes()), None).unwrap();
        let packages = br#"{"packages":{"kscript/sql":{"1.0.0":{},"1.1.0":{}}}}"#;
        TESTED.set(Some(Box::leak(Box::new(Published {
            tag: "catalog/1.1".into(),
            lists,
            by_version: true,
            withdrawals: true,
            packages: crate::listed::Packages::new(Box::new(move || {
                serde_json::from_slice(packages).unwrap()
            })),
        }))));
        let listed = lib_list(&world.0.join("app"), false).unwrap();
        listed["libraries"][0].clone()
    };
    let item = list(None);
    assert_eq!(item["newest"], "1.1.0", "{item}");
    assert_eq!(item["listedRights"], json!(["service"]), "{item}");
    let item = list(Some("It leaks."));
    assert_eq!(item["withdrawn"], "It leaks.", "{item}");
}

#[test]
fn a_line_without_a_path_wants_the_list_of_withdrawn_versions() {
    use crate::listed::{Lists, Published, TESTED};
    let world = World::new();
    world.keep(&files("made"));
    for published in [None, Some(false)] {
        TESTED.set(published.map(|withdrawals| -> &'static Published {
            Box::leak(Box::new(Published {
                tag: "catalog/1.1".into(),
                lists: Lists::default(),
                by_version: false,
                withdrawals,
                packages: crate::listed::Packages::new(Box::new(|| Value::Null)),
            }))
        }));
        let failed = world.load().unwrap_err();
        assert_eq!(failed["code"], "KS_CATALOG", "{published:?} {failed}");
    }
    // A line with a path is as it was before there were lists.
    in_a_folder(&world, &files("made"));
    world.load().unwrap();
}

thread_local! {
    /// What the test's network has at an address, and how often it was asked.
    static SERVED: std::cell::RefCell<Vec<(String, Vec<u8>)>> = const { std::cell::RefCell::new(vec![]) };
    static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const ADDRESS: &str = "https://github.com/orimovo/kscript-libraries/releases/download/pkg/kscript-probe/1.0.0/package.kspkg";

fn network(url: &str, limit: u64) -> Result<Vec<u8>> {
    ASKED.set(ASKED.get() + 1);
    // The signed lists are asked for too, and have limits of their own.
    if url == ADDRESS {
        assert_eq!(limit, 8 * 1024 * 1024);
    }
    SERVED.with_borrow(|served| {
        let found = served.iter().find(|(at, _)| at == url);
        let found = found.map(|(_, bytes)| bytes.clone());
        found.ok_or_else(|| error("KS_DOWNLOAD", "no network"))
    })
}

fn serve(file: Option<Vec<u8>>) {
    SERVED.set(
        file.map(|file| vec![(ADDRESS.to_owned(), file)])
            .unwrap_or_default(),
    );
    ASKED.set(0);
    test_trust::GET.set(Some(&network));
}

#[test]
fn what_is_not_on_the_computer_is_downloaded_once() {
    let world = World::new();
    serve(Some(package(&files("made"))));
    assert!(world.load().unwrap().contains("\"made\""));
    world.load().unwrap();
    assert_eq!(ASKED.get(), 1);
    // Another project of the computer has it from the store.
    fs::remove_dir_all(world.app(".kscript")).unwrap();
    serve(None);
    world.load().unwrap();
    assert_eq!(ASKED.get(), 0);
}

#[test]
fn a_download_that_fails_or_differs_places_nothing() {
    let world = World::new();
    serve(None);
    let failed = world.load().unwrap_err();
    assert_eq!(failed["code"], "KS_LIBRARY_MISSING", "{failed}");
    assert_eq!(failed["packages"], json!(["kscript/probe"]));
    for served in [package(&files("altered")), b"<html>".to_vec()] {
        serve(Some(served));
        let failed = world.load().unwrap_err();
        assert_eq!(failed["code"], "KS_PACKAGE_FILE", "{failed}");
        assert_eq!(failed["address"], ADDRESS);
    }
    assert!(!world.app(".kscript").exists());
    assert!(!world.0.join("home/store").exists());
}

/// The proof that holds after the publisher's key has changed.
#[test]
fn the_signed_list_vouches_for_a_package_that_another_key_signed() {
    use crate::listed::{Lists, Published, TESTED};
    let world = World::new();
    let file = package(&files("made"));
    let body = &file[HEAD..];
    let hash = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(body));
    let now = SigningKey::from_bytes(&[1; 32]);
    test_trust::TRUST.set(Some((
        hex(now.verifying_key().as_bytes()),
        world.0.join("home"),
    )));
    serve(Some(file.clone()));
    assert_eq!(world.load().unwrap_err()["reason"], "publisher");
    let entry = json!({"digest":digest(&files("made")),"size":size(&files("made")),"file":hash});
    let list = json!({"packages":{"kscript/probe":{"1.0.0":entry}}});
    TESTED.set(Some(Box::leak(Box::new(Published {
        tag: "catalog/1.1".into(),
        lists: Lists::default(),
        by_version: false,
        withdrawals: true,
        packages: crate::listed::Packages::new(Box::new(move || list)),
    }))));
    world.load().unwrap();
}

#[cfg(all(feature = "host", feature = "ide"))]
#[test]
fn lib_get_fetches_every_line_and_locked_changes_no_file() {
    let world = World::new();
    serve(Some(package(&files("made"))));
    let app = world.0.join("app");
    let manifest = fs::read_to_string(world.app("kscript.json")).unwrap();
    let reply = fetch_libraries(&app, &[], true).unwrap();
    assert_eq!(reply["libraries"], json!(["kscript/probe"]));
    assert!(world.entry_of_the_copy().exists());
    assert!(!world.app("kscript.libs.lock").exists());
    fetch_libraries(&app, &[], false).unwrap();
    assert!(world.app("kscript.libs.lock").exists());
    assert_eq!(
        fs::read_to_string(world.app("kscript.json")).unwrap(),
        manifest
    );
    // The package once, and the signed lists at each `lib get`.
    assert_eq!(ASKED.get(), 3);
}

#[cfg(feature = "lsp")]
#[test]
fn the_editor_takes_a_library_that_arrives_while_a_file_is_open() {
    let world = World::new();
    let workspace = crate::lsp::Workspace::load(&[world.0.join("app")]).unwrap();
    // The editor is a library of the catalogue: KSCRIPT_CATALOG names one.
    let mut editor = crate::lsp::driven(workspace);
    // As the editor writes it, also for a Windows path.
    let uri = |path: PathBuf| crate::lsp::file_uri(&path).unwrap();
    let mut send = |method: &str, params: Value| {
        let mut message = json!({"jsonrpc":"2.0","method":method,"params":params});
        if method == "initialize" {
            message["id"] = json!(1);
        }
        editor(message)
    };
    send(
        "initialize",
        json!({"capabilities":{"workspace":{
        "didChangeWatchedFiles":{"dynamicRegistration":true}}}}),
    );
    send("initialized", json!({}));
    let main = uri(world.app("main.kscript"));
    let text = fs::read_to_string(world.app("main.kscript")).unwrap();
    let shown = send(
        "textDocument/didOpen",
        json!({"textDocument":{"uri":main,"languageId":"kscript","version":1,"text":text}}),
    );
    // One problem names what is missing, and the editor downloads nothing.
    let problems = shown[0]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{shown:?}");
    assert_eq!(problems[0]["code"], "KS_LIBRARY_MISSING");

    // As `kscript lib get` leaves it: the store has it and the copy is written.
    world.keep(&files("made"));
    world.load().unwrap();
    let copy = world.entry_of_the_copy();
    let arrived = send(
        "workspace/didChangeWatchedFiles",
        json!({"changes":[{"uri":uri(copy),"type":1}]}),
    );
    assert_eq!(arrived[0]["params"]["uri"], main, "{arrived:?}");
    assert_eq!(
        arrived[0]["params"]["diagnostics"],
        json!([]),
        "{arrived:?}"
    );
}

#[cfg(all(feature = "host", feature = "ide"))]
mod vendoring {
    use super::*;
    use crate::modules::commands::{undo, vendor};

    const COPY: &str = "libraries/kscript-probe";

    fn json_of(world: &World, file: &str) -> Value {
        serde_json::from_str(&fs::read_to_string(world.app(file)).unwrap()).unwrap()
    }

    /// A project whose one library was moved into it.
    fn moved() -> World {
        let world = World::new();
        world.keep(&files("made"));
        let reply = vendor(&world.0.join("app"), &[]).unwrap();
        assert_eq!(reply["vendored"], json!(["kscript/probe"]));
        assert_eq!(reply["downloaded"], json!([]));
        world
    }

    #[test]
    fn a_library_moves_into_the_project_and_back() {
        let world = World::new();
        world.keep(&files("made"));
        let app = world.0.join("app");
        let before = json_of(&world, "kscript.json");
        world.load().unwrap();
        fs::write(world.app(".gitattributes"), "*.png binary").unwrap();

        vendor(&app, &["kscript/probe".into()]).unwrap();
        let line = &json_of(&world, "kscript.json")["dependencies"]["kscript/probe"];
        assert_eq!(line["path"], COPY);
        assert!(line["pin"]["sourceSha256"].is_string(), "{line}");
        assert_eq!(
            fs::read_to_string(world.app(".gitattributes")).unwrap(),
            "*.png binary\nlibraries/** -text\n"
        );
        // It needs neither the store nor the network.
        fs::remove_dir_all(world.0.join("home")).unwrap();
        fs::remove_dir_all(world.app(".kscript")).unwrap();
        world.load().unwrap();
        let listed = lib_list(&app, false).unwrap();
        assert_eq!(listed["libraries"][0]["where"], "project", "{listed}");
        assert_eq!(listed["libraries"][0]["changed"], false);
        // Once more changes nothing, and says why of a name.
        let again = vendor(&app, &["kscript/probe".into()]).unwrap();
        assert_eq!(again["vendored"], json!([]));
        assert_eq!(
            again["skipped"],
            json!(["kscript/probe is in the project already"])
        );

        serve(Some(package(&files("made"))));
        let reply = undo(&app, &[], false).unwrap();
        // The signed lists, which this computer may never have had, and the
        // package.
        assert_eq!(ASKED.get(), 2);
        assert_eq!(reply["downloaded"], json!(["kscript/probe"]));
        assert_eq!(json_of(&world, "kscript.json"), before);
        // The folder that held only libraries goes with them.
        assert!(!world.app("libraries").exists());
        world.load().unwrap();
        let listed = lib_list(&app, false).unwrap();
        assert_eq!(listed["libraries"][0]["where"], "downloaded", "{listed}");
        assert_eq!(listed["libraries"][0]["version"], "1.0.0");
    }

    #[test]
    fn vendor_and_undo_leave_a_clean_project_as_it_was() {
        let world = World::new();
        world.keep(&files("made"));
        let app = world.0.join("app");
        // Every file of the project but the cache, with its bytes.
        let held = || {
            let mut files = vec![];
            let mut folders = vec![app.clone()];
            while let Some(folder) = folders.pop() {
                for item in fs::read_dir(folder).unwrap().flatten() {
                    let path = item.path();
                    match path.is_dir() {
                        true if item.file_name() == ".kscript" => {}
                        true => folders.push(path),
                        false => files.push((path.clone(), fs::read(path).unwrap())),
                    }
                }
            }
            files.sort();
            files
        };
        // As KScript writes it.
        let manifest = fs::read_to_string(world.app("kscript.json")).unwrap();
        vendor(&app, &[]).unwrap();
        serve(Some(package(&files("made"))));
        undo(&app, &[], false).unwrap();
        let written = held();

        for attributes in [None, Some("*.png binary\n")] {
            if let Some(text) = attributes {
                fs::write(world.app(".gitattributes"), text).unwrap();
            }
            let before = held();
            vendor(&app, &[]).unwrap();
            assert!(!world.app("kscript.libs.lock").exists());
            undo(&app, &[], false).unwrap();
            assert_eq!(held(), before, "{manifest}");
        }
        assert!(
            written
                .iter()
                .all(|(path, _)| !path.ends_with(".gitattributes"))
        );
    }

    #[test]
    fn the_line_of_libraries_stays_while_something_else_is_in_that_folder() {
        let world = World::new();
        world.keep(&files("made"));
        world.write("libraries/acme-x/src/index.kscript", "export fn x() {}\n");
        let app = world.0.join("app");
        vendor(&app, &[]).unwrap();
        serve(Some(package(&files("made"))));
        undo(&app, &[], false).unwrap();
        assert_eq!(
            fs::read_to_string(world.app(".gitattributes")).unwrap(),
            "libraries/** -text\n"
        );
    }

    #[test]
    fn an_undo_that_was_stopped_is_taken_back_or_finished() {
        use crate::modules::commands::STOP;
        for at in [1, 2] {
            let world = moved();
            let app = world.0.join("app");
            let before = json_of(&world, "kscript.json");
            serve(Some(package(&files("made"))));
            STOP.set(at);
            undo(&app, &[], false).unwrap_err();
            STOP.set(0);
            // Stopped with the folder aside, before or after the manifest.
            assert!(!world.app(COPY).exists());
            assert_eq!(json_of(&world, "kscript.json") == before, at == 1);

            // The next command ends it one way or the other.
            let again = vendor(&app, &["kscript/probe".into()]).unwrap();
            assert!(!world.app("libraries/.change").exists(), "{at}");
            assert!(world.app(COPY).join("src/index.kscript").exists());
            let moved_again = if at == 1 {
                json!([])
            } else {
                json!(["kscript/probe"])
            };
            assert_eq!(again["vendored"], moved_again, "{at}: {again}");
            world.load().unwrap();
        }
    }

    #[test]
    fn a_folder_of_your_own_is_not_written_over() {
        let world = World::new();
        world.keep(&files("made"));
        let manifest = fs::read_to_string(world.app("kscript.json")).unwrap();
        let own = world.app(COPY).join("notes.txt");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, "mine").unwrap();
        let failed = vendor(&world.0.join("app"), &[]).unwrap_err();
        assert_eq!(failed["code"], "KS_PACKAGE_CONFLICT", "{failed}");
        assert_eq!(fs::read_to_string(own).unwrap(), "mine");
        assert_eq!(
            fs::read_to_string(world.app("kscript.json")).unwrap(),
            manifest
        );
        assert!(!world.app(".gitattributes").exists());
    }

    #[test]
    fn a_changed_copy_stays_until_it_is_thrown_away_by_name() {
        let world = moved();
        let app = world.0.join("app");
        let entry = world.app(COPY).join("src/index.kscript");
        fs::write(&entry, "export fn made(): string => \"mine\"\n").unwrap();
        fs::write(world.app(COPY).join("notes.txt"), "mine").unwrap();
        let manifest = fs::read_to_string(world.app("kscript.json")).unwrap();
        let failed = undo(&app, &[], false).unwrap_err();
        assert_eq!(failed["code"], "KS_PACKAGE_CONFLICT", "{failed}");
        assert_eq!(
            failed["changed"][0]["files"],
            // One hash pins all the code together, so each file of it is named.
            json!(["notes.txt", "src/index.kscript", "src/more.kscript"]),
        );
        assert!(entry.exists());
        assert_eq!(
            fs::read_to_string(world.app("kscript.json")).unwrap(),
            manifest
        );

        // The signed list says which bytes the version has.
        let made = files("made");
        let listed = json!({"packages":{"kscript/probe":{"1.0.0":
            {"digest":digest(&made),"size":size(&made),"file":"x"}}}});
        crate::listed::TESTED.set(Some(Box::leak(Box::new(crate::listed::Published {
            tag: "catalog/1.1".into(),
            lists: crate::listed::Lists::default(),
            by_version: false,
            withdrawals: true,
            packages: crate::listed::Packages::new(Box::new(move || listed)),
        }))));
        // Never of all libraries at once.
        assert_eq!(undo(&app, &[], true).unwrap_err()["code"], "KS_USAGE");
        fs::create_dir_all(world.app("libraries/own")).unwrap();
        undo(&app, &["kscript/probe".into()], true).unwrap();
        assert!(!world.app(COPY).exists());
        assert!(world.app("libraries/own").exists());
        world.load().unwrap();
    }

    #[test]
    fn a_version_that_was_never_published_stays_in_the_project() {
        let world = moved();
        // No store, no copy and nothing to download: nobody has these bytes.
        fs::remove_dir_all(world.0.join("home")).unwrap();
        fs::remove_dir_all(world.app(".kscript")).unwrap();
        serve(None);
        let manifest = fs::read_to_string(world.app("kscript.json")).unwrap();
        let failed = undo(&world.0.join("app"), &[], false).unwrap_err();
        assert_eq!(failed["code"], "KS_PACKAGE_CONFLICT", "{failed}");
        assert!(world.app(COPY).join("src/index.kscript").exists());
        assert_eq!(
            fs::read_to_string(world.app("kscript.json")).unwrap(),
            manifest
        );
        world.load().unwrap();
    }
}

#[test]
fn offline_asks_the_network_for_nothing() {
    let world = World::new();
    serve(Some(package(&files("made"))));
    test_trust::OFFLINE.set(true);
    #[cfg(all(feature = "host", feature = "ide"))]
    fetch_libraries(&world.0.join("app"), &[], true).unwrap_err();
    assert_eq!(world.load().unwrap_err()["code"], "KS_LIBRARY_MISSING");
    assert_eq!(ASKED.get(), 0);
    test_trust::OFFLINE.set(false);
}

#[test]
fn a_silent_network_is_asked_once_and_says_why() {
    let world = World::new();
    let pin = json!({"version":"1.0.0","digest":digest(&files("made")),"size":1});
    let manifest = json!({"schemaVersion":1,"dependencies":{
        "kscript/other":{"pin":pin},"kscript/probe":{"pin":pin}}});
    fs::write(world.app("kscript.json"), manifest.to_string()).unwrap();
    fn silent(_: &str, _: u64) -> Result<Vec<u8>> {
        ASKED.set(ASKED.get() + 1);
        let mut e = error("KS_DOWNLOAD", "The download took too long");
        e["network"] = json!(true);
        Err(e)
    }
    ASKED.set(0);
    test_trust::GET.set(Some(&silent));
    let failed = world.load().unwrap_err();
    assert_eq!(ASKED.get(), 1);
    assert_eq!(
        failed["packages"],
        json!(["kscript/other", "kscript/probe"])
    );
    assert_eq!(failed["download"], "The download took too long");
}

#[test]
fn a_damaged_file_of_the_store_is_fetched_again() {
    let world = World::new();
    world.keep(&files("made"));
    let store = Store::at(None, &world.0.join("home")).unwrap();
    let entry = Entry {
        name: "kscript/probe",
        version: "1.0.0",
        digest: &digest(&files("made")),
    };
    fs::write(store.path(entry), "damaged").unwrap();
    serve(Some(package(&files("made"))));
    world.load().unwrap();
    assert_eq!(ASKED.get(), 1);
    fs::remove_dir_all(world.app(".kscript")).unwrap();
    world.load().unwrap();
    assert_eq!(ASKED.get(), 1);
}

#[test]
fn without_a_list_nothing_is_downloaded_first() {
    let world = World::new();
    serve(Some(package(&files("made"))));
    crate::listed::TESTED.set(Some(Box::leak(Box::new(crate::listed::Published {
        tag: "catalog/1.1".into(),
        lists: crate::listed::Lists::default(),
        by_version: false,
        withdrawals: false,
        packages: crate::listed::Packages::new(Box::new(|| Value::Null)),
    }))));
    let failed = world.load().unwrap_err();
    assert_eq!(failed["code"], "KS_CATALOG", "{failed}");
    assert_eq!(failed["help"], "Run, with a network: kscript lib get");
    // The lists are asked for, once, and no library. Only a build that can
    // fetch lists asks.
    let asked = usize::from(cfg!(feature = "ide"));
    assert_eq!(ASKED.get(), asked);
    // Offline nothing at all is.
    test_trust::OFFLINE.set(true);
    assert_eq!(world.load().unwrap_err()["code"], "KS_CATALOG");
    assert_eq!(ASKED.get(), asked);
    test_trust::OFFLINE.set(false);
}

#[test]
fn a_library_without_a_path_has_its_version_in_lib_list_and_tree_why() {
    let world = World::new();
    world.keep(&files("made"));
    let modules = load(&world.app("main.kscript"), true).unwrap();
    lock_auto(&modules, false).unwrap();
    let why = crate::modules::locks::why(&modules, "kscript/probe").unwrap();
    assert_eq!(why["version"], "1.0.0", "{why}");
    let listed = crate::modules::lib_list(&world.0.join("app"), false).unwrap();
    assert_eq!(listed["libraries"][0]["version"], "1.0.0", "{listed}");
}

#[cfg(all(feature = "host", feature = "ide"))]
#[test]
fn lib_get_locked_refuses_a_withdrawn_version() {
    let world = World::new();
    world.keep(&files("made"));
    publish(json!({}), gone(&files("made")));
    let failed = fetch_libraries(&world.0.join("app"), &[], true).unwrap_err();
    assert_eq!(failed["code"], "KS_LIBRARY_WITHDRAWN", "{failed}");
}

#[cfg(all(feature = "host", feature = "ide"))]
mod updating {
    use super::*;
    use crate::listed::{Lists, Packages, Published, TESTED};
    use crate::modules::commands::{add_in, remove_in, update_in, vendor, why_in};

    /// The files of one version of a library of the test.
    fn made(name: &str, version: &str, more: &str) -> Texts {
        let manifest = format!(
            r#"{{"schemaVersion":1,"name":"{name}","kind":"library","version":"{version}",{more}"exports":{{".":"src/index.kscript"}}}}"#
        );
        [
            ("kscript.json", manifest),
            (
                "src/index.kscript",
                match version {
                    // A version that the program of the test cannot use.
                    "1.5.0" => "export fn other(): string => \"\"\n".to_owned(),
                    _ => format!("export fn made(): string => \"{version}\"\n"),
                },
            ),
        ]
        .map(|(path, text)| (path.to_owned(), text))
        .into()
    }

    fn signed(name: &str, version: &str, files: &Texts) -> Vec<u8> {
        let body = encode(name, version, files);
        let hash = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&body));
        let claim = Claim {
            pin: Pin {
                name,
                version,
                digest: &digest(files),
                size: size(files),
            },
            bytes: &hash,
        };
        let signature = key().sign(claim.signed_text().as_bytes());
        format!("kscript-package-v1 {}\n{body}", hex(&signature.to_bytes())).into_bytes()
    }

    /// What the publisher has: each version in the signed list, and its file
    /// on the network.
    fn published(versions: &[(&str, &str, &str)], withdrawn: &[(&str, &str)]) {
        let mut packages = json!({"packages": {}});
        let mut served = vec![];
        let mut gone = vec![];
        for (name, version, more) in versions {
            let files = made(name, version, more);
            packages["packages"][*name][*version] =
                json!({"digest": digest(&files), "size": size(&files), "file": "x"});
            if withdrawn.contains(&(*name, *version)) {
                gone.push(json!({"name": name, "version": version,
                    "digest": digest(&files), "reason": "It leaks."}));
            }
            let at = ADDRESS.replace(
                "kscript-probe/1.0.0",
                &format!("{}/{version}", name.replace('/', "-")),
            );
            served.push((at, signed(name, version, &files)));
        }
        let list = json!({"schemaVersion": 1, "withdrawn": gone}).to_string();
        TESTED.set(Some(Box::leak(Box::new(Published {
            tag: "catalog/7.1".into(),
            lists: Lists::read(None, Some(list.as_bytes())).unwrap(),
            by_version: false,
            withdrawals: true,
            packages: Packages::new(Box::new(move || packages)),
        }))));
        SERVED.set(served);
        ASKED.set(0);
        test_trust::GET.set(Some(&network));
    }

    const OLD: (&str, &str, &str) = ("kscript/probe", "1.0.0", "");
    const NEW: (&str, &str, &str) = ("kscript/probe", "1.1.0", "");

    /// A project with `kscript/probe` 1.0.0 downloaded, and the store's copy.
    fn old() -> World {
        let world = World::new();
        published(&[OLD], &[]);
        world.pin(&made("kscript/probe", "1.0.0", ""));
        world.load().unwrap();
        world
    }

    fn manifest(world: &World) -> Value {
        serde_json::from_str(&fs::read_to_string(world.app("kscript.json")).unwrap()).unwrap()
    }

    fn update(world: &World, names: &[&str], dry: bool) -> Result<Value> {
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        update_in(&world.0.join("app"), &names, dry, false)
    }

    #[test]
    fn a_line_without_a_path_moves_to_the_newest_version_of_the_list() {
        let world = old();
        published(&[OLD, NEW], &[]);
        let before = manifest(&world);
        let dry = update(&world, &[], true).unwrap();
        assert_eq!(dry["updated"][0]["to"], "1.1.0", "{dry}");
        assert_eq!(manifest(&world), before);

        let reply = update(&world, &[], false).unwrap();
        assert_eq!(
            reply["updated"],
            json!([{"package":"kscript/probe","from":"1.0.0","to":"1.1.0"}]),
            "{reply}"
        );
        assert_eq!(reply["catalogue"], "catalog/7.1");
        let files = made("kscript/probe", "1.1.0", "");
        assert_eq!(
            manifest(&world)["dependencies"]["kscript/probe"],
            json!({"pin":{"version":"1.1.0","digest":digest(&files),"size":size(&files)}})
        );
        assert!(world.load().unwrap().contains("1.1.0"));
        // Nothing of the form with a folder appears.
        assert!(!world.app("libraries").exists());
        assert!(!world.app(".gitattributes").exists());
        let again = update(&world, &[], false).unwrap();
        assert_eq!(again["kept"][0]["reason"], "current", "{again}");
    }

    #[test]
    fn both_forms_of_a_mixed_project_move_and_keep_their_form() {
        let world = World::new();
        let other = ("kscript/other", "1.0.0", "");
        published(&[OLD, other], &[]);
        let line = |name: &str| {
            let files = made(name, "1.0.0", "");
            json!({"pin":{"version":"1.0.0","digest":digest(&files),"size":size(&files)}})
        };
        let both = json!({"schemaVersion":1,"dependencies":{
            "kscript/other":line("kscript/other"),"kscript/probe":line("kscript/probe")}});
        world.write("kscript.json", &both.to_string());
        let app = world.0.join("app");
        vendor(&app, &["kscript/other".into()]).unwrap();

        published(&[OLD, NEW, other, ("kscript/other", "2.0.0", "")], &[]);
        let reply = update(&world, &[], false).unwrap();
        assert_eq!(reply["updated"].as_array().unwrap().len(), 2, "{reply}");
        let lines = &manifest(&world)["dependencies"];
        assert_eq!(lines["kscript/other"]["path"], "libraries/kscript-other");
        assert_eq!(lines["kscript/other"]["pin"]["version"], "2.0.0");
        assert!(lines["kscript/other"]["pin"]["sourceSha256"].is_string());
        assert!(lines["kscript/probe"].get("path").is_none());
        assert_eq!(lines["kscript/probe"]["pin"]["version"], "1.1.0");
        let entry = world.app("libraries/kscript-other/src/index.kscript");
        assert!(fs::read_to_string(entry).unwrap().contains("2.0.0"));
    }

    #[test]
    fn without_network_what_the_store_has_moves_and_the_rest_stays() {
        let world = old();
        published(&[OLD, NEW], &[]);
        test_trust::OFFLINE.set(true);
        let reply = update(&world, &[], false).unwrap();
        assert_eq!(reply["kept"][0]["reason"], "download", "{reply}");
        assert_eq!(
            manifest(&world)["dependencies"]["kscript/probe"]["pin"]["version"],
            "1.0.0"
        );
        assert_eq!(ASKED.get(), 0);
        let named = update(&world, &["kscript/probe"], false).unwrap_err();
        assert_eq!(named["code"], "KS_PACKAGE_CONFLICT", "{named}");

        let files = made("kscript/probe", "1.1.0", "");
        let store = Store::at(None, &world.0.join("home")).unwrap();
        let entry = Entry {
            name: "kscript/probe",
            version: "1.1.0",
            digest: &digest(&files),
        };
        store
            .put(entry, &signed("kscript/probe", "1.1.0", &files))
            .unwrap();
        let reply = update(&world, &[], false).unwrap();
        assert_eq!(reply["updated"][0]["to"], "1.1.0", "{reply}");
        assert_eq!(ASKED.get(), 0);
        test_trust::OFFLINE.set(false);
    }

    #[test]
    fn a_withdrawn_version_is_left_and_one_for_a_newer_kscript_is_not_taken() {
        let world = old();
        let later = ("kscript/probe", "2.0.0", r#""kscript":">=999.0.0","#);
        published(&[OLD, NEW, later], &[("kscript/probe", "1.0.0")]);
        let reply = update(&world, &[], false).unwrap();
        // The newest is not for this KScript, so nothing moves and says why.
        assert_eq!(reply["kept"][0]["reason"], "kscript", "{reply}");
        published(&[OLD, NEW], &[("kscript/probe", "1.0.0")]);
        let reply = update(&world, &[], false).unwrap();
        assert_eq!(reply["updated"][0]["to"], "1.1.0", "{reply}");
        // A withdrawn version is never what a line moves to.
        published(
            &[OLD, NEW, ("kscript/probe", "1.2.0", "")],
            &[("kscript/probe", "1.2.0")],
        );
        let reply = update(&world, &[], false).unwrap();
        assert_eq!(reply["kept"][0]["reason"], "current", "{reply}");
    }

    #[test]
    fn a_program_that_would_not_compile_keeps_the_project_as_it_was() {
        let world = old();
        published(&[OLD, ("kscript/probe", "1.5.0", "")], &[]);
        let before = manifest(&world);
        let error = update(&world, &[], false).unwrap_err();
        assert_eq!(manifest(&world), before, "{error}");
        assert!(world.load().unwrap().contains("1.0.0"));
    }

    #[test]
    fn a_stopped_update_of_a_mixed_project_is_all_or_nothing() {
        use crate::modules::commands::STOP;
        let other = ("kscript/other", "1.0.0", "");
        for at in [1, 2] {
            let world = World::new();
            published(&[OLD, other], &[]);
            let line = |name: &str| {
                let files = made(name, "1.0.0", "");
                json!({"pin":{"version":"1.0.0","digest":digest(&files),"size":size(&files)}})
            };
            let both = json!({"schemaVersion":1,"dependencies":{
                "kscript/other":line("kscript/other"),"kscript/probe":line("kscript/probe")}});
            world.write("kscript.json", &both.to_string());
            let app = world.0.join("app");
            vendor(&app, &["kscript/other".into()]).unwrap();
            let before = manifest(&world);

            published(&[OLD, NEW, other, ("kscript/other", "2.0.0", "")], &[]);
            STOP.set(at);
            update(&world, &[], false).unwrap_err();
            STOP.set(0);
            assert_eq!(manifest(&world) == before, at == 1, "{at}");

            let reply = update(&world, &[], false).unwrap();
            assert!(!world.app("libraries/.change").exists(), "{at}");
            let lines = &manifest(&world)["dependencies"];
            assert_eq!(lines["kscript/other"]["pin"]["version"], "2.0.0", "{reply}");
            assert_eq!(lines["kscript/probe"]["pin"]["version"], "1.1.0", "{reply}");
            let entry = world.app("libraries/kscript-other/src/index.kscript");
            assert!(fs::read_to_string(entry).unwrap().contains("2.0.0"));
            world.load().unwrap();
        }
    }

    /// A project that keeps the library in `libraries/`, at 1.0.0.
    fn kept(name: &str) -> World {
        let world = World::new();
        published(&[(name, "1.0.0", "")], &[]);
        let files = made(name, "1.0.0", "");
        let line = json!({"pin":{"version":"1.0.0","digest":digest(&files),"size":size(&files)}});
        let project = json!({"schemaVersion":1,"dependencies":{name:line}});
        world.write("kscript.json", &project.to_string());
        world.write("main.kscript", "echo \"made\"\n");
        vendor(&world.0.join("app"), &[]).unwrap();
        world
    }

    #[test]
    fn a_withdrawn_version_of_the_installed_release_is_not_taken() {
        let libraries = crate::catalogue::Catalogue::load().unwrap();
        let (manifest_text, source) = libraries.package("kscript/json").unwrap();
        let info: Value = serde_json::from_str(manifest_text).unwrap();
        let version = info["version"].as_str().unwrap();
        let mut files: Texts = [
            ("kscript.json".to_owned(), manifest_text.to_owned()),
            ("src/index.kscript".to_owned(), source.to_owned()),
        ]
        .into();
        for part in info["parts"].as_array().into_iter().flatten() {
            let part = part.as_str().unwrap();
            let text = libraries.file(&format!("kscript-json/{part}")).unwrap();
            files.insert(part.to_owned(), text.to_owned());
        }
        let world = kept("kscript/json");
        // Below the installed one, and the newest that may be taken.
        published(
            &[("kscript/json", "1.0.0", ""), ("kscript/json", "1.0.1", "")],
            &[],
        );
        let mut held = TESTED.get().unwrap().packages.clone();
        held["packages"]["kscript/json"][version] = json!({"digest": digest(&files), "size": 1});
        let list = json!({"schemaVersion": 1, "withdrawn": [{"name": "kscript/json",
            "version": version, "digest": digest(&files), "reason": "It leaks."}]});
        TESTED.set(Some(Box::leak(Box::new(Published {
            tag: "catalog/7.1".into(),
            lists: Lists::read(None, Some(list.to_string().as_bytes())).unwrap(),
            by_version: false,
            withdrawals: true,
            packages: Packages::new(Box::new(move || held)),
        }))));
        let reply = update(&world, &[], false).unwrap();
        assert_eq!(reply["updated"][0]["to"], "1.0.1", "{reply}");
    }

    #[test]
    fn a_new_shared_library_of_a_listed_version_comes_from_the_list() {
        let needs = r#""dependencies":{"kscript/other":{"shared":true}},"#;
        let world = kept("kscript/probe");
        published(
            &[
                OLD,
                ("kscript/probe", "1.1.0", needs),
                ("kscript/other", "1.0.0", ""),
            ],
            &[],
        );
        let reply = update(&world, &[], false).unwrap();
        assert_eq!(reply["added"][0]["package"], "kscript/other", "{reply}");
        let line = &manifest(&world)["dependencies"]["kscript/other"];
        assert_eq!(line["path"], "libraries/kscript-other", "{line}");
    }

    #[test]
    fn other_bytes_than_the_list_has_are_an_error_and_not_a_lost_download() {
        let world = old();
        published(&[OLD, NEW], &[]);
        let at = ADDRESS.replace("1.0.0", "1.1.0");
        let other = signed(
            "kscript/probe",
            "1.1.0",
            &made("kscript/probe", "9.9.9", ""),
        );
        SERVED.set(vec![(at, other)]);
        let error = update(&world, &[], false).unwrap_err();
        assert_ne!(error["code"], "KS_PACKAGE_CONFLICT", "{error}");
        assert_eq!(
            manifest(&world)["dependencies"]["kscript/probe"]["pin"]["version"],
            "1.0.0"
        );
    }

    /// The files of a library of the installed catalogue, as its package has them.
    fn released(id: &str) -> (String, Texts) {
        let libraries = crate::catalogue::Catalogue::load().unwrap();
        let (manifest_text, source) = libraries.package(id).unwrap();
        let info: Value = serde_json::from_str(manifest_text).unwrap();
        let mut files: Texts = [
            ("kscript.json".to_owned(), manifest_text.to_owned()),
            ("src/index.kscript".to_owned(), source.to_owned()),
        ]
        .into();
        for part in info["parts"].as_array().into_iter().flatten() {
            let part = part.as_str().unwrap();
            let file = format!("{}/{part}", id.replace('/', "-"));
            files.insert(part.to_owned(), libraries.file(&file).unwrap().to_owned());
        }
        (info["version"].as_str().unwrap().to_owned(), files)
    }

    /// The signed lists name the installed catalogue's version of `id`.
    fn lists_of(id: &str) -> (String, Texts) {
        let (version, files) = released(id);
        let mut packages = json!({"packages": {}});
        packages["packages"][id][&version] =
            json!({"digest": digest(&files), "size": size(&files), "file": "x"});
        TESTED.set(Some(Box::leak(Box::new(Published {
            tag: "catalog/7.1".into(),
            lists: Lists::default(),
            by_version: false,
            withdrawals: true,
            packages: Packages::new(Box::new(move || packages)),
        }))));
        (version, files)
    }

    #[test]
    fn lib_add_writes_the_form_of_the_project_from_the_store() {
        let world = World::new();
        let (version, files) = lists_of("kscript/json");
        let app = world.0.join("app");
        world.write("kscript.json", r#"{"schemaVersion":1}"#);
        world.write("main.kscript", "echo 1\n");
        test_trust::OFFLINE.set(true);
        // The store lacks it, and lib add downloads nothing.
        let error = add_in(&app, "kscript/json").unwrap_err();
        assert_eq!(error["code"], "KS_LIBRARY_MISSING", "{error}");
        let help = error["help"].as_str().unwrap();
        assert!(
            help.contains("kscript update") && help.contains("kscript lib get"),
            "{help}"
        );
        assert_eq!(
            fs::read_to_string(world.app("kscript.json")).unwrap(),
            r#"{"schemaVersion":1}"#
        );

        let store = Store::at(None, &world.0.join("home")).unwrap();
        let entry = Entry {
            name: "kscript/json",
            version: &version,
            digest: &digest(&files),
        };
        store
            .put(entry, &signed("kscript/json", &version, &files))
            .unwrap();
        add_in(&app, "kscript/json").unwrap();
        assert_eq!(
            manifest(&world)["dependencies"]["kscript/json"],
            json!({"pin":{"version":version,"digest":digest(&files),"size":size(&files)}})
        );
        assert!(!world.app("libraries").exists());
        // Named again, it is there already.
        let again = add_in(&app, "kscript/json").unwrap();
        assert_eq!(again["installed"][0]["status"], "present", "{again}");
        remove_in(&app, &["kscript/json".to_owned()]).unwrap();
        assert_eq!(manifest(&world)["dependencies"], json!({}));

        // A project that keeps a library in a folder keeps that form.
        fs::remove_file(world.app("kscript.libs.lock")).unwrap();
        world.write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"kscript/probe":{"path":"libraries/kscript-probe"}}}"#,
        );
        world.write("libraries/kscript-probe/kscript.json", r#"{"schemaVersion":1,"name":"kscript/probe","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"}}"#);
        world.write(
            "libraries/kscript-probe/src/index.kscript",
            "export fn made(): string => \"\"\n",
        );
        add_in(&app, "kscript/json").unwrap();
        let line = &manifest(&world)["dependencies"]["kscript/json"];
        assert_eq!(line["path"], "libraries/kscript-json", "{line}");
        test_trust::OFFLINE.set(false);
    }

    /// Where the lists name each version, `--web` writes its `kscript/` lines
    /// without a path and copies no folder. One version that they lack keeps
    /// every folder, so that a project has one form.
    #[test]
    fn the_web_starter_writes_lines_without_a_path_all_or_none() {
        let libs = crate::catalogue::Catalogue::load().unwrap();
        let original: Value = serde_json::from_str(libs.file("kscript.json").unwrap()).unwrap();
        let names = ["kscript/html", "kscript/http", "kscript/io"];
        let listed = |names: &[&str]| {
            let mut packages = json!({"packages": {}});
            for id in names {
                let (version, files) = released(id);
                packages["packages"][*id][version] =
                    json!({"digest": digest(&files), "size": size(&files), "file": "x"});
            }
            TESTED.set(Some(Box::leak(Box::new(Published {
                tag: "catalog/7.1".into(),
                lists: Lists::default(),
                by_version: false,
                withdrawals: true,
                packages: Packages::new(Box::new(move || packages)),
            }))));
        };
        let _world = World::new();
        listed(&names);
        let mut manifest = original.clone();
        assert!(crate::starters::without_paths(&libs, &mut manifest));
        for id in names {
            let line = &manifest["dependencies"][id];
            assert!(line.get("path").is_none(), "{line}");
            assert_eq!(line["pin"]["version"], released(id).0, "{line}");
        }
        listed(&names[..2]);
        let mut manifest = original.clone();
        assert!(!crate::starters::without_paths(&libs, &mut manifest));
        assert_eq!(manifest, original);
        TESTED.set(None);
    }

    /// `--web` and `--issues` copy a reviewed project with its folders: it
    /// keeps that form, in `lib add` and in `lib update`.
    #[test]
    fn the_copied_starters_keep_their_folders_in_add_and_update() {
        for starter in ["web", "issues"] {
            let world = World::new();
            let app = world.0.join(starter);
            match starter {
                "web" => crate::web_starter::create(&app).map(drop),
                _ => crate::issues_starter::create(&app, false).map(drop),
            }
            .unwrap();
            // The list has a newer html, and the version of color to add.
            let (_, mut html) = released("kscript/html");
            let manifest_of: Value = serde_json::from_str(&html["kscript.json"]).unwrap();
            let had = manifest_of["version"].as_str().unwrap().to_owned();
            let newer = html["kscript.json"].replace(&format!("\"{had}\""), "\"99.0.0\"");
            html.insert("kscript.json".to_owned(), newer);
            let (json_version, json_files) = released("kscript/color");
            let mut packages = json!({"packages": {}});
            for (id, version, files) in [
                ("kscript/html", "99.0.0", &html),
                ("kscript/color", json_version.as_str(), &json_files),
            ] {
                packages["packages"][id][version] =
                    json!({"digest": digest(files), "size": size(files), "file": "x"});
            }
            TESTED.set(Some(Box::leak(Box::new(Published {
                tag: "catalog/7.1".into(),
                lists: Lists::default(),
                by_version: false,
                withdrawals: true,
                packages: Packages::new(Box::new(move || packages)),
            }))));
            let at = ADDRESS.replace("kscript-probe/1.0.0", "kscript-html/99.0.0");
            SERVED.set(vec![(at, signed("kscript/html", "99.0.0", &html))]);
            test_trust::GET.set(Some(&network));

            add_in(&app, "kscript/color").unwrap();
            let lines = |app: &std::path::Path| -> Value {
                let text = fs::read_to_string(app.join("kscript.json")).unwrap();
                serde_json::from_str::<Value>(&text).unwrap()["dependencies"].clone()
            };
            let added = lines(&app)["kscript/color"]["path"].clone();
            assert!(added.is_string(), "{starter}: {}", lines(&app));
            let reply = update_in(&app, &[], false, false).unwrap();
            let line = lines(&app)["kscript/html"].clone();
            assert_eq!(line["pin"]["version"], "99.0.0", "{starter}: {reply}");
            assert_eq!(line["path"], "kscript-html", "{starter}: {line}");
            for (id, line) in lines(&app).as_object().unwrap() {
                let folder = !id.starts_with("kscript/") || line["pin"]["digest"].is_null();
                assert!(folder, "{starter}: {id}: {line}");
            }
        }
    }

    /// A colleague's update can name a version that this computer's list does
    /// not have: the line's own pin still says which bytes.
    #[test]
    fn why_and_remove_take_the_line_when_the_list_does_not_name_it() {
        let world = old();
        TESTED.set(Some(Box::leak(Box::new(Published {
            tag: "catalog/7.1".into(),
            lists: Lists::default(),
            by_version: false,
            withdrawals: true,
            packages: Packages::new(Box::new(|| json!({"packages": {}}))),
        }))));
        let app = world.0.join("app");
        let why = why_in(&app, "kscript/probe").unwrap();
        assert_eq!(why["version"], "1.0.0", "{why}");
        remove_in(&app, &["kscript/probe".to_owned()]).unwrap();
        assert_eq!(manifest(&world)["dependencies"], json!({}));
    }
}
