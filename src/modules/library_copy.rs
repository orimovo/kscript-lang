//! A library line without `path`: its code is the project's copy of a package
//! of the store, `.kscript/libraries/<slug>/<version>/`. The copy is a cache
//! that a clone controls, so every load checks its bytes against the pin and
//! wants the publisher to vouch for them, and the compiler gets the bytes that
//! were checked. See docs/packages.md.
use super::*;
use crate::package_file::{self, Claim, Pin};
use crate::store::{Entry, Store, bytes};

const LIBRARIES: &str = ".kscript/libraries";
const SIGNATURE: &str = "signature";
/// The first line of a package file.
const HEAD: usize = 148;

/// What a line without `path` records.
#[derive(Clone)]
pub(super) struct Stored {
    /// Where its copy is, from the project. Not `Dependency::path`, so that
    /// nothing reads the files there without the check.
    pub folder: String,
    pub version: String,
    pub digest: String,
    pub size: u64,
}

/// The pin of a line without `path`, when this is one: complete, or an error.
pub(super) fn line(id: &str, pin: &Value) -> Option<Option<Stored>> {
    if pin.get("digest").is_none() && pin.get("size").is_none() {
        return None;
    }
    let text = |key: &str| pin[key].as_str().map(str::to_owned);
    let read = || {
        let version = text("version").filter(|v| package_file::version_fits(v))?;
        let size = pin["size"].as_u64();
        let size = size.filter(|size| (1..=package_file::FILE_LIMIT as u64).contains(size))?;
        let stored = Stored {
            folder: folder(id, &version),
            version,
            digest: text("digest").filter(|d| package_file::digest_fits(d))?,
            size,
        };
        (pin.as_object()?.len() == 3 && package_file::name_fits(id)).then_some(stored)
    };
    Some(read())
}

/// Where the copy of a version is, from the project.
pub(super) fn folder(id: &str, version: &str) -> String {
    format!("{LIBRARIES}/{}/{version}/files", id.replace('/', "-"))
}

type Texts = std::collections::BTreeMap<String, String>;

/// The publisher's key and the store, which a test replaces with its own.
struct Trust {
    key: String,
    store: Store,
}

#[cfg(test)]
pub(super) mod test_trust {
    use std::{cell::RefCell, path::PathBuf};
    thread_local! {
        pub static TRUST: RefCell<Option<(String, PathBuf)>> = const { RefCell::new(None) };
    }
}

fn trust() -> Result<Trust> {
    #[cfg(test)]
    if let Some((key, home)) = test_trust::TRUST.with_borrow(Clone::clone) {
        let store = Store::at(None, &home)?;
        return Ok(Trust { key, store });
    }
    let Some(key) = crate::catalogue::PUBLISHER else {
        let mut e = error(
            "KS_CATALOG_SIGNATURE",
            "This KScript was built without the publisher's key, so it takes no library without a path",
        );
        e["help"] = json!("Use a released KScript.");
        return Err(e);
    };
    let named = std::env::var_os(crate::store::VARIABLE);
    let store = Store::at(named, &crate::global_root()?)?;
    Ok(Trust {
        key: key.to_owned(),
        store,
    })
}

/// The files of the copy, when it holds nothing but plain files and folders
/// that hold some, and no more than `left` bytes. It stops as soon as there is
/// more, before anything is made of them.
fn walk(folder: &Path, below: &str, found: &mut Texts, left: &mut u64) -> Option<()> {
    if !regular(folder).ok()?.is_dir() {
        return None;
    }
    let mut entries = 0;
    for entry in fs::read_dir(folder).ok()? {
        entries += 1;
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        let path = entry.path();
        let kind = path.symlink_metadata().ok()?.file_type();
        let at = match below.is_empty() {
            true => name,
            false => format!("{below}/{name}"),
        };
        if kind.is_dir() && at.len() < 120 {
            walk(&path, &at, found, left)?;
        } else if kind.is_file() && found.len() < 256 {
            let data = bytes(&path, (*left).min(1024 * 1024) as usize)?;
            *left -= data.len() as u64;
            found.insert(at, String::from_utf8(data).ok()?);
        } else {
            return None;
        }
    }
    (entries > 0).then_some(())
}

/// The package file that the copy stands for: its signature line, and its
/// files in the one encoding.
fn rebuilt(base: &Path, id: &str, pin: &Stored) -> Option<(Vec<u8>, Texts)> {
    let mut file = bytes(&base.join(SIGNATURE), HEAD)?;
    let mut files = Texts::new();
    let mut left = pin.size;
    walk(&base.join("files"), "", &mut files, &mut left)?;
    file.extend_from_slice(package_file::encode(id, &pin.version, &files).as_bytes());
    Some((file, files))
}

/// Refuses a link, or a file, where a folder of the copy should be.
fn no_link(root: &Path, folder: &str) -> Result<()> {
    let mut at = root.to_owned();
    for part in folder.split('/') {
        at.push(part);
        match at.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            _ if regular(&at).is_ok_and(|meta| meta.is_dir()) => {}
            _ => return Err(denied()),
        }
    }
    Ok(())
}

/// A name beside the copy that nobody can have made in advance.
fn unused(parent: &Path, what: &str) -> PathBuf {
    use std::hash::{BuildHasher, Hasher};
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    parent.join(format!(".{what}-{random:016x}"))
}

/// A new file: what is there already, a link too, is not written to.
fn create(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    fs::File::create_new(path)?.write_all(data)
}

/// Writes the copy into a new folder beside its place, then moves it there.
/// Every folder and file of it is made here, or nothing is written. Only the
/// folder of this version is ever removed.
fn place(root: &Path, base: &Path, head: &[u8], files: &Texts) -> std::io::Result<()> {
    let parent = base.parent().unwrap_or(root);
    fs::create_dir_all(parent)?;
    // Fails where there is one already, which is left as it is.
    let _ = create(&root.join(LIBRARIES).join(".gitignore"), b"*\n");
    let (new, old) = (unused(parent, "new"), unused(parent, "old"));
    fs::create_dir(&new)?;
    let written = (|| {
        let inside = new.join("files");
        fs::create_dir(&inside)?;
        for (path, text) in files {
            let mut at = inside.clone();
            let mut parts = path.split('/').peekable();
            while let Some(part) = parts.next() {
                at.push(part);
                if parts.peek().is_some() && at.symlink_metadata().is_err() {
                    fs::create_dir(&at)?;
                }
            }
            create(&at, text.as_bytes())?;
        }
        create(&new.join(SIGNATURE), head)?;
        // Another run may move its own here first, which is as good.
        let moved = fs::rename(base, &old);
        fs::rename(&new, base).or_else(|e| match moved.is_ok() && base.is_dir() {
            true => Ok(()),
            false => Err(e),
        })
    })();
    for left in [new, old] {
        let _ = fs::remove_dir_all(left);
    }
    written
}

/// The first file in which two packages differ.
fn differs<'a>(held: &'a Texts, good: &'a Texts) -> Option<&'a str> {
    let all: BTreeSet<&str> = held.keys().chain(good.keys()).map(String::as_str).collect();
    all.into_iter()
        .find(|path| held.get(*path) != good.get(*path))
}

/// The line that says a copy was replaced. The file name is the project's, so
/// it is quoted and can neither end the line nor change how it is shown.
fn replaced(id: &str, changed: &str) -> String {
    format!(
        "kscript: replaced {id} in {LIBRARIES}, which differed from its pin at {}",
        quoted(changed)
    )
}

/// The checked files of one library, or nothing when neither the copy nor the
/// store holds what the line records.
fn one(root: &Path, id: &str, pin: &Stored, trust: &Trust) -> Result<Option<Texts>> {
    let at = folder(id, &pin.version);
    no_link(root, &at)?;
    let base = root.join(&at);
    let base = base.parent().ok_or_else(denied)?;
    let wanted = Pin {
        name: id,
        version: &pin.version,
        digest: &pin.digest,
        size: pin.size,
    };
    let vouched = |claim: &Claim, signature: &[u8; 64]| {
        package_file::signed_by(Some(&trust.key), claim, signature)
    };
    let held = rebuilt(base, id, pin);
    if let Some((file, _)) = &held
        && let Ok(files) = package_file::open(file, wanted, &vouched)
    {
        return Ok(Some(files.0));
    }
    let entry = Entry {
        name: id,
        version: &pin.version,
        digest: &pin.digest,
    };
    let Some(file) = trust.store.read(entry) else {
        return Ok(None);
    };
    let good = package_file::open(&file, wanted, &vouched)
        .map_err(|mut e| {
            e["package"] = json!(id);
            e["file"] = json!(trust.store.path(entry).to_string_lossy());
            e
        })?
        .0;
    let there = base.symlink_metadata().is_ok();
    // A checkout that cannot be written still runs, from the checked bytes.
    if place(root, base, &file[..HEAD], &good).is_ok() && there {
        let changed = held
            .as_ref()
            .and_then(|(_, held)| differs(held, &good))
            .unwrap_or(SIGNATURE);
        eprintln!("{}", replaced(id, changed));
    }
    Ok(Some(good))
}

/// Every file of every library of a line without `path`, by the place that it
/// has in the project. One error names all that are not there.
pub(super) fn open(root: &Path, lines: &[(&str, &Stored)]) -> Result<BTreeMap<PathBuf, String>> {
    let trust = trust()?;
    let mut texts = BTreeMap::new();
    let mut gone = vec![];
    for (id, pin) in lines {
        match one(root, id, pin, &trust)? {
            Some(files) => {
                let base = root.join(folder(id, &pin.version));
                texts.extend(
                    files
                        .into_iter()
                        .map(|(path, text)| (base.join(path), text)),
                );
            }
            None => gone.push(*id),
        }
    }
    if !gone.is_empty() {
        let mut e = error(
            "KS_LIBRARY_MISSING",
            "Libraries of this project are not on this computer",
        );
        e["packages"] = json!(gone);
        e["help"] = json!("Run, with a network: kscript lib get");
        return Err(e);
    }
    Ok(texts)
}

#[cfg(test)]
#[path = "library_copy_tests.rs"]
mod tests;
