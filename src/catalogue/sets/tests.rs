use super::*;
use crate::catalogue::Catalogue;
use crate::json::json;
use ed25519_dalek::{Signer, SigningKey};
use std::sync::atomic::{AtomicUsize, Ordering};

/// An installation below a temporary root, and a publisher that exists only here.
pub(crate) struct Home {
    pub root: PathBuf,
    key: SigningKey,
}

impl Home {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-sets-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        let home = Self {
            root,
            key: SigningKey::from_bytes(&[7; 32]),
        };
        home.put("bin", "catalog/10.1");
        home
    }

    pub(crate) fn pin(&self) -> String {
        let bytes = self.key.verifying_key().to_bytes();
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(crate) fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    #[cfg(all(feature = "host", feature = "ide"))]
    pub(crate) fn set(&self, version: &str, number: &str) -> PathBuf {
        self.root.join(FOLDER).join(version).join(number)
    }

    /// The files of one release, by the names that a release has.
    pub(crate) fn release(&self, tag: &str) -> Vec<(String, Vec<u8>)> {
        let files = [
            (
                FILE.to_owned(),
                json!({"schemaVersion":1,"files":{},"from":tag}).to_string(),
            ),
            (EDITOR.to_owned(), format!("editor of {tag}")),
            (RIGHTS.to_owned(), format!("rights of {tag}")),
            (services_asset(), format!("services of {tag}")),
        ];
        let mut files: Vec<_> = files
            .into_iter()
            .map(|(name, text)| (name, text.into_bytes()))
            .collect();
        let digests: serde_json::Map<String, serde_json::Value> = files
            .iter()
            .map(|(name, bytes)| (name.clone(), json!(format!("{:x}", Sha256::digest(bytes)))))
            .collect();
        let index = json!({"schemaVersion":1,"registry":"orimovo/kscript-libraries",
            "channel":"prerelease","tag":tag,"sha256":digests})
        .to_string()
        .into_bytes();
        let signature = self.key.sign(&index).to_bytes().to_vec();
        files.push((INDEX.to_owned(), index));
        files.push((SIGNATURE.to_owned(), signature));
        files
    }

    /// Writes a release to a folder below the root, as a set or as `bin`.
    pub(crate) fn put(&self, folder: &str, tag: &str) -> PathBuf {
        let dir = self.root.join(folder);
        fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in self.release(tag) {
            let name = if name == services_asset() {
                services()
            } else {
                name
            };
            fs::write(dir.join(name), bytes).unwrap();
        }
        dir
    }

    #[cfg(all(feature = "host", feature = "ide"))]
    /// Signs an index of the catalogue that stands in `dir`.
    pub(crate) fn sign(&self, dir: &Path, tag: &str) {
        let catalogue = fs::read(dir.join(FILE)).unwrap();
        let index = json!({"schemaVersion":1,"registry":"orimovo/kscript-libraries",
            "channel":"prerelease","tag":tag,
            "sha256":{FILE: format!("{:x}", Sha256::digest(catalogue))}})
        .to_string();
        fs::write(dir.join(INDEX), &index).unwrap();
        fs::write(
            dir.join(SIGNATURE),
            self.key.sign(index.as_bytes()).to_bytes(),
        )
        .unwrap();
    }

    fn chosen(&self) -> (PathBuf, Vec<(u64, u64)>) {
        let choice = choose(&self.bin(), "1.0.0", &self.pin());
        (choice.dir, choice.damaged)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn the_newest_set_above_bin_is_used_and_only_for_its_release() {
    let home = Home::new();
    assert_eq!(home.chosen(), (home.bin(), vec![]));
    home.put("libraries/1.0.0/9.1", "catalog/9.1");
    home.put("libraries/1.0.0/10.1", "catalog/10.1");
    home.put("libraries/2.0.0/30.1", "catalog/30.1");
    assert_eq!(home.chosen(), (home.bin(), vec![]));
    home.put("libraries/1.0.0/11.1", "catalog/11.1");
    let newest = home.put("libraries/1.0.0/12.1", "catalog/12.1");
    assert_eq!(home.chosen(), (newest, vec![]));
}

#[test]
fn a_damaged_set_is_named_and_the_one_before_it_or_bin_is_used() {
    let files = [
        FILE.to_owned(),
        INDEX.to_owned(),
        SIGNATURE.to_owned(),
        EDITOR.to_owned(),
        RIGHTS.to_owned(),
    ];
    for file in &files {
        let home = Home::new();
        let before = home.put("libraries/1.0.0/11.1", "catalog/11.1");
        let newest = home.put("libraries/1.0.0/12.1", "catalog/12.1");
        fs::write(newest.join(file), "changed").unwrap();
        assert_eq!(home.chosen(), (before.clone(), vec![(12, 1)]), "{file}");
        fs::remove_file(before.join(file)).unwrap();
        assert_eq!(home.chosen(), (home.bin(), vec![(12, 1), (11, 1)]));
    }
    // A set under another release's name is not what its folder says.
    let home = Home::new();
    home.put("libraries/1.0.0/12.1", "catalog/11.1");
    assert_eq!(home.chosen(), (home.bin(), vec![(12, 1)]));
}

#[test]
fn services_must_be_there_at_a_start_and_are_read_whole_only_when_asked() {
    let home = Home::new();
    let set = home.put("libraries/1.0.0/12.1", "catalog/12.1");
    assert!(intact(&set, (12, 1), &home.pin(), true));
    fs::write(set.join(services()), "changed").unwrap();
    assert!(intact(&set, (12, 1), &home.pin(), false));
    assert!(!intact(&set, (12, 1), &home.pin(), true));
    fs::remove_file(set.join(services())).unwrap();
    assert_eq!(home.chosen(), (home.bin(), vec![(12, 1)]));
}

/// Every reader takes its file from the folder of the catalogue.
#[test]
fn the_catalogue_reads_its_files_from_one_folder() {
    let home = Home::new();
    let set = home.put("libraries/1.0.0/12.1", "catalog/12.1");
    let loaded = Catalogue::load_from(&set.join(FILE), Some(&home.pin())).unwrap();
    assert_eq!(loaded.2, set);
}

#[cfg(unix)]
#[test]
fn links_and_other_file_types_are_no_set() {
    use std::os::unix::fs::symlink;
    let home = Home::new();
    let real = home.put("elsewhere", "catalog/12.1");
    let releases = home.root.join(FOLDER).join("1.0.0");
    fs::create_dir_all(&releases).unwrap();
    symlink(&real, releases.join("12.1")).unwrap();
    fs::write(releases.join("13.1"), "a file").unwrap();
    assert_eq!(home.chosen(), (home.bin(), vec![]));

    fs::remove_file(releases.join("12.1")).unwrap();
    for file in [FILE, INDEX, SIGNATURE, EDITOR, RIGHTS, &services()] {
        let set = home.put("libraries/1.0.0/12.1", "catalog/12.1");
        fs::remove_file(set.join(file)).unwrap();
        symlink(real.join(file), set.join(file)).unwrap();
        assert_eq!(home.chosen(), (home.bin(), vec![(12, 1)]), "{file}");
        fs::remove_dir_all(set).unwrap();
    }
    // A linked libraries folder or release folder holds no sets.
    fs::remove_dir_all(home.root.join(FOLDER)).unwrap();
    home.put("other/1.0.0/12.1", "catalog/12.1");
    symlink(home.root.join("other"), home.root.join(FOLDER)).unwrap();
    assert_eq!(home.chosen(), (home.bin(), vec![]));
}
