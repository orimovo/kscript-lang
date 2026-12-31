//! Explicitly install tools. No project lookup can supply an executable.
//! Command arguments cross the embedded VM boundary as data.
use super::*;
use crate::{embedded::Handler, stdio, version::Version};
use std::{env, io::Write};

#[path = "project_command.rs"]
mod project;
pub(crate) use project::dispatch;
#[cfg(feature = "host")]
pub(crate) use project::launch;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use project::launch_config;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use project::launch_setups;
#[cfg(feature = "host")]
pub(crate) use project::{program, programs};
#[cfg(feature = "host")]
#[path = "lifecycle.rs"]
mod lifecycle;
#[cfg(feature = "host")]
pub(crate) use lifecycle::Lifecycle;
#[cfg(feature = "host")]
use lifecycle::service_files;

#[path = "tool_commands.rs"]
mod tools_registry;
use tools_registry::CHROME;
pub(crate) use tools_registry::{available, discovery, registrations};

#[path = "editors.rs"]
mod editors;

#[path = "bundle.rs"]
mod bundle;
#[path = "menu.rs"]
mod listing;
pub(crate) use listing::menu;
#[path = "lib_change.rs"]
mod change;
#[path = "lib_global.rs"]
mod global;
#[path = "install.rs"]
mod install;
#[cfg(feature = "host")]
#[path = "lib_newest.rs"]
mod newest_libraries;
/// The pin of a line without `path` for a library of a new project, or none
/// where this computer's lists name no versions.
#[cfg(feature = "host")]
pub(crate) fn stored_pin(id: &str, version: &str) -> Option<Value> {
    newest_libraries::of(id, version).map(|offer| offer.pin())
}

#[path = "lib_update.rs"]
mod update;
#[cfg(feature = "host")]
#[path = "lib_vendor.rs"]
mod vendor;
#[cfg(feature = "host")]
pub(crate) use vendor::{undo, vendor};

#[cfg(test)]
pub(crate) use change::STOP;

/// Whether a copy in the project holds exactly what its line pins.
pub(super) fn as_pinned(place: &Path, pin: &Value) -> bool {
    change::exact(place, pin)
}
pub(crate) use global::update_global;
pub(crate) use install::{remove, why};
#[cfg(test)]
pub(crate) use install::{remove_in, why_in};
pub(crate) use update::update;
#[cfg(test)]
pub(crate) use update::update_in;

/// `lib add` of a `kscript/` library in the project at `root`.
#[cfg(test)]
pub(crate) fn add_in(root: &Path, id: &str) -> Result<Value> {
    let catalogue = Catalogue::load()?;
    let release = install::Release::read(&catalogue, id)?;
    install::install(root, release, Some(&catalogue), &[])
}

#[cfg(feature = "host")]
#[path = "auth_starter.rs"]
pub(crate) mod auth;

const IDE: &str = "kscript/ide";
use crate::catalogue::Catalogue;

pub(crate) fn candidate(name: &str) -> bool {
    valid(name) || (name.len() <= 256 && identity(name))
}

pub(crate) fn valid(command: &str) -> bool {
    !matches!(command, "new" | "fmt")
        && command.len() <= 64
        && identifier_part(command)
        && !crate::COMMANDS.contains(&command)
}

fn permitted(version: &str, selector: &str) -> Result<bool> {
    let bad = || error("KS_SEMVER_RANGE", "Invalid package version or selector");
    let v = Version::parse(version).map_err(|_| bad())?;
    match selector {
        "latest" | "stable" => Ok(v.pre.is_empty()),
        "preview" => Ok(!v.pre.is_empty()),
        "alpha" | "beta" | "rc" => Ok(v.pre.split('.').next() == Some(selector)),
        _ => {
            if let Ok(exact) = Version::parse(selector) {
                return Ok(v.text == exact.text);
            }
            v.satisfies_package(selector).map_err(|_| bad())
        }
    }
}

fn dir(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    match fs::create_dir(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists && regular(&path)?.is_dir() => {}
        _ => return Err(denied()),
    }
    Ok(path)
}

fn tools() -> Result<PathBuf> {
    let root = crate::global_root()?;
    if !root.try_exists().map_err(|_| denied())? {
        fs::create_dir_all(&root).map_err(|_| denied())?;
    }
    if !regular(&root)?.is_dir() {
        return Err(denied());
    }
    dir(&root, "tools")
}

fn store(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = fs::File::create_new(path).map_err(|_| denied())?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|_| error("KS_WRITE", "Cannot save package"))
}

/// Declares a tool that ships with the compiler. The user may keep custom
/// labels on an existing declaration.
fn tool(root: &Path, name: &str, version: &str) -> Result<()> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(false)?.into_iter().collect();
    match app.dependencies.get(name) {
        Some(dep) if dep.path.is_some() => Err(install::conflict(name, install::CHANGED)),
        Some(_) => lib_get(root, &omit).map(|_| ()),
        None => {
            let labels: &[&str] = if name == FMT {
                &FMT_LABELS
            } else {
                &DEV_LABELS
            };
            let mut data = install::manifest(root, &app)?;
            data["dependencies"][name] = json!({"version": version, "labels": labels});
            install::publish(root, &data, &omit)
        }
    }
}

/// Finishes or takes back a change of the packages that was cut short.
pub(crate) fn recover() -> Result<()> {
    change::Change::recover(Path::new("."))
}

/// The version of a tool that comes with the compiler.
fn tool_release(libraries: &Catalogue, name: &str) -> Result<String> {
    if name != LSP {
        return Ok(TOOL_VERSION.to_owned());
    }
    let (raw, _) = libraries.package(name)?;
    let manifest: Value = serde_json::from_str(raw).map_err(|_| manifest_error())?;
    let none = || {
        error(
            "KS_PACKAGE_VERSION",
            "No matching version in this KScript release",
        )
    };
    let version = manifest["version"].as_str().unwrap_or_default();
    let known = LSP_VERSIONS.contains(&version);
    known.then(|| version.to_owned()).ok_or_else(none)
}

/// Whether the release has the version that was asked for. Without a selector
/// it is the stable one, or the only one there is.
fn select(name: &str, version: &str, selector: Option<&str>) -> Result<()> {
    let Some(selector) = selector else {
        return Ok(());
    };
    if permitted(version, selector)? {
        return Ok(());
    }
    let mut e = error(
        "KS_PACKAGE_VERSION",
        "No matching version in this KScript release",
    );
    e["package"] = json!(name);
    e["available"] = json!(version);
    let parsed = Version::parse(version).ok();
    let label = parsed.as_ref().and_then(|v| v.pre.split('.').next());
    let how = match label.filter(|label| matches!(*label, "alpha" | "beta" | "rc")) {
        Some(label) => format!("kscript lib add {name}@{label}"),
        None => format!("kscript lib add {name}"),
    };
    e["help"] = json!(format!("This release has {version}. To add it: {how}"));
    Err(e)
}

#[cfg(feature = "ide")]
#[path = "git.rs"]
mod git;
#[cfg(feature = "ide")]
#[path = "published.rs"]
mod published;

/// `lib repo add`, `list` and `remove`.
#[cfg(feature = "ide")]
pub(crate) fn repo(words: &[String]) -> Result<Value> {
    let global = words.iter().any(|word| word == "--global");
    let words: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|word| *word != "--global")
        .collect();
    match words.as_slice() {
        [action] => published::repo(action, None, global),
        [action, url] => published::repo(action, Some(url), global),
        _ => Err(crate::usage()),
    }
}

pub(crate) fn add(spec: &str, global: bool, allow: &[String]) -> Result<Value> {
    let (name, selector) = match spec.rsplit_once('@') {
        Some((name, selector)) => (name, Some(selector)),
        None => (spec, None),
    };
    let unavailable = || {
        let mut e = error(
            "KS_PACKAGE_VERSION",
            "No such library in this KScript release",
        );
        e["package"] = json!(name);
        e
    };
    let unasked = || error("KS_USAGE", "--allow is for libraries of a project");
    // An address, or a name that is neither of the release nor a folder.
    #[cfg(feature = "ide")]
    if !matches!(name, MCP | FMT)
        && !Path::new(spec).is_absolute()
        && !spec.starts_with('.')
        && let Some(wanted) = published::spec(spec)
    {
        if global || !allow.is_empty() {
            let message = "A package from git goes into one project and gets no right by itself";
            return Err(error("KS_USAGE", message));
        }
        return published::add(Path::new("."), wanted);
    }
    if matches!(name, MCP | FMT | LSP | "kscript/debug") {
        if !allow.is_empty() {
            return Err(unasked());
        }
        let version = match name {
            LSP => tool_release(&Catalogue::load()?, name)?,
            _ => TOOL_VERSION.to_owned(),
        };
        select(name, &version, selector)?;
        let root = if global {
            let root = crate::global_root()?;
            fs::create_dir_all(&root).map_err(|_| denied())?;
            root
        } else {
            PathBuf::from(".")
        };
        tool(&root, name, &version)?;
        return Ok(json!({"package":name, "version":version}));
    }
    let libraries;
    let release = if name.starts_with("kscript/") {
        let catalogue = Catalogue::load()?;
        let release = install::Release::read(&catalogue, name).map_err(|_| unavailable())?;
        libraries = Some(catalogue);
        release
    } else if spec.starts_with("./") || Path::new(spec).is_absolute() {
        let path = Path::new(spec);
        if !regular(path)?.is_dir() {
            return Err(denied());
        }
        let manifest = read(&path.join(MANIFEST), &mut 65536)?;
        let info: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
        let id = info["name"].as_str().ok_or_else(manifest_error)?.to_owned();
        if id.starts_with("kscript/") {
            return Err(denied());
        }
        let pkg = Package::load(path.to_owned(), Some(&id), PathBuf::new())?;
        if !pkg.dependencies.is_empty() {
            return Err(manifest_error());
        }
        libraries = None;
        install::Release {
            source: read(&pkg.entry, &mut (256 * 1024))?,
            id,
            info,
            manifest,
            parts: vec![],
        }
    } else {
        return Err(unavailable());
    };
    let local = libraries.is_none();
    let data = release.info.clone();
    let id = data["name"].as_str().ok_or_else(manifest_error)?;
    let ver = data["version"].as_str().ok_or_else(manifest_error)?;
    if !local {
        select(id, ver, selector)?;
    }
    // Report an unmet compiler range before writing a manifest or lock.
    release.compiler()?;
    if bundle::is(&data) {
        // Before anything is written.
        crate::modules::bundle_list(data.as_object().ok_or_else(manifest_error)?)?;
        if !allow.is_empty() {
            let message = "A bundle gives no rights: add the package that needs one by name";
            return Err(error("KS_USAGE", message));
        }
        let members = bundle::members(&data);
        let root = if global {
            let root = crate::global_root()?;
            fs::create_dir_all(&root).map_err(|_| denied())?;
            root
        } else {
            PathBuf::from(".")
        };
        match local {
            true => install::own(&root, spec, &release)?,
            false => install::install(&root, release, libraries.as_ref(), &[])?,
        };
        let done = bundle::gather(&members, global, false)?;
        let mut reply = json!({
            "package": id, "version": ver, "bundle": true, "members": done.added,
            "skipped": done.skipped, "needs": done.needs
        });
        if !done.commands.is_empty() {
            reply["commands"] = json!(done.commands);
        }
        return Ok(reply);
    }
    let mut installed = json!({"package":id,"version":ver,"sourceSha256":package_digest(&release.source,&release.parts),"manifestSha256":digest(&release.manifest)});
    if let Some(entries) = data["commands"].as_object()
        && entries.values().any(Value::is_object)
    {
        if global
            || data["exports"]["."] != "src/index.kscript"
            || entries
                .iter()
                .any(|(key, spec)| key == "ide" || !valid(key) || !spec.is_object())
        {
            return Err(manifest_error());
        }
        installed["commands"] = json!(entries.keys().collect::<Vec<_>>());
        // The install gives a longer list when other packages come along.
        merge(
            &mut installed,
            install::install(Path::new("."), release, libraries.as_ref(), allow)?,
        );
    } else if local && !global && data.get("commands").is_none() {
        if !allow.is_empty() {
            return Err(unasked());
        }
        merge(
            &mut installed,
            install::own(Path::new("."), spec, &release)?,
        );
    } else if id == CHROME || local || data["commands"].is_object() {
        if !allow.is_empty() {
            return Err(unasked());
        }
        let (command, export) = if id == CHROME {
            // The package declares no command: this one is part of the CLI.
            ("chrome", "extension")
        } else {
            let entries = data["commands"]
                .as_object()
                .filter(|c| c.len() == 1)
                .ok_or_else(manifest_error)?;
            let (command, export) = entries.iter().next().unwrap();
            let export = export.as_str().ok_or_else(manifest_error)?;
            if (!valid(command) && command != "fmt") || (command == "ide" && id != IDE) {
                return Err(manifest_error());
            }
            Handler::compile(&release.source, export).map_err(|code| crate::failure(&code))?;
            (command.as_str(), export)
        };
        installed["command"] = json!(command);
        installed["export"] = json!(export);
        let mut snapshot = installed.clone();
        snapshot["source"] = json!(release.source);
        tools_registry::save(snapshot, global || matches!(id, IDE | CHROME))?;
    } else if global {
        return Err(crate::usage());
    } else {
        merge(
            &mut installed,
            install::install(Path::new("."), release, libraries.as_ref(), allow)?,
        );
    }
    // Nobody asked for one, so it is said.
    if !local && selector.is_none() && Version::parse(ver).is_ok_and(|v| !v.pre.is_empty()) {
        installed["prerelease"] = json!(true);
    }
    Ok(installed)
}

fn merge(into: &mut Value, more: Value) {
    if let (Some(into), Value::Object(more)) = (into.as_object_mut(), more) {
        into.extend(more);
    }
}

pub(crate) fn ensure_formatter() -> Result<()> {
    let items = available(Some("fmt"))?;
    if items.len() > 1 {
        return Err(tools_registry::conflict(&items));
    }
    Ok(())
}

/// Whether an editor that takes the extension is on this computer. No editor
/// is started to find out.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn editor_present() -> bool {
    !editors::found().is_empty()
}

pub(crate) fn invoke(command: &str, args: &[String]) -> Result<Value> {
    let mut matches = available(Some(command))?;
    if matches.len() > 1 {
        return Err(tools_registry::conflict(&matches));
    }
    let stored = matches.pop().ok_or_else(|| match command {
        "ide" | IDE => error("KS_IDE_DEPENDENCY", "Run kscript lib add kscript/ide first"),
        "chrome" | CHROME => error(
            "KS_CHROME_DEPENDENCY",
            "Run kscript lib add kscript/chrome first",
        ),
        _ => crate::usage(),
    })?;
    let command = stored["command"].as_str().ok_or_else(manifest_error)?;
    let id = stored["package"].as_str().ok_or_else(manifest_error)?;
    if id != IDE {
        check_tool(
            &crate::tool_root()?,
            id,
            if id == CHROME {
                "KS_CHROME_OMITTED"
            } else {
                "KS_COMMAND_OMITTED"
            },
        )?;
    }
    if id == CHROME {
        if command != "chrome" || args != ["extension"] {
            return Err(crate::usage());
        }
        return crate::chrome::install(&stored);
    }
    let source = stored["source"].as_str().ok_or_else(manifest_error)?;
    let export = stored["export"].as_str().ok_or_else(manifest_error)?;

    if command == "ide" {
        check_tool(&crate::tool_root()?, IDE, "KS_IDE_OMITTED")?;
        let libraries = Catalogue::load()?;
        let (ide_manifest, ide_source) = libraries.package(IDE)?;
        if stored["package"] != IDE
            || source != ide_source
            || stored["manifestSha256"] != digest(ide_manifest)
            || export != "command"
        {
            return Err(error(
                "KS_LOCK_DRIFT",
                "Refresh the IDE library with kscript lib add kscript/ide",
            ));
        }
    }
    // Only install is the library's: the rest looks at the editors.
    let mut editor = None;
    let mut vsix = None;
    let mut args = args;
    let install = ["install".to_owned()];
    if command == "ide" {
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["list"] => return Ok(editors::list()),
            ["uninstall"] => return editors::uninstall(None),
            ["uninstall", "--editor", name] => return editors::uninstall(Some(name)),
            ["config", name] => {
                let (file, content) = editors::config(name).ok_or_else(usage)?;
                return Ok(json!({"editor":name,"file":file,"content":content}));
            }
            ["install", options @ ..] => {
                for option in options.chunks(2) {
                    match option {
                        ["--editor", name] if editor.is_none() => editor = Some((*name).to_owned()),
                        ["--vsix", file] if vsix.is_none() => vsix = Some(PathBuf::from(file)),
                        _ => return Err(usage()),
                    }
                }
                args = &install;
            }
            _ => return Err(usage()),
        }
    }
    let payload = stdio::from_json(json!(args)).map_err(|code| crate::failure(&code))?;
    let result = Handler::compile(source, export)
        .and_then(|h| h.call(vec![payload]))
        .and_then(|v| stdio::to_json(&v))
        .map_err(|code| crate::failure(&code))?;
    if command == "ide" {
        if result != json!({"action":"installEditor","editor":"vscode"}) {
            return Err(usage());
        }
        return install_editor(&tools()?, editor.as_deref(), vsix.as_deref());
    }
    Ok(result)
}

fn usage() -> Value {
    error(
        "KS_IDE_USAGE",
        "Use kscript ide install [--editor NAME] [--vsix FILE], list, uninstall [--editor NAME] or config nvim|helix|sublime|emacs",
    )
}

/// The catalogue's checked extension, or the file the person names. A named
/// file is not checked: it is theirs to vouch for.
fn install_editor(dir: &Path, editor: Option<&str>, vsix: Option<&Path>) -> Result<Value> {
    // The editor starts in another folder, so the name is resolved first.
    let named = match vsix {
        Some(file) => Some(
            file.canonicalize()
                .ok()
                .filter(|file| file.is_file() && file.extension().is_some_and(|e| e == "vsix"))
                .ok_or_else(usage)?,
        ),
        None => None,
    };
    let (name, mut cmd) = editors::chosen(editor)?;
    let copy = dir.join(format!("kscript-ide-{}.vsix", std::process::id()));
    let path = match &named {
        Some(file) => file,
        None => {
            store(&copy, &Catalogue::load()?.editor()?)?;
            &copy
        }
    };
    let result = cmd
        .current_dir(dir)
        .arg("--install-extension")
        .arg(path)
        .arg("--force")
        .stdout(std::process::Stdio::null())
        .output();
    if named.is_none() {
        let _ = fs::remove_file(&copy);
    }
    if let Ok(output) = &result {
        // Only hide the known VS Code Node launcher deprecation on success.
        // Keep unexpected warnings and full diagnostics on failure.
        let mut trace = false;
        for line in String::from_utf8_lossy(&output.stderr).lines() {
            if output.status.success() {
                if line.starts_with("(node:") && line.contains("[DEP0169] DeprecationWarning:") {
                    trace = true;
                    continue;
                }
                if trace && line.starts_with("(Use ") && line.contains("--trace-deprecation") {
                    trace = false;
                    continue;
                }
            }
            trace = false;
            eprintln!("{line}");
        }
    }
    if !result.is_ok_and(|s| s.status.success()) {
        return Err(error(
            "KS_EDITOR_INSTALL",
            "The editor did not install the KScript extension",
        ));
    }
    Ok(json!({"installed":editors::EXTENSION,"editor":name,"server":env::current_exe().ok()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selectors_do_not_promote_prereleases() {
        for (ver, sel, ok) in [
            ("2.1.0", "latest", true),
            ("2.1.0-rc.1", "latest", false),
            ("2.1.0-rc.2", "rc", true),
            ("2.1.0-beta.2", "rc", false),
            ("2.1.0-beta.2", ">=2.1.0-beta.1 <2.1.0", true),
            ("2.1.0-beta.2", ">=2.0.0-beta.1", false),
            ("2.1.0-beta.2", ">=2.0.0 || >3.0.0-rc.1", false),
            ("2.1.0-rc.2", ">=2.0.0+build-name", false),
            ("1.2.3-alpha.1", "preview", true),
            ("1.2.3", "^1.2.0", true),
            ("1.2.3", "~1.1.9", false),
            ("1.2.3-rc.1", "^1.2.0", false),
            ("1.2.3-rc.1", "1.2.3-rc.1", true),
        ] {
            assert_eq!(permitted(ver, sel).unwrap(), ok);
        }
    }
}
