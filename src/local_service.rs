//! `--service local`: the `kscript-services` beside `kscript`, with a store of
//! its own for the project in `.kscript/services`. The program runs from a
//! private copy, because it reads its settings from the file beside it.
use crate::{Result, catalogue, diagnostic, modules};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

static USED: AtomicBool = AtomicBool::new(false);
const LOCAL: &str = "local";
const FOLDER: [&str; 2] = [".kscript", "services"];
const SETTINGS: &str = "kscript-services.json";
const STORE: &str = "jobs.sqlite";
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
pub(crate) fn expand(args: &mut Vec<String>) -> Result<()> {
    // Behind `--` are the words of the script.
    let end = args.iter().position(|arg| arg == "--");
    let Some(at) = args[..end.unwrap_or(args.len())]
        .windows(2)
        .position(|pair| pair == ["--service", LOCAL])
    else {
        return Ok(());
    };
    if args[0] == "build" {
        return Err(refused(
            "A built program has no local service",
            "Start it with --service and the full path of kscript-services on that machine.".into(),
        ));
    }
    // Only a chosen production environment, as for the other tools.
    if modules::environment::asks_production(args) {
        return Err(production());
    }
    USED.store(true, Ordering::Relaxed);
    let bytes = program()?;
    let folder = if args[0] == "test" {
        // Each test file gets data of its own, and nothing of the project's.
        args.insert(at, "--temp-data".into());
        let path = beside()?;
        args[at + 2] = text(&path)?;
        return Ok(());
    } else {
        folder(args)?
    };
    let program = prepare(&folder, &bytes)?;
    args[at + 1] = text(&program)?;
    Ok(())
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

/// Writes what the service needs, and nothing that is there already.
fn prepare(root: &Path, program: &[u8]) -> Result<PathBuf> {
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
    let new = !folder.has(STORE)?;
    folder.put(".gitignore", b"*\n", 0o600)?;
    if new {
        // Two commands may start together. Either file is an empty store.
        match fresh(&folder.path.join(STORE), b"", 0o600) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(fail(e)),
            _ => {}
        }
    }
    for name in [
        STORE,
        "jobs.sqlite-wal",
        "jobs.sqlite-shm",
        "jobs.sqlite-journal",
    ] {
        if folder.has(name)? {
            // SQLite may remove one of the others at any time.
            let done = private(&folder.path.join(name), 0o600);
            if name == STORE {
                done.map_err(&fail)?;
            }
        }
    }
    let store = text(&folder.path.join(STORE))?;
    // SQLite takes no path with this prefix of Windows.
    let store = store.trim_start_matches(r"\\?\");
    let settings = json!({ "jobs": store }).to_string();
    folder.put(SETTINGS, settings.as_bytes(), 0o600)?;
    let name = format!("kscript-services{}", env::consts::EXE_SUFFIX);
    folder.put(&name, program, 0o700)?;
    if new {
        eprintln!(
            "Made a queue for this project in {}/{}",
            FOLDER[0], FOLDER[1]
        );
    }
    Ok(folder.path.join(name))
}
