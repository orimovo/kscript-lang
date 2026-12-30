use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-store-{}-{next}", std::process::id());
        let path = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn store(&self) -> Store {
        Store::at(None, &self.0).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const ENTRY: Entry = Entry {
    name: "kscript/probe",
    version: "1.0.0",
    digest: "k1:abababababababababababababababababababababababababababababababab",
};

#[test]
fn an_entry_is_one_file_that_is_read_back() {
    let home = Folder::new();
    let store = home.store();
    assert_eq!(store.read(ENTRY), None);
    store.put(ENTRY, b"first").unwrap();
    store.put(ENTRY, b"first").unwrap();
    let path = home.0.join(&format!(
        "store/v1/kscript-probe/1.0.0/{}",
        ENTRY.digest.replace(':', "-")
    ));
    assert_eq!(store.path(ENTRY), path);
    assert_eq!(store.read(ENTRY).unwrap(), b"first");
    // No temporary file stays.
    assert_eq!(fs::read_dir(home.0.join("store")).unwrap().count(), 1);
    fs::write(&path, b"damaged").unwrap();
    store.put(ENTRY, b"first").unwrap();
    assert_eq!(store.read(ENTRY).unwrap(), b"first");
}

#[test]
fn the_folder_named_for_it_is_absolute() {
    let home = Folder::new();
    let failed = Store::at(Some("relative".into()), &home.0).err().unwrap();
    assert_eq!(failed["code"], "KS_USAGE");
    let named = home.0.join("elsewhere");
    let store = Store::at(Some(named.clone().into()), &home.0).unwrap();
    assert!(store.path(ENTRY).starts_with(named));
    let empty = Store::at(Some("".into()), &home.0).unwrap();
    assert!(empty.path(ENTRY).starts_with(home.0.join("store")));
}

#[test]
fn many_writers_leave_one_whole_entry() {
    let home = Folder::new();
    let data = vec![7u8; 100_000];
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| home.store().put(ENTRY, &data).unwrap());
        }
    });
    assert_eq!(home.store().read(ENTRY).unwrap(), data);
}

#[cfg(unix)]
#[test]
fn a_link_a_pipe_and_a_huge_file_are_not_read() {
    use std::os::unix::fs::symlink;
    let home = Folder::new();
    let store = home.store();
    store.put(ENTRY, b"data").unwrap();
    let path = store.path(ENTRY);
    let elsewhere = home.0.join("elsewhere");
    fs::write(&elsewhere, b"data").unwrap();
    fs::remove_file(&path).unwrap();
    symlink(&elsewhere, &path).unwrap();
    assert_eq!(store.read(ENTRY), None);
    fs::remove_file(&path).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    assert_eq!(store.read(ENTRY), None);
    fs::remove_file(&path).unwrap();
    let huge = fs::File::create(&path).unwrap();
    huge.set_len(FILE_LIMIT as u64 + 1).unwrap();
    assert_eq!(store.read(ENTRY), None);
    // A folder on the way that is a link.
    let folder = home.0.join("store/v1/kscript-probe");
    fs::rename(&folder, home.0.join("moved")).unwrap();
    symlink(home.0.join("moved"), &folder).unwrap();
    assert_eq!(store.read(ENTRY), None);
    assert!(store.put(ENTRY, b"data").is_err());
}

#[cfg(unix)]
#[test]
fn a_store_that_others_can_write_to_is_read_and_not_written() {
    use std::os::unix::fs::PermissionsExt;
    let home = Folder::new();
    let store = home.store();
    store.put(ENTRY, b"data").unwrap();
    let root = home.0.join("store");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(store.put(ENTRY, b"data").is_err());
    assert_eq!(store.read(ENTRY).unwrap(), b"data");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    // A parent that others can write to, without the sticky bit.
    fs::set_permissions(&home.0, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(store.put(ENTRY, b"other").is_err());
    fs::set_permissions(&home.0, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn a_package_of_the_store_wants_the_publisher() {
    use crate::package_file::{Claim, digest, encode, size};
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};
    let key = SigningKey::from_bytes(&[7; 32]);
    let public: String = key
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let files = [(
        "kscript.json".to_owned(),
        r#"{"name":"kscript/probe","version":"1.0.0"}"#.to_owned(),
    )]
    .into();
    let (digest, size) = (digest(&files), size(&files));
    let body = encode("kscript/probe", "1.0.0", &files);
    let pin = Pin {
        name: "kscript/probe",
        version: "1.0.0",
        digest: &digest,
        size,
    };
    let claim = Claim {
        pin,
        bytes: &format!("{:x}", Sha256::digest(&body)),
    };
    let signature: String = key
        .sign(claim.signed_text().as_bytes())
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let file = format!("kscript-package-v1 {signature}\n{body}");
    let home = Folder::new();
    let store = home.store();
    assert!(store.package(pin, Some(&public)).unwrap().is_none());
    let entry = Entry {
        name: pin.name,
        version: pin.version,
        digest: pin.digest,
    };
    store.put(entry, file.as_bytes()).unwrap();
    assert_eq!(store.package(pin, Some(&public)).unwrap().unwrap().0, files);
    let failed = store.package(pin, None).unwrap_err();
    assert_eq!(failed["reason"], "publisher");
}

#[cfg(unix)]
#[test]
fn nothing_is_made_in_a_store_that_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let home = Folder::new();
    let root = home.0.join("store");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(home.store().put(ENTRY, b"data").is_err());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn a_folder_above_the_store_belongs_to_root_or_to_this_user() {
    use std::os::unix::fs::{MetadataExt, chown};
    let home = Folder::new();
    // Only root can give a folder away, so only then is there something to try.
    if fs::metadata(&home.0).unwrap().uid() != 0 {
        return;
    }
    let theirs = home.0.join("theirs");
    fs::create_dir(&theirs).unwrap();
    chown(&theirs, Some(1234), None).unwrap();
    let store = Store::at(Some(theirs.join("store").into()), &home.0).unwrap();
    assert!(store.put(ENTRY, b"data").is_err());
    assert!(!theirs.join("store").exists());
}

#[test]
fn an_entry_that_is_not_one_reaches_no_file() {
    let home = Folder::new();
    let outside = home.0.join("outside");
    fs::write(&outside, b"data").unwrap();
    let store = home.store();
    store.put(ENTRY, b"data").unwrap();
    let digest = outside.to_str().unwrap();
    for entry in [
        Entry { digest, ..ENTRY },
        Entry {
            version: "..",
            ..ENTRY
        },
        Entry {
            name: "kscript/../x",
            ..ENTRY
        },
    ] {
        assert_eq!(store.read(entry), None);
        assert!(store.put(entry, b"data").is_err());
    }
}

#[cfg(unix)]
#[test]
fn a_store_folder_that_is_a_link_is_not_read() {
    let home = Folder::new();
    home.store().put(ENTRY, b"data").unwrap();
    let root = home.0.join("store");
    fs::rename(&root, home.0.join("moved")).unwrap();
    std::os::unix::fs::symlink(home.0.join("moved"), &root).unwrap();
    assert_eq!(home.store().read(ENTRY), None);
}
