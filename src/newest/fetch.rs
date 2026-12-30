//! Get the newest release and put it in place: all of it, or nothing.
use super::{INDEX, INDEX_LIMIT, LISTS, Newest, SIGNATURE, best, held, kept, kept_in};
use crate::{Result, catalogue};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime},
};

/// Names the newest catalogue release: the signature of its index as hex, a
/// line feed, the index.
const NEWEST: &str = "https://raw.githubusercontent.com/orimovo/kscript-libraries/refs/heads/release/newest/kscript-newest-v1";
const RELEASES: &str = "https://github.com/orimovo/kscript-libraries/releases/download";

fn foreign() -> serde_json::Value {
    crate::diagnostic(
        "KS_CATALOG_SIGNATURE",
        "What names the newest release is not signed by the publisher. Nothing changed",
    )
}

fn unwritten(folder: &Path, error: &std::io::Error) -> serde_json::Value {
    crate::diagnostic(
        "KS_UPDATE_WRITE",
        &format!("Cannot write {}: {}", folder.display(), error.kind()),
    )
}

/// The signature and the index of the file that names the newest release.
fn parts(file: &[u8]) -> Option<([u8; 64], &[u8])> {
    let (hex, index) = file.split_at_checked(129)?;
    let hex = std::str::from_utf8(hex.strip_suffix(b"\n")?).ok()?;
    if !hex.is_ascii() {
        return None;
    }
    let mut signature = [0; 64];
    for (i, byte) in signature.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some((signature, index))
}

/// Whether every list that the index names is there and whole.
fn whole(newest: &Newest) -> bool {
    LISTS.iter().all(|(name, _)| newest.list(name).is_ok())
}

fn write(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(folder.join(name))?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Folders that a stopped run left, and all releases but the newest two: a
/// command that runs now can still read the one before.
fn tidy(home: &Path) {
    let mut releases = kept(home);
    releases.sort_unstable_by_key(|(number, _)| std::cmp::Reverse(*number));
    for (_, folder) in releases.into_iter().skip(2) {
        let _ = fs::remove_dir_all(folder);
    }
    let day = Duration::from_secs(24 * 60 * 60);
    for entry in fs::read_dir(kept_in(home)).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| {
            SystemTime::now()
                .duration_since(at)
                .is_ok_and(|age| age > day)
        });
        if old && entry.file_name().to_string_lossy().starts_with('.') {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Holds when it moved. False leaves this computer as it was: what is offered
/// is not newer than what it has. `source` gets at most that many bytes of a
/// URL.
pub(crate) fn fetch(
    home: &Path,
    installed: Option<&Path>,
    key: Option<&str>,
    minimum: Option<&str>,
    source: &dyn Fn(&str, u64) -> Result<Vec<u8>>,
) -> Result<bool> {
    let key = key.ok_or_else(foreign)?;
    let file = source(NEWEST, 129 + INDEX_LIMIT)?;
    let (signature, index) = parts(&file).ok_or_else(foreign)?;
    if index.len() as u64 > INDEX_LIMIT {
        return Err(foreign());
    }
    let data = catalogue::signed_index(index, &signature, key).map_err(|_| foreign())?;
    let tag = data["tag"].as_str().ok_or_else(foreign)?;
    let number = catalogue::tag_number(tag).ok_or_else(foreign)?;
    if minimum
        .and_then(catalogue::tag_number)
        .is_some_and(|least| number < least)
    {
        return Ok(false);
    }
    let (current, _) = best(Some(home), installed, key, minimum);
    if current.is_some_and(|c| c.number > number || c.number == number && whole(&c)) {
        return Ok(false);
    }
    let registry = kept_in(home);
    fs::create_dir_all(&registry).map_err(|e| unwritten(&registry, &e))?;
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let own = format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let aside = registry.join(format!(".new-{own}"));
    let target = registry.join(format!("{}.{}", number.0, number.1));
    let made = (|| {
        fs::create_dir(&aside).map_err(|e| unwritten(&aside, &e))?;
        for (name, limit) in LISTS {
            let named = &data["sha256"][name];
            if named.is_null() {
                continue;
            }
            let bytes = source(&format!("{RELEASES}/{tag}/{name}"), limit)?;
            if *named != format!("{:x}", Sha256::digest(&bytes)) {
                return Err(foreign());
            }
            write(&aside, name, &bytes).map_err(|e| unwritten(&aside, &e))?;
        }
        write(&aside, SIGNATURE, &signature)
            .and_then(|()| write(&aside, INDEX, index))
            .map_err(|e| unwritten(&aside, &e))?;
        if fs::rename(&aside, &target).is_ok() {
            return Ok(());
        }
        // Another update was first, or what is there is damaged.
        if held(&target, key).is_some_and(|there| there.number == number && whole(&there)) {
            return Ok(());
        }
        let old = registry.join(format!(".old-{own}"));
        fs::rename(&target, &old)
            .and_then(|()| fs::rename(&aside, &target))
            .map_err(|e| unwritten(&target, &e))?;
        let _ = fs::remove_dir_all(old);
        Ok(())
    })();
    let _ = fs::remove_dir_all(&aside);
    made?;
    #[cfg(unix)]
    fs::File::open(&registry)
        .and_then(|folder| folder.sync_all())
        .map_err(|e| unwritten(&registry, &e))?;
    tidy(home);
    Ok(true)
}
