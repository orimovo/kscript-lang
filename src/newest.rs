//! The newest release index that this computer has accepted, and the lists
//! that it names. It is the installed catalogue's, or a newer one that a command
//! fetched into `registry/<run>.<attempt>` of KScript's folder. Every read
//! checks the publisher's signature again, and a folder holds every list that
//! its index names.
use crate::{Result, catalogue};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[cfg(all(feature = "host", feature = "ide"))]
mod download;
#[cfg(all(feature = "host", feature = "ide"))]
mod fetch;
#[cfg(all(feature = "host", feature = "ide"))]
mod fill;
#[cfg(all(feature = "host", feature = "ide"))]
mod take;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use download::get;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use fetch::{fetch, offered};
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use fill::{MOST as BUNDLE_MOST, fill};
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use take::{Taken, take};

#[cfg(feature = "host")]
mod program;
#[cfg(feature = "host")]
pub(crate) use program::program_release;

const INDEX: &str = "kscript-registry-v1.json";
const SIGNATURE: &str = "kscript-registry-v1.sig";
const INDEX_LIMIT: u64 = 16 << 10;
/// The lists of a release, each with the most that is read of it.
pub(crate) const LISTS: [(&str, u64); 4] = [
    ("kscript-packages-v1.json", 4 << 20),
    ("kscript-withdrawn-v1.json", 256 << 10),
    ("kscript-rights-v2.json", 256 << 10),
    ("kscript-rights-v1.json", 256 << 10),
];

/// An accepted index and the folder that holds its lists.
pub(crate) struct Newest {
    number: (u64, u64),
    index: Value,
    folder: PathBuf,
}

fn damaged() -> Value {
    crate::diagnostic(
        "KS_CATALOG_SIGNATURE",
        "The signed library lists on this computer are damaged: run kscript update",
    )
}

/// A regular file of at most `most` bytes, and no link.
fn read(path: &Path, most: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > most {
        return None;
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(most + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= most).then_some(bytes)
}

/// The index of a folder, when the publisher signed it.
fn held(folder: &Path, key: &str) -> Option<Newest> {
    let index = read(&folder.join(INDEX), INDEX_LIMIT)?;
    let signature = read(&folder.join(SIGNATURE), 64)?;
    let index = catalogue::signed_index(&index, &signature, key).ok()?;
    Some(Newest {
        number: catalogue::tag_number(index["tag"].as_str()?)?,
        index,
        folder: folder.to_owned(),
    })
}

/// Where the fetched releases are kept.
fn kept_in(home: &Path) -> PathBuf {
    home.join("registry")
}

/// The number of the release that a kept folder says it holds. A folder that a
/// replacement moved aside and did not remove counts too: it says that there
/// was a release.
fn named(name: &str) -> Option<(u64, u64)> {
    let number = match name.strip_prefix(".old-") {
        Some(moved) => moved.split_once('~')?.0,
        None => name,
    };
    catalogue::tag_number(&format!("catalog/{number}"))
}

/// The kept folders, each with the number that its name says.
fn kept(home: &Path) -> Vec<((u64, u64), PathBuf)> {
    let Ok(entries) = fs::read_dir(kept_in(home)) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let number = named(entry.file_name().to_str()?)?;
            Some((number, entry.path()))
        })
        .collect()
}

/// The highest release that verifies, and the highest kept number above it that
/// does not.
fn best(
    home: Option<&Path>,
    installed: Option<&Path>,
    key: &str,
    minimum: Option<&str>,
) -> (Option<Newest>, Option<(u64, u64)>) {
    let least = minimum.and_then(catalogue::tag_number);
    let allowed = |newest: &Newest| least.is_none_or(|least| newest.number >= least);
    let mut best = installed
        .and_then(|folder| held(folder, key))
        .filter(allowed);
    let mut broken: Option<(u64, u64)> = None;
    for (number, folder) in home.map(kept).unwrap_or_default() {
        match held(&folder, key).filter(|newest| newest.number == number) {
            Some(newest) => {
                let better = |b: &Newest| {
                    newest.number > b.number || newest.number == b.number && !b.whole()
                };
                if allowed(&newest) && best.as_ref().is_none_or(better) {
                    best = Some(newest);
                }
            }
            None => broken = broken.max(Some(number)),
        }
    }
    let broken = broken.filter(|number| best.as_ref().is_none_or(|b| *number > b.number));
    (best, broken)
}

impl Newest {
    /// The highest accepted release, without any network. `installed` is the
    /// folder of the installed catalogue. None without a publisher key, or
    /// when nothing verifies. An error when a kept release above all others is
    /// damaged: it could name a withdrawal that must not be passed over.
    pub(crate) fn accepted(
        home: Option<&Path>,
        installed: Option<&Path>,
        key: Option<&str>,
        minimum: Option<&str>,
    ) -> Result<Option<Self>> {
        let Some(key) = key else {
            return Ok(None);
        };
        match best(home, installed, key, minimum) {
            (_, Some(_)) => Err(damaged()),
            (newest, None) => Ok(newest),
        }
    }

    /// Whether every list that the index names is there.
    fn whole(&self) -> bool {
        LISTS.iter().all(|(name, _)| self.list(name).is_ok())
    }

    pub(crate) fn tag(&self) -> &str {
        self.index["tag"].as_str().unwrap_or_default()
    }

    pub(crate) fn index(&self) -> &Value {
        &self.index
    }

    /// The bytes of a list, checked against the index. None when the index does
    /// not name it, and an error when it does and the file is missing or wrong.
    pub(crate) fn list(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let limit = LISTS.iter().find(|(known, _)| *known == name);
        let Some((_, limit)) = limit else {
            return Ok(None);
        };
        let named = &self.index["sha256"][name];
        if named.is_null() {
            return Ok(None);
        }
        read(&self.folder.join(name), *limit)
            .filter(|bytes| *named == format!("{:x}", Sha256::digest(bytes)))
            .map(Some)
            .ok_or_else(damaged)
    }
}

#[cfg(test)]
#[path = "newest_tests.rs"]
mod tests;
