//! `lib add` with everything the package shares, `lib remove` and `lib why`.
//!
//! A package may name others as `{"shared": true}`: the application chooses
//! them. `lib add` chooses the ones of the installed catalogue, all or none,
//! and gives no package a permission. It only says which are needed, by
//! compiling each library as the application would.
use super::change::{Change, folder, missing, occupied, untouched};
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

    pub(super) fn version(&self) -> &str {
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
    pub(super) fn files(&self) -> Result<Vec<(&str, &str)>> {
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
    pub(super) fn pinned(&self, dep: &Dependency) -> bool {
        dep.pin.is_none() || dep.pin.as_ref() == self.declaration().get("pin")
    }

    /// The commands that it adds to a project. One name that `lib add` refuses
    /// refuses the whole package.
    pub(super) fn commands(&self) -> Result<Vec<String>> {
        let all = self.info["commands"].as_object();
        let Some(all) = all.filter(|all| all.values().any(Value::is_object)) else {
            return Ok(vec![]);
        };
        let refused = |(name, spec): (&String, &Value)| {
            name == "ide" || !super::valid(name) || !spec.is_object()
        };
        if all.iter().any(refused) {
            return Err(of(&self.id, manifest_error()));
        }
        Ok(all.keys().cloned().collect())
    }

    /// Whether a command of it is a developer tool. One that runs in the
    /// project is not: programs import that library as well.
    fn tool(&self) -> bool {
        let commands = self.info["commands"].as_object();
        commands.is_some_and(|all| all.values().any(|spec| !spec["program"].is_string()))
    }

    pub(super) fn declaration(&self) -> Value {
        let mut dep = json!({
            "path": folder(&self.id),
            "pin": {
                "version": self.info["version"],
                "sourceSha256": package_digest(&self.source, &self.parts),
                "manifestSha256": digest(&self.manifest)
            }
        });
        if let Some(labels) = self.info["bundle"]["labels"].as_array() {
            dep["labels"] = json!(labels);
        } else if self.id == "kscript/providers" {
            dep["labels"] = json!(["dev", "ci", "providers"]);
        } else if matches!(self.id.as_str(), "kscript/test" | "kscript/test-app") || self.tool() {
            dep["labels"] = json!(["dev", "local", "ci"]);
        }
        dep
    }
}

pub(super) const CHANGED: &str =
    "Review the existing dependency or local package before changing versions";

pub(super) fn conflict(id: &str, message: &str) -> Value {
    let mut e = error("KS_PACKAGE_CONFLICT", message);
    e["package"] = json!(id);
    e
}

/// The application as this manifest describes it, which nobody wrote yet, and
/// its text. `entry` stands for a file that need not be there.
pub(super) fn described(root: &Path, data: &Value, entry: PathBuf) -> Result<(Package, String)> {
    let next = serde_json::to_string_pretty(data).unwrap() + "\n";
    if next.len() > 65536 {
        return Err(manifest_error());
    }
    let mut app = Package::load(root.to_owned(), None, entry)?;
    app.dependencies.clear();
    app.dependency_roots.clear();
    app.validate(&next, None)?;
    Ok((app, next))
}

/// Writes a new manifest and the selection that goes with it, or neither.
pub(super) fn publish(root: &Path, data: &Value, omit: &[String]) -> Result<()> {
    let (_, next) = described(root, data, PathBuf::new())?;
    let new = !has_manifest(root)?;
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
pub(super) fn shares(info: &Value) -> impl Iterator<Item = &String> {
    // What a bundle lists is added one by one, and needs no bundle afterwards.
    let listed = info["dependencies"]
        .as_object()
        .filter(|_| !super::bundle::is(info));
    let dependencies = listed.into_iter().flatten();
    dependencies
        .filter(|(_, dep)| dep["shared"] == true)
        .map(|(id, _)| id)
}

/// Installs a package with the shared packages it needs and the project lacks.
/// A package the project has already is never changed. `allow` names the rights
/// that the person who typed the command gives to those that ask for them.
pub(super) fn install(
    root: &Path,
    first: Release,
    libraries: Option<&Catalogue>,
    allow: &[String],
) -> Result<Value> {
    let mut change = Change::begin(root)?;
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
    // A project keeps one form: a new one, and one without such folders, takes
    // its libraries from the store.
    #[cfg(feature = "host")]
    let stored_form = super::newest_libraries::without_path(&app);
    // What a line without a path brings, which no folder holds.
    #[cfg_attr(not(feature = "host"), allow(unused_mut))]
    let mut held: Vec<Release> = vec![];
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
        #[cfg(feature = "host")]
        if let Some(dep) = app.dependencies.get(&id)
            && let Some(stored) = &dep.stored
        {
            let line = app.line_manifest(&id)?.ok_or_else(manifest_error)?;
            let info: Value = serde_json::from_str(&line).map_err(|_| manifest_error())?;
            let new = release.as_ref().map(Release::version);
            let mut item = json!({"package": id, "version": stored.version, "status": "present"});
            if new.is_some_and(|new| new != stored.version) {
                if is_named {
                    let mut e = conflict(&id, CHANGED);
                    if new.is_some_and(|new| update::newer(new, Some(&stored.version))) {
                        e["help"] = json!(format!(
                            "Run kscript lib update {id} to move to the version of this release."
                        ));
                    }
                    return Err(e);
                }
                item["status"] = json!("kept");
                item["catalogue"] = json!(new);
            }
            items.push(item);
            queue.extend(shares(&info).cloned());
            continue;
        }
        if let Some(dep) = app.dependencies.get(&id) {
            let ours = dep.path.as_ref() == Some(&folder(&id));
            // A copy that the project lost comes back, the same bytes only.
            let lost = ours && missing(&root.join(folder(&id)));
            if is_named && !(ours && release.as_ref().is_some_and(|r| r.pinned(dep))) {
                let mut e = conflict(&id, CHANGED);
                let had = dep.pin.as_ref().and_then(|pin| pin["version"].as_str());
                if ours && release.is_some_and(|r| update::newer(r.version(), had)) {
                    e["help"] = json!(format!(
                        "Run kscript lib update {id} to move to the version of this release."
                    ));
                }
                return Err(e);
            }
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
        #[cfg(feature = "host")]
        if stored_form
            && id.starts_with("kscript/")
            && let Some(offer) = super::newest_libraries::of(&id, release.version())
        {
            let release = super::newest_libraries::installable(&app.root, &id, &offer)?;
            let mut line = release.declaration();
            line.as_object_mut()
                .ok_or_else(manifest_error)?
                .remove("path");
            line["pin"] = offer.pin();
            data["dependencies"][&id] = line;
            held.push(release);
            continue;
        }
        data["dependencies"][&id] = release.declaration();
        new.push(release);
    }
    let mut commands = BTreeSet::new();
    for release in &held {
        commands.extend(release.commands()?);
    }
    for release in &new {
        commands.extend(release.commands()?);
        let place = root.join(folder(&release.id));
        if !missing(&place) {
            // A link, or a folder with a file missing, is no copy of it either.
            if !release.holds(&place).unwrap_or_default() {
                return Err(occupied(&release.id, &folder(&release.id)));
            }
            continue;
        }
        // The manifest names this copy already, so it is no leftover of an add
        // that fails. A project that lost several gets them back one by one.
        let stays = listed.contains(&release.id);
        change.stage(release, stays, None, None)?;
    }
    let ids: Vec<&str> = items.iter().filter_map(|i| i["package"].as_str()).collect();
    let mut check = Check::new(root, &data, &change, &omit)?;
    for id in &ids {
        let source = format!("import {} as it\n", json!(id));
        let Some(e) = check.refusal(Some(source))? else {
            continue;
        };
        // It may only compile inside a program, unless an older copy that the
        // project keeps is in the way.
        let kept: Vec<&Value> = items.iter().filter(|i| i["status"] == "kept").collect();
        if !kept.is_empty() {
            return Err(unfit(&wanted, &kept, change.named(e)));
        }
    }
    let mut needs = check.needs;
    let given = give(&mut data, &mut needs, &ids, allow)?;
    change.keep_line_ends(root)?;
    change.commit(&data, &omit)?;
    let members: Vec<_> = members
        .into_iter()
        .map(|(member, id)| {
            let found = items.iter().find(|item| item["package"] == id);
            let mut item = found.cloned().unwrap_or_else(|| json!({"package": id}));
            item["member"] = json!(member);
            item
        })
        .collect();
    let mut reply = json!({"installed": items, "members": members, "needs": needs});
    if !allow.is_empty() {
        reply["allowed"] = json!(given);
    }
    if !commands.is_empty() {
        reply["commands"] = json!(commands);
    }
    Ok(reply)
}

/// `lib add ./DIR` of a library that adds no command: the project takes it by
/// its folder, which stays where it is. It gets no right.
pub(super) fn own(root: &Path, spec: &str, release: &Release) -> Result<Value> {
    use std::path::Component;
    // A path in kscript.json never leaves the project.
    let parts: Option<Vec<&str>> = Path::new(spec)
        .components()
        .filter(|part| *part != Component::CurDir)
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    let Some(at) = parts.filter(|parts| !parts.is_empty()) else {
        let mut e = error("KS_USAGE", "A library of your own is inside the project");
        e["help"] = json!("Move the folder into the project, then: kscript lib add ./FOLDER");
        return Err(e);
    };
    let at = at.join("/");
    let id = &release.id;
    // Holds the lock of the project while it reads and writes kscript.json.
    let change = Change::begin(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(false)?.into_iter().collect();
    let mut data = manifest(root, &app)?;
    let item = |status: &str| json!([{"package": id, "version": release.version(), "status": status, "path": at}]);
    if let Some(dep) = app.dependencies.get(id) {
        if dep.path.as_ref() != Some(&at) {
            return Err(conflict(id, CHANGED));
        }
        lib_get(root, &omit)?;
        return Ok(json!({"installed": item("present"), "needs": []}));
    }
    data["dependencies"][id] = json!({"path": at});
    let mut check = Check::new(root, &data, &change, &omit)?;
    if let Some(e) = check.refusal(Some(format!("import {} as it\n", json!(id))))? {
        return Err(e);
    }
    publish(root, &data, &omit)?;
    Ok(json!({"installed": item("added"), "needs": check.needs}))
}

/// Why a library cannot work with the copies that the project keeps.
fn unfit(wanted: &str, kept: &[&Value], cause: Value) -> Value {
    let older = |item: &&&Value| {
        let release = item["catalogue"].as_str().unwrap_or_default();
        update::newer(release, item["version"].as_str())
    };
    let older: Vec<&str> = kept
        .iter()
        .filter(older)
        .filter_map(|item| item["package"].as_str())
        .collect();
    let id = older.first().copied().or(kept[0]["package"].as_str());
    let mut e = conflict(
        id.unwrap_or_default(),
        "The new library does not work with the version of this one in the project",
    );
    e["help"] = json!(match older.is_empty() {
        true => format!(
            "Nothing was changed. The project is ahead of this KScript release. Run kscript update, then add {wanted} again."
        ),
        false => format!(
            "Nothing was changed. Run kscript lib update {}, then add {wanted} again.",
            older.join(" ")
        ),
    });
    e["outdated"] = json!(older);
    e["also"] = json!([cause]);
    e
}

/// The declaration of a package in a manifest.
pub(super) fn declared<'a>(data: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    let field = ["dependencies", "devDependencies"]
        .into_iter()
        .find(|field| data[*field].get(id).is_some())?;
    data[field].get_mut(id)
}

/// Writes the rights that were typed into the declarations that ask for them,
/// takes those out of `needs` and says who has them now.
fn give(
    data: &mut Value,
    needs: &mut Vec<Value>,
    ids: &[&str],
    allow: &[String],
) -> Result<Vec<Value>> {
    let mut given = vec![];
    for right in allow {
        // Typed again, it changes nothing.
        let mut has = |id: &&str| declared(data, id).is_some_and(|dep| dep[right] == true);
        let mut asked = ids.iter().any(&mut has);
        for item in needs.iter_mut() {
            let Some(value) = item["allow"].as_object_mut().and_then(|a| a.remove(right)) else {
                continue;
            };
            asked = true;
            if let Some(names) = item["needs"].as_array_mut() {
                names.retain(|name| name != right);
            }
            let id = item["package"].as_str().unwrap_or_default();
            if let Some(dep) = declared(data, id) {
                dep[right] = value;
                given.push(json!({"package": id, "right": right}));
            }
        }
        let off = ids
            .iter()
            .find(|id| declared(data, id).is_some_and(|dep| dep[right] == false));
        if !asked && let Some(id) = off {
            let mut e = error("KS_USAGE", "The project switched this right off");
            e["argument"] = json!(right);
            e["help"] = json!(format!(
                "Nothing was changed. kscript.json says \"{right}\": false for \"{id}\". Remove that line first."
            ));
            return Err(e);
        }
        if !asked {
            let mut e = error("KS_USAGE", "No package asks for this right");
            e["argument"] = json!(right);
            let rights: BTreeSet<&str> = needs
                .iter()
                .flat_map(|item| item["needs"].as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .collect();
            e["help"] = json!(match rights.is_empty() {
                true => "Nothing was changed. Leave out --allow.".to_owned(),
                false => format!(
                    "Nothing was changed. These are asked for: {}.",
                    rights.into_iter().collect::<Vec<_>>().join(", ")
                ),
            });
            return Err(e);
        }
    }
    needs.retain(|item| item["needs"].as_array().is_some_and(|n| !n.is_empty()));
    Ok(given)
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

/// Compiles programs of the application as a change would leave it. A refusal
/// names a right that a package lacks. That one is then assumed, in memory
/// only, to find the next.
pub(super) struct Check {
    app: Rc<Package>,
    omit: Labels,
    /// Each package that lacks a right, with what would allow it.
    pub(super) needs: Vec<Value>,
}

impl Check {
    pub(super) fn new(root: &Path, data: &Value, change: &Change, omit: &[String]) -> Result<Self> {
        let root = root.canonicalize().map_err(|_| denied())?;
        let entry = root.join(".lib-add.kscript");
        let (mut app, _) = described(&root, data, entry)?;
        change.show(&mut app);
        Ok(Self {
            app: Rc::new(app),
            omit: omit.iter().cloned().collect(),
            needs: vec![],
        })
    }

    /// The project as its files are now.
    pub(super) fn current(root: &Path, omit: &[String]) -> Result<Self> {
        let root = root.canonicalize().map_err(|_| denied())?;
        let entry = root.join(".lib-add.kscript");
        Ok(Self {
            app: Rc::new(Package::load(root, None, entry)?),
            omit: omit.iter().cloned().collect(),
            needs: vec![],
        })
    }

    /// Where a text stands, to come back to it after a program.
    pub(super) fn entry(&self) -> PathBuf {
        self.app.entry.clone()
    }

    /// The main program instead of a text.
    pub(super) fn enter(&mut self, main: PathBuf) -> Result<()> {
        Rc::get_mut(&mut self.app).ok_or_else(manifest_error)?.entry = main;
        Ok(())
    }

    /// What the main program that was entered reaches.
    pub(super) fn reached(&self) -> Result<super::super::locks::Reached> {
        let modules = probe(&self.app, self.omit.clone(), None)?;
        super::super::locks::Reached::of(&modules)
    }

    /// Why this program does not compile, besides the rights it lacks.
    pub(super) fn refusal(&mut self, source: Option<String>) -> Result<Option<Value>> {
        while let Some(e) = self.compile(source.clone()) {
            if e["code"] != "KS_GRANT" || !self.assume(&e)? {
                return Ok(Some(e));
            }
        }
        Ok(None)
    }

    fn compile(&self, source: Option<String>) -> Option<Value> {
        let modules = match probe(&self.app, self.omit.clone(), source) {
            Ok(modules) => modules,
            Err(e) => return Some(e),
        };
        let first = crate::compiler::compile(&modules).err()?;
        if first["code"] == "KS_GRANT" {
            return Some(first);
        }
        Some(crate::compiler::mistakes(&modules).err().unwrap_or(first))
    }

    /// Whether the package has a right now that it lacked.
    fn assume(&mut self, refusal: &Value) -> Result<bool> {
        let (Some(package), Some(allow)) =
            (refusal["package"].as_str(), refusal["allow"].as_object())
        else {
            return Ok(false);
        };
        let app = Rc::get_mut(&mut self.app).ok_or_else(manifest_error)?;
        let Some(dep) = app.dependencies.get_mut(package) else {
            return Ok(false);
        };
        let mut more = false;
        for (right, has) in [
            ("listen", &mut dep.listen),
            ("service", &mut dep.service),
            ("write", &mut dep.write),
            ("edit", &mut dep.edit),
        ] {
            more |= allow.contains_key(right) && !*has;
            *has |= allow.contains_key(right);
        }
        // Assumed already, and it did not help.
        if !more {
            return Ok(false);
        }
        let found = &mut self.needs;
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
        Ok(true)
    }
}

/// An installed package, with who needs it and who offers it.
struct Installed {
    id: String,
    info: Value,
    offers: Vec<(String, String)>,
}

impl Installed {
    /// A library of a line without `path`, from its checked bytes: those of
    /// the line's own pin, whatever version this computer's lists name.
    #[cfg(feature = "host")]
    fn held(app: &Package, id: &str) -> Result<Self> {
        let files = Held::of(app, id)?;
        let info = serde_json::from_str(&files.text(MANIFEST).ok_or_else(manifest_error)?)
            .map_err(|_| manifest_error())?;
        let source = files.text("src/index.kscript").ok_or_else(manifest_error)?;
        Ok(Self {
            id: id.to_owned(),
            offers: offers(&source),
            info,
        })
    }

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

/// The checked files of the library of a line without `path`.
#[cfg(feature = "host")]
struct Held(PathBuf, BTreeMap<PathBuf, String>);

#[cfg(feature = "host")]
impl Held {
    fn of(app: &Package, id: &str) -> Result<Self> {
        let pin = app.dependencies.get(id).and_then(|dep| dep.stored.as_ref());
        let pin = pin.ok_or_else(manifest_error)?;
        let files = super::super::library_copy::open(&app.root, &[(id, pin)])?;
        Ok(Self(app.root.join(&pin.folder), files))
    }

    fn text(&self, name: &str) -> Option<String> {
        self.1.get(&self.0.join(name)).cloned()
    }
}

/// The packages of the project. One of `broken` may be unreadable, and is then
/// left out.
fn installed(root: &Path, app: &Package, broken: &[String]) -> Result<Vec<Installed>> {
    let mut found = vec![];
    for (id, dep) in &app.dependencies {
        #[cfg(feature = "host")]
        if dep.stored.is_some() {
            match Installed::held(app, id) {
                Ok(package) => found.push(package),
                Err(_) if broken.contains(id) => {}
                Err(e) if super::newest_libraries::missed(&e) => {}
                Err(e) => return Err(of(id, e)),
            }
            continue;
        }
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
        ("write", dep.write),
        ("edit", dep.edit),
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

/// The rights that the signed list adds to the line of an installed package.
#[cfg(feature = "host")]
fn listed(app: &Package, id: &str, dep: &Dependency) -> Option<Vec<&'static str>> {
    let held = match dep.stored {
        Some(_) => Some(Held::of(app, id).ok()?),
        None => None,
    };
    let folder = dep.path.as_ref().map(|path| app.root.join(path));
    let read = |file: &str| match &held {
        Some(held) => held.text(file),
        None => fs::read_to_string(folder.as_ref()?.join(file)).ok(),
    };
    let manifest = read("kscript.json")?;
    let data: Value = serde_json::from_str(&manifest).ok()?;
    let mut parts = std::collections::BTreeMap::new();
    for part in part_names(&data).ok()? {
        let name = Path::new(part).file_name()?.to_str()?;
        parts.insert(name.to_owned(), digest(&read(part)?));
    }
    let entry = digest(&read("src/index.kscript")?);
    let loaded = crate::rights::Loaded {
        name: id,
        version: data["version"].as_str()?,
        manifest: &digest(&manifest),
        entry: &entry,
        parts,
    };
    Some(dep.adds(crate::rights::of(&loaded)))
}

/// Reads why the project has a package. Compiles and changes nothing.
pub(crate) fn why(id: &str) -> Result<Value> {
    why_in(Path::new("."), id)
}

pub(crate) fn why_in(root: &Path, id: &str) -> Result<Value> {
    Change::recover(root)?;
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
    let mut reply = json!({
        "package": id, "version": version, "path": dep.path, "grants": grants(dep),
        "requiredBy": required_by(id, &all), "memberOf": member_of
    });
    // Those that no line of kscript.json gives.
    #[cfg(feature = "host")]
    if let Some(listed) = listed(&app, id, dep).filter(|rights| !rights.is_empty()) {
        reply["listedRights"] = json!(listed);
    }
    Ok(reply)
}

/// Takes packages out of the project: the declaration with its permissions,
/// the pin, and the folder while it still holds what was installed.
pub(crate) fn remove(ids: &[String]) -> Result<Value> {
    remove_in(Path::new("."), ids)
}

pub(crate) fn remove_in(root: &Path, ids: &[String]) -> Result<Value> {
    let _change = match missing(&root.join("libraries")) {
        true => None,
        false => Some(Change::begin(root)?),
    };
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
        let lock = dep.pin.as_ref().or(dep.published.as_ref());
        let ours = |path: &&String| dep.published.is_some() || **path == folder(id);
        let own = dep.path.as_ref().filter(ours);
        let place = own.map(|path| root.join(path));
        let clean = match (&place, lock) {
            (Some(place), Some(pin)) => untouched(place, pin),
            _ => None,
        };
        let mut item = json!({"package": id, "grants": grants(dep)});
        // `lib add` wrote the licence of a package from GitHub. No line locks it.
        let licence = dep.published.is_some();
        let clean = clean.map(|mut files| {
            files.extend(licence.then(|| "LICENSE".to_owned()));
            files
        });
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
            item["left"] = json!(app.dependencies[id].path);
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
