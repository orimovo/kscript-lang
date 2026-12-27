//! Explicitly install tools. No project lookup can supply an executable.
//! Command arguments cross the embedded VM boundary as data.
use super::*;
use crate::{embedded::Handler, stdio, version::Version};
use std::{env, io::Write, process::Command};

#[path = "project_command.rs"]
mod project;
pub(crate) use project::dispatch;
#[cfg(feature = "host")]
pub(crate) use project::launch;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use project::launch_setups;
#[cfg(feature = "host")]
pub(crate) use project::{program, programs};
#[cfg(feature = "host")]
#[path = "lifecycle.rs"]
mod lifecycle;
#[cfg(feature = "host")]
pub(crate) use lifecycle::Lifecycle;

#[path = "tool_commands.rs"]
mod tools_registry;
use tools_registry::CHROME;
pub(crate) use tools_registry::{available, discovery, registrations};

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
#[path = "lib_update.rs"]
mod update;
pub(crate) use global::update_global;
pub(crate) use install::{remove, why};
pub(crate) use update::update;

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
    let known = manifest["version"] == LSP_VERSION;
    known.then(|| LSP_VERSION.to_owned()).ok_or_else(none)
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
        return Ok(json!({
            "package": id, "version": ver, "bundle": true, "members": done.added,
            "skipped": done.skipped, "needs": done.needs
        }));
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
    let payload = stdio::from_json(json!(args)).map_err(|code| crate::failure(&code))?;
    let result = Handler::compile(source, export)
        .and_then(|h| h.call(vec![payload]))
        .and_then(|v| stdio::to_json(&v))
        .map_err(|code| crate::failure(&code))?;
    if command == "ide" {
        if args != ["install"] || result != json!({"action":"installEditor","editor":"vscode"}) {
            return Err(error("KS_IDE_USAGE", "Use kscript ide install"));
        }
        return install_editor(&tools()?);
    }
    Ok(result)
}

fn editor() -> Option<Command> {
    if let Some(value) = env::var_os("KSCRIPT_CODE") {
        let exe = PathBuf::from(value);
        if exe.is_absolute()
            && exe.is_file()
            && (!cfg!(windows) || exe.extension()?.eq_ignore_ascii_case("exe"))
        {
            return Some(Command::new(exe));
        }
        return None;
    }
    #[cfg(windows)]
    for (var, sub) in [
        ("LOCALAPPDATA", "Programs/Microsoft VS Code"),
        ("ProgramFiles", "Microsoft VS Code"),
    ] {
        let Some(base) = env::var_os(var) else {
            continue;
        };
        let root = PathBuf::from(base).join(sub);
        let exe = root.join("Code.exe");
        let script = root.join("resources/app/out/cli.js");
        if exe.is_absolute() && exe.is_file() && script.is_file() {
            let mut cmd = Command::new(exe);
            cmd.env("ELECTRON_RUN_AS_NODE", "1").arg(script);
            return Some(cmd);
        }
    }
    #[cfg(unix)]
    {
        let paths = env::var_os("PATH").unwrap_or_default();
        for bin in env::split_paths(&paths).chain([PathBuf::from(
            "/Applications/Visual Studio Code.app/Contents/Resources/app/bin",
        )]) {
            if bin.is_absolute()
                && bin.join("code").is_file()
                && bin.canonicalize().ok() != env::current_dir().ok()
            {
                return Some(Command::new(bin.join("code")));
            }
        }
    }
    None
}

fn install_editor(dir: &Path) -> Result<Value> {
    let mut cmd=editor().ok_or_else(||error("KS_EDITOR_MISSING","Install VS Code or set KSCRIPT_CODE to its absolute CLI path, then run kscript ide install"))?;
    let path = dir.join(format!("kscript-ide-{}.vsix", std::process::id()));
    let bytes = Catalogue::load()?.editor()?;
    store(&path, &bytes)?;
    let result = cmd
        .current_dir(dir)
        .arg("--install-extension")
        .arg(&path)
        .arg("--force")
        .stdout(std::process::Stdio::null())
        .output();
    let _ = fs::remove_file(path);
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
            "VS Code did not install the KScript extension",
        ));
    }
    Ok(
        json!({"installed":"orimovo.kscript-ide","editor":"vscode","server":env::current_exe().ok()}),
    )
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
