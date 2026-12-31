// The issue tracker lives in kscript-libraries. The installed catalogue carries
// its files, so this only copies them and reports what they need to run.
use crate::json::json;
use crate::{Result, catalogue::Catalogue, diagnostic, starters};
use serde_json::Value;
use std::path::Path;

const PREFIX: &str = "_starter/issues/";

// Catalogue keys become paths. Accept only plain relative names.
fn plain(path: &str) -> bool {
    path.split('/').all(|part| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric())
            && !part.ends_with('.')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    })
}

pub(crate) fn create(root: &Path, dry: bool) -> Result<Value> {
    let invalid = || diagnostic("KS_CATALOG", "Invalid starter manifest");
    let libs = Catalogue::load()?;
    let mut files = Vec::new();
    for (key, text) in libs.under(PREFIX) {
        let name = &key[PREFIX.len()..];
        // The lock is written here, from the files as they are.
        if !plain(name) || name.to_ascii_lowercase().ends_with(".lock") {
            return Err(invalid());
        }
        let text = text.as_str().ok_or_else(invalid)?;
        files.push((name.to_owned(), text.into()));
    }
    if files.is_empty() {
        return Err(diagnostic(
            "KS_CATALOG",
            "This library catalogue has no issue tracker. Install a newer one",
        ));
    }
    files.extend(starters::around(&[
        ("check", "kscript check --locked"),
        ("test", "kscript test"),
    ]));
    let public = files.iter().any(|(name, _)| name.starts_with("public/"));
    let mut manifest: Value = serde_json::from_str(libs.file(&format!("{PREFIX}kscript.json"))?)
        .map_err(|_| invalid())?;
    let stored = starters::without_paths(&libs, &mut manifest);
    if stored {
        let text = serde_json::to_string_pretty(&manifest).map_err(|_| invalid())? + "\n";
        for (name, file) in &mut files {
            if name == "kscript.json" {
                *file = text.clone().into();
            }
        }
    }
    let packages = manifest["dependencies"].as_object().ok_or_else(invalid)?;
    for (name, dependency) in packages {
        if stored {
            break;
        }
        // A developer tool comes with the CLI, not as source.
        if dependency.get("path").is_none() && dependency["labels"].is_array() {
            continue;
        }
        let slug = name
            .strip_prefix("kscript/")
            .filter(|s| plain(s) && !s.contains('/'))
            .ok_or_else(invalid)?;
        let path = format!("kscript-{slug}");
        if dependency["path"] != path {
            return Err(invalid());
        }
        starters::library(&libs, slug, &path, &mut files)?;
    }
    files.extend(starters::assistant(&manifest));
    let delegated = |right: &str| {
        let given = packages.iter().filter(|(_, d)| d[right] == true);
        given.map(|(name, _)| name.clone()).collect::<Vec<_>>()
    };
    let mut grants = Vec::new();
    if !delegated("service").is_empty() {
        grants.push("--service");
    }
    if public {
        grants.push("--public");
    }
    let mut names: Vec<_> = files.iter().map(|(name, _)| name.clone()).collect();
    names.push("kscript.lock".into());
    names.sort();
    // Two names that some disks treat as one would replace each other.
    let mut folded: Vec<_> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    folded.sort();
    if folded.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid());
    }
    let mut result = if dry {
        // A real run also compiles the project. Nothing is compiled here.
        if root.symlink_metadata().is_ok() {
            return Err(starters::occupied());
        }
        json!({"directory":root,"entry":"main.kscript"})
    } else {
        starters::write_stored(root, files, "main.kscript")?
    };
    result["files"] = json!(names);
    result["grants"] = json!(grants);
    // What the manifest already allows, so that a reader can review it.
    result["delegated"] = json!({"listen": delegated("listen"), "service": delegated("service")});
    result["http"] = manifest["http"].clone();
    result["next"] = json!(["kscript check --locked", "kscript test"]);
    result["dryRun"] = json!(dry);
    Ok(result)
}
