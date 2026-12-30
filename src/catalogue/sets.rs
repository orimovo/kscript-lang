//! Library sets that `kscript update` puts beside an installation, in
//! `libraries/VERSION/N.M` below its root. One set holds the catalogue, its
//! signed index, the rights list, the editor extension and `kscript-services`
//! of one catalogue release, and every reader takes them from the same folder.
//! The set of the installer, in `bin`, is used while no set is newer.
use super::{FILE, INDEX, SIGNATURE, signed_index, tag_number};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// The folder below the installation root.
pub(crate) const FOLDER: &str = "libraries";
pub(crate) const EDITOR: &str = "kscript-ide.vsix";
pub(crate) const RIGHTS: &str = "kscript-rights-v1.json";

/// The name of `kscript-services` in a set and beside `kscript`.
pub(crate) fn services() -> String {
    format!("kscript-services{}", std::env::consts::EXE_SUFFIX)
}

/// The most that each file of a set can be.
pub(crate) fn limit(name: &str) -> u64 {
    match name {
        FILE => 4 << 20,
        INDEX => 16 << 10,
        SIGNATURE => 64,
        EDITOR => 128 << 10,
        RIGHTS => 256 << 10,
        _ => 128 << 20,
    }
}

/// A folder itself, never a link or a Windows junction to one: the metadata of
/// those is not that of a folder.
pub(crate) fn folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_dir())
}

/// A regular file within its limit, never through a link.
fn regular(path: &Path, most: u64) -> bool {
    path.symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && (1..=most).contains(&meta.len()))
}

pub(crate) fn read(dir: &Path, name: &str) -> Option<Vec<u8>> {
    let path = dir.join(name);
    if !regular(&path, limit(name)) {
        return None;
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(limit(name)).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The signed tag of the files in `dir`: that of its index.
pub(crate) fn tag(dir: &Path, key: &str) -> Option<(u64, u64)> {
    let index = signed_index(&read(dir, INDEX)?, &read(dir, SIGNATURE)?, key).ok()?;
    tag_number(index["tag"].as_str()?)
}

/// Whether every file of the set is there and as the publisher signed it.
/// `whole` also reads `kscript-services`, which is large. A start of `kscript`
/// does not, because the program is checked before each start of its own.
pub(crate) fn intact(dir: &Path, number: (u64, u64), key: &str, whole: bool) -> bool {
    let check = || {
        let index = signed_index(&read(dir, INDEX)?, &read(dir, SIGNATURE)?, key).ok()?;
        if tag_number(index["tag"].as_str()?)? != number {
            return None;
        }
        let files = &index["sha256"];
        let same = |name: &str, listed: &str| {
            let digest = |bytes: Vec<u8>| format!("{:x}", Sha256::digest(bytes));
            read(dir, name).is_some_and(|bytes| files[listed] == digest(bytes))
        };
        let program = services();
        let asset = services_asset();
        (folder(dir)
            && same(FILE, FILE)
            && same(EDITOR, EDITOR)
            && (files[RIGHTS].is_null() || same(RIGHTS, RIGHTS))
            && regular(&dir.join(&program), limit(&program))
            && (!whole || same(&program, &asset)))
        .then_some(())
    };
    check().is_some()
}

/// The name of `kscript-services` for this system in a catalogue release.
pub(crate) fn services_asset() -> String {
    let cpu = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let system = std::env::consts::OS;
    let end = std::env::consts::EXE_SUFFIX;
    format!("kscript-services-{system}-{cpu}{end}")
}

/// `N.M` of a folder name.
pub(crate) fn number(name: &str) -> Option<(u64, u64)> {
    tag_number(&format!("catalog/{name}"))
}

/// The sets of one release below `root`, newest first. Links and other file
/// types are no sets.
pub(crate) fn all(root: &Path, version: &str) -> Vec<((u64, u64), PathBuf)> {
    let libraries = root.join(FOLDER);
    let releases = libraries.join(version);
    if !folder(&libraries) || !folder(&releases) {
        return Vec::new();
    }
    let mut sets: Vec<_> = fs::read_dir(releases)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let number = number(entry.file_name().to_str()?)?;
            folder(&entry.path()).then(|| (number, entry.path()))
        })
        .collect();
    sets.sort_by_key(|set| std::cmp::Reverse(set.0));
    sets
}

/// Where the libraries of an installation are read from.
#[derive(Debug, PartialEq)]
pub(crate) struct Choice {
    pub dir: PathBuf,
    /// Newer sets that are damaged, which the person is told.
    pub damaged: Vec<(u64, u64)>,
}

/// The newest intact set that is newer than the one in `bin`, or `bin`.
pub(crate) fn choose(bin: &Path, version: &str, key: &str) -> Choice {
    let mut damaged = Vec::new();
    let root = bin.parent().unwrap_or(bin);
    let sets = all(root, version);
    let installed = if sets.is_empty() { None } else { tag(bin, key) };
    for (number, dir) in sets {
        if installed.is_some_and(|installed| number <= installed) {
            break;
        }
        if intact(&dir, number, key, false) {
            return Choice { dir, damaged };
        }
        damaged.push(number);
    }
    Choice {
        dir: bin.to_owned(),
        damaged,
    }
}

#[cfg(test)]
pub(crate) mod tests;
