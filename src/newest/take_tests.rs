use super::*;
use crate::package_file::{Claim, digest, encode, size};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use std::{
    cell::Cell,
    fs,
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-take-{}-{next}", std::process::id());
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

/// A throwaway key. Never a release key.
fn signer() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key() -> String {
    hex(signer().verifying_key().as_bytes())
}

/// A signed package file, with what the list says of it.
fn package(name: &str, version: &str) -> (String, Value, Vec<u8>) {
    let files: BTreeMap<String, String> = [(
        "kscript.json".to_owned(),
        format!(r#"{{"name":"{name}","version":"{version}"}}"#),
    )]
    .into();
    let body = encode(name, version, &files);
    let (digest, size) = (digest(&files), size(&files));
    let claim = Claim {
        pin: Pin {
            name,
            version,
            digest: &digest,
            size,
        },
        bytes: &format!("{:x}", Sha256::digest(&body)),
    };
    let signature = signer().sign(claim.signed_text().as_bytes());
    let file = format!("kscript-package-v1 {}\n{body}", hex(&signature.to_bytes()));
    let entry = format!("{}-{version}.kspkg", name.replace('/', "-"));
    (
        entry,
        json!({"digest": digest, "size": size}),
        file.into_bytes(),
    )
}

fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = rawzip::ZipArchiveWriter::new(Vec::new());
    for (name, data) in entries {
        let (mut file, config) = zip.new_file(name).start().unwrap();
        let mut writer = config.wrap(&mut file);
        writer.write_all(data).unwrap();
        let (_, descriptor) = writer.finish().unwrap();
        file.finish(descriptor).unwrap();
    }
    zip.finish().unwrap()
}

/// A release with demo 1.9.0 and 1.10.0 and other 1.0.0, and its bundle of the
/// newest of each.
struct Release {
    newest: Newest,
    bundle: Vec<u8>,
}

fn release(folder: &Folder, withdrawn: Value, bundle: &[usize]) -> Release {
    let versions = [
        ("kscript/demo", "1.9.0"),
        ("kscript/demo", "1.10.0"),
        ("kscript/other", "1.0.0"),
    ];
    let mut packages = json!({});
    let mut files = Vec::new();
    for (name, version) in versions {
        let (entry, listed, file) = package(name, version);
        packages[name][version] = listed;
        files.push((entry, file));
    }
    let entries: Vec<_> = bundle.iter().map(|at| files[*at].clone()).collect();
    let bundle = zip(&entries);
    let lists = [
        (
            PACKAGES,
            json!({"schemaVersion": 1, "kscript": ">=0.22.1", "packages": packages}).to_string(),
        ),
        (
            WITHDRAWN,
            json!({"schemaVersion": 1, "withdrawn": withdrawn}).to_string(),
        ),
    ];
    let mut digests = json!({ BUNDLE: format!("{:x}", Sha256::digest(&bundle)) });
    for (name, text) in &lists {
        fs::write(folder.0.join(name), text).unwrap();
        digests[*name] = format!("{:x}", Sha256::digest(text)).into();
    }
    let newest = Newest {
        number: (12, 1),
        index: json!({"tag": "catalog/12.1", "sha256": digests}),
        folder: folder.0.clone(),
    };
    Release { newest, bundle }
}

fn run(release: &Release, home: &Folder, compiler: &str, asked: &Cell<usize>) -> Result<Taken> {
    let store = Store::at(None, &home.0).unwrap();
    take(&release.newest, &store, &key(), compiler, &|url, limit| {
        asked.set(asked.get() + 1);
        assert!(
            url.ends_with("/catalog/12.1/kscript-bundle-v1.zip"),
            "{url}"
        );
        assert!(release.bundle.len() as u64 <= limit);
        Ok(release.bundle.clone())
    })
}

#[test]
fn the_newest_of_each_library_goes_into_the_store_once() {
    let (folder, home, asked) = (Folder::new(), Folder::new(), Cell::new(0));
    let release = release(&folder, json!([]), &[1, 2]);
    assert_eq!(
        run(&release, &home, "0.22.1", &asked).unwrap(),
        Taken::Added(2)
    );
    assert_eq!(
        run(&release, &home, "0.23.0", &asked).unwrap(),
        Taken::Current
    );
    // What the store holds is not downloaded again.
    assert_eq!(asked.get(), 1);
}

#[test]
fn a_withdrawn_version_is_not_waited_for() {
    let (folder, home, asked) = (Folder::new(), Folder::new(), Cell::new(0));
    let gone = json!([{"name": "kscript/demo", "version": "1.10.0"}]);
    let release = release(&folder, gone, &[0, 2]);
    assert_eq!(
        run(&release, &home, "0.22.1", &asked).unwrap(),
        Taken::Added(2)
    );
    assert_eq!(
        run(&release, &home, "0.22.1", &asked).unwrap(),
        Taken::Current
    );
}

#[test]
fn a_bundle_that_lacks_a_wanted_version_names_it() {
    let (folder, home, asked) = (Folder::new(), Folder::new(), Cell::new(0));
    let release = release(&folder, json!([]), &[2]);
    let demo = vec!["kscript/demo 1.10.0".to_owned()];
    assert_eq!(
        run(&release, &home, "0.22.1", &asked).unwrap(),
        Taken::Missing(1, demo.clone())
    );
    // Said again, and never as current.
    assert_eq!(
        run(&release, &home, "0.22.1", &asked).unwrap(),
        Taken::Missing(0, demo)
    );
}

#[test]
fn a_release_from_before_the_lists_takes_nothing() {
    let (folder, home, asked) = (Folder::new(), Folder::new(), Cell::new(0));
    let mut release = release(&folder, json!([]), &[1, 2]);
    release.newest.index["sha256"] = json!({});
    assert_eq!(
        run(&release, &home, "0.22.1", &asked).unwrap(),
        Taken::Unlisted
    );
    assert_eq!(asked.get(), 0);
}

#[test]
fn a_compiler_outside_the_range_takes_nothing_and_downloads_nothing() {
    let (folder, home, asked) = (Folder::new(), Folder::new(), Cell::new(0));
    let release = release(&folder, json!([]), &[1, 2]);
    assert_eq!(
        run(&release, &home, "0.22.0", &asked).unwrap(),
        Taken::Needs(">=0.22.1".to_owned())
    );
    assert_eq!(asked.get(), 0);
    assert!(!home.0.join("store").exists());
}

#[test]
fn a_bundle_with_anything_wrong_writes_nothing() {
    let folder = Folder::new();
    let mut release = release(&folder, json!([]), &[1, 2]);
    let good = release.bundle.clone();
    let (entry, _, mut file) = package("kscript/other", "1.0.0");
    let last = file.len() - 2;
    file[last] ^= 1;
    let (demo, _, first) = package("kscript/demo", "1.10.0");
    let damaged = zip(&[(demo, first.clone()), (entry, file)]);
    let unknown = zip(&[("kscript-new-1.0.0.kspkg".to_owned(), first)]);
    for bundle in [damaged, unknown, b"not a zip".to_vec()] {
        let home = Folder::new();
        release.bundle = bundle;
        release.newest.index["sha256"][BUNDLE] =
            format!("{:x}", Sha256::digest(&release.bundle)).into();
        assert!(run(&release, &home, "0.22.1", &Cell::new(0)).is_err());
        assert!(!home.0.join("store").exists());
    }
    // Not the file that the index names.
    release.bundle = good;
    let home = Folder::new();
    assert!(run(&release, &home, "0.22.1", &Cell::new(0)).is_err());
}

#[test]
fn a_compressed_entry_is_refused() {
    // The method is in both headers of an entry: 8 is deflate.
    let mut bytes = zip(&[("a.kspkg".to_owned(), b"x".to_vec())]);
    let central = bytes
        .windows(4)
        .position(|four| four == b"PK\x01\x02")
        .unwrap();
    bytes[central + 10] = 8;
    bytes[8] = 8;
    let refused = unpack(&bytes).unwrap_err();
    assert!(refused["message"].as_str().unwrap().contains("compressed"));
}

/// The index of `release` signed, as an installed catalogue has it.
fn install(folder: &Folder, release: &Release) {
    let mut index = release.newest.index.clone();
    index["schemaVersion"] = 1.into();
    index["registry"] = "orimovo/kscript-libraries".into();
    index["channel"] = "prerelease".into();
    let text = index.to_string();
    fs::write(folder.0.join(super::super::INDEX), &text).unwrap();
    let signature = signer().sign(text.as_bytes()).to_bytes();
    fs::write(folder.0.join(super::super::SIGNATURE), signature).unwrap();
}

#[test]
fn a_setup_fills_the_store_from_its_bundle_once_and_refuses_another() {
    let (folder, home) = (Folder::new(), Folder::new());
    let release = release(&folder, json!([]), &[1, 2]);
    install(&folder, &release);
    let file = folder.0.join("bundle");
    fs::write(&file, &release.bundle).unwrap();
    let store = Store::at(None, &home.0).unwrap();
    let fill = |file: &std::path::Path| {
        super::super::fill::fill(&folder.0, file, &store, &key(), "0.22.1")
    };

    let mut other = release.bundle.clone();
    other.push(0);
    fs::write(folder.0.join("other"), other).unwrap();
    let error = fill(&folder.0.join("other")).unwrap_err();
    assert_eq!(error["code"], "KS_CATALOG_SIGNATURE", "{error}");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&file, folder.0.join("link")).unwrap();
        fill(&folder.0.join("link")).unwrap_err();
    }
    assert!(!home.0.join("store").exists());

    assert_eq!(fill(&file).unwrap(), "Put 2 libraries in the store");
    assert_eq!(fill(&file).unwrap(), "The store has the libraries");
}
