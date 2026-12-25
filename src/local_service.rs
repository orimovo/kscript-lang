//! `--service local`: the `kscript-services` beside `kscript`, with a store of
//! its own for the project in `.kscript/services`. The program runs from a
//! private copy, because it reads its settings from the file beside it.
use crate::{Result, catalogue, diagnostic, modules};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) type Migration = Box<dyn Fn() -> Result<()>>;

static USED: AtomicBool = AtomicBool::new(false);
const LOCAL: &str = "local";
const FOLDER: [&str; 2] = [".kscript", "services"];
const SETTINGS: &str = "kscript-services.json";
/// The stores of the service, each in a file of its own. The first one is for
/// every project, the others for a project with this package.
const STORES: [(&str, &str); 3] = [
    ("jobs", ""),
    ("database", "kscript/sql"),
    ("shared", "kscript/shared"),
];
/// Only the owner can open this file, so what it names can be a secret.
const VALUES: &str = ".env";
/// As the reader of these files has it.
const LARGEST: u64 = 64 * 1024;
const RELEASES: &str = "https://github.com/orimovo/kscript-libraries/releases";
/// No provider is as large. One that is, is not read.
const MOST: u64 = 128 * 1024 * 1024;

fn refused(message: &str, help: String) -> Value {
    let mut error = diagnostic("KS_LOCAL_SERVICE", message);
    error["help"] = json!(help);
    error
}

fn io(folder: &Path) -> impl Fn(std::io::Error) -> Value {
    move |_| {
        refused(
            "Cannot write the local service of this project",
            format!(
                "Check that you may write to {}, and stop the programs that use it.",
                folder.display()
            ),
        )
    }
}

/// The name of the program for this machine in a library release.
fn asset() -> String {
    let cpu = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    let (system, end) = (env::consts::OS, env::consts::EXE_SUFFIX);
    format!("kscript-services-{system}-{cpu}{end}")
}

fn production() -> Value {
    refused(
        "The local service is for development",
        r#"Put kscript-services in a private folder with a kscript-services.json beside it, such as {"jobs":"/srv/app/data/jobs.sqlite"}. Then use --service /srv/app/bin/kscript-services."#.into(),
    )
}

/// Refuses to go on in production, which a `.env` file can choose as well.
pub(crate) fn check() -> Result<()> {
    match USED.load(Ordering::Relaxed) && modules::environment::production() {
        true => Err(production()),
        false => Ok(()),
    }
}

/// Puts the program that starts in the place of `--service local`.
/// The migrations that wait are for the caller, because the database may be
/// one of the services that it starts first.
pub(crate) fn expand(args: &mut Vec<String>) -> Result<Option<Migration>> {
    let Some(at) = args
        .windows(2)
        .position(|pair| pair == ["--service", LOCAL])
    else {
        return Ok(None);
    };
    if args[0] == "build" {
        return Err(refused(
            "A built program has no local service",
            "Start it with --service and the full path of kscript-services on that machine.".into(),
        ));
    }
    // Only a chosen production environment, as for the other tools.
    if modules::environment::heads_for_production(args)? {
        return Err(production());
    }
    USED.store(true, Ordering::Relaxed);
    let bytes = program()?;
    let folder = if args[0] == "test" {
        // Each test file gets data of its own, and nothing of the project's.
        args.insert(at, "--temp-data".into());
        let path = beside()?;
        args[at + 2] = text(&path)?;
        return Ok(None);
    } else {
        folder(args)?
    };
    let packages = packages(&folder)?;
    let program = text(&prepare(&folder, &packages, &bytes)?)?;
    let waits = args[0] == "serve" && packages.contains_key("kscript/database");
    args[at + 1] = program.clone();
    Ok(waits.then(|| Box::new(move || migrate(&folder, &program)) as Migration))
}

/// The packages that the project names.
fn packages(root: &Path) -> Result<Map<String, Value>> {
    if !modules::has_manifest(root)? {
        return Ok(Map::new());
    }
    let bad = |_| diagnostic("KS_MANIFEST", "Cannot read kscript.json");
    let text = fs::read(root.join("kscript.json")).map_err(bad)?;
    let mut manifest: Value = serde_json::from_slice(&text)
        .map_err(|_| diagnostic("KS_MANIFEST", "Cannot read kscript.json"))?;
    Ok(match manifest["dependencies"].take() {
        Value::Object(packages) => packages,
        _ => Map::new(),
    })
}

/// Runs the migrations that wait, before the program listens. The command of
/// the library does it, with the rights and the lock that it always has.
fn migrate(root: &Path, program: &str) -> Result<()> {
    let folder = root.join("database/migrations");
    let is_source = |entry: std::io::Result<fs::DirEntry>| {
        entry.is_ok_and(|e| e.path().extension().is_some_and(|end| end == "kscript"))
    };
    if !fs::read_dir(folder).is_ok_and(|mut files| files.any(is_source)) {
        return Ok(());
    }
    let failed = |help: String| refused("The program did not start: a migration failed", help);
    let output = env::current_exe()
        .and_then(|exe| {
            std::process::Command::new(exe)
                .current_dir(root)
                .args(["db", "migrate", "--service", program, "--json"])
                // Its tables are the same in each environment, and it knows
                // no name that only the project has.
                .env_remove("KSCRIPT_ENV")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::inherit())
                .output()
        })
        .map_err(|_| failed("Run kscript db migrate --service local".into()))?;
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    if let Some(problem) = answer["diagnostics"].get(0) {
        let mut error = problem.clone();
        let text = problem["message"].as_str().unwrap_or_default();
        // A lock that is old, for example, needs its own help.
        if problem["help"].is_null() || problem["code"] == "KS_THROW" {
            error = failed(text.to_owned());
        }
        return Err(error);
    }
    let text = answer["result"]["text"].as_str().unwrap_or_default();
    if !output.status.success() {
        return Err(failed(text.to_owned()));
    }
    for line in text.lines().filter(|line| line.starts_with("Ran ")) {
        eprintln!("{}", crate::terminal::clean(line));
    }
    Ok(())
}

/// Reads a file once: what was checked and what is used are the same file,
/// also when somebody exchanges it meanwhile.
fn once(path: &Path) -> std::io::Result<Option<(fs::Metadata, String)>> {
    let named = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        named => named?,
    };
    let odd = || std::io::Error::from(ErrorKind::InvalidData);
    if !named.is_file() || named.len() > LARGEST {
        return Err(odd());
    }
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (meta.dev(), meta.ino()) != (named.dev(), named.ino()) {
            return Err(odd());
        }
    }
    let mut text = String::new();
    file.take(LARGEST + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LARGEST {
        return Err(odd());
    }
    Ok(Some((meta, text)))
}

/// The PostgreSQL database that `.env` names, on this machine only. The file
/// has to be private, as no copy from somebody else's repository is.
fn chosen(root: &Path, user: u32) -> Result<Option<String>> {
    let wrong = |help: &str| refused("Cannot use DATABASE_URL of .env", help.into());
    let read = once(&root.join(VALUES)).map_err(|_| {
        wrong("The file .env must be a plain text file of at most 64 KiB, not a link.")
    })?;
    let Some((meta, text)) = read else {
        return Ok(None);
    };
    // The one reader of these files, so a program and its service agree.
    let (mut values, broken) = modules::environment::parse(&text, &Default::default());
    let ours = |name: &str| ["DATABASE_URL", "DATABASE_PASSWORD"].contains(&name);
    if broken.iter().any(|(name, _)| ours(name)) {
        return Err(refused(
            "Cannot read DATABASE_URL of .env",
            "Write it on one line, with quotes around a value that has spaces.".into(),
        ));
    }
    let Some(url) = values.remove("DATABASE_URL").filter(|url| !url.is_empty()) else {
        return Ok(None);
    };
    #[cfg(unix)]
    let open = std::os::unix::fs::MetadataExt::mode(&meta) & 0o077 != 0;
    #[cfg(not(unix))]
    let open = true;
    if open || owner(&meta) != user || !single(&meta) {
        return Err(wrong(if cfg!(unix) {
            "Others can read the file. Run chmod 600 .env, after you have read which database it names."
        } else {
            "Name a kscript-services with a configuration of your own: --service FILE"
        }));
    }
    let form = "Write postgresql://USER@127.0.0.1:5432/NAME?sslmode=disable, and the password as DATABASE_PASSWORD.";
    let rest = url
        .strip_prefix("postgresql://")
        .ok_or_else(|| wrong(form))?;
    let (who, place) = rest.split_once('@').ok_or_else(|| wrong(form))?;
    let (at, options) = place.split_once('?').unwrap_or((place, ""));
    let host = at.split('/').next().unwrap_or_default();
    // Another option can name a second host, or a password that is shown.
    let known = |option: &str| {
        let name = option.split('=').next().unwrap_or_default();
        ["", "sslmode", "connect_timeout", "application_name"].contains(&name)
    };
    if place.contains(['@', '#'])
        || !options.split('&').all(known)
        || !host
            .parse::<std::net::SocketAddr>()
            .is_ok_and(|a| a.ip().is_loopback())
    {
        return Err(wrong(form));
    }
    let Some(password) = values.remove("DATABASE_PASSWORD").filter(|p| !p.is_empty()) else {
        return Ok(Some(url));
    };
    if who.contains(':') {
        return Err(wrong(form));
    }
    let mut written = String::new();
    for byte in password.bytes() {
        if byte.is_ascii_alphanumeric() {
            written.push(byte.into());
        } else {
            written.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(Some(format!("postgresql://{who}:{written}@{place}")))
}

fn text(path: &Path) -> Result<String> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        refused(
            "The path of the local service is not text",
            "Use a folder whose name is UTF-8.".into(),
        )
    })
}

fn beside() -> Result<PathBuf> {
    let name = format!("kscript-services{}", env::consts::EXE_SUFFIX);
    let path = env::current_exe().map(|exe| exe.with_file_name(name));
    path.map_err(|_| diagnostic("KS_LOCAL_SERVICE", "Cannot find the folder of kscript"))
}

/// The program that came with this catalogue, and never one from the project,
/// from `PATH` or from the network.
fn program() -> Result<Vec<u8>> {
    let path = beside()?;
    let get = |tag: Option<&str>| {
        let from = tag.map_or(RELEASES.into(), |tag| format!("{RELEASES}/tag/{tag}"));
        format!(
            "Download {} from {from} and save it as {}. Or name one that you have: --service /path/to/kscript-services.",
            asset(),
            path.display()
        )
    };
    let there = fs::symlink_metadata(&path);
    if !there.is_ok_and(|meta| meta.is_file() && meta.len() <= MOST) {
        let catalogue = catalogue::Catalogue::load().ok();
        let tag = catalogue.as_ref().and_then(|c| c.signed());
        return Err(refused(
            "There is no kscript-services beside kscript",
            get(tag),
        ));
    }
    let (tag, wanted) = catalogue::listed(&asset())?;
    let bytes = fs::read(&path).map_err(|_| diagnostic("KS_IO", "Cannot read kscript-services"))?;
    if wanted.as_deref() != Some(format!("{:x}", Sha256::digest(&bytes)).as_str()) {
        return Err(refused(
            "The kscript-services beside kscript is not the one of this release",
            get(tag.as_deref()),
        ));
    }
    Ok(bytes)
}

/// The project whose program a command runs.
fn folder(args: &[String]) -> Result<PathBuf> {
    let missing = |_| diagnostic("KS_INPUT", "Cannot read the project folder");
    let dir = match args {
        [action, file, ..] if matches!(action.as_str(), "run" | "serve") => Some(file),
        [file, ..] if file.ends_with(".kscript") => Some(file),
        _ => None,
    };
    let dir = match dir {
        Some(file) => {
            let dir = Path::new(file).parent();
            dir.filter(|dir| !dir.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
        }
        None => Path::new("."),
    };
    let dir = dir.canonicalize().map_err(missing)?;
    let root = modules::project_root(&dir)?.unwrap_or(&dir).to_owned();
    // Whoever may change every file could change the program too.
    let edit = args.windows(2).find(|pair| pair[0] == "--edit");
    if let Some(edit) = edit.and_then(|pair| Path::new(&pair[1]).canonicalize().ok())
        && root.join(FOLDER[0]).join(FOLDER[1]).starts_with(edit)
    {
        return Err(refused(
            "--edit covers the folder of the local service",
            "Give --edit the folder that the program changes, such as --edit data.".into(),
        ));
    }
    Ok(root)
}

/// Who owns a file, where the system says so.
#[cfg(unix)]
fn owner(meta: &fs::Metadata) -> u32 {
    std::os::unix::fs::MetadataExt::uid(meta)
}
#[cfg(not(unix))]
fn owner(_: &fs::Metadata) -> u32 {
    0
}

#[cfg(unix)]
fn single(meta: &fs::Metadata) -> bool {
    std::os::unix::fs::MetadataExt::nlink(meta) == 1
}
#[cfg(not(unix))]
fn single(_: &fs::Metadata) -> bool {
    true
}

#[cfg(unix)]
fn private(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if fs::symlink_metadata(path)?.permissions().mode() & 0o777 == mode {
        return Ok(());
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}
#[cfg(not(unix))]
fn private(_: &Path, _: u32) -> std::io::Result<()> {
    Ok(())
}

fn foreign(path: &Path) -> Value {
    refused(
        "The local service needs files of its own",
        format!(
            "{} is a link, or belongs to somebody else. Remove it and run the command again.",
            path.display()
        ),
    )
}

/// A folder that is there, or a new one that only its owner can open.
fn directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    let made =
        std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(path);
    #[cfg(not(unix))]
    let made = fs::create_dir(path);
    match made {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(io(path)(e)),
        _ => {}
    }
    let meta = fs::symlink_metadata(path).map_err(io(path))?;
    if meta.is_dir() {
        Ok(())
    } else {
        Err(foreign(path))
    }
}

/// A new file with these bytes, which nobody else can open.
fn fresh(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    #[cfg(not(unix))]
    let _ = mode;
    options.open(path)?.write_all(bytes)
}

struct Folder {
    path: PathBuf,
    user: u32,
}

impl Folder {
    /// Whether a file is there. A link, or one of somebody else, is refused.
    fn has(&self, name: &str) -> Result<bool> {
        let path = self.path.join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io(&self.path)(e)),
            Ok(meta) if meta.is_file() && single(&meta) && owner(&meta) == self.user => Ok(true),
            Ok(_) => Err(foreign(&path)),
        }
    }

    /// Makes a file hold these bytes. Another command may do the same now.
    fn put(&self, name: &str, bytes: &[u8], mode: u32) -> Result<()> {
        let path = self.path.join(name);
        let fail = io(&self.path);
        if self.has(name)? && fs::read(&path).is_ok_and(|there| there == bytes) {
            return private(&path, mode).map_err(fail);
        }
        let temp = self.path.join(format!(".{name}-{}", std::process::id()));
        let _ = fs::remove_file(&temp);
        let made = fresh(&temp, bytes, mode).and_then(|()| fs::rename(&temp, &path));
        if made.is_err() {
            let _ = fs::remove_file(&temp);
        }
        made.map_err(fail)
    }
}

impl Folder {
    /// The file of a store, and whether it is new. Only its owner can open it.
    fn store(&self, name: &str) -> Result<(bool, String)> {
        let file = format!("{name}.sqlite");
        let fail = io(&self.path);
        let new = !self.has(&file)?;
        if new {
            // Two commands may start together. Either file is an empty store.
            match fresh(&self.path.join(&file), b"", 0o600) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(fail(e)),
                _ => {}
            }
        }
        for end in ["", "-wal", "-shm", "-journal"] {
            let part = format!("{file}{end}");
            if self.has(&part)? {
                // SQLite may remove one of the others at any time.
                let done = private(&self.path.join(&part), 0o600);
                if end.is_empty() {
                    done.map_err(&fail)?;
                }
            }
        }
        let path = text(&self.path.join(&file))?;
        // SQLite takes no path with this prefix of Windows.
        Ok((new, path.trim_start_matches(r"\\?\").to_owned()))
    }
}

/// Writes what the service needs, and nothing that is there already.
fn prepare(root: &Path, packages: &Map<String, Value>, program: &[u8]) -> Result<PathBuf> {
    let outer = root.join(FOLDER[0]);
    let path = outer.join(FOLDER[1]);
    directory(&outer)?;
    directory(&path)?;
    let fail = io(&path);
    // A file made now belongs to whoever runs this.
    let probe = path.join(format!(".probe-{}", std::process::id()));
    let _ = fs::remove_file(&probe);
    fresh(&probe, b"", 0o600).map_err(&fail)?;
    let user = fs::symlink_metadata(&probe).map(|meta| owner(&meta));
    let _ = fs::remove_file(&probe);
    let user = user.map_err(&fail)?;
    for dir in [&outer, &path] {
        let meta = fs::symlink_metadata(dir).map_err(&fail)?;
        if !meta.is_dir() || owner(&meta) != user {
            return Err(foreign(dir));
        }
    }
    private(&path, 0o700).map_err(&fail)?;
    let folder = Folder {
        path: path.clone(),
        user,
    };
    folder.put(".gitignore", b"*\n", 0o600)?;
    let mut settings = Map::new();
    let mut made = Vec::new();
    let mut named = None;
    for (name, package) in STORES {
        if !package.is_empty() && !packages.contains_key(package) {
            continue;
        }
        let server = if name == "database" {
            chosen(root, user)?
        } else {
            None
        };
        if let Some(url) = server {
            // The host and the name of the database, and nothing else.
            let place = url.split_once('@').map(|(_, place)| place);
            named = place.and_then(|place| place.split('?').next().map(crate::terminal::clean));
            settings.insert(name.into(), json!(url));
            continue;
        }
        let (new, store) = folder.store(name)?;
        if new {
            made.push(name);
        }
        let store = if name == "shared" {
            json!({ "path": store })
        } else {
            json!(store)
        };
        settings.insert(name.into(), store);
    }
    let settings = Value::Object(settings).to_string();
    if let Some(place) = named
        && !fs::read(folder.path.join(SETTINGS)).is_ok_and(|old| old == settings.as_bytes())
    {
        eprintln!("The local service uses the database that .env names: {place}");
    }
    folder.put(SETTINGS, settings.as_bytes(), 0o600)?;
    let name = format!("kscript-services{}", env::consts::EXE_SUFFIX);
    folder.put(&name, program, 0o700)?;
    if !made.is_empty() {
        eprintln!(
            "Made local data for this project in {}/{}: {}",
            FOLDER[0],
            FOLDER[1],
            made.join(", ")
        );
    }
    Ok(folder.path.join(name))
}
