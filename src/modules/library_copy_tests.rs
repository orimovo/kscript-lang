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
