//! The library half of `kscript update`: the newest signed catalogue release of
//! kscript-libraries, with its `kscript-services`, as a new set beside the
//! installation. Nothing is used before the publisher's signature over the
//! release index holds and each file matches the digest in it. See
//! `catalogue::sets` for who reads the sets.
//!
//! What is fetched and from where is said here and nowhere else.
use super::Request;
use crate::catalogue::{self, Catalogue, FILE, INDEX, SIGNATURE, sets, tag_number};
use crate::json::json;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

/// The releases that exist. The answer is data: each tag it names is still held
/// to the signed index of that release.
const RELEASES: &str =
    "https://api.github.com/repos/orimovo/kscript-libraries/releases?per_page=100";
const DOWNLOADS: &str = "https://github.com/orimovo/kscript-libraries/releases/download/";
/// Holds one update at a time. The system lets go of it when a process ends.
const LOCK: &str = ".lock";
/// Where a set is written before the one rename that puts it in place.
const STAGE: &str = ".stage";

/// The bytes of a URL, of at most that many.
pub(crate) type Fetch<'a> = &'a dyn Fn(&str, usize) -> Option<Vec<u8>>;

/// The installation that is updated, and whose releases it takes.
pub(crate) struct Installation<'a> {
    pub root: &'a Path,
    pub version: &'a str,
    /// The publisher's public key.
    pub key: &'a str,
    /// No older catalogue is ever taken: the rights minimum.
    pub minimum: Option<&'a str>,
    /// Whether this compiler runs the set in a folder: [`Installation::runs`],
    /// but for a test that has no released catalogue.
    pub runs: fn(&Installation, &Path) -> bool,
}

/// What became of the libraries.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    Current(Option<String>),
    /// Only asked: a newer release is there.
    Available {
        from: Option<String>,
        to: String,
    },
    Moved {
        from: Option<String>,
        to: String,
    },
    /// The newest release does not run on this compiler.
    NeedsNewer {
        from: Option<String>,
        to: String,
    },
    /// Nothing changed, for this reason.
    Unchecked {
        from: Option<String>,
        reason: Failure,
    },
}

#[derive(Debug, PartialEq)]
pub(crate) enum Failure {
    /// GitHub did not answer, or did not give the file.
    Download,
    /// What it gave is not what the publisher signed.
    Signature,
    /// Another update holds the lock.
    Busy,
    Running,
    Disk,
}

impl Failure {
    fn text(&self) -> &'static str {
        match self {
            Failure::Download => "the download failed",
            Failure::Signature => "the release is not what its publisher signed",
            Failure::Busy => "another update is running",
            Failure::Running => "stop the running site first: kscript-services is in use",
            Failure::Disk => "the files cannot be written",
        }
    }
}

fn name((run, attempt): (u64, u64)) -> String {
    format!("catalog/{run}.{attempt}")
}

fn folder_name((run, attempt): (u64, u64)) -> String {
    format!("{run}.{attempt}")
}

impl Outcome {
    pub(crate) fn reply(&self) -> Value {
        match self {
            Outcome::Current(tag) => json!({"state":"current","tag":tag}),
            Outcome::Available { from, to } => {
                json!({"state":"available","tag":from,"available":to})
            }
            Outcome::Moved { from, to } => json!({"state":"moved","from":from,"tag":to}),
            Outcome::NeedsNewer { from, to } => {
                json!({"state":"needsNewerKScript","tag":from,"available":to})
            }
            Outcome::Unchecked { from, reason } => {
                json!({"state":"unchecked","tag":from,"reason":reason.text()})
            }
        }
    }
}

impl Installation<'_> {
    fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    /// The set in use and its tag.
    fn in_use(&self) -> (PathBuf, Option<(u64, u64)>) {
        let choice = sets::choose(&self.bin(), self.version, self.key);
        let tag = sets::tag(&choice.dir, self.key);
        (choice.dir, tag)
    }

    /// The newest catalogue release that GitHub names.
    fn newest(&self, fetch: Fetch) -> Result<(u64, u64), Failure> {
        let list = fetch(RELEASES, 8 << 20).ok_or(Failure::Download)?;
        let list: Value = serde_json::from_slice(&list).map_err(|_| Failure::Download)?;
        list.as_array()
            .ok_or(Failure::Download)?
            .iter()
            .filter(|item| item["draft"] == false)
            .filter_map(|item| tag_number(item["tag_name"].as_str()?))
            .max()
            .ok_or(Failure::Download)
    }

    fn wanted(&self, have: Option<(u64, u64)>, newest: (u64, u64)) -> bool {
        have.is_none_or(|have| newest > have)
            && self
                .minimum
                .and_then(tag_number)
                .is_none_or(|least| newest >= least)
    }

    /// Only asks: nothing is downloaded but the list, and nothing is written.
    pub(crate) fn check(&self, fetch: Fetch) -> Outcome {
        let (_, have) = self.in_use();
        let from = have.map(name);
        match self.newest(fetch) {
            Ok(newest) if self.wanted(have, newest) => Outcome::Available {
                from,
                to: name(newest),
            },
            Ok(_) => Outcome::Current(from),
            Err(reason) => Outcome::Unchecked { from, reason },
        }
    }

    /// Moves to the newest signed release that this compiler runs.
    /// `running` tells whether a `kscript-services` file is in use.
    pub(crate) fn update(&self, fetch: Fetch, running: &dyn Fn(&Path) -> bool) -> Outcome {
        let unchecked = |from, reason| Outcome::Unchecked { from, reason };
        let libraries = self.root.join(sets::FOLDER);
        let lock = match lock(&libraries) {
            Ok(lock) => lock,
            Err(reason) => return unchecked(self.in_use().1.map(name), reason),
        };
        let (dir, mut have) = self.in_use();
        let from = have.map(name);
        // A set in use whose services changed is fetched again.
        if let Some(number) = have
            && dir != self.bin()
            && !sets::intact(&dir, number, self.key, true)
        {
            have = sets::tag(&self.bin(), self.key);
        }
        let newest = match self.newest(fetch) {
            Ok(newest) => newest,
            Err(reason) => return unchecked(from, reason),
        };
        if !self.wanted(have, newest) {
            return Outcome::Current(from);
        }
        let program = dir.join(sets::services());
        if running(&program) {
            return unchecked(from, Failure::Running);
        }
        let done = self.fetch_set(&libraries, newest, fetch);
        let _ = fs::remove_dir_all(libraries.join(STAGE));
        drop(lock);
        match done {
            Ok(true) => {
                self.tidy(&libraries, &[newest, have.unwrap_or(newest)], running);
                Outcome::Moved {
                    from,
                    to: name(newest),
                }
            }
            Ok(false) => Outcome::NeedsNewer {
                from,
                to: name(newest),
            },
            Err(reason) => unchecked(from, reason),
        }
    }

    /// Writes the release to the stage, checks it and renames it into place.
    /// False, and no new set, when this compiler cannot run it.
    fn fetch_set(
        &self,
        libraries: &Path,
        number: (u64, u64),
        fetch: Fetch,
    ) -> Result<bool, Failure> {
        let tag = name(number);
        let get = |file: &str, most: u64| {
            let url = format!("{DOWNLOADS}{tag}/{file}");
            fetch(&url, most as usize)
                .filter(|bytes| !bytes.is_empty() && bytes.len() as u64 <= most)
                .ok_or(Failure::Download)
        };
        let index = get(INDEX, sets::limit(INDEX))?;
        let signature = get(SIGNATURE, sets::limit(SIGNATURE))?;
        let data = catalogue::signed_index(&index, &signature, self.key)
            .map_err(|_| Failure::Signature)?;
        // An older release under a newer name is a replay.
        if data["tag"] != tag.as_str() {
            return Err(Failure::Signature);
        }
        let stage = libraries.join(STAGE);
        private_folder(&stage)?;
        write(&stage.join(INDEX), &index, false)?;
        write(&stage.join(SIGNATURE), &signature, false)?;
        let program = sets::services();
        let asset = sets::services_asset();
        for (file, listed, required) in [
            (FILE, FILE, true),
            (sets::EDITOR, sets::EDITOR, true),
            (sets::RIGHTS, sets::RIGHTS, false),
            (&program, &asset, true),
        ] {
            let digest = &data["sha256"][listed];
            if digest.is_null() && !required {
                continue;
            }
            // A release without services for this system is not for it.
            if digest.is_null() {
                return Ok(false);
            }
            let bytes = get(listed, sets::limit(file))?;
            if *digest != format!("{:x}", Sha256::digest(&bytes)) {
                return Err(Failure::Signature);
            }
            write(&stage.join(file), &bytes, file == program)?;
        }
        if !(self.runs)(self, &stage) {
            return Ok(false);
        }
        let releases = libraries.join(self.version);
        if !sets::folder(&releases) {
            fs::create_dir(&releases).map_err(|_| Failure::Disk)?;
        }
        let place = releases.join(folder_name(number));
        // A damaged one of the same release gives way.
        if place.symlink_metadata().is_ok() {
            let old = libraries.join(".old");
            let _ = fs::remove_dir_all(&old);
            fs::rename(&place, &old).map_err(|_| Failure::Disk)?;
            let _ = fs::remove_dir_all(&old);
        }
        sync(&stage);
        // The one step that makes the set the one in use.
        fs::rename(&stage, &place).map_err(|_| Failure::Disk)?;
        sync(&releases);
        Ok(true)
    }

    /// Whether this compiler runs the staged set: its host adapters are the
    /// reviewed ones and it knows every right of the list.
    pub(crate) fn runs(&self, stage: &Path) -> bool {
        let path = stage.join(FILE);
        let loaded = Catalogue::load_from(&path, Some(self.key));
        if !loaded.is_ok_and(|catalogue| catalogue.verify().is_ok()) {
            return false;
        }
        let Some(list) = sets::read(stage, sets::RIGHTS) else {
            return true;
        };
        let part = |name| sets::read(stage, name).unwrap_or_default();
        crate::rights::check(
            &part(INDEX),
            &part(SIGNATURE),
            &list,
            Some(&part(FILE)),
            self.key,
            self.minimum,
        )
        .is_some()
    }

    /// Keeps the new set and the one before it, and removes the others, also
    /// those of other releases. A set whose services run stays, and a set that
    /// cannot be removed is no failure.
    fn tidy(&self, libraries: &Path, keep: &[(u64, u64)], running: &dyn Fn(&Path) -> bool) {
        let releases = fs::read_dir(libraries).into_iter().flatten().flatten();
        for release in releases {
            let Some(version) = release.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if crate::modules::release(&version).is_none() {
                continue;
            }
            for (number, dir) in sets::all(self.root, &version) {
                if version == self.version && keep.contains(&number) {
                    continue;
                }
                if !running(&dir.join(sets::services())) {
                    remove(&dir);
                }
            }
            // Only an empty one goes.
            if version != self.version {
                let _ = fs::remove_dir(release.path());
            }
        }
    }
}

/// Removes the files that a set has, and then its folder if that is empty.
fn remove(dir: &Path) {
    let program = sets::services();
    for file in [&program, FILE, INDEX, SIGNATURE, sets::EDITOR, sets::RIGHTS] {
        let _ = fs::remove_file(dir.join(file));
    }
    let _ = fs::remove_dir(dir);
}

fn lock(libraries: &Path) -> Result<fs::File, Failure> {
    // Another update can make it at the same moment.
    if fs::create_dir(libraries).is_err() && !sets::folder(libraries) {
        return Err(Failure::Disk);
    }
    let path = libraries.join(LOCK);
    if path
        .symlink_metadata()
        .is_ok_and(|meta| !meta.is_file() || crate::in_place::is_link(&meta))
    {
        return Err(Failure::Disk);
    }
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| Failure::Disk)?;
    file.try_lock().map_err(|_| Failure::Busy)?;
    Ok(file)
}

/// An empty folder that only this user can open. What a stopped update left is
/// removed first: the lock says that nobody writes it now.
fn private_folder(path: &Path) -> Result<(), Failure> {
    if sets::folder(path) {
        fs::remove_dir_all(path).map_err(|_| Failure::Disk)?;
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path).map_err(|_| Failure::Disk)
}

fn write(path: &Path, bytes: &[u8], program: bool) -> Result<(), Failure> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if program { 0o755 } else { 0o644 });
    #[cfg(not(unix))]
    let _ = program;
    options
        .open(path)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .map_err(|_| Failure::Disk)
}

/// So that a set is on the disk before it has its name.
fn sync(dir: &Path) {
    #[cfg(unix)]
    let _ = fs::File::open(dir).and_then(|dir| dir.sync_all());
    #[cfg(not(unix))]
    let _ = dir;
}

/// Whether Windows holds the program as running. Elsewhere nothing tells.
pub(crate) fn in_use(path: &Path) -> bool {
    let open = fs::OpenOptions::new().write(true).open(path);
    cfg!(windows) && open.is_err_and(|e| e.raw_os_error() == Some(32))
}

/// What a person reads about the libraries, when an installation has any.
pub(super) fn lines(libraries: &Value) -> Vec<String> {
    let text = |key: &str| crate::terminal::clean(libraries[key].as_str().unwrap_or_default());
    let tag = |key: &str| {
        let tag = text(key);
        match tag.is_empty() {
            true => "the installed ones".to_owned(),
            false => tag,
        }
    };
    match libraries["state"].as_str() {
        Some("current") => vec![format!("Libraries are current ({}).", tag("tag"))],
        Some("available") => vec![format!(
            "Libraries {} are available. {} are in use.",
            tag("available"),
            tag("tag")
        )],
        Some("moved") => vec![
            format!("Libraries moved from {} to {}.", tag("from"), tag("tag")),
            "A project on older copies of the libraries needs kscript lib update before the library rights work again.".to_owned(),
        ],
        Some("needsNewerKScript") => vec![format!(
            "Newer libraries ({}) need a newer KScript. Yours stay: {}.",
            tag("available"),
            tag("tag")
        )],
        Some("unchecked") => vec![format!(
            "Cannot check for newer libraries: {}. Yours stay: {}.",
            text("reason"),
            tag("tag")
        )],
        Some("skipped") => vec![format!(
            "The libraries are left as they are while KScript {} is in use.",
            text("using")
        )],
        _ => vec![],
    }
}

/// The developer command of a release, installed by setup, updates its
/// libraries. Any other has None: a build from source checks no signature.
pub(super) fn step(check: bool) -> Option<Value> {
    let bin = crate::catalogue::installation()?;
    let installation = Installation {
        root: bin.parent()?,
        version: env!("CARGO_PKG_VERSION"),
        key: crate::catalogue::PUBLISHER?,
        minimum: crate::rights::MINIMUM,
        runs: |installation, stage| installation.runs(stage),
    };
    let fetch = |url: &str, size: usize| crate::releases::fetch(url, size);
    let outcome = match check {
        true => installation.check(&fetch),
        false => installation.update(&fetch, &in_use),
    };
    Some(outcome.reply())
}

/// Has the command that was just installed update its own libraries. It is told
/// to do only that, so it installs nothing and hands over to nobody.
fn hand_over(exe: &Path) -> Value {
    let unchecked = || json!({"state":"unchecked","reason":"run kscript update again"});
    let done = Command::new(exe)
        .args(["update", ONLY, "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output();
    let reply = done
        .ok()
        .filter(|done| done.stdout.len() <= 65536)
        .and_then(|done| serde_json::from_slice::<Value>(&done.stdout).ok());
    match reply {
        Some(reply) if reply["result"]["libraries"].is_object() => {
            reply["result"]["libraries"].clone()
        }
        _ => unchecked(),
    }
}

/// What a newer release is asked by the one that installed it.
pub(super) const ONLY: &str = "--libraries-only";

/// The libraries part of an update that ended with `reply`. It goes with the
/// installed release: an exact version asks for that release only, and another
/// version in use keeps the libraries that it came with.
fn chosen(
    request: Request,
    current: &str,
    reply: &Value,
    hand_over: impl Fn() -> Value,
    step: impl Fn() -> Option<Value>,
) -> Option<Value> {
    if matches!(request, Request::Exact(_)) {
        return None;
    }
    if reply["version"] != reply["installed"] {
        return Some(json!({"state":"skipped","using":reply["version"]}));
    }
    if reply["installed"] != current {
        return Some(hand_over());
    }
    step()
}

/// [`chosen`] for the command that runs.
pub(super) fn after(request: Request, current: &str, reply: &Value, exe: &Path) -> Option<Value> {
    chosen(request, current, reply, || hand_over(exe), || step(false))
}

/// The status of an update: a failed check for libraries is told by it.
pub(super) fn status(libraries: &Value) -> ExitCode {
    ExitCode::from(u8::from(libraries["state"] == "unchecked"))
}

#[cfg(test)]
mod tests;
