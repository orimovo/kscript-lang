//! The signed list of the rights that the first-party libraries have without a
//! line in kscript.json. A package gets them only for the bytes that the list
//! names, and never more than [`CEILING`] allows its name. Without a list that
//! the publisher of this build signed, no package gets any.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

const FILE: &str = "kscript-rights-v1.json";
const INDEX: &str = "kscript-registry-v1.json";
const SIGNATURE: &str = "kscript-registry-v1.sig";

/// The oldest catalogue whose list is taken, so that an older signed list is
/// no way back: the first release of the libraries with a signed list. Raise it
/// whenever a release of the list takes a right from a package.
pub(crate) const MINIMUM: Option<&str> = Some("catalog/1356.1");

pub(crate) const RIGHTS: [&str; 5] = ["edit", "handlers", "listen", "service", "write"];

/// The most that a list can give each package.
const CEILING: [(&str, &[&str]); 24] = [
    ("ai", &["service"]),
    ("auth", &["service"]),
    ("bucket", &["edit", "handlers", "service", "write"]),
    ("client", &["edit", "handlers", "service", "write"]),
    ("console", &["handlers"]),
    ("crypto", &["service"]),
    ("database", &["handlers", "service"]),
    ("event", &["service"]),
    ("job", &["handlers", "service"]),
    ("mail", &["service"]),
    ("oidc", &["service"]),
    ("oidc-provider", &["service"]),
    ("orm", &["service"]),
    ("queue", &["handlers", "service"]),
    ("redis", &["service"]),
    ("report", &["service"]),
    ("rooms", &["listen", "service"]),
    ("routes", &["listen"]),
    ("schedule", &["handlers", "service"]),
    ("search-server", &["service"]),
    ("session", &["listen", "service"]),
    ("shared", &["service"]),
    ("sql", &["service"]),
    ("worker", &["service"]),
];

/// What the list says of one package.
pub(crate) struct Entry {
    version: String,
    /// The digest of each file, by its path in the package.
    files: BTreeMap<String, String>,
    /// Already held to the ceiling.
    rights: Vec<&'static str>,
}

pub(crate) type List = BTreeMap<String, Entry>;

/// The bytes of a package as the compiler read them.
pub(crate) struct Loaded<'a> {
    pub(crate) name: &'a str,
    pub(crate) version: &'a str,
    pub(crate) manifest: &'a str,
    pub(crate) entry: &'a str,
    /// The digest of each part, by its file name.
    pub(crate) parts: BTreeMap<String, String>,
}

/// The rights that the list gives these bytes.
pub(crate) fn given<'a>(list: &'a List, loaded: &Loaded) -> &'a [&'static str] {
    let Some(entry) = list.get(loaded.name) else {
        return &[];
    };
    let is = |path: &str, digest: &str| entry.files.get(path).is_some_and(|held| held == digest);
    let mut parts = entry.files.iter();
    let same = entry.version == loaded.version
        && is("kscript.json", loaded.manifest)
        && is("src/index.kscript", loaded.entry)
        && entry.files.len() == 2 + loaded.parts.len()
        && parts.all(|(path, digest)| {
            let name = path.rsplit('/').next().unwrap_or(path);
            matches!(path.as_str(), "kscript.json" | "src/index.kscript")
                || loaded.parts.get(name) == Some(digest)
        });
    if same { &entry.rights } else { &[] }
}

/// Those of `rights` that a list can give this package at all.
pub(crate) fn held_to_ceiling(name: &str, rights: &[&'static str]) -> Vec<&'static str> {
    let slug = name.strip_prefix("kscript/").unwrap_or_default();
    let ceiling = CEILING.iter().find(|(held, _)| *held == slug);
    let ceiling = ceiling.map_or(&[][..], |(_, rights)| *rights);
    let given = rights.iter().filter(|right| ceiling.contains(*right));
    given.copied().collect()
}

/// The list, when the index that names it is signed with `key`. With a
/// catalogue at hand it has to be the one of the same index.
pub(crate) fn check(
    index: &[u8],
    signature: &[u8],
    list: &[u8],
    catalogue: Option<&[u8]>,
    key: &str,
    minimum: Option<&str>,
) -> Option<List> {
    let index = match catalogue {
        Some(bytes) => {
            crate::catalogue::verify_signed(bytes, index, signature, key).ok()?;
            serde_json::from_slice(index).ok()?
        }
        None => crate::catalogue::signed_index(index, signature, key).ok()?,
    };
    if index["sha256"][FILE] != format!("{:x}", Sha256::digest(list)) {
        return None;
    }
    let number = crate::catalogue::tag_number;
    let tag = number(index["tag"].as_str()?)?;
    if minimum.is_some_and(|least| number(least).is_none_or(|least| tag < least)) {
        return None;
    }
    let data: Value = serde_json::from_slice(list).ok()?;
    if data["schemaVersion"] != 1 || data["tag"] != index["tag"] {
        return None;
    }
    data["packages"]
        .as_object()?
        .iter()
        .map(|(name, entry)| Some((name.clone(), entry_of(name, entry)?)))
        .collect()
}

/// One entry. A right that this compiler does not know spoils the list.
fn entry_of(name: &str, entry: &Value) -> Option<Entry> {
    let slug = name.strip_prefix("kscript/")?;
    let ceiling = CEILING.iter().find(|(held, _)| *held == slug);
    let ceiling = ceiling.map_or(&[][..], |(_, rights)| *rights);
    let mut rights = Vec::new();
    for right in entry["rights"].as_array()? {
        let right = *RIGHTS.iter().find(|known| right == **known)?;
        if ceiling.contains(&right) && !rights.contains(&right) {
            rights.push(right);
        }
    }
    rights.sort_unstable();
    let files = entry["files"].as_object()?.iter();
    let files = files.map(|(path, digest)| Some((path.clone(), digest.as_str()?.to_owned())));
    Some(Entry {
        version: entry["version"].as_str()?.to_owned(),
        files: files.collect::<Option<_>>()?,
        rights,
    })
}

/// A file beside the others: no link, and not larger than it can be.
fn read(path: &Path, most: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    (meta.is_file() && (1..=most).contains(&meta.len())).then(|| fs::read(path).ok())?
}

/// The list that is installed, read once.
fn installed() -> Option<&'static List> {
    static LIST: OnceLock<Option<List>> = OnceLock::new();
    let load = || {
        let key = crate::catalogue::PUBLISHER?;
        // Beside the catalogue, or without one beside the program. One that
        // is there and cannot be read is no reason to pass it over.
        let path = crate::catalogue::Catalogue::path().ok()?;
        let (beside, catalogue) = match path.symlink_metadata() {
            Ok(_) => {
                let bytes = read(&path, crate::catalogue::LIMIT)?;
                (path, Some(bytes))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (std::env::current_exe().ok()?, None)
            }
            Err(_) => return None,
        };
        check(
            &read(&beside.with_file_name(INDEX), 16_384)?,
            &read(&beside.with_file_name(SIGNATURE), 64)?,
            &read(&beside.with_file_name(FILE), 262_144)?,
            catalogue.as_deref(),
            key,
            MINIMUM,
        )
    };
    LIST.get_or_init(load).as_ref()
}

/// A list of one package, as a signed one would give these bytes. It is kept
/// for the rest of the test run.
#[cfg(test)]
pub(crate) fn one(name: &str, files: &[(&str, &str)], rights: &[&'static str]) -> &'static List {
    let files = files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), crate::modules::digest(text)));
    let entry = Entry {
        version: "1.0.0".into(),
        files: files.collect(),
        rights: rights.to_vec(),
    };
    Box::leak(Box::new(List::from([(name.to_owned(), entry)])))
}

#[cfg(test)]
thread_local! {
    /// The list that a test of the compiler puts in the place of the installed one.
    pub(crate) static TESTED: std::cell::Cell<Option<&'static List>> =
        const { std::cell::Cell::new(None) };
}

/// Whether the list names this package in another version, which gets nothing.
pub(crate) fn other_version(name: &str, version: &str) -> bool {
    #[cfg(test)]
    let list = TESTED.get().or_else(installed);
    #[cfg(not(test))]
    let list = installed();
    list.and_then(|list| list.get(name))
        .is_some_and(|entry| entry.version != version)
}

/// The rights of these bytes in the list of this installation.
pub(crate) fn of(loaded: &Loaded) -> &'static [&'static str] {
    #[cfg(test)]
    if let Some(list) = TESTED.get() {
        return given(list, loaded);
    }
    installed().map_or(&[], |list| given(list, loaded))
}

#[cfg(test)]
mod tests;
