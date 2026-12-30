//! The library store that the projects of a computer share. One file for each
//! package version, as it was downloaded: `v1/<slug>/<version>/k1-<hex>`.
//! Nothing in it is trusted: every use checks the pin and the publisher again.
//! See docs/packages.md.
use crate::{
    Result,
    modules::regular,
    package_file::{self, FILE_LIMIT, Files, Pin},
};
use std::{
    ffi::OsString,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// An absolute folder, only from the environment of the process, for a
/// container or a cache of CI.
pub(crate) const VARIABLE: &str = "KSCRIPT_STORE";

pub(crate) struct Store(PathBuf);

/// The entry of one version. All three have passed their checks already.
#[derive(Clone, Copy)]
pub(crate) struct Entry<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub digest: &'a str,
}

impl Entry<'_> {
    /// Whether the three name an entry and nothing else.
    fn fits(self) -> bool {
        package_file::name_fits(self.name)
            && package_file::version_fits(self.version)
            && package_file::digest_fits(self.digest)
    }

    /// `k1-` and not `k1:`, which Windows does not take in a name.
    fn steps(self) -> [String; 4] {
        [
            "v1".to_owned(),
            self.name.replace('/', "-"),
            self.version.to_owned(),
            self.digest.replace(':', "-"),
        ]
    }
}

impl Store {
    /// `KSCRIPT_STORE`, else `store` in the folder of KScript.
    pub(crate) fn at(named: Option<OsString>, home: &Path) -> Result<Self> {
        let root = match named.filter(|value| !value.is_empty()) {
            Some(value) => PathBuf::from(value),
            None => home.join("store"),
        };
        if !root.is_absolute() {
            let mut e = crate::diagnostic("KS_USAGE", "KSCRIPT_STORE is not an absolute folder");
            e["argument"] = VARIABLE.into();
            return Err(e);
        }
        Ok(Self(resolved(&root)))
    }

    pub(crate) fn path(&self, entry: Entry) -> PathBuf {
        entry
            .steps()
            .iter()
            .fold(self.0.clone(), |at, step| at.join(step))
    }

    /// The bytes of an entry, or nothing when there is none that can be read:
    /// no link, only a regular file, and never more than a package may have.
    pub(crate) fn read(&self, entry: Entry) -> Option<Vec<u8>> {
        if !entry.fits() {
            return None;
        }
        let real = |folder: &Path| regular(folder).is_ok_and(|meta| meta.is_dir());
        let mut at = self.0.clone();
        let steps = entry.steps();
        if !real(&at) {
            return None;
        }
        for step in &steps[..3] {
            at.push(step);
            if !real(&at) {
                return None;
            }
        }
        at.push(&steps[3]);
        bytes(&at, FILE_LIMIT)
    }

    /// The checked files of the version that `pin` records, or nothing when
    /// the store has none. `key` is the publisher's, and nothing is taken
    /// without its signature.
    pub(crate) fn package(&self, pin: Pin, key: Option<&str>) -> Result<Option<Files>> {
        let entry = Entry {
            name: pin.name,
            version: pin.version,
            digest: pin.digest,
        };
        let Some(file) = self.read(entry) else {
            return Ok(None);
        };
        let vouched = |claim: &package_file::Claim, signature: &[u8; 64]| {
            package_file::signed_by(key, claim, signature)
        };
        package_file::open(&file, pin, &vouched).map(Some)
    }

    /// Writes an entry: a new file beside it, then one rename. The error is one
    /// line that says why the store is not used.
    pub(crate) fn put(&self, entry: Entry, data: &[u8]) -> std::result::Result<(), &'static str> {
        if !entry.fits() {
            return Err("this is no entry of it");
        }
        let steps = entry.steps();
        let user = user()?;
        let mut at = self.0.clone();
        // Nothing is made before the folder it goes into is known to be ours.
        parents(&at, user)?;
        made(&at)?;
        owned(&at, user)?;
        for step in &steps[..3] {
            at.push(step);
            made(&at)?;
            owned(&at, user)?;
        }
        let target = at.join(&steps[3]);
        let waiting = unused(&self.0);
        let failed = "cannot write to it";
        let mut file = fs::OpenOptions::new();
        file.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o644);
        let written = file.open(&waiting).and_then(|mut file| {
            readable(&file)?;
            file.write_all(data)?;
            file.sync_all()
        });
        let placed = written.map_err(|_| failed).and_then(|()| {
            if bytes(&target, FILE_LIMIT).is_some_and(|held| held == data) {
                return Ok(());
            }
            // A damaged one moves aside, and is not refused for ever.
            if target.symlink_metadata().is_ok() {
                let aside = waiting.with_extension("damaged");
                fs::rename(&target, aside).map_err(|_| failed)?;
            }
            fs::rename(&waiting, &target).map_err(|_| failed)
        });
        let _ = fs::remove_file(&waiting);
        placed
    }
}

/// A name in `folder` that nobody can have made in advance.
fn unused(folder: &Path) -> PathBuf {
    use std::hash::{BuildHasher, Hasher};
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    folder.join(format!(".tmp-{random:016x}"))
}

/// The links of the system above the store, such as `/tmp` of macOS, are
/// followed once, at the start.
fn resolved(root: &Path) -> PathBuf {
    let Some(name) = root.file_name() else {
        return root.to_owned();
    };
    let above = root.parent().and_then(|above| above.canonicalize().ok());
    above.map_or_else(|| root.to_owned(), |above| above.join(name))
}

/// A regular file of at most `limit` bytes. Opening never follows a link and
/// never waits on a pipe.
pub(crate) fn bytes(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, NO_LINK_NO_WAIT);
    // A link is opened itself, and is then no regular file.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x20_0000);
    let file = options.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return None;
    }
    let mut data = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut data).ok()?;
    (data.len() <= limit).then_some(data)
}

/// `O_NOFOLLOW | O_NONBLOCK`, as `system::flags::FILE` has them.
#[cfg(target_os = "linux")]
const NO_LINK_NO_WAIT: i32 = if cfg!(any(target_arch = "aarch64", target_arch = "arm")) {
    0o100_000 | 0o4000
} else {
    0o400_000 | 0o4000
};
#[cfg(all(unix, not(target_os = "linux")))]
const NO_LINK_NO_WAIT: i32 = 0x104;

/// Makes the folder if it is not there, and wants a folder: no link.
fn made(folder: &Path) -> std::result::Result<(), &'static str> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o755);
    if folder.symlink_metadata().is_err() {
        builder.create(folder).map_err(|_| "cannot write to it")?;
    }
    let real = regular(folder).is_ok_and(|meta| meta.is_dir());
    real.then_some(())
        .ok_or("a folder on its way is a link or a file")
}

/// Nobody else can swap a folder above the store: each belongs to root or to
/// this user, and one that others can write to has the sticky bit, as `/tmp`
/// has.
fn parents(root: &Path, user: u32) -> std::result::Result<(), &'static str> {
    #[cfg(unix)]
    for above in root.ancestors().skip(1) {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = fs::metadata(above) else {
            continue;
        };
        if meta.uid() != 0 && meta.uid() != user {
            return Err("a folder above it belongs to another user");
        }
        if meta.mode() & 0o022 != 0 && meta.mode() & 0o1000 == 0 {
            return Err("a folder above it can be written by others");
        }
    }
    let _ = (root, user);
    Ok(())
}

/// Whatever the umask of the shell is: others may read the entry, not write it.
fn readable(file: &fs::File) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o644))?;
    }
    let _ = file;
    Ok(())
}

/// Who this process is, as the owner of a file that it makes says. Windows has
/// the folder of the user, and no number is compared there.
fn user() -> std::result::Result<u32, &'static str> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let probe = unused(&std::env::temp_dir());
        let no = "the temporary folder cannot be written, so it cannot be told who runs this";
        let file = fs::File::create_new(&probe).map_err(|_| no)?;
        let user = file.metadata().map(|meta| meta.uid());
        let _ = fs::remove_file(probe);
        user.map_err(|_| no)
    }
    #[cfg(not(unix))]
    Ok(0)
}

/// Writing wants a folder of this user that others cannot write to.
fn owned(folder: &Path, user: u32) -> std::result::Result<(), &'static str> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let no = "it belongs to another user or others can write to it";
        let folder = fs::symlink_metadata(folder).map_err(|_| no)?;
        if folder.uid() != user || folder.mode() & 0o022 != 0 {
            return Err(no);
        }
    }
    let _ = (folder, user);
    Ok(())
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
