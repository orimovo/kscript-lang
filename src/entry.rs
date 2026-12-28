// Developer CLI project discovery. Help, updates, explicit scripts and package
// commands never cause a scan. Do not search for loose scripts above the cwd.
use crate::{Result, modules};
use serde_json::Value;
use std::{env, io::ErrorKind, path::Path};

fn missing() -> Value {
    crate::diagnostic(
        "KS_ENTRY",
        "No application entry found. Set main in kscript.json or provide a .kscript file.",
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
    // `main.kscript` is the entry. The names that C# projects also use are
    // never picked up silently, so the rename is the user's decision.
    let path = root.join("main.kscript");
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return file(&path),
    }
    for name in ["app.kscript", "index.kscript", "web.kscript"] {
        if root.join(name).symlink_metadata().is_ok() {
            return Err(crate::diagnostic(
                "KS_ENTRY",
                "Rename app.kscript, index.kscript or web.kscript to main.kscript, or set main in kscript.json.",
            ));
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
        "run" | "serve" | "check" | "lock" | "build" | "env" | "routes"
    ) {
        match args.get(1).map(String::as_str) {
            Some("--help" | "-h") => {}
            // The tests of the project, which need no main program.
            Some("--tests") if args[0] == "lock" => {}
            // The worker of the project. `./worker` is a folder of that name.
            Some("worker") if args[0] == "build" && cfg!(feature = "ide") => {}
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
