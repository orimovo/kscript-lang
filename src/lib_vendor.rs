//! `lib vendor`: a library of a line without `path` moves into `libraries/`, as
//! `lib add` writes one, and `--undo` moves it back. The folders and
//! kscript.json change together or not at all, and a copy that somebody changed
//! is never taken away unasked.
use super::super::{library_copy, locks::Renewal};
use super::change::{Change, exact, folder, slug, untouched};
use super::install::{conflict, declared, manifest};
use super::*;
use crate::package_file;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn vendor(root: &Path, names: &[String]) -> Result<Value> {
    let mut change = Change::begin(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(true)?.into_iter().collect();
    let selection = Selection::of(root, &omit);
    let mut data = manifest(root, &app)?;
    let renewal = renewal(root)?;
    let chosen = chosen(&app, names, |_, dep| dep.stored.is_some())?;
    newest_lists(&chosen);
    // All at once: one line says it, and what cannot be had is named together.
    let lines = chosen.iter();
    let lines = lines.filter_map(|id| Some((id.as_str(), app.dependencies[id].stored.as_ref()?)));
    library_copy::open(&app.root, &lines.collect::<Vec<_>>())?;
    for id in &chosen {
        let stored = app.dependencies[id].stored.as_ref().ok_or_else(denied)?;
        let files = fetched(&app.root, id, stored)?;
        let info: Value = files
            .get(MANIFEST)
            .and_then(|text| serde_json::from_str(text).ok())
            .ok_or_else(manifest_error)?;
        let order = [MANIFEST, "src/index.kscript"].into_iter();
        let order: Vec<&str> = order.chain(part_names(&info)?).collect();
        let text = |file: &str| files.get(file).ok_or_else(manifest_error);
        let parts = order[2..].iter().map(|file| text(file).cloned());
        let parts = parts.collect::<Result<Vec<_>>>()?;
        let pin = json!({
            "version": stored.version,
            "sourceSha256": package_digest(text(order[1])?, &parts),
            "manifestSha256": digest(text(MANIFEST)?)
        });
        let written = order.iter().map(|file| Ok((*file, text(file)?.as_str())));
        let written = written.collect::<Result<Vec<_>>>()?;
        let line = declared(&mut data, id).ok_or_else(denied)?;
        line["path"] = json!(folder(id));
        line["pin"] = pin.clone();
        // A copy that is already exactly this may be there, from a run that
        // was stopped. Anything else in the folder is somebody's own.
        change.place(
            id,
            folder(id),
            pin.clone(),
            &written,
            false,
            false,
            Some(&pin),
        )?;
    }
    let mut locks = Value::Null;
    if !chosen.is_empty() {
        change.keep_line_ends(root)?;
        change.commit(&data, &omit)?;
        locks = renewal.renew(&chosen.iter().cloned().collect(), None);
        selection.leave();
    }
    let left = app.dependencies.iter();
    let left = left.filter(|(id, dep)| dep.stored.is_some() && !chosen.contains(*id));
    let left: Vec<&String> = left.map(|(id, _)| id).collect();
    let there = |id: &str, dep: &Dependency| in_project(id, dep);
    let skipped = skipped(&app, names, &chosen, there, "is in the project already");
    Ok(json!({"vendored": chosen, "downloaded": left, "skipped": skipped, "locks": locks}))
}

/// `lib vendor --undo`. A version is taken back only when the publisher has a
/// package of exactly these files, which is on this computer afterwards.
pub(crate) fn undo(root: &Path, names: &[String], discard: bool) -> Result<Value> {
    let mut change = Change::begin(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(true)?.into_iter().collect();
    let selection = Selection::of(root, &omit);
    let mut data = manifest(root, &app)?;
    let renewal = renewal(root)?;
    // It is the one call that loses somebody's work, so it says of which.
    if discard && names.is_empty() {
        let mut e = error(
            "KS_USAGE",
            "--discard-changes takes the names of the libraries",
        );
        e["help"] = json!("Run: kscript lib vendor --undo --discard-changes PACKAGE...");
        return Err(e);
    }
    let chosen = chosen(&app, names, in_project)?;
    newest_lists(&chosen);
    let mut changed = vec![];
    for id in &chosen {
        let dep = &app.dependencies[id];
        let (Some(at), Some(pin)) = (dep.path.as_ref(), dep.pin.as_ref()) else {
            return Err(denied());
        };
        let version = pin["version"].as_str().ok_or_else(manifest_error)?;
        let place = app.root.join(at);
        let (digest, size) = if exact(&place, pin) {
            let files = untouched(&place, pin).ok_or_else(denied)?;
            let files = files.into_iter().map(|file| {
                let text = read(&place.join(&file), &mut (4 * 1024 * 1024))?;
                Ok((file, text))
            });
            let files = files.collect::<Result<BTreeMap<_, _>>>()?;
            (package_file::digest(&files), package_file::size(&files))
        } else if !discard {
            changed.push(json!({"package": id, "folder": at, "files": differing(&place, pin)}));
            continue;
        } else {
            listed(id, version).ok_or_else(|| unpublished(id))?
        };
        let stored = library_copy::Stored {
            folder: library_copy::folder(id, version),
            version: version.to_owned(),
            digest: digest.clone(),
            size,
        };
        let files = fetched(&app.root, id, &stored).map_err(|e| match e["code"].as_str() {
            Some("KS_LIBRARY_MISSING") => unpublished(id),
            _ => e,
        })?;
        // Exactly what the line had, also where the folder holds other files.
        let text = |file: &str| files.get(file).cloned().unwrap_or_default();
        let info: Value = serde_json::from_str(&text(MANIFEST)).map_err(|_| manifest_error())?;
        let parts: Vec<String> = part_names(&info)?.into_iter().map(text).collect();
        if pin["manifestSha256"] != super::super::digest(&text(MANIFEST))
            || pin["sourceSha256"] != package_digest(&text("src/index.kscript"), &parts)
        {
            return Err(unpublished(id));
        }
        let line = declared(&mut data, id).ok_or_else(denied)?;
        line.as_object_mut()
            .ok_or_else(manifest_error)?
            .remove("path");
        line["pin"] = json!({"version": version, "digest": digest, "size": size});
        change.remove(id, at.clone(), pin.clone(), discard);
    }
    if !changed.is_empty() {
        let mut e = error(
            "KS_PACKAGE_CONFLICT",
            "Libraries in the project were changed, so they stay there",
        );
        e["changed"] = json!(changed);
        e["help"] = json!(
            "Nothing was changed. Keep your changes, or throw them away: kscript lib vendor --undo --discard-changes NAME"
        );
        return Err(e);
    }
    let mut locks = Value::Null;
    if !chosen.is_empty() {
        change.commit(&data, &omit)?;
        // Only where nothing is left in it: the project's own packages stay.
        let _ = fs::remove_dir(app.root.join("libraries"));
        Change::drop_line_ends(root, &unneeded(&app, &chosen));
        locks = renewal.renew(&chosen.iter().cloned().collect(), None);
        selection.leave();
    }
    let left = app.dependencies.iter();
    let left = left.filter(|(id, dep)| in_project(id, dep) && !chosen.contains(*id));
    let left: Vec<&String> = left.map(|(id, _)| id).collect();
    let there = |_: &str, dep: &Dependency| dep.stored.is_some();
    let skipped = skipped(&app, names, &chosen, there, "is not in the project");
    Ok(json!({"downloaded": chosen, "vendored": left, "skipped": skipped, "locks": locks}))
}

/// The selection file, which every change of the manifest writes. A project
/// that had none, and leaves no library out, gets none: nothing reads it.
struct Selection(Option<PathBuf>);

impl Selection {
    fn of(root: &Path, omit: &[String]) -> Self {
        let path = root.join("kscript.libs.lock");
        Selection((omit.is_empty() && super::change::missing(&path)).then_some(path))
    }

    fn leave(self) {
        if let Some(path) = self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// The lines of .gitattributes that no copy needs once `gone` moved out.
fn unneeded(app: &Package, gone: &[String]) -> Vec<String> {
    let copies = app.dependencies.iter();
    let copies = copies.filter(|(id, dep)| in_project(id, dep));
    let (moved, left): (Vec<_>, Vec<_>) = copies.partition(|(id, _)| gone.contains(id));
    // A web starter has its copies beside kscript.json, each with its line.
    let folders = |of: Vec<(&String, &Dependency)>| {
        let folders = of.into_iter().filter_map(|(_, dep)| dep.path.clone());
        let folders = folders.map(|at| match at.starts_with("libraries/") {
            true => "libraries/** -text".to_owned(),
            false => format!("{at}/** -text"),
        });
        folders.collect::<BTreeSet<_>>()
    };
    let left = folders(left);
    folders(moved).difference(&left).cloned().collect()
}

/// What a library of the store is checked against. A computer that never ran
/// `lib get` has none, and `lib get` fetches none for a project that has every
/// library in it.
fn newest_lists(chosen: &[String]) {
    #[cfg(feature = "ide")]
    if !chosen.is_empty() {
        library_copy::refresh_lists();
    }
}

/// Whether the line is one that `lib vendor` or `lib add` wrote into the project.
fn in_project(id: &str, dep: &Dependency) -> bool {
    let at = dep.path.as_deref();
    id.starts_with("kscript/")
        && dep.pin.is_some()
        && at.is_some_and(|at| at == folder(id) || at == slug(id))
}

fn renewal(root: &Path) -> Result<Renewal> {
    let whole = root.canonicalize().map_err(|_| denied())?;
    Ok(Renewal::of(&Package::load(whole, None, PathBuf::new())?))
}

/// One line for each name that was given and that nothing happens to.
fn skipped(
    app: &Package,
    names: &[String],
    chosen: &[String],
    there: impl Fn(&str, &Dependency) -> bool,
    done: &str,
) -> Vec<String> {
    let stays = names.iter().filter(|name| !chosen.contains(name));
    let why = stays.map(|name| {
        let why = match app.dependencies.get(name) {
            _ if !name.starts_with("kscript/") => "is not a kscript/ library",
            Some(dep) if there(name, dep) => done,
            _ => "has a line that lib vendor did not write",
        };
        format!("{name} {why}")
    });
    why.collect()
}

/// The named libraries, or every first-party one that `movable` holds for.
/// One that `movable` does not hold for stays as it is.
fn chosen(
    app: &Package,
    names: &[String],
    movable: impl Fn(&str, &Dependency) -> bool,
) -> Result<Vec<String>> {
    let unknown = names
        .iter()
        .find(|name| !app.dependencies.contains_key(*name));
    if let Some(unknown) = unknown {
        return Err(conflict(unknown, "kscript.json has no such library"));
    }
    let wanted = |id: &String| names.is_empty() || names.contains(id);
    let all = app.dependencies.iter();
    let all = all.filter(|(id, dep)| id.starts_with("kscript/") && wanted(id) && movable(id, dep));
    Ok(all.map(|(id, _)| id.clone()).collect())
}

/// The checked files of a version, by their paths in the package: from the
/// project, the store, or the network where this command may use it.
fn fetched(
    root: &Path,
    id: &str,
    stored: &library_copy::Stored,
) -> Result<BTreeMap<String, String>> {
    let files = library_copy::open(root, &[(id, stored)])?;
    let base = root.join(&stored.folder);
    let files = files.into_iter().map(|(path, text)| {
        let inside = path.strip_prefix(&base).map_err(|_| denied())?;
        Ok((inside.to_string_lossy().replace('\\', "/"), text))
    });
    files.collect()
}

/// The digest and size that the signed list of packages has for a version.
fn listed(id: &str, version: &str) -> Option<(String, u64)> {
    let entry = &crate::listed::published().ok()??.packages["packages"][id][version];
    Some((
        entry["digest"].as_str()?.to_owned(),
        entry["size"].as_u64()?,
    ))
}

fn unpublished(id: &str) -> Value {
    let mut e = conflict(
        id,
        "The publisher's package of this version is not these files, or it could not be fetched",
    );
    e["help"] = json!("The library stays in the project. Run this again with a network.");
    e
}

/// What no longer is as `lib vendor` or `lib add` wrote it.
fn differing(place: &Path, pin: &Value) -> Vec<String> {
    let text = |file: &str| read(&place.join(file), &mut (4 * 1024 * 1024)).ok();
    let manifest = text(MANIFEST);
    let info: Value = manifest
        .as_ref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    let parts = part_names(&info).unwrap_or_default();
    let mut found = vec![];
    if manifest.is_none_or(|text| pin["manifestSha256"] != super::super::digest(&text)) {
        found.push(MANIFEST.to_owned());
    }
    let known: Vec<String> = ["index.kscript".to_owned()]
        .into_iter()
        .chain(parts.iter().map(|part| part.replacen("src/", "", 1)))
        .collect();
    let code = parts
        .iter()
        .map(|part| text(part))
        .collect::<Option<Vec<_>>>();
    let same = text("src/index.kscript")
        .zip(code)
        .is_some_and(|(entry, parts)| pin["sourceSha256"] == package_digest(&entry, &parts));
    if !same {
        found.extend(known.iter().map(|file| format!("src/{file}")));
    }
    let extra = |folder: &str, expected: &dyn Fn(&str) -> bool| {
        let items = fs::read_dir(place.join(folder))
            .into_iter()
            .flatten()
            .flatten();
        let names = items.filter_map(|item| item.file_name().into_string().ok());
        let extra = names.filter(|name| name != ".DS_Store" && !expected(name));
        extra
            .map(|name| format!("{folder}{name}"))
            .collect::<Vec<_>>()
    };
    found.extend(extra("", &|name| name == MANIFEST || name == "src"));
    found.extend(extra("src/", &|name| known.iter().any(|file| file == name)));
    found.sort();
    found
}
