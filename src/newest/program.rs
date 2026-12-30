//! `kscript-services` of a fetched release. It is added to the release's folder
//! after its lists, which never wait for it, and it is never run from there:
//! the caller runs a private copy of the bytes that it was given.
use super::Newest;
use crate::{Result, version::Version};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

/// The most that a `kscript-services` can be.
const LIMIT: u64 = 64 << 20;
const PACKAGES: &str = "kscript-packages-v1.json";

fn another(path: &Path) -> Value {
    crate::diagnostic(
        "KS_LOCAL_SERVICE",
        &format!(
            "{} is not the program that the signed index of its release names: run kscript update",
            path.display()
        ),
    )
}

/// Where `kscript-services` comes from when not from beside `kscript`.
#[derive(Default)]
pub(crate) struct Choice {
    /// The highest fetched release that this `kscript` is in the range of and
    /// that has its program here. None when the installed one counts.
    pub(crate) release: Option<Newest>,
    /// A higher release that fits and lacks its program.
    pub(crate) missing: Option<String>,
}

/// Every release that verifies and is not below the minimum, the highest first.
fn every(home: &Path, installed: Option<&Path>, key: &str, minimum: Option<&str>) -> Vec<Newest> {
    let least = minimum.and_then(crate::catalogue::tag_number);
    let kept = super::kept(home)
        .into_iter()
        .filter_map(|(number, folder)| {
            super::held(&folder, key).filter(|release| release.number == number)
        });
    let mut all: Vec<_> = installed
        .and_then(|folder| super::held(folder, key))
        .into_iter()
        .chain(kept)
        .filter(|release| least.is_none_or(|least| release.number >= least))
        .collect();
    // Stable, so of two folders of one release the installed one stays first.
    all.sort_by_key(|release| std::cmp::Reverse(release.number));
    all
}

/// Never older than the installed release: that is the newest after an update
/// of KScript. One release that lacks the program, as a fetch of the lists
/// alone leaves it, does not send a start back to an older one.
pub(super) fn choose(
    home: &Path,
    installed: Option<&Path>,
    key: &str,
    minimum: Option<&str>,
    compiler: &str,
    asset: &str,
) -> Result<Choice> {
    // A damaged release above all others is an error here too.
    Newest::accepted(Some(home), installed, Some(key), minimum)?;
    let mut choice = Choice::default();
    for release in every(home, installed, key, minimum) {
        if !release.fetched(installed) {
            break;
        }
        if release.named(asset).is_none() || !release.tested_with(compiler)? {
            continue;
        }
        if release.folder.join(asset).symlink_metadata().is_ok() {
            choice.release = Some(release);
            break;
        }
        choice
            .missing
            .get_or_insert_with(|| release.tag().to_owned());
    }
    Ok(choice)
}

/// What this computer takes for `asset`, the program of its own system.
pub(crate) fn program_release(asset: &str) -> Result<Choice> {
    let Some(key) = crate::catalogue::PUBLISHER else {
        return Ok(Choice::default());
    };
    let installed = crate::catalogue::Catalogue::place()
        .ok()
        .and_then(|path| path.parent().map(std::path::PathBuf::from));
    let Ok(home) = crate::global_root() else {
        return Ok(Choice::default());
    };
    choose(
        &home,
        installed.as_deref(),
        key,
        crate::rights::MINIMUM,
        env!("CARGO_PKG_VERSION"),
        asset,
    )
}

impl Newest {
    /// Whether this release was fetched: else it is the installed one.
    pub(crate) fn fetched(&self, installed: Option<&Path>) -> bool {
        installed != Some(self.folder.as_path())
    }

    /// Whether `compiler` is in the range that this release was tested with. A
    /// release that names none is for no compiler.
    pub(crate) fn tested_with(&self, compiler: &str) -> Result<bool> {
        let list = self.list(PACKAGES)?;
        let range = list
            .and_then(|list| serde_json::from_slice::<Value>(&list).ok())
            .and_then(|list| list["kscript"].as_str().map(str::to_owned));
        let fits = range.and_then(|range| {
            Version::parse(compiler)
                .and_then(|version| version.satisfies(&range))
                .ok()
        });
        Ok(fits == Some(true))
    }

    /// The digest that the index names for `asset`.
    pub(crate) fn named(&self, asset: &str) -> Option<&str> {
        self.index["sha256"][asset].as_str()
    }

    /// The bytes of `asset`, checked against the index. None when it is not
    /// here, and an error when something else is in its place: that is never a
    /// reason to use an older one.
    pub(crate) fn program(&self, asset: &str) -> Result<Option<Vec<u8>>> {
        let Some(named) = self.named(asset) else {
            return Ok(None);
        };
        let path = self.folder.join(asset);
        if matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            return Ok(None);
        }
        super::read(&path, LIMIT)
            .filter(|bytes| named == format!("{:x}", Sha256::digest(bytes)))
            .map(Some)
            .ok_or_else(|| another(&path))
    }

    /// Puts `asset` into the folder of this release: a file of its own, then
    /// one rename. Holds when it was downloaded.
    #[cfg(all(feature = "host", feature = "ide"))]
    pub(crate) fn add_program(
        &self,
        asset: &str,
        source: &dyn Fn(&str, u64) -> Result<Vec<u8>>,
    ) -> Result<bool> {
        use std::{fs, io::Write};
        let Some(named) = self.named(asset) else {
            return Ok(false);
        };
        if matches!(self.program(asset), Ok(Some(_))) {
            return Ok(false);
        }
        let url = format!(
            "https://github.com/orimovo/kscript-libraries/releases/download/{}/{asset}",
            self.tag()
        );
        let bytes = source(&url, LIMIT)?;
        if named != format!("{:x}", Sha256::digest(&bytes)) {
            return Err(crate::diagnostic(
                "KS_CATALOG_SIGNATURE",
                &format!("The downloaded {asset} does not match the signed index"),
            ));
        }
        let target = self.folder.join(asset);
        let aside = self
            .folder
            .join(format!(".new-{asset}-{}", std::process::id()));
        let written = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&aside)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&aside, &target)
        })();
        let _ = fs::remove_file(&aside);
        written.map_err(|error| {
            crate::diagnostic(
                "KS_UPDATE_WRITE",
                &format!("Cannot write {}: {}", target.display(), error.kind()),
            )
        })?;
        Ok(true)
    }
}
