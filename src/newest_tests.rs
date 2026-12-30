use super::*;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-newest-{}-{next}", std::process::id());
        let path = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn signer(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key() -> String {
    hex(signer(7).verifying_key().as_bytes())
}

/// The index of a release that names these lists, and its signature.
fn release(tag: &str, lists: &[(&str, &[u8])], seed: u8) -> (Vec<u8>, Vec<u8>) {
    let digests: serde_json::Map<_, _> = lists
        .iter()
        .map(|(name, bytes)| {
            let digest = format!("{:x}", Sha256::digest(bytes));
            ((*name).to_owned(), Value::from(digest))
        })
        .collect();
    let index = json!({"schemaVersion": 1, "registry": "orimovo/kscript-libraries",
        "channel": "prerelease", "tag": tag, "sha256": digests})
    .to_string()
    .into_bytes();
    let signature = signer(seed).sign(&index).to_bytes().to_vec();
    (index, signature)
}

fn place(folder: &Path, tag: &str, lists: &[(&str, &[u8])]) {
    fs::create_dir_all(folder).unwrap();
    let (index, signature) = release(tag, lists, 7);
    fs::write(folder.join(INDEX), index).unwrap();
    fs::write(folder.join(SIGNATURE), signature).unwrap();
    for (name, bytes) in lists {
        fs::write(folder.join(name), bytes).unwrap();
    }
}

const WITHDRAWN: &str = "kscript-withdrawn-v1.json";
const LIST: &[u8] = br#"{"schemaVersion":1,"withdrawn":[]}"#;

fn accepted(home: &Folder, installed: &Folder, minimum: &str) -> Result<Option<Newest>> {
    Newest::accepted(
        Some(&home.0),
        Some(&installed.0),
        Some(&key()),
        Some(minimum),
    )
}

fn tag(home: &Folder, installed: &Folder) -> String {
    let newest = accepted(home, installed, "catalog/1.1").unwrap();
    newest.unwrap().tag().to_owned()
}

#[test]
fn the_highest_signed_release_at_or_above_the_minimum_is_accepted() {
    let (home, installed) = (Folder::new(), Folder::new());
    assert!(
        accepted(&home, &installed, "catalog/1.1")
            .unwrap()
            .is_none()
    );
    place(&installed.0, "catalog/10.1", &[]);
    assert_eq!(tag(&home, &installed), "catalog/10.1");
    place(&home.0.join("registry/9.1"), "catalog/9.1", &[]);
    assert_eq!(tag(&home, &installed), "catalog/10.1");
    place(&home.0.join("registry/12.1"), "catalog/12.1", &[]);
    assert_eq!(tag(&home, &installed), "catalog/12.1");
    let none = accepted(&home, &installed, "catalog/13.1").unwrap();
    assert!(none.is_none());
    let without = Newest::accepted(Some(&home.0), Some(&installed.0), None, None);
    assert!(without.unwrap().is_none());
    // An older index put under a higher number is not taken for it.
    place(&home.0.join("registry/20.1"), "catalog/12.1", &[]);
    let refused = accepted(&home, &installed, "catalog/1.1").err().unwrap();
    assert_eq!(refused["code"], "KS_CATALOG_SIGNATURE");
}

#[test]
fn a_damaged_release_below_the_accepted_one_is_passed_over() {
    let (home, installed) = (Folder::new(), Folder::new());
    place(&installed.0, "catalog/10.1", &[]);
    fs::create_dir_all(home.0.join("registry/9.1")).unwrap();
    assert_eq!(tag(&home, &installed), "catalog/10.1");
}

#[test]
fn a_list_is_the_one_that_the_index_names_or_an_error() {
    let (home, installed) = (Folder::new(), Folder::new());
    place(&installed.0, "catalog/10.1", &[(WITHDRAWN, LIST)]);
    let newest = accepted(&home, &installed, "catalog/1.1").unwrap().unwrap();
    assert_eq!(newest.list(WITHDRAWN).unwrap().unwrap(), LIST);
    assert!(newest.list("kscript-rights-v2.json").unwrap().is_none());
    assert!(newest.list("../secret").unwrap().is_none());
    fs::write(installed.0.join(WITHDRAWN), b"{}").unwrap();
    assert!(newest.list(WITHDRAWN).is_err());
    fs::remove_file(installed.0.join(WITHDRAWN)).unwrap();
    assert!(newest.list(WITHDRAWN).is_err());
}

#[cfg(all(feature = "host", feature = "ide"))]
#[test]
fn a_program_is_added_after_the_lists_and_is_the_one_that_the_index_names() {
    const ASSET: &str = "kscript-services-linux-x64";
    let (home, installed) = (Folder::new(), Folder::new());
    place(&installed.0, "catalog/10.1", &[]);
    let packages: &[u8] = br#"{"schemaVersion":1,"kscript":">=0.22.1","packages":{}}"#;
    let folder = home.0.join("registry/11.1");
    place(
        &folder,
        "catalog/11.1",
        &[("kscript-packages-v1.json", packages), (ASSET, b"program")],
    );
    fs::remove_file(folder.join(ASSET)).unwrap();
    let newest = accepted(&home, &installed, "catalog/1.1").unwrap().unwrap();
    assert!(newest.fetched(Some(&installed.0)));
    assert!(newest.tested_with("0.22.1").unwrap());
    assert!(!newest.tested_with("0.22.0").unwrap());
    // Without it the release is whole for its lists.
    assert_eq!(newest.program(ASSET).unwrap(), None);
    assert!(newest.list("kscript-packages-v1.json").unwrap().is_some());

    let offline = |_: &str, _: u64| Err(crate::diagnostic("KS_DOWNLOAD", "offline"));
    assert!(newest.add_program(ASSET, &offline).is_err());
    let other = |_: &str, _: u64| Ok(b"another".to_vec());
    assert!(newest.add_program(ASSET, &other).is_err());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);

    let publisher = |url: &str, _: u64| {
        assert!(
            url.ends_with("/catalog/11.1/kscript-services-linux-x64"),
            "{url}"
        );
        Ok(b"program".to_vec())
    };
    assert!(newest.add_program(ASSET, &publisher).unwrap());
    assert!(!newest.add_program(ASSET, &publisher).unwrap());
    assert_eq!(newest.program(ASSET).unwrap().unwrap(), b"program");
    // Something else in its place is an error, and is fetched again.
    fs::write(folder.join(ASSET), "changed").unwrap();
    assert!(newest.program(ASSET).is_err());
    assert!(newest.add_program(ASSET, &publisher).unwrap());
    // A release whose index names none has none.
    assert_eq!(newest.program("kscript-services-none").unwrap(), None);
    assert!(
        !newest
            .add_program("kscript-services-none", &offline)
            .unwrap()
    );
}

#[cfg(all(feature = "host", feature = "ide"))]
#[test]
fn a_start_takes_the_highest_release_that_fits_and_has_its_program() {
    const ASSET: &str = "kscript-services-linux-x64";
    let (home, installed) = (Folder::new(), Folder::new());
    place(&installed.0, "catalog/10.1", &[]);
    let fits: &[u8] = br#"{"kscript":">=0.22.1","packages":{}}"#;
    let other: &[u8] = br#"{"kscript":">=9.0.0","packages":{}}"#;
    let add = |number: &str, range: &[u8], program: bool| {
        let folder = home.0.join("registry").join(number);
        let tag = format!("catalog/{number}");
        place(
            &folder,
            &tag,
            &[("kscript-packages-v1.json", range), (ASSET, b"program")],
        );
        if !program {
            fs::remove_file(folder.join(ASSET)).unwrap();
        }
    };
    let chosen = |installed: &Folder| {
        let choice = super::program::choose(
            &home.0,
            Some(&installed.0),
            &key(),
            Some("catalog/1.1"),
            "0.22.1",
            ASSET,
        )
        .unwrap();
        let release = choice.release.map(|release| release.tag().to_owned());
        (release, choice.missing)
    };
    let tag = |number: &str| Some(format!("catalog/{number}"));
    assert_eq!(chosen(&installed), (None, None));
    add("11.1", fits, true);
    add("12.1", other, false);
    assert_eq!(chosen(&installed), (tag("11.1"), None));
    // A fetch of the lists alone leaves a release without the program.
    add("13.1", fits, false);
    assert_eq!(chosen(&installed), (tag("11.1"), tag("13.1")));
    add("14.1", fits, true);
    assert_eq!(chosen(&installed), (tag("14.1"), None));
    // An update of KScript brings a newer installed one, which counts.
    let newer = Folder::new();
    place(&newer.0, "catalog/15.1", &[]);
    assert_eq!(chosen(&newer), (None, None));
}

#[cfg(all(feature = "host", feature = "ide"))]
mod fetched {
    use super::*;
    use std::cell::Cell;

    /// The publisher: the file that names `tag`, and the list of its release.
    fn offered(tag: &str, seed: u8, list: &'static [u8]) -> impl Fn(&str, u64) -> Result<Vec<u8>> {
        let (index, signature) = release(tag, &[(WITHDRAWN, LIST)], seed);
        let mut newest = format!("{}\n", hex(&signature)).into_bytes();
        newest.extend(index);
        move |url: &str, limit: u64| {
            let bytes = if url.ends_with("/kscript-newest-v1") {
                newest.clone()
            } else {
                assert!(url.ends_with(&format!("/{WITHDRAWN}")), "{url}");
                list.to_vec()
            };
            assert!(bytes.len() as u64 <= limit);
            Ok(bytes)
        }
    }

    fn get(
        home: &Folder,
        installed: &Folder,
        source: &dyn Fn(&str, u64) -> Result<Vec<u8>>,
    ) -> Result<bool> {
        fetch(
            &home.0,
            Some(&installed.0),
            Some(&key()),
            Some("catalog/5.1"),
            source,
        )
    }

    fn names(home: &Folder) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(home.0.join("registry"))
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_newer_release_is_put_in_place_with_its_lists() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        assert!(get(&home, &installed, &offered("catalog/11.1", 7, LIST)).unwrap());
        assert_eq!(tag(&home, &installed), "catalog/11.1");
        assert_eq!(names(&home), ["11.1"]);
        assert!(!get(&home, &installed, &offered("catalog/11.1", 7, LIST)).unwrap());
        for later in ["catalog/12.1", "catalog/13.1"] {
            assert!(get(&home, &installed, &offered(later, 7, LIST)).unwrap());
        }
        assert_eq!(names(&home), ["12.1", "13.1"]);
    }

    #[test]
    fn what_is_not_newer_changes_nothing_and_says_nothing() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        for older in ["catalog/9.1", "catalog/10.1", "catalog/4.1"] {
            assert!(!get(&home, &installed, &offered(older, 7, LIST)).unwrap());
        }
        assert!(names(&home).is_empty());
    }

    #[test]
    fn a_foreign_or_broken_download_changes_nothing() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        assert!(get(&home, &installed, &offered("catalog/11.1", 8, LIST)).is_err());
        assert!(get(&home, &installed, &offered("catalog/11.1", 7, b"{}")).is_err());
        for junk in [&b""[..], b"00\n{}", &[b'a'; 200]] {
            assert!(get(&home, &installed, &|_, _| Ok(junk.to_vec())).is_err());
        }
        // The network goes away after the first file.
        let asked = Cell::new(0);
        let source = offered("catalog/11.1", 7, LIST);
        let broken = |url: &str, limit: u64| {
            asked.set(asked.get() + 1);
            if asked.get() > 1 {
                return Err(crate::diagnostic("KS_DOWNLOAD", "offline"));
            }
            source(url, limit)
        };
        assert_eq!(
            get(&home, &installed, &broken).err().unwrap()["code"],
            "KS_DOWNLOAD"
        );
        assert!(names(&home).is_empty());
        assert_eq!(tag(&home, &installed), "catalog/10.1");
    }

    #[test]
    fn a_damaged_release_is_replaced() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        let source = offered("catalog/11.1", 7, LIST);
        assert!(get(&home, &installed, &source).unwrap());
        fs::write(home.0.join("registry/11.1").join(WITHDRAWN), b"{}").unwrap();
        assert!(get(&home, &installed, &source).unwrap());
        fs::write(home.0.join("registry/11.1").join(INDEX), b"{}").unwrap();
        assert!(accepted(&home, &installed, "catalog/1.1").is_err());
        assert!(get(&home, &installed, &source).unwrap());
        assert_eq!(tag(&home, &installed), "catalog/11.1");
    }

    #[test]
    fn an_installed_release_without_its_lists_is_repaired() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/11.1", &[(WITHDRAWN, LIST)]);
        fs::remove_file(installed.0.join(WITHDRAWN)).unwrap();
        assert!(get(&home, &installed, &offered("catalog/11.1", 7, LIST)).unwrap());
        let newest = accepted(&home, &installed, "catalog/1.1").unwrap().unwrap();
        assert_eq!(newest.list(WITHDRAWN).unwrap().unwrap(), LIST);
    }

    #[test]
    fn a_damaged_folder_above_the_offered_release_is_named_and_costs_nothing() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        for name in ["99990.1", "99991.1"] {
            fs::create_dir_all(home.0.join("registry").join(name)).unwrap();
        }
        for offer in [
            "catalog/12.1",
            "catalog/12.1",
            "catalog/13.1",
            "catalog/14.1",
        ] {
            let refused = get(&home, &installed, &offered(offer, 7, LIST)).unwrap_err();
            let said = refused["message"].as_str().unwrap();
            assert!(said.contains("99991.1"), "{said}");
        }
        // What was fetched stays, and so does the folder: it may be newer.
        assert_eq!(names(&home), ["13.1", "14.1", "99990.1", "99991.1"]);
        for name in ["99990.1", "99991.1"] {
            fs::remove_dir(home.0.join("registry").join(name)).unwrap();
        }
        assert_eq!(tag(&home, &installed), "catalog/14.1");
    }

    #[test]
    fn a_replacement_that_stopped_halfway_is_not_passed_over() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        fs::create_dir_all(home.0.join("registry/.old-11.1~1")).unwrap();
        assert!(accepted(&home, &installed, "catalog/1.1").is_err());
        assert!(get(&home, &installed, &offered("catalog/11.1", 7, LIST)).unwrap());
        assert_eq!(tag(&home, &installed), "catalog/11.1");
        assert_eq!(names(&home), ["11.1"]);
    }

    #[test]
    fn a_replacement_that_fails_puts_the_folder_back() {
        let home = Folder::new();
        let (target, old) = (home.0.join("11.1"), home.0.join(".old-11.1~1"));
        fs::create_dir(&target).unwrap();
        assert!(super::super::fetch::replace(&home.0.join("gone"), &target, &old).is_err());
        assert!(target.is_dir() && !old.exists());
    }

    #[test]
    fn the_release_whose_program_runs_is_not_removed() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        let range: &[u8] = br#"{"kscript":">=0.0.1","packages":{}}"#;
        place(
            &home.0.join("registry/11.1"),
            "catalog/11.1",
            &[("kscript-packages-v1.json", range)],
        );
        fs::write(home.0.join("registry/11.1/kscript-services-any"), "x").unwrap();
        for later in ["catalog/12.1", "catalog/13.1", "catalog/14.1"] {
            assert!(get(&home, &installed, &offered(later, 7, LIST)).unwrap());
        }
        assert_eq!(names(&home), ["11.1", "13.1", "14.1"]);
    }

    #[test]
    fn asking_what_is_offered_writes_nothing() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        let ask = |tag| {
            let source = offered(tag, 7, LIST);
            super::super::offered(
                &home.0,
                Some(&installed.0),
                &key(),
                Some("catalog/5.1"),
                &source,
            )
            .unwrap()
        };
        assert_eq!(ask("catalog/11.1").as_deref(), Some("catalog/11.1"));
        for not_newer in ["catalog/10.1", "catalog/9.1", "catalog/4.1"] {
            assert_eq!(ask(not_newer), None);
        }
        assert!(names(&home).is_empty());
    }

    #[test]
    fn two_updates_at_once_leave_one_whole_release() {
        let (home, installed) = (Folder::new(), Folder::new());
        place(&installed.0, "catalog/10.1", &[]);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| get(&home, &installed, &offered("catalog/11.1", 7, LIST)).unwrap());
            }
        });
        assert_eq!(names(&home), ["11.1"]);
        let newest = accepted(&home, &installed, "catalog/1.1").unwrap().unwrap();
        assert_eq!(newest.list(WITHDRAWN).unwrap().unwrap(), LIST);
    }
}
