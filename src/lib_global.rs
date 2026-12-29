//! `lib update --global`: the user-wide tools at the versions of this release.
//! Nothing of a project is read or written, and no right is given.
use super::bundle;
use super::change::missing;
use super::install::Release;
use super::update::{after, merge, newer, outcome, refused, update_at};
use super::*;

pub(crate) fn update_global(names: &[String], dry: bool) -> Result<Value> {
    let root = crate::global_root()?;
    let libraries = Catalogue::load()?;
    // Nothing is made for somebody who has no tools.
    let app = match missing(&root) {
        true => None,
        false => Some(Package::load(root.clone(), None, PathBuf::new())?),
    };
    let tools = match app {
        Some(_) => tools_registry::registrations(&root, true, None)?,
        None => vec![],
    };
    let declared = app.iter().flat_map(|app| &app.dependencies);
    for name in names {
        if !declared.clone().any(|(id, _)| id == name)
            && !tools.iter().any(|info| info["package"] == *name)
        {
            let mut e = error("KS_PACKAGE_NOT_FOUND", "No user-wide tool has this name");
            e["package"] = json!(name);
            return Err(e);
        }
    }
    let wanted = |id: &str| names.is_empty() || names.iter().any(|name| name == id);
    let mut updated = vec![];
    let mut kept = vec![];
    // Why a tool stays. One that was named has to move or to be current.
    let mut stays = |id: &str, version: Option<&str>, reason: &str| {
        if !names.is_empty() && reason != "current" {
            return Err(refused(id, reason));
        }
        kept.push(outcome(id, version, reason));
        Ok(())
    };
    // A bundle is a folder here too, and moves as one does in a project.
    let bundles = match app {
        Some(_) => bundle::declared(&root)?,
        None => vec![],
    };
    let bundles: Vec<_> = bundles.into_iter().filter(|(id, _)| wanted(id)).collect();
    for (id, dep) in declared {
        if !wanted(id) || bundles.iter().any(|(bundle, _)| bundle == id) {
            continue;
        }
        // A tool that comes with kscript is declared by its version, and a
        // manifest with another version than this one is not read at all.
        match &dep.tool_version {
            Some(had) => stays(id, Some(had), "current")?,
            None => {
                let pin = dep.pin.as_ref();
                let had = pin.and_then(|pin| pin["version"].as_str());
                stays(id, had, "elsewhere")?;
            }
        }
    }
    let mut snapshots = vec![];
    for info in &tools {
        let (Some(id), Some(had), Some(command)) = (
            info["package"].as_str(),
            info["version"].as_str(),
            info["command"].as_str(),
        ) else {
            return Err(manifest_error());
        };
        if !wanted(id) {
            continue;
        }
        // It came from a folder, which only its owner knows.
        if !id.starts_with("kscript/") {
            stays(id, Some(had), "local")?;
            continue;
        }
        let Ok(release) = Release::read(&libraries, id) else {
            stays(id, Some(had), "absent")?;
            continue;
        };
        if !newer(release.version(), Some(had)) {
            let same = release.version() == had;
            stays(id, Some(had), if same { "current" } else { "newer" })?;
            continue;
        }
        release.compiler()?;
        match registration(&root, &release, command, "global")? {
            Ok(file) => {
                updated.push(json!({"package": id, "from": had, "to": release.version()}));
                snapshots.push(file);
            }
            Err(reason) => stays(id, Some(had), reason)?,
        }
    }
    let changed = !updated.is_empty();
    if !dry {
        replace_all(&snapshots)?;
    }
    let mut reply = json!({
        "scope": "Global", "updated": updated, "added": [], "kept": kept, "needs": [],
        "changed": changed && !dry, "compiles": null
    });
    if !bundles.is_empty() {
        let ids: Vec<String> = bundles.iter().map(|(id, _)| id.clone()).collect();
        let moved = update_at(&root, &ids, dry, false).map_err(|e| after(e, &reply, dry))?;
        for key in ["updated", "kept"] {
            if let (Some(all), Some(more)) = (reply[key].as_array_mut(), moved[key].as_array()) {
                all.extend(more.iter().cloned());
            }
        }
        if moved["changed"] == true {
            reply["changed"] = json!(true);
        }
        let (done, dropped) =
            bundle::follow(&root, &bundles, true, dry).map_err(|e| after(e, &reply, dry))?;
        merge(&mut reply, done, dropped, dry);
    }
    Ok(reply)
}

/// The file that registers `command` at this release, and its new text, or why
/// the old one stays. Nothing is written.
pub(super) fn registration(
    root: &Path,
    release: &Release,
    command: &str,
    scope: &str,
) -> Result<std::result::Result<(PathBuf, String), &'static str>> {
    let id = release.id.as_str();
    let declares = &release.info["commands"][command];
    let export = match id {
        // The package declares no command: this one is part of the CLI.
        CHROME => Some("extension"),
        _ => declares.as_str(),
    };
    let one = id == CHROME
        || release.info["commands"]
            .as_object()
            .is_some_and(|c| c.len() == 1);
    let Some(export) = export.filter(|_| release.parts.is_empty() && one) else {
        // One that runs in a project needs that project's rights.
        return Ok(Err(if declares.is_object() {
            "right"
        } else {
            "command"
        }));
    };
    if id != CHROME {
        match Handler::compile(&release.source, export) {
            Ok(_) => {}
            // Such a command has no rights, and none can be given.
            Err(code) if matches!(code.as_str(), "KS_HOST" | "KS_GRANT") => {
                return Ok(Err("right"));
            }
            Err(code) => {
                let mut e = crate::failure(&code);
                e["package"] = json!(id);
                return Err(e);
            }
        }
    }
    let next = json!({
        "package": id, "version": release.version(), "command": command, "export": export,
        "source": release.source, "sourceSha256": digest(&release.source),
        "manifestSha256": digest(&release.manifest), "scope": scope
    });
    let folder = match scope {
        "global" => "tools",
        _ => ".kscript-tools",
    };
    let name = format!("{}.json", tools_registry::key(command, id));
    Ok(Ok((root.join(folder).join(name), next.to_string())))
}

/// Replaces every file, or none. All are written beside their places first, so
/// that only renames are left. A process that is killed between two of them
/// leaves each file whole, some new and some old.
pub(super) fn replace_all(files: &[(PathBuf, String)]) -> Result<()> {
    let waits = |path: &PathBuf| path.with_extension(format!("{}.new", std::process::id()));
    let failed = || error("KS_WRITE", "Cannot save the tools");
    let mut before = vec![];
    let written = files.iter().try_for_each(|(path, next)| {
        before.push(read(path, &mut (4 * 1024 * 1024))?);
        // Left by a killed process that had this number.
        let _ = fs::remove_file(waits(path));
        store(&waits(path), next.as_bytes())
    });
    let mut moved = 0;
    let done = written.and_then(|()| {
        files.iter().try_for_each(|(path, _)| {
            fs::rename(waits(path), path).map_err(|_| failed())?;
            moved += 1;
            Ok(())
        })
    });
    if done.is_err() {
        // One that cannot be put back does not keep the others from it.
        for ((path, _), old) in files.iter().zip(before).take(moved) {
            let _ = commit_lock(path, &old);
        }
        for (path, _) in files {
            let _ = fs::remove_file(waits(path));
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_that_fails_halfway_leaves_every_file_as_it_was() {
        let name = format!("ks-replace-all-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let (first, second) = (root.join("a.json"), root.join("b.json"));
        fs::write(&first, "old").unwrap();
        let next = |path: &PathBuf| (path.clone(), "new".to_owned());
        // The second has nothing to read, then the first was not yet moved.
        assert!(replace_all(&[next(&first), next(&second)]).is_err());
        assert_eq!(fs::read_to_string(&first).unwrap(), "old");
        // Listed twice, so the second rename finds nothing left to move.
        assert!(replace_all(&[next(&first), next(&first)]).is_err());
        assert_eq!(fs::read_to_string(&first).unwrap(), "old");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
