//! A library line without `path`: its code is the project's copy of a package
//! of the store, `.kscript/libraries/<slug>/<version>/`. The copy is a cache
//! that a clone controls, so every load checks its bytes against the pin and
//! wants the publisher to vouch for them, and the compiler gets the bytes that
//! were checked. See docs/packages.md.
use super::*;
use crate::package_file::{self, Claim, Pin};
use crate::store::{Entry, Store, bytes};

const LIBRARIES: &str = ".kscript/libraries";
const SIGNATURE: &str = "signature";
/// The first line of a package file.
const HEAD: usize = 148;

/// What a line without `path` records.
#[derive(Clone)]
pub(super) struct Stored {
    /// Where its copy is, from the project. Not `Dependency::path`, so that
    /// nothing reads the files there without the check.
    pub folder: String,
    pub version: String,
    pub digest: String,
    pub size: u64,
}

/// The pin of a line without `path`, when this is one: complete, or an error.
pub(super) fn line(id: &str, pin: &Value) -> Option<Option<Stored>> {
    if pin.get("digest").is_none() && pin.get("size").is_none() {
        return None;
    }
    let text = |key: &str| pin[key].as_str().map(str::to_owned);
    let read = || {
        let version = text("version").filter(|v| package_file::version_fits(v))?;
        let size = pin["size"].as_u64();
        let size = size.filter(|size| (1..=package_file::FILE_LIMIT as u64).contains(size))?;
        let stored = Stored {
            folder: folder(id, &version),
            version,
            digest: text("digest").filter(|d| package_file::digest_fits(d))?,
            size,
        };
        (pin.as_object()?.len() == 3 && package_file::name_fits(id)).then_some(stored)
    };
    Some(read())
}

/// Where the copy of a version is, from the project.
pub(super) fn folder(id: &str, version: &str) -> String {
    format!("{LIBRARIES}/{}/{version}/files", id.replace('/', "-"))
}

type Texts = std::collections::BTreeMap<String, String>;

/// Where a package of one version is published. One constant: no project and
/// no setting gives another.
const BASE: &str = "https://github.com/orimovo/kscript-libraries/releases/download/pkg";

/// Downloads a file of at most so many bytes.
type Get = dyn Fn(&str, u64) -> Result<Vec<u8>>;

/// Whether this command may download a library that is not on the computer.
/// The editor, the assistant server, the debugger and a reload never do.
static FETCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn allow(fetch: bool) {
    FETCH.store(fetch, std::sync::atomic::Ordering::Relaxed);
}

fn downloader() -> Option<&'static Get> {
    #[cfg(test)]
    if let Some(get) = test_trust::GET.get() {
        return (!test_trust::OFFLINE.get()).then_some(get);
    }
    if !FETCH.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    return Some(&crate::download::get);
    #[cfg(not(all(feature = "host", feature = "ide")))]
    None
}

/// The publisher's key and the store, which a test replaces with its own.
struct Trust {
    key: String,
    store: Store,
}

#[cfg(test)]
pub(super) mod test_trust {
    use std::{cell::RefCell, path::PathBuf};
    thread_local! {
        /// What a test serves in the place of the network.
        pub static GET: std::cell::Cell<Option<&'static super::Get>> =
            const { std::cell::Cell::new(None) };
        /// A test run with `--offline`.
        pub static OFFLINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        pub static TRUST: RefCell<Option<(String, PathBuf)>> = const { RefCell::new(None) };
    }
}

fn trust() -> Result<Trust> {
    #[cfg(test)]
    if let Some((key, home)) = test_trust::TRUST.with_borrow(Clone::clone) {
        let store = Store::at(None, &home)?;
        return Ok(Trust { key, store });
    }
    let Some(key) = crate::catalogue::PUBLISHER else {
        let mut e = error(
            "KS_CATALOG_SIGNATURE",
            "This KScript was built without the publisher's key, so it takes no library without a path",
        );
        e["help"] = json!("Use a released KScript.");
        return Err(e);
    };
    let named = std::env::var_os(crate::store::VARIABLE);
    let store = Store::at(named, &crate::global_root()?)?;
    Ok(Trust {
        key: key.to_owned(),
        store,
    })
}

/// The files of the copy, when it holds nothing but plain files and folders
/// that hold some, and no more than `left` bytes. It stops as soon as there is
/// more, before anything is made of them.
fn walk(folder: &Path, below: &str, found: &mut Texts, left: &mut u64) -> Option<()> {
    if !regular(folder).ok()?.is_dir() {
        return None;
    }
    let mut entries = 0;
    for entry in fs::read_dir(folder).ok()? {
        entries += 1;
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        let path = entry.path();
        let kind = path.symlink_metadata().ok()?.file_type();
        let at = match below.is_empty() {
            true => name,
            false => format!("{below}/{name}"),
        };
        if kind.is_dir() && at.len() < 120 {
            walk(&path, &at, found, left)?;
        } else if kind.is_file() && found.len() < 256 {
            let data = bytes(&path, (*left).min(1024 * 1024) as usize)?;
            *left -= data.len() as u64;
            found.insert(at, String::from_utf8(data).ok()?);
        } else {
            return None;
        }
    }
    (entries > 0).then_some(())
}

/// The first line and the files of the copy, which together stand for a
/// package file.
fn rebuilt(base: &Path, pin: &Stored) -> Option<(Vec<u8>, Texts)> {
    let head = bytes(&base.join(SIGNATURE), HEAD)?;
    let mut files = Texts::new();
    let mut left = pin.size;
    walk(&base.join("files"), "", &mut files, &mut left)?;
    Some((head, files))
}

/// Refuses a link, or a file, where a folder of the copy should be.
fn no_link(root: &Path, folder: &str) -> Result<()> {
    let mut at = root.to_owned();
    for part in folder.split('/') {
        at.push(part);
        match at.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            _ if regular(&at).is_ok_and(|meta| meta.is_dir()) => {}
            _ => return Err(denied()),
        }
    }
    Ok(())
}

/// A name beside the copy that nobody can have made in advance.
fn unused(parent: &Path, what: &str) -> PathBuf {
    use std::hash::{BuildHasher, Hasher};
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    parent.join(format!(".{what}-{random:016x}"))
}

/// A new file: what is there already, a link too, is not written to.
fn create(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    fs::File::create_new(path)?.write_all(data)
}

/// Writes the copy into a new folder beside its place, then moves it there.
/// Every folder and file of it is made here, or nothing is written. Only the
/// folder of this version is ever removed.
fn place(root: &Path, base: &Path, head: &[u8], files: &Texts) -> std::io::Result<()> {
    let parent = base.parent().unwrap_or(root);
    fs::create_dir_all(parent)?;
    // Fails where there is one already, which is left as it is.
    let _ = create(&root.join(LIBRARIES).join(".gitignore"), b"*\n");
    let (new, old) = (unused(parent, "new"), unused(parent, "old"));
    fs::create_dir(&new)?;
    let written = (|| {
        let inside = new.join("files");
        fs::create_dir(&inside)?;
        for (path, text) in files {
            let mut at = inside.clone();
            let mut parts = path.split('/').peekable();
            while let Some(part) = parts.next() {
                at.push(part);
                if parts.peek().is_some() && at.symlink_metadata().is_err() {
                    fs::create_dir(&at)?;
                }
            }
            create(&at, text.as_bytes())?;
        }
        create(&new.join(SIGNATURE), head)?;
        // Another run may move its own here first, which is as good.
        let moved = fs::rename(base, &old);
        fs::rename(&new, base).or_else(|e| match moved.is_ok() && base.is_dir() {
            true => Ok(()),
            false => Err(e),
        })
    })();
    for left in [new, old] {
        let _ = fs::remove_dir_all(left);
    }
    written
}

/// The first file in which two packages differ.
fn differs<'a>(held: &'a Texts, good: &'a Texts) -> Option<&'a str> {
    let all: BTreeSet<&str> = held.keys().chain(good.keys()).map(String::as_str).collect();
    all.into_iter()
        .find(|path| held.get(*path) != good.get(*path))
}

/// The line that says a copy was replaced. The file name is the project's, so
/// it is quoted and can neither end the line nor change how it is shown.
fn replaced(id: &str, changed: &str) -> String {
    format!(
        "kscript: replaced {id} in {LIBRARIES}, which differed from its pin at {}",
        quoted(changed)
    )
}

/// One library of a line without `path`, as it is looked for.
struct Line<'a> {
    root: &'a Path,
    id: &'a str,
    pin: &'a Stored,
    trust: &'a Trust,
}

impl Line<'_> {
    fn base(&self) -> Result<PathBuf> {
        let at = folder(self.id, &self.pin.version);
        no_link(self.root, &at)?;
        let files = self.root.join(&at);
        files.parent().map(Path::to_owned).ok_or_else(denied)
    }

    fn entry(&self) -> Entry<'_> {
        Entry {
            name: self.id,
            version: &self.pin.version,
            digest: &self.pin.digest,
        }
    }

    fn wanted(&self) -> Pin<'_> {
        Pin {
            name: self.id,
            version: &self.pin.version,
            digest: &self.pin.digest,
            size: self.pin.size,
        }
    }

    /// Whether the publisher vouches for a package: by its first line, or by
    /// the signed list.
    fn vouched(&self, claim: &Claim, signature: &[u8; 64]) -> bool {
        package_file::signed_by(Some(&self.trust.key), claim, signature)
            || crate::listed::names(claim)
    }

    /// The files of a package file, when it is what the line records.
    fn opened(&self, file: &[u8]) -> Result<Texts> {
        let vouched = |claim: &Claim, signature: &[u8; 64]| self.vouched(claim, signature);
        Ok(package_file::open(file, self.wanted(), &vouched)?.0)
    }

    /// The files of the project's copy, or else of the store, which fills the
    /// copy. None when neither holds what the line records.
    fn here(&self) -> Result<Option<Texts>> {
        let base = self.base()?;
        let held = rebuilt(&base, self.pin);
        let vouched = |claim: &Claim, signature: &[u8; 64]| self.vouched(claim, signature);
        let sound = held.as_ref().is_some_and(|(head, files)| {
            package_file::open_files(head, files, self.wanted(), &vouched).is_ok()
        });
        if sound {
            return Ok(held.map(|(_, files)| files));
        }
        let Some(file) = self.trust.store.read(self.entry()) else {
            return Ok(None);
        };
        let good = match self.opened(&file) {
            Ok(good) => good,
            // A damaged one is fetched again, where the command may, and the
            // store then moves it aside.
            Err(_) if downloader().is_some() => return Ok(None),
            Err(mut e) => {
                e["package"] = json!(self.id);
                e["file"] = json!(self.trust.store.path(self.entry()).to_string_lossy());
                return Err(e);
            }
        };
        self.copy(&base, held.as_ref().map(|(_, files)| files), &file, &good);
        Ok(Some(good))
    }

    fn copy(&self, base: &Path, held: Option<&Texts>, file: &[u8], good: &Texts) {
        let there = base.symlink_metadata().is_ok();
        // A checkout that cannot be written still runs, from the checked bytes.
        if place(self.root, base, &file[..HEAD], good).is_ok() && there {
            let changed = held
                .and_then(|held| differs(held, good))
                .unwrap_or(SIGNATURE);
            eprintln!("{}", replaced(self.id, changed));
        }
    }

    /// The published file, checked, then kept in the store and the project.
    /// Why it did not arrive, when it did not; other bytes are an error.
    fn fetched(&self, get: &Get) -> Result<std::result::Result<Texts, Value>> {
        let url = format!(
            "{BASE}/{}/{}/package.kspkg",
            self.id.replace('/', "-"),
            self.pin.version
        );
        let file = match get(&url, package_file::FILE_LIMIT as u64) {
            Ok(file) => file,
            Err(why) => return Ok(Err(why)),
        };
        let good = self.opened(&file).map_err(|mut e| {
            e["package"] = json!(self.id);
            e["address"] = json!(url);
            e
        })?;
        if let Err(why) = self.trust.store.put(self.entry(), &file) {
            eprintln!("kscript: the library store is not used: {why}");
        }
        let base = self.base()?;
        let held = rebuilt(&base, self.pin);
        self.copy(&base, held.as_ref().map(|(_, files)| files), &file, &good);
        Ok(Ok(good))
    }
}

/// How long the downloads of one command may take before no other starts.
const ALL_DOWNLOADS: std::time::Duration = std::time::Duration::from_secs(600);

/// Asks for the newest signed lists, where this command may use the network.
/// A computer that still has none afterwards is not asked again by this
/// command, nor by a program that it starts for a test.
#[cfg(all(feature = "host", feature = "ide"))]
pub(super) fn refresh_lists() -> bool {
    let fetched = ask_lists();
    if !fetched && downloader().is_some() && crate::listed::lacking() {
        allow(false);
        // A test's network answers whatever `allow` says.
        #[cfg(test)]
        test_trust::OFFLINE.set(true);
    }
    fetched
}

#[cfg(all(feature = "host", feature = "ide"))]
fn ask_lists() -> bool {
    let Some(get) = downloader() else {
        return false;
    };
    #[cfg(test)]
    if let Some((key, home)) = test_trust::TRUST.with_borrow(Clone::clone) {
        return crate::listed::refresh(&key, &home, get);
    }
    if let (Some(key), Ok(home)) = (crate::catalogue::PUBLISHER, crate::global_root()) {
        return crate::listed::refresh(key, &home, get);
    }
    false
}

/// A computer that has no lists gets them as part of what is missing, where the
/// command may download. It never looks for newer ones. This comes before any
/// library of the project is loaded: the lists are read once, and one in a
/// folder is checked against them too.
#[cfg(all(feature = "host", feature = "ide"))]
pub(super) fn fetch_lacking() {
    // Every import asks, and reading the lists means checking them: a command
    // that has found them does not look again. Tests change them as they run.
    static THERE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::Relaxed;
    if downloader().is_none() || THERE.load(Relaxed) {
        return;
    }
    if !crate::listed::lacking() {
        THERE.store(cfg!(not(test)), Relaxed);
    } else {
        eprintln!("kscript: fetching the library lists, which this computer does not have");
        refresh_lists();
    }
}

/// Whether this command may still use the network for libraries.
#[cfg(all(feature = "host", feature = "ide"))]
pub(super) fn may_fetch() -> bool {
    FETCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Every file of every library of a line without `path`, by the place that it
/// has in the project. What is not on the computer is downloaded, where the
/// command may. One error names all that are not there.
pub(super) fn open(root: &Path, lines: &[(&str, &Stored)]) -> Result<BTreeMap<PathBuf, String>> {
    let trust = trust()?;
    // A computer that never fetched the lists gets them as part of what is
    // missing, where the command may download. It never looks for newer ones.
    #[cfg(all(feature = "host", feature = "ide"))]
    if !lines.is_empty() {
        fetch_lacking();
    }
    // Said before anything is downloaded: without it none of them would load.
    if !lines.is_empty() && !crate::listed::published()?.is_some_and(|p| p.withdrawals) {
        return Err(crate::listed::no_list());
    }
    let lines = lines.iter().map(|&(id, pin)| Line {
        root,
        id,
        pin,
        trust: &trust,
    });
    let mut found = vec![];
    let mut away = vec![];
    for line in lines {
        match line.here()? {
            Some(files) => found.push((line, files)),
            None => away.push(line),
        }
    }
    let mut gone = vec![];
    let mut why = None;
    let get = downloader().filter(|_| !away.is_empty());
    if let Some(get) = get {
        let what = if away.len() == 1 {
            "library"
        } else {
            "libraries"
        };
        eprintln!("kscript: downloading {} {what}", away.len());
        let until = std::time::Instant::now() + ALL_DOWNLOADS;
        let mut stop = false;
        for line in away {
            if stop || std::time::Instant::now() > until {
                gone.push(line.id);
                continue;
            }
            match line.fetched(get)? {
                Ok(files) => found.push((line, files)),
                Err(e) => {
                    // The network would fail for each of the others too.
                    stop = e["network"] == true;
                    why = e["message"].as_str().map(str::to_owned);
                    gone.push(line.id);
                }
            }
        }
    } else {
        gone.extend(away.iter().map(|line| line.id));
    }
    if !gone.is_empty() {
        let mut e = error(
            "KS_LIBRARY_MISSING",
            "Libraries of this project are not on this computer",
        );
        e["packages"] = json!(gone);
        let mut help = "Run, with a network: kscript lib get".to_owned();
        if let Some(why) = why {
            help = format!("{help}. The download failed: {why}");
            e["download"] = json!(why);
        }
        e["help"] = json!(help);
        return Err(e);
    }
    let mut texts = BTreeMap::new();
    for (line, files) in found {
        let base = root.join(folder(line.id, &line.pin.version));
        texts.extend(
            files
                .into_iter()
                .map(|(path, text)| (base.join(path), text)),
        );
    }
    Ok(texts)
}

#[cfg(test)]
#[path = "library_copy_tests.rs"]
mod tests;
