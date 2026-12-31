//! A bundle is a library whose manifest says `"bundle"`: it lists packages and
//! holds no code of its own. Adding it adds each of them as `lib add` would
//! alone, so it gives no right and no way to install that a name alone has not.
use super::install::Release;
use super::*;
use crate::modules::{bundle_list, resolve_path};

/// The tools that come with kscript, which are declared by their version.
const TOOLS: &[&str] = &[MCP, FMT, LSP, "kscript/debug"];

pub(super) fn is(info: &Value) -> bool {
    info["bundle"].is_object()
}

/// The packages that a bundle lists.
pub(super) fn members(info: &Value) -> Vec<String> {
    let listed = info["dependencies"].as_object().into_iter().flatten();
    let shared = listed.filter(|(_, dep)| dep["shared"] == true);
    shared.map(|(id, _)| id.clone()).collect()
}

/// Each bundle that a manifest declares, with what its folder says.
pub(super) fn declared(root: &Path) -> Result<Vec<(String, Value)>> {
    if !has_manifest(root)? {
        return Ok(vec![]);
    }
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let mut found = vec![];
    for (id, dep) in &app.dependencies {
        // A line without a path, or a folder that is not there or cannot be
        // read, which holds no bundle.
        let text = match &dep.path {
            Some(path) => resolve_path(&app, &app.root, path, true)
                .and_then(|folder| read(&folder.join(MANIFEST), &mut 65536)),
            None => app
                .line_manifest(id)
                .and_then(|line| line.ok_or_else(manifest_error)),
        };
        let Ok(text) = text else {
            continue;
        };
        let info: Value = serde_json::from_str(&text).unwrap_or_default();
        if is(&info) {
            found.push((id.clone(), info));
        }
    }
    Ok(found)
}

/// Whether somebody can have a package without a project.
fn user_wide(libraries: &Catalogue, id: &str) -> bool {
    if TOOLS.contains(&id) || id == CHROME {
        return true;
    }
    Release::read(libraries, id).is_ok_and(|release| {
        let commands = release.info["commands"].as_object();
        commands.is_some_and(|all| all.len() == 1 && all.values().all(Value::is_string))
    })
}

fn has(root: &Path, global: bool, id: &str) -> Result<bool> {
    let declared = has_manifest(root)?
        && Package::load(root.to_owned(), None, PathBuf::new())?
            .dependencies
            .contains_key(id);
    if declared {
        return Ok(true);
    }
    // The editor and Chrome are user-wide wherever they were added from.
    let own = global || matches!(id, IDE | CHROME);
    let root = if own {
        crate::global_root()?
    } else {
        root.to_owned()
    };
    let tools = tools_registry::registrations(&root, own, None)?;
    Ok(tools.iter().any(|tool| tool["package"] == id))
}

/// What became of the packages that a bundle lists.
#[derive(Default)]
pub(super) struct Added {
    pub(super) added: Vec<Value>,
    /// Those that are only for a project.
    pub(super) skipped: Vec<Value>,
    pub(super) needs: Vec<Value>,
    /// The commands that they bring into a project.
    pub(super) commands: BTreeSet<String>,
}

/// Adds the listed packages that are not there yet. Each is whole or absent;
/// the ones before a failure stay, and the error names them.
pub(super) fn gather(ids: &[String], global: bool, dry: bool) -> Result<Added> {
    let libraries = Catalogue::load()?;
    let root = match global {
        true => crate::global_root()?,
        false => PathBuf::from("."),
    };
    let mut done = Added::default();
    for id in ids {
        if has(&root, global, id)? {
            continue;
        }
        if global && !user_wide(&libraries, id) {
            let skipped = json!({"package": id, "reason": "project"});
            done.skipped.push(skipped);
            continue;
        }
        if dry {
            done.added.push(json!({"package": id}));
            continue;
        }
        match super::add(id, global, &[]) {
            Ok(mut item) => {
                let needs = item["needs"].as_array_mut();
                done.needs
                    .extend(needs.map(std::mem::take).unwrap_or_default());
                let commands = item["commands"].as_array().into_iter().flatten();
                let names = commands.filter_map(Value::as_str).map(str::to_owned);
                done.commands.extend(names);
                done.added
                    .push(json!({"package": id, "version": item["version"]}));
            }
            Err(mut e) => {
                e["added"] = json!(done.added);
                return Err(e);
            }
        }
    }
    Ok(done)
}

/// After an update: what the bundles list now is added, and what they list no
/// more is named. Nothing that somebody has is taken away.
pub(super) fn follow(
    root: &Path,
    before: &[(String, Value)],
    global: bool,
    dry: bool,
) -> Result<(Added, Vec<Value>)> {
    if before.is_empty() {
        return Ok(Default::default());
    }
    let libraries = Catalogue::load()?;
    let now = declared(root)?;
    let mut wanted = vec![];
    let mut dropped = vec![];
    let mut again = vec![];
    for (id, old) in before {
        // A dry run left the folder as it was: the release says what comes.
        let release = Release::read(&libraries, id).ok().filter(|_| dry);
        let new = release.map(|release| release.info);
        let new = new.or_else(|| now.iter().find(|(n, _)| n == id).map(|(_, i)| i.clone()));
        let Some(new) = new else { continue };
        if let Some(fields) = new.as_object() {
            bundle_list(fields)?;
        }
        let listed = members(&new);
        for member in members(old) {
            if !listed.contains(&member) {
                dropped.push(
                    json!({"package": member, "version": null, "reason": "dropped", "by": id}),
                );
            }
        }
        // One that somebody removed stays removed: only new ones come.
        let had = members(old);
        let new: Vec<_> = listed.into_iter().filter(|m| !had.contains(m)).collect();
        if !new.is_empty() {
            let scope = if global { " --global" } else { "" };
            again.push(format!("kscript lib add {id}{scope}"));
        }
        wanted.extend(new);
    }
    // The bundle has moved already, so only adding it brings the rest.
    let done = gather(&wanted, global, dry).map_err(|mut e| {
        e["help"] = json!(format!("To add the rest, run {}", again.join(" and ")));
        e
    })?;
    Ok((done, dropped))
}
