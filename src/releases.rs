//! Files of published releases, for the commands that get one.
use serde_json::Value;

const RELEASES: &str = "https://github.com/orimovo/kscript-libraries/releases";

/// An address of KScript's own repository, whose name stands here alone.
#[cfg(any(feature = "ide", feature = "fast-build"))]
macro_rules! own {
    ($before:literal, $after:literal) => {
        concat!($before, "orimovo/kscript-lang", $after)
    };
}

/// Before the version of a release and the name of a file of it.
#[cfg(any(feature = "ide", feature = "fast-build"))]
pub(crate) const DOWNLOADS: &str = own!("https://github.com/", "/releases/download/v");
/// The list of releases.
#[cfg(feature = "ide")]
pub(crate) const LIST: &str = own!("https://api.github.com/repos/", "/releases?per_page=100");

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

    /// All of it, or why not. Its digest is for the caller to check.
    pub(crate) fn download(&self, seconds: u32) -> Result<Vec<u8>, String> {
        let url = format!("{RELEASES}/download/{}/{}", self.tag, self.name);
        crate::download::within(&url, self.size, seconds)
    }
}

/// What KScript's own publisher serves over HTTPS, of at most `size` bytes.
#[cfg(feature = "ide")]
pub(crate) fn fetch(url: &str, size: usize) -> Result<Vec<u8>, String> {
    crate::download::within(url, size, 120)
}

/// The list of releases that GitHub's API gives, of at most `size` bytes.
#[cfg(feature = "ide")]
pub(crate) fn list(url: &str, size: usize) -> Result<Vec<u8>, String> {
    crate::download::list(url, size, 120)
}

/// A file of the release this command came from, of at most `size` bytes.
#[cfg(feature = "fast-build")]
pub(crate) fn own(name: &str, size: usize, seconds: u32) -> Result<Vec<u8>, String> {
    let url = format!("{DOWNLOADS}{}/{name}", env!("CARGO_PKG_VERSION"));
    crate::download::within(&url, size, seconds)
}
