//! Files and folders beyond reading and creating text: looking at them under
//! `--read`, copying and making folders under `--write`, and changing what is
//! there under `--edit`. The path rules are those of system.rs. As there, the
//! granted folders must be trusted: a check of a path cannot stop another
//! program from swapping a folder on that path before the call that follows.
use crate::{
    gc::Shared,
    system::{Checked, Folders, check, metadata, plain, regular, resolve, send},
    values::{MAX_BYTES, MAX_ITEMS, Val},
};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Instant, UNIX_EPOCH},
};

type Root = Option<PathBuf>;

const DENIED: &str = "KS_GRANT";
const MISSING: &str = "KS_FILE_MISSING";
const EXISTS: &str = "KS_EXISTS";
const LIMIT: &str = "KS_VALUE_LIMIT";
const IO: &str = "KS_IO";
/// The largest file that is copied.
const COPY: u64 = 64 * 1024 * 1024;
/// How many names one folder may hold to be listed, and a folder in all to be
/// deleted with what is in it.
const NAMES: usize = 100_000;
/// How many folders inside each other a listing or a deletion follows.
const DEPTH: usize = 64;
/// A listing stops before its text would pass what one value may hold. Each
/// item is its name and at most this much more.
const ITEM: usize = 96;
const TEXT: usize = MAX_BYTES / 4 * 3;

pub fn call(name: &str, args: &[Val], folders: &Folders, deadline: Instant) -> Checked<Val> {
    let Folders { read, write, .. } = folders;
    // Where nothing may change, say so before looking at what is there.
    let edit = || match folders.edit {
        Some(_) => Ok(folders.edit),
        None => Err("KS_EDIT"),
    };
    // A folder the run was granted stays where it is.
    let granted = [folders.read, folders.write, folders.edit, folders.public];
    match (name, args) {
        ("hostStat", [Val::Str(name)]) => stat(read, name, deadline),
        ("hostList", [Val::Str(name), Val::Bool(deep)]) => list(read, name, *deep, deadline),
        ("hostCreateFolder", [Val::Str(name)]) => create_folder(write, name, deadline),
        ("hostCopy", [Val::Str(from), Val::Str(to)]) => copy(read, from, write, to, deadline),
        ("hostReplace", [Val::Str(name), Val::Str(text)]) => replace(edit()?, name, text, deadline),
        ("hostAppend", [Val::Str(name), Val::Str(text)]) => append(edit()?, name, text, deadline),
        ("hostMove", [Val::Str(from), Val::Str(to)]) => {
            rename(edit()?, from, to, &granted, deadline)
        }
        ("hostDelete", [Val::Str(name), Val::Bool(all)]) => {
            delete(edit()?, name, *all, &granted, deadline)
        }
        _ => Err("KS_TYPE"),
    }
}

fn exists(error: io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::AlreadyExists => EXISTS,
        _ => IO,
    }
}

/// A folder or a file that the other calls accept too.
fn usable(meta: &fs::Metadata) -> bool {
    meta.is_dir() || regular(meta)
}

fn entry(name: &str, meta: &fs::Metadata) -> Val {
    // Milliseconds since 1970, as `hostClock` counts. Some disks keep none.
    let changed = meta
        .modified()
        .map_or(0, |at| match at.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
            Err(before) => i64::try_from(before.duration().as_millis()).map_or(i64::MIN, |ms| -ms),
        });
    let size = if meta.is_dir() { 0 } else { meta.len() };
    Val::Map(Shared::new(BTreeMap::from([
        ("name".into(), Val::Str(name.into())),
        ("folder".into(), Val::Bool(meta.is_dir())),
        (
            "size".into(),
            Val::Int(i64::try_from(size).unwrap_or(i64::MAX)),
        ),
        ("changed".into(), Val::Int(changed)),
    ])))
}

/// What is there under this name, or null.
fn stat(root: &Root, name: &str, deadline: Instant) -> Checked<Val> {
    match resolve(root, name, deadline).and_then(|path| metadata(&path)) {
        Err(MISSING) => Ok(Val::Null),
        Ok(meta) if usable(&meta) => Ok(entry(name, &meta)),
        Ok(_) => Err(DENIED),
        Err(code) => Err(code),
    }
}

struct Listing {
    items: Vec<Val>,
    room: usize,
    skipped: i64,
    more: bool,
}

/// `{items, more, skipped}`: names in order, each folder followed by what is in
/// it. `more` says that the list ends early, and `skipped` counts links,
/// special files and names that no call accepts.
fn list(root: &Root, folder: &str, deep: bool, deadline: Instant) -> Checked<Val> {
    let path = match folder {
        "" => root.clone().ok_or(DENIED)?,
        _ => resolve(root, folder, deadline)?,
    };
    let meta = metadata(&path)?;
    if !meta.is_dir() {
        return Err(if regular(&meta) { MISSING } else { DENIED });
    }
    let prefix = match folder {
        "" => String::new(),
        _ => format!("{folder}/"),
    };
    let mut found = Listing {
        items: Vec::new(),
        room: TEXT,
        skipped: 0,
        more: false,
    };
    found.visit(&path, &prefix, if deep { DEPTH } else { 0 }, deadline)?;
    Ok(Val::Map(Shared::new(BTreeMap::from([
        ("items".into(), Val::List(Shared::new(found.items))),
        ("more".into(), Val::Bool(found.more)),
        ("skipped".into(), Val::Int(found.skipped)),
    ]))))
}

impl Listing {
    fn visit(&mut self, path: &Path, prefix: &str, below: usize, deadline: Instant) -> Checked<()> {
        let mut names = Vec::new();
        for entry in fs::read_dir(path).map_err(|_| IO)? {
            check(deadline)?;
            // Without all of them there is no order to stop in.
            if names.len() == NAMES {
                return Err(LIMIT);
            }
            names.push(entry.map_err(|_| IO)?.file_name());
        }
        names.sort_unstable();
        for name in names {
            check(deadline)?;
            let meta = metadata(&path.join(&name)).ok().filter(usable);
            let name = name.to_str().filter(|name| plain(name));
            let (Some(name), Some(meta)) = (name, meta) else {
                self.skipped += 1;
                continue;
            };
            let full = format!("{prefix}{name}");
            let cost = full.len() + ITEM;
            if self.items.len() == MAX_ITEMS || cost > self.room {
                self.more = true;
                return Ok(());
            }
            self.room -= cost;
            self.items.push(entry(&full, &meta));
            if meta.is_dir() && below > 0 {
                if below == 1 {
                    self.more = true;
                } else {
                    self.visit(&path.join(name), &format!("{full}/"), below - 1, deadline)?;
                }
                if self.more {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// Makes one folder. False when it is there already.
fn create_folder(root: &Root, name: &str, deadline: Instant) -> Checked<Val> {
    let path = resolve(root, name, deadline)?;
    match fs::create_dir(&path).map_err(exists) {
        Ok(()) => Ok(Val::Bool(true)),
        Err(EXISTS) if metadata(&path)?.is_dir() => Ok(Val::Bool(false)),
        Err(code) => Err(code),
    }
}

/// Opens the file that was checked, not one that took its place since.
fn open(path: &Path, options: &fs::OpenOptions, checked: &fs::Metadata) -> Checked<fs::File> {
    let file = options.open(path).map_err(|_| IO)?;
    let meta = file.metadata().map_err(|_| IO)?;
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino()) == (checked.dev(), checked.ino())
    };
    #[cfg(not(unix))]
    let same = meta.is_file() == checked.is_file();
    (same && regular(&meta)).then_some(file).ok_or(DENIED)
}

/// Options for a new file. One that will take the permissions of another is
/// for its owner alone until it has them.
fn new(private: bool) -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    options
}

/// Copies one file of any content to a name that is free.
fn copy(read: &Root, from: &str, write: &Root, to: &str, deadline: Instant) -> Checked<Val> {
    let source = resolve(read, from, deadline)?;
    let meta = metadata(&source)?;
    if !regular(&meta) {
        return Err(DENIED);
    }
    let path = resolve(write, to, deadline)?;
    if meta.len() > COPY {
        return Err(LIMIT);
    }
    let mut input = open(&source, fs::OpenOptions::new().read(true), &meta)?;
    let output = new(true).open(&path).map_err(exists)?;
    let mut fill = || {
        let mut chunk = vec![0; 64 * 1024];
        let mut left = COPY;
        loop {
            check(deadline)?;
            let count = input.read(&mut chunk).map_err(|_| IO)?;
            if count == 0 {
                break;
            }
            // The file can grow while it is read.
            left = left.checked_sub(count as u64).ok_or(LIMIT)?;
            send(&output, &chunk[..count], deadline)?;
        }
        allow(&output, &meta)
    };
    keep(fill(), &path)
}

/// Gives a new file the permissions of another, and never its right to run as
/// somebody else.
fn allow(file: &fs::File, like: &fs::Metadata) -> Checked<()> {
    let permissions = like.permissions();
    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        fs::Permissions::from_mode(permissions.mode() & 0o777)
    };
    file.set_permissions(permissions).map_err(|_| IO)
}

/// Takes a file away again that could not be finished.
fn keep(done: Checked<()>, path: &Path) -> Checked<Val> {
    if let Err(code) = done {
        fs::remove_file(path).map_err(|_| "KS_CLEANUP")?;
        return Err(code);
    }
    Ok(Val::Bool(true))
}

/// The regular file under this name, or nothing when the name is free.
fn current(path: &Path) -> Checked<Option<fs::Metadata>> {
    match metadata(path) {
        Err(MISSING) => Ok(None),
        Ok(meta) if regular(&meta) => Ok(Some(meta)),
        Ok(_) => Err(DENIED),
        Err(code) => Err(code),
    }
}

/// Writes the whole text beside the file, then gives it the file's name in one
/// step. Whoever looks finds the old text or the new.
fn replace(root: &Root, name: &str, text: &str, deadline: Instant) -> Checked<Val> {
    let path = resolve(root, name, deadline)?;
    let old = current(&path)?;
    // A new name would get round a file this user may not write.
    if let Some(old) = &old {
        open(&path, fs::OpenOptions::new().write(true), old)?;
    }
    let unique = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |at| at.as_nanos());
    let beside = path.with_file_name(format!(".kscript-{}-{unique}.tmp", std::process::id()));
    let file = new(old.is_some()).open(&beside).map_err(|_| IO)?;
    let fill = || {
        send(&file, text.as_bytes(), deadline)?;
        if let Some(old) = &old {
            allow(&file, old)?;
        }
        // Without this a power cut can keep the new name and lose the text.
        file.sync_all().map_err(|_| IO)?;
        check(deadline)?;
        fs::rename(&beside, &path).map_err(|_| IO)
    };
    keep(fill(), &beside)
}

/// Adds to the end of a file, or creates it. Not one step: a full disk can
/// keep the first part of the text.
fn append(root: &Root, name: &str, text: &str, deadline: Instant) -> Checked<Val> {
    let path = resolve(root, name, deadline)?;
    let file = match current(&path)? {
        Some(old) => open(&path, fs::OpenOptions::new().append(true), &old)?,
        None => new(false).open(&path).map_err(exists)?,
    };
    send(file, text.as_bytes(), deadline)?;
    Ok(Val::Bool(true))
}

/// Whether one of the granted folders is this folder or inside it. The names
/// are compared as the disk writes them, which may ignore case.
fn holds(path: &Path, granted: &[&Root]) -> Checked<bool> {
    let path = path.canonicalize().map_err(|_| IO)?;
    let mut roots = granted.iter().filter_map(|root| root.as_ref());
    Ok(roots.any(|root| root.starts_with(&path)))
}

/// Gives a file or a folder another name below the same folder. A name that is
/// taken is refused, not replaced.
fn rename(root: &Root, from: &str, to: &str, granted: &[&Root], deadline: Instant) -> Checked<Val> {
    let source = resolve(root, from, deadline)?;
    if !usable(&metadata(&source)?) || holds(&source, granted)? {
        return Err(DENIED);
    }
    let target = resolve(root, to, deadline)?;
    match metadata(&target) {
        Err(MISSING) => {}
        Err(code) => return Err(code),
        Ok(_) => return Err(EXISTS),
    }
    if target.starts_with(&source) {
        return Err("KS_DESTINATION");
    }
    fs::rename(source, target).map_err(|_| IO)?;
    Ok(Val::Bool(true))
}

/// Deletes a file or an empty folder, or with `all` a folder and what is in
/// it. False when nothing was there.
fn delete(
    root: &Root,
    name: &str,
    all: bool,
    granted: &[&Root],
    deadline: Instant,
) -> Checked<Val> {
    let path = resolve(root, name, deadline).and_then(|path| Ok((metadata(&path)?, path)));
    let (meta, path) = match path {
        Err(MISSING) => return Ok(Val::Bool(false)),
        path => path?,
    };
    if !usable(&meta) || holds(&path, granted)? {
        return Err(DENIED);
    }
    if !meta.is_dir() {
        fs::remove_file(path).map_err(|_| IO)?;
    } else if all {
        // Look at all of it first, so a refusal comes before anything is gone.
        inspect(&path, &mut { NAMES }, DEPTH, deadline)?;
        // Opens each folder it empties, so one swapped for a link is not
        // followed.
        fs::remove_dir_all(path).map_err(|_| IO)?;
    } else {
        fs::remove_dir(path).map_err(|e| match e.kind() {
            io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::AlreadyExists => "KS_NOT_EMPTY",
            _ => IO,
        })?;
    }
    Ok(Val::Bool(true))
}

fn inspect(path: &Path, left: &mut usize, below: usize, deadline: Instant) -> Checked<()> {
    if below == 0 {
        return Err(LIMIT);
    }
    for entry in fs::read_dir(path).map_err(|_| IO)? {
        check(deadline)?;
        *left = left.checked_sub(1).ok_or(LIMIT)?;
        let path = entry.map_err(|_| IO)?.path();
        let meta = metadata(&path)?;
        if !usable(&meta) {
            return Err(DENIED);
        }
        if meta.is_dir() {
            inspect(&path, left, below - 1, deadline)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
