//! Files and folders beyond reading and creating text: looking at them under
//! `--read`, copying and making folders under `--write`, and changing what is
//! there under `--edit`. The path rules are those of system.rs.
use crate::{
    gc::Shared,
    system::{
        Checked, Folders, Found, MOVED, Patience, Place, Root, beside, changed, check, claim,
        clear, contents, created, entered, kept, look, open, opened, patient, place, plain,
        resolve, retry, send, settled, since, single, take, temporary, unfinished, whole,
    },
    values::{MAX_BYTES, MAX_ITEMS, Val},
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};

#[cfg(unix)]
use crate::system::same;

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
    let edit = || match folders.edit.is_none() {
        false => Ok(folders.edit),
        true => Err("KS_EDIT"),
    };
    // A folder the run was granted stays where it is.
    let granted: Vec<&PathBuf> = (folders.read.all())
        .chain(folders.write.all())
        .chain(folders.edit.all())
        .chain(folders.public)
        .collect();
    match (name, args) {
        ("hostStat", [Val::Str(name)]) => stat(read, name, deadline),
        ("hostList", [Val::Str(name), Val::Bool(deep)]) => list(read, name, *deep, deadline),
        ("hostCreateFolder", [Val::Str(name)]) => create_folder(write, name, deadline),
        ("hostCopy", [Val::Str(from), Val::Str(to)]) => copy(read, from, write, to, deadline),
        ("hostReplace", [Val::Str(name), data]) => {
            replace(edit()?, name, contents(data)?, deadline)
        }
        ("hostAppend", [Val::Str(name), data]) => append(edit()?, name, contents(data)?, deadline),
        ("hostMove", [Val::Str(from), Val::Str(to)]) => {
            rename(edit()?, from, to, &granted, deadline)
        }
        ("hostLink", [Val::Str(to), Val::Str(name)]) => link(edit()?, to, name, deadline),
        ("hostDelete", [Val::Str(name), Val::Bool(all)]) => {
            delete(edit()?, name, *all, &granted, deadline)
        }
        _ => Err("KS_TYPE"),
    }
}

/// A folder or a file that the other calls accept too.
fn usable(found: &Found) -> bool {
    found.is_dir() || found.regular()
}

fn entry(name: &str, meta: &fs::Metadata) -> Val {
    let size = if meta.is_dir() { 0 } else { meta.len() };
    let mut entry = BTreeMap::from([
        ("name".into(), Val::Str(name.into())),
        ("folder".into(), Val::Bool(meta.is_dir())),
        (
            "size".into(),
            Val::Int(i64::try_from(size).unwrap_or(i64::MAX)),
        ),
        ("changed".into(), Val::Int(changed(meta))),
    ]);
    if let Some(at) = created(meta) {
        entry.insert("created".into(), Val::Int(at));
    }
    Val::Map(Shared::new(entry))
}

/// What is there under this name, or null.
fn stat(root: &Root, name: &str, deadline: Instant) -> Checked<Val> {
    match settled(|| look(&resolve(root, name, deadline)?)) {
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
    /// One for all names: a folder can hold many that never settle.
    until: Patience,
}

/// `{items, more, skipped}`: names in order, each folder followed by what is in
/// it. `more` says that the list ends early, and `skipped` counts links,
/// special files and names that no call accepts.
fn list(root: &Root, folder: &str, deep: bool, deadline: Instant) -> Checked<Val> {
    let path = entered(root, folder, deadline)?;
    let prefix = match folder {
        "" => String::new(),
        _ if folder.ends_with(':') => folder.to_owned(),
        _ => format!("{folder}/"),
    };
    let mut found = Listing {
        items: Vec::new(),
        room: TEXT,
        skipped: 0,
        more: false,
        until: Patience::default(),
    };
    found.visit(&path, &prefix, if deep { DEPTH } else { 0 }, deadline)?;
    Ok(Val::Map(Shared::new(BTreeMap::from([
        ("items".into(), Val::List(Shared::new(found.items))),
        ("more".into(), Val::Bool(found.more)),
        ("skipped".into(), Val::Int(found.skipped)),
    ]))))
}

impl Listing {
    fn visit(
        &mut self,
        path: &Place,
        prefix: &str,
        below: usize,
        deadline: Instant,
    ) -> Checked<()> {
        // Without all of them there is no order to stop in.
        let mut names = names(path, NAMES, deadline)?;
        names.sort_unstable();
        // Some disks name a file twice that is replaced meanwhile.
        names.dedup();
        for name in names {
            check(deadline)?;
            // The host's own, and gone when it is done.
            if name.to_str().is_some_and(unfinished) {
                continue;
            }
            let mut inner = path.below(&name);
            let meta = match patient(&self.until, || look(&inner)) {
                // Deleted or moved since the folder was read.
                Err(MISSING) => continue,
                found => found.ok().filter(usable),
            };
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
                    let inside = patient(&self.until, || inner.enter());
                    let inside = inside.and_then(|()| {
                        self.visit(&inner, &format!("{full}/"), below - 1, deadline)
                    });
                    match inside {
                        // Another one has the name since the look.
                        Err(MISSING | MOVED) => {}
                        // A folder whose names this user may not see or look up.
                        Err(DENIED) => self.skipped += 1,
                        done => done?,
                    }
                }
                if self.more {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// Whether a folder and those above it are folders still, none of them a link.
/// A link above ends the call: what comes next would be read through it too.
fn unmoved(path: &Path) -> Checked<()> {
    // From the top, so that nothing is looked at through a link.
    let above: Vec<_> = path.ancestors().skip(1).collect();
    for part in above.into_iter().rev() {
        match look(part) {
            Ok(found) if found.is_dir() => {}
            Err(DENIED) => return Err(IO),
            Ok(_) => return Err(MISSING),
            Err(code) => return Err(code),
        }
    }
    match look(path)?.is_dir() {
        true => Ok(()),
        false => Err(MISSING),
    }
}

/// The names in a folder, and `KS_VALUE_LIMIT` when it holds more than `most`.
/// Windows refuses one that is being deleted as it refuses one that may not be
/// read, so this looks again: the first is missing then, the second stays.
fn names(path: &Path, most: usize, deadline: Instant) -> Checked<Vec<OsString>> {
    let mut again = false;
    settled(|| {
        check(deadline)?;
        // Windows follows a link that came while this waited, so look again.
        if again && cfg!(windows) {
            unmoved(path)?;
        }
        again = true;
        let mut names = Vec::new();
        for entry in fs::read_dir(path).map_err(gone)? {
            check(deadline)?;
            if names.len() == most {
                return Err(LIMIT);
            }
            names.push(entry.map_err(part_way)?.file_name());
        }
        Ok(names)
    })
}

/// The code for a folder that is read, inside `settled`: it can be gone since it
/// was found.
fn gone(error: io::Error) -> &'static str {
    let refused = cfg!(unix) && error.kind() == io::ErrorKind::PermissionDenied;
    match since(error) {
        MOVED => MISSING,
        _ if refused => DENIED,
        code => code,
    }
}

/// As `gone`, for a failure part way through the names. Only a name that is not
/// found says that the folder went: a disk that fails must not pass for that.
fn part_way(error: io::Error) -> &'static str {
    let missing = error.kind() == io::ErrorKind::NotFound;
    match since(error) {
        MOVED if missing => MISSING,
        MOVED => IO,
        code => code,
    }
}

/// Makes one folder. False when it is there already.
fn create_folder(root: &Root, name: &str, deadline: Instant) -> Checked<Val> {
    settled(|| {
        let path = resolve(root, name, deadline)?;
        match fs::create_dir(&*path) {
            Ok(()) => Ok(Val::Bool(true)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => match look(&path) {
                Ok(found) if found.is_dir() => Ok(Val::Bool(false)),
                Ok(_) => Err(EXISTS),
                Err(MISSING) => Err(MOVED),
                Err(code) => Err(code),
            },
            Err(e) => Err(since(e)),
        }
    })
}

/// Copies one file of any content to a name that is free.
fn copy(read: &Root, from: &str, write: &Root, to: &str, deadline: Instant) -> Checked<Val> {
    let (mut input, found) = opened(read, from, deadline)?;
    if found.len() > COPY {
        return Err(LIMIT);
    }
    whole(write, to, deadline, true, |output| {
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
            send(output, &chunk[..count], deadline)?;
        }
        allow(output, &found)
    })?;
    Ok(Val::Bool(true))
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

/// Where a file goes that replaces what has this name, and the file there, if
/// any. A new name would get round one that this user may not write.
fn target(root: &Root, name: &str, deadline: Instant) -> Checked<(Place, Option<Found>)> {
    let path = resolve(root, name, deadline)?;
    match look(&path) {
        Err(MISSING) => Ok((path, None)),
        found => {
            let (_, old) = open(&path, fs::OpenOptions::new().write(true), &found?)?;
            Ok((path, Some(old)))
        }
    }
}

/// Writes all of it beside the file, then gives it the file's name in one
/// step. Whoever looks finds the old contents or the new.
fn replace(root: &Root, name: &str, data: &[u8], deadline: Instant) -> Checked<Val> {
    replace_by(root, name, deadline, |file| send(file, data, deadline))
}

/// As `replace`, with `write` to fill the new file.
pub(crate) fn replace_by(
    root: &Root,
    name: &str,
    deadline: Instant,
    write: impl FnOnce(&fs::File) -> Checked<()>,
) -> Checked<Val> {
    let (file, beside) = settled(|| {
        let (path, old) = target(root, name, deadline)?;
        beside(&path, old.is_some()).map_err(since)
    })?;
    let done = write(&file).and_then(|()| {
        kept(&file)?;
        // By now another file can have the name, or none.
        settled(|| match target(root, name, deadline)? {
            (path, None) => place(&beside, &path).map_err(since),
            (path, Some(old)) => {
                allow(&file, &old)?;
                fs::rename(&*beside, &*path).map_err(since)?;
                single(&path, &old);
                Ok(())
            }
        })
    });
    clear(done, &beside)?;
    Ok(Val::Bool(true))
}

/// Opens a file so that all goes to its end as it is then, or creates it.
fn end(root: &Root, name: &str, deadline: Instant) -> Checked<fs::File> {
    settled(|| {
        let path = resolve(root, name, deadline)?;
        let mut options = fs::OpenOptions::new();
        options.append(true);
        match look(&path) {
            Err(MISSING) => options.create_new(true).open(&*path).map_err(since),
            found => {
                let (file, found) = open(&path, &options, &found?)?;
                single(&path, &found);
                Ok(file)
            }
        }
    })
}

/// Adds to the end of a file, or creates it. Not one step: a full disk can
/// keep the first part.
fn append(root: &Root, name: &str, data: &[u8], deadline: Instant) -> Checked<Val> {
    let mut file = end(root, name, deadline)?;
    // At once, so that what two programs add never mixes.
    let count = retry(deadline, || file.write(data))?;
    send(file, &data[count..], deadline)?;
    Ok(Val::Bool(true))
}

/// Whether one of the granted folders is this folder or inside it, whatever the
/// disk makes of capitals in a name.
fn holds(path: &Path, found: &Found, granted: &[&PathBuf]) -> Checked<bool> {
    if !found.is_dir() {
        return Ok(false);
    }
    let mut roots = granted.iter();
    #[cfg(unix)]
    {
        let _ = path;
        let is = |above: &Path| above.symlink_metadata().is_ok_and(|now| same(&now, found));
        Ok(roots.any(|root| root.ancestors().any(is)))
    }
    #[cfg(not(unix))]
    {
        let path = path.canonicalize().map_err(since)?;
        Ok(roots.any(|root| root.starts_with(&path)))
    }
}

/// Gives a file or a folder another name below the same folder. A name that is
/// taken is refused, not replaced.
fn rename(
    root: &Root,
    from: &str,
    to: &str,
    granted: &[&PathBuf],
    deadline: Instant,
) -> Checked<Val> {
    settled(|| {
        let source = resolve(root, from, deadline)?;
        let (_turn, found) = claim(&source)?;
        if !usable(&found) || holds(&source, &found, granted)? {
            return Err(DENIED);
        }
        let target = resolve(root, to, deadline)?;
        match look(&target) {
            Err(MISSING) => {}
            Err(code) => return Err(code),
            Ok(_) => {
                // Two that move one file: it is missing for the second.
                look(&source)?;
                return Err(EXISTS);
            }
        }
        if Path::new(to).starts_with(from) {
            return Err("KS_DESTINATION");
        }
        // The system itself refuses to put a folder over anything but an empty one.
        let done = if found.is_dir() {
            fs::rename(&*source, &*target)
        } else {
            single(&source, &found);
            take(&source, &target)
        };
        done.map_err(since)
    })?;
    Ok(Val::Bool(true))
}

/// Makes `name` a link to a file or a folder below the folder of `name`, or
/// turns such a link to another one in one step. It holds the way down only,
/// so wherever it or a folder around it is moved, it never leads outside.
#[cfg(unix)]
fn link(root: &Root, to: &str, name: &str, deadline: Instant) -> Checked<Val> {
    let folder = name.rfind(['/', ':']).map_or(0, |at| at + 1);
    let way = to.strip_prefix(&name[..folder]).unwrap_or_default();
    // Below the folder of the link, and not the link itself or inside it. A
    // `:` would name another granted folder, and the link would not lead there.
    if way.is_empty() || way.contains(':') || Path::new(to).starts_with(name) {
        return Err("KS_DESTINATION");
    }
    settled(|| {
        let path = resolve(root, name, deadline)?;
        if !usable(&look(&resolve(root, to, deadline)?)?) {
            return Err(DENIED);
        }
        match path.symlink_metadata() {
            // Never over what comes at this moment.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                std::os::unix::fs::symlink(way, &*path).map_err(since)
            }
            Err(e) => Err(since(e)),
            Ok(found) if !found.is_symlink() => Err(EXISTS),
            Ok(_) => {
                let old = fs::read_link(&*path).map_err(since)?;
                // The hold of the host on a name that is being moved.
                if old.to_str().is_some_and(unfinished) {
                    return Err(MOVED);
                }
                // Only a link that leads down, as those of this call do.
                let down = |part| matches!(part, std::path::Component::Normal(_));
                if !old.components().all(down) {
                    return Err(DENIED);
                }
                let beside = path.with_file_name(temporary());
                std::os::unix::fs::symlink(way, &beside).map_err(since)?;
                fs::rename(&beside, &*path).map_err(|e| {
                    let _ = fs::remove_file(&beside);
                    since(e)
                })
            }
        }
    })?;
    Ok(Val::Bool(true))
}

/// Windows lets only some people make a link, and none replaces a folder's.
#[cfg(not(unix))]
fn link(_: &Root, _: &str, _: &str, _: Instant) -> Checked<Val> {
    Err(IO)
}

/// Deletes a file or an empty folder, or with `all` a folder and what is in
/// it. False when nothing was there.
fn delete(
    root: &Root,
    name: &str,
    all: bool,
    granted: &[&PathBuf],
    deadline: Instant,
) -> Checked<Val> {
    let until = Patience::default();
    let done = patient(&until, || {
        let path = resolve(root, name, deadline)?;
        let (_turn, found) = claim(&path)?;
        if !usable(&found) || holds(&path, &found, granted)? {
            return Err(DENIED);
        }
        if !found.is_dir() {
            single(&path, &found);
            remove(&path).map_err(since)
        } else if all {
            // Look at all of it first, so a refusal comes before anything is gone.
            let mut inside = path.clone();
            inside.enter()?;
            inspect(&inside, &mut { NAMES }, DEPTH, &until, deadline)?;
            // Opens each folder it empties, so one swapped for a link is not
            // followed.
            fs::remove_dir_all(&*path).map_err(since)
        } else {
            fs::remove_dir(&*path).map_err(|e| match e.kind() {
                io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::AlreadyExists => "KS_NOT_EMPTY",
                _ => since(e),
            })
        }
    });
    match done {
        Err(MISSING) => Ok(Val::Bool(false)),
        done => done.map(|()| Val::Bool(true)),
    }
}

/// Deletes a file. macOS tells two programs at once that each of them did it,
/// but only one of them can give the file another name.
fn remove(path: &Path) -> io::Result<()> {
    if !cfg!(target_os = "macos") {
        return fs::remove_file(path);
    }
    let own = path.with_file_name(temporary());
    fs::rename(path, &own)?;
    fs::remove_file(&own).inspect_err(|_| {
        // A folder that took the file's place since the look.
        let _ = match own.is_dir() {
            true => fs::rename(&own, path),
            false => place(&own, path),
        };
    })
}

fn inspect(
    path: &Place,
    left: &mut usize,
    below: usize,
    until: &Patience,
    deadline: Instant,
) -> Checked<()> {
    if below == 0 {
        return Err(LIMIT);
    }
    let names = names(path, *left, deadline)?;
    *left -= names.len();
    for name in names {
        check(deadline)?;
        let mut path = path.below(name);
        // What is gone since the folder was read is no reason to stop.
        let found = match patient(until, || look(&path)) {
            Err(MISSING) => continue,
            found => found?,
        };
        if !usable(&found) {
            return Err(DENIED);
        }
        if found.is_dir() {
            path.enter()?;
            match inspect(&path, left, below - 1, until, deadline) {
                Err(MISSING) => {}
                done => done?,
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
