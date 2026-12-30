//! Put the newest version of every library of a release into the shared store,
//! from the release's bundle.
use super::Newest;
use crate::{
    Result,
    package_file::{self, FILE_LIMIT, Pin},
    store::{Entry, Store},
    version::Version,
};
use rawzip::{CompressionMethod, ZipArchive};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

const BUNDLE: &str = "kscript-bundle-v1.zip";
const PACKAGES: &str = "kscript-packages-v1.json";
const WITHDRAWN: &str = "kscript-withdrawn-v1.json";
const RELEASES: &str = "https://github.com/orimovo/kscript-libraries/releases/download";
const PACKED: u64 = 32 << 20;
const UNPACKED: u64 = 48 << 20;
const ENTRIES: usize = 512;

/// What became of the libraries of a release.
#[derive(Debug, PartialEq)]
pub(crate) enum Taken {
    /// The store holds them already.
    Current,
    /// The release is from before the lists of library versions.
    Unlisted,
    Added(usize),
    /// The release does not hold the newest version of each of these, as
    /// `name version`, so the store lacks them. The number is what was added.
    Missing(usize, Vec<String>),
    /// They were not tested with this compiler: the range that they were.
    Needs(String),
}

/// What the packages list says of one version.
struct Listed {
    name: String,
    version: String,
    digest: String,
    size: u64,
}

fn refused(why: &str) -> Value {
    crate::diagnostic(
        "KS_CATALOG_SIGNATURE",
        &format!("The libraries of the newest release are not taken: {why}"),
    )
}

fn entry(listed: &Listed) -> Entry<'_> {
    Entry {
        name: &listed.name,
        version: &listed.version,
        digest: &listed.digest,
    }
}

fn pin(listed: &Listed) -> Pin<'_> {
    Pin {
        name: &listed.name,
        version: &listed.version,
        digest: &listed.digest,
        size: listed.size,
    }
}

/// Every version of the list, by the name that its file has in the bundle.
fn listed(packages: &Value) -> Option<BTreeMap<String, Listed>> {
    let mut all = BTreeMap::new();
    for (name, versions) in packages["packages"].as_object()? {
        if !package_file::name_fits(name) {
            return None;
        }
        for (version, entry) in versions.as_object()? {
            let digest = entry["digest"].as_str()?;
            if !package_file::version_fits(version) || !package_file::digest_fits(digest) {
                return None;
            }
            all.insert(
                format!("{}-{version}.kspkg", name.replace('/', "-")),
                Listed {
                    name: name.clone(),
                    version: version.clone(),
                    digest: digest.to_owned(),
                    size: entry["size"].as_u64()?,
                },
            );
        }
    }
    Some(all)
}

/// The newest version of each name that is not withdrawn.
fn wanted<'a>(
    all: &'a BTreeMap<String, Listed>,
    withdrawn: &BTreeSet<(&str, &str)>,
) -> Vec<&'a Listed> {
    let mut newest: BTreeMap<&str, (Version, &Listed)> = BTreeMap::new();
    for listed in all.values() {
        if withdrawn.contains(&(listed.name.as_str(), listed.version.as_str())) {
            continue;
        }
        let Ok(version) = Version::parse(&listed.version) else {
            continue;
        };
        if newest
            .get(listed.name.as_str())
            .is_none_or(|(held, _)| version.compare(held).is_gt())
        {
            newest.insert(&listed.name, (version, listed));
        }
    }
    newest.into_values().map(|(_, listed)| listed).collect()
}

/// The entries of the bundle. They are stored as they are: there is nothing
/// here to decompress with.
fn unpack(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let broken = |_| refused("the bundle cannot be read");
    let archive = ZipArchive::from_slice(bytes).map_err(broken)?;
    let mut entries = archive.entries();
    let mut files = Vec::new();
    let mut total = 0;
    while let Some(entry) = entries.next_entry().map_err(broken)? {
        if files.len() == ENTRIES {
            return Err(refused("the bundle has too many entries"));
        }
        if entry.compression_method() != CompressionMethod::STORE {
            return Err(refused("the bundle is compressed"));
        }
        let name = std::str::from_utf8(entry.file_path().as_bytes())
            .map_err(|_| refused("an entry has no name"))?
            .to_owned();
        let local = archive.get_entry(entry.wayfinder()).map_err(broken)?;
        let mut data = Vec::new();
        local
            .verifying_reader(local.data())
            .take(FILE_LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| refused("an entry is damaged"))?;
        total += data.len() as u64;
        if data.len() > FILE_LIMIT || total > UNPACKED {
            return Err(refused("the bundle holds more than it can"));
        }
        files.push((name, data));
    }
    Ok(files)
}

/// Fills the store from the release that `newest` is, when `compiler` is in the
/// range that its libraries were tested with. Every package is checked before
/// the first is written. `source` gets at most that many bytes of a URL.
pub(crate) fn take(
    newest: &Newest,
    store: &Store,
    key: &str,
    compiler: &str,
    source: &dyn Fn(&str, u64) -> Result<Vec<u8>>,
) -> Result<Taken> {
    let Some(packages) = newest.list(PACKAGES)? else {
        return Ok(Taken::Unlisted);
    };
    let packages: Value =
        serde_json::from_slice(&packages).map_err(|_| refused("the list cannot be read"))?;
    let range = packages["kscript"]
        .as_str()
        .ok_or_else(|| refused("the list names no range"))?;
    let fits = Version::parse(compiler).and_then(|version| version.satisfies(range));
    if fits != Ok(true) {
        return Ok(Taken::Needs(range.to_owned()));
    }
    let all = listed(&packages).ok_or_else(|| refused("the list cannot be read"))?;
    let withdrawn = newest
        .list(WITHDRAWN)?
        .ok_or_else(|| refused("the release names no withdrawn list"))?;
    let withdrawn: Value =
        serde_json::from_slice(&withdrawn).map_err(|_| refused("the list cannot be read"))?;
    let withdrawn = withdrawn["withdrawn"]
        .as_array()
        .ok_or_else(|| refused("the list cannot be read"))?
        .iter()
        .map(|item| Some((item["name"].as_str()?, item["version"].as_str()?)))
        .collect::<Option<BTreeSet<_>>>()
        .ok_or_else(|| refused("the list cannot be read"))?;
    let held = |listed: &&Listed| matches!(store.package(pin(listed), Some(key)), Ok(Some(_)));
    let wanted = wanted(&all, &withdrawn);
    if wanted.iter().all(held) {
        return Ok(Taken::Current);
    }
    let missing = || -> Vec<String> {
        wanted
            .iter()
            .filter(|listed| !held(listed))
            .map(|listed| format!("{} {}", listed.name, listed.version))
            .collect()
    };
    let named = &newest.index()["sha256"][BUNDLE];
    if named.is_null() {
        return Ok(Taken::Missing(0, missing()));
    }
    let bytes = source(&format!("{RELEASES}/{}/{BUNDLE}", newest.tag()), PACKED)?;
    if *named != format!("{:x}", Sha256::digest(&bytes)) {
        return Err(refused("the bundle does not match the signed index"));
    }
    let vouched = |claim: &package_file::Claim, signature: &[u8; 64]| {
        package_file::signed_by(Some(key), claim, signature)
    };
    let mut checked = Vec::new();
    for (name, data) in unpack(&bytes)? {
        let listed = all
            .get(&name)
            .ok_or_else(|| refused("the bundle holds a file that the list does not name"))?;
        package_file::open(&data, pin(listed), &vouched)?;
        checked.push((listed, data));
    }
    let mut added = 0;
    for (listed, data) in checked {
        if held(&listed) {
            continue;
        }
        store.put(entry(listed), &data).map_err(|why| {
            crate::diagnostic(
                "KS_UPDATE_WRITE",
                &format!("Cannot write the library store: {why}"),
            )
        })?;
        added += 1;
    }
    let missing = missing();
    Ok(match (added, missing.is_empty()) {
        (_, false) => Taken::Missing(added, missing),
        (0, true) => Taken::Current,
        (_, true) => Taken::Added(added),
    })
}

#[cfg(test)]
#[path = "take_tests.rs"]
mod tests;
