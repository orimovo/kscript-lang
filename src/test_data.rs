//! Data of its own for each test file. The service program is copied into a
//! private folder and gets a configuration there that names fresh files, so
//! neither the configuration beside the program nor its data is ever read.
use crate::json::json;
use crate::{Result, diagnostic};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// The first start of a new program can take long while the system checks it.
const FIRST: Duration = Duration::from_secs(30);
/// How long a program that was stopped may still hold its files.
const HELD: Duration = Duration::from_secs(3);

pub(crate) struct Data {
    root: PathBuf,
    /// The copy of the service program, when the run has one.
    program: Option<PathBuf>,
    files: usize,
}

fn failed(_: impl std::fmt::Display) -> serde_json::Value {
    diagnostic(
        "KS_IO",
        "Cannot make a private folder for the data of a test",
    )
}

/// Nobody else may look into it, and it may not be there yet.
#[cfg(unix)]
fn private(dir: &Path) -> std::io::Result<()> {
    std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(dir)
}

/// The temporary folder of a Windows account is its own.
#[cfg(not(unix))]
fn private(dir: &Path) -> std::io::Result<()> {
    fs::create_dir(dir)
}

/// Removes a folder, or says that it is still there.
fn remove(dir: &Path) {
    let until = Instant::now() + HELD;
    loop {
        match fs::remove_dir_all(dir) {
            Ok(()) => return,
            Err(e) if e.kind() == ErrorKind::NotFound => return,
            Err(_) if Instant::now() < until => thread::sleep(Duration::from_millis(50)),
            Err(_) => break,
        }
    }
    let notice = json!({"schemaVersion":1,"notice":"KS_TEST_CLEANUP","file":dir});
    eprintln!("{notice}");
}

/// The folder of the run, for a process that has to end at once.
static FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Deletes the data of a run whose parent is gone.
pub(crate) fn abandon() {
    #[cfg(feature = "host")]
    crate::test_runner::calls::abandon();
    if let Some(root) = FOLDER.get() {
        remove(root);
    }
}

/// Ctrl-C and a request to end leave nothing behind either.
#[cfg(feature = "ide")]
fn stopped(root: PathBuf) -> Result<()> {
    /// What a shell tells of a command that Ctrl-C ended.
    const INTERRUPTED: i32 = 130;
    let stop = move || {
        remove(&root);
        std::process::exit(INTERRUPTED);
    };
    ctrlc::set_handler(stop).map_err(failed)
}

impl Data {
    /// Copies `program`, which the run may use already.
    pub(crate) fn new(program: Option<&str>) -> Result<Self> {
        let temp = std::env::temp_dir().canonicalize().map_err(failed)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_err(failed)?.as_nanos();
        let root = temp.join(format!("kscript-test-{}-{now:x}", std::process::id()));
        #[cfg(feature = "ide")]
        stopped(root.clone())?;
        private(&root).map_err(failed)?;
        let _ = FOLDER.set(root.clone());
        let name = |program| root.join(Path::new(program).file_name().unwrap_or_default());
        let data = Self {
            program: program.map(name),
            root,
            files: 0,
        };
        if let (Some(from), Some(to)) = (program, &data.program) {
            fs::copy(from, to).map_err(failed)?;
        }
        Ok(data)
    }

    /// Fresh files for the next test file, and the program that uses them.
    pub(crate) fn next(&mut self) -> Result<Option<&str>> {
        self.files += 1;
        let dir = self.folder();
        private(&dir).map_err(failed)?;
        let Some(program) = &self.program else {
            return Ok(None);
        };
        let file = |name: &str| {
            let path = dir.join(format!("{name}.sqlite"));
            let path = path.to_str().map(str::to_owned);
            // SQLite takes no path with this prefix of Windows.
            path.map(|path| path.trim_start_matches(r"\\?\").to_owned())
                .ok_or_else(|| failed("name"))
        };
        let config = json!({
            "database":file("database")?,
            "identity":file("identity")?,
            "jobs":file("jobs")?,
            "shared":{"path":file("shared")?},
            "crypto":true,
        });
        let path = self.root.join("kscript-services.json");
        if self.files > 1 {
            fs::remove_file(&path).map_err(failed)?;
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
            .open(&path)
            .and_then(|mut out| out.write_all(config.to_string().as_bytes()))
            .map_err(failed)?;
        if self.files == 1 {
            self.start(program);
        }
        let program = program.to_str().ok_or_else(|| failed("name"))?;
        Ok(Some(program))
    }

    /// Where this test file has the folders of the application.
    pub(crate) fn apps(&self) -> Result<String> {
        let dir = self.folder().join("app");
        private(&dir).map_err(failed)?;
        dir.into_os_string()
            .into_string()
            .map_err(|_| failed("name"))
    }

    fn folder(&self) -> PathBuf {
        self.root.join(format!("data-{}", self.files))
    }

    /// Starts it once with nothing to do, so the wait counts against no test.
    /// Whether it works is for the first test that calls it to say.
    fn start(&self, program: &Path) {
        let started = Command::new(program)
            .current_dir(&self.root)
            .env_clear()
            .envs([crate::system::FRAMES])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = started else { return };
        let until = Instant::now() + FIRST;
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() >= until {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Deletes what the last test file stored. Its program has to be stopped.
    pub(crate) fn clear(&self) {
        remove(&self.folder());
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        remove(&self.root);
    }
}
