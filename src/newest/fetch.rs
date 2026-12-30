//! Get the newest release and put it in place: all of it, or nothing.
use super::{INDEX, INDEX_LIMIT, LISTS, SIGNATURE, best, held, kept, kept_in};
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

fn write(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(folder.join(name))?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Folders that a stopped run left, and all releases but the newest two: a
/// command that runs now can still read the one before. Only a folder that
/// verifies is one of those two, and a damaged one above them stays: it may be a
/// release that is newer than what GitHub offers for now.
fn tidy(home: &Path, key: &str, fetched: (u64, u64)) {
    let (mut releases, others): (Vec<_>, Vec<_>) =
        kept(home).into_iter().partition(|(number, folder)| {
            held(folder, key)
                .is_some_and(|there| there.number == *number && !hidden(folder) && there.whole())
        });
    releases.sort_unstable_by_key(|(number, _)| std::cmp::Reverse(*number));
    // The one whose program a start takes stays too, however many releases
    // came after it without one.
    let runs = releases
        .iter()
        .map(|(_, folder)| folder.clone())
        .find(|folder| {
            holds_program(folder)
                && held(folder, key).is_some_and(|release| {
                    release.tested_with(env!("CARGO_PKG_VERSION")) == Ok(true)
                })
        });
    for (_, folder) in releases.into_iter().skip(2) {
        if runs.as_ref() != Some(&folder) {
            let _ = fs::remove_dir_all(folder);
        }
    }
    for (number, folder) in others {
        if number <= fetched {
            let _ = fs::remove_dir_all(folder);
        }
    }
    // What a stopped run was writing.
    let day = Duration::from_secs(24 * 60 * 60);
    for entry in fs::read_dir(kept_in(home)).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| {
            SystemTime::now()
                .duration_since(at)
                .is_ok_and(|age| age > day)
        });
        if old && entry.file_name().to_string_lossy().starts_with(".new-") {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn holds_program(folder: &Path) -> bool {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let name = entry.file_name();
            name.to_string_lossy().starts_with("kscript-services-")
        })
}

fn hidden(folder: &Path) -> bool {
    folder
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// A damaged folder above every release that verifies makes each read fail.
/// Say which, because only a person can tell that it is safe to remove.
fn unstuck(home: &Path, installed: Option<&Path>, key: &str, minimum: Option<&str>) -> Result<()> {
    let (_, broken) = best(Some(home), installed, key, minimum);
    let Some(number) = broken else {
        return Ok(());
    };
    let folder = kept(home)
        .into_iter()
        .find(|(held, _)| *held == number)
        .map(|(_, folder)| folder)
        .unwrap_or_else(|| kept_in(home));
    Err(crate::diagnostic(
        "KS_CATALOG_SIGNATURE",
        &format!(
            "{} is damaged and names a newer release than the one offered. Remove it, then run kscript update again",
            folder.display()
        ),
    ))
}

/// Moves what is at `target` to `old` and `aside` in its place, or leaves
/// `target` as it was.
pub(super) fn replace(aside: &Path, target: &Path, old: &Path) -> std::io::Result<()> {
    fs::rename(target, old)?;
    fs::rename(aside, target).inspect_err(|_| {
        let _ = fs::rename(old, target);
    })
}

/// The index that is offered as the newest, once its signature holds, with its
/// number.
struct Offer {
    data: serde_json::Value,
    number: (u64, u64),
    signature: [u8; 64],
    index: Vec<u8>,
}

fn offer(key: &str, source: &dyn Fn(&str, u64) -> Result<Vec<u8>>) -> Result<Offer> {
    let file = source(NEWEST, 129 + INDEX_LIMIT)?;
    let (signature, index) = parts(&file).ok_or_else(foreign)?;
    if index.len() as u64 > INDEX_LIMIT {
        return Err(foreign());
    }
    let data = catalogue::signed_index(index, &signature, key).map_err(|_| foreign())?;
    let number = data["tag"]
        .as_str()
        .and_then(catalogue::tag_number)
        .ok_or_else(foreign)?;
    Ok(Offer {
        data,
        number,
        signature,
        index: index.to_vec(),
    })
}

fn below(number: (u64, u64), minimum: Option<&str>) -> bool {
    minimum
        .and_then(catalogue::tag_number)
        .is_some_and(|least| number < least)
}

/// The tag that `fetch` would move to, or None. Nothing is written.
pub(crate) fn offered(
    home: &Path,
    installed: Option<&Path>,
    key: &str,
    minimum: Option<&str>,
    source: &dyn Fn(&str, u64) -> Result<Vec<u8>>,
) -> Result<Option<String>> {
    let offer = offer(key, source)?;
    let (current, _) = best(Some(home), installed, key, minimum);
    let newer =
        !below(offer.number, minimum) && current.is_none_or(|held| offer.number > held.number);
    Ok(newer
        .then(|| offer.data["tag"].as_str().map(str::to_owned))
        .flatten())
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
    let Offer {
        data,
        number,
        signature,
        index,
    } = offer(key, source)?;
    let tag = data["tag"].as_str().ok_or_else(foreign)?;
    if below(number, minimum) {
        return Ok(false);
    }
    let (current, _) = best(Some(home), installed, key, minimum);
    if current.is_some_and(|c| c.number > number || c.number == number && c.whole()) {
        unstuck(home, installed, key, minimum)?;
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
            .and_then(|()| write(&aside, INDEX, &index))
            .map_err(|e| unwritten(&aside, &e))?;
        if fs::rename(&aside, &target).is_ok() {
            return Ok(());
        }
        // Another update was first, or what is there is damaged.
        if held(&target, key).is_some_and(|there| there.number == number && there.whole()) {
            return Ok(());
        }
        let old = registry.join(format!(".old-{}.{}~{own}", number.0, number.1));
        replace(&aside, &target, &old).map_err(|e| unwritten(&target, &e))?;
        let _ = fs::remove_dir_all(old);
        Ok(())
    })();
    let _ = fs::remove_dir_all(&aside);
    made?;
    #[cfg(unix)]
    fs::File::open(&registry)
        .and_then(|folder| folder.sync_all())
        .map_err(|e| unwritten(&registry, &e))?;
    tidy(home, key, number);
    unstuck(home, installed, key, minimum)?;
    Ok(true)
}
