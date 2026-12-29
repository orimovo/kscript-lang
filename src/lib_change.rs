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

pub(super) struct Change {
    root: PathBuf,
    work: PathBuf,
    /// Held as long as this process works.
    lock: Option<fs::File>,
    ready: Vec<Ready>,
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
    // The manifest is beside `src`, the others are in it.
    count(place) == 2 && count(&place.join("src")) == files.len() - 1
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

    fn old(&self, id: &str) -> PathBuf {
        self.work.join("old").join(slug(id))
    }

    /// Where the new folder of a package waits.
    fn waits(&self, id: &str) -> PathBuf {
        self.work.join("new").join(slug(id))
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
        self.free(&release.id, &at, was)?;
        let new = dir(&self.work, "new")?;
        let place = dir(&new, &slug(&release.id))?;
        dir(&place, "src")?;
        for (name, text) in release.files()? {
            store(&place.join(name), text.as_bytes())?;
        }
        let id = release.id.clone();
        let pin = release.declaration()["pin"].take();
        let loose = had.is_some_and(|dep| dep.pin.is_none());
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

    /// Lets `app` find the packages that wait, in memory only.
    pub(super) fn show(&self, app: &mut Package) {
        for Ready { id, .. } in &self.ready {
            if let Some(dep) = app.dependencies.get_mut(id) {
                dep.path = Some(format!("libraries/{WORK}/new/{}", slug(id)));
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
                .find(|r| first.as_deref() == Some(slug(&r.id).as_ref()));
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

    /// Puts the packages in place and writes the manifest, or neither.
    pub(super) fn commit(mut self, data: &Value, omit: &[String]) -> Result<()> {
        // Every folder again, before the first one moves.
        for Ready { id, at, was, .. } in &self.ready {
            self.free(id, at, was.as_ref())?;
        }
        let plan = self.ready.iter();
        let plan = plan.map(|r| json!({"id": r.id, "pin": r.pin, "loose": r.loose}));
        let plan = json!(plan.collect::<Vec<_>>());
        store(&self.work.join(PLAN), plan.to_string().as_bytes())?;
        self.broken = true;
        let done = self
            .replace()
            .and_then(|()| install::publish(&self.root, data, omit));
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
                fs::rename(&place, self.old(id)).map_err(|_| denied())?;
            }
            fs::rename(self.waits(id), &place).map_err(|_| denied())?;
        }
        Ok(())
    }

    fn undo(&self) -> Result<()> {
        for Ready { id, stays, at, .. } in &self.ready {
            let (place, old) = (self.root.join(at), self.old(id));
            if *stays {
                continue;
            }
            // It moved if nothing waits for it any more.
            if missing(&self.waits(id)) {
                fs::rename(&place, self.waits(id)).map_err(|_| denied())?;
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
            for (id, _) in &items {
                no_link(&self.old(id))?;
            }
            for (id, item) in items {
                let dep = app.dependencies.get(id);
                let (at, old) = (home(id, dep), self.old(id));
                let place = self.root.join(&at);
                // Whether kscript.json is the one that this change wrote.
                let written = |dep: &Dependency| match &dep.pin {
                    Some(pin) => *pin == item["pin"],
                    None => item["loose"] != true,
                };
                if dep.is_some_and(written) {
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
