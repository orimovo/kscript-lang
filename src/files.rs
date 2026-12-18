// Static files under the --public grant, shared by the VM and generated
// programs. The reviewed HTTP adapter owns types and caching. This module only
// confines a name, hashes the file and streams it, cutting the reply short if
// the file is rewritten before the last frame.
// As with other grants the tree must be trusted: a directory swapped during a
// request cannot be prevented with path checks.
use crate::{
    gc::Shared,
    system::{TimedSocket, metadata, resolve, send},
    values::Val,
};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Read,
    net::TcpStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_NAME: usize = 255;
const MAX_DEPTH: usize = 8;
const CHUNK: usize = 64 * 1024;
// A client may stall this long on each frame. Overall it gets one second per
// MIN_RATE bytes more, never past CEILING: the transfer holds its worker.
const STALL: Duration = Duration::from_secs(5);
const MIN_RATE: u64 = 128 * 1024;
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

fn stamp(meta: &fs::Metadata) -> Stamp {
    #[cfg(unix)]
    let (dev, ino, ctime, nanos) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
    };
    #[cfg(not(unix))]
    let (dev, ino, ctime, nanos) = (0, 0, 0, 0);
    (meta.len(), meta.modified().ok(), dev, ino, ctime, nanos)
}

// Open once and check the handle, so the final component cannot be swapped
// for a link between the check and the read.
fn open(root: &Path, name: &str, deadline: Instant) -> Option<(PathBuf, fs::File, fs::Metadata)> {
    if !plain(name) {
        return None;
    }
    let path = resolve(&Some(root.to_path_buf()), name, deadline).ok()?;
    let before = metadata(&path).ok()?;
    if !before.is_file() {
        return None;
    }
    let file = fs::File::open(&path).ok()?;
    let meta = file.metadata().ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 || meta.dev() != before.dev() || meta.ino() != before.ino() {
            return None;
        }
    }
    meta.is_file().then_some((path, file, meta))
}

impl Files {
    /// `{size, sha256}` for a servable file, otherwise null. A refused name
    /// and a missing file give the same answer.
    pub fn info(&mut self, root: &Path, name: &str, deadline: Instant) -> Checked<Val> {
        let Some((path, mut file, meta)) = open(root, name, deadline) else {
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
        let (path, file, meta) = open(root, name, deadline)?;
        let (old, hash) = self.0.get(&path)?;
        (*old == stamp(&meta) && hash == sha256).then_some((file, *old))
    }
}

// The longest a transfer of this size may hold its worker.
fn allowance(size: u64) -> Duration {
    CEILING.min(STALL + Duration::from_secs(size / MIN_RATE))
}

/// Writes the head and the file that was stamped. A rewrite seen before the
/// last frame ends the reply short of its declared length.
pub fn stream(socket: &TcpStream, head: &[u8], mut file: fs::File, seen: Stamp) -> Checked<()> {
    let size = seen.0;
    let limit = Instant::now() + allowance(size);
    let frame = |bytes: &[u8]| {
        let until = limit.min(Instant::now() + STALL);
        send(TimedSocket(socket, until), bytes, until)
    };
    frame(head)?;
    let mut buffer = vec![0; CHUNK];
    let mut left = size;
    while left > 0 {
        let want = left.min(CHUNK as u64) as usize;
        file.read_exact(&mut buffer[..want]).map_err(|_| "KS_IO")?;
        left -= want as u64;
        if left == 0 && stamp(&file.metadata().map_err(|_| "KS_IO")?) != seen {
            return Err("KS_IO");
        }
        frame(&buffer[..want])?;
    }
    Ok(())
}

// Generated programs link no crates, so SHA-256 (FIPS 180-4) lives here.
fn digest(input: &mut impl Read, size: u64, deadline: Instant) -> Checked<String> {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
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
        buffer
            .chunks_exact(64)
            .for_each(|b| compress(&mut state, b));
    }
    buffer.push(0x80);
    while buffer.len() % 64 != 56 {
        buffer.push(0);
    }
    buffer.extend_from_slice(&(size * 8).to_be_bytes());
    buffer
        .chunks_exact(64)
        .for_each(|b| compress(&mut state, b));
    Ok(state.iter().map(|word| format!("{word:08x}")).collect())
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn compress(state: &mut [u32; 8], block: &[u8]) {
    let mut w = [0u32; 64];
    for (word, bytes) in w.iter_mut().zip(block.chunks_exact(4)) {
        *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let t1 = h
            .wrapping_add(s1)
            .wrapping_add((e & f) ^ (!e & g))
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let t2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
        (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
    }
    for (word, new) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *word = word.wrapping_add(new);
    }
}

#[cfg(test)]
mod tests;
