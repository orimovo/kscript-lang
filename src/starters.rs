//! Developer starters use the installed catalogue only. Never search the
//! destination for templates, run hooks or invoke a shell during creation.
use crate::json::json;
use crate::{Result, catalogue::Catalogue, compiler, modules};
use serde_json::Value;
use std::{borrow::Cow, fs, io::Write, path::Path};

pub(crate) type Files<'a> = Vec<(String, Cow<'a, str>)>;

macro_rules! template {
    ($name:literal, $file:literal) => {
        (
            $name.into(),
            Cow::Borrowed(include_str!(concat!("starters/", $file))),
        )
    };
}

/// The values of one machine stay out of the repository.
pub(crate) fn ignored() -> (String, Cow<'static, str>) {
    template!(".gitignore", "gitignore")
}

pub(crate) fn create(kind: &str, root: &Path, dry: bool) -> Result<Value> {
    if root.as_os_str().is_empty() || root.as_os_str().as_encoded_bytes().starts_with(b"-") {
        return Err(crate::usage());
    }
    crate::entry::directory(root.parent().ok_or_else(crate::usage)?)?;
    if kind == "issues" {
        return crate::issues_starter::create(root, dry);
    }
    if dry {
        return Err(crate::usage());
    }
    if kind == "web" {
        return crate::web_starter::create(root);
    }
    if kind != "app" {
        return Err(crate::usage());
    }
    let mut manifest: Value =
        serde_json::from_str(include_str!("../examples/starter/kscript.json")).unwrap();
    let entry = "main.kscript";
    let mut files = Files::from([
        ignored(),
        template!("main.kscript", "app/main.kscript"),
        template!("models/user.kscript", "app/user.kscript"),
        template!("user.test.kscript", "app/checks.test.kscript"),
        template!("README.md", "app/README.md"),
    ]);
    manifest["main"] = json!(entry);
    files.extend(assistant(&manifest));
    let manifest = serde_json::to_string_pretty(&manifest).unwrap() + "\n";
    files.push(("kscript.json".into(), manifest.into()));
    write(root, files, entry)
}

// Package names and destinations are fixed by the starter. Only the
// resolver's validated src/*.kscript contract names may come from data.
pub(crate) fn library<'a>(
    catalogue: &'a Catalogue,
    name: &str,
    destination: &str,
    files: &mut Files<'a>,
) -> Result<()> {
    let invalid = || crate::diagnostic("KS_CATALOG", "Invalid starter manifest");
    let package = format!("kscript-{name}");
    let raw = catalogue.file(&format!("{package}/kscript.json"))?;
    let manifest: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    if manifest["name"] != format!("kscript/{name}")
        || manifest["kind"] != "library"
        || manifest["exports"]["."] != "src/index.kscript"
    {
        return Err(invalid());
    }
    files.push((format!("{destination}/kscript.json"), raw.into()));
    for part in std::iter::once("src/index.kscript").chain(modules::part_names(&manifest)?) {
        let text = catalogue.file(&format!("{package}/{part}"))?;
        files.push((format!("{destination}/{part}"), text.into()));
    }
    Ok(())
}

/// `.mcp.json` and its line in `AGENTS.md`, when the project selects kscript/mcp.
pub(crate) fn assistant<'a>(manifest: &Value) -> Files<'a> {
    let files = crate::agents::starter(manifest).into_iter();
    files.map(|(name, text)| (name, text.into())).collect()
}

pub(crate) fn occupied() -> Value {
    crate::diagnostic("KS_CREATE", "Use a fresh application directory.")
}

/// Whether a project can go here: nothing is there, or an empty folder.
pub(crate) fn free(root: &Path) -> bool {
    match root.symlink_metadata() {
        Ok(_) => {
            modules::regular(root).is_ok_and(|meta| meta.is_dir())
                && fs::read_dir(root).is_ok_and(|mut files| files.next().is_none())
        }
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

pub(crate) fn write(root: &Path, files: Files<'_>, entry: &str) -> Result<Value> {
    place(root, files, || {
        let graph = modules::load(&root.join(entry), false)?;
        compiler::compile(&graph)?;
        if entry == "web.kscript" {
            // Its lock comes with it.
            modules::lock_auto(&graph, true)
        } else {
            modules::lock_program(&graph)
        }
        .map(|_| ())
    })?;
    Ok(json!({"directory":root,"entry":entry}))
}

/// Writes a whole project, or nothing. `then` can still refuse it.
pub(crate) fn place(
    root: &Path,
    files: Files<'_>,
    then: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let fail = |_| occupied();
    if !free(root) {
        return Err(occupied());
    }
    let new = root.symlink_metadata().is_err();
    if new {
        fs::create_dir(root).map_err(fail)?;
    }
    let mut created = Vec::new();
    let mut dirs = Vec::new();
    let result = (|| {
        for (name, data) in files {
            let path = root.join(&name);
            let mut dir = root.to_path_buf();
            for part in Path::new(&name).parent().unwrap() {
                dir.push(part);
                match fs::create_dir(&dir) {
                    Ok(()) => dirs.push(dir.clone()),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::AlreadyExists
                            && modules::regular(&dir)?.is_dir() => {}
                    Err(e) => return Err(fail(e)),
                }
            }
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            if name == ".env" {
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            }
            let mut file = options.open(&path).map_err(fail)?;
            created.push(path);
            file.write_all(data.as_bytes()).map_err(fail)?;
        }
        then()
    })();
    if result.is_err() {
        // Never remove unknown entries or a directory that was there.
        for path in created {
            let _ = fs::remove_file(path);
        }
        for dir in dirs.into_iter().rev() {
            let _ = fs::remove_dir(dir);
        }
        if new {
            let _ = fs::remove_dir(root);
        }
    }
    result
}
