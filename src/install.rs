//! `lib add` with everything the package shares, `lib remove` and `lib why`.
//!
//! A package may name others as `{"shared": true}`: the application chooses
//! them. `lib add` chooses the ones of the installed catalogue, all or none,
//! and gives no package a permission. It only says which are needed, by
//! compiling each library as the application would.
use super::*;

/// One package as the catalogue or a local folder holds it.
pub(super) struct Release {
    pub id: String,
    pub info: Value,
    pub manifest: String,
    pub source: String,
    pub parts: Vec<String>,
}

impl Release {
    pub(super) fn read(libraries: &Catalogue, id: &str) -> Result<Self> {
        let (manifest, source) = libraries.package(id)?;
        let info: Value = serde_json::from_str(manifest).map_err(|_| manifest_error())?;
        let slug = id.replace('/', "-");
        let parts = part_names(&info)?
            .into_iter()
            .map(|part| Ok(libraries.file(&format!("{slug}/{part}"))?.to_owned()))
            .collect::<Result<_>>()?;
        Ok(Self {
            id: id.to_owned(),
            manifest: manifest.to_owned(),
            source: source.to_owned(),
            parts,
            info,
        })
    }

    fn version(&self) -> &str {
        self.info["version"].as_str().unwrap_or_default()
    }

    /// Refuses a release that this compiler is too old or too new for.
    pub(super) fn compiler(&self) -> Result<()> {
        let Some(range) = self.info.get("kscript") else {
            return Ok(());
        };
        crate::modules::compiler_meets(range.as_str().ok_or_else(manifest_error)?).map_err(
            |mut e| {
                e["package"] = json!(self.id);
                e
            },
        )
    }

    /// The paths and texts of the package's files.
    fn files(&self) -> Result<Vec<(&str, &str)>> {
        let names = part_names(&self.info)?;
        if names.len() != self.parts.len() {
            return Err(manifest_error());
        }
        let mut files = vec![
            (MANIFEST, self.manifest.as_str()),
            ("src/index.kscript", self.source.as_str()),
        ];
        files.extend(names.into_iter().zip(self.parts.iter().map(String::as_str)));
        Ok(files)
    }

    /// Whether the folder holds these bytes.
    fn holds(&self, folder: &Path) -> Result<bool> {
        if !regular(folder)?.is_dir() || !regular(&folder.join("src"))?.is_dir() {
            return Ok(false);
        }
        for (name, text) in self.files()? {
            if read(&folder.join(name), &mut (4 * 1024 * 1024))? != text {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the project wants exactly this version and these bytes.
    fn pinned(&self, dep: &Dependency) -> bool {
        dep.pin.is_none() || dep.pin.as_ref() == self.declaration().get("pin")
    }

    /// Whether a command of it is a developer tool. One that runs in the
    /// project is not: programs import that library as well.
    fn tool(&self) -> bool {
        let commands = self.info["commands"].as_object();
        commands.is_some_and(|all| all.values().any(|spec| !spec["program"].is_string()))
    }

    fn declaration(&self) -> Value {
        let mut dep = json!({
            "path": folder(&self.id),
            "pin": {
                "version": self.info["version"],
                "sourceSha256": package_digest(&self.source, &self.parts),
                "manifestSha256": digest(&self.manifest)
            }
        });
        if self.id == "kscript/providers" {
            dep["labels"] = json!(["dev", "ci", "providers"]);
        } else if self.id == "kscript/test" || self.tool() {
            dep["labels"] = json!(["dev", "local", "ci"]);
        }
        dep
    }
}

/// Where a project keeps a package.
fn folder(id: &str) -> String {
    format!("libraries/{}", id.replace('/', "-"))
}

/// The files and folders one command has made. Dropped before `keep`, it
/// removes those and nothing else: a folder only when it is empty.
#[derive(Default)]
struct Made(Vec<PathBuf>);

impl Made {
    fn dir(&mut self, parent: &Path, name: &str) -> Result<PathBuf> {
        let new = missing(&parent.join(name));
        let path = dir(parent, name)?;
        if new {
            self.0.push(path.clone());
        }
        Ok(path)
    }

    fn store(&mut self, path: PathBuf, bytes: &[u8]) -> Result<()> {
        // `store` creates the file, so a failure after that leaves ours.
        let new = missing(&path);
        let saved = store(&path, bytes);
        if new {
            self.0.push(path);
        }
        saved
    }

    /// Follows a folder of ours to its new name.
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        fs::rename(from, to).map_err(|_| denied())?;
        for path in &mut self.0 {
            if let Ok(rest) = path.strip_prefix(from) {
                // Joining an empty path would add a slash.
                *path = to.components().chain(rest.components()).collect();
            }
        }
        Ok(())
    }

    /// Leaves what is in a folder there, whatever happens next.
    fn leave(&mut self, folder: &Path) {
        self.0.retain(|path| !path.starts_with(folder));
    }

    fn keep(mut self) {
        self.0.clear();
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            // One of the two applies. Neither follows a link.
            if fs::remove_file(path).is_err() {
                let _ = fs::remove_dir(path);
            }
        }
    }
}

fn missing(path: &Path) -> bool {
    matches!(path.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound)
}

pub(super) const CHANGED: &str =
    "Review the existing dependency or local package before changing versions";

pub(super) fn conflict(id: &str, message: &str) -> Value {
    let mut e = error("KS_PACKAGE_CONFLICT", message);
    e["package"] = json!(id);
    e
}

/// Writes a new manifest and the selection that goes with it, or neither.
pub(super) fn publish(root: &Path, data: &Value, omit: &[String]) -> Result<()> {
    let next = serde_json::to_string_pretty(data).unwrap() + "\n";
    if next.len() > 65536 {
        return Err(manifest_error());
    }
    let mut check = Package::load(root.to_owned(), None, PathBuf::new())?;
    let new = check.manifest.is_none();
    check.dependencies.clear();
    check.dependency_roots.clear();
    check.validate(&next, None)?;
    let path = root.join(MANIFEST);
    let old = match new {
        true => None,
        false => Some(read(&path, &mut 65536)?),
    };
    commit_lock(&path, &next)?;
    lib_get(root, omit).map(|_| ()).or_else(|e| {
        match old {
            Some(previous) => commit_lock(&path, &previous)?,
            None => fs::remove_file(&path).map_err(|_| denied())?,
        }
        Err(e)
    })
}

pub(super) fn manifest(root: &Path, app: &Package) -> Result<Value> {
    if app.manifest.is_none() {
        return Ok(json!({"schemaVersion": 1}));
    }
    serde_json::from_str(&read(&root.join(MANIFEST), &mut 65536)?).map_err(|_| manifest_error())
}

fn info(folder: &Path) -> Result<Value> {
    let text = read(&folder.join(MANIFEST), &mut 65536)?;
    serde_json::from_str(&text).map_err(|_| manifest_error())
}

/// Says which package an error is about.
fn of(id: &str, mut e: Value) -> Value {
    e["package"] = json!(id);
    e
}

/// The packages a manifest lets the application choose.
fn shares(info: &Value) -> impl Iterator<Item = &String> {
    let dependencies = info["dependencies"].as_object().into_iter().flatten();
    dependencies
        .filter(|(_, dep)| dep["shared"] == true)
        .map(|(id, _)| id)
}

/// Installs a package with the shared packages it needs and the project lacks.
/// A package the project has already is never changed.
pub(super) fn install(root: &Path, first: Release, libraries: Option<&Catalogue>) -> Result<Value> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(false)?.into_iter().collect();
    let mut data = manifest(root, &app)?;
    let wanted = first.id.clone();
    let members = offers(&first.source);
    let mut named = Some(first);
    let mut queue = VecDeque::from([wanted.clone()]);
    let mut items: Vec<Value> = vec![];
    let mut new = vec![];
    let mut listed = vec![];
    while let Some(id) = queue.pop_front() {
        if items.iter().any(|item| item["package"] == id) {
            continue;
        }
        let owned = named.take();
        let is_named = owned.is_some();
        let mut release = match (owned, libraries) {
            (Some(release), _) => Some(release),
            (None, Some(libraries)) if id.starts_with("kscript/") => {
                Release::read(libraries, &id).ok()
            }
            _ => None,
        };
        if let Some(dep) = app.dependencies.get(&id) {
            let ours = dep.path.as_ref() == Some(&folder(&id));
            if is_named && !ours {
                return Err(conflict(&id, CHANGED));
            }
            // A copy that the project lost comes back, the same bytes only.
            let lost = ours && missing(&root.join(folder(&id)));
            let back = |r: &Release| is_named || lost && r.pinned(dep);
            if let Some(release) = release.take_if(|r| back(r)) {
                let status = if lost { "added" } else { "present" };
                items.push(json!({"package": id, "version": release.version(), "status": status}));
                queue.extend(shares(&release.info).cloned());
                if release.pinned(dep) {
                    listed.push(id);
                }
                new.push(release);
                continue;
            }
            // The application chose this one. Only what it needs is read.
            let info = match &dep.path {
                Some(path) if dep.labels.iter().all(|label| !omit.contains(label)) => {
                    info(&root.join(path)).map_err(|e| of(&id, e))?
                }
                _ => json!({"version": dep.tool_version}),
            };
            let mut item = json!({"package": id, "version": info["version"], "status": "present"});
            if let Some(release) = release
                && release.info["version"] != info["version"]
            {
                item["status"] = json!("kept");
                item["catalogue"] = release.info["version"].clone();
            }
            items.push(item);
            queue.extend(shares(&info).cloned());
            continue;
        }
        let Some(release) = release else {
            let mut e = error(
                "KS_IMPORT",
                "A shared package is not in this KScript release",
            );
            e["package"] = json!(id);
            e["help"] = json!(format!(
                "{wanted} needs {id}. Declare it in kscript.json, then add {wanted} again."
            ));
            return Err(e);
        };
        release.compiler()?;
        items.push(json!({"package": id, "version": release.version(), "status": "added"}));
        queue.extend(shares(&release.info).cloned());
        data["dependencies"][&id] = release.declaration();
        new.push(release);
    }
    let mut made = Made::default();
    let libs = made.dir(root, "libraries")?;
    let stage = made.dir(&libs, &format!(".add-{}", std::process::id()))?;
    let mut staged = vec![];
    for release in &new {
        let slug = release.id.replace('/', "-");
        let place = libs.join(&slug);
        if !missing(&place) {
            // A link, or a folder with a file missing, is no copy of it either.
            if !release.holds(&place).unwrap_or_default() {
                return Err(conflict(&release.id, CHANGED));
            }
            continue;
        }
        let temp = made.dir(&stage, &slug)?;
        made.dir(&temp, "src")?;
        for (name, text) in release.files()? {
            made.store(temp.join(name), text.as_bytes())?;
        }
        staged.push((temp, place, listed.contains(&release.id)));
    }
    for (temp, place, listed) in staged {
        made.rename(&temp, &place)?;
        // The manifest names this copy already, so it is no leftover of an add
        // that fails. A project that lost several gets them back one by one.
        if listed {
            made.leave(&place);
        }
    }
    let _ = fs::remove_dir(&stage);
    publish(root, &data, &omit)?;
    made.keep();
    let ids: Vec<&str> = items.iter().filter_map(|i| i["package"].as_str()).collect();
    let needs = needs(root, &ids, &omit)?;
    let members: Vec<_> = members
        .into_iter()
        .map(|(member, id)| {
            let found = items.iter().find(|item| item["package"] == id);
            let mut item = found.cloned().unwrap_or_else(|| json!({"package": id}));
            item["member"] = json!(member);
            item
        })
        .collect();
    Ok(json!({"installed": items, "members": members, "needs": needs}))
}

/// The members a library's entry file offers, each with its identity.
fn offers(source: &str) -> Vec<(String, String)> {
    let stmts = syntax::parse_source(source, false).unwrap_or_default();
    let line = |s: Stmt| match s.kind {
        S::Reexport { path, member, .. } => Some((member, path)),
        _ => None,
    };
    stmts.into_iter().filter_map(line).collect()
}

/// The permissions these packages lack in this project. Each is compiled as
/// if the application imported it, and a refusal names what is missing. That
/// one is then assumed, in memory only, to find the next.
fn needs(root: &Path, ids: &[&str], omit: &[String]) -> Result<Vec<Value>> {
    let root = root.canonicalize().map_err(|_| denied())?;
    let entry = root.join(".lib-add.kscript");
    let mut app = Rc::new(Package::load(root, None, entry)?);
    let mut found: Vec<Value> = vec![];
    for id in ids {
        while let Some(e) = refusal(&app, id, omit) {
            let (Some(package), Some(allow)) = (e["package"].as_str(), e["allow"].as_object())
            else {
                break;
            };
            // A right that is assumed already did not help.
            let app = Rc::get_mut(&mut app).ok_or_else(manifest_error)?;
            let Some(dep) = app.dependencies.get_mut(package) else {
                break;
            };
            let more = allow.contains_key("listen") && !dep.listen
                || allow.contains_key("service") && !dep.service;
            if !more {
                break;
            }
            dep.listen |= allow.contains_key("listen");
            dep.service |= allow.contains_key("service");
            let at = match found.iter().position(|item| item["package"] == package) {
                Some(at) => at,
                None => {
                    found.push(json!({"package": package, "needs": [], "allow": {}}));
                    found.len() - 1
                }
            };
            for (right, value) in allow {
                found[at]["allow"][right] = value.clone();
                if let Some(list) = found[at]["needs"].as_array_mut() {
                    list.push(json!(right));
                }
            }
        }
    }
    Ok(found)
}

/// Why the compiler refuses an application that only imports `id`.
fn refusal(app: &Rc<Package>, id: &str, omit: &[String]) -> Option<Value> {
    let source = format!("import {} as it\n", json!(id));
    let omit = omit.iter().cloned().collect();
    let modules = probe(app, omit, source).ok()?;
    crate::compiler::compile(&modules)
        .err()
        .filter(|e| e["code"] == "KS_GRANT")
}

/// An installed package, with who needs it and who offers it.
struct Installed {
    id: String,
    info: Value,
    offers: Vec<(String, String)>,
}

impl Installed {
    fn read(id: &str, folder: &Path) -> Result<Self> {
        let library = Package::load(folder.to_owned(), Some(id), PathBuf::new())?;
        let source = read(&library.entry, &mut (4 * 1024 * 1024))?;
        Ok(Self {
            id: id.to_owned(),
            info: info(folder)?,
            offers: offers(&source),
        })
    }
}

/// The packages of the project. One of `broken` may be unreadable, and is then
/// left out.
fn installed(root: &Path, app: &Package, broken: &[String]) -> Result<Vec<Installed>> {
    let mut found = vec![];
    for (id, dep) in &app.dependencies {
        let Some(path) = &dep.path else { continue };
        let folder = root.join(path);
        // An omitted package need not be there.
        if missing(&folder) {
            continue;
        }
        match Installed::read(id, &folder) {
            Ok(package) => found.push(package),
            Err(_) if broken.contains(id) => {}
            Err(e) => return Err(of(id, e)),
        }
    }
    Ok(found)
}

fn undeclared(id: &str) -> Value {
    let mut e = error(
        "KS_PACKAGE_NOT_FOUND",
        "kscript.json does not declare this package",
    );
    e["package"] = json!(id);
    e
}

/// The permissions a declaration gives, as the user wrote them.
fn grants(dep: &Dependency) -> Vec<String> {
    let mut grants = vec![];
    #[cfg(feature = "host")]
    grants.extend(dep.grants.names());
    for (name, given) in [
        ("listen", dep.listen),
        ("service", dep.service),
        ("handlers", dep.handlers),
    ] {
        if given {
            grants.push(name.to_owned());
        }
    }
    grants
}

fn required_by<'a>(id: &str, all: &'a [Installed]) -> Vec<&'a str> {
    let needs = |other: &&Installed| shares(&other.info).any(|shared| shared == id);
    all.iter().filter(needs).map(|p| p.id.as_str()).collect()
}

/// Reads why the project has a package. Compiles and changes nothing.
pub(crate) fn why(id: &str) -> Result<Value> {
    let root = Path::new(".");
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let dep = app.dependencies.get(id).ok_or_else(|| undeclared(id))?;
    let all = installed(root, &app, &[])?;
    let version = match all.iter().find(|p| p.id == id) {
        Some(package) => package.info["version"].clone(),
        None => json!(dep.tool_version),
    };
    let member_of: Vec<_> = all
        .iter()
        .flat_map(|p| p.offers.iter().map(move |(member, of)| (p, member, of)))
        .filter(|(_, _, of)| *of == id)
        .map(|(p, member, _)| json!({"package": p.id, "member": member}))
        .collect();
    Ok(json!({
        "package": id, "version": version, "path": dep.path, "grants": grants(dep),
        "requiredBy": required_by(id, &all), "memberOf": member_of
    }))
}

/// Takes packages out of the project: the declaration with its permissions,
/// the pin, and the folder while it still holds what was installed.
pub(crate) fn remove(ids: &[String]) -> Result<Value> {
    let root = Path::new(".");
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(true)?.into_iter().collect();
    let mut data = manifest(root, &app)?;
    // A package that is broken must still go, and its permissions with it.
    let (going, staying): (Vec<_>, Vec<_>) = installed(root, &app, ids)?
        .into_iter()
        .partition(|p| ids.contains(&p.id));
    let mut removed = vec![];
    let mut folders = vec![];
    for (at, id) in ids.iter().enumerate() {
        if ids[..at].contains(id) {
            continue;
        }
        let dep = app.dependencies.get(id).ok_or_else(|| undeclared(id))?;
        let users = required_by(id, &staying);
        if !users.is_empty() {
            let mut e = conflict(id, "Another installed library needs this package");
            e["help"] = json!(format!(
                "Keep it, or remove {} in the same command.",
                users.join(", ")
            ));
            e["requiredBy"] = json!(users);
            return Err(e);
        }
        for field in ["dependencies", "devDependencies"] {
            if let Some(map) = data.get_mut(field).and_then(Value::as_object_mut) {
                map.remove(id);
            }
        }
        let own = dep.path.as_ref().filter(|path| **path == folder(id));
        let place = own.map(|path| root.join(path));
        let clean = match (&place, &dep.pin) {
            (Some(place), Some(pin)) => untouched(place, pin),
            _ => None,
        };
        let mut item = json!({"package": id, "grants": grants(dep)});
        match (place, clean) {
            (Some(place), Some(files)) => folders.push((id, place, files)),
            (Some(place), None) if !missing(&place) => item["left"] = json!(dep.path),
            (None, _) if dep.path.is_some() => item["left"] = json!(dep.path),
            _ => {}
        }
        removed.push(item);
    }
    publish(root, &data, &omit)?;
    for (id, place, files) in folders {
        for file in files {
            let _ = fs::remove_file(place.join(file));
        }
        // A folder with anything else in it stays.
        let _ = fs::remove_dir(place.join("src"));
        let gone = fs::remove_dir(&place).is_ok();
        if let Some(item) = removed
            .iter_mut()
            .find(|item| item["package"] == *id && !gone)
        {
            item["left"] = json!(folder(id));
        }
    }
    // What the removed packages brought along, and no other library needs.
    let mut unused: Vec<&str> = vec![];
    let mut queue: Vec<&Installed> = going.iter().collect();
    while let Some(package) = queue.pop() {
        for id in shares(&package.info) {
            let Some(library) = staying.iter().find(|p| p.id == *id) else {
                continue;
            };
            let free = |user: &&str| unused.contains(user);
            if !unused.contains(&library.id.as_str()) && required_by(id, &staying).iter().all(free)
            {
                unused.push(&library.id);
                queue.push(library);
            }
        }
    }
    unused.sort_unstable();
    Ok(json!({"removed": removed, "unused": unused}))
}

/// The files of a folder that holds exactly what its pin names.
fn untouched(place: &Path, pin: &Value) -> Option<Vec<String>> {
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
    let same = pin["manifestSha256"] == digest(&manifest) && pin["sourceSha256"] == source;
    files.push(MANIFEST.into());
    same.then_some(files)
}
