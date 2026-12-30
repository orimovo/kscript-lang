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

/// One line that a terminal can show as it is.
fn line(text: &str) -> Option<String> {
    let plain = !text.is_empty()
        && text.len() <= 500
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        });
    plain.then(|| text.to_owned())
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
                        reason: line(entry["reason"].as_str()?)?,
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
        e["help"] = json!(format!("Run: kscript lib update {}", loaded.name));
        Some(e)
    }
}

impl Version {
    /// A right that this compiler does not know spoils the list, as in the
    /// list of one version of each library.
    fn read(entry: &Value) -> Option<Self> {
        let mut rights = vec![];
        for right in entry["rights"].as_array()? {
            rights.push(*RIGHTS.iter().find(|known| right == **known)?);
        }
        let reason = match entry.get("reason") {
            None => None,
            Some(reason) => Some(line(reason.as_str()?)?),
        };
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
