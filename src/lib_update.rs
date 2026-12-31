//! `lib update`: the installed libraries at the versions of this release. It
//! compiles the main program with them before anything changes, never replaces
//! a folder that somebody changed, and gives no right. Then it renews every
//! lock, or none: see `Renewal`.
//!
//! `kscript make app` copies libraries without a pin. Such a copy counts as
//! installed only while its bytes are exactly those of a release.
use super::super::locks::Renewal;
use super::bundle;
use super::change::{Change, exact, folder, missing, occupied, slug};
use super::global::{registration, replace_all};
use super::install::{Check, Release, conflict, declared, manifest, shares};
use super::*;

const RELEASED: &str = include_str!("released_packages.txt");

/// Whether this is a `kscript/` library where `lib add` or `make app` puts one.
fn ours(id: &str, dep: &Dependency) -> bool {
    let at = dep.path.as_deref();
    id.starts_with("kscript/") && at.is_some_and(|at| at == folder(id) || at == slug(id))
}

/// The pin of a copy that has none, when nothing in its folder is anybody's
/// own: it holds what this release has, or what an earlier one had.
fn copied(
    place: &Path,
    id: &str,
    release: Option<&Release>,
    libraries: &Catalogue,
) -> Option<Value> {
    if let Some(release) = release {
        let pin = release.declaration()["pin"].take();
        if exact(place, &pin) {
            return Some(pin);
        }
    }
    // A catalogue brings the list of the releases up to its own.
    let later = libraries.file("released.txt").unwrap_or_default();
    RELEASED.lines().chain(later.lines()).find_map(|line| {
        let mut words = line.split(' ');
        if words.next() != Some(id) {
            return None;
        }
        let pin = json!({"version": words.next()?, "sha256": words.next()?});
        exact(place, &pin).then_some(pin)
    })
}

/// What the installed catalogue has of a library, unless the publisher
/// withdrew it.
fn installed_release(libraries: &Catalogue, id: &str) -> Option<Release> {
    let release = Release::read(libraries, id).ok()?;
    #[cfg(feature = "host")]
    if super::newest_libraries::withdrawn(&release).unwrap_or(true) {
        return None;
    }
    Some(release)
}

/// Whether `version` is after the one the project has, if it has one.
pub(super) fn newer(version: &str, had: Option<&str>) -> bool {
    let read = |text: &str| Version::parse(text).ok();
    match (read(version), had.and_then(read)) {
        (Some(new), Some(old)) => new.compare(&old).is_gt(),
        (new, _) => new.is_some(),
    }
}

pub(super) fn outcome(id: &str, version: Option<&str>, reason: &str) -> Value {
    json!({"package": id, "version": version, "reason": reason})
}

/// Why an update of packages that were named changes nothing.
pub(super) fn refused(id: &str, reason: &str) -> Value {
    let (message, help) = match reason {
        "local" => (
            "This tool was added from a folder, not from the KScript release",
            "Add it again from its folder: kscript lib add ./FOLDER --global",
        ),
        "right" => (
            "The new version needs a right, which a user-wide tool cannot have",
            "The old version stays. Add the library to a project to give it the right.",
        ),
        "command" => (
            "The new version no longer offers a command like this one",
            "The old version stays. Run kscript lib add to take the new one.",
        ),
        "changed" => (
            "The folder of this library was changed",
            "Move the folder away, so that your changes stay in it, then update again.",
        ),
        "kscript" => (
            "The newest version needs a newer KScript",
            "Run kscript update, then update again.",
        ),
        "download" => (
            "The newest version could not be downloaded",
            "Run this again with a network.",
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
fn changed(all: &[(&str, String)]) -> Value {
    let (id, at) = &all[0];
    let mut e = occupied(id, at);
    let folders: Vec<&str> = all.iter().map(|(_, at)| at.as_str()).collect();
    e["help"] = json!(format!(
        "Nothing was changed. Move these elsewhere, then update again: {}",
        folders.join(", ")
    ));
    e
}

/// What each of these programs reaches, for those that compile.
fn vouching(
    root: &Path,
    data: &Value,
    change: &Change,
    omit: &[String],
    programs: Vec<PathBuf>,
) -> Result<Vec<crate::modules::Reached>> {
    let mut found = vec![];
    for program in programs {
        let Ok(program) = program.canonicalize() else {
            continue;
        };
        // Its own, for the rights that one program lacks are not another's.
        let mut check = Check::new(root, data, change, omit)?;
        check.enter(program)?;
        if check.refusal(None)?.is_none() {
            found.push(check.reached()?);
        }
    }
    Ok(found)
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
    update_in(Path::new("."), names, dry, anyway)
}

pub(crate) fn update_in(root: &Path, names: &[String], dry: bool, anyway: bool) -> Result<Value> {
    // Those from git have their own versions, and move apart from the rest.
    let from_git = super::published::from_git(root)?;
    let theirs: Vec<String> = names
        .iter()
        .filter(|n| from_git.contains(n))
        .cloned()
        .collect();
    let ours: Vec<String> = names
        .iter()
        .filter(|n| !from_git.contains(n))
        .cloned()
        .collect();
    let git = match from_git.is_empty() || (!names.is_empty() && theirs.is_empty()) {
        true => Default::default(),
        false => super::published::update(root, &theirs, dry)?,
    };
    let bundles = bundle::declared(root)?;
    // A project with packages from git alone needs no catalogue.
    let catalogue = match names.is_empty() {
        true => from_git.is_empty() || super::published::has_others(root)?,
        false => !ours.is_empty(),
    };
    // The newest lists first: a project's libraries move by them.
    #[cfg(feature = "host")]
    let lists = match catalogue && first_party(root)? {
        true => super::newest_libraries::refresh()?,
        false => None,
    };
    let mut reply = match catalogue {
        true => update_at(root, &ours, dry, anyway)?,
        false => json!({"updated": [], "added": [], "kept": [], "needs": [],
            "changed": false, "compiles": null}),
    };
    let names = ours.as_slice();
    let moved = !git.updated.is_empty() || !git.added.is_empty();
    if moved && !dry {
        reply["changed"] = json!(true);
    }
    if let Some(kept) = reply["kept"].as_array_mut() {
        kept.retain(|item| {
            let id = item["package"].as_str().unwrap_or_default();
            !from_git.iter().any(|git| git == id)
        });
    }
    for (key, items) in [
        ("updated", git.updated),
        ("added", git.added),
        ("kept", git.kept),
        ("needs", git.needs),
    ] {
        if let Some(list) = reply[key].as_array_mut() {
            list.extend(items);
        }
    }
    let named = |(id, _): &&(String, Value)| names.is_empty() || names.contains(id);
    let bundles: Vec<_> = bundles.iter().filter(named).cloned().collect();
    let (done, dropped) =
        bundle::follow(root, &bundles, false, dry).map_err(|e| after(e, &reply, dry))?;
    merge(&mut reply, done, dropped, dry);
    #[cfg(feature = "host")]
    if let Some(lists) = lists {
        reply["catalogue"] = json!(lists);
    }
    Ok(reply)
}

/// Whether the project has a `kscript/` library that the lists could move.
#[cfg(feature = "host")]
fn first_party(root: &Path) -> Result<bool> {
    if !has_manifest(root)? {
        return Ok(false);
    }
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let mut all = app.dependencies.iter();
    Ok(all.any(|(id, dep)| ours(id, dep) || dep.stored.is_some()))
}

/// A failure after the update moved packages says which, so that none is lost
/// from sight.
pub(super) fn after(mut e: Value, reply: &Value, dry: bool) -> Value {
    if !dry {
        e["updated"] = reply["updated"].clone();
    }
    e
}

/// The commands that a package folder declares.
fn command_names(folder: &Path) -> Option<Vec<String>> {
    let text = read(&folder.join(MANIFEST), &mut 65536).ok()?;
    let info: Value = serde_json::from_str(&text).ok()?;
    Some(info["commands"].as_object()?.keys().cloned().collect())
}

/// Puts what the bundles brought into the reply of an update.
pub(super) fn merge(reply: &mut Value, done: bundle::Added, dropped: Vec<Value>, dry: bool) {
    if !dry && !done.added.is_empty() {
        reply["changed"] = json!(true);
    }
    if !done.commands.is_empty() {
        let had = reply["commands"].as_array().into_iter().flatten();
        let mut all: BTreeSet<String> = had.filter_map(Value::as_str).map(str::to_owned).collect();
        all.extend(done.commands);
        reply["commands"] = json!(all);
    }
    // One entry for a package: that its bundle dropped it says more.
    if let Some(kept) = reply["kept"].as_array_mut() {
        kept.retain(|item| !dropped.iter().any(|d| d["package"] == item["package"]));
    }
    for (key, items) in [
        ("added", done.added),
        ("needs", done.needs),
        ("kept", done.skipped),
        ("kept", dropped),
    ] {
        if let Some(list) = reply[key].as_array_mut() {
            list.extend(items);
        }
    }
}

/// The update of the packages that the manifest in `root` declares.
pub(super) fn update_at(root: &Path, names: &[String], dry: bool, anyway: bool) -> Result<Value> {
    let libraries = Catalogue::load()?;
    if !has_manifest(root)? {
        return Err(error(
            "KS_MANIFEST",
            "Run this in a folder with a kscript.json",
        ));
    }
    let mut change = Change::begin(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let whole = root.canonicalize().map_err(|_| denied())?;
    let renewal = Renewal::of(&Package::load(whole, None, PathBuf::new())?);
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
    // The new registrations of those commands.
    let mut again = vec![];
    // What each folder holds.
    let mut pins: BTreeMap<&str, Value> = BTreeMap::new();
    // Libraries with a newer release whose folder is not as it was written,
    // and where each one is.
    let mut edited: Vec<(&str, String)> = vec![];
    #[cfg(feature = "host")]
    for (id, dep) in &app.dependencies {
        if let Some(stored) = &dep.stored {
            pins.insert(id, json!({"version": stored.version}));
        }
    }
    for (id, dep) in &app.dependencies {
        let pin = match (&dep.pin, &dep.path) {
            (None, Some(at)) if ours(id, dep) => {
                let release = Release::read(&libraries, id).ok();
                copied(&root.join(at), id, release.as_ref(), &libraries)
            }
            (pin, _) => pin.clone(),
        };
        if let Some(pin) = pin {
            pins.insert(id, pin);
        }
    }
    // What moves to a version of the list is fetched together, before anything
    // else is decided.
    #[cfg(feature = "host")]
    {
        let moving = app.dependencies.iter().filter_map(|(id, dep)| {
            if !wanted(id) || !(ours(id, dep) || dep.stored.is_some()) {
                return None;
            }
            let had = pins
                .get(id.as_str())
                .and_then(|pin| pin["version"].as_str());
            let offer = super::newest_libraries::offered(id)?;
            newer(&offer.version, had).then(|| (id.clone(), offer))
        });
        let moving: Vec<_> = moving.collect();
        if super::newest_libraries::fits() {
            super::newest_libraries::gather(&app.root, &moving)?;
        }
    }
    for (id, dep) in &app.dependencies {
        if !wanted(id) {
            continue;
        }
        #[cfg(feature = "host")]
        if let Some(stored) = &dep.stored {
            use super::newest_libraries::{fits, offered, release};
            let had = Some(stored.version.as_str());
            let reason = match offered(id) {
                None => "absent",
                Some(offer) if offer.version == stored.version => "current",
                Some(offer) if !newer(&offer.version, had) => "newer",
                Some(_) if !fits() => "kscript",
                Some(offer) => match release(&app.root, id, &offer) {
                    Ok(new) if new.compiler().is_ok() => {
                        updated.push(json!({"package": id, "from": had, "to": offer.version}));
                        queue.push_back((new, Some(offer), true));
                        continue;
                    }
                    Ok(_) => "kscript",
                    Err(e) if super::newest_libraries::missed(&e) => "download",
                    Err(e) => return Err(e),
                },
            };
            if reason != "current" && !names.is_empty() {
                return Err(refused(id, reason));
            }
            kept.push(outcome(id, had, reason));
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
        let ours = ours(id, dep);
        let place = match &dep.path {
            Some(at) if ours => root.join(at),
            _ => root.join(folder(id)),
        };
        #[cfg_attr(not(feature = "host"), allow(unused_mut))]
        let mut release = installed_release(&libraries, id);
        let pin = pins.get(id.as_str());
        let had = pin.and_then(|pin| pin["version"].as_str());
        // Why the newest version of the list cannot be taken, if it cannot.
        #[cfg_attr(not(feature = "host"), allow(unused_mut))]
        let mut held = None;
        // The list has no newer version than the project's folder holds.
        #[cfg_attr(not(feature = "host"), allow(unused_mut))]
        let mut current = false;
        #[cfg_attr(not(feature = "host"), allow(unused_mut))]
        let mut listed = false;
        #[cfg(feature = "host")]
        if ours {
            use super::newest_libraries as list;
            let latest = list::offered(id);
            current = !missing(&place)
                && latest
                    .as_ref()
                    .is_some_and(|offer| had == Some(offer.version.as_str()));
            let beyond = |offer: &list::Offer| {
                let installed = release.as_ref().map(Release::version);
                !current
                    && newer(&offer.version, installed)
                    && !had.is_some_and(|had| newer(had, Some(&offer.version)))
            };
            if let Some(offer) = latest.filter(beyond) {
                match list::fits().then(|| list::release(&app.root, id, &offer)) {
                    Some(Ok(new)) if new.compiler().is_ok() => {
                        release = Some(new);
                        listed = true;
                    }
                    Some(Err(e)) if list::missed(&e) => held = Some("download"),
                    Some(Err(e)) => return Err(e),
                    _ => held = Some("kscript"),
                }
            }
        }
        let reason = match (pin, &release) {
            _ if !ours => "elsewhere",
            (None, _) if !missing(&place) => "changed",
            (Some(pin), _) if !missing(&place) && !exact(&place, pin) => "changed",
            _ if current && !release.as_ref().is_some_and(|r| newer(r.version(), had)) => "current",
            (_, None) => held.unwrap_or("absent"),
            (_, Some(release)) if newer(release.version(), had) => "",
            // The same bytes come back for a folder that is gone.
            (_, Some(release)) if missing(&place) && release.pinned(dep) => "",
            // A folder that is gone and that no published version brings back.
            (_, Some(release)) if had == Some(release.version()) && missing(&place) => {
                held.unwrap_or("absent")
            }
            (_, Some(release)) if had == Some(release.version()) => held.unwrap_or("current"),
            _ => held.unwrap_or("newer"),
        };
        let release = match release {
            Some(release) if reason.is_empty() => release,
            // It would have to be written over.
            Some(release) if reason == "changed" && newer(release.version(), had) => {
                edited.push((id, dep.path.clone().unwrap_or_else(|| folder(id))));
                continue;
            }
            _ if reason == "current" || names.is_empty() => {
                let mut item = outcome(id, had, reason);
                if reason != "current"
                    && let Some(release) = &release
                {
                    item["catalogue"] = json!(release.version());
                }
                if reason == "changed" {
                    item["path"] = json!(dep.path);
                }
                kept.push(item);
                continue;
            }
            _ => return Err(refused(id, reason)),
        };
        release.compiler()?;
        if had.is_some() && newer(release.version(), had) {
            updated.push(json!({"package": id, "from": had, "to": release.version()}));
        } else {
            added.push(json!({"package": id, "version": release.version()}));
        }
        queue.push_back((release, None, listed));
    }
    if !edited.is_empty() {
        return Err(changed(&edited));
    }
    // Every form is checked here, before the first one is written.
    for info in &commands {
        let (Some(id), had) = (info["package"].as_str(), info["version"].as_str()) else {
            continue;
        };
        if !wanted(id) {
            continue;
        }
        let release = match installed_release(&libraries, id) {
            Some(release) if newer(release.version(), had) => release,
            _ => {
                kept.push(outcome(id, had, "current"));
                continue;
            }
        };
        release.compiler()?;
        let command = info["command"].as_str().ok_or_else(manifest_error)?;
        match registration(root, &release, command, "project")? {
            Ok(file) => {
                updated.push(json!({"package": id, "from": had, "to": release.version()}));
                again.push(file);
            }
            Err(reason) if names.is_empty() => kept.push(outcome(id, had, reason)),
            Err(reason) => return Err(refused(id, reason)),
        }
    }
    let mut ids: Vec<String> = vec![];
    // The commands that the project did not have.
    let mut commands_added = BTreeSet::new();
    // What each of them needs of the packages that the project has.
    let mut beside: Vec<(String, String)> = vec![];
    // A library comes with the version of the list when the line of what
    // brought it has no path: its own line has that form too.
    while let Some((release, offer, listed)) = queue.pop_front() {
        for id in shares(&release.info) {
            beside.push((release.id.clone(), id.clone()));
            if data["dependencies"].get(id).is_some()
                || app.dependencies.contains_key(id)
                || !id.starts_with("kscript/")
            {
                continue;
            }
            // Where what brought it came from, and else the other place.
            let installed = || installed_release(&libraries, id);
            #[cfg(feature = "host")]
            let (new, from) = {
                use super::newest_libraries as list;
                let newest = |offer: list::Offer| match list::release(&app.root, id, &offer) {
                    Ok(new) => Ok((new, Some(offer))),
                    Err(e) if list::missed(&e) => Err(refused(id, "download")),
                    Err(e) => Err(e),
                };
                match (listed, offer.is_some(), installed()) {
                    (false, _, Some(new)) => (new, None),
                    (_, stored, held) => match (list::offered(id), held) {
                        (Some(offer), _) => newest(offer)?,
                        (None, Some(new)) if !stored => (new, None),
                        _ => return Err(refused(id, "absent")),
                    },
                }
            };
            #[cfg(not(feature = "host"))]
            let (new, from): (Release, Option<()>) =
                (installed().ok_or_else(|| refused(id, "absent"))?, None);
            new.compiler()?;
            added.push(json!({"package": id, "version": new.version()}));
            let mut line = new.declaration();
            // A line has the form of the one of what brought it.
            #[cfg(feature = "host")]
            let stored_line = from.as_ref().filter(|_| offer.is_some());
            #[cfg(feature = "host")]
            if let Some(from) = stored_line {
                line.as_object_mut()
                    .ok_or_else(manifest_error)?
                    .remove("path");
                line["pin"] = from.pin();
            }
            data["dependencies"][id] = line;
            #[cfg(feature = "host")]
            {
                let listed = from.is_some();
                queue.push_back((new, from.filter(|_| offer.is_some()), listed));
            }
            #[cfg(not(feature = "host"))]
            {
                let _ = (from, listed);
                queue.push_back((new, None, false));
            }
        }
        let had = app.dependencies.get(&release.id);
        // A line without a path has no folder: kscript.json alone moves.
        #[cfg(feature = "host")]
        if let Some(offer) = offer {
            if let Some(line) = declared(&mut data, &release.id) {
                line["pin"] = offer.pin();
            }
            ids.push(release.id);
            continue;
        }
        #[cfg(not(feature = "host"))]
        let _ = (offer, listed);
        let has = had.and_then(|dep| command_names(&root.join(dep.path.as_ref()?)));
        let has = has.unwrap_or_default();
        let new = release.commands()?.into_iter();
        commands_added.extend(new.filter(|name| !has.contains(name)));
        if let Some(dep) = declared(&mut data, &release.id) {
            dep["pin"] = release.declaration()["pin"].take();
        }
        change.stage(&release, false, had, pins.get(release.id.as_str()))?;
        ids.push(release.id);
    }
    let changed = !updated.is_empty() || !added.is_empty();
    let mut needs = vec![];
    let mut problems = Value::Null;
    let main = match app.entry.as_os_str().is_empty() {
        true => root.join("main.kscript"),
        false => app.entry.clone(),
    };
    // Also when nothing moves: the reply says whether the project compiles.
    let there = main.is_file();
    let mut lacks = false;
    // A moved library is what does not compile, so the main program is not.
    let mut library = false;
    if !ids.is_empty() || there {
        let mut check = Check::new(root, &data, &change, &omit)?;
        // The main program first: a right that only a library lacks is not its.
        let mut broken = None;
        if there {
            let scratch = check.entry();
            check.enter(main.canonicalize().map_err(|_| denied())?)?;
            broken = check.refusal(None)?;
            lacks = !check.needs.is_empty();
            check.enter(scratch)?;
        }
        // What each program and test that compiles reaches, and the project
        // as it is now. Read only when a library does not compile alone.
        let mut held = None;
        let mut before = None;
        for id in &ids {
            let source = format!("import {} as it\n", json!(id));
            let Some(mut e) = check.refusal(Some(source.clone()))? else {
                continue;
            };
            // It may only compile inside a program, unless an older copy that
            // stays is in the way.
            let behind = |other: &String| {
                let pin = pins.get(other.as_str());
                let had = pin.and_then(|pin| pin["version"].as_str());
                let release = installed_release(&libraries, other);
                !ids.contains(other) && release.is_some_and(|r| newer(r.version(), had))
            };
            let needed = beside.iter().filter(|(user, _)| user == id);
            let needed = needed.map(|(_, other)| other).filter(|other| behind(other));
            let kept: Vec<String> = needed.cloned().collect();
            if !kept.is_empty() {
                if problems.is_null() {
                    problems = alone(id, &kept, change.named(e));
                }
                continue;
            }
            if held.is_none() {
                let mut programs = vec![];
                if there {
                    programs.push(main.clone());
                }
                #[cfg(feature = "testing")]
                programs.extend(crate::test_runner::test_files(root)?);
                held = Some(vouching(root, &data, &change, &omit, programs)?);
            }
            if held.iter().flatten().any(|program| program.holds(id)) {
                continue;
            }
            // One that failed this way before the move needs a program that
            // nothing here is, and is no worse now.
            if before.is_none() {
                before = Some(Check::current(root, &omit)?);
            }
            let was = before.as_mut().map(|check| check.refusal(Some(source)));
            let was = was.transpose()?.flatten();
            if was.is_none_or(|was| was["code"] != e["code"]) && problems.is_null() {
                e["package"] = json!(id);
                problems = change.named(e);
                library = true;
            }
        }
        if problems.is_null()
            && let Some(e) = broken
        {
            problems = change.named(e);
        }
        needs = check.needs;
    }
    if problems["outdated"].is_array() && !anyway {
        return Err(problems);
    }
    // A program that was broken before stops no update that moves no library.
    if !problems.is_null() && !anyway && !ids.is_empty() {
        let mut e = error(
            "KS_PACKAGE_CONFLICT",
            match library {
                true => "A library does not compile with the new versions",
                false => "The main program does not compile with the new versions",
            },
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
    let mut locks = Value::Null;
    if !dry && changed {
        let named = |item: &Value| item["package"].as_str().map(str::to_owned);
        let moved: BTreeSet<String> = updated.iter().chain(&added).filter_map(named).collect();
        let blocked = (!problems.is_null()).then(|| json!({"why": "compile"}));
        // What can refuse comes before the commands move.
        change.keep_line_ends(root)?;
        replace_all(&again)?;
        change.commit(&data, &omit)?;
        locks = renewal.renew(&moved, blocked);
    }
    // Unknown without a main program, unless a library already failed.
    let compiles = (there || !problems.is_null()).then(|| problems.is_null() && !lacks);
    let mut reply = json!({
        "updated": updated, "added": added, "kept": kept, "needs": needs,
        "changed": changed && !dry, "compiles": compiles
    });
    if !locks.is_null() {
        reply["locks"] = locks;
    }
    if !commands_added.is_empty() {
        reply["commands"] = json!(commands_added);
    }
    if !problems.is_null() {
        reply["problems"] = problems;
    }
    Ok(reply)
}
