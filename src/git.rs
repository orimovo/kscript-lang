//! The files of one commit of a git repository, read with the installed git.
//! It works in an empty repository of its own: nothing is checked out, so no
//! hook, filter or submodule runs and no link is followed. Sign-in is git's.
use super::*;
use std::collections::BTreeMap;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What one command may take for all that it reads, and each fetch on the disk.
pub(super) const SECONDS: u64 = 300;
const FETCHED: u64 = 64 * 1024 * 1024;
const LISTED: u64 = 4 * 1024 * 1024;

/// The environment that reaches git: where the person's own settings, keys
/// and proxy are. Nothing else of the caller's is passed on.
const PASSED: &[&str] = &[
    "GIT_SSH_VARIANT",
    "HOME",
    "XDG_CONFIG_HOME",
    "GIT_CONFIG_GLOBAL",
    "SSH_AUTH_SOCK",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "GIT_SSL_CAINFO",
    "SSL_CERT_FILE",
    "HTTPS_PROXY",
    "https_proxy",
    "NO_PROXY",
    "no_proxy",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SystemRoot",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
];

/// Whether this is an address that git may be given: `https://host/path` or
/// `ssh://[user@]host/path`, with no password and nothing that reads as an
/// option.
pub(super) fn address(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (user, host) = match authority.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, authority),
    };
    let plain = |text: &str, more: &str| {
        !text.is_empty()
            && !text.starts_with('-')
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c) || more.contains(c))
    };
    // A name before the host is a secret on https, and a user over ssh.
    let user_fits = user.is_none_or(|user| scheme == "ssh" && plain(user, ""));
    matches!(scheme, "https" | "ssh")
        && url.len() <= 512
        && user_fits
        && plain(host, ":[]")
        && plain(path, "/~")
        && !path
            .split('/')
            .any(|part| part == ".." || part.starts_with('-'))
}

fn failed(url: &str, message: &str) -> Value {
    let mut e = error("KS_PACKAGE_VERSION", message);
    e["address"] = json!(url);
    e
}

/// The first `git` on `PATH`. A folder that is named from where you stand is
/// not looked in, so a project cannot bring one.
fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    env::split_paths(&env::var_os("PATH")?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
}

/// What ssh may not do for an address that a package names: ask a question,
/// lend the agent, forward a port or go over a connection that does.
const SSH: &str = "-o BatchMode=yes -o ForwardAgent=no -o ClearAllForwardings=yes \
    -o ControlMaster=no -o ControlPath=none";

/// The person's ssh command with those options. ssh takes the first of two
/// values, so they go right after its name. `-a` beats an `-A` of theirs.
fn confined(theirs: &str) -> String {
    let end = match theirs.chars().next() {
        Some(quote @ ('\'' | '"')) => theirs[1..].find(quote).map(|at| at + 2),
        _ => theirs.find(char::is_whitespace),
    };
    let (program, rest) = theirs.split_at(end.unwrap_or(theirs.len()));
    let name = program.trim_matches(['\'', '"']);
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = name.to_ascii_lowercase();
    // PuTTY's take no `-o`: no question, no agent, no forwarding.
    let putty = ["plink", "tortoiseplink"];
    if putty.contains(&name.trim_end_matches(".exe")) {
        return format!("{program} -batch{rest} -a -x");
    }
    match name.as_str() {
        "ssh" | "ssh.exe" => format!("{program} {SSH}{rest} -a"),
        // Something that runs ssh: what it is given goes on to it.
        _ => format!("{theirs} {SSH} -a"),
    }
}

/// The git that runs now, so that Ctrl-C can end all that it started.
static RUNNING: AtomicU32 = AtomicU32::new(0);

/// Set by Ctrl-C before anything is ended, so that the command does not tell
/// of a git that the interrupt ended.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Whether an interrupt that reached git itself ended it. At a terminal it
/// reaches git and this command at once, and either may see it first.
fn interrupted(status: ExitStatus) -> bool {
    #[cfg(unix)]
    let by_one = status.code().is_none();
    #[cfg(windows)]
    let by_one = status.code() == Some(0xC000_013A_u32 as i32);
    by_one
}

/// Leaves the end of this command to the handler of an interrupt, when there
/// is one. `likely` waits a moment for it to arrive.
fn leave_to_handler(likely: bool) {
    let until = Instant::now() + Duration::from_secs(u64::from(likely));
    while !INTERRUPTED.load(Ordering::SeqCst) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    while INTERRUPTED.load(Ordering::SeqCst) {
        std::thread::park();
    }
}

/// How the folders of this process are named. A process id is not enough:
/// containers that share the temporary folder give out the same ones.
fn prefix() -> String {
    static STARTED: OnceLock<u128> = OnceLock::new();
    let started = STARTED.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |at| at.as_nanos())
    });
    format!("kscript-git-{}-{started:x}-", std::process::id())
}

/// Removes them, for a command that is interrupted.
fn clear() {
    let entries = fs::read_dir(env::temp_dir()).into_iter().flatten();
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Each process with its parent.
#[cfg(unix)]
fn processes() -> Vec<(u32, u32)> {
    let mut found = vec![];
    // `ps` is not on every Linux, and /proc is.
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let id = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok());
            let stat = fs::read_to_string(entry.path().join("stat")).ok();
            // The name in brackets may hold anything: what counts is after it.
            let parent = stat.as_deref().and_then(|stat| {
                let rest = &stat[stat.rfind(')')? + 1..];
                rest.split_whitespace().nth(1)?.parse().ok()
            });
            if let (Some(id), Some(parent)) = (id, parent) {
                found.push((id, parent));
            }
        }
    }
    if found.is_empty()
        && let Ok(out) = Command::new("/bin/ps")
            .args(["-A", "-o", "pid=,ppid="])
            .output()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut words = line.split_whitespace().map(str::parse);
            if let (Some(Ok(id)), Some(Ok(parent))) = (words.next(), words.next()) {
                found.push((id, parent));
            }
        }
    }
    found
}

#[cfg(unix)]
fn signal(name: &str, ids: &[u32]) {
    let _ = Command::new("/bin/kill")
        .arg(name)
        .args(ids.iter().map(u32::to_string))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Ends a program and every program that it started. git stays in the group
/// of this command, so that a sign-in helper can ask on the terminal: its
/// programs are found by their parents. None of them is stopped to look: a
/// system may send a group with a stopped program `SIGHUP`, and this command
/// is in that group.
#[cfg(unix)]
fn end(id: u32) {
    let all = processes();
    let mut tree = vec![id];
    let mut at = 0;
    while at < tree.len() {
        let parent = tree[at];
        for (child, of) in &all {
            // A list read one process at a time could hold a circle.
            if *of == parent && !tree.contains(child) {
                tree.push(*child);
            }
        }
        at += 1;
    }
    // The deepest first, so that none loses its parent before it ends.
    tree.reverse();
    signal("-KILL", &tree);
}

#[cfg(windows)]
fn end(id: u32) {
    let root = env::var_os("SystemRoot").unwrap_or_default();
    let _ = Command::new(Path::new(&root).join(r"System32\taskkill.exe"))
        .args(["/T", "/F", "/PID", &id.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Starts a program that an interrupt of this command ends too.
fn start(command: &mut Command) -> std::io::Result<Child> {
    static HANDLED: OnceLock<()> = OnceLock::new();
    HANDLED.get_or_init(|| {
        let _ = ctrlc::set_handler(|| {
            INTERRUPTED.store(true, Ordering::SeqCst);
            let id = RUNNING.load(Ordering::SeqCst);
            if id != 0 {
                end(id);
            }
            clear();
            std::process::exit(130);
        });
    });
    let child = command.spawn()?;
    RUNNING.store(child.id(), Ordering::SeqCst);
    // The handler may have looked before this one was told.
    if INTERRUPTED.load(Ordering::SeqCst) {
        end(child.id());
        leave_to_handler(false);
    }
    Ok(child)
}

/// Waits for a program that `start` made. Nothing, when the time passed or
/// `large` said so, and then nothing of it runs on.
fn finish(child: &mut Child, until: Instant, large: impl Fn() -> bool) -> Option<ExitStatus> {
    let mut pause = Duration::from_millis(1);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < until && !large() => {}
            _ => {
                end(child.id());
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    };
    leave_to_handler(status.is_some_and(interrupted));
    RUNNING.store(0, Ordering::SeqCst);
    status
}

/// The size of everything below `folder`.
fn size(folder: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(folder) else {
        return 0;
    };
    let one = |entry: fs::DirEntry| match entry.metadata() {
        Ok(meta) if meta.is_dir() => size(&entry.path()),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    };
    entries.flatten().map(one).sum()
}

/// An empty repository that lasts as long as this value.
pub(super) struct Repository {
    folder: PathBuf,
    url: String,
    ssh: String,
    /// When the command that reads it has to end.
    until: Instant,
}

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Repository {
    pub(super) fn new(url: &str, until: Instant) -> Result<Self> {
        if !address(url) {
            // Not repeated: it may hold a password.
            return Err(error(
                "KS_USAGE",
                "An address is https://host/path or ssh://user@host/path, without a password",
            ));
        }
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = env::temp_dir().join(format!("{}{next}", prefix()));
        fs::create_dir(&folder).map_err(|_| denied())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))
                .map_err(|_| denied())?;
        }
        let mut repository = Self {
            folder,
            url: url.to_owned(),
            ssh: String::new(),
            until,
        };
        repository.ssh = repository.ssh()?;
        repository.run(&["init", "--quiet", "--bare", "--template="], 0)?;
        Ok(repository)
    }

    /// git with the person's sign-in and nothing else of theirs or of a
    /// project, standing in the empty folder.
    fn git(&self) -> Result<Command> {
        let program = program().ok_or_else(|| self.missing())?;
        let mut git = Command::new(program);
        git.env_clear();
        for name in PASSED.iter().chain(&["PATH"]) {
            if let Some(value) = env::var_os(name) {
                git.env(name, value);
            }
        }
        git.current_dir(&self.folder)
            .env("GIT_DIR", &self.folder)
            .env("GIT_TERMINAL_PROMPT", "0")
            // Also where a setting of the person rewrites the address.
            .env("GIT_ALLOW_PROTOCOL", "https:ssh")
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        Ok(git)
    }

    fn missing(&self) -> Value {
        failed(&self.url, "Install git to add a package from a repository")
    }

    /// The ssh command that git would run, held to what `SSH` says.
    fn ssh(&self) -> Result<String> {
        if let Ok(theirs) = env::var("GIT_SSH_COMMAND") {
            return Ok(confined(&theirs));
        }
        let set = self
            .git()?
            .args(["config", "--get", "core.sshCommand"])
            .output()
            .map_err(|_| self.missing())?;
        let set = String::from_utf8_lossy(&set.stdout).trim().to_owned();
        if !set.is_empty() {
            return Ok(confined(&set));
        }
        // A program, not a command of a shell.
        let program = env::var("GIT_SSH").map(|path| format!("'{}'", path.replace('\'', r"'\''")));
        Ok(confined(program.as_deref().unwrap_or("ssh")))
    }

    /// What git prints, of at most `limit` bytes. What it says on failure is
    /// not repeated: a server chooses it.
    fn run(&self, args: &[&str], limit: u64) -> Result<Vec<u8>> {
        let mut git = self.git()?;
        git.env("GIT_SSH_COMMAND", &self.ssh);
        // A server does not send git on to another. The second setting is the
        // closest there is, so none of the person's for this address wins.
        let here = format!("http.{}.followRedirects=false", self.url);
        for setting in [
            "core.hooksPath=/dev/null",
            "core.fsmonitor=false",
            "submodule.recurse=false",
            "fetch.fsckObjects=true",
            "http.followRedirects=false",
            &here,
            "gc.auto=0",
            // A server names no other place to get objects from.
            "transfer.bundleURI=false",
            "fetch.uriProtocols=",
        ] {
            git.args(["-c", setting]);
        }
        let out = self.folder.join("out");
        let file = fs::File::create(&out).map_err(|_| denied())?;
        git.args(args).stdout(file);
        let late = || failed(&self.url, "The repositories did not answer in time");
        let until = self.until;
        if Instant::now() >= until {
            return Err(late());
        }
        let mut child = start(&mut git).map_err(|_| self.missing())?;
        let large = || size(&self.folder) > FETCHED;
        let Some(status) = finish(&mut child, until, large) else {
            return Err(match large() {
                true => failed(
                    &self.url,
                    "The repository is larger than 64 MiB at this commit",
                ),
                false => late(),
            });
        };
        if !status.success() {
            return Err(failed(
                &self.url,
                "git could not read the repository. An address that redirects is not followed: give the one that the server answers at. For ssh, connect once with ssh so that the host is known",
            ));
        }
        if fs::metadata(&out).map_err(|_| denied())?.len() > limit {
            return Err(failed(&self.url, "The repository lists too much"));
        }
        fs::read(&out).map_err(|_| denied())
    }

    /// Each tag with the commit that it names.
    pub(super) fn tags(&self) -> Result<BTreeMap<String, String>> {
        let listed = self.run(&["ls-remote", "--tags", "--", &self.url], LISTED)?;
        let mut tags = BTreeMap::new();
        for line in String::from_utf8_lossy(&listed).lines() {
            let Some((commit, name)) = line.split_once('\t') else {
                continue;
            };
            let Some(name) = name.strip_prefix("refs/tags/") else {
                continue;
            };
            if !hash(commit) {
                continue;
            }
            match name.strip_suffix("^{}") {
                // The commit of an annotated tag replaces the tag itself.
                Some(name) => {
                    tags.insert(name.to_owned(), commit.to_owned());
                }
                None => {
                    tags.entry(name.to_owned())
                        .or_insert_with(|| commit.to_owned());
                }
            }
        }
        Ok(tags)
    }

    /// Gets one commit, by its tag when one names it.
    pub(super) fn fetch(&self, commit: &str, tag: Option<&str>) -> Result<()> {
        let held = format!("{commit}^{{commit}}");
        if self.run(&["cat-file", "-e", &held], 0).is_ok() {
            return Ok(());
        }
        let wanted = tag.map_or_else(|| commit.to_owned(), |tag| format!("refs/tags/{tag}"));
        let args = [
            "fetch",
            "--quiet",
            "--depth=1",
            "--no-tags",
            "--no-recurse-submodules",
            "--",
            &self.url,
            &wanted,
        ];
        self.run(&args, 0)?;
        // A tag that moved since it was listed is not what was chosen.
        self.run(&["cat-file", "-e", &held], 0)
            .map(|_| ())
            .map_err(|_| failed(&self.url, "The tag moved while it was read. Run this again"))
    }

    /// The text of a file of a commit, or nothing where there is none. A link,
    /// a submodule or a folder there is refused.
    pub(super) fn read(&self, commit: &str, path: &str, limit: usize) -> Result<Option<String>> {
        let listed = self.run(
            &["ls-tree", "-z", "-l", "--full-tree", commit, "--", path],
            LISTED,
        )?;
        let Some(entry) = listed.split(|&b| b == 0).find(|entry| !entry.is_empty()) else {
            return Ok(None);
        };
        let wrong = |message: &str| {
            let mut e = failed(&self.url, message);
            e["file"] = json!(path);
            e
        };
        let entry = String::from_utf8_lossy(entry);
        let mut words = entry
            .split('\t')
            .next()
            .unwrap_or_default()
            .split_whitespace();
        let (mode, _, object, size) = (words.next(), words.next(), words.next(), words.next());
        if !matches!(mode, Some("100644" | "100755")) {
            return Err(wrong("A file of the package is a link or a folder"));
        }
        let size = size.and_then(|size| size.parse::<usize>().ok());
        let (Some(object), Some(size)) = (object, size) else {
            return Err(wrong("A file of the package cannot be read"));
        };
        if size > limit {
            return Err(wrong("A file of the package is too large"));
        }
        let bytes = self.run(&["cat-file", "blob", object], limit as u64)?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| wrong("A file of the package is not text"))
    }
}

/// The 40 characters of a commit.
pub(super) fn hash(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_with_the_same_id_has_other_folders() {
        let other = format!("kscript-git-{}-0", std::process::id());
        assert!(!other.starts_with(&super::prefix()), "{other}");
    }

    #[test]
    fn the_options_of_ssh_hold_whatever_command_the_person_has() {
        let own = confined("ssh -i key -A -o BatchMode=no");
        assert!(
            own.starts_with("ssh -o BatchMode=yes -o ForwardAgent=no "),
            "{own}"
        );
        assert!(own.ends_with(" -i key -A -o BatchMode=no -a"), "{own}");
        let quoted = confined("'/opt/a b/ssh' -v");
        assert!(
            quoted.starts_with("'/opt/a b/ssh' -o BatchMode=yes"),
            "{quoted}"
        );
        let wrapped = confined("env X=1 ssh");
        assert!(
            wrapped.starts_with("env X=1 ssh -o BatchMode=yes"),
            "{wrapped}"
        );
        assert!(wrapped.contains("ClearAllForwardings=yes"), "{wrapped}");
    }

    /// Also a program that the one that was started has started.
    #[cfg(unix)]
    #[test]
    fn nothing_runs_on_after_the_time() {
        let name = format!("ks-git-group-{}", std::process::id());
        let file = std::env::temp_dir().join(name);
        let _ = fs::remove_file(&file);
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 60 & echo $! > \"$0\"; wait"]);
        command.arg(&file);
        let mut child = start(&mut command).unwrap();
        while fs::read_to_string(&file).map_or(true, |id| !id.ends_with('\n')) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let until = Instant::now() + Duration::from_millis(50);
        assert!(finish(&mut child, until, || false).is_none());
        let id = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        // Dead, or gone once somebody has collected it.
        let gone = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            let state = Command::new("/bin/ps")
                .args(["-o", "stat=", "-p", id.trim()])
                .output()
                .unwrap();
            let state = String::from_utf8_lossy(&state.stdout);
            state.trim().is_empty() || state.starts_with('Z')
        });
        assert!(gone, "{id}");
    }

    /// A server that takes the connection and then says nothing.
    #[cfg(unix)]
    #[test]
    fn a_server_that_never_answers_is_left_when_the_time_is_up() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let url = format!("https://127.0.0.1:{port}/acme/slugs");
        let began = Instant::now();
        let repository = Repository::new(&url, began + Duration::from_secs(1)).unwrap();
        let folder = repository.folder.clone();
        assert!(repository.tags().is_err());
        // A second call has no time of its own.
        assert!(repository.tags().is_err());
        assert!(began.elapsed() < Duration::from_secs(30));
        drop(repository);
        assert!(!folder.exists());
        std::thread::sleep(Duration::from_millis(200));
        let running = Command::new("/bin/ps")
            .args(["-eo", "stat=,args="])
            .output()
            .unwrap();
        let running = String::from_utf8_lossy(&running.stdout);
        let left = running
            .lines()
            .filter(|line| line.contains(&url) && !line.starts_with('Z'));
        assert_eq!(left.count(), 0, "{running}");
    }

    #[test]
    fn plink_gets_its_own_options() {
        for theirs in ["plink -load home", "'C:/Tools/TortoisePlink.exe'"] {
            let own = confined(theirs);
            assert!(own.contains(" -batch") && own.ends_with(" -a -x"), "{own}");
            assert!(!own.contains("BatchMode"), "{own}");
        }
    }

    #[test]
    fn only_https_and_ssh_addresses_without_a_password_reach_git() {
        for url in [
            "https://github.com/acme/slugs",
            "https://example.com:8443/group/sub/tools.git",
            "ssh://git@example.com/acme/tools",
            "ssh://example.com/~acme/tools",
        ] {
            assert!(address(url), "{url}");
        }
        for url in [
            "git@example.com:acme/tools",
            "file:///tmp/tools",
            "http://example.com/tools",
            "git://example.com/tools",
            "ext::sh -c id",
            "https://token@example.com/tools",
            "ssh://git:secret@example.com/tools",
            "ssh://-oProxyCommand=id/tools",
            "ssh://-l@example.com/tools",
            "https://example.com/a/../tools",
            "https://example.com/-x",
            "https://example.com/tools?x=1",
            "https://example.com",
            "--upload-pack=id",
            "",
        ] {
            assert!(!address(url), "{url}");
        }
    }
}
