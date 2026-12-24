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
#[cfg(feature = "host")]
#[path = "lifecycle.rs"]
mod lifecycle;
#[cfg(feature = "host")]
pub(crate) use lifecycle::Lifecycle;

#[path = "tool_commands.rs"]
mod tools_registry;
use tools_registry::CHROME;
pub(crate) use tools_registry::{available, discovery, registrations};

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

/// The files and folders one command has made. Dropped before `keep`, it
/// removes those and nothing else: a folder only when it is empty.
#[derive(Default)]
struct Made(Vec<PathBuf>);

impl Made {
    fn dir(&mut self, parent: &Path, name: &str) -> Result<PathBuf> {
        let new = matches!(parent.join(name).symlink_metadata(),
            Err(e) if e.kind() == ErrorKind::NotFound);
        let path = dir(parent, name)?;
        if new {
            self.0.push(path.clone());
        }
        Ok(path)
    }
    fn store(&mut self, path: PathBuf, bytes: &[u8]) -> Result<()> {
        // `store` creates the file, so a failure after that leaves ours.
        let new = matches!(path.symlink_metadata(),
            Err(e) if e.kind() == ErrorKind::NotFound);
        let saved = store(&path, bytes);
        if new {
            self.0.push(path);
        }
        saved
    }
    /// Follows a folder of ours to its new name.
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        fs::rename(from, to).map_err(|_| denied())?;
        for path in &mut self.0 {
            if let Ok(rest) = path.strip_prefix(from) {
                // Joining an empty path would add a slash.
                *path = to.components().chain(rest.components()).collect();
            }
        }
        Ok(())
    }
    fn keep(mut self) {
        self.0.clear();
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            // One of the two applies. Neither follows a link.
            if fs::remove_file(path).is_err() {
                let _ = fs::remove_dir(path);
            }
        }
    }
}

/// Names the shared packages a failed add needs and the project lacks. The
/// file at fault went with the package, so the reply points at no source.
fn explain_missing(e: Value, app: &Package, name: &str, manifest: Option<&str>) -> Value {
    let manifest: Value = manifest
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    let missing: Vec<_> = manifest["dependencies"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(id, dep)| dep["shared"] == true && !app.dependencies.contains_key(*id))
        .map(|(id, _)| id.as_str())
        .collect();
    if e["code"] != "KS_IMPORT" || missing.is_empty() {
        return e;
    }
    let mut e = error(
        "KS_IMPORT",
        "The package uses one this project does not have",
    );
    // `add` takes a prerelease only when asked for one.
    let libraries = Catalogue::load().ok();
    let preview = |id: &str| {
        let (manifest, _) = libraries.as_ref()?.package(id).ok()?;
        let manifest: Value = serde_json::from_str(manifest).ok()?;
        permitted(manifest["version"].as_str()?, "preview").ok()
    };
    let adds: Vec<_> = missing
        .iter()
        .map(|id| match preview(id) {
            Some(true) => format!("kscript lib add {id}@preview"),
            _ => format!("kscript lib add {id}"),
        })
        .collect();
    e["help"] = json!(format!(
        "{name} uses {}. Run {}, then add {name} again.",
        missing.join(", "),
        adds.join(" and ")
    ));
    e["missing"] = json!(missing);
    e
}

// Copy the reviewed package without fetching a repository or running any hook.
// Existing files and existing dependency declarations are never overwritten.
struct SourcePackage<'a> {
    manifest: &'a str,
    source: &'a str,
    parts: &'a [String],
}

fn dependency(
    root: &Path,
    name: &str,
    tool_version: &str,
    files: Option<SourcePackage<'_>>,
) -> Result<()> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(false)?.into_iter().collect();
    let path = root.join(MANIFEST);
    let mut data = if app.manifest.is_some() {
        serde_json::from_str(&read(&path, &mut 65536)?).map_err(|_| manifest_error())?
    } else {
        json!({"schemaVersion":1})
    };
    let slug = name.replace('/', "-");
    let relative = format!("libraries/{slug}");
    let mismatch = || {
        error(
            "KS_PACKAGE_CONFLICT",
            "Review the existing dependency or local package before changing versions",
        )
    };
    let existing = app.dependencies.get(name);
    if existing.is_some_and(|dep| dep.path.as_ref() != files.as_ref().map(|_| &relative)) {
        return Err(mismatch());
    }
    let mut made = Made::default();
    let text = files.as_ref().map(|files| files.manifest);
    let declaration = if let Some(SourcePackage {
        manifest,
        source,
        parts,
    }) = files
    {
        let version: Value = serde_json::from_str(manifest).map_err(|_| manifest_error())?;
        let names = part_names(&version)?;
        if names.len() != parts.len() {
            return Err(manifest_error());
        }
        let libs = made.dir(root, "libraries")?;
        let package = libs.join(&slug);
        if package.try_exists().map_err(|_| denied())? {
            if !regular(&package)?.is_dir()
                || !regular(&package.join("src"))?.is_dir()
                || read(&package.join(MANIFEST), &mut 65536)? != manifest
                || read(&package.join("src/index.kscript"), &mut (4 * 1024 * 1024))? != source
            {
                return Err(mismatch());
            }
            for (name, part) in names.iter().zip(parts) {
                if read(&package.join(name), &mut (4 * 1024 * 1024))? != *part {
                    return Err(mismatch());
                }
            }
        } else {
            let stage = made.dir(&libs, &format!(".add-{}", std::process::id()))?;
            let temp = stage.join(&slug);
            fs::create_dir(&temp).map_err(|_| denied())?;
            made.0.push(temp.clone());
            made.store(temp.join(MANIFEST), manifest.as_bytes())?;
            let src = made.dir(&temp, "src")?;
            made.store(src.join("index.kscript"), source.as_bytes())?;
            for (name, part) in names.iter().zip(parts) {
                made.store(temp.join(name), part.as_bytes())?;
            }
            made.rename(&temp, &package)?;
            let _ = fs::remove_dir(&stage);
        }
        let mut dep = json!({"path":relative,"pin":{"version":version["version"],"sourceSha256":package_digest(source,parts),"manifestSha256":digest(manifest)}});
        if name == "kscript/providers" {
            dep["labels"] = json!(["dev", "ci", "providers"]);
        } else if name == "kscript/test" || version["commands"].is_object() {
            dep["labels"] = json!(["dev", "local", "ci"]);
        }
        dep
    } else {
        // Versioned tool declarations select an already installed service.
        // The user may keep custom labels on an existing declaration.
        json!({"version":tool_version, "labels":if name==FMT { FMT_LABELS } else { DEV_LABELS }})
    };
    // Whether the manifest wants exactly this version and these bytes.
    let listed =
        existing.is_some_and(|dep| dep.pin.is_none() || dep.pin.as_ref() == declaration.get("pin"));
    if existing.is_none() {
        data["dependencies"][name] = declaration;

        let next = serde_json::to_string_pretty(&data).unwrap() + "\n";
        if next.len() > 65536 {
            return Err(manifest_error());
        }
        let mut check = Package::load(root.to_owned(), None, PathBuf::new())?;
        check.dependencies.clear();
        check.dependency_roots.clear();
        check.validate(&next, None)?;
        let old = if app.manifest.is_some() {
            Some(read(&path, &mut 65536)?)
        } else {
            None
        };
        commit_lock(&path, &next)?;
        if let Err(e) = lib_get(root, &omit) {
            match old {
                Some(previous) => commit_lock(&path, &previous)?,
                None => fs::remove_file(path).map_err(|_| denied())?,
            }
            return Err(explain_missing(e, &app, name, text));
        }
    } else {
        // The manifest lists this copy already. A project that lost several
        // folders gets them back one add at a time.
        if listed {
            made.0.clear();
        }
        lib_get(root, &omit).map_err(|e| explain_missing(e, &app, name, text))?;
    }
    made.keep();
    Ok(())
}

pub(crate) fn add(spec: &str, global: bool) -> Result<Value> {
    let (name, selector) = spec.rsplit_once('@').unwrap_or((spec, "latest"));
    let unavailable = || {
        error(
            "KS_PACKAGE_VERSION",
            "No matching version in this KScript release",
        )
    };
    if matches!(name, MCP | FMT | "kscript/lsp" | "kscript/debug") {
        let version = if name == "kscript/lsp" {
            let libraries = Catalogue::load()?;
            let (raw, _) = libraries.package(name)?;
            let manifest: Value = serde_json::from_str(raw).map_err(|_| manifest_error())?;
            match manifest["version"].as_str() {
                Some("0.3.2") => "0.3.2",
                Some("0.3.1") => "0.3.1",
                Some("0.3.0") => "0.3.0",
                Some("0.2.0") => "0.2.0",
                Some(TOOL_VERSION) => TOOL_VERSION,
                _ => return Err(unavailable()),
            }
        } else {
            TOOL_VERSION
        };
        if !permitted(version, selector)? {
            return Err(unavailable());
        }
        let root = if global {
            let root = crate::global_root()?;
            fs::create_dir_all(&root).map_err(|_| denied())?;
            root
        } else {
            PathBuf::from(".")
        };
        dependency(&root, name, version, None)?;
        return Ok(json!({"package":name, "version":version}));
    }
    let (manifest, source, local);
    let mut parts = Vec::new();
    if name.starts_with("kscript/") {
        let libraries = Catalogue::load()?;
        let (m, s) = libraries.package(name).map_err(|_| unavailable())?;
        let info: Value = serde_json::from_str(m).map_err(|_| manifest_error())?;
        for part in part_names(&info)? {
            parts.push(
                libraries
                    .file(&format!("{}/{}", name.replace('/', "-"), part))?
                    .to_owned(),
            );
        }
        manifest = m.to_owned();
        source = s.to_owned();
        local = false;
    } else if spec.starts_with("./") || Path::new(spec).is_absolute() {
        let path = Path::new(spec);
        if !regular(path)?.is_dir() {
            return Err(denied());
        }
        manifest = read(&path.join(MANIFEST), &mut 65536)?;
        let data: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
        let id = data["name"].as_str().ok_or_else(manifest_error)?;
        if id.starts_with("kscript/") {
            return Err(denied());
        }
        let pkg = Package::load(path.to_owned(), Some(id), PathBuf::new())?;
        if !pkg.dependencies.is_empty() {
            return Err(manifest_error());
        }
        source = read(&pkg.entry, &mut (256 * 1024))?;
        local = true;
    } else {
        return Err(unavailable());
    }
    let data: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
    let id = data["name"].as_str().ok_or_else(manifest_error)?;
    let ver = data["version"].as_str().ok_or_else(manifest_error)?;
    if !local && !permitted(ver, selector)? {
        return Err(unavailable());
    }
    // Report an unmet compiler range before writing a manifest or lock.
    if let Some(range) = data.get("kscript") {
        crate::modules::compiler_meets(range.as_str().ok_or_else(manifest_error)?)?;
    }
    let mut installed = json!({"package":id,"version":ver,"sourceSha256":package_digest(&source,&parts),"manifestSha256":digest(&manifest)});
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
        dependency(
            Path::new("."),
            id,
            TOOL_VERSION,
            Some(SourcePackage {
                manifest: &manifest,
                source: &source,
                parts: &parts,
            }),
        )?;
    } else if id == CHROME || local || data["commands"].is_object() {
        let (command, export) = if id == CHROME {
            // The published 0.1.0 package predates the command declaration.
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
            Handler::compile(&source, export).map_err(|code| crate::failure(&code))?;
            (command.as_str(), export)
        };
        installed["command"] = json!(command);
        installed["export"] = json!(export);
        let mut snapshot = installed.clone();
        snapshot["source"] = json!(source);
        tools_registry::save(snapshot, global || matches!(id, IDE | CHROME))?;
    } else if global {
        return Err(crate::usage());
    } else {
        dependency(
            Path::new("."),
            id,
            TOOL_VERSION,
            Some(SourcePackage {
                manifest: &manifest,
                source: &source,
                parts: &parts,
            }),
        )?;
    }
    Ok(installed)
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
