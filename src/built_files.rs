//! `build.files` of kscript.json: the files that a built program carries. Only
//! what is listed goes in. A name that could mean another file, a link and what
//! a project keeps for itself are refused and never guessed at.
use crate::{Result, diagnostic};
use serde_json::Value;
use std::{fs, io, path::Path};

/// The `files` of `build`, as written.
fn listed(root: &Path) -> Result<Vec<String>> {
    let text = match fs::read_to_string(root.join("kscript.json")) {
        Ok(text) => text,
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
        "many" => "goes past 256 names in the list, 4096 files and folders, or 32 deep",
        "size" => "goes past 16 MB, the most a built program holds",
        _ => "could not be read",
    };
    let mut error = diagnostic("KS_BUILD", &format!("build.files: {path:?} {why}"));
    error["reason"] = reason.into();
    error["path"] = path.into();
    error
}

#[cfg(feature = "fast-build")]
pub(crate) use carried::{carried, display};

#[cfg(feature = "fast-build")]
mod carried {
    use super::*;
    use crate::{image_codec::LIMIT, json::json, modules::local_path, system, terminal};
    use std::{collections::BTreeMap, io::Read, path::PathBuf};

    const NAMES: usize = 256;
    const ENTRIES: usize = 4096;
    const DEPTH: usize = 32;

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
    /// and people make of them. `.env.example` only shows the names, and as a
    /// hidden file stays out.
    fn private(name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let name = name
            .trim_start_matches('#')
            .trim_end_matches(['#', '~', '.', ' ']);
        let env = |part: &str| {
            let more = part.strip_prefix("env");
            let more = more.map(|more| more.strip_prefix("rc").unwrap_or(more));
            more.is_some_and(|more| !more.starts_with(char::is_alphabetic))
        };
        name != ".env.example" && name.split('.').skip(1).any(env)
    }

    /// The way from the project to a file, through folders that are open and no
    /// links. It leads to the same place whatever takes their names meanwhile.
    struct Way {
        file: system::Place,
        /// Windows renames and deletes no folder that is open like this.
        #[cfg(windows)]
        _folders: Vec<fs::File>,
    }

    impl Way {
        fn to(root: &Path, name: &str) -> system::Checked<Self> {
            let mut file = system::Place::new(root.to_owned());
            #[cfg(windows)]
            let mut folders = vec![held(&file)?];
            let mut parts = name.split('/').peekable();
            while let Some(part) = parts.next() {
                file = file.below(part);
                if parts.peek().is_some() {
                    file.enter()?;
                    #[cfg(windows)]
                    folders.push(held(&file)?);
                }
            }
            Ok(Self {
                file,
                #[cfg(windows)]
                _folders: folders,
            })
        }
    }

    /// Opens a folder, and no link, so that it keeps its name.
    #[cfg(windows)]
    fn held(path: &Path) -> system::Checked<fs::File> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        const SHARE_READ_WRITE: u32 = 3;
        const FOLDER_ITSELF: u32 = 0x0220_0000;
        const REPARSE_POINT: u32 = 0x400;
        let mut options = fs::OpenOptions::new();
        options.read(true).share_mode(SHARE_READ_WRITE);
        let folder = options.custom_flags(FOLDER_ITSELF).open(path);
        let folder = folder.map_err(system::since)?;
        let meta = folder.metadata().map_err(system::since)?;
        let plain = meta.is_dir() && meta.file_attributes() & REPARSE_POINT == 0;
        plain.then_some(folder).ok_or(system::MOVED)
    }

    struct Found {
        /// The project, without links on the way.
        root: PathBuf,
        files: BTreeMap<String, Vec<u8>>,
        left_out: Vec<String>,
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
        fn listed(&mut self, root: &Path, given: &str) -> Result<()> {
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
            let mut at = root.to_owned();
            for part in &parts {
                // A disk can open a file under other names too: with other
                // case, or with a short one.
                let spelt = fs::read_dir(&at).is_ok_and(|mut all| {
                    all.any(|entry| entry.is_ok_and(|entry| entry.file_name() == *part))
                });
                if !spelt {
                    return no("missing");
                }
                at.push(part);
                looked_at(&at, given)?;
            }
            self.walk(&at, name, parts.len())
        }

        fn walk(&mut self, at: &Path, name: &str, depth: usize) -> Result<()> {
            self.count(name)?;
            let meta = looked_at(at, name)?;
            if !meta.is_dir() {
                return self.file(at, name, &meta);
            }
            if depth >= DEPTH {
                return Err(refused("many", name));
            }
            let read = || refused("read", name);
            let mut all = Vec::new();
            for entry in fs::read_dir(at).map_err(|_| read())? {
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
                self.walk(&at.join(own), &below, depth + 1)?;
            }
            Ok(())
        }

        fn file(&mut self, at: &Path, name: &str, meta: &system::Found) -> Result<()> {
            if !meta.is_file() {
                return Err(refused("special", name));
            }
            // A second name can be outside the project.
            if !meta.regular() {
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
            let link = |_| refused("link", name);
            let from = Way::to(&self.root, name).map_err(link)?;
            let read = fs::OpenOptions::new().read(true).clone();
            let (file, _opened) =
                system::open(&from.file, &read, meta).map_err(|_| refused("read", name))?;
            // The file that was looked at, not another that took its name.
            #[cfg(unix)]
            if !system::same(&_opened, meta) {
                return Err(refused("read", name));
            }
            // Asked of what is open and read below, never of the name again.
            #[cfg(windows)]
            if kscript_meter::links::links(&file) != Some(1) {
                return Err(refused("link", name));
            }
            #[cfg(test)]
            tests::OPEN.get()();
            // Where a folder cannot be held there is only its name.
            if !fs::canonicalize(at).is_ok_and(|real| real == at) {
                return Err(refused("link", name));
            }
            let mut bytes = Vec::with_capacity(meta.len() as usize);
            file.take(room as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| refused("read", name))?;
            self.room = room.checked_sub(bytes.len()).ok_or_else(size)?;
            self.files.insert(name.to_owned(), bytes);
            Ok(())
        }
    }

    /// What is at a path itself, which is never a link.
    fn looked_at(at: &Path, name: &str) -> Result<system::Found> {
        system::metadata(at).map_err(|_| refused("link", name))
    }

    pub(crate) fn carried(root: &Path) -> Result<Carried> {
        let names = listed(root)?;
        if let Some(more) = names.get(NAMES) {
            return Err(refused("many", more));
        }
        if names.is_empty() {
            return Ok(Carried::default());
        }
        let root = fs::canonicalize(root).map_err(|_| refused("read", "."))?;
        let mut found = Found {
            root: root.clone(),
            files: BTreeMap::new(),
            left_out: vec![],
            room: LIMIT - 4,
            entries: ENTRIES,
        };
        for name in &names {
            found.listed(&root, name)?;
        }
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

        #[test]
        fn a_name_of_settings_is_known_in_every_form() {
            for name in [
                ".env",
                ".ENV",
                ".env.local",
                ".env.d",
                ".env~",
                ".env ",
                ".env-live",
                ".env_live",
                ".envrc",
                ".#.env",
                "#.env#",
                "live.env",
                "live.ENV",
                "live.env~",
                "live.env.bak",
                "live.env.",
                "live.env2",
                "live.envrc-old",
            ] {
                assert!(private(name), "{name}");
            }
            for name in [
                ".env.example",
                "env",
                "env.d.ts",
                "environment.md",
                "a.environment",
                "rates.csv",
                ".gitignore",
            ] {
                assert!(!private(name), "{name}");
            }
        }

        /// The check has seen `d` and `d/b`. Then another takes its place.
        #[cfg(unix)]
        #[test]
        fn what_takes_the_place_of_a_checked_path_does_not_go_in() {
            use std::os::unix::fs::symlink;
            fn away(path: &Path) -> PathBuf {
                path.ancestors().nth(2).unwrap().join("away")
            }
            fn file(path: &Path) {
                if path.ends_with("p/d/b") {
                    // Both are there at once, so it has a number of its own.
                    let new = away(path).with_file_name("new");
                    fs::write(&new, "new").unwrap();
                    fs::rename(new, path).unwrap();
                }
            }
            fn linked(path: &Path) {
                if path.ends_with("p/d/b") {
                    let _ = fs::remove_file(path);
                    symlink(path.ancestors().nth(3).unwrap().join("away/b"), path).unwrap();
                }
            }
            fn folder(path: &Path) {
                if path.ends_with("p/d") && !path.is_symlink() {
                    fs::remove_dir_all(path).unwrap();
                    symlink(away(path), path).unwrap();
                }
            }
            // The second check of a listed folder is the last one before it is read.
            fn later(path: &Path) {
                thread_local!(static SEEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
                if path.ends_with("p/d") && SEEN.replace(true) {
                    folder(path);
                }
            }
            for (n, listed) in ["d", "d/b"].into_iter().enumerate() {
                for (m, swap) in [file, linked, folder, later].into_iter().enumerate() {
                    let base = std::env::temp_dir()
                        .join(format!("ks-swap-{}-{n}-{m}", std::process::id()));
                    let root = base.join("p");
                    fs::create_dir_all(root.join("d")).unwrap();
                    fs::create_dir_all(base.join("away")).unwrap();
                    fs::write(base.join("away/b"), "secret").unwrap();
                    fs::write(root.join("d/b"), "old").unwrap();
                    let list = json!({"build":{"files":[listed]}}).to_string();
                    fs::write(root.join("kscript.json"), list).unwrap();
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

        /// `d` is another folder while its file is looked at and opened, and
        /// itself again before the last check.
        #[test]
        fn a_folder_that_is_swapped_there_and_back_gives_only_its_own_files() {
            thread_local! {
                static BASE: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) };
                static SEEN: Cell<usize> = const { Cell::new(0) };
                static AWAY: Cell<bool> = const { Cell::new(false) };
            }
            /// Windows can refuse, and then nothing was swapped.
            fn swap(from: &str, to: &str) {
                let away = AWAY.get();
                BASE.with_borrow(|base| {
                    let (d, from, to) = (base.join("p/d"), base.join(from), base.join(to));
                    if fs::rename(&d, &to).is_ok() {
                        match fs::rename(&from, &d) {
                            Ok(()) => AWAY.set(!away),
                            Err(_) => fs::rename(&to, &d).unwrap(),
                        }
                    }
                });
            }
            fn there(path: &Path) {
                if path.ends_with("p/d") {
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
            let base = fs::canonicalize(std::env::temp_dir()).unwrap();
            let base = base.join(format!("ks-there-{}", std::process::id()));
            let root = base.join("p");
            fs::create_dir_all(root.join("d")).unwrap();
            fs::create_dir_all(base.join("away")).unwrap();
            fs::write(base.join("away/b"), "secret").unwrap();
            fs::write(root.join("d/b"), "old").unwrap();
            fs::write(root.join("kscript.json"), r#"{"build":{"files":["d"]}}"#).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(base.join("away"), base.join("link")).unwrap();
            #[cfg(windows)]
            {
                // The usual form: `mklink` takes no long one.
                let usual = |name: &str| {
                    let path = base.join(name).to_str().unwrap().to_owned();
                    path.strip_prefix(r"\\?\")
                        .map_or(path.clone(), str::to_owned)
                };
                let made = std::process::Command::new("cmd")
                    .args(["/d", "/c", "mklink", "/J", &usual("link"), &usual("away")])
                    .output()
                    .unwrap();
                assert!(made.status.success(), "{made:?}");
            }
            BASE.set(base.clone());
            for turn in 0..50 {
                SEEN.set(0);
                system::CHECKED.set(there);
                OPEN.set(back);
                let result = carried(&root).map(|carried| carried.pack);
                system::CHECKED.set(|_| {});
                OPEN.set(|| {});
                assert!(SEEN.get() >= 2, "{turn}");
                back();
                assert!(!AWAY.get(), "{turn}");
                let secret = |pack: &Vec<u8>| pack.windows(6).any(|w| w == b"secret");
                assert!(!result.as_ref().is_ok_and(secret), "{turn}");
            }
            // Left alone it goes in.
            assert!(carried(&root).unwrap().pack.ends_with(b"old"));
            fs::remove_dir_all(base).unwrap();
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
