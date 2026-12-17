// Developer CLI project discovery. Help, updates, explicit scripts and package
// commands never cause a scan. Do not search for loose scripts above the cwd.
use crate::{Result, modules};
use serde_json::Value;
use std::{env, io::ErrorKind, path::Path};

fn missing() -> Value {
    crate::diagnostic(
        "KS_ENTRY",
        "No application entry found. Set app.main in kscript.json or provide a .kscript file.",
    )
}

pub(crate) use modules::directory;

pub(crate) fn resolve(dir: &Path, parents: bool) -> Result<Option<String>> {
    directory(dir)?;
    let here = dir.canonicalize().map_err(|_| missing())?;
    let mut root = here.as_path();
    let mut configured = None;
    for ancestor in here.ancestors() {
        if modules::has_manifest(ancestor)? {
            configured = modules::app_main(ancestor)?;
            root = ancestor;
            break;
        }
        if !parents {
            break;
        }
    }
    let file = |path: &Path| {
        if !modules::regular(path)?.is_file() {
            return Err(missing());
        }
        path.to_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(missing)
    };
    if let Some(path) = configured {
        return file(&path).map_err(|_| missing());
    }
    // F17: an `app.kscript` bootstrap comes first.
    for name in [
        "app.kscript",
        "main.kscript",
        "index.kscript",
        "web.kscript",
    ] {
        let path = root.join(name);
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            _ => return file(&path),
        }
    }
    Ok(None)
}

pub(crate) fn expand(args: &mut Vec<String>) -> Result<()> {
    if args.is_empty() {
        if let Some(file) = resolve(&env::current_dir().map_err(|_| missing())?, true)? {
            args.push(file);
        }
    } else if matches!(
        args[0].as_str(),
        "run" | "serve" | "check" | "lock" | "build"
    ) {
        match args.get(1).map(String::as_str) {
            Some("--help" | "-h") => {}
            Some(name) if !name.starts_with('-') => {
                if !name.ends_with(".kscript") && Path::new(name).is_dir() {
                    args[1] = resolve(Path::new(name), false)?.ok_or_else(missing)?;
                }
            }
            _ => {
                let file = resolve(Path::new("."), true)?.ok_or_else(missing)?;
                args.insert(1, file);
            }
        }
    }
    Ok(())
}
