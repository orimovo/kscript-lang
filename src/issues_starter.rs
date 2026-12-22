// The issue tracker lives in kscript-libraries. The installed catalogue carries
// its files, so this only copies them and reports what they need to run.
use crate::{Result, catalogue::Catalogue, diagnostic, starters};
use serde_json::{Value, json};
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
    let mut files = libs
        .under(PREFIX)
        .map(|(path, text)| {
            let name = &path[PREFIX.len()..];
            plain(name)
                .then(|| (name.to_owned(), text.into()))
                .ok_or_else(invalid)
        })
        .collect::<Result<Vec<_>>>()?;
    if files.is_empty() {
        return Err(diagnostic(
            "KS_CATALOG",
            "This library catalogue has no issue tracker. Install a newer one",
        ));
    }
    let public = files.iter().any(|(name, _)| name.starts_with("public/"));
    let manifest: Value = serde_json::from_str(libs.file(&format!("{PREFIX}kscript.json"))?)
        .map_err(|_| invalid())?;
    let packages = manifest["dependencies"].as_object().ok_or_else(invalid)?;
    for (name, dependency) in packages {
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
    let mut grants = Vec::new();
    if packages.values().any(|d| d["service"] == true) {
        grants.push("--service");
    }
    if public {
        grants.push("--public");
    }
    let mut names: Vec<_> = files.iter().map(|(name, _)| name.clone()).collect();
    names.push("kscript.lock".into());
    names.sort();
    let mut result = if dry {
        // The same refusal as a real run, before anything is written.
        if root.symlink_metadata().is_ok() {
            return Err(starters::occupied());
        }
        json!({"directory":root,"entry":"main.kscript"})
    } else {
        starters::write(root, files, "main.kscript")?
    };
    result["files"] = json!(names);
    result["grants"] = json!(grants);
    result["next"] = json!(["kscript check --locked", "kscript test"]);
    result["dryRun"] = json!(dry);
    Ok(result)
}
