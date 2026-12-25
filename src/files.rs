// Static files under the --public grant, and files that the program chose under
// --read, shared by the VM and generated programs. The reviewed HTTP adapter
// owns types and caching. This module only confines a name, hashes a static
// file and streams either, cutting the reply short if the file is rewritten
// before the last frame.
// As with other grants the tree must be trusted: a directory swapped during a
// request cannot be prevented with path checks.
use crate::{
    gc::Shared,
    sha256,
    system::{Found, changed, opened, settled},
    values::Val,
};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_NAME: usize = 255;
const MAX_DEPTH: usize = 8;
const CHUNK: usize = 64 * 1024;
// A client may stall this long on each frame. Overall it gets one second per
// MIN_RATE bytes more, never past CEILING: the transfer holds its place.
pub(crate) const STALL: Duration = Duration::from_secs(5);
pub(crate) const MIN_RATE: u64 = 128 * 1024;
const CEILING: Duration = Duration::from_secs(30);
type Checked<T> = Result<T, &'static str>;

// Length and modification time, plus identity and change time where the
// platform has them, so a replaced file never reuses an old hash.
pub(crate) type Stamp = (u64, Option<std::time::SystemTime>, u64, u64, i64, i64);

#[derive(Default)]
pub struct Files(HashMap<PathBuf, (Stamp, String)>);

// Lowercase requests only. This refuses percent escapes, dot files, parent
// segments, drive and stream syntax and short names. A case-insensitive file
// system can still answer with a file whose stored name has capitals.
fn plain(name: &str) -> bool {
    let part = |part: &str| {
        !part.starts_with('.')
            && !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
    };
    name.len() <= MAX_NAME && name.split('/').count() <= MAX_DEPTH && name.split('/').all(part)
}

pub(crate) fn stamp(meta: &fs::Metadata) -> Stamp {
    #[cfg(unix)]
    let (dev, ino, ctime, nanos) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
    };
    #[cfg(not(unix))]
    let (dev, ino, ctime, nanos) = (0, 0, 0, 0);
    (meta.len(), meta.modified().ok(), dev, ino, ctime, nanos)
}

// The file and what is known of it from its handle.
fn open(root: &Option<PathBuf>, name: &str, deadline: Instant) -> Option<(fs::File, Found)> {
    settled(|| {
        let (file, found) = opened(root, name, deadline)?;
        // A new file still loses the host's name for it, which changes its time.
        #[cfg(unix)]
        if std::os::unix::fs::MetadataExt::nlink(&*found) != 1 {
            return Err(crate::system::MOVED);
        }
        Ok((file, found))
    })
    .ok()
}

// As `open`, for the names that a visitor may ask for.
fn asset(root: &Path, name: &str, deadline: Instant) -> Option<(PathBuf, fs::File, Found)> {
    if !plain(name) {
        return None;
    }
    let (file, found) = open(&Some(root.to_path_buf()), name, deadline)?;
    Some((root.join(name), file, found))
}

impl Files {
    /// `{size, sha256}` for a servable file, otherwise null. A refused name
    /// and a missing file give the same answer.
    pub fn info(&mut self, root: &Path, name: &str, deadline: Instant) -> Checked<Val> {
        let Some((path, mut file, meta)) = asset(root, name, deadline) else {
            return Ok(Val::Null);
        };
        if meta.len() > MAX_FILE {
            return Ok(Val::Null);
        }
        let now = stamp(&meta);
        let hash = match self.0.get(&path) {
            // Without identity and change time a stamp can repeat.
            Some((old, hash)) if cfg!(unix) && *old == now => hash.clone(),
            _ => {
                let hash = digest(&mut file, meta.len(), deadline)?;
                self.0.insert(path, (now, hash.clone()));
                hash
            }
        };
        Ok(Val::Map(Shared::new(BTreeMap::from([
            ("size".into(), Val::Int(meta.len() as i64)),
            ("sha256".into(), Val::Str(hash.into())),
        ]))))
    }

    /// The file behind an earlier `info` answer, or `None` once it changed.
    pub fn unchanged(
        &self,
        root: &Path,
        name: &str,
        sha256: &str,
        deadline: Instant,
    ) -> Option<(fs::File, Stamp)> {
        let (path, file, meta) = asset(root, name, deadline)?;
        let (old, hash) = self.0.get(&path)?;
        (*old == stamp(&meta) && hash == sha256).then_some((file, *old))
    }
}

// The longest a transfer of this size may take.
pub(crate) fn allowance(size: u64) -> Duration {
    CEILING.min(steady(size))
}

fn steady(size: u64) -> Duration {
    STALL + Duration::from_secs(size / MIN_RATE)
}

/// `length` bytes of a file below the --read folder, unless it is no longer of
/// this size and age.
pub(crate) fn part(
    root: &Option<PathBuf>,
    name: &str,
    (from, length): (i64, i64),
    seen: (i64, i64),
    deadline: Instant,
) -> Option<Rest> {
    let (mut file, meta) = open(root, name, deadline)?;
    let same = (i64::try_from(meta.len()).ok()?, changed(&meta)) == seen;
    let (from, left) = (u64::try_from(from).ok()?, u64::try_from(length).ok()?);
    if !same || from.checked_add(left)? > meta.len() {
        return None;
    }
    file.seek(SeekFrom::Start(from)).ok()?;
    Some(Rest {
        file,
        seen: stamp(&meta),
        left,
        steady: true,
    })
}

/// The part of a file that is not read yet. A rewrite seen before the last
/// chunk ends the reply short of its declared length.
pub(crate) struct Rest {
    file: fs::File,
    seen: Stamp,
    left: u64,
    /// Of any size, for a client that keeps up all the time.
    steady: bool,
}

impl Rest {
    pub fn new(file: fs::File, seen: Stamp) -> Self {
        Rest {
            file,
            seen,
            left: seen.0,
            steady: false,
        }
    }

    pub fn steady(&self) -> bool {
        self.steady
    }

    /// The longest this and `more` bytes before it may take.
    pub fn allowance(&self, more: u64) -> Duration {
        let limit = if self.steady { steady } else { allowance };
        limit(self.left + more)
    }

    pub fn left(&self) -> u64 {
        self.left
    }

    /// Puts the next chunk in `buffer`. False once there is none.
    pub fn next(&mut self, buffer: &mut Vec<u8>) -> Checked<bool> {
        if self.left == 0 {
            return Ok(false);
        }
        let want = self.left.min(CHUNK as u64) as usize;
        buffer.resize(want, 0);
        self.file.read_exact(buffer).map_err(|_| "KS_IO")?;
        self.left -= want as u64;
        if self.left == 0 {
            // Not the time of its last change of any kind: a file that another
            // one replaced meanwhile has a new one and is still whole.
            let now = stamp(&self.file.metadata().map_err(|_| "KS_IO")?);
            if (now.0, now.1) != (self.seen.0, self.seen.1) {
                return Err("KS_IO");
            }
        }
        Ok(true)
    }
}

fn digest(input: &mut impl Read, size: u64, deadline: Instant) -> Checked<String> {
    let mut state = sha256::START;
    let mut buffer = vec![0; CHUNK];
    let mut left = size;
    loop {
        if Instant::now() >= deadline {
            return Err("KS_TIMEOUT");
        }
        let want = left.min(CHUNK as u64) as usize;
        input.read_exact(&mut buffer[..want]).map_err(|_| "KS_IO")?;
        left -= want as u64;
        if left == 0 {
            buffer.truncate(want);
            break;
        }
        sha256::blocks(&mut state, &buffer);
    }
    Ok(sha256::finish(state, buffer, size))
}

#[cfg(test)]
mod tests;
