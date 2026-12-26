//! `lib update`: the installed libraries at the versions of this release. It
//! compiles the main program with them before anything changes, never replaces
//! a folder that somebody changed, and gives no right.
use super::change::{Change, exact, folder, missing, occupied};
use super::install::{Check, Release, conflict, declared, manifest, shares};
use super::*;

/// Whether `version` is after the one the project has, if it has one.
pub(super) fn newer(version: &str, had: Option<&str>) -> bool {
    let read = |text: &str| Version::parse(text).ok();
    match (read(version), had.and_then(read)) {
        (Some(new), Some(old)) => new.compare(&old).is_gt(),
        (new, _) => new.is_some(),
    }
}

fn outcome(id: &str, version: Option<&str>, reason: &str) -> Value {
    json!({"package": id, "version": version, "reason": reason})
}

/// Why an update of packages that were named changes nothing.
fn refused(id: &str, reason: &str) -> Value {
    let (message, help) = match reason {
        "changed" => (
            "The folder of this library was changed",
            "Take your changes out of it, or remove the folder, then update again.",
        ),
        "elsewhere" => (
            "This library is not one that kscript lib add installed",
            "Bring the new version yourself, then run kscript lock.",
        ),
        "newer" => (
            "The project has a newer version than this KScript release",
            "Run kscript update to install a newer release.",
        ),
        _ => (
            "This KScript release has no such library",
            "Run kscript update to install a newer release, or kscript lib remove to take it out.",
        ),
    };
    let mut e = conflict(id, message);
    e["help"] = json!(format!("Nothing was changed. {help}"));
    e
}

/// Why nothing moves while a library that would is not as it was written.
fn changed(id: &str, all: &[&str]) -> Value {
    let mut e = occupied(id);
    let folders: Vec<String> = all.iter().map(|id| folder(id)).collect();
    e["help"] = json!(format!(
        "Nothing was changed. Move these elsewhere, then update again: {}",
        folders.join(", ")
    ));
    e
}

/// Why a library cannot move without another that the project keeps.
fn alone(id: &str, kept: &[String], cause: Value) -> Value {
    let message = "The new version does not work with the version of this library in the project";
    let mut e = conflict(&kept[0], message);
    let more = kept.join(" ");
    e["help"] = json!(format!(
        "Nothing was changed. Move them together: kscript lib update {id} {more}"
    ));
    e["outdated"] = json!(kept);
    e["also"] = json!([cause]);
    e
}

pub(crate) fn update(names: &[String], dry: bool, anyway: bool) -> Result<Value> {
    let root = Path::new(".");
    let libraries = Catalogue::load()?;
    if !has_manifest(root)? {
        return Err(error(
            "KS_MANIFEST",
            "Run this in a folder with a kscript.json",
        ));
    }
    let mut change = Change::begin(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(true)?.into_iter().collect();
    let mut data = manifest(root, &app)?;
    // Commands that a package keeps beside the project, not in its manifest.
    let commands = tools_registry::registrations(root, false, None)?;
    let command = |id: &str| commands.iter().find(|info| info["package"] == id);
    for name in names {
        if !app.dependencies.contains_key(name) && command(name).is_none() {
            let mut e = error(
                "KS_PACKAGE_NOT_FOUND",
                "kscript.json does not declare this package",
            );
            e["package"] = json!(name);
            return Err(e);
        }
    }
    let wanted = |id: &str| names.is_empty() || names.iter().any(|name| name == id);
    let mut updated = vec![];
    let mut added = vec![];
    let mut kept = vec![];
    let mut queue = VecDeque::new();
    let mut again = vec![];
    // Libraries with a newer release whose folder is not as it was written.
    let mut edited: Vec<&str> = vec![];
    for (id, dep) in &app.dependencies {
        if !wanted(id) {
            continue;
        }
        if let Some(had) = &dep.tool_version {
            // It comes with kscript itself.
            match tool_release(&libraries, id) {
                Ok(new) if newer(&new, Some(had)) => {
                    updated.push(json!({"package": id, "from": had, "to": new}));
                    if let Some(dep) = declared(&mut data, id) {
                        dep["version"] = json!(new);
                    }
                }
                _ => kept.push(outcome(id, Some(had), "current")),
            }
            continue;
        }
        let place = root.join(folder(id));
        let had = dep.pin.as_ref().and_then(|pin| pin["version"].as_str());
        let release = Release::read(&libraries, id).ok();
        let reason = match (&dep.pin, &release) {
            (None, _) => "elsewhere",
            _ if !id.starts_with("kscript/") || dep.path.as_ref() != Some(&folder(id)) => {
                "elsewhere"
            }
            (Some(pin), _) if !missing(&place) && !exact(&place, pin) => "changed",
            (_, None) => "absent",
            (_, Some(release)) if newer(release.version(), had) => "",
            // The same bytes come back for a folder that is gone.
            (_, Some(release)) if missing(&place) && release.pinned(dep) => "",
            (_, Some(release)) if had == Some(release.version()) => "current",
            _ => "newer",
        };
        let release = match release {
            Some(release) if reason.is_empty() => release,
            // It would have to be written over.
            Some(release) if reason == "changed" && newer(release.version(), had) => {
                edited.push(id);
                continue;
            }
            _ if reason == "current" || names.is_empty() => {
                let mut item = outcome(id, had, reason);
                if reason != "current"
                    && let Some(release) = &release
                {
                    item["catalogue"] = json!(release.version());
                }
                kept.push(item);
                continue;
            }
            _ => return Err(refused(id, reason)),
        };
        release.compiler()?;
        if newer(release.version(), had) {
            updated.push(json!({"package": id, "from": had, "to": release.version()}));
        } else {
            added.push(json!({"package": id, "version": release.version()}));
        }
        queue.push_back(release);
    }
    if let Some(id) = edited.first() {
        return Err(changed(id, &edited));
    }
    for info in &commands {
        let (Some(id), had) = (info["package"].as_str(), info["version"].as_str()) else {
            continue;
        };
        if !wanted(id) {
            continue;
        }
        match Release::read(&libraries, id) {
            Ok(release) if newer(release.version(), had) => {
                release.compiler()?;
                updated.push(json!({"package": id, "from": had, "to": release.version()}));
                again.push(id);
            }
            _ => kept.push(outcome(id, had, "current")),
        }
    }
    let mut ids: Vec<String> = vec![];
    // What each of them needs of the packages that the project has.
    let mut beside: Vec<(String, String)> = vec![];
    while let Some(release) = queue.pop_front() {
        for id in shares(&release.info) {
            beside.push((release.id.clone(), id.clone()));
            if data["dependencies"].get(id).is_some()
                || app.dependencies.contains_key(id)
                || !id.starts_with("kscript/")
            {
                continue;
            }
            let new = Release::read(&libraries, id).map_err(|_| refused(id, "absent"))?;
            new.compiler()?;
            added.push(json!({"package": id, "version": new.version()}));
            data["dependencies"][id] = new.declaration();
            queue.push_back(new);
        }
        if let Some(dep) = declared(&mut data, &release.id) {
            dep["pin"] = release.declaration()["pin"].take();
        }
        let was = app.dependencies.get(&release.id);
        change.stage(&release, false, was.and_then(|dep| dep.pin.as_ref()))?;
        ids.push(release.id);
    }
    let changed = !updated.is_empty() || !added.is_empty();
    let mut needs = vec![];
    let mut problems = Value::Null;
    if !ids.is_empty() {
        let mut check = Check::new(root, &data, &change, &omit)?;
        for id in &ids {
            let source = format!("import {} as it\n", json!(id));
            let Some(e) = check.refusal(Some(source))? else {
                continue;
            };
            // It may only compile inside a program, unless an older copy that
            // stays is in the way.
            let behind = |other: &String| {
                let dep = app.dependencies.get(other);
                let had = dep.and_then(|dep| dep.pin.as_ref()?["version"].as_str());
                let release = Release::read(&libraries, other);
                !ids.contains(other) && release.is_ok_and(|r| newer(r.version(), had))
            };
            let needed = beside.iter().filter(|(user, _)| user == id);
            let needed = needed.map(|(_, other)| other).filter(|other| behind(other));
            let kept: Vec<String> = needed.cloned().collect();
            if !kept.is_empty() && problems.is_null() {
                problems = alone(id, &kept, change.named(e));
            }
        }
        let main = match app.entry.as_os_str().is_empty() {
            true => root.join("main.kscript"),
            false => app.entry.clone(),
        };
        if problems.is_null() && main.is_file() {
            let real = main.canonicalize().map_err(|_| denied())?;
            check.enter(real)?;
            if let Some(e) = check.refusal(None)? {
                problems = change.named(e);
            }
        }
        needs = check.needs;
    }
    if problems["outdated"].is_array() && !anyway {
        return Err(problems);
    }
    if !problems.is_null() && !anyway {
        let mut e = error(
            "KS_PACKAGE_CONFLICT",
            "The main program does not compile with the new versions",
        );
        e["help"] = json!(
            "Nothing was changed. To take the new versions first and then change your code: kscript lib update --anyway"
        );
        let mut also = match problems.as_object_mut().and_then(|e| e.remove("also")) {
            Some(Value::Array(also)) => also,
            _ => vec![],
        };
        also.insert(0, problems);
        e["also"] = Value::Array(also);
        return Err(e);
    }
    if !dry && changed {
        for id in again {
            super::add(id, false, &[])?;
        }
        change.commit(&data, &omit)?;
    }
    Ok(json!({
        "updated": updated, "added": added, "kept": kept, "needs": needs,
        "changed": changed && !dry, "compiles": problems.is_null()
    }))
}
