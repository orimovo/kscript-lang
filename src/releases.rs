//! Files of a published library release, for the commands that get one.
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

    /// The system's own curl with nothing of the caller's environment, held to
    /// HTTPS through every redirect.
    pub(crate) fn request(&self, seconds: u32) -> Option<Command> {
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
        curl.env_clear()
            .args(["-q", "-fsL", "--proto", "=https", "--proto-redir", "=https"])
            .args(["--max-redirs", "5", "--max-time", &seconds.to_string()])
            .args(["--max-filesize", &self.size.to_string()])
            .arg(format!("{RELEASES}/download/{}/{}", self.tag, self.name))
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        Some(curl)
    }

    /// All of it, or nothing. Its digest is for the caller to check.
    pub(crate) fn download(&self, seconds: u32) -> Option<Vec<u8>> {
        let mut child = self.request(seconds)?.spawn().ok()?;
        let mut bytes = Vec::new();
        let read = child
            .stdout
            .take()?
            .take(self.size as u64 + 1)
            .read_to_end(&mut bytes);
        if read.is_err() || bytes.len() > self.size {
            let _ = child.kill();
        }
        (child.wait().is_ok_and(|status| status.success()) && read.is_ok()).then_some(bytes)
    }
}
