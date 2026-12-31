//! Put the libraries of the installed catalogue into the store, from the bundle
//! that the installer put down. Nothing is fetched, and the bundle is checked
//! against the installed signed index as `kscript update` checks a newer one.
use super::{Taken, held, take};
use crate::{Result, store::Store};
use std::{fs, io::Read, path::Path};

const MOST: u64 = 32 << 20;

fn refused(why: &str) -> serde_json::Value {
    crate::diagnostic(
        "KS_CATALOG_SIGNATURE",
        &format!("The libraries of this release are not taken: {why}"),
    )
}

/// A plain file that only its owner writes, and the owner is that of
/// `installed`, which this user's setup wrote.
fn read(file: &Path, installed: &Path) -> Result<Vec<u8>> {
    let unfit = || refused("the bundle is not a file that this setup put there");
    let meta = fs::symlink_metadata(file).map_err(|_| unfit())?;
    if !meta.is_file() || meta.len() > MOST {
        return Err(unfit());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let owner = fs::symlink_metadata(installed).map_err(|_| unfit())?.uid();
        if meta.uid() != owner || meta.mode() & 0o022 != 0 {
            return Err(unfit());
        }
    }
    #[cfg(not(unix))]
    let _ = installed;
    let mut bytes = Vec::new();
    let file = fs::File::open(file).map_err(|_| unfit())?;
    file.take(MOST + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unfit())?;
    Ok(bytes)
}

/// `folder` holds the installed catalogue. What it says to the person.
pub(crate) fn fill(
    folder: &Path,
    bundle: &Path,
    store: &Store,
    key: &str,
    compiler: &str,
) -> Result<String> {
    let installed = held(folder, key)
        .ok_or_else(|| refused("the installed catalogue has no index that the publisher signed"))?;
    let bytes = read(bundle, folder)?;
    let taken = take(
        &installed,
        store,
        key,
        compiler,
        &|_, limit| match bytes.len() as u64 <= limit {
            true => Ok(bytes.clone()),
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
