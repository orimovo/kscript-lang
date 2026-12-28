//! `build.files` of kscript.json: the files that a built program carries. Only
//! what is listed goes in. A name that could mean another file, a link and what
//! a project keeps for itself are refused and never guessed at.
use crate::{Result, diagnostic};
use serde_json::Value;
use std::{fs, io, path::Path};

/// The `files` of `build`, as written.
fn listed(root: &Path) -> Result<Vec<String>> {
    let text = match fs::read_to_string(root.join("kscript.json")) {
        Ok(text) => crate::jsonc::plain(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(_) => return Err(refused("read", "kscript.json")),
    };
    let form = || refused("form", "kscript.json");
    let manifest: Value = serde_json::from_str(&text).map_err(|_| form())?;
    let Some(build) = manifest.get("build") else {
        return Ok(vec![]);
    };
    let build = build.as_object().ok_or_else(form)?;
    if build.keys().any(|key| key != "files") {
        return Err(form());
    }
    let Some(files) = build.get("files") else {
        return Ok(vec![]);
    };
    let text = |name: &Value| name.as_str().map(str::to_owned).ok_or_else(form);
    files
        .as_array()
        .ok_or_else(form)?
        .iter()
        .map(text)
        .collect()
}

/// For a build that cannot carry files: it says so, and leaves none out in
/// silence.
pub(crate) fn none(root: &Path) -> Result<()> {
    match listed(root)?.first() {
        Some(first) => Err(refused("native", first)),
        None => Ok(()),
    }
}

fn refused(reason: &str, path: &str) -> Value {
    let why = match reason {
        "form" => "is written \"build\": {\"files\": [\"pages\", \"data/rates.csv\"]}",
        "native" => "goes only into a program that is built without --native",
        "path" => "is not a name inside the project, such as data/rates.csv",
        "env" => "holds settings that are not for other people, and never goes in",
        "hidden" => "is hidden, and hidden files never go in",
        "missing" => "is not there, spelt exactly like this",
        "link" => "is a link, has a second name or cannot be looked at",
        "special" => "is neither a file nor a folder",
        "file" => "is not a file",
        "many" => "goes past 256 names in the list, 4096 files and folders, or 32 deep",
        "changed" => "changed during the build: build again",
        "size" => "goes past 16 MB, the most a built program holds",
        _ => "could not be read: if another program had it open, build again",
    };
    let mut error = diagnostic("KS_BUILD", &format!("build.files: {path:?} {why}"));
    error["reason"] = reason.into();
    error["path"] = path.into();
    error
}

#[cfg(feature = "fast-build")]
pub(crate) use carried::{carried, display, one};

#[cfg(feature = "fast-build")]
mod carried {
    use super::*;
    use crate::{image_codec::LIMIT, json::json, modules::local_path, system, terminal};
    use std::{collections::BTreeMap, io::Read, path::PathBuf};

    const NAMES: usize = 256;
    const ENTRIES: usize = 4096;
    const DEPTH: usize = 32;
    #[cfg(windows)]
    const SHARE_READ_WRITE: u32 = 3;

    #[derive(Default)]
    pub(crate) struct Carried {
        /// The number of files, and for each the length of its name, its own
        /// length, the name and the bytes. Numbers are 32 bits, little-endian.
        /// Nothing without files.
        pub(crate) pack: Vec<u8>,
        files: Vec<(String, usize)>,
        /// Hidden files of listed folders.
        left_out: Vec<String>,
    }

    impl Carried {
        /// What the build says, in its result.
        pub(crate) fn tell(&self, result: &mut Value) {
            if !self.files.is_empty() {
                let file = |(path, bytes): &(String, usize)| json!({"path":path,"bytes":bytes});
                result["files"] = self.files.iter().map(file).collect::<Vec<_>>().into();
            }
            if !self.left_out.is_empty() {
                result["leftOut"] = json!(self.left_out);
            }
        }

        /// The same as lines for a person.
        pub(crate) fn lines(&self) -> Vec<String> {
            let mut result = json!({});
            self.tell(&mut result);
            said(&result)
        }
    }

    fn said(result: &Value) -> Vec<String> {
        let text = |value: &Value| value.as_str().map(terminal::clean).unwrap_or_default();
        let each = |key: &str| result[key].as_array().into_iter().flatten();
        let inside = each("files").map(|file| {
            let path = text(&file["path"]);
            format!("In the program  {path}  ({} bytes)", file["bytes"])
        });
        let left = each("leftOut").map(|path| format!("Left out, as it is hidden  {}", text(path)));
        inside.chain(left).collect()
    }

    pub(crate) fn display(result: &Value) {
        for line in said(result) {
            println!("  {line}");
        }
    }

    /// `.env`, `.env.NAME`, `NAME.env`, `.envrc` and the copies that editors
    /// and people make of them, such as `.envbak`. `.env.example` only shows
    /// the names, and as a hidden file stays out.
    fn private(name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let name = name
            .trim_start_matches('#')
            .trim_end_matches(['#', '~', '.', ' ']);
        let env = |part: &str| {
            let more = part.strip_prefix("env");
            let more = more.map(|more| more.strip_prefix("rc").unwrap_or(more));
            // No word, or one for a copy: `environment` and `envoy` are others.
            more.is_some_and(|more| {
                let word = more.split(|c: char| !c.is_alphabetic()).next();
                matches!(
                    word.unwrap_or_default(),
                    "" | "bak" | "backup" | "old" | "orig" | "copy" | "save" | "swp" | "tmp"
                )
            })
        };
        name != ".env.example" && name.split('.').skip(1).any(env)
    }

    /// Which file it is, how many names it has, and when they or its bytes last
    /// changed (ctime).
    #[cfg(unix)]
    #[derive(PartialEq)]
    struct State {
        file: (u64, u64),
        names: u64,
        changed: (i64, i64),
    }

    #[cfg(unix)]
    fn state(file: &fs::Metadata) -> State {
        use std::os::unix::fs::MetadataExt;
        State {
            file: (file.dev(), file.ino()),
            names: file.nlink(),
            changed: (file.ctime(), file.ctime_nsec()),
        }
    }

    /// Goes into a folder and holds it, so that what is below does not go by its
    /// name. The look by number that this needs can fail while the name changes,
    /// and then the name is all there is: so it is asked more than once.
    fn enter(at: &mut system::Place) -> system::Checked<()> {
        let mut held = at.clone();
        for _ in 0..5 {
            held = at.clone();
            held.enter()?;
            if *held != **at {
                break;
            }
        }
        *at = held;
        Ok(())
    }

    struct Found {
        /// The project as the loader found it: without links on the way.
        root: PathBuf,
        files: BTreeMap<String, Vec<u8>>,
        left_out: Vec<String>,
        /// Each file that was read, as it was then.
        #[cfg(unix)]
        read: Vec<(String, State)>,
        /// Bytes that still fit, and entries that may still be looked at.
        room: usize,
        entries: usize,
    }

    impl Found {
        fn count(&mut self, name: &str) -> Result<()> {
            self.entries = self
                .entries
                .checked_sub(1)
                .ok_or_else(|| refused("many", name))?;
            Ok(())
        }

        /// A name of the list: each part of it is on the disk exactly like
        /// that, and none of them is a link.
        fn listed(&mut self, project: &system::Place, given: &str) -> Result<()> {
            let name = given.strip_suffix('/').unwrap_or(given);
            let no = |reason| Err(refused(reason, given));
            if !local_path(name) {
                return no("path");
            }
            let parts: Vec<&str> = name.split('/').collect();
            if parts.iter().any(|part| private(part)) {
                return no("env");
            }
            if parts.iter().any(|part| part.starts_with('.')) {
                return no("hidden");
            }
            if parts.len() > DEPTH {
                return no("many");
            }
            let mut at = project.clone();
            for (n, part) in parts.iter().enumerate() {
                // A disk can open a file under other names too: with other
                // case, or with a short one.
                let spelt = fs::read_dir(&*at).is_ok_and(|mut all| {
                    all.any(|entry| entry.is_ok_and(|entry| entry.file_name() == *part))
                });
                if !spelt {
                    return no("missing");
                }
                at = at.below(part);
                let found = looked_at(&at, given)?;
                if n + 1 < parts.len() {
                    if !found.is_dir() {
                        return no("missing");
                    }
                    enter(&mut at).map_err(|_| refused("link", given))?;
                }
            }
            self.walk(at, name, parts.len())
        }

        /// `at` is reached from the project folder, which is held, and so is
        /// all below it: no folder on the way is looked up again by name.
        fn walk(&mut self, mut at: system::Place, name: &str, depth: usize) -> Result<()> {
            self.count(name)?;
            let meta = looked_at(&at, name)?;
            if !meta.is_dir() {
                return self.file(&at, name, &meta);
            }
            if depth >= DEPTH {
                return Err(refused("many", name));
            }
            enter(&mut at).map_err(|_| refused("link", name))?;
            let read = || refused("read", name);
            let mut all = Vec::new();
            for entry in fs::read_dir(&*at).map_err(|_| read())? {
                all.push(entry.map_err(|_| read())?.file_name());
                if all.len() > self.entries {
                    return Err(refused("many", name));
                }
            }
            // The same project gives the same program.
            all.sort();
            for entry in all {
                let own = entry.to_str().ok_or_else(|| refused("path", name))?;
                // How the Finder shows a folder.
                if own == ".DS_Store" {
                    continue;
                }
                let below = format!("{name}/{own}");
                if private(own) {
                    return Err(refused("env", &below));
                }
                if own.starts_with('.') {
                    self.count(name)?;
                    self.left_out.push(below);
                    continue;
                }
                if !local_path(own) || !local_path(&below) {
                    return Err(refused("path", &below));
                }
                self.walk(at.below(own), &below, depth + 1)?;
            }
            Ok(())
        }

        fn file(&mut self, at: &system::Place, name: &str, meta: &system::Found) -> Result<()> {
            if !meta.is_file() {
                return Err(refused("special", name));
            }
            // A second name can be outside the project.
            if !meta.regular() {
                return Err(refused("link", name));
            }
            #[cfg(unix)]
            if state(meta).names != 1 {
                return Err(refused("link", name));
            }
            if self.files.contains_key(name) {
                return Ok(());
            }
            let size = || refused("size", name);
            let room = self.room.checked_sub(8 + name.len()).ok_or_else(size)?;
            if meta.len() > room as u64 {
                return Err(size());
            }
            let mut read = fs::OpenOptions::new();
            read.read(true);
            // Nothing takes the name away from a file that is open like this.
            #[cfg(windows)]
            std::os::windows::fs::OpenOptionsExt::share_mode(&mut read, SHARE_READ_WRITE);
            let (file, _opened) = system::open(at, &read, meta).map_err(|code| {
                let changed = code == system::MOVED;
                refused(if changed { "changed" } else { "read" }, name)
            })?;
            // The file that was looked at, with one name, and nothing about it
            // has changed since.
            #[cfg(unix)]
            if state(&_opened) != state(meta) {
                return Err(refused("changed", name));
            }
            #[cfg(test)]
            tests::OPEN.get()();
            let named = name
                .split('/')
                .fold(self.root.clone(), |path, part| path.join(part));
            // Asked of what is open and read below, never of a name: it has one
            // name, and that is the listed one inside the project.
            #[cfg(windows)]
            if kscript_meter::links::links(&file) != Some(1)
                || kscript_meter::links::path(&file).as_deref() != Some(named.as_path())
            {
                return Err(refused("link", name));
            }
            // Where a folder cannot be held there is only its name.
            if !fs::canonicalize(&named).is_ok_and(|real| real == named) {
                return Err(refused("link", name));
            }
            let mut bytes = Vec::with_capacity(meta.len() as usize);
            (&file)
                .take(room as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| refused("read", name))?;
            // Nor until the last byte was read.
            #[cfg(unix)]
            if !file.metadata().is_ok_and(|now| state(&now) == state(meta)) {
                return Err(refused("changed", name));
            }
            self.room = room.checked_sub(bytes.len()).ok_or_else(size)?;
            self.files.insert(name.to_owned(), bytes);
            #[cfg(unix)]
            self.read.push((name.to_owned(), state(meta)));
            Ok(())
        }

        /// Looks at every file by its name once more, a moment after the last
        /// one was read. While a name goes, the system can count one name fewer
        /// before the name is gone, and then every answer above agrees.
        #[cfg(unix)]
        fn look_again(&self, project: &system::Place) -> Result<()> {
            std::thread::sleep(std::time::Duration::from_millis(5));
            for (name, then) in &self.read {
                let changed = || refused("changed", name);
                let mut at = project.clone();
                let mut parts = name.split('/').peekable();
                while let Some(part) = parts.next() {
                    at = at.below(part);
                    if parts.peek().is_some() {
                        enter(&mut at).map_err(|_| changed())?;
                    }
                }
                if !system::metadata(&at).is_ok_and(|now| state(&now) == *then) {
                    return Err(changed());
                }
            }
            Ok(())
        }
    }

    /// What is at a path itself, which is never a link.
    fn looked_at(at: &Path, name: &str) -> Result<system::Found> {
        system::metadata(at).map_err(|_| refused("link", name))
    }

    /// Looks at and reads each name. The project folder is held from here on,
    /// and every file is reached from it. A link in its place is refused.
    fn reached(root: &Path, names: &[String]) -> Result<Found> {
        let mut project = system::Place::new(root.to_owned());
        enter(&mut project).map_err(|_| refused("link", "."))?;
        let mut found = Found {
            root: root.to_owned(),
            files: BTreeMap::new(),
            left_out: vec![],
            #[cfg(unix)]
            read: vec![],
            room: LIMIT - 4,
            entries: ENTRIES,
        };
        for name in names {
            found.listed(&project, name)?;
        }
        #[cfg(unix)]
        found.look_again(&project)?;
        Ok(found)
    }

    /// The one file that a setting of an app names, checked as a listed one.
    pub(crate) fn one(root: &Path, setting: &str, given: &str) -> Result<()> {
        let done = reached(root, &[given.to_owned()]).and_then(|found| {
            // A folder is walked, and its files have longer names.
            let file = found.files.contains_key(given);
            file.then_some(()).ok_or_else(|| refused("file", given))
        });
        done.map_err(|refused| {
            let why = refused["message"].as_str().unwrap_or_default();
            let mut error = diagnostic("KS_APP", &why.replacen("build.files", setting, 1));
            error["reason"] = refused["reason"].clone();
            error["path"] = refused["path"].clone();
            error
        })
    }

    pub(crate) fn carried(root: &Path) -> Result<Carried> {
        let names = listed(root)?;
        if let Some(more) = names.get(NAMES) {
            return Err(refused("many", more));
        }
        if names.is_empty() {
            return Ok(Carried::default());
        }
        let found = reached(root, &names)?;
        let mut carried = Carried {
            left_out: found.left_out,
            ..Carried::default()
        };
        carried.left_out.sort();
        carried.left_out.dedup();
        if found.files.is_empty() {
            return Ok(carried);
        }
        carried
            .pack
            .extend((found.files.len() as u32).to_le_bytes());
        for (name, bytes) in found.files {
            for length in [name.len(), bytes.len()] {
                carried.pack.extend((length as u32).to_le_bytes());
            }
            carried.pack.extend_from_slice(name.as_bytes());
            carried.pack.extend_from_slice(&bytes);
            carried.files.push((name, bytes.len()));
        }
        Ok(carried)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::cell::Cell;

        thread_local! {
            /// What a test does while a file is open, before the last check.
            pub(super) static OPEN: Cell<fn()> = const { Cell::new(|| {}) };
        }

        /// The same table as in kscript-libraries, which compares the two.
        #[test]
        fn a_name_of_settings_is_known_in_every_form() {
            let table: Value =
                serde_json::from_str(include_str!("../tests/settings_names.json")).unwrap();
            for (key, settings) in [("settings", true), ("other", false)] {
                for name in table[key].as_array().unwrap() {
                    let name = name.as_str().unwrap();
                    assert_eq!(private(name), settings, "{name}");
                }
            }
        }

        thread_local! {
            /// The folder of the test. A hook gets a path from a held folder.
            static BASE: std::cell::RefCell<PathBuf> =
                const { std::cell::RefCell::new(PathBuf::new()) };
        }

        fn of(name: &str) -> PathBuf {
            BASE.with_borrow(|base| base.join(name))
        }

        /// The check has seen `d` and `d/b`. Then another takes its place.
        #[cfg(unix)]
        #[test]
        fn what_takes_the_place_of_a_checked_path_does_not_go_in() {
            use std::os::unix::fs::symlink;
            fn file(path: &Path) {
                if path.ends_with("b") {
                    // Both are there at once, so it has a number of its own.
                    fs::write(of("new"), "new").unwrap();
                    fs::rename(of("new"), of("p/d/b")).unwrap();
                }
            }
            fn linked(path: &Path) {
                if path.ends_with("b") {
                    let _ = fs::remove_file(of("p/d/b"));
                    symlink(of("away/b"), of("p/d/b")).unwrap();
                }
            }
            fn folder(path: &Path) {
                if path.ends_with("d") && !of("p/d").is_symlink() {
                    fs::remove_dir_all(of("p/d")).unwrap();
                    symlink(of("away"), of("p/d")).unwrap();
                }
            }
            // The second check of a listed folder is the last one before it is read.
            fn later(path: &Path) {
                thread_local!(static SEEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
                if path.ends_with("d") && SEEN.replace(true) {
                    folder(path);
                }
            }
            for (n, listed) in ["d", "d/b"].into_iter().enumerate() {
                for (m, swap) in [file, linked, folder, later].into_iter().enumerate() {
                    let base = fs::canonicalize(std::env::temp_dir()).unwrap();
                    let base = base.join(format!("ks-swap-{}-{n}-{m}", std::process::id()));
                    let root = base.join("p");
                    fs::create_dir_all(root.join("d")).unwrap();
                    fs::create_dir_all(base.join("away")).unwrap();
                    fs::write(base.join("away/b"), "secret").unwrap();
                    fs::write(root.join("d/b"), "old").unwrap();
                    let list = json!({"build":{"files":[listed]}}).to_string();
                    fs::write(root.join("kscript.json"), list).unwrap();
                    BASE.set(base.clone());
                    system::CHECKED.set(swap);
                    let result = carried(&root).map(|carried| carried.pack);
                    system::CHECKED.set(|_| {});
                    fs::remove_dir_all(base).unwrap();
                    let secret = |pack: &Vec<u8>| pack.windows(6).any(|w| w == b"secret");
                    assert!(!result.as_ref().is_ok_and(secret), "{listed} {m}");
                    // Nor does a file that was not looked at.
                    assert!(m != 0 || result.is_err(), "{listed}");
                }
            }
        }

        /// `d`, or the project folder itself, is another folder while its file
        /// is looked at and opened, and itself again before the last check.
        #[test]
        fn a_folder_that_is_swapped_there_and_back_gives_only_its_own_files() {
            thread_local! {
                static FOLDER: Cell<(&'static str, &'static str)> = const { Cell::new(("", "")) };
                static SEEN: Cell<usize> = const { Cell::new(0) };
                static AWAY: Cell<bool> = const { Cell::new(false) };
            }
            /// Windows can refuse, and then nothing was swapped.
            fn swap(from: &str, to: &str) {
                let (folder, away) = (of(FOLDER.get().0), AWAY.get());
                if fs::rename(&folder, of(to)).is_ok() {
                    match fs::rename(of(from), &folder) {
                        Ok(()) => AWAY.set(!away),
                        Err(_) => fs::rename(of(to), &folder).unwrap(),
                    }
                }
            }
            fn there(path: &Path) {
                if path.ends_with("d") {
                    SEEN.set(SEEN.get() + 1);
                    if SEEN.get() == 2 && !AWAY.get() {
                        swap("link", "own");
                    }
                }
            }
            fn back() {
                if AWAY.get() {
                    swap("own", "link");
                }
            }
            // The folder that is swapped, and the one that takes its place.
            for (n, folders) in [("p/d", "away/d"), ("p", "away")].into_iter().enumerate() {
                let base = fs::canonicalize(std::env::temp_dir()).unwrap();
                let base = base.join(format!("ks-there-{}-{n}", std::process::id()));
                let root = base.join("p");
                fs::create_dir_all(root.join("d")).unwrap();
                fs::create_dir_all(base.join("away/d")).unwrap();
                fs::write(base.join("away/d/b"), "secret").unwrap();
                fs::write(root.join("d/b"), "old").unwrap();
                fs::write(root.join("kscript.json"), r#"{"build":{"files":["d"]}}"#).unwrap();
                BASE.set(base.clone());
                FOLDER.set(folders);
                #[cfg(unix)]
                std::os::unix::fs::symlink(of(folders.1), of("link")).unwrap();
                #[cfg(windows)]
                {
                    // The usual form: `mklink` takes no long one, and no `/`.
                    let usual = |name: &str| {
                        let path = of(name).to_str().unwrap().replace('/', r"\");
                        path.strip_prefix(r"\\?\")
                            .map_or(path.clone(), str::to_owned)
                    };
                    let made = std::process::Command::new("cmd")
                        .args([
                            "/d",
                            "/c",
                            "mklink",
                            "/J",
                            &usual("link"),
                            &usual(folders.1),
                        ])
                        .output()
                        .unwrap();
                    assert!(made.status.success(), "{made:?}");
                }
                for turn in 0..50 {
                    SEEN.set(0);
                    system::CHECKED.set(there);
                    OPEN.set(back);
                    let result = carried(&root).map(|carried| carried.pack);
                    system::CHECKED.set(|_| {});
                    OPEN.set(|| {});
                    assert!(SEEN.get() >= 2, "{n} {turn}");
                    back();
                    assert!(!AWAY.get(), "{n} {turn}");
                    let secret = |pack: &Vec<u8>| pack.windows(6).any(|w| w == b"secret");
                    assert!(!result.as_ref().is_ok_and(secret), "{n} {turn}");
                }
                // Left alone it goes in.
                assert!(carried(&root).unwrap().pack.ends_with(b"old"));
                fs::remove_dir_all(base).unwrap();
            }
        }

        /// The same file with one name, but something about it changed: before it
        /// was opened, or while it was open.
        #[cfg(unix)]
        #[test]
        fn a_file_that_changes_during_the_build_does_not_go_in() {
            fn change() {
                let (name, other) = (of("p/b"), of("other"));
                fs::hard_link(&name, &other).unwrap();
                fs::remove_file(other).unwrap();
            }
            fn looked(path: &Path) {
                thread_local!(static SEEN: Cell<usize> = const { Cell::new(0) });
                // The second look is the last one before the file is opened.
                if path.ends_with("b") {
                    SEEN.set(SEEN.get() + 1);
                    if SEEN.get() == 2 {
                        change();
                    }
                }
            }
            for (n, before) in [true, false].into_iter().enumerate() {
                let base = fs::canonicalize(std::env::temp_dir()).unwrap();
                let base = base.join(format!("ks-changed-{}-{n}", std::process::id()));
                let root = base.join("p");
                fs::create_dir_all(&root).unwrap();
                fs::write(root.join("b"), "old").unwrap();
                fs::write(root.join("kscript.json"), r#"{"build":{"files":["b"]}}"#).unwrap();
                BASE.set(base.clone());
                // Some systems count the time of a change in steps.
                std::thread::sleep(std::time::Duration::from_millis(100));
                if before {
                    system::CHECKED.set(looked);
                } else {
                    OPEN.set(change);
                }
                let result = carried(&root).map(|carried| carried.pack);
                system::CHECKED.set(|_| {});
                OPEN.set(|| {});
                assert_eq!(result.unwrap_err()["reason"], "changed", "{before}");
                // Left alone it goes in.
                assert!(carried(&root).unwrap().pack.ends_with(b"old"));
                fs::remove_dir_all(base).unwrap();
            }
        }

        /// `a` has been read and checked. While `b` is read, another file takes
        /// the name of `a`.
        #[cfg(unix)]
        #[test]
        fn a_name_that_leads_elsewhere_after_the_read_stops_the_build() {
            fn take() {
                thread_local!(static SEEN: Cell<usize> = const { Cell::new(0) });
                SEEN.set(SEEN.get() + 1);
                if SEEN.get() == 2 {
                    fs::write(of("new"), "new").unwrap();
                    fs::rename(of("new"), of("p/a")).unwrap();
                }
            }
            let base = fs::canonicalize(std::env::temp_dir()).unwrap();
            let base = base.join(format!("ks-later-{}", std::process::id()));
            let root = base.join("p");
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("a"), "one").unwrap();
            fs::write(root.join("b"), "two").unwrap();
            fs::write(
                root.join("kscript.json"),
                r#"{"build":{"files":["a","b"]}}"#,
            )
            .unwrap();
            BASE.set(base.clone());
            OPEN.set(take);
            let result = carried(&root).map(|carried| carried.pack);
            OPEN.set(|| {});
            fs::remove_dir_all(base).unwrap();
            let error = result.unwrap_err();
            assert_eq!(error["reason"], "changed");
            assert_eq!(error["path"], "a");
        }

        /// While a file is open for the build, Windows takes no name from it.
        #[cfg(windows)]
        #[test]
        fn a_file_keeps_its_name_while_it_is_read() {
            thread_local!(static KEPT: Cell<bool> = const { Cell::new(false) });
            fn take() {
                KEPT.set(fs::remove_file(of("p/b")).is_err());
            }
            let base = fs::canonicalize(std::env::temp_dir()).unwrap();
            let base = base.join(format!("ks-kept-{}", std::process::id()));
            let root = base.join("p");
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("b"), "old").unwrap();
            fs::write(root.join("kscript.json"), r#"{"build":{"files":["b"]}}"#).unwrap();
            BASE.set(base.clone());
            OPEN.set(take);
            let result = carried(&root).map(|carried| carried.pack);
            OPEN.set(|| {});
            fs::remove_dir_all(base).unwrap();
            assert!(KEPT.get());
            assert!(result.unwrap().ends_with(b"old"));
        }

        #[test]
        fn a_pack_lists_each_file_with_its_lengths() {
            let root = std::env::temp_dir().join(format!("ks-pack-{}", std::process::id()));
            fs::create_dir_all(root.join("d")).unwrap();
            let root = fs::canonicalize(root).unwrap();
            fs::write(
                root.join("kscript.json"),
                r#"{"build":{"files":["d","d/b"]}}"#,
            )
            .unwrap();
            fs::write(root.join("d/b"), "two").unwrap();
            fs::write(root.join("d/a"), "").unwrap();
            let pack = carried(&root).unwrap().pack;
            assert_eq!(
                pack,
                b"\x02\0\0\0\x03\0\0\0\0\0\0\0d/a\x03\0\0\0\x03\0\0\0d/btwo"
            );
            fs::remove_dir_all(root).unwrap();
        }
    }
}
