//! Files of published releases, for the commands that get one.
use serde_json::Value;
use std::{
    io::Read,
    process::{Command, Stdio},
};

const RELEASES: &str = "https://github.com/orimovo/kscript-libraries/releases";

/// One file of a release, as the signed catalogue names it.
#[derive(Clone, Copy)]
pub(crate) struct File<'a> {
    pub tag: &'a str,
    pub name: &'a str,
    pub hash: &'a str,
    pub size: usize,
}

impl<'a> File<'a> {
    /// None when the entry could name anything but one file of a release.
    pub(crate) fn named(entry: &'a Value, limit: usize) -> Option<Self> {
        let text = |key: &str| entry[key].as_str();
        let size = usize::try_from(entry["size"].as_u64()?).ok()?;
        let file = Self {
            tag: text("tag")?,
            name: text("name")?,
            hash: text("sha256")?,
            size,
        };
        let plain = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.');
        (crate::catalogue::tag_number(file.tag).is_some()
            && (1..=64).contains(&file.name.len())
            && file.name.bytes().all(plain)
            && !file.name.starts_with('.')
            && (1..=limit).contains(&size)
            && file.hash.len() == 64
            && file
                .hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        .then_some(file)
    }

    /// The page a person can get it from.
    pub(crate) fn page(&self) -> String {
        format!("{RELEASES}/tag/{}", self.tag)
    }

    pub(crate) fn request(&self, seconds: u32) -> Option<Command> {
        let url = format!("{RELEASES}/download/{}/{}", self.tag, self.name);
        request(&url, self.size, seconds)
    }

    /// All of it, or nothing. Its digest is for the caller to check.
    pub(crate) fn download(&self, seconds: u32) -> Option<Vec<u8>> {
        received(self.request(seconds)?, self.size)
    }
}

/// What KScript's own publisher serves over HTTPS, of at most `size` bytes.
#[cfg(feature = "ide")]
pub(crate) fn fetch(url: &str, size: usize) -> Option<Vec<u8>> {
    received(request(url, size, 120)?, size)
}

/// A file of the release this command came from, of at most `size` bytes.
#[cfg(feature = "fast-build")]
pub(crate) fn own(name: &str, size: usize, seconds: u32) -> Option<Vec<u8>> {
    const OWN: &str = "https://github.com/orimovo/kscript-lang/releases/download/v";
    let url = format!("{OWN}{}/{name}", env!("CARGO_PKG_VERSION"));
    received(request(&url, size, seconds)?, size)
}

/// The test runner sets this for the programs that it starts.
pub(crate) const NO_DOWNLOADS: &str = "KSCRIPT_NO_DOWNLOADS";

/// The system's own curl with nothing of the caller's environment, held to
/// HTTPS through every redirect.
fn request(url: &str, size: usize, seconds: u32) -> Option<Command> {
    // A program that a test started downloads only when the run allows it.
    if std::env::var_os(NO_DOWNLOADS).is_some() {
        return None;
    }
    #[cfg(unix)]
    let mut curl = Command::new("/usr/bin/curl");
    #[cfg(windows)]
    let mut curl = {
        let root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .filter(|dir| dir.is_absolute())?;
        let mut curl = Command::new(root.join(r"System32\curl.exe"));
        curl.current_dir(&root);
        curl
    };
    curl.env_clear();
    // Windows resolves no name without it.
    #[cfg(windows)]
    curl.env("SystemRoot", std::env::var_os("SystemRoot")?);
    curl.args(["-q", "-fsL", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-redirs", "5", "--max-time", &seconds.to_string()])
        .args(["--max-filesize", &size.to_string()])
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    Some(curl)
}

fn received(mut command: Command, size: usize) -> Option<Vec<u8>> {
    let mut child = command.spawn().ok()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(size as u64 + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > size {
        let _ = child.kill();
    }
    (child.wait().is_ok_and(|status| status.success()) && read.is_ok()).then_some(bytes)
}
