//! Put the libraries of the installed catalogue into the store, from the bundle
//! that the installer hands over. Nothing is fetched, and the bundle is checked
//! against the installed signed index as `kscript update` checks a newer one.
use super::{Taken, held, take};
use crate::{Result, store::Store};
use std::path::Path;

/// The most bytes of a bundle that is read.
pub(crate) const MOST: u64 = 32 << 20;

fn refused(why: &str) -> serde_json::Value {
    crate::diagnostic(
        "KS_CATALOG_SIGNATURE",
        &format!("The libraries of this release are not taken: {why}"),
    )
}

/// `folder` holds the installed catalogue. What it says to the person.
pub(crate) fn fill(
    folder: &Path,
    bundle: &[u8],
    store: &Store,
    key: &str,
    compiler: &str,
) -> Result<String> {
    let installed = held(folder, key)
        .ok_or_else(|| refused("the installed catalogue has no index that the publisher signed"))?;
    let taken = take(
        &installed,
        store,
        key,
        compiler,
        &|_, limit| match bundle.len() as u64 <= limit {
            true => Ok(bundle.to_vec()),
            false => Err(refused("the bundle is too large")),
        },
    )
    .map_err(|mut e| {
        // `take` speaks of the newest release, which this is not.
        if let Some(message) = e["message"].as_str() {
            e["message"] = message.replace("the newest release", "this release").into();
        }
        e
    })?;
    Ok(match taken {
        Taken::Added(added) => format!("Put {added} libraries in the store"),
        Taken::Current => "The store has the libraries".to_owned(),
        Taken::Unlisted => "This catalogue lists no library versions".to_owned(),
        Taken::Missing(added, missing) => format!(
            "Put {added} libraries in the store. It lacks: {}",
            missing.join(", ")
        ),
        Taken::Needs(range) => format!("The libraries need KScript {range}"),
    })
}
