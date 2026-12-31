//! One change of the packages in `libraries/`: all of it or nothing. New
//! folders wait in `libraries/.change`, the old ones move there, and
//! kscript.json is written last. So it says which state is the true one when
//! the process was killed in between, and the next `kscript lib` command puts
//! the folders in that state.
use super::*;

const WORK: &str = ".change";
const PLAN: &str = "plan.json";

/// Where a project keeps a package.
pub(super) fn folder(id: &str) -> String {
    format!("libraries/{}", slug(id))
}

pub(super) fn slug(id: &str) -> String {
    id.replace('/', "-")
}

/// The last part of a folder's path, which no other package of a change has.
fn name(at: &str) -> &str {
    at.rsplit('/').next().unwrap_or(at)
}

pub(super) fn missing(path: &Path) -> bool {
    matches!(path.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound)
}

/// Why nothing changes: what stands where a library goes is not a copy that
/// KScript wrote, or it was changed since.
pub(super) fn occupied(id: &str, at: &str) -> Value {
    let mut e = error(
        "KS_PACKAGE_CONFLICT",
        "The folder of this library holds something of your own",
    );
    e["package"] = json!(id);
    e["help"] = json!(format!(
        "Nothing was changed. Move {at} elsewhere, then run this again."
    ));
    e["file"] = json!(at);
    e
}

/// A folder that waits: its package, its pin, and whether it stays when the
/// rest of the change fails.
struct Ready {
    id: String,
    pin: Value,
    stays: bool,
    /// Where it goes, from the project.
    at: String,
    /// It replaces a copy that had no pin.
    loose: bool,
    /// The pin of the copy that it may take the place of.
    was: Option<Value>,
}

/// Writes a file of the person's own beside it and puts it in its place, so
/// that a stop or a full disk leaves the old one.
fn replace_file(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let beside = path.with_file_name(format!(".kscript-attributes-{}", std::process::id()));
    let mut file = fs::File::create_new(&beside)?;
    let done = file
        .write_all(text.as_bytes())
        .and_then(|()| match fs::metadata(path) {
            Ok(old) => file.set_permissions(old.permissions()),
            Err(_) => Ok(()),
        })
        .and_then(|()| file.sync_all());
    drop(file);
    let done = done.and_then(|()| fs::rename(&beside, path));
    if done.is_err() {
        let _ = fs::remove_file(beside);
    }
    done
}

/// Refuses anything at `path` but a real folder or nothing.
fn no_link(path: &Path) -> Result<()> {
    match missing(path) || regular(path)?.is_dir() {
        true => Ok(()),
        false => Err(denied()),
    }
}

/// Where a package of the project goes: a web starter has its copies beside
/// kscript.json, everything else is in `libraries/`.
fn home(id: &str, dep: Option<&Dependency>) -> String {
    match dep.and_then(|dep| dep.path.as_ref()) {
        Some(at) if *at == slug(id) => at.clone(),
        _ => folder(id),
    }
}

/// A folder that goes, moved aside before the manifest is written.
struct Gone {
    id: String,
    at: String,
    pin: Value,
    /// It may hold other than what its pin names: the person asked for that.
    changed: bool,
}

// Where a test makes `commit` stop, as a killed process does: 1 after the
// folders moved, 2 after the manifest was written.
#[cfg(test)]
thread_local! {
    pub(crate) static STOP: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub(super) struct Change {
    root: PathBuf,
    work: PathBuf,
    /// Held as long as this process works.
    lock: Option<fs::File>,
    ready: Vec<Ready>,
    gone: Vec<Gone>,
    /// Folders are in neither state, so the next command has to repair them.
    broken: bool,
    /// This command made `libraries/`.
    made: bool,
}

fn busy() -> Value {
    let mut e = error(
        "KS_PACKAGE_CONFLICT",
        "Another kscript lib command is changing this project",
    );
    e["help"] = json!("Wait until it has ended, then run this again.");
    e
}

/// The lock of a work folder, or nothing when another process has it.
fn hold(work: &Path) -> Result<fs::File> {
    let path = work.join("lock");
    let open = || {
        if !missing(&path) && !regular(&path)?.is_file() {
            return Err(denied());
        }
        let mut options = fs::OpenOptions::new();
        let options = options.create(true).truncate(false).write(true);
        options.open(&path).map_err(|_| busy())
    };
    let file = open()?;
    file.try_lock().map_err(|_| busy())?;
    // The one before may have removed this file while we waited for it. Then
    // the file at the path is another one, and nobody holds it.
    if open()?.try_lock().is_ok() {
        return Err(busy());
    }
    Ok(file)
}

/// The files of a folder that holds exactly what its pin names, or its line for
/// a package from GitHub.
pub(super) fn untouched(place: &Path, pin: &Value) -> Option<Vec<String>> {
    // Never delete through a link.
    for folder in [place.parent()?, place, &place.join("src")] {
        regular(folder).ok().filter(|meta| meta.is_dir())?;
    }
    let text = |name: &str| read(&place.join(name), &mut (4 * 1024 * 1024)).ok();
    let manifest = text(MANIFEST)?;
    let info: Value = serde_json::from_str(&manifest).ok()?;
    let mut files = vec!["src/index.kscript".to_owned()];
    files.extend(part_names(&info).ok()?.into_iter().map(str::to_owned));
    let parts: Vec<String> = files[1..].iter().map(|f| text(f)).collect::<Option<_>>()?;
    let source = package_digest(&text(&files[0])?, &parts);
    let manifest = digest(&manifest);
    let same = match pin.get("sha256") {
        Some(all) => *all == publisher::sha256(&manifest, &source),
        None => pin["manifestSha256"] == manifest && pin["sourceSha256"] == source,
    };
    files.push(MANIFEST.into());
    same.then_some(files)
}

/// `untouched`, and nothing else is in the folder.
pub(super) fn exact(place: &Path, pin: &Value) -> bool {
    let Some(files) = untouched(place, pin) else {
        return false;
    };
    // Finder leaves its own file in every folder that it shows.
    let count = |dir: &Path| {
        let own = |item: &fs::DirEntry| item.file_name() != ".DS_Store";
        fs::read_dir(dir).map_or(0, |items| items.flatten().filter(own).count())
    };
    // The manifest is beside `src`, the others are in it. A package from git
    // may have its licence there too.
    let licence = pin["commit"].is_string() && place.join("LICENSE").is_file();
    count(place) == 2 + usize::from(licence) && count(&place.join("src")) == files.len() - 1
}

impl Change {
    /// Starts a change, after the repair of one that did not end.
    pub(super) fn begin(root: &Path) -> Result<Self> {
        let made = missing(&root.join("libraries"));
        let libs = dir(root, "libraries")?;
        let work = dir(&libs, WORK)?;
        let mut change = Self {
            root: root.to_owned(),
            lock: Some(hold(&work)?),
            work,
            ready: vec![],
            gone: vec![],
            broken: true,
            made,
        };
        change.repair()?;
        change.broken = false;
        Ok(change)
    }

    /// Repairs a change that did not end, and starts none.
    pub(super) fn recover(root: &Path) -> Result<()> {
        if !missing(&root.join("libraries").join(WORK)) {
            Self::begin(root)?;
        }
        Ok(())
    }

    /// Where the folder that was at `at` waits.
    fn old(&self, at: &str) -> PathBuf {
        self.work.join("old").join(name(at))
    }

    /// Where the new folder of a package waits.
    fn waits(&self, at: &str) -> PathBuf {
        self.work.join("new").join(name(at))
    }

    /// Whether a package may be written to `at`: nothing is there, or it is
    /// exactly the copy that `was` records.
    fn free(&self, id: &str, at: &str, was: Option<&Value>) -> Result<()> {
        let place = self.root.join(at);
        match missing(&place) || was.is_some_and(|pin| exact(&place, pin)) {
            true => Ok(()),
            false => Err(occupied(id, at)),
        }
    }

    /// Writes a package where nothing reads it yet. `had` is its declaration
    /// before a change that replaces it, and `was` the pin of the copy it has.
    pub(super) fn stage(
        &mut self,
        release: &install::Release,
        stays: bool,
        had: Option<&Dependency>,
        was: Option<&Value>,
    ) -> Result<()> {
        let at = home(&release.id, had);
        let pin = release.declaration()["pin"].take();
        let loose = had.is_some_and(|dep| dep.pin.is_none());
        self.place(&release.id, at, pin, &release.files()?, stays, loose, was)
    }

    /// `stage` for the files of any package, which goes to `at`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place(
        &mut self,
        id: &str,
        at: String,
        pin: Value,
        files: &[(&str, &str)],
        stays: bool,
        loose: bool,
        was: Option<&Value>,
    ) -> Result<()> {
        self.free(id, &at, was)?;
        let new = dir(&self.work, "new")?;
        let place = dir(&new, name(&at))?;
        dir(&place, "src")?;
        for (file, text) in files {
            store(&place.join(file), text.as_bytes())?;
        }
        let id = id.to_owned();
        self.ready.push(Ready {
            id,
            pin,
            stays,
            at,
            loose,
            was: was.cloned(),
        });
        Ok(())
    }

    /// Adds to `.gitattributes` the lines that keep Git from changing the bytes
    /// of the copies that wait: without one, Git changes line ends on Windows
    /// and the pin no longer holds. In Git the last line that matches wins, so
    /// each one goes after every line that names all files.
    pub(super) fn keep_line_ends(&self, root: &Path) -> Result<()> {
        let folders: BTreeSet<String> = self
            .ready
            .iter()
            .map(|ready| match ready.at.split_once('/') {
                Some(("libraries", _)) => "libraries/** -text".to_owned(),
                _ => format!("{}/** -text", ready.at),
            })
            .collect();
        if folders.is_empty() {
            return Ok(());
        }
        let path = root.join(".gitattributes");
        let unfit = || {
            let mut e = error(
                "KS_PACKAGE_CONFLICT",
                "KScript cannot add its lines to .gitattributes",
            );
            e["help"] = json!(
                "Nothing was changed. Make it a plain UTF-8 file of at most 64 KiB that can be written, then run this again."
            );
            e["file"] = json!(".gitattributes");
            e
        };
        let old = match missing(&path) {
            true => String::new(),
            false => read(&path, &mut (64 * 1024)).map_err(|_| unfit())?,
        };
        let mut text = old.clone();
        for line in folders {
            let lines: Vec<&str> = text.lines().map(str::trim).collect();
            let at = lines.iter().rposition(|held| *held == line);
            let all = |held: &&str| matches!(held.split_whitespace().next(), Some("*" | "**"));
            if at.is_some_and(|at| !lines[at..].iter().any(all)) {
                continue;
            }
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&line);
            text.push('\n');
        }
        if text == old {
            return Ok(());
        }
        replace_file(&path, &text).map_err(|_| unfit())
    }

    /// Takes back the lines of `keep_line_ends` for folders that are gone, and
    /// the file when nothing else is in it. A file it cannot read or write
    /// stays, which changes no library.
    #[cfg(feature = "host")]
    pub(super) fn drop_line_ends(root: &Path, lines: &[String]) {
        let path = root.join(".gitattributes");
        let Ok(old) = read(&path, &mut (64 * 1024)) else {
            return;
        };
        let rest = old.split_inclusive('\n');
        let rest = rest.filter(|held| !lines.iter().any(|line| held.trim() == line));
        let text: String = rest.collect();
        if text == old {
            return;
        }
        let _ = match text.is_empty() {
            true => fs::remove_file(&path),
            false => replace_file(&path, &text),
        };
    }

    /// Lets `app` find the packages that wait, in memory only.
    pub(super) fn show(&self, app: &mut Package) {
        for Ready { id, at, .. } in &self.ready {
            if let Some(dep) = app.dependencies.get_mut(id) {
                dep.path = Some(format!("libraries/{WORK}/new/{}", name(at)));
            }
        }
    }

    /// An error of a file that waits, told for the place it will have.
    pub(super) fn named(&self, mut e: Value) -> Value {
        for mistake in e
            .get_mut("also")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            *mistake = self.named(mistake.take());
        }
        let new = self.work.join("new");
        let new = new.canonicalize().unwrap_or(new);
        let Some(file) = e["file"].as_str().map(PathBuf::from) else {
            return e;
        };
        if let Ok(rest) = file.strip_prefix(&new) {
            let mut parts = rest.components();
            let first = parts.next().map(|part| part.as_os_str().to_owned());
            let ready = self
                .ready
                .iter()
                .find(|r| first.as_deref() == Some(name(&r.at).as_ref()));
            // The line is read here: soon another file has this name.
            crate::codes::enrich(&mut e);
            if let Some(fields) = e.as_object_mut() {
                fields.remove("start");
                fields.remove("end");
            }
            let at = ready.map_or_else(
                || Path::new("libraries").join(rest),
                |ready| Path::new(&ready.at).join(parts.as_path()),
            );
            e["file"] = json!(at.to_string_lossy());
        }
        e
    }

    /// The folder of a package goes when the change is committed. Unless
    /// `changed`, it has to be exactly what `pin` records.
    #[cfg(feature = "host")]
    pub(super) fn remove(&mut self, id: &str, at: String, pin: Value, changed: bool) {
        let id = id.to_owned();
        self.gone.push(Gone {
            id,
            at,
            pin,
            changed,
        });
    }

    /// Puts the packages in place and writes the manifest, or neither.
    pub(super) fn commit(mut self, data: &Value, omit: &[String]) -> Result<()> {
        // Every folder again, before the first one moves.
        for Ready { id, at, was, .. } in &self.ready {
            self.free(id, at, was.as_ref())?;
        }
        let plan = self.ready.iter();
        let plan = plan.map(|r| json!({"id": r.id, "at": r.at, "pin": r.pin, "loose": r.loose}));
        let gone = self.gone.iter();
        let gone = gone.map(|g| json!({"id": g.id, "at": g.at, "pin": g.pin, "gone": true}));
        let plan = json!(plan.chain(gone).collect::<Vec<_>>());
        store(&self.work.join(PLAN), plan.to_string().as_bytes())?;
        self.broken = true;
        let done = self.replace();
        #[cfg(test)]
        if STOP.get() == 1 {
            return Err(denied());
        }
        let done = done.and_then(|()| install::publish(&self.root, data, omit));
        #[cfg(test)]
        if STOP.get() == 2 {
            return Err(denied());
        }
        if done.is_err() {
            self.undo()?;
        }
        self.broken = false;
        done
    }

    fn replace(&self) -> Result<()> {
        for Ready { id, at, was, .. } in &self.ready {
            // One may have come since the first look.
            self.free(id, at, was.as_ref())?;
            let place = self.root.join(at);
            if !missing(&place) {
                dir(&self.work, "old")?;
                fs::rename(&place, self.old(at)).map_err(|_| denied())?;
            }
            fs::rename(self.waits(at), &place).map_err(|_| denied())?;
        }
        for Gone {
            id,
            at,
            pin,
            changed,
        } in &self.gone
        {
            let place = self.root.join(at);
            no_link(&place)?;
            if !changed && !exact(&place, pin) {
                return Err(occupied(id, at));
            }
            dir(&self.work, "old")?;
            fs::rename(&place, self.old(at)).map_err(|_| denied())?;
        }
        Ok(())
    }

    fn undo(&self) -> Result<()> {
        for Gone { at, .. } in &self.gone {
            if !missing(&self.old(at)) {
                fs::rename(self.old(at), self.root.join(at)).map_err(|_| denied())?;
            }
        }
        for Ready { stays, at, .. } in &self.ready {
            let (place, old) = (self.root.join(at), self.old(at));
            if *stays {
                continue;
            }
            // It moved if nothing waits for it any more.
            if missing(&self.waits(at)) {
                fs::rename(&place, self.waits(at)).map_err(|_| denied())?;
            }
            if !missing(&old) {
                fs::rename(&old, &place).map_err(|_| denied())?;
            }
        }
        Ok(())
    }

    /// Ends or takes back what a killed process began.
    fn repair(&self) -> Result<()> {
        let path = self.work.join(PLAN);
        if lock_exists(&path)? {
            let plan: Value =
                serde_json::from_str(&read(&path, &mut (1024 * 1024))?).unwrap_or_default();
            let app = Package::load(self.root.clone(), None, PathBuf::new())?;
            let items = plan.as_array().into_iter().flatten().map(|item| {
                let id = item["id"].as_str().filter(|id| identity(id));
                Ok((id.ok_or_else(denied)?, item))
            });
            let items: Vec<_> = items.collect::<Result<_>>()?;
            // All of them, before the first one moves.
            no_link(&self.work.join("old"))?;
            no_link(&self.work.join("new"))?;
            // The plan comes with the project, so it names no other folder.
            let mut placed = vec![];
            for (id, item) in items {
                let at = match item["at"].as_str() {
                    Some(at) => {
                        let ours = [folder(id), slug(id), publisher::folder(id)];
                        ours.into_iter()
                            .find(|ours| ours == at)
                            .ok_or_else(denied)?
                    }
                    None => home(id, app.dependencies.get(id)),
                };
                no_link(&self.old(&at))?;
                placed.push((id, at, item));
            }
            for (id, at, item) in placed {
                let dep = app.dependencies.get(id);
                let old = self.old(&at);
                let place = self.root.join(&at);
                // Whether kscript.json is the one that this change wrote.
                let written = |dep: &Dependency| match (&dep.pin, &dep.published) {
                    (Some(pin), _) => *pin == item["pin"],
                    (None, Some(line)) => ["commit", "sha256"]
                        .iter()
                        .all(|key| line[*key] == item["pin"][*key]),
                    (None, None) => item["loose"] != true,
                };
                // A folder that goes is gone once its line has no path.
                let done = match item["gone"] == true {
                    true => dep.is_some_and(|dep| dep.stored.is_some()),
                    false => dep.is_some_and(written),
                };
                if done {
                    continue;
                }
                if !missing(&place) && (!missing(&old) || dep.is_none()) {
                    if !exact(&place, &item["pin"]) {
                        let mut e = install::conflict(
                            id,
                            "A kscript lib command was cut short, and this folder was changed since",
                        );
                        e["help"] = json!(format!(
                            "Move {at} out of the project, then run this again."
                        ));
                        return Err(e);
                    }
                    fs::remove_dir_all(&place).map_err(|_| denied())?;
                }
                if !missing(&old) {
                    fs::rename(&old, &place).map_err(|_| denied())?;
                }
            }
            // It may have been killed before it wrote the selection.
            if app.manifest.is_some() && app.selection(false).is_err() {
                let omit: Vec<_> = app.selection(true)?.into_iter().collect();
                lib_get(&self.root, &omit)?;
            }
        }
        self.clear()
    }

    fn clear(&self) -> Result<()> {
        // The plan goes last but one: until then the folders can be told apart.
        for name in ["new", "old"] {
            let path = self.work.join(name);
            if !missing(&path) {
                regular(&path)?;
                fs::remove_dir_all(&path).map_err(|_| denied())?;
            }
        }
        let plan = self.work.join(PLAN);
        if missing(&plan) {
            return Ok(());
        }
        fs::remove_file(plan).map_err(|_| denied())
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        if self.broken || self.clear().is_err() {
            return;
        }
        // A folder with an open file cannot go there.
        #[cfg(windows)]
        drop(self.lock.take());
        let _ = fs::remove_file(self.work.join("lock"));
        let _ = fs::remove_dir(&self.work);
        drop(self.lock.take());
        if self.made {
            // Only when it is empty.
            let _ = fs::remove_dir(self.root.join("libraries"));
        }
    }
}
