//! The lines of a file of any size, some at a time: `hostReadLines`. Each call
//! opens the file anew under the caller's `--read`, so it also finds out
//! whether the name still belongs to the file that the first call saw.
use crate::{
    gc::Shared,
    system::{Checked, fill, opened},
    values::{MAX_BYTES, MAX_ITEMS, Val},
};
use std::{
    fs,
    io::{Seek, SeekFrom},
    path::PathBuf,
    time::{Instant, UNIX_EPOCH},
};

const CHANGED: &str = "KS_FILE_CHANGED";
/// What one call reads, when the lines are not longer than that.
const PART: u64 = 64 * 1024;
/// How many bytes before a part must still be what they were.
const BEFORE: u64 = 64;

/// `{items, next, until, seen}`, or null behind the last line. `until` is the
/// size at the first call, so a file that grows has an end. `seen` tells the
/// file from another one that has its name now.
pub fn call(root: &Option<PathBuf>, args: &[Val], deadline: Instant) -> Checked<Val> {
    let [Val::Str(name), Val::Int(from), until, seen] = args else {
        return Err("KS_TYPE");
    };
    let from = u64::try_from(*from).map_err(|_| "KS_VALUE_LIMIT")?;
    let seen = match (until, seen) {
        (Val::Null, Val::Null) if from == 0 => None,
        (Val::Int(until), Val::Str(seen)) => {
            Some((u64::try_from(*until).map_err(|_| "KS_VALUE_LIMIT")?, seen))
        }
        _ => return Err("KS_TYPE"),
    };
    if seen.is_some_and(|(until, _)| from >= until) {
        return Ok(Val::Null);
    }
    let found = opened(root, name, deadline);
    // Whatever has the name at the first call is the file. Later no other is.
    let (mut input, meta) = found.map_err(|code| match code {
        "KS_FILE_MISSING" if seen.is_some() => CHANGED,
        code => code,
    })?;
    let until = seen.map_or(meta.len(), |(until, _)| until);
    if until == 0 {
        return Ok(Val::Null);
    }
    let file = identity(&meta);
    let known = seen.map(|(_, seen)| seen.rsplit_once(' ').ok_or("KS_TYPE"));
    let known = known.transpose()?;
    if meta.len() < until || known.is_some_and(|(known, _)| known != file) {
        return Err(CHANGED);
    }
    let back = from.min(BEFORE);
    let left = until - from;
    // Nearly always enough. A longer line needs all that one value may hold,
    // and the two bytes that end it.
    for size in [PART, MAX_BYTES as u64 + 2] {
        let size = left.min(size);
        input
            .seek(SeekFrom::Start(from - back))
            .map_err(|_| "KS_IO")?;
        let bytes = fill(&mut input, (back + size) as usize, deadline)?;
        if (bytes.len() as u64) < back + size {
            return Err(CHANGED);
        }
        let (before, part) = bytes.split_at(back as usize);
        if known.is_some_and(|(_, mark)| mark != self::mark(before)) {
            return Err(CHANGED);
        }
        let (items, taken) = lines(part, size == left)?;
        if taken == 0 {
            continue;
        }
        let end = back as usize + taken;
        let mark = mark(&bytes[end - end.min(BEFORE as usize)..end]);
        let count = |value: u64| i64::try_from(value).map(Val::Int);
        let [next, until] = [count(from + taken as u64), count(until)];
        return Ok(Val::Map(Shared::new(crate::values::Entries::from([
            ("items".into(), Val::List(Shared::new(items))),
            ("next".into(), next.map_err(|_| "KS_VALUE_LIMIT")?),
            ("until".into(), until.map_err(|_| "KS_VALUE_LIMIT")?),
            ("seen".into(), Val::Str(format!("{file} {mark}").into())),
        ]))));
    }
    Err("KS_VALUE_LIMIT")
}

/// The same for a file that a built program carries, which never changes.
pub(crate) fn carried(bytes: &[u8], args: &[Val]) -> Checked<Val> {
    let [_, Val::Int(from), _, _] = args else {
        return Err("KS_TYPE");
    };
    let from = usize::try_from(*from).map_err(|_| "KS_VALUE_LIMIT")?;
    let Some(rest) = bytes.get(from..).filter(|rest| !rest.is_empty()) else {
        return Ok(Val::Null);
    };
    let (items, taken) = lines(rest, true)?;
    let count = |value: usize| i64::try_from(value).map(Val::Int);
    Ok(Val::Map(Shared::new(crate::values::Entries::from([
        ("items".into(), Val::List(Shared::new(items))),
        (
            "next".into(),
            count(from + taken).map_err(|_| "KS_VALUE_LIMIT")?,
        ),
        (
            "until".into(),
            count(bytes.len()).map_err(|_| "KS_VALUE_LIMIT")?,
        ),
        ("seen".into(), Val::Str("carried x".into())),
    ]))))
}

/// The whole lines in these bytes and how many bytes they took. `last` says
/// that the file ends here, so its last line needs no line end.
fn lines(bytes: &[u8], last: bool) -> Checked<(Vec<Val>, usize)> {
    let mut items = Vec::new();
    let mut taken = 0;
    while taken < bytes.len() && items.len() < MAX_ITEMS && taken < PART as usize {
        let rest = &bytes[taken..];
        let (line, size) = match rest.iter().position(|byte| *byte == b'\n') {
            Some(end) => (
                rest[..end].strip_suffix(b"\r").unwrap_or(&rest[..end]),
                end + 1,
            ),
            None if last => (rest, rest.len()),
            None => break,
        };
        if line.len() > MAX_BYTES {
            return Err("KS_VALUE_LIMIT");
        }
        let line = std::str::from_utf8(line).map_err(|_| "KS_UTF8")?;
        items.push(Val::Str(line.into()));
        taken += size;
    }
    Ok((items, taken))
}

/// Which file this is, however large it became. A number can be given to a new
/// file at once, so the time it was made counts too, where the disk keeps one.
fn identity(meta: &fs::Metadata) -> String {
    let made = meta.created().ok();
    let made = made.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let made = made.map_or(0, |time| time.as_nanos());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("{} {} {made}", meta.dev(), meta.ino())
    }
    #[cfg(not(unix))]
    format!("{made}")
}

/// A short mark of the bytes before a part. A file that was emptied and filled
/// again, or one whose time of making says nothing, has others there.
fn mark(bytes: &[u8]) -> String {
    let mix = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
    format!("{:x}", bytes.iter().fold(0xcbf2_9ce4_8422_2325, mix))
}

#[cfg(test)]
mod tests;
