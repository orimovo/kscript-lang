//! What the publisher says of each version of a first-party library: the
//! rights that its bytes have, and whether it is withdrawn. Both lists come
//! from one signed index, and they are read here from bytes that were checked
//! against it. See docs/security.md.
use crate::{Result, json::json, rights::RIGHTS};
use serde_json::Value;
use std::collections::BTreeMap;

/// A version of a library, and the digest of its files as they were loaded.
#[derive(Clone, Copy)]
pub(crate) struct Loaded<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub digest: &'a str,
}

struct Version {
    digest: String,
    rights: Vec<&'static str>,
    reason: Option<String>,
}

struct Withdrawn {
    name: String,
    version: String,
    digest: String,
    reason: String,
}

#[derive(Default)]
pub(crate) struct Lists {
    rights: BTreeMap<String, BTreeMap<String, Version>>,
    withdrawn: Vec<Withdrawn>,
}

fn unreadable() -> Value {
    crate::diagnostic(
        "KS_CATALOG",
        "A list of the publisher cannot be read, so no library of it is loaded",
    )
}

/// The reason as it is shown. One that a terminal cannot show as it is still
/// withdraws, so it gets a text of KScript's own.
fn shown(reason: Option<&Value>) -> String {
    let text = reason.and_then(Value::as_str).and_then(line);
    text.unwrap_or_else(|| "its reason cannot be shown here".to_owned())
}

/// One line that a terminal can show as it is.
fn line(text: &str) -> Option<String> {
    let plain = !text.is_empty()
        && text.len() <= 500
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        });
    plain.then(|| text.to_owned())
}

/// The lists of the newest release that this computer has accepted.
pub(crate) struct Published {
    /// The release that the lists are of.
    #[cfg_attr(not(feature = "ide"), allow(dead_code))]
    pub tag: String,
    pub lists: Lists,
    /// The release names rights by version. An older one has them for one
    /// version of each library only: see `rights`.
    pub by_version: bool,
    /// The release names the withdrawn versions, if there are none too. One
    /// that does not says nothing about them.
    pub withdrawals: bool,
    /// The packages list, read at its first use: only what shows versions
    /// needs it, and no run does.
    pub packages: Packages,
}

/// Null where there is no list, or it cannot be read.
pub(crate) type Packages = std::sync::LazyLock<Value, Box<dyn FnOnce() -> Value + Send>>;

#[cfg(test)]
thread_local! {
    /// The lists that a test puts in the place of the installed ones.
    pub(crate) static TESTED: std::cell::Cell<Option<&'static Published>> =
        const { std::cell::Cell::new(None) };
}

fn accepted() -> Result<Option<Published>> {
    let key = crate::catalogue::PUBLISHER;
    if key.is_none() {
        return Ok(None);
    }
    let installed = crate::catalogue::Catalogue::path().ok();
    let installed = installed.as_deref().and_then(std::path::Path::parent);
    let home = crate::global_root().ok();
    let minimum = crate::rights::MINIMUM;
    let newest = crate::newest::Newest::accepted(home.as_deref(), installed, key, minimum)?;
    newest.map(published_by).transpose()
}

/// What a release says. A damaged list of rights or withdrawals is an error,
/// and the packages list is not read here.
fn published_by(newest: crate::newest::Newest) -> Result<Published> {
    let rights = newest.list("kscript-rights-v2.json")?;
    let withdrawn = newest.list("kscript-withdrawn-v1.json")?;
    Ok(Published {
        tag: newest.tag().to_owned(),
        lists: Lists::read(rights.as_deref(), withdrawn.as_deref())?,
        by_version: rights.is_some(),
        withdrawals: withdrawn.is_some(),
        packages: Packages::new(Box::new(move || {
            let bytes = newest.list("kscript-packages-v1.json").ok().flatten();
            let data = bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok());
            data.unwrap_or(Value::Null)
        })),
    })
}

/// The newest version of a library in the packages list, which only what
/// shows versions reads: no run does.
pub(crate) fn newest_of(name: &str) -> Option<String> {
    newest_in(&published().ok()??.packages, name)
}

/// The highest version that the list has of `name`.
fn newest_in(data: &Value, name: &str) -> Option<String> {
    use crate::version::Version;
    let versions = data["packages"][name].as_object()?.keys();
    let read = versions.filter_map(|text| Version::parse(text).ok());
    let newest = read.reduce(|best, next| match next.compare(&best).is_gt() {
        true => next,
        false => best,
    });
    newest.map(|version| version.text)
}

/// Whether the signed packages list names exactly this: the second proof of a
/// package, which holds after the publisher's key has changed.
pub(crate) fn names(claim: &crate::package_file::Claim) -> bool {
    let Ok(Some(published)) = published() else {
        return false;
    };
    let pin = claim.pin;
    let entry = &published.packages["packages"][pin.name][pin.version];
    entry["digest"] == pin.digest && entry["size"] == pin.size && entry["file"] == claim.bytes
}

/// Asks for the newest signed lists and keeps them, before anything reads the
/// lists of this computer. Without network the ones it has stay.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn refresh(
    key: &str,
    home: &std::path::Path,
    get: &dyn Fn(&str, u64) -> Result<Vec<u8>>,
) -> bool {
    let installed = crate::catalogue::Catalogue::path().ok();
    let installed = installed.as_deref().and_then(std::path::Path::parent);
    let minimum = crate::rights::MINIMUM;
    let fetched = crate::newest::fetch(home, installed, Some(key), minimum, get);
    match fetched {
        Ok(_) => true,
        Err(e) => {
            let why = e["message"].as_str().unwrap_or_default();
            eprintln!("kscript: the newest library lists were not fetched: {why}");
            false
        }
    }
}

/// Nothing of the store runs while nobody can say what was withdrawn.
pub(crate) fn no_list() -> Value {
    let mut e = crate::diagnostic(
        "KS_CATALOG",
        "This computer has no list of withdrawn versions, so it loads no library without a path",
    );
    e["help"] = json!("Run, with a network: kscript lib get");
    // No command fetches anything without it, so that advice would not help.
    #[cfg(unix)]
    if !std::path::Path::new(crate::curl::UNIX).exists() {
        let help = "Downloads use /usr/bin/curl, which is not on this computer. Install curl, then run the command again";
        e["help"] = json!(help);
    }
    e
}

/// Whether this computer has no list of withdrawn versions, so that a command
/// that may download has to fetch the lists before `published` reads them. A
/// damaged list is not a missing one: it stops the command.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn lacking() -> bool {
    #[cfg(test)]
    if let Some(tested) = TESTED.get() {
        return !tested.withdrawals;
    }
    match accepted() {
        Ok(Some(published)) => !published.withdrawals,
        Ok(None) => true,
        Err(_) => false,
    }
}

/// The lists that count, read once. None without a publisher's key or release.
pub(crate) fn published() -> Result<Option<&'static Published>> {
    static LISTS: std::sync::OnceLock<Result<Option<Published>>> = std::sync::OnceLock::new();
    #[cfg(test)]
    if let Some(tested) = TESTED.get() {
        return Ok(Some(tested));
    }
    match LISTS.get_or_init(accepted) {
        Ok(lists) => Ok(lists.as_ref()),
        Err(e) => Err(e.clone()),
    }
}

impl Lists {
    /// `rights` is kscript-rights-v2.json and `withdrawn`
    /// kscript-withdrawn-v1.json, each where the index names it. A list that
    /// cannot be read is an error: nothing runs without what it says.
    pub(crate) fn read(rights: Option<&[u8]>, withdrawn: Option<&[u8]>) -> Result<Self> {
        let mut lists = Self::default();
        let data = |bytes: &[u8]| -> Result<Value> {
            let data: Value = serde_json::from_slice(bytes).map_err(|_| unreadable())?;
            match data["schemaVersion"] == 1 {
                true => Ok(data),
                false => Err(unreadable()),
            }
        };
        if let Some(bytes) = rights {
            let data = data(bytes)?;
            for (name, versions) in data["packages"].as_object().ok_or_else(unreadable)? {
                let mut read = BTreeMap::new();
                for (version, entry) in versions.as_object().ok_or_else(unreadable)? {
                    read.insert(
                        version.clone(),
                        Version::read(entry).ok_or_else(unreadable)?,
                    );
                }
                lists.rights.insert(name.clone(), read);
            }
        }
        if let Some(bytes) = withdrawn {
            let data = data(bytes)?;
            for entry in data["withdrawn"].as_array().ok_or_else(unreadable)? {
                let text = |key: &str| entry[key].as_str().map(str::to_owned);
                let read = || {
                    Some(Withdrawn {
                        name: text("name")?,
                        version: text("version")?,
                        digest: text("digest")?,
                        reason: shown(entry.get("reason")),
                    })
                };
                lists.withdrawn.push(read().ok_or_else(unreadable)?);
            }
        }
        Ok(lists)
    }

    fn entry(&self, loaded: Loaded) -> Option<&Version> {
        let version = self.rights.get(loaded.name)?.get(loaded.version)?;
        (version.digest == loaded.digest).then_some(version)
    }

    /// The listed rights of these bytes, held to `ceiling` by the caller. An
    /// unknown version or other bytes have none.
    pub(crate) fn rights(&self, loaded: Loaded) -> &[&'static str] {
        self.entry(loaded).map_or(&[], |version| &version.rights)
    }

    /// A line to show when these bytes are loaded from a folder although the
    /// publisher withdrew their name and version: the bytes are others, such
    /// as after other line ends, so nothing says that they are withdrawn.
    pub(crate) fn warning(&self, loaded: Loaded) -> Option<String> {
        if self.refusal(loaded).is_some() {
            return None;
        }
        let listed = self
            .withdrawn
            .iter()
            .find(|w| w.name == loaded.name && w.version == loaded.version);
        let entry = || self.rights.get(loaded.name)?.get(loaded.version);
        let reason = listed
            .map(|w| &w.reason)
            .or_else(|| entry()?.reason.as_ref())?;
        Some(format!(
            "kscript: this copy of {} {} has other bytes than the one that the publisher withdrew, so it is loaded. The reason given for that one: {reason}",
            loaded.name, loaded.version
        ))
    }

    /// Why these bytes must not run: the publisher withdrew them, or took
    /// their rights and said why. One message, with or without `--locked`.
    pub(crate) fn refusal(&self, loaded: Loaded) -> Option<Value> {
        let withdrawn = self.withdrawn.iter().find(|w| {
            w.name == loaded.name && w.version == loaded.version && w.digest == loaded.digest
        });
        let reason = withdrawn
            .map(|w| &w.reason)
            .or_else(|| self.entry(loaded)?.reason.as_ref())?;
        let mut e = crate::diagnostic(
            "KS_LIBRARY_WITHDRAWN",
            &format!(
                "The publisher withdrew {} {}: {reason}",
                loaded.name, loaded.version
            ),
        );
        e["package"] = json!(loaded.name);
        e["version"] = json!(loaded.version);
        e["reason"] = json!(reason);
        e["help"] = json!(format!(
            "Run: kscript lib update {}. Programs already built or deployed keep running this version until they are built again.",
            loaded.name
        ));
        Some(e)
    }
}

impl Version {
    /// A right that this compiler does not know is not given, and takes
    /// nothing from the rest of the list.
    fn read(entry: &Value) -> Option<Self> {
        let mut rights = vec![];
        for right in entry["rights"].as_array()? {
            let right = right.as_str()?;
            rights.extend(RIGHTS.iter().find(|known| right == **known));
        }
        let reason = entry.get("reason").map(|reason| shown(Some(reason)));
        // A version with a reason has lost what it had.
        if reason.is_some() {
            rights.clear();
        }
        Some(Self {
            digest: entry["digest"].as_str()?.to_owned(),
            rights,
            reason,
        })
    }
}

#[cfg(test)]
#[path = "listed_tests.rs"]
mod tests;
