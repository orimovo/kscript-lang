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

/// The line of `.gitattributes` that keeps Git for Windows from writing CRLF.
pub(crate) const LINE_ENDS: &str = "* text=auto eol=lf";

/// What every new project has beside its code: the values of one machine stay
/// out of the repository, Git keeps the line ends, an editor is told its
/// extension, and `make` knows the commands.
pub(crate) fn around(targets: &[(&str, &str)]) -> [(String, Cow<'static, str>); 4] {
    let names: Vec<_> = targets.iter().map(|(name, _)| *name).collect();
    let mut make = format!(
        "# The commands of this project. `make` alone runs the first one.\n.PHONY: {}\n",
        names.join(" ")
    );
    for (name, command) in targets {
        // To `make` a single dollar sign is one of its own names.
        let command = command.replace('$', "$$");
        make.push_str(&format!("\n{name}:\n\t{command}\n"));
    }
    [
        template!(".gitignore", "gitignore"),
        template!(".gitattributes", "gitattributes"),
        template!(".vscode/extensions.json", "extensions.json"),
        ("Makefile".into(), make.into()),
    ]
}

/// `.` and `..` have no name of their own, so the project takes that of the folder.
pub(crate) fn located(root: &Path) -> Cow<'_, Path> {
    match root.file_name() {
        Some(_) => root.into(),
        None => root.canonicalize().map_or(root.into(), Cow::Owned),
    }
}

pub(crate) fn create(kind: &str, root: &Path, dry: bool) -> Result<Value> {
    let root = &*located(root);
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
    let mut manifest: Value =
        serde_json::from_str(include_str!("../examples/starter/kscript.json")).unwrap();
    let entry = "main.kscript";
    let tested: &[_] = match kind {
        "app" => &[("check", "kscript check"), ("test", "kscript test")],
        _ => &[("check", "kscript check")],
    };
    let mut files = Files::from(around(
        &[tested, &[("start", text!("kscript main.kscript"))]].concat(),
    ));
    let catalogue;
    match kind {
        "app" => files.extend([
            template!("main.kscript", "app/main.kscript"),
            template!("models/user.kscript", "app/user.kscript"),
            template!("user.test.kscript", "app/checks.test.kscript"),
            template!("README.md", "app/README.md"),
        ]),
        "desktop" => {
            catalogue = Catalogue::load()?;
            let index = catalogue.file("kscript-desktop/src/index.kscript");
            if !index.is_ok_and(|source| source.contains("\nexport fn menu(")) {
                return Err(crate::diagnostic(
                    "KS_CATALOG",
                    "The installed libraries have no windows yet. Run kscript update",
                ));
            }
            // A new project takes it from the store, where this computer's
            // lists name the version.
            let pin = catalogue
                .file("kscript-desktop/kscript.json")
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .and_then(|info| stored("kscript/desktop", info["version"].as_str()?));
            manifest["dependencies"]["kscript/desktop"] = match pin {
                Some(pin) => json!({ "pin": pin }),
                None => {
                    library(
                        &catalogue,
                        "desktop",
                        "libraries/kscript-desktop",
                        &mut files,
                    )?;
                    json!({"path":"libraries/kscript-desktop"})
                }
            };
            let (name, id) = named(root);
            manifest["app"] =
                json!({"name":name,"version":"1.0.0","id":format!("app.kscript.{id}")});
            for (file, text) in [
                (
                    "main.kscript",
                    include_str!("starters/desktop/main.kscript"),
                ),
                ("README.md", include_str!("starters/desktop/README.md")),
            ] {
                files.push((file.into(), text.replace("{{Name}}", &name).into()));
            }
        }
        _ => return Err(crate::usage()),
    }
    manifest["main"] = json!(entry);
    files.extend(assistant(&manifest));
    let manifest = serde_json::to_string_pretty(&manifest).unwrap() + "\n";
    files.push(("kscript.json".into(), manifest.into()));
    write_stored(root, files, entry)
}

/// What the app is called, and the last part of its id: from its folder.
fn named(root: &Path) -> (String, String) {
    let folder = root.file_name().and_then(|name| name.to_str());
    let words: Vec<_> = folder
        .unwrap_or("")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut name = words.join(" ");
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || name.len() > 40 {
        return ("Counter".into(), "counter".into());
    }
    let id = words.join("-").to_ascii_lowercase();
    name[..1].make_ascii_uppercase();
    (name, id)
}

/// Writes each `kscript/` line of `manifest` that names a folder as a line
/// without a path, as `make app --api` does: all of them or none, so that the
/// project has one form. None where this computer's lists do not name a
/// version, such as in a build without the publisher's key, and then the caller
/// copies the folders. True when the lines are written.
pub(crate) fn without_paths(catalogue: &Catalogue, manifest: &mut Value) -> bool {
    let Some(lines) = manifest["dependencies"].as_object() else {
        return false;
    };
    let pin = |name: &str| -> Option<Value> {
        let slug = name.strip_prefix("kscript/")?;
        let info = catalogue
            .file(&format!("kscript-{slug}/kscript.json"))
            .ok()?;
        let info: Value = serde_json::from_str(info).ok()?;
        stored(name, info["version"].as_str()?)
    };
    let mut pinned = Vec::new();
    for (name, line) in lines {
        if line.get("path").is_none() {
            continue;
        }
        let Some(pin) = pin(name) else {
            return false;
        };
        pinned.push((name.clone(), pin));
    }
    for (name, pin) in &pinned {
        if let Some(line) = manifest["dependencies"][name].as_object_mut() {
            line.remove("path");
            line.insert("pin".into(), pin.clone());
        }
    }
    !pinned.is_empty()
}

/// The pin of a version that this computer's lists name.
fn stored(id: &str, version: &str) -> Option<Value> {
    #[cfg(all(feature = "host", feature = "ide"))]
    return modules::commands::stored_pin(id, version);
    #[cfg(not(all(feature = "host", feature = "ide")))]
    {
        let _ = (id, version);
        None
    }
}

/// `write`, for a starter whose lines may be without a path: what is missing
/// from the store is then fetched by `kscript update`.
pub(crate) fn write_stored(root: &Path, files: Files<'_>, entry: &str) -> Result<Value> {
    write(root, files, entry).map_err(|mut e| {
        // Nothing was made, so no line is there that `lib get` could fetch.
        if e["code"] == "KS_LIBRARY_MISSING" {
            e["help"] = json!(
                "Nothing was made. Run kscript update, which puts the libraries of the newest release in the store, then run this again."
            );
        }
        e
    })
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
    let mut error = crate::diagnostic("KS_CREATE", text!("Use a fresh application directory."));
    error["help"] = json!(
        "A folder that is there may hold .git and nothing else. Choose another name, or move its files away."
    );
    error
}

/// What a new repository or a folder that was only looked at holds.
const UNTOUCHED: [&str; 2] = [".git", ".DS_Store"];

/// Whether a project can go here: nothing is there, or a folder without work in it.
pub(crate) fn free(root: &Path) -> bool {
    match root.symlink_metadata() {
        Ok(_) => {
            modules::regular(root).is_ok_and(|meta| meta.is_dir())
                && fs::read_dir(root).is_ok_and(|mut files| {
                    files.all(|file| {
                        file.is_ok_and(|file| {
                            UNTOUCHED.iter().any(|name| file.file_name() == *name)
                        })
                    })
                })
        }
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

pub(crate) fn write(root: &Path, files: Files<'_>, entry: &str) -> Result<Value> {
    place(root, files, |dir| {
        let graph = modules::load(&dir.join(entry), false)?;
        compiler::compile(&graph)?;
        modules::lock_program(&graph).map(|_| ())
    })?;
    Ok(json!({"directory":root,"entry":entry}))
}

/// How a project is called until it is whole, and the file that its command
/// holds meanwhile.
const PART: &str = ".kscript-new-";
const HELD: &str = ".held";

/// Writes a whole project, or nothing. `then` sees it before anybody else and
/// can still refuse it. A new folder gets its name when it is whole, so a
/// command that is killed leaves no half project under that name.
pub(crate) fn place(
    root: &Path,
    files: Files<'_>,
    then: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let fail = |_| occupied();
    if !free(root) {
        return Err(occupied());
    }
    if root.symlink_metadata().is_ok() {
        return fill(root, files, then);
    }
    let parent = root.parent().ok_or_else(crate::usage)?;
    sweep(parent);
    let part = parent.join(format!("{PART}{}", std::process::id()));
    fs::create_dir(&part).map_err(fail)?;
    let result = (|| {
        // Held before it has the name that another command looks for. Without
        // locks on this file system, no later command removes the folder.
        let early = part.join(PART);
        let held = fs::File::create_new(&early).map_err(fail)?;
        let _ = held.try_lock();
        fs::rename(early, part.join(HELD)).map_err(fail)?;
        fill(&part, files, then)?;
        // Windows moves no folder with an open file.
        #[cfg(windows)]
        drop(held);
        fs::remove_file(part.join(HELD)).map_err(fail)?;
        // Moves over nothing, or over an empty folder that came meanwhile.
        fs::rename(&part, root).map_err(fail)
    })();
    if result.is_err() {
        let _ = fs::remove_file(part.join(HELD));
        // `fill` took its own files back. Only what `then` made is left.
        let _ = fs::remove_dir_all(&part);
    }
    result
}

/// Removes the parts of commands of this user that were killed.
fn sweep(parent: &Path) {
    let parent = match parent.as_os_str().is_empty() {
        true => Path::new("."),
        false => parent,
    };
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let path = entry.path();
        let held = path.join(HELD);
        let plain = entry.file_name().to_string_lossy().starts_with(PART)
            && modules::regular(&path).is_ok_and(|meta| meta.is_dir())
            && modules::regular(&held).is_ok_and(|meta| meta.is_file());
        // Whoever still runs holds its file.
        if plain && fs::File::open(&held).is_ok_and(|file| file.try_lock().is_ok()) {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// Puts the files into an empty folder, or takes them back.
fn fill(root: &Path, files: Files<'_>, then: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let fail = |_| occupied();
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
        then(root)
    })();
    if result.is_err() {
        // Never remove unknown entries or a directory that was there.
        for path in created {
            let _ = fs::remove_file(path);
        }
        for dir in dirs.into_iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
    result
}
