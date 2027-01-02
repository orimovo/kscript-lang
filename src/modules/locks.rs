//! The locks of a project, beside its kscript.json: the version and the digests
//! of every package file, and the digest of kscript.json. `kscript.lock` is
//! that of production, `kscript.dev.lock` that of development and the tests.
//! A lock holds no right. A plain run writes it, and `--locked` wants it exact.
use super::*;
use serde_json::Map;
use std::io::Write as _;

type Names = BTreeSet<String>;
type Files = Map<String, Value>;

const LIMIT: usize = 4 * 1024 * 1024;
/// The key of a file of a library of the store.
const STORE: &str = "store:";

/// What a command does with a lock.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mode {
    /// The lock must be there and hold what the program loads.
    Locked,
    /// As `Locked`, but a project need not have a lock.
    IfPresent,
    /// The lock is written to hold what the program loads.
    Refresh,
}

/// What a program or the tests load.
#[derive(Default, Clone)]
pub(crate) struct Reached {
    /// The digest of the application manifest. None without one, and for the
    /// test of a library, which does not see it.
    manifest: Option<Value>,
    /// The record of each package file.
    files: Files,
    names: Names,
    /// The rights that the signed list adds to each package, in words.
    listed: BTreeMap<String, String>,
}

#[cfg(feature = "ide")]
impl Reached {
    pub(crate) fn holds(&self, package: &str) -> bool {
        self.names.contains(package)
    }
}

pub(crate) fn file_name(dev: bool) -> &'static str {
    if dev {
        "kscript.dev.lock"
    } else {
        "kscript.lock"
    }
}

pub(super) fn lock_path(root: &Path, p: &Path) -> Result<String> {
    p.strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .map(|s| s.replace('\\', "/"))
        .ok_or_else(denied)
}

/// The name of a module's file in a lock. A library of the store is named, not
/// placed: its folder may move.
fn lock_key(root: &Path, module: &Module) -> Result<String> {
    let at = lock_path(root, &module.path)?;
    let manifest = module.manifest.as_deref();
    let Some(manifest) = manifest.filter(|m| module.package && m.get("stored").is_some()) else {
        return Ok(at);
    };
    let inside = at.split_once("/files/").ok_or_else(denied)?.1;
    let name = manifest["name"].as_str().unwrap_or_default();
    Ok(format!("{STORE}{name}/{inside}"))
}

/// The text of a file of the project. `{:#}` is `to_string_pretty` of serde_json
/// without a second writer.
pub(super) fn canonical(data: &Value) -> String {
    format!("{data:#}\n")
}

#[test]
fn a_file_of_the_project_is_written_as_serde_json_does() {
    let odd = "\u{0}\u{1f}\u{7f}\"\\/\n\t\u{2028}é日😀";
    let mut deep = json!({});
    for at in 0..100 {
        deep = json!({"list": [deep, [], {}, [[]]], "at": at});
    }
    for data in [
        json!(null),
        json!([]),
        json!({}),
        json!(""),
        json!({"": [true, false, null, -1, u64::MAX, i64::MIN, 0.1, -0.0, 1e300]}),
        json!({odd: odd, "b": [odd], "a": {}}),
        json!("x".repeat(100_000)),
        json!((0..5000).collect::<Vec<_>>()),
        deep,
    ] {
        let plain = serde_json::to_string_pretty(&data).unwrap() + "\n";
        assert!(canonical(&data) == plain);
    }
}

impl Reached {
    pub(crate) fn of(modules: &[Module]) -> Result<Self> {
        let project = &modules[0].project;
        let mut found = Self::default();
        if !project.library {
            let manifest = modules[0].pinned_manifest();
            found.manifest = manifest.map(|m| json!(digest(&m.to_string())));
        }
        for m in modules.iter().filter(|m| m.package) {
            let manifest = m.manifest.as_deref().ok_or_else(manifest_error)?;
            let locked = m.pinned_manifest().ok_or_else(manifest_error)?;
            let mut file = json!({"name":manifest["name"],"version":manifest["version"],
                "manifestSha256":locked["sha256"],"sha256":m.source.lock_digest()});
            if let Some(parts) = locked.get("parts") {
                file["parts"] = parts.clone();
            }
            if let Some(rights) = manifest["listedRights"].as_array() {
                let rights: Vec<_> = rights.iter().filter_map(Value::as_str).collect();
                file["listed"] = json!(listed(&rights));
                let name = manifest["name"].as_str().unwrap_or_default();
                found.listed.insert(name.to_owned(), rights.join(", "));
            }
            found
                .names
                .extend(manifest["name"].as_str().map(str::to_owned));
            if let Some(stored) = manifest.get("stored") {
                file["digest"] = stored["digest"].clone();
                file["size"] = stored["size"].clone();
            }
            found.files.insert(lock_key(&project.root, m)?, file);
        }
        Ok(found)
    }

    /// Adds what another program or test loads.
    #[cfg(feature = "testing")]
    pub(crate) fn join(&mut self, other: Self) {
        self.manifest = self.manifest.take().or(other.manifest);
        self.files.extend(other.files);
        self.names.extend(other.names);
        self.listed.extend(other.listed);
    }
}

/// What a lock holds of the rights that the signed list adds to a package: the
/// SHA-256 of their names in order, with a comma between them.
fn listed(rights: &[&str]) -> String {
    digest(&rights.join(","))
}

/// A build without host support gives no package a right, so it neither
/// compares nor drops what a lock holds of the listed ones.
fn keep_listed(found: &mut Files, held: &Files) {
    if cfg!(feature = "host") {
        return;
    }
    for (path, file) in found {
        if let Some(listed) = held.get(path).and_then(|held| held.get("listed")) {
            file["listed"] = listed.clone();
        }
    }
}

/// Whether two records of a file differ in the listed rights alone.
fn rights_alone(held: &Value, file: &Value) -> bool {
    let without = |record: &Value| {
        let mut record = record.clone();
        if let Some(fields) = record.as_object_mut() {
            fields.remove("listed");
        }
        record
    };
    held["listed"] != file["listed"] && without(held) == without(file)
}

#[derive(Default)]
struct Lock {
    manifest: Value,
    files: Files,
    dev: bool,
}

impl Lock {
    /// Reads a lock as this tool writes it. A stub, a minified copy, a foreign
    /// file or one from another environment is none.
    fn parse(text: &str, dev: bool) -> Option<Self> {
        let data: Value = serde_json::from_str(text).ok()?;
        let lock = Self {
            manifest: data["manifest"].clone(),
            files: data["files"].as_object()?.clone(),
            dev,
        };
        (lock.text() == *super::lock_text(text)).then_some(lock)
    }

    fn data(&self) -> Value {
        // Only a lock that needs it has the newer form, so no older one drifts.
        let stored = self.files.keys().any(|key| key.starts_with(STORE));
        let version = if stored { 4 } else { 3 };
        let mut data = json!({"schemaVersion":version,"manifest":self.manifest,"files":self.files});
        if self.dev {
            data["environment"] = json!("dev");
        }
        data
    }

    fn text(&self) -> String {
        canonical(&self.data())
    }

    /// Takes over what was loaded. A file that only another program loads stays
    /// while it is there.
    fn take(&mut self, root: &Path, found: &Reached) {
        let there = |path: &str| local_path(path) && root.join(path).symlink_metadata().is_ok();
        // Another program's library of the store stays while kscript.json
        // names it, also before it is on this computer.
        let declared = read(&root.join(MANIFEST), &mut 65536)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or_default();
        let named = |record: &Value| {
            let name = record["name"].as_str().unwrap_or_default();
            ["dependencies", "devDependencies"].iter().any(|field| {
                let pinned = &declared[*field][name]["pin"]["digest"];
                record["digest"].is_string() && *pinned == record["digest"]
            })
        };
        self.files
            .retain(|path, record| match path.starts_with(STORE) {
                true => named(record),
                false => there(path),
            });
        self.files.extend(found.files.clone());
        if let Some(manifest) = &found.manifest {
            self.manifest = manifest.clone();
        }
    }

    fn write(&self, path: &Path) -> Result<()> {
        let text = self.text();
        if text.len() > LIMIT {
            return Err(error("KS_LOCK", text!("Lockfile too large")));
        }
        commit_lock(path, &text)
    }
}

/// The lock at `path`, or none when there is no file. A file that is not a lock
/// is `Some(None)`.
fn stored(path: &Path, dev: bool) -> Result<Option<Option<Lock>>> {
    if !lock_exists(path)? {
        return Ok(None);
    }
    Ok(Some(Lock::parse(&read(path, &mut (LIMIT as u64))?, dev)))
}

/// One writer of the locks at a time, among the processes of a project, so that
/// what another one added is kept. No file stays behind: the folder itself is
/// locked. Without the turn, as for a folder that may not be read, the write
/// goes ahead and fails or not by itself.
#[cfg(not(windows))]
fn turn(root: &Path) -> Option<fs::File> {
    let folder = fs::File::open(root).ok()?;
    folder.lock().ok()?;
    Some(folder)
}

/// Windows locks no folder, so it is a file that only one process has open and
/// that goes when it is closed, also when its process ends early.
#[cfg(windows)]
fn turn(root: &Path) -> Option<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut how = fs::OpenOptions::new();
    how.write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(0x0400_0000);
    let path = root.join(".kscript-lock-turn");
    // A writer is done at once, so who waits this long waits for no writer.
    for _ in 0..5000 {
        match how.open(&path) {
            Ok(file) => return Some(file),
            // Another one has it, or it is being removed.
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Err(_) => break,
        }
    }
    None
}

/// The packages whose record in `old` is not the one that was loaded.
fn replaced<'a>(old: &Files, found: &'a Files) -> BTreeSet<&'a str> {
    let other = |(path, file): (&String, &'a Value)| {
        let name = file["name"].as_str()?;
        let differs = match old.get(path) {
            // The listed rights have a line of their own.
            Some(held) => held != file && !rights_alone(held, file),
            // At another path: the same files in another folder are no news.
            None => old
                .values()
                .any(|held| held["name"] == name && held["version"] != file["version"]),
        };
        differs.then_some(name)
    };
    found.iter().filter_map(other).collect()
}

/// Writes into the lock what a plain run loaded.
fn refresh(project: &Project, dev: bool, found: &Reached) -> Result<()> {
    let path = project.root.join(file_name(dev));
    let merged = |old: Option<Option<Lock>>| {
        let held = old.flatten();
        let before = held.as_ref().map(Lock::text);
        let mut lock = held.unwrap_or_default();
        let lost: Vec<String> = replaced(&lock.files, &found.files)
            .into_iter()
            .map(str::to_owned)
            .collect();
        lock.dev = dev;
        let changed: Names = (found.files.iter().filter(|_| cfg!(feature = "host")))
            .filter(|(path, file)| {
                let held = lock.files.get(*path);
                held.is_some_and(|held| held["listed"] != file["listed"])
            })
            .filter_map(|(_, file)| file["name"].as_str().map(str::to_owned))
            .collect();
        let mut kept = found.clone();
        keep_listed(&mut kept.files, &lock.files);
        lock.take(&project.root, &kept);
        (before != Some(lock.text())).then_some((lock, lost, changed))
    };
    let old = stored(&path, dev)?;
    // A project that loads no package needs no lock of its own accord.
    if old.is_none() && found.files.is_empty() || merged(old).is_none() {
        return Ok(());
    }
    // Read again, now that nobody else writes.
    let _turn = turn(&project.root);
    let Some((lock, lost, changed)) = merged(stored(&path, dev)?) else {
        return Ok(());
    };
    // Nothing here rests on the lock, so a read-only checkout runs.
    if lock.write(&path).is_err() {
        return Ok(());
    }
    if !lost.is_empty() {
        let _ = writeln!(
            std::io::stderr(),
            "kscript: {} now holds other contents of {}",
            file_name(dev),
            lost.join(", ")
        );
    }
    for name in changed {
        let rights = found.listed.get(&name).map_or("nothing", String::as_str);
        let _ = writeln!(
            std::io::stderr(),
            "kscript: the signed list now gives {name} {rights}"
        );
    }
    Ok(())
}

/// The command that writes the lock for a program, or for the tests.
fn command(program: Option<&str>, dev: bool) -> String {
    let mut text = "kscript lock".to_owned();
    let Some(program) = program else {
        return text + " --tests";
    };
    if !program.is_empty() {
        text.push(' ');
        text.push_str(program);
    }
    if dev {
        // Without the flag it writes the other lock, and this one still differs.
        text.push_str(" --env dev");
    }
    text
}

/// A lock that is not exact: the file at fault, the kind of difference and the
/// command that writes it again.
fn drift(dev: bool, command: &str, at: Option<(&str, &str)>) -> Value {
    let mut e = error(
        "KS_LOCK_DRIFT",
        &format!(
            "The project differs from {}. Review the change before writing it again",
            file_name(dev)
        ),
    );
    if let Some((package, fix)) = at {
        e["package"] = json!(package);
        e["fix"] = json!(fix);
    }
    e["help"] = json!(format!("Review the change, then run {command}"));
    e
}

/// Holds a program against the project's lock, or writes the lock, from the
/// bytes that were parsed and not a second read of files that may have changed.
pub(crate) fn verify(modules: &[Module], test: bool, mode: Mode) -> Result<()> {
    let (project, dev) = (&*modules[0].project, modules[0].dev);
    let path = project.root.join(file_name(dev));
    let program = lock_path(&project.root, &modules[0].path)?;
    let mut found = Reached::of(modules)?;
    if mode == Mode::Refresh {
        return refresh(project, dev, &found);
    }
    let old = stored(&path, dev)?;
    let main = project.main() == Some(&program);
    let tests = test && !project.library;
    let command = command((!tests).then_some(if main { "" } else { &program }), dev);
    let Some(lock) = old else {
        if mode == Mode::IfPresent {
            return Ok(());
        }
        let name = file_name(dev);
        let mut e = error("KS_LOCK_MISSING", &format!("The project has no {name}"));
        e["help"] = json!(format!("Review the project, then run {command}"));
        return Err(e);
    };
    let Some(lock) = lock else {
        return Err(drift(dev, &command, None));
    };
    let manifest = found.manifest.as_ref();
    if manifest.is_some_and(|held| *held != lock.manifest) {
        let at = Some(("kscript.json", "manifest-changed"));
        return Err(drift(dev, &command, at));
    }
    keep_listed(&mut found.files, &lock.files);
    // Name the first package file that differs, so the fix is clear.
    for (path, file) in &found.files {
        if lock.files.get(path) != Some(file) {
            if lock
                .files
                .get(path)
                .is_some_and(|held| rights_alone(held, file))
            {
                let mut e = drift(dev, &command, Some((path, "rights-changed")));
                let name = file["name"].as_str().unwrap_or_default();
                let now = found.listed.get(name).map_or("nothing", String::as_str);
                e["help"] = json!(format!(
                    "The signed list of this kscript gives {name} {now}, not what the lock \
                     holds. Review it, then run {command}"
                ));
                return Err(e);
            }
            let known = lock.files.values().any(|held| held["name"] == file["name"]);
            let fix = if known {
                "package-changed"
            } else {
                "package-unlisted"
            };
            return Err(drift(dev, &command, Some((path, fix))));
        }
    }
    Ok(())
}

/// Checks the lock for a command that uses a program. `--locked` fails on any
/// difference. Without it the lock is written.
pub fn lock_auto(modules: &[Module], locked: bool) -> Result<()> {
    let mode = if locked { Mode::Locked } else { Mode::Refresh };
    verify(modules, false, mode)
}

/// Writes the lock of one environment with what was loaded, and says what it
/// holds now.
fn relock(project: &Project, dev: bool, found: &Reached) -> Result<Value> {
    let path = project.root.join(file_name(dev));
    let _turn = turn(&project.root);
    let mut lock = stored(&path, dev)?.flatten().unwrap_or_default();
    lock.dev = dev;
    lock.take(&project.root, found);
    lock.write(&path)?;
    Ok(lock.data())
}

/// `kscript lock` for the main program and `kscript lock FILE` for another.
pub fn lock_program(modules: &[Module]) -> Result<Value> {
    let (project, dev) = (&*modules[0].project, modules[0].dev);
    let program = lock_path(&project.root, &modules[0].path)?;
    let mut found = Reached::of(modules)?;
    let main = project.main() == Some(&program);
    if dev && main {
        with_tests(&project.root, &mut found);
    }
    let mut data = relock(project, dev, &found)?;
    // One `kscript lock` renews the development lock of the project too. The
    // production lock is written by now, so a failure here is reported.
    let other = project.root.join(file_name(true));
    if !dev && main && lock_exists(&other)? {
        let renewed = load(&project.root.join(&program), true)
            .and_then(|graph| Reached::of(&graph))
            .and_then(|mut found| {
                with_tests(&project.root, &mut found);
                relock(project, true, &found)
            });
        data["development"] = match renewed {
            Ok(_) => json!({"renewed": file_name(true)}),
            Err(why) => json!({"kept": file_name(true), "why": why}),
        };
    }
    Ok(data)
}

/// Adds what the tests load, when all of them load. `kscript lock --tests` says
/// why one does not.
#[cfg_attr(not(feature = "testing"), allow(unused_variables))]
fn with_tests(root: &Path, found: &mut Reached) {
    #[cfg(feature = "testing")]
    if let Ok(tests) = crate::test_runner::reached(root) {
        found.join(tests);
    }
}

/// `kscript lock --tests`: what every test file and example of the project
/// loads, in kscript.dev.lock.
#[cfg(feature = "testing")]
pub fn lock_tests(dir: &Path) -> Result<Value> {
    let dir = dir.canonicalize().map_err(|_| denied())?;
    let root = project_root(&dir)?.unwrap_or(&dir).to_owned();
    let found = crate::test_runner::reached(&root)?;
    let app = Package::load(root, None, PathBuf::new())?;
    relock(&Project::of(&app), true, &found)?;
    Ok(json!({"tests":found.names}))
}

/// The locks of a project as `lib update` finds them, before it moves a
/// library. It renews every one of them or none.
#[cfg(feature = "ide")]
pub(super) struct Renewal {
    root: PathBuf,
    /// Each lock that exists: whether it is the development one, and its text.
    locks: Vec<(bool, String)>,
}

#[cfg(feature = "ide")]
impl Renewal {
    pub(super) fn of(app: &Package) -> Self {
        let locks = [false, true].into_iter().filter_map(|dev| {
            let path = app.root.join(file_name(dev));
            // One that cannot be read is there too, and holds nothing.
            let text = match lock_exists(&path) {
                Ok(false) => return None,
                Ok(true) => read(&path, &mut (LIMIT as u64)).unwrap_or_default(),
                Err(_) => String::new(),
            };
            Some((dev, text))
        });
        Self {
            root: app.root.clone(),
            locks: locks.collect(),
        }
    }

    /// What happens to the locks, now that the libraries have moved. `blocked`
    /// is why none can be renewed, when the update knows one already.
    pub(super) fn renew(self, moved: &Names, blocked: Option<Value>) -> Value {
        if self.locks.is_empty() {
            return Value::Null;
        }
        let names: Vec<&str> = self.locks.iter().map(|(dev, _)| file_name(*dev)).collect();
        let why = match blocked.map_or_else(|| self.read_again(moved), Err) {
            Ok(new) => match write_all(&new) {
                Ok(()) => return json!({"renewed": names}),
                Err(_) => json!({"why": "write"}),
            },
            Err(why) => why,
        };
        let run = self.locks.iter().map(|(dev, _)| command(Some(""), *dev));
        let mut kept = why;
        kept["kept"] = json!(names);
        kept["run"] = json!(run.collect::<Vec<_>>());
        kept
    }

    /// Every lock as it would be now, with the main program and the tests read
    /// again.
    fn read_again(&self, moved: &Names) -> Result<Vec<(PathBuf, &str, Lock)>> {
        let failed = |_| json!({"why": "compile"});
        let app = Package::load(self.root.clone(), None, PathBuf::new()).map_err(failed)?;
        let project = Project::of(&app);
        let mut all = vec![];
        for (dev, text) in &self.locks {
            let mut lock = Lock::parse(text, *dev).unwrap_or_default();
            lock.dev = *dev;
            let mut found = match project.main() {
                Some(main) => load(&project.root.join(main), *dev)
                    .and_then(|graph| Reached::of(&graph))
                    .map_err(failed)?,
                None => Reached::default(),
            };
            #[cfg(feature = "testing")]
            if *dev {
                found.join(crate::test_runner::reached(&project.root).map_err(failed)?);
            }
            // What the old version held is not kept beside the new one.
            lock.files
                .retain(|_, file| file["name"].as_str().is_none_or(|n| !moved.contains(n)));
            lock.take(&project.root, &found);
            all.push((project.root.join(file_name(*dev)), text.as_str(), lock));
        }
        Ok(all)
    }
}

/// Writes each lock, or puts back the ones that were written.
#[cfg(feature = "ide")]
fn write_all(locks: &[(PathBuf, &str, Lock)]) -> Result<()> {
    for (at, (path, _, lock)) in locks.iter().enumerate() {
        if let Err(e) = lock.write(path) {
            for (path, old, _) in &locks[..at] {
                commit_lock(path, old)?;
            }
            return Err(e);
        }
    }
    Ok(())
}

/// Follow the graph generated from the parsed sources only after comparing
/// the entire lock. No paths or hashes are taken from an untrusted lockfile.
pub fn why(modules: &[Module], package: &str) -> Result<Value> {
    verify(modules, false, Mode::Locked)?;
    if package != MCP && !identity(package) {
        return Err(error(
            "KS_PACKAGE_ID",
            text!("Use a qualified name such as acme/math"),
        ));
    }
    let files = Reached::of(modules)?.files;
    let missing = || {
        error(
            "KS_PACKAGE_NOT_FOUND",
            text!("No reachable dependency with that name"),
        )
    };
    let name = |m: &Module| {
        m.manifest
            .as_ref()
            .map_or(Value::Null, |v| v["name"].clone())
    };
    if name(&modules[0]) == package {
        return Err(missing());
    }

    // Breadth-first traversal with sorted aliases gives one stable shortest
    // explanation even for shared modules with many possible import chains.
    // Walk the parsed graph: the lock no longer lists the app's own imports,
    // and the comparison above already pinned every package edge in it.
    let mut parents = BTreeMap::new();
    let mut seen = BTreeSet::from([0]);
    let mut queue = VecDeque::from([0]);
    let found = loop {
        let id = queue.pop_front().ok_or_else(missing)?;
        if name(&modules[id]) == package {
            break id;
        }
        for (alias, &child) in &modules[id].imports {
            if seen.insert(child) {
                parents.insert(child, (id, alias));
                queue.push_back(child);
            }
        }
    };
    let root = &modules[0].project.root;
    let entry = lock_key(root, &modules[found])?;
    if !files.contains_key(&entry) {
        return Err(missing());
    }
    let mut chain = Vec::new();
    let mut to = found;
    while let Some(&(from, alias)) = parents.get(&to) {
        let mut edge = json!({
            "from":lock_key(root, &modules[from])?, "alias":alias,
            "to":lock_key(root, &modules[to])?, "package":name(&modules[to])
        });
        // The bundle that offers a member. It is no importer of it.
        let bundle = alias
            .rsplit_once('.')
            .and_then(|(bundle, _)| modules[from].imports.get(bundle));
        if let Some(&bundle) = bundle {
            edge["via"] = name(&modules[bundle]);
        }
        chain.push(edge);
        to = from;
    }
    chain.reverse();
    let manifest = modules[found].pinned_manifest().ok_or_else(missing)?;
    let sources = files.iter().filter(|(_, file)| file["name"] == package);
    let sources = ordered(sources.map(|(path, file)| (path, &file["sha256"])));
    let mut detail = json!({
        "package":package, "version":manifest["version"], "origin":"local",
        "entry":entry, "manifestSha256":manifest["sha256"], "sourceSha256":sources,
        "effectiveGrants":[], "chain":chain
    });
    if let Some(parts) = manifest.get("parts") {
        detail["contractSha256"] = parts.clone();
    }
    #[cfg(feature = "host")]
    if let Some(grants) = manifest.get("hostDelegated") {
        detail["effectiveGrants"] = grants.clone();
    }
    for key in [
        "serviceDelegated",
        "listenDelegated",
        "writeDelegated",
        "editDelegated",
        "handlersDelegated",
    ] {
        if manifest[key] == true {
            detail[key] = json!(true);
        }
    }
    // A version that is not the newest known one is named beside it.
    #[cfg(any(feature = "host", feature = "lsp"))]
    if let Some(name) = manifest["name"]
        .as_str()
        .filter(|n| n.starts_with("kscript/"))
        && let Some(newest) = crate::listed::newest_of(name)
        && manifest["version"] != newest.as_str()
    {
        detail["newest"] = json!(newest);
    }
    // Those that no line of kscript.json gives: the signed list does.
    if let Some(listed) = manifest.get("listedRights") {
        detail["listedRights"] = listed.clone();
    }
    Ok(detail)
}

#[test]
fn the_listed_rights_have_one_text() {
    // SHA-256 of `service,write`.
    let known = "eb33bc2c021e61d82b828cf9978aa8acf11f8ebb078e7c10bd0b16099bc072f0";
    assert_eq!(listed(&["service", "write"]), known);
}

/// A build without host support leaves what a lock holds of the listed rights.
#[test]
fn a_build_without_host_keeps_the_listed_field() {
    let held = json!({"a": {"sha256": "1", "listed": "2"}});
    let mut found = json!({"a": {"sha256": "1"}}).as_object().unwrap().clone();
    keep_listed(&mut found, held.as_object().unwrap());
    let kept = !cfg!(feature = "host");
    assert_eq!(found["a"].get("listed").is_some(), kept);
}
