//! Releases of KScript kept side by side: `kscript version`, and which of them
//! runs a command. The installed `kscript` chooses. A kept one lives in
//! `versions/X` of that installation and never chooses again.
//!
//! A project's kscript.json is untrusted: only an exact release or a series is
//! read from it, and no command downloads because a project was opened.
use crate::json::json;
use crate::modules::{release, series};
use crate::releases::{DOWNLOADS, LIST};
use crate::{Result, diagnostic, usage};
use serde_json::Value;
use std::{
    env,
    ffi::OsString,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

/// Asks for a release for one command.
const ASKED: &str = "KSCRIPT_USE";
/// In front of a command, for CI: get the release that is asked for first.
pub(crate) const GET: &str = "--install-version";
/// The oldest release that a project may choose. Raise it with each security
/// fix, to the release that carries the fix. A person still chooses any.
const PROJECT_OLDEST: &str = "0.22.1-rc.1";
const MARKER: &str = ".kscript-install";
const MANIFEST: &str = "kscript.json";

/// The text of a URL or a file of at most that many bytes.
type Fetch<'a> = &'a dyn Fn(&str, usize) -> std::result::Result<Vec<u8>, String>;

fn missing(message: &str) -> Value {
    diagnostic("KS_VERSION_MISSING", message)
}

/// Nothing on this computer changed. `reason` says which step failed.
fn failed(reason: &str) -> Value {
    let mut e = diagnostic(
        "KS_VERSION_INSTALL",
        "The versions on this computer were not changed",
    );
    e["reason"] = json!(reason);
    e
}

/// A download that failed, with its sentence.
fn unreached(why: String) -> Value {
    let mut e = failed("download");
    e["help"] = json!(why);
    e
}

fn invalid(text: &str) -> Value {
    let mut e = diagnostic("KS_SEMVER", "This names no KScript version");
    e["argument"] = json!(text);
    e["help"] = json!("Write a release such as 0.18.0, a series such as 0.18, or latest.");
    e
}

/// A regular file of at most `limit` bytes, never through a link.
fn small(path: &Path, limit: u64) -> Option<String> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut text = String::new();
    let file = fs::File::open(path).ok()?;
    file.take(limit).read_to_string(&mut text).ok()?;
    Some(text)
}

/// A folder itself, not a link to one. Releases are kept in such folders only.
fn real(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|meta| meta.is_dir() && !crate::in_place::is_link(&meta))
}

/// The version that setup wrote beside the programs of an installation.
fn marker(root: &Path) -> Option<String> {
    let text = small(&root.join("bin").join(MARKER), 64)?;
    let version = text.strip_suffix('\n')?;
    release(version).is_some().then(|| version.to_owned())
}

/// Puts a file in place whole, or not at all.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let next = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&next)?;
    let done = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    done.and_then(|()| fs::rename(&next, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&next);
        })
}

fn stable(version: &str) -> bool {
    release(version).is_some_and(|v| v.pre.is_empty())
}

/// Whether `spec` asks for this release. A series and `latest` never pick a
/// release candidate.
fn asks(spec: &str, version: &str) -> bool {
    spec == version
        || stable(version)
            && (spec == "latest"
                || series(spec)
                    && version
                        .strip_prefix(spec)
                        .is_some_and(|rest| rest.starts_with('.')))
}

fn order(a: &str, b: &str) -> std::cmp::Ordering {
    match (release(a), release(b)) {
        (Some(a), Some(b)) => a.compare(&b),
        _ => a.cmp(b),
    }
}

fn newest(spec: &str, versions: impl IntoIterator<Item = String>) -> Option<String> {
    let asked = versions.into_iter().filter(|v| asks(spec, v));
    asked.max_by(|a, b| order(a, b))
}

/// What a person typed: `latest`, a series or a release, with or without `v`.
fn spec(text: &str) -> Result<&str> {
    let spec = text.strip_prefix('v').unwrap_or(text);
    match spec == "latest" || series(spec) || release(spec).is_some() {
        true => Ok(spec),
        false => Err(invalid(text)),
    }
}

/// The commands whose first word can be the file or folder they work on.
const ON_A_FILE: &[&str] = &[
    "run",
    "serve",
    "check",
    "lock",
    "build",
    "env",
    "test",
    "bench",
    "debug",
    "explain",
    "describe",
    "complete",
    "tree",
    "routes",
    "bytecode",
    "emit-rust",
    "fmt",
];

/// The file or folder that a command line works on, when it names one.
fn named(args: &[OsString]) -> Option<PathBuf> {
    let script = |word: &OsString| word.to_string_lossy().ends_with(".kscript");
    let (first, rest) = args.split_first()?;
    let flag = first.to_string_lossy().starts_with('-');
    if script(first) && !flag {
        return Some(first.into());
    }
    if !ON_A_FILE.iter().any(|command| first == command) {
        return None;
    }
    let mut rest = rest.iter();
    let word = loop {
        let word = rest.next()?;
        match word.to_str() {
            Some("--env") => {
                rest.next();
            }
            Some("--fix" | "--warnings-as-errors" | "--locked") => {}
            _ => break word,
        }
    };
    // `build worker` is the worker of the project, not a file.
    let worker = first == "build" && word == "worker";
    let file = !word.to_string_lossy().starts_with('-') && !worker;
    (file && (script(word) || Path::new(word).exists())).then(|| word.into())
}

/// The kscript.json of the project that a named file or folder is in, found as
/// the loader finds it. That of this folder only when nothing is named.
fn project(named: Option<&Path>) -> Option<PathBuf> {
    let dir = match named {
        Some(path) if path.is_dir() => path.to_owned(),
        Some(path) => path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_owned(),
        None => env::current_dir().ok()?,
    };
    let dir = match named {
        Some(_) => dir.canonicalize().ok()?,
        None => dir,
    };
    let root = crate::modules::project_root(&dir).ok()??;
    Some(root.join(MANIFEST))
}

/// Whether every release that `spec` names is older than a project may choose.
fn too_old(spec: &str) -> bool {
    let newest = match series(spec) {
        true => format!("{spec}.999999"),
        false => spec.to_owned(),
    };
    release(&newest).is_some() && order(&newest, PROJECT_OLDEST).is_lt()
}

fn below(spec: &str) -> Value {
    let mut e = diagnostic(
        "KS_VERSION_PIN",
        "A project cannot choose a release this old",
    );
    e["version"] = json!(spec);
    e["oldest"] = json!(PROJECT_OLDEST);
    e["help"] = json!(format!(
        "Pin {PROJECT_OLDEST} or newer. To run it anyway, set {ASKED} or run kscript version use."
    ));
    e
}

/// The release or series an application asks for. In a library `kscript` is the
/// range of compilers it works with, so it pins nothing.
fn pinned(file: &Path) -> Option<String> {
    let data: Value = serde_json::from_str(&small(file, 65536)?).ok()?;
    let spec = data["kscript"].as_str()?;
    let application = data.get("exports").is_none();
    (application && (series(spec) || release(spec).is_some())).then(|| spec.to_owned())
}

/// Who asks for a release here.
struct Wanted {
    spec: String,
    /// `variable`, `project`, `default` or `installed`.
    by: &'static str,
    file: Option<PathBuf>,
}

impl Wanted {
    fn describe(&self, mut value: Value) -> Value {
        value["asked"] = json!(self.spec);
        value["chosenBy"] = json!(self.by);
        if let Some(file) = &self.file {
            value["file"] = json!(file);
        }
        value
    }
}

/// The installation that keeps the releases.
pub(crate) struct Home {
    root: PathBuf,
    installed: String,
    /// This process is a kept release, which was chosen already.
    kept: bool,
}

impl Home {
    /// None for a command that setup did not install.
    fn find() -> Option<Self> {
        let exe = env::current_exe().ok()?;
        // A link on PATH belongs to the installation it points at.
        #[cfg(unix)]
        let exe = exe.canonicalize().ok()?;
        let bin = exe.parent()?;
        if bin.file_name()? != "bin" {
            return None;
        }
        let root = bin.parent()?;
        let own = marker(root)?;
        let above = root
            .parent()
            .filter(|folder| folder.file_name() == Some("versions".as_ref()))
            .and_then(Path::parent);
        if let Some(base) = above
            && let Some(installed) = marker(base)
        {
            return Some(Self {
                root: base.to_owned(),
                installed,
                kept: true,
            });
        }
        (own == env!("CARGO_PKG_VERSION")).then(|| Self {
            root: root.to_owned(),
            installed: own,
            kept: false,
        })
    }

    fn folder(&self) -> PathBuf {
        self.root.join("versions")
    }

    fn binary(&self, version: &str) -> PathBuf {
        let root = match version == self.installed {
            true => self.root.clone(),
            false => self.folder().join(version),
        };
        root.join("bin")
            .join(format!("kscript{}", env::consts::EXE_SUFFIX))
    }

    /// Whether this release is kept whole, in a folder of its own.
    fn has(&self, version: &str) -> bool {
        let root = self.folder().join(version);
        let bin = root.join("bin");
        let program = bin.join(format!("kscript{}", env::consts::EXE_SUFFIX));
        real(&self.folder())
            && real(&root)
            && real(&bin)
            && marker(&root).as_deref() == Some(version)
            && program.symlink_metadata().is_ok_and(|meta| meta.is_file())
    }

    fn kept_versions(&self) -> Vec<String> {
        let entries = fs::read_dir(self.folder()).into_iter().flatten();
        entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| release(name).is_some() && self.has(name))
            .collect()
    }

    /// Every release on this computer.
    fn available(&self) -> Vec<String> {
        let mut all = self.kept_versions();
        if !all.contains(&self.installed) {
            all.push(self.installed.clone());
        }
        all.sort_by(|a, b| order(b, a));
        all
    }

    /// Whether `by` may choose this release. A project never goes back to one
    /// with a fault that was fixed since, only to the installed one.
    fn allows(&self, by: &str, version: &str) -> bool {
        by != "project" || version == self.installed || order(version, PROJECT_OLDEST).is_ge()
    }

    /// The newest release here that `spec` names and `by` may choose.
    fn pick(&self, spec: &str, by: &str) -> Option<String> {
        let allowed = self.available().into_iter().filter(|v| self.allows(by, v));
        newest(spec, allowed)
    }

    /// The release that `spec` names for `by`: one that is here, else the
    /// published one. `latest` always asks what is published.
    fn resolve(&self, spec: &str, by: &str, fetch: Fetch) -> Result<String> {
        if spec != "latest" {
            if let Some(version) = self.pick(spec, by) {
                return Ok(version);
            }
            if by == "project" && too_old(spec) {
                return Err(below(spec));
            }
        }
        let version = published(spec, fetch)?;
        match self.allows(by, &version) {
            true => Ok(version),
            false => Err(below(&version)),
        }
    }

    /// Makes this computer use a release that is here. True when that is
    /// another one than the installed, which runs without a choice.
    fn set_default(&self, version: &str) -> Result<bool> {
        let file = self.folder().join("default");
        let chosen = version != self.installed;
        if chosen {
            replace(&file, &format!("{version}\n")).map_err(|_| failed("write"))?;
        } else if file.symlink_metadata().is_ok() {
            fs::remove_file(&file).map_err(|_| failed("write"))?;
        }
        Ok(chosen)
    }

    /// This computer's release, from `kscript version use`.
    fn default_version(&self) -> Option<String> {
        let folder = self.folder();
        let text = small(&folder.join("default"), 64).filter(|_| real(&folder))?;
        let version = text.trim_end();
        release(version).is_some().then(|| version.to_owned())
    }

    /// The first of these that names a release, for a command on `named`.
    fn wanted(&self, named: Option<&Path>, user_wide: bool) -> Result<Wanted> {
        if let Some(value) = env::var_os(ASKED).filter(|value| !value.is_empty()) {
            let value = value.to_string_lossy();
            return Ok(Wanted {
                spec: spec(&value)?.to_owned(),
                by: "variable",
                file: None,
            });
        }
        if let Some(file) = project(named).filter(|_| !user_wide)
            && let Some(spec) = pinned(&file)
        {
            return Ok(Wanted {
                spec,
                by: "project",
                file: Some(file),
            });
        }
        if let Some(spec) = self.default_version() {
            return Ok(Wanted {
                spec,
                by: "default",
                file: Some(self.folder().join("default")),
            });
        }
        Ok(Wanted {
            spec: self.installed.clone(),
            by: "installed",
            file: None,
        })
    }

    /// Downloads a release into its own folder. The folder appears whole.
    fn install(&self, version: &str, fetch: Fetch) -> Result<()> {
        if version == self.installed || self.has(version) {
            return Ok(());
        }
        let folder = self.folder();
        let _ = fs::create_dir(&folder);
        if !real(&folder) {
            return Err(failed("write"));
        }
        tidy(&folder);
        // What is there already and is no whole release stays as it is.
        let target = folder.join(version);
        if target.symlink_metadata().is_ok() {
            let mut e = failed("occupied");
            e["file"] = json!(target);
            e["help"] = json!("Move that folder away, then run the command again.");
            return Err(e);
        }
        let stage = folder.join(format!(".{version}.{}.tmp", std::process::id()));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut builder = builder;
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder
        };
        builder.create(&stage).map_err(|_| failed("write"))?;
        let done = fill(&stage, version, fetch)
            .and_then(|()| moved(&stage, &target).map_err(|_| failed("write")));
        if done.is_err() {
            let _ = fs::remove_dir_all(&stage);
        }
        // Another command may have put it there meanwhile.
        if self.has(version) { Ok(()) } else { done }
    }
}

/// Removes what an install or a removal that was stopped left behind,
/// `.X.PID.tmp` and `.X.PID.gone`. A young stage may belong to another command
/// that still runs.
fn tidy(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let parts = name.to_str().and_then(|name| {
            let (rest, end) = name.strip_prefix('.')?.rsplit_once('.')?;
            let (what, id) = rest.rsplit_once('.')?;
            let ours = what == "default" || release(what).is_some();
            (ours && id.parse::<u32>().is_ok()).then_some(end)
        });
        let Ok(meta) = entry.path().symlink_metadata() else {
            continue;
        };
        let age = meta.modified().ok().and_then(|at| at.elapsed().ok());
        let old = age.is_some_and(|age| age.as_secs() > 3600);
        if parts != Some("gone") && !(parts == Some("tmp") && old) {
            continue;
        }
        if meta.is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        } else if meta.is_file() {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Windows refuses a move for a moment while a scanner holds a program that
/// has just run, so it is tried for a while.
fn moved(from: &Path, to: &Path) -> std::io::Result<()> {
    let start = std::time::Instant::now();
    loop {
        match fs::rename(from, to) {
            Err(e)
                if cfg!(windows)
                    && e.kind() == std::io::ErrorKind::PermissionDenied
                    && start.elapsed().as_secs() < 10 =>
            {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

/// The release `spec` asks GitHub for. An exact one needs no list.
fn published(spec: &str, fetch: Fetch) -> Result<String> {
    if release(spec).is_some() {
        return Ok(spec.to_owned());
    }
    let list = fetch(LIST, 8 << 20).map_err(unreached)?;
    let list: Value = serde_json::from_slice(&list).map_err(|_| failed("download"))?;
    let versions = list.as_array().ok_or_else(|| failed("download"))?;
    let versions = versions
        .iter()
        // Every release is marked a prerelease, so a candidate is told by name.
        .filter(|item| item["draft"] == false)
        .filter_map(|item| item["tag_name"].as_str()?.strip_prefix('v'))
        .filter(|version| stable(version))
        .map(str::to_owned);
    newest(spec, versions).ok_or_else(|| {
        let mut e = missing("No release of KScript has this version");
        e["version"] = json!(spec);
        e
    })
}

/// The one digest that SHA256SUMS gives for a file.
fn listed<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    let mut found = sums
        .lines()
        .filter(|line| line.split_whitespace().nth(1) == Some(name));
    let (line, None) = (found.next()?, found.next()) else {
        return None;
    };
    let mut words = line.split_whitespace();
    let hash = words.next()?;
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    (words.count() == 1 && hash.len() == 64 && hash.bytes().all(hex)).then_some(hash)
}

/// The same checks as `kscript update`: the release's digest of the installer
/// for this platform and profile, then what the installer verifies itself.
fn fill(stage: &Path, version: &str, fetch: Fetch) -> Result<()> {
    let cpu = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    // Only a developer command has `kscript version`.
    let asset = format!(
        "kscript-setup-{}-{cpu}-dev{}",
        env::consts::OS,
        env::consts::EXE_SUFFIX
    );
    let base = format!("{DOWNLOADS}{version}/");
    let sums = fetch(&format!("{base}SHA256SUMS"), 64 << 10).map_err(unreached)?;
    let sums = String::from_utf8(sums).map_err(|_| failed("sums"))?;
    let hash = listed(&sums, &asset).ok_or_else(|| failed("sums"))?;
    let bytes = fetch(&format!("{base}{asset}"), 32 << 20).map_err(unreached)?;
    if crate::sha256::digest(&bytes) != hash {
        return Err(failed("checksum"));
    }
    let setup = stage.join(format!("setup{}", env::consts::EXE_SUFFIX));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o700);
    options
        .open(&setup)
        .and_then(|mut file| file.write_all(&bytes))
        .map_err(|_| failed("write"))?;
    let mut command = Command::new(&setup);
    command
        .arg("--root")
        .arg(stage)
        .arg("--no-modify-path")
        .stdin(Stdio::null());
    #[cfg(unix)]
    command.env_clear().env("PATH", "/usr/bin:/bin");
    // What setup prints would end up in the reply of this command.
    let ran = command.output().is_ok_and(|done| done.status.success());
    let _ = fs::remove_file(&setup);
    if !ran || marker(stage).as_deref() != Some(version) {
        return Err(failed("setup"));
    }
    Ok(())
}

fn download(url: &str, size: usize) -> std::result::Result<Vec<u8>, String> {
    if url == LIST {
        crate::releases::list(url, size)
    } else {
        crate::releases::fetch(url, size)
    }
}

/// Whether the command is about the user's own tools, which no project's pin
/// chooses a release for.
fn user_wide(args: &[OsString]) -> bool {
    let word = |at: usize| args.get(at).and_then(|a| a.to_str());
    word(0) == Some("lib") && word(1) == Some("update") && args.iter().any(|a| a == "--global")
}

/// Runs the release that is asked for here, when that is another one. None
/// means that this command runs it.
pub(crate) fn switch() -> Result<Option<ExitCode>> {
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    let get = args.first().is_some_and(|arg| arg == GET);
    if get {
        args.remove(0);
    }
    // Set aside like that word: the command follows it, and an older release
    // does not take it. The variables carry the choice to the release that runs.
    let ansi = match args.first().and_then(|arg| arg.to_str()) {
        Some("--ansi") => Some(true),
        Some("--no-ansi") => Some(false),
        _ => None,
    };
    if ansi.is_some() {
        args.remove(0);
    }
    let word = |at: usize| args.get(at).and_then(|a| a.to_str()).unwrap_or_default();
    // The installed command manages the versions, and setup checks itself.
    if matches!(
        word(0),
        "version" | "update" | "--verify-libraries" | "--install-default-tools" | "--fill-store"
    ) || word(0) == "help" && matches!(word(1), "version" | "update")
        || word(0) == "explain" && word(1).starts_with("KS")
    {
        return Ok(None);
    }
    let Some(home) = Home::find() else {
        return match get {
            true => Err(unmanaged()),
            false => Ok(None),
        };
    };
    if home.kept {
        return Ok(None);
    }
    let wanted = home.wanted(named(&args).as_deref(), user_wide(&args))?;
    let version = match home.pick(&wanted.spec, wanted.by) {
        Some(version) => version,
        None if wanted.by == "project" && too_old(&wanted.spec) => {
            return Err(wanted.describe(below(&wanted.spec)));
        }
        None if get => {
            let version = home.resolve(&wanted.spec, wanted.by, &download)?;
            home.install(&version, &download)?;
            version
        }
        None => {
            let mut e = missing("The KScript version asked for is not on this computer");
            e["help"] = json!(format!(
                "Run kscript version install {}. In CI, write {GET} in front of the command.",
                wanted.spec
            ));
            return Err(wanted.describe(e));
        }
    };
    if version == home.installed {
        return Ok(None);
    }
    run(&home.binary(&version), &args, ansi).map(Some)
}

#[cfg(unix)]
fn run(binary: &Path, args: &[OsString], ansi: Option<bool>) -> Result<ExitCode> {
    // The kept release takes over this process, with its signals and status.
    let _ = std::os::unix::process::CommandExt::exec(&mut kept(binary, args, ansi));
    Err(missing("The kept KScript version does not start"))
}

#[cfg(not(unix))]
fn run(binary: &Path, args: &[OsString], ansi: Option<bool>) -> Result<ExitCode> {
    // Ctrl+C reaches both. This one waits for the other to finish.
    let _ = ctrlc::set_handler(|| {});
    let status = kept(binary, args, ansi)
        .status()
        .map_err(|_| missing("The kept KScript version does not start"))?;
    Ok(ExitCode::from(
        status.code().and_then(|n| n.try_into().ok()).unwrap_or(1),
    ))
}

fn kept(binary: &Path, args: &[OsString], ansi: Option<bool>) -> Command {
    let mut command = Command::new(binary);
    command.args(args);
    match ansi {
        Some(true) => command.env_remove("NO_COLOR").env("FORCE_COLOR", "1"),
        Some(false) => command.env("NO_COLOR", "1"),
        None => &mut command,
    };
    command
}

fn unmanaged() -> Value {
    let mut e = diagnostic(
        "KS_VERSION_UNMANAGED",
        "Only an installed release can keep and switch versions",
    );
    e["help"] = json!("Install KScript with install.sh or install.ps1.");
    e
}

fn kept_by(message: &str, version: &str) -> Value {
    let mut e = diagnostic("KS_VERSION_KEPT", message);
    e["version"] = json!(version);
    e
}

/// `kscript version`.
pub(crate) fn command(words: &[String]) -> Result<Value> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if !matches!(
        words[..],
        [] | ["list" | "unpin"] | ["install"] | ["install" | "use" | "pin" | "remove", _]
    ) {
        return Err(usage());
    }
    let Some(home) = Home::find() else {
        if !words.is_empty() {
            return Err(unmanaged());
        }
        let version = env!("CARGO_PKG_VERSION");
        let path = env::current_exe().ok();
        return Ok(json!({"version":version,"chosenBy":"installed","path":path,"managed":false}));
    };
    match words[..] {
        [] => show(&home),
        ["list"] => Ok(list(&home)),
        ["install"] => {
            let wanted = home.wanted(None, false)?;
            if wanted.by == "installed" {
                return Err(usage());
            }
            let version = home.resolve(&wanted.spec, wanted.by, &download)?;
            installed(&home, &version)
        }
        ["install", asked] => {
            let version = published(spec(asked)?, &download)?;
            installed(&home, &version)
        }
        ["use", asked] => choose(&home, spec(asked)?),
        ["pin", asked] => pin(&home, spec(asked)?),
        ["unpin"] => unpin(),
        ["remove", asked] => remove(&home, asked.strip_prefix('v').unwrap_or(asked)),
        _ => Err(usage()),
    }
}

fn show(home: &Home) -> Result<Value> {
    let wanted = home.wanted(None, false)?;
    let version = home.pick(&wanted.spec, wanted.by);
    let path = version.as_deref().map(|version| home.binary(version));
    let mut value = wanted.describe(json!({
        "version": version, "path": path, "managed": true,
        "installed": {"version": home.installed, "path": home.binary(&home.installed)}
    }));
    if version.is_none() {
        value["help"] = match wanted.by == "project" && too_old(&wanted.spec) {
            true => below(&wanted.spec)["help"].take(),
            false => json!(format!("kscript version install {}", wanted.spec)),
        };
    }
    Ok(value)
}

fn list(home: &Home) -> Value {
    let wanted = home.wanted(None, false).ok();
    let here = wanted.and_then(|wanted| home.pick(&wanted.spec, wanted.by));
    let default = home.default_version();
    let versions: Vec<Value> = home
        .available()
        .into_iter()
        .map(|version| {
            json!({
                "path": home.binary(&version),
                "runs": here.as_ref() == Some(&version),
                "default": default.as_ref() == Some(&version),
                "installed": version == home.installed,
                "version": version
            })
        })
        .collect();
    json!({ "versions": versions })
}

fn installed(home: &Home, version: &str) -> Result<Value> {
    let downloaded = version != home.installed && !home.has(version);
    home.install(version, &download)?;
    Ok(json!({"version": version, "path": home.binary(version), "downloaded": downloaded}))
}

/// Says when something else still picks another release in this folder.
fn overridden(home: &Home, version: &str, mut reply: Value) -> Value {
    if let Ok(wanted) = home.wanted(None, false)
        && matches!(wanted.by, "variable" | "project")
        && !asks(&wanted.spec, version)
    {
        reply["overridden"] = wanted.describe(json!({}));
    }
    reply
}

fn choose(home: &Home, spec: &str) -> Result<Value> {
    let version = home.resolve(spec, "default", &download)?;
    home.install(&version, &download)?;
    let chosen = home.set_default(&version)?;
    let reply = json!({"version": version, "path": home.binary(&version), "default": chosen});
    Ok(overridden(home, &version, reply))
}

/// The installation that this command is, for `kscript update`.
pub(crate) fn installed_here() -> Result<Home> {
    let home = Home::find().ok_or_else(unmanaged)?;
    match home.kept {
        true => {
            let mut e = kept_by("This is a kept version", env!("CARGO_PKG_VERSION"));
            e["help"] = json!("Run kscript update with the installed kscript.");
            Err(e)
        }
        false => Ok(home),
    }
}

/// `kscript update` changes what this computer uses through the same folders
/// as `kscript version`. The installed release and its files are not touched.
impl crate::update::Computer for Home {
    fn in_use(&self) -> String {
        self.default_version()
            .filter(|version| *version == self.installed || self.has(version))
            .unwrap_or_else(|| self.installed.clone())
    }

    fn choose(&self, version: &str) -> Result<()> {
        self.install(version, &download)?;
        self.set_default(version).map(|_| ())
    }

    fn forget(&self) -> Result<()> {
        self.set_default(&self.installed).map(|_| ())
    }

    fn still_here(&self, version: &str) -> Option<Value> {
        overridden(self, version, json!({}))
            .as_object_mut()?
            .remove("overridden")
    }
}

/// The kscript.json of the application here, with its text.
fn application() -> Result<(PathBuf, String, fs::Metadata)> {
    let file = project(None).ok_or_else(|| {
        let mut e = diagnostic("KS_PROJECT", "There is no kscript.json here or above");
        e["help"] = json!("kscript version use sets the version of this computer.");
        e
    })?;
    let wrong = || diagnostic("KS_MANIFEST", "Cannot read this kscript.json");
    let meta = file.symlink_metadata().map_err(|_| wrong())?;
    let text = small(&file, 65536).ok_or_else(wrong)?;
    let data: Value = serde_json::from_str(&text).map_err(|_| wrong())?;
    if !data.is_object() {
        return Err(wrong());
    }
    if data.get("exports").is_some() {
        return Err(diagnostic(
            "KS_VERSION_PIN",
            "A library names the compilers it works with, it pins none",
        ));
    }
    Ok((file, text, meta))
}

/// Writes a kscript.json that every command can still read, with the rights
/// it had. One that changed since it was read stays as it is.
fn save(file: &Path, before: &str, meta: &fs::Metadata, text: &str) -> Result<()> {
    if text.len() > 65536 {
        return Err(diagnostic("KS_MANIFEST", "Cannot write kscript.json"));
    }
    crate::in_place::write(file, before, text, meta)
}

/// Whether a release reads the pin. One that does not refuses the whole file.
fn reads_pins(home: &Home, version: &str) -> bool {
    if version == home.installed {
        return true;
    }
    let context = Command::new(home.binary(version))
        .args(["context", "--json"])
        .env("KSCRIPT_ENV", "dev")
        .current_dir(home.folder())
        .stdin(Stdio::null())
        .output();
    context.is_ok_and(|done| {
        let reply: Value = serde_json::from_slice(&done.stdout).unwrap_or_default();
        let commands = reply["result"]["commands"].as_array();
        commands.is_some_and(|all| all.iter().any(|name| name == "version"))
    })
}

fn pin(home: &Home, spec: &str) -> Result<Value> {
    // Before anything is downloaded.
    let (file, text, meta) = application()?;
    let version = home.resolve(spec, "project", &download)?;
    home.install(&version, &download)?;
    if !reads_pins(home, &version) {
        let mut e = diagnostic(
            "KS_VERSION_PIN",
            "This version cannot read a project that pins it",
        );
        e["version"] = json!(version);
        e["help"] = json!("Pin a newer version, or run kscript version use for this computer.");
        return Err(e);
    }
    let written = if series(spec) { spec } else { &version };
    let next = crate::modules::set_version_pin(&text, Some(written));
    save(&file, &text, &meta, &next)?;
    let reply = json!({"pinned": written, "version": version, "file": file});
    Ok(overridden(home, &version, reply))
}

fn unpin() -> Result<Value> {
    let (file, text, meta) = application()?;
    let next = crate::modules::set_version_pin(&text, None);
    let unpinned = next != text;
    if unpinned {
        save(&file, &text, &meta, &next)?;
    }
    Ok(json!({"unpinned": unpinned, "file": file}))
}

fn remove(home: &Home, version: &str) -> Result<Value> {
    if release(version).is_none() {
        return Err(invalid(version));
    }
    if home.default_version().as_deref() == Some(version) {
        let mut e = kept_by("This computer's default version stays", version);
        e["help"] = json!("Choose another first: kscript version use latest");
        return Err(e);
    }
    if !home.has(version) {
        if version == home.installed {
            let mut e = kept_by("This is the installed kscript", version);
            e["help"] = json!("kscript update replaces it.");
            return Err(e);
        }
        let mut e = missing("This version is not on this computer");
        e["version"] = json!(version);
        return Err(e);
    }
    // Out of the way first, so that no command starts half of it.
    let gone = home
        .folder()
        .join(format!(".{version}.{}.gone", std::process::id()));
    fs::rename(home.folder().join(version), &gone).map_err(|_| failed("write"))?;
    fs::remove_dir_all(&gone).map_err(|_| failed("write"))?;
    let mut reply = json!({ "removed": version });
    if let Some(file) = project(None)
        && let Some(spec) = pinned(&file)
        && asks(&spec, version)
        && home.pick(&spec, "project").is_none()
    {
        reply["pinnedBy"] = json!(file);
    }
    Ok(reply)
}

/// `kscript version` for a person.
pub(crate) fn display(value: &Value) {
    let text = |value: &Value| crate::terminal::clean(value.as_str().unwrap_or_default());
    let by = |value: &Value| match value["chosenBy"].as_str().unwrap_or_default() {
        "variable" => format!("{ASKED}={}", text(&value["asked"])),
        "project" => format!(
            "{} asks for {}",
            text(&value["file"]),
            text(&value["asked"])
        ),
        "default" => format!("kscript version use {}", text(&value["asked"])),
        _ => "the installed kscript".to_owned(),
    };
    if let Some(versions) = value["versions"].as_array() {
        for item in versions {
            let notes: Vec<&str> = [
                ("runs", "runs here"),
                ("default", "this computer's default"),
                ("installed", "the installed kscript"),
            ]
            .into_iter()
            .filter_map(|(key, note)| (item[key] == true).then_some(note))
            .collect();
            println!("  {:<16} {}", text(&item["version"]), notes.join(", "));
        }
        return;
    }
    if value["chosenBy"].is_string() {
        let version = value["version"].as_str().unwrap_or("?");
        println!("KScript {}", crate::terminal::clean(version));
        println!("  Chosen by    {}", by(value));
        match value["path"].is_null() {
            true => println!("  Not here     {}", text(&value["help"])),
            false => println!("  Runs from    {}", text(&value["path"])),
        }
        if value["managed"] == false {
            println!("  Built from source, so it switches no versions");
        } else {
            let installed = &value["installed"];
            println!(
                "  Installed    {}  {}",
                text(&installed["version"]),
                text(&installed["path"])
            );
        }
        return;
    }
    if value["pinned"].is_string() {
        println!(
            "Pinned  {}  in {}",
            text(&value["pinned"]),
            text(&value["file"])
        );
    } else if value["unpinned"] == true {
        println!("Unpinned  {}", text(&value["file"]));
    } else if value["unpinned"] == false {
        println!("No version was pinned in {}", text(&value["file"]));
    } else if value["removed"].is_string() {
        println!("Removed  {}", text(&value["removed"]));
        if value["pinnedBy"].is_string() {
            println!("  {} still asks for it", text(&value["pinnedBy"]));
        }
    } else if value["downloaded"] == true {
        println!("Installed  {}", text(&value["version"]));
    } else if value["downloaded"] == false {
        println!("{} is already here", text(&value["version"]));
    } else {
        println!("This computer runs  {}", text(&value["version"]));
    }
    if value["overridden"].is_object() {
        println!("  Here, {} still decides", by(&value["overridden"]));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::HashMap};

    /// Whether this process runs the test `name` and no other, else it starts
    /// one that does and holds it to success. An install writes a program and
    /// runs it, which Linux refuses ("Text file busy") while a child that
    /// another test's thread has just forked still holds the file open.
    fn alone(name: &str) -> bool {
        const ALONE: &str = "KSCRIPT_TEST_ALONE";
        if env::var_os(ALONE).is_some_and(|test| test == name) {
            return true;
        }
        let done = Command::new(env::current_exe().unwrap())
            .args(["--exact", &format!("versions::tests::{name}")])
            .env(ALONE, name)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        assert!(
            done.status.success() && said.contains("1 passed"),
            "{done:?}"
        );
        false
    }

    /// Stands in for the installer of a release.
    fn setup(version: &str) -> Vec<u8> {
        format!(
            "#!/bin/sh\nmkdir \"$2/bin\"\nprintf '{version}\\n' > \"$2/bin/.kscript-install\"\n: > \"$2/bin/kscript\"\n"
        )
        .into_bytes()
    }

    struct Releases(RefCell<HashMap<String, Vec<u8>>>);

    impl Releases {
        fn new() -> Self {
            Self(RefCell::default())
        }

        fn add(&self, version: &str, script: Vec<u8>, sum: Option<&str>) {
            let cpu = if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x64"
            };
            let asset = format!("kscript-setup-{}-{cpu}-dev", env::consts::OS);
            let hash = crate::sha256::digest(&script);
            let sums = format!("{}  {asset}\n", sum.unwrap_or(&hash));
            let base = format!("{DOWNLOADS}{version}/");
            let mut files = self.0.borrow_mut();
            files.insert(format!("{base}SHA256SUMS"), sums.into_bytes());
            files.insert(format!("{base}{asset}"), script);
        }

        fn fetch(&self) -> impl Fn(&str, usize) -> std::result::Result<Vec<u8>, String> {
            |url, size| {
                self.0
                    .borrow()
                    .get(url)
                    .filter(|b| b.len() <= size)
                    .cloned()
                    .ok_or_else(|| "The file is not published".to_owned())
            }
        }
    }

    struct Scratch(Home);

    impl Scratch {
        fn new(label: &str) -> Self {
            let root = env::temp_dir().join(format!("ks-kept-{}-{label}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(Home {
                root,
                installed: "9.0.0".into(),
                kept: false,
            })
        }

        /// Every name below the versions folder.
        fn left(&self) -> Vec<String> {
            let entries = fs::read_dir(self.0.folder()).into_iter().flatten();
            entries
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.root);
        }
    }

    #[test]
    fn a_checked_release_gets_a_folder_of_its_own() {
        if !alone("a_checked_release_gets_a_folder_of_its_own") {
            return;
        }
        let scratch = Scratch::new("good");
        let releases = Releases::new();
        releases.add("1.2.3", setup("1.2.3"), None);
        releases.add("1.3.0-rc.1", setup("1.3.0-rc.1"), None);
        let home = &scratch.0;
        home.install("1.2.3", &releases.fetch()).unwrap();
        home.install("1.3.0-rc.1", &releases.fetch()).unwrap();
        assert!(home.has("1.2.3") && home.has("1.3.0-rc.1"));
        let mut left = scratch.left();
        left.sort();
        assert_eq!(left, ["1.2.3", "1.3.0-rc.1"]);
        // A kept one is not asked for again.
        home.install("1.2.3", &Releases::new().fetch()).unwrap();
        // A candidate counts as a version, and only its own name picks it.
        assert_eq!(home.available(), ["9.0.0", "1.3.0-rc.1", "1.2.3"]);
        let pick = |spec| home.pick(spec, "variable");
        assert_eq!(pick("1.2").as_deref(), Some("1.2.3"));
        assert_eq!(pick("1.3"), None);
        assert_eq!(pick("1.3.0-rc.1").as_deref(), Some("1.3.0-rc.1"));
        assert_eq!(pick("latest").as_deref(), Some("9.0.0"));
    }

    #[test]
    fn a_download_that_fails_a_check_changes_nothing() {
        if !alone("a_download_that_fails_a_check_changes_nothing") {
            return;
        }
        let scratch = Scratch::new("bad");
        let releases = Releases::new();
        let zeros = "0".repeat(64);
        releases.add("1.0.0", setup("1.0.0"), Some(&zeros));
        releases.add("1.0.1", setup("1.0.1"), Some("made-up"));
        releases.add("1.0.2", b"#!/bin/sh\nexit 1\n".to_vec(), None);
        // The installer is of another release than the folder it came from.
        releases.add("1.0.3", setup("2.0.0"), None);
        for (version, reason) in [
            ("1.0.0", "checksum"),
            ("1.0.1", "sums"),
            ("1.0.2", "setup"),
            ("1.0.3", "setup"),
            ("1.0.4", "download"),
        ] {
            let error = scratch.0.install(version, &releases.fetch()).unwrap_err();
            assert_eq!(error["code"], "KS_VERSION_INSTALL", "{version}");
            assert_eq!(error["reason"], reason, "{version}");
            assert_eq!(scratch.left(), Vec::<String>::new(), "{version}");
        }
    }

    /// A release is kept only in real folders, for every use of it.
    #[test]
    fn a_kept_release_is_made_of_real_folders_only() {
        if !alone("a_kept_release_is_made_of_real_folders_only") {
            return;
        }
        let releases = Releases::new();
        releases.add("1.0.0", setup("1.0.0"), None);
        for (label, part) in [("folder", ""), ("release", "1.0.0"), ("bin", "1.0.0/bin")] {
            let scratch = Scratch::new(label);
            let home = &scratch.0;
            home.install("1.0.0", &releases.fetch()).unwrap();
            assert!(home.has("1.0.0"), "{label}");
            let place = home.folder().join(part);
            let place: PathBuf = place.components().collect();
            let moved = home.root.join("elsewhere");
            fs::rename(&place, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, &place).unwrap();
            assert!(!home.has("1.0.0"), "{label}");
            assert_eq!(home.available(), ["9.0.0"], "{label}");
            let error = home.install("1.0.0", &releases.fetch()).unwrap_err();
            assert_eq!(error["code"], "KS_VERSION_INSTALL", "{label}");
            assert!(remove(home, "1.0.0").is_err(), "{label}");
        }
    }

    #[test]
    fn a_folder_that_was_there_before_stays() {
        if !alone("a_folder_that_was_there_before_stays") {
            return;
        }
        let scratch = Scratch::new("occupied");
        let releases = Releases::new();
        releases.add("1.0.0", setup("1.0.0"), None);
        let folder = scratch.0.folder().join("1.0.0");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("mine"), "keep").unwrap();
        let error = scratch.0.install("1.0.0", &releases.fetch()).unwrap_err();
        assert_eq!(error["reason"], "occupied");
        assert_eq!(fs::read_to_string(folder.join("mine")).unwrap(), "keep");
        assert_eq!(scratch.left(), ["1.0.0"]);
    }

    #[test]
    fn a_stopped_install_or_removal_is_cleaned_up_by_the_next() {
        if !alone("a_stopped_install_or_removal_is_cleaned_up_by_the_next") {
            return;
        }
        let scratch = Scratch::new("left");
        let releases = Releases::new();
        releases.add("1.0.0", setup("1.0.0"), None);
        let folder = scratch.0.folder();
        for name in [".0.9.0.7.gone", ".0.9.0.7.tmp", ".0.9.0.8.tmp", "mine.tmp"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        let old = fs::File::open(folder.join(".0.9.0.7.tmp")).unwrap();
        old.set_modified(long_ago).unwrap();
        scratch.0.install("1.0.0", &releases.fetch()).unwrap();
        let mut left = scratch.left();
        left.sort();
        // The young stage may be of a command that still runs.
        assert_eq!(left, [".0.9.0.8.tmp", "1.0.0", "mine.tmp"]);
    }

    #[test]
    fn a_project_chooses_from_the_floor_up() {
        if !alone("a_project_chooses_from_the_floor_up") {
            return;
        }
        let scratch = Scratch::new("floor");
        let releases = Releases::new();
        let home = &scratch.0;
        for version in ["0.22.0", "0.22.1-rc.1", "0.22.1"] {
            releases.add(version, setup(version), None);
            home.install(version, &releases.fetch()).unwrap();
        }
        // The installed one is newer than the floor, and none of these.
        let project = |spec| home.pick(spec, "project");
        for version in ["0.18.0", "0.22.0"] {
            assert!(too_old(version), "{version}");
        }
        assert_eq!(project("0.22.0"), None);
        assert!(too_old("0.21"));
        for version in ["0.22.1-rc.1", "0.22.1"] {
            assert_eq!(project(version).as_deref(), Some(version));
            assert!(!too_old(version), "{version}");
        }
        assert_eq!(project("0.22").as_deref(), Some("0.22.1"));
        // A person still chooses any.
        let person = home.pick("0.22.0", "variable");
        assert_eq!(person.as_deref(), Some("0.22.0"));
    }

    #[test]
    fn an_older_release_in_use_leaves_the_installed_one_as_it_was() {
        if !alone("an_older_release_in_use_leaves_the_installed_one_as_it_was") {
            return;
        }
        use crate::update::Computer;
        let scratch = Scratch::new("older");
        let releases = Releases::new();
        releases.add("8.0.0", setup("8.0.0"), None);
        let home = &scratch.0;
        let bin = home.root.join("bin");
        fs::create_dir(&bin).unwrap();
        let files = ["kscript", ".kscript-install", "kscript-libraries-v1.json"];
        for file in files {
            fs::write(bin.join(file), file).unwrap();
        }
        home.install("8.0.0", &releases.fetch()).unwrap();
        home.choose("8.0.0").unwrap();
        assert_eq!(home.in_use(), "8.0.0");
        home.forget().unwrap();
        assert_eq!(home.in_use(), "9.0.0");
        for file in files {
            assert_eq!(fs::read_to_string(bin.join(file)).unwrap(), file);
        }
        assert_eq!(fs::read_dir(&bin).unwrap().count(), files.len());
    }

    #[test]
    fn a_series_and_latest_take_the_newest_published_release() {
        // The release workflow marks every release a prerelease.
        let item = |tag: &str, draft: bool| json!({"tag_name":tag,"draft":draft,"prerelease":true});
        let list = json!([
            item("v0.66.1", false),
            item("v0.66.2", false),
            item("v0.67.0-rc.1", false),
            item("v0.66.9", true),
            item("v0.65.0", false),
            item("../../x", false),
        ])
        .to_string();
        let fetch = |url: &str, _: usize| {
            let listed = (url == LIST).then(|| list.clone().into_bytes());
            listed.ok_or_else(|| "not the list".to_owned())
        };
        assert_eq!(published("0.66", &fetch).unwrap(), "0.66.2");
        assert_eq!(published("latest", &fetch).unwrap(), "0.66.2");
        // An exact release needs no list.
        assert_eq!(published("0.67.0-rc.1", &fetch).unwrap(), "0.67.0-rc.1");
        let error = published("0.67", &fetch).unwrap_err();
        assert_eq!(error["code"], "KS_VERSION_MISSING");
        let error = published("latest", &|_, _| Err("offline".into())).unwrap_err();
        assert_eq!(error["code"], "KS_VERSION_INSTALL");
    }

    #[test]
    fn only_a_release_or_a_series_names_a_version() {
        for text in ["0.66.0", "0.66", "v1.2.3", "1.0.0-rc.1", "latest"] {
            assert!(spec(text).is_ok(), "{text}");
        }
        for text in [
            "",
            "1",
            "1.2.3.4",
            "01.2.3",
            "1.2.3+build",
            "1.2.3-rc",
            "1.2.3-x.1",
            "1.0-rc.1",
            "../1.2.3",
            "1.2.3/..",
            "https://example.com/1.2.3",
            " 1.2.3",
            ">=1.2.0",
            "1.2.x",
        ] {
            assert_eq!(spec(text).unwrap_err()["code"], "KS_SEMVER", "{text}");
        }
    }
}
