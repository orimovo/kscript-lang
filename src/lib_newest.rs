//! What `lib update` takes from the newest signed list: the newest version of a
//! library that is not withdrawn, and its checked package from the store or the
//! network. Lines of both forms move by it.
use super::super::library_copy;
use super::install::Release;
use super::*;
use crate::version::Version;

/// A published version, as a line without `path` records it.
#[derive(Clone)]
pub(super) struct Offer {
    pub version: String,
    digest: String,
    size: u64,
}

impl Offer {
    pub(super) fn pin(&self) -> Value {
        json!({"version": self.version, "digest": self.digest, "size": self.size})
    }

    fn stored(&self, id: &str) -> library_copy::Stored {
        library_copy::Stored {
            folder: library_copy::folder(id, &self.version),
            version: self.version.clone(),
            digest: self.digest.clone(),
            size: self.size,
        }
    }
}

/// Fetches the newest lists, as `kscript update` does, where this command may
/// use the network, and answers which release the lists are of. Without the
/// fetch, one line says which are used.
pub(super) fn refresh() -> Result<Option<String>> {
    let fetched = library_copy::refresh_lists();
    let Some(published) = crate::listed::published()? else {
        return Ok(None);
    };
    if !fetched {
        eprintln!(
            "kscript: using the library lists of {}, the newest on this computer",
            published.tag
        );
    }
    Ok(Some(published.tag.clone()))
}

/// The newest version of `id` that the list has and that is not withdrawn.
pub(super) fn offered(id: &str) -> Option<Offer> {
    let published = crate::listed::published().ok()??;
    let versions = published.packages["packages"][id].as_object()?;
    let offers = versions.iter().filter_map(|(version, entry)| {
        let offer = Offer {
            version: version.clone(),
            digest: entry["digest"].as_str()?.to_owned(),
            size: entry["size"].as_u64()?,
        };
        let loaded = crate::listed::Loaded {
            name: id,
            version,
            digest: &offer.digest,
        };
        let parsed = Version::parse(version).ok()?;
        published
            .lists
            .refusal(loaded)
            .is_none()
            .then_some((parsed, offer))
    });
    let newest = offers.reduce(|best, next| match next.0.compare(&best.0).is_gt() {
        true => next,
        false => best,
    });
    newest.map(|(_, offer)| offer)
}

/// Whether the libraries of the list were tested with a range that has this
/// KScript.
pub(super) fn fits() -> bool {
    let published = crate::listed::published().ok().flatten();
    let range = published.and_then(|p| p.packages["kscript"].as_str());
    range.is_none_or(|range| crate::modules::compiler_meets(range).is_ok())
}

/// Brings every package of `wanted` into the store at once, so that one line
/// says it. After a failure nothing more is asked of the network.
pub(super) fn gather(root: &Path, wanted: &[(String, Offer)]) {
    let lines: Vec<_> = wanted
        .iter()
        .map(|(id, offer)| (id.as_str(), offer.stored(id)))
        .collect();
    let lines: Vec<_> = lines.iter().map(|(id, stored)| (*id, stored)).collect();
    if !lines.is_empty() && library_copy::open(root, &lines).is_err() {
        #[cfg(feature = "ide")]
        library_copy::allow(false);
    }
}

/// The package of an offer, checked as a load checks it.
pub(super) fn release(root: &Path, id: &str, offer: &Offer) -> Result<Release> {
    let stored = offer.stored(id);
    let files = library_copy::open(root, &[(id, &stored)])?;
    let base = root.join(&stored.folder);
    let text = |name: &str| {
        files
            .get(&base.join(name))
            .cloned()
            .ok_or_else(manifest_error)
    };
    let manifest = text(MANIFEST)?;
    let info: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
    let parts = part_names(&info)?
        .into_iter()
        .map(text)
        .collect::<Result<_>>()?;
    Ok(Release {
        id: id.to_owned(),
        source: text("src/index.kscript")?,
        manifest,
        parts,
        info,
    })
}
