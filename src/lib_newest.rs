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

/// Whether `lib add` writes lines without `path`: the lists name versions, and
/// the project keeps no `kscript/` library in a folder.
pub(super) fn without_path(app: &Package) -> bool {
    let published = crate::listed::published().ok().flatten();
    published.is_some_and(|published| published.packages["packages"].is_object())
        && !app.dependencies.iter().any(|(id, dep)| {
            let folders = [super::change::folder(id), super::change::slug(id)];
            id.starts_with("kscript/") && dep.path.as_ref().is_some_and(|at| folders.contains(at))
        })
}

/// What the list says of one version.
pub(super) fn of(id: &str, version: &str) -> Option<Offer> {
    let published = crate::listed::published().ok()??;
    let entry = &published.packages["packages"][id][version];
    Some(Offer {
        version: version.to_owned(),
        digest: entry["digest"].as_str()?.to_owned(),
        size: entry["size"].as_u64()?,
    })
}

/// The package of `offer` for a command that installs it, which downloads
/// nothing.
pub(super) fn installable(root: &Path, id: &str, offer: &Offer) -> Result<Release> {
    release(root, id, offer).map_err(|mut e| {
        if missed(&e) {
            e["help"] = json!(
                "Nothing was changed. Run kscript update, which puts the libraries of the newest release in the store, or kscript lib get for the lines that the project has, then run this again."
            );
        }
        e
    })
}

/// Fetches the newest lists, as `kscript update` does, where this command may
/// use the network, and answers which release the lists are of. Without the
/// fetch, one line says which are used.
pub(super) fn refresh() -> Result<Option<String>> {
    let fetched = library_copy::refresh_lists();
    let Some(published) = crate::listed::published()? else {
        return Ok(None);
    };
    // Without it every library would read as one that nobody publishes.
    if published.packages["packages"].is_null() {
        return Err(crate::diagnostic(
            "KS_CATALOG",
            "The list of library versions on this computer cannot be read: run kscript update",
        ));
    }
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
/// says it. After one that cannot be had, nothing more is asked of the network.
/// Anything else that stops it is an error of its own.
pub(super) fn gather(root: &Path, wanted: &[(String, Offer)]) -> Result<()> {
    let lines: Vec<_> = wanted
        .iter()
        .map(|(id, offer)| (id.as_str(), offer.stored(id)))
        .collect();
    let lines: Vec<_> = lines.iter().map(|(id, stored)| (*id, stored)).collect();
    if lines.is_empty() {
        return Ok(());
    }
    match library_copy::open(root, &lines) {
        Err(e) if missed(&e) => {
            #[cfg(feature = "ide")]
            library_copy::allow(false);
            Ok(())
        }
        opened => opened.map(drop),
    }
}

/// Whether the package is one that could not be had, and nothing worse.
pub(super) fn missed(e: &Value) -> bool {
    e["code"] == "KS_LIBRARY_MISSING"
}

/// Whether the publisher withdrew what the installed catalogue has.
pub(super) fn withdrawn(release: &Release) -> Result<bool> {
    let Some(published) = crate::listed::published()? else {
        return Ok(false);
    };
    let files = release.files()?.into_iter();
    let files = files.map(|(path, text)| (path.to_owned(), text.to_owned()));
    let digest = crate::package_file::digest(&files.collect());
    let loaded = crate::listed::Loaded {
        name: &release.id,
        version: release.version(),
        digest: &digest,
    };
    Ok(published.lists.refusal(loaded).is_some())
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
