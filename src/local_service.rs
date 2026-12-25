//! `--service local`: the `kscript-services` beside `kscript`, with a store of
//! its own for the project in `.kscript/services`. The program runs from a
//! private copy, because it reads its settings from the file beside it. A
//! project with `kscript/auth` gets accounts too, whose mail goes to nobody:
//! `kscript serve` shows it in the terminal.
use crate::{Result, catalogue, diagnostic, modules};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, ErrorKind, IsTerminal, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

static USED: AtomicBool = AtomicBool::new(false);
const LOCAL: &str = "local";
const FOLDER: [&str; 2] = [".kscript", "services"];
const SETTINGS: &str = "kscript-services.json";
const STORE: &str = "jobs.sqlite";
const AUTH: &str = "kscript/auth";
const ACCOUNTS: &str = "identity.sqlite";
const OUTBOX: &str = "outbox";
/// The site of the mails. `kscript serve` adds the port that it listens on.
const SITE: &str = "http://localhost";
/// No mail of the service is as large.
const MESSAGE: u64 = 64 * 1024;
/// How often the outbox is read.
const POLL: Duration = Duration::from_millis(300);
/// Where the mails of this project wait, once a command has accounts.
static MAIL: OnceLock<PathBuf> = OnceLock::new();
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
    let Some(at) = args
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
    // Whoever chose production gets none, wherever the flag stands. Another
    // environment cannot be talked into it: the shell of a server counts too.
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
        return Ok(());
    } else {
        folder(args)?
    };
    let accounts = accounts(&folder);
    // The store is for one person, and its links open on this computer only.
    if accounts && args.iter().any(|arg| arg == "--listen-public") {
        return Err(refused(
            "Accounts of the local service are for this computer only",
            "Leave out --listen-public, or name a service with settings of its own: --service /path/to/kscript-services.".into(),
        ));
    }
    let program = prepare(&folder, &bytes, accounts)?;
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

/// Whether the project itself uses accounts. A manifest that cannot be read
/// is said by whoever loads the program.
fn accounts(root: &Path) -> bool {
    fs::read(root.join("kscript.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|manifest| manifest["dependencies"].get(AUTH).is_some())
}

/// `kscript serve` listens now. With local accounts it gives the address to
/// show, and shows the mails from here on. A link opens a session, so it goes
/// to a terminal and never to a file or a program that reads this output.
pub(crate) fn listening(address: SocketAddr) -> Option<String> {
    let outbox = MAIL.get().filter(|_| address.ip().is_loopback())?;
    let site = format!("{SITE}:{}", address.port());
    if io::stderr().is_terminal() {
        let site = site.clone();
        let show = move || {
            loop {
                for mail in taken(outbox, &site) {
                    let _ = write!(io::stderr(), "{mail}");
                }
                thread::sleep(POLL);
            }
        };
        let _ = thread::Builder::new().spawn(show);
    } else {
        eprintln!(
            "NOTE  Account mail is shown in a terminal only. It stays in {}/{}/{OUTBOX}",
            FOLDER[0], FOLDER[1]
        );
    }
    Some(site)
}

/// Takes the finished mails out of the outbox, as lines for the terminal.
fn taken(outbox: &Path, site: &str) -> Vec<String> {
    let entries = fs::read_dir(outbox).into_iter().flatten().flatten();
    let shown = entries.filter_map(|entry| {
        let path = entry.path();
        let name = path.file_name()?.to_str()?;
        if !(name.starts_with("ks-")
            && name.ends_with(".json")
            && entry.file_type().ok()?.is_file())
        {
            return None;
        }
        let mut bytes = vec![];
        let file = fs::File::open(&path).ok()?;
        file.take(MESSAGE).read_to_end(&mut bytes).ok()?;
        let mail: Value = serde_json::from_slice(&bytes).ok()?;
        // Of two servers in one project, the one that removes it shows it.
        fs::remove_file(&path).ok()?;
        let plain = |key: &str| -> String {
            let text = mail[key].as_str().unwrap_or_default();
            text.chars().filter(|c| !c.is_control()).collect()
        };
        // The mail about a lost passkey has a second one, which stops it.
        let links: String = [plain("link"), plain("stop")]
            .iter()
            .filter_map(|link| link.strip_prefix(SITE).filter(|page| page.starts_with('/')))
            .map(|page| format!("      {site}{page}\n"))
            .collect();
        Some(format!(
            "MAIL  {}  {}\n{links}",
            plain("address"),
            plain("subject")
        ))
    });
    shown.collect()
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
fn prepare(root: &Path, program: &[u8], accounts: bool) -> Result<PathBuf> {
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
    // SQLite takes no path with this prefix of Windows.
    let inside = |name: &str| -> Result<Value> {
        let path = text(&folder.path.join(name))?;
        Ok(json!(path.trim_start_matches(r"\\?\")))
    };
    let mut settings = json!({ "jobs": inside(STORE)? });
    if accounts {
        folder.has(ACCOUNTS)?;
        let outbox = folder.path.join(OUTBOX);
        directory(&outbox)?;
        if fs::symlink_metadata(&outbox)
            .map(|meta| owner(&meta))
            .map_err(&fail)?
            != user
        {
            return Err(foreign(&outbox));
        }
        private(&outbox, 0o700).map_err(&fail)?;
        settings["identity"] = inside(ACCOUNTS)?;
        settings["recoveryOutbox"] = inside(OUTBOX)?;
        settings["accountMail"] = json!({ "site": SITE, "from": "site@example.test" });
        // Nobody waits a day to try the page for a lost passkey.
        settings["passkeys"] = json!({ "recoveryHours": 0 });
        let _ = MAIL.set(outbox);
    }
    folder.put(SETTINGS, settings.to_string().as_bytes(), 0o600)?;
    let name = format!("kscript-services{}", env::consts::EXE_SUFFIX);
    folder.put(&name, program, 0o700)?;
    if new {
        eprintln!(
            "Made {} for this project in {}/{}",
            if accounts {
                "a queue and accounts"
            } else {
                "a queue"
            },
            FOLDER[0],
            FOLDER[1]
        );
    }
    Ok(folder.path.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_is_shown_once_and_only_as_plain_text() {
        let outbox = env::temp_dir().join(format!("ks-shown-{}", std::process::id()));
        let _ = fs::remove_dir_all(&outbox);
        fs::create_dir(&outbox).unwrap();
        let put = |name: &str, text: &str| fs::write(outbox.join(name), text).unwrap();
        let mail = |link: &str| {
            json!({"address":"a\u{1b}[2J@b.test","subject":"Hi\nthere","link":link,"code":"kept"})
                .to_string()
        };
        put(
            "ks-sign-in-1.json",
            &mail("http://localhost/sign-in?code=x"),
        );
        // Unfinished, being sent, damaged, or of somebody else.
        for name in [
            "ks-sign-in-2.pending",
            "ks-sign-in-3.json.7.claim",
            "other.json",
        ] {
            put(name, &mail("http://localhost/in"));
        }
        put("ks-sign-in-4.json", "{");
        let shown = taken(&outbox, "http://localhost:8080");
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].lines().count(), 2);
        assert!(shown[0].contains(" http://localhost:8080/sign-in?code=x\n"));
        assert!(!shown[0].contains('\u{1b}') && !shown[0].contains("kept"));
        assert!(taken(&outbox, SITE).is_empty());
        assert_eq!(fs::read_dir(&outbox).unwrap().count(), 4);
        // A link that leads somewhere else is not one of this service.
        for link in ["http://localhost.example/x", "https://shop.example/x", ""] {
            put("ks-sign-in-5.json", &mail(link));
            assert_eq!(taken(&outbox, SITE)[0].lines().count(), 1, "{link}");
        }
        let lost = json!({"link":"http://localhost/a?code=x","stop":"http://localhost/b?code=y"});
        put("ks-recover-1.json", &lost.to_string());
        let shown = taken(&outbox, "http://localhost:8080").remove(0);
        assert_eq!(shown.matches("http://localhost:8080/").count(), 2);
        fs::remove_dir_all(&outbox).unwrap();
        assert!(taken(&outbox, SITE).is_empty());
    }
}
