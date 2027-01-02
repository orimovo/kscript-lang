//! `--service local`: the `kscript-services` beside `kscript`, with stores of
//! its own for the project in `.kscript/services`. The program runs from a
//! private copy, because it reads its settings from the file beside it. A
//! project with `kscript/auth` gets accounts too, whose mail goes to nobody:
//! `kscript serve` shows it in the terminal.
use crate::{Result, catalogue, diagnostic, modules};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, ErrorKind, IsTerminal, Read, Write},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Takes the ports of the services that this command started.
pub(crate) type Migration = Box<dyn Fn(&[u16]) -> Result<()>>;
/// Takes the operator's mark from `db migrate`. `serve` sets it for a database
/// that it did not start, and a person may set it too. It can only take away.
pub(crate) const NO_OPERATOR: &str = "KSCRIPT_NO_OPERATOR_MARK";

/// Whether `serve` runs the migrations as the operator: only on a database that
/// it made or started itself. `server` is the one that `.env` names, and
/// `started` has the ports of the services that this command started.
fn own_database(server: Option<SocketAddr>, started: &[u16]) -> bool {
    server.is_none_or(|at| at.ip() == Ipv4Addr::LOCALHOST && started.contains(&at.port()))
}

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
/// Names of files here that a queue may not take.
const TAKEN: [&str; 3] = ["database", "shared", "identity"];
/// As the reader of these files has it.
const LARGEST: u64 = 64 * 1024;
const AUTH: &str = "kscript/auth";
/// The packages that call the `crypto` of the service.
const HASHES: [&str; 2] = ["kscript/crypto", "kscript/orm"];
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
pub(crate) fn asset() -> String {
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

/// The variable that asks for `--migrate`, for a server whose command is
/// fixed. Only the process has it: no `.env` file and no project can set it.
const SERVE_MIGRATE: &str = "KSCRIPT_SERVE_MIGRATE";
/// The options of a `serve` that its migration gets too.
const SHARED: [&str; 4] = ["--service", "--read-env", "--connect", "--memory"];
/// What `db migrate` gets, once somebody asked for it.
static ASKED: OnceLock<Vec<String>> = OnceLock::new();

/// Whether this `serve` was asked to run the migrations that wait. Takes
/// `--migrate` out of the arguments. Off unless the flag or the variable says
/// otherwise.
pub(crate) fn migrate_flag(args: &mut Vec<String>) -> Result<bool> {
    if args.first().is_none_or(|action| action != "serve") {
        return Ok(false);
    }
    let usage = |message: &str| diagnostic("KS_USAGE", message);
    let before = args.len();
    args.retain(|arg| arg != "--migrate");
    let flag = args.len() < before;
    let variable = match env::var_os(SERVE_MIGRATE) {
        None => false,
        Some(value) => match value.to_str() {
            Some("1") => true,
            Some("" | "0") => false,
            _ => return Err(usage("KSCRIPT_SERVE_MIGRATE is 1 or 0")),
        },
    };
    Ok(flag || variable)
}

/// Keeps what the migration of this `serve` needs. It runs once the program
/// and its lock are checked, and before anything listens. `--service local`
/// migrates by its own rules, so this is for a service that the person names.
pub(crate) fn ask_to_migrate(args: &[String]) -> Result<()> {
    let mut options = Vec::new();
    for pair in args.windows(2) {
        if !SHARED.contains(&pair[0].as_str()) {
            continue;
        }
        let mut value = pair[1].clone();
        if pair[0] == "--service" {
            // `NAME=FILE` is the program of a library, such as a window.
            if value.contains('=') {
                continue;
            }
            // The migration runs in the folder of the project.
            let full = std::path::absolute(&value);
            value = text(&full.map_err(|_| diagnostic("KS_INPUT", "Cannot find --service"))?)?;
        }
        options.extend([pair[0].clone(), value]);
    }
    if !options.iter().any(|option| option == "--service") {
        return Err(refused(
            "--migrate needs the service that has the database",
            "Add --service FILE, the path of kscript-services.".into(),
        ));
    }
    // A server has its database where it has it. Who asked for the migrations
    // by name has said yes to one on another machine.
    options.push("--production".into());
    let _ = ASKED.set(options);
    Ok(())
}

/// Set for the migration of a `serve` in production, whose lock is not that of
/// development. The command itself stays one that production refuses.
pub(crate) const PRODUCTION_LOCK: &str = "KSCRIPT_SERVE_PRODUCTION_LOCK";

/// The migrations that `serve --migrate` asked for, in the project at `root`.
pub(crate) fn migrate_as_asked(root: &Path, locked: bool, dev: bool) -> Result<()> {
    let Some(options) = ASKED.get() else {
        return Ok(());
    };
    let mut options = options.clone();
    if locked {
        options.push("--locked".to_owned());
    }
    if !packages(root)?.contains_key("kscript/database") {
        return Err(refused(
            "--migrate needs kscript/database",
            "Add it with kscript lib add kscript/database, or leave out --migrate.".into(),
        ));
    }
    let help = "Run kscript db migrate --service FILE to see what waits.";
    migrate_with(root, &options, true, dev, help)
}

/// Puts the program that starts in the place of `--service local`.
/// The migrations that wait are for the caller, because the database may be
/// one of the services that it starts first.
pub(crate) fn expand(args: &mut Vec<String>) -> Result<Option<Migration>> {
    let Some(at) = args
        .windows(2)
        .position(|pair| pair == ["--service", LOCAL])
    else {
        note_unused(args);
        return Ok(None);
    };
    if args[0] == "build" {
        return Err(refused(
            "A built program has no local service",
            "Start it with --service and the full path of kscript-services on that machine.".into(),
        ));
    }
    // `kscript queue` refuses it, so nothing is prepared first.
    if args[0] == "queue" && args.iter().any(|arg| arg == "--env") {
        return Err(refused(
            "kscript queue takes no --env",
            "Set KSCRIPT_ENV to the name of the environment.".into(),
        ));
    }
    // Whoever chose production gets none, wherever the flag stands. Another
    // environment cannot be talked into it: the shell of a server counts too.
    if modules::environment::heads_for_production(args)? {
        return Err(production());
    }
    USED.store(true, Ordering::Relaxed);
    let (bytes, fetched) = program()?;
    let folder = if args[0] == "test" {
        // Each test file gets data of its own, and nothing of the project's.
        args.insert(at, "--temp-data".into());
        // The installed program is the one beside kscript. A fetched one is
        // never run from where it is kept: a private copy of the checked
        // bytes, outside the project.
        args[at + 2] = if fetched {
            text(&test_copy(&bytes)?)?
        } else {
            text(&beside()?)?
        };
        return Ok(None);
    } else {
        folder(args)?
    };
    let queue = queue(&folder, args)?;
    let packages = packages(&folder)?;
    // The store is for one person, and its links open on this computer only.
    if packages.contains_key(AUTH) && args.iter().any(|arg| arg == "--listen-public") {
        return Err(refused(
            "Accounts of the local service are for this computer only",
            "Leave out --listen-public, or name a service with settings of its own: --service /path/to/kscript-services.".into(),
        ));
    }
    let (program, server) = prepare(&folder, &packages, &bytes, queue.as_deref())?;
    let program = text(&program)?;
    let waits = args[0] == "serve" && packages.contains_key("kscript/database");
    args[at + 1] = program.clone();
    Ok(waits.then(|| {
        Box::new(move |started: &[u16]| migrate(&folder, &program, own_database(server, started)))
            as Migration
    }))
}

/// The queue file that `config({jobs: "NAME"})` of the environment names. A
/// name only: no path and no address, so it stays in the folder of the project.
fn queue(root: &Path, args: &[String]) -> Result<Option<String>> {
    let config = modules::commands::launch_config(root, args)?;
    let Some(named) = config.as_ref().and_then(|values| values.get("jobs")) else {
        return Ok(None);
    };
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    named
        .as_str()
        .filter(|name| (1..=40).contains(&name.len()) && name.bytes().all(plain))
        // The service keeps files of its own beside these, under its name.
        .filter(|name| !TAKEN.contains(name) && !name.starts_with("kscript-services"))
        .map(|name| Some(name.to_owned()))
        .ok_or_else(|| {
            refused(
                "config({jobs: ..}) takes the name of a queue for the local service",
                "Write a name of small letters, digits and hyphens, such as \"mail\". database, shared and identity are taken. For another store, run a kscript-services with settings of your own: --service FILE".into(),
            )
        })
}

/// Says so when an environment names a queue and `--service` names a service
/// with settings of its own. It never stops the command.
fn note_unused(args: &[String]) {
    let Some(pair) = args.windows(2).find(|pair| pair[0] == "--service") else {
        return;
    };
    // A round of `schedule` and a process of `--workers` would say it again.
    let again = [crate::schedule::ROUND, crate::worker::HELPER];
    if again.iter().any(|name| std::env::var_os(name).is_some()) {
        return;
    }
    // `--workers` and `schedule` start the program that was put here.
    let ours = Path::new(&pair[1])
        .components()
        .any(|part| part.as_os_str() == FOLDER[0]);
    if ours
        || pair[1].contains('=')
        || args[0] == "test"
        || !matches!(modules::environment::heads_for_production(args), Ok(false))
    {
        return;
    }
    let config = folder(args).and_then(|root| modules::commands::launch_config(&root, args));
    if config.is_ok_and(|found| found.is_some_and(|values| values.get("jobs").is_some())) {
        crate::runtime::report(format_args!(
            "config({{jobs: ..}}) is not used: --service names a service with settings of its own"
        ));
    }
}

/// The packages that the project names.
fn packages(root: &Path) -> Result<Map<String, Value>> {
    if !modules::has_manifest(root)? {
        return Ok(Map::new());
    }
    let bad = |_| diagnostic("KS_MANIFEST", "Cannot read kscript.json");
    let text = fs::read_to_string(root.join("kscript.json")).map_err(bad)?;
    let mut manifest: Value = serde_json::from_str(&crate::jsonc::plain(text))
        .map_err(|_| diagnostic("KS_MANIFEST", "Cannot read kscript.json"))?;
    Ok(match manifest["dependencies"].take() {
        Value::Object(packages) => packages,
        _ => Map::new(),
    })
}

/// Takes the operator's mark from `command` unless `operator`. It never gives
/// one back: what the person's shell takes away stays away.
fn withhold(command: &mut std::process::Command, operator: bool) {
    if !operator {
        command.env(NO_OPERATOR, "1");
    }
}

/// Runs the migrations that wait, before the program listens. The command of
/// the library does it, with the rights and the lock that it always has.
fn migrate(root: &Path, program: &str, operator: bool) -> Result<()> {
    let options = ["--service".to_owned(), program.to_owned()];
    let help = "Run kscript db migrate --service local";
    migrate_with(root, &options, operator, true, help)
}

fn migrate_with(
    root: &Path,
    options: &[String],
    operator: bool,
    dev: bool,
    help: &str,
) -> Result<()> {
    let folder = root.join("database/migrations");
    let is_source = |entry: std::io::Result<fs::DirEntry>| {
        entry.is_ok_and(|e| e.path().extension().is_some_and(|end| end == "kscript"))
    };
    if !fs::read_dir(folder).is_ok_and(|mut files| files.any(is_source)) {
        return Ok(());
    }
    let failed = |help: String| refused("The program did not start: a migration failed", help);
    let output = crate::this_program(false)
        .and_then(|mut command| {
            withhold(&mut command, operator);
            command.env_remove(PRODUCTION_LOCK);
            if !dev {
                command.env(PRODUCTION_LOCK, "1");
            }
            command
                .current_dir(root)
                .args(["db", "migrate"])
                .args(options)
                .arg("--json")
                .env_remove(SERVE_MIGRATE)
                // Its tables are the same in each environment, and it knows
                // no name that only the project has.
                .env_remove("KSCRIPT_ENV")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::inherit())
                .output()
        })
        .map_err(|_| failed(help.into()))?;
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

/// The database server that `.env` names, on this machine only. The file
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
    let form = "Write postgresql://USER@127.0.0.1:5432/NAME?sslmode=disable, or mysql:// or mariadb://USER@127.0.0.1:3306/NAME, and the password as DATABASE_PASSWORD.";
    let (scheme, rest) = url.split_once("://").ok_or_else(|| wrong(form))?;
    let postgres = scheme == "postgresql";
    if !postgres && scheme != "mysql" && scheme != "mariadb" {
        return Err(wrong(form));
    }
    let (who, place) = rest.split_once('@').ok_or_else(|| wrong(form))?;
    let (at, options) = place.split_once('?').unwrap_or((place, ""));
    let host = at.split('/').next().unwrap_or_default();
    // Another option can name a second host, or a password that is shown.
    let known = |option: &str| {
        let name = option.split('=').next().unwrap_or_default();
        ["", "sslmode", "connect_timeout", "application_name"].contains(&name)
    };
    if place.contains(['@', '#'])
        // MySQL and MariaDB take no option at all.
        || !postgres && place.contains('?')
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
    Ok(Some(format!("{scheme}://{who}:{written}@{place}")))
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

/// A copy of a fetched program for the test files, in a new folder of its
/// owner alone, with no settings and no data. It goes when the command ends.
fn test_copy(bytes: &[u8]) -> Result<PathBuf> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let folder = env::temp_dir().join(format!(
        "kscript-services-test-{}-{:x}",
        std::process::id(),
        since.map_or(0, |since| since.as_nanos())
    ));
    let fail = io(&folder);
    let builder = fs::DirBuilder::new();
    // Elsewhere the temporary folder is already each person's own.
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
    };
    // Fails where something is there already, so it is nobody else's.
    builder.create(&folder).map_err(&fail)?;
    crate::runtime::scratch(folder.clone());
    // `--service` takes a full path, and TMPDIR need not be one.
    let folder = folder.canonicalize().map_err(&fail)?;
    let path = folder.join(format!("kscript-services{}", env::consts::EXE_SUFFIX));
    fresh(&path, bytes, 0o700).map_err(&fail)?;
    startable(&path)?;
    Ok(path)
}

/// Says so where the system will not start the copy, as from a folder that is
/// mounted `noexec`: the tests would only say that a call failed. It is started
/// without input and stopped at once. Any other failure shows at the first call.
fn startable(path: &Path) -> Result<()> {
    let mut command = std::process::Command::new(path);
    command
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.spawn() {
        Ok(mut child) => {
            let _ = child.kill();
            let _ = child.wait();
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            let name = if cfg!(windows) { "TEMP" } else { "TMPDIR" };
            Err(refused(
                "Cannot start kscript-services from the temporary folder",
                format!(
                    "Set {name} to a folder that programs may be started from, and run the tests again."
                ),
            ))
        }
        Err(_) => Ok(()),
    }
}

/// The checked bytes of the program of this catalogue, or of a newer release
/// that `kscript update` brought, and whether they are the latter. Never one
/// from the project or from `PATH`, and nothing is downloaded here.
fn program() -> Result<(Vec<u8>, bool)> {
    Ok(match fetched()? {
        Some(bytes) => (bytes, true),
        None => (installed_program()?, false),
    })
}

/// The program that `kscript update` added to a newer release than the
/// installed one. A release that lacks it says so; a program that is not what
/// its index names is an error.
fn fetched() -> Result<Option<Vec<u8>>> {
    let choice = crate::newest::program_release(&asset())?;
    let release = choice.release;
    if let Some(tag) = choice.missing {
        let used = match &release {
            Some(release) => Some(release.tag().to_owned()),
            None => beside()?.is_file().then(|| "the installed one".to_owned()),
        };
        if let Some(used) = used {
            eprintln!(
                "kscript-services of {tag} is not here, so that of {used} is used: run kscript update"
            );
        }
    }
    match release {
        Some(release) => release.program(&asset()),
        None => Ok(None),
    }
}

fn installed_program() -> Result<Vec<u8>> {
    let path = beside()?;
    let get = |tag: Option<&str>| {
        let from = tag.map_or(RELEASES.into(), |tag| format!("{RELEASES}/tag/{tag}"));
        format!(
            "Run the KScript installer again. Or download {} from {from} and save it as {}. Or name one that you have: --service /path/to/kscript-services.",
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
    let mut edits = args.windows(2).filter(|pair| pair[0] == "--edit");
    let holds = |pair: &[String]| {
        let dir = crate::system::flag_folder(&pair[1]);
        dir.is_some_and(|dir| root.join(FOLDER[0]).join(FOLDER[1]).starts_with(dir))
    };
    if edits.any(holds) {
        return Err(refused(
            "--edit covers the folder of the local service",
            "Give --edit the folder that the program changes, such as --edit data.".into(),
        ));
    }
    Ok(root)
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
        Ok((new, crate::system::without_long_prefix(&path)))
    }
}

/// A folder `.kscript/name` of the project that only its owner can open.
fn own_folder(root: &Path, name: &str) -> Result<Folder> {
    let outer = root.join(FOLDER[0]);
    let path = outer.join(name);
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
    drop(fail);
    Ok(Folder { path, user })
}

const CONNECT: &str = "--connect-host";
/// The most hosts of one run.
const MOST_HOSTS: usize = 32;

/// The `https` origin of a `--connect-host` value, `HOST` or `HOST:PORT`.
fn origin(value: &str) -> Option<String> {
    let (host, port) = match value.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (value, None),
    };
    let plain = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.');
    let port = port.is_none_or(|port| {
        port.parse::<u16>()
            .is_ok_and(|n| n > 0 && n.to_string() == port)
    });
    (!host.is_empty() && host.len() <= 253 && host.bytes().all(plain) && port)
        .then(|| format!("https://{value}"))
}

/// `--connect-host HOST[:PORT]` starts the service beside `kscript` with these
/// origins and nothing else: it has no store, asks no other address and
/// follows no redirect.
pub(crate) fn connect_hosts(args: &mut Vec<String>) -> Result<()> {
    let end = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    let mut hosts = Vec::new();
    let mut at = 0;
    let mut kept = Vec::new();
    while at < end {
        if args[at] == CONNECT {
            let given = args.get(at + 1).filter(|_| at + 1 < end);
            let found = given.and_then(|value| origin(value));
            hosts.push(found.ok_or_else(|| {
                refused(
                    "--connect-host takes a host name, or a name and a port",
                    "Write it in small letters, such as --connect-host api.example.com.".into(),
                )
            })?);
            at += 2;
        } else {
            kept.push(args[at].clone());
            at += 1;
        }
    }
    if hosts.is_empty() {
        return Ok(());
    }
    // Nothing is left to run.
    let Some(command) = kept.first() else {
        return Err(crate::usage());
    };
    let other = kept.iter().any(|arg| arg == "--service");
    if other || matches!(command.as_str(), "build" | "test") || hosts.len() > MOST_HOSTS {
        return Err(refused(
            "--connect-host starts its own service, for a run",
            "Leave out --service, or set the origins in the settings of your service. Up to 32 hosts.".into(),
        ));
    }
    hosts.sort();
    hosts.dedup();
    let (bytes, _) = program()?;
    let settings = json!({ "origins": hosts }).to_string();
    let name = format!("connect-{:x}", Sha256::digest(&settings));
    let folder = own_folder(&folder(&kept)?, &name[..20])?;
    folder.put(".gitignore", b"*\n", 0o600)?;
    folder.put(SETTINGS, settings.as_bytes(), 0o600)?;
    let service = format!("kscript-services{}", env::consts::EXE_SUFFIX);
    folder.put(&service, &bytes, 0o700)?;
    kept.extend(["--service".into(), text(&folder.path.join(service))?]);
    kept.extend_from_slice(&args[end..]);
    *args = kept;
    Ok(())
}

/// Writes what the service needs, and nothing that is there already.
fn prepare(
    root: &Path,
    packages: &Map<String, Value>,
    program: &[u8],
    queue: Option<&str>,
) -> Result<(PathBuf, Option<SocketAddr>)> {
    let folder = own_folder(root, FOLDER[1])?;
    let (path, user) = (folder.path.clone(), folder.user);
    let fail = io(&path);
    folder.put(".gitignore", b"*\n", 0o600)?;
    let mut settings = Map::new();
    let mut made = Vec::new();
    let mut named = None;
    // Where the database that `.env` names listens.
    let mut listens = None;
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
            listens = place.and_then(|place| place.split(['/', '?']).next()?.parse().ok());
            settings.insert(name.into(), json!(url));
            continue;
        }
        let file = match queue {
            Some(queue) if name == "jobs" => queue,
            _ => name,
        };
        let (new, store) = folder.store(file)?;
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
    // Keeps nothing. The database library hashes a hidden column through it.
    if HASHES.iter().any(|package| packages.contains_key(*package)) {
        settings.insert("crypto".into(), json!(true));
    }
    if packages.contains_key(AUTH) {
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
        // SQLite takes no path with this prefix of Windows.
        let inside = |name: &str| -> Result<Value> {
            let path = text(&folder.path.join(name))?;
            Ok(json!(crate::system::without_long_prefix(&path)))
        };
        settings.insert("identity".into(), inside(ACCOUNTS)?);
        settings.insert("recoveryOutbox".into(), inside(OUTBOX)?);
        let mail = json!({ "site": SITE, "from": "site@example.test" });
        settings.insert("accountMail".into(), mail);
        // Nobody waits a day to try the page for a lost passkey.
        settings.insert("passkeys".into(), json!({ "recoveryHours": 0 }));
        if made.contains(&"jobs") {
            made.push("accounts");
        }
        let _ = MAIL.set(outbox);
    }
    let settings = Value::Object(settings).to_string();
    // The program reads the settings beside it. Each queue has a folder of its
    // own for both, so a program of one environment never reads another's.
    let home = match queue {
        Some(queue) if queue != "jobs" => {
            let path = folder.path.join(format!("queue-{queue}"));
            directory(&path)?;
            let meta = fs::symlink_metadata(&path).map_err(&fail)?;
            if !meta.is_dir() || owner(&meta) != user {
                return Err(foreign(&path));
            }
            private(&path, 0o700).map_err(&fail)?;
            Folder { path, user }
        }
        _ => Folder {
            path: folder.path.clone(),
            user,
        },
    };
    if let Some(place) = named
        && !fs::read(home.path.join(SETTINGS)).is_ok_and(|old| old == settings.as_bytes())
    {
        eprintln!("The local service uses the database that .env names: {place}");
    }
    home.put(SETTINGS, settings.as_bytes(), 0o600)?;
    let name = format!("kscript-services{}", env::consts::EXE_SUFFIX);
    home.put(&name, program, 0o700)?;
    if !made.is_empty() {
        eprintln!(
            "Made local data for this project in {}/{}: {}",
            FOLDER[0],
            FOLDER[1],
            made.join(", ")
        );
    }
    Ok((home.path.join(name), listens))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fetched_program_is_tested_from_a_private_folder_that_goes() {
        let copy = test_copy(b"the program").unwrap();
        assert!(copy.is_absolute());
        assert_eq!(fs::read(&copy).unwrap(), b"the program");
        let folder = copy.parent().unwrap();
        assert!(folder.starts_with(env::temp_dir().canonicalize().unwrap()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [folder, &copy] {
                let mode = fs::metadata(path).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{}", path.display());
            }
        }
        // As the end of a command does, after a failure too.
        crate::runtime::remove_scratch();
        assert!(!folder.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_that_may_not_start_names_the_variable_to_set() {
        // A file without the right to run is refused as `noexec` refuses one.
        let path = env::temp_dir().join(format!("kscript-no-start-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        fresh(&path, b"the program", 0o600).unwrap();
        let error = startable(&path).unwrap_err();
        fs::remove_file(&path).unwrap();
        assert_eq!(error["code"], "KS_LOCAL_SERVICE");
        assert!(
            error["help"].as_str().unwrap().contains("TMPDIR"),
            "{error}"
        );
    }

    #[test]
    fn serve_is_the_operator_only_of_a_database_it_made_or_started() {
        let at = |text: &str| Some(text.parse().unwrap());
        // The data of the local service, and a server that was started here.
        assert!(own_database(None, &[]));
        assert!(own_database(at("127.0.0.1:5432"), &[6379, 5432]));
        // One that runs already, as `external: true` says, or that nobody named.
        assert!(!own_database(at("127.0.0.1:5432"), &[]));
        assert!(!own_database(at("127.0.0.1:5433"), &[5432]));
        // A port that was published on another address.
        assert!(!own_database(at("[::1]:5432"), &[5432]));
    }

    #[test]
    fn serve_takes_the_mark_away_and_never_gives_it_back() {
        let set = |operator| {
            let mut command = std::process::Command::new("kscript");
            withhold(&mut command, operator);
            let envs = command.get_envs();
            envs.map(|(name, value)| (name.to_owned(), value.map(|v| v.to_owned())))
                .collect::<Vec<_>>()
        };
        assert_eq!(set(false), [(NO_OPERATOR.into(), Some("1".into()))]);
        // The child inherits what the shell of the person says.
        assert!(set(true).is_empty());
    }

    #[test]
    fn serve_with_another_service_runs_no_migration() {
        for words in [
            &["serve", "--service", "/srv/bin/kscript-services"][..],
            &["serve"],
        ] {
            let mut args: Vec<_> = words.iter().map(|word| (*word).to_owned()).collect();
            assert!(expand(&mut args).unwrap().is_none(), "{words:?}");
            assert_eq!(args, words);
        }
    }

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
