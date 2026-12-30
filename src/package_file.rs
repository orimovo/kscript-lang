//! A first-party package as one file: `package.kspkg`. The first line is the
//! publisher's signature, the rest are the package bytes in one encoding. The
//! signature covers their SHA-256, so nothing is parsed before it is proven.
//! See docs/packages.md.
use crate::Result;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const WORD: &str = "kscript-package-v1";
/// The first line: the word, a space, 128 digits of the signature, a line end.
const HEAD: usize = WORD.len() + 130;
pub(crate) const FILE_LIMIT: usize = 8 * 1024 * 1024;
const FILES: usize = 256;
const EACH: usize = 1024 * 1024;
const PATH: usize = 120;
const DEEP: usize = 8;

/// What a project records of a package.
#[derive(Clone, Copy)]
pub(crate) struct Pin<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub digest: &'a str,
    pub size: u64,
}

/// What must be vouched for before the bytes are read.
pub(crate) struct Claim<'a> {
    pub pin: Pin<'a>,
    /// The SHA-256 of the package bytes.
    pub bytes: &'a str,
}

impl Claim<'_> {
    /// The text that the publisher signs.
    pub(crate) fn signed_text(&self) -> String {
        let Pin {
            name,
            version,
            digest,
            size,
        } = self.pin;
        format!(
            "{WORD}\n{name}\n{version}\n{digest}\n{size}\n{}\n",
            self.bytes
        )
    }
}

/// The files of a proven package, in the order of their paths.
#[derive(Debug)]
pub(crate) struct Files(pub BTreeMap<String, String>);

fn refused(reason: &str) -> Value {
    let mut e = crate::diagnostic("KS_PACKAGE_FILE", "This package file is refused");
    e["reason"] = reason.into();
    e
}

fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn lower_hex(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `kscript/` and words of small letters and digits with hyphens between.
pub(crate) fn name_fits(name: &str) -> bool {
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    name.len() <= 64
        && name
            .strip_prefix("kscript/")
            .is_some_and(|rest| rest.split('-').all(word))
}

/// `1.2.3` or `1.2.3-rc.1`: no `v`, no build note, no leading zero.
pub(crate) fn version_fits(version: &str) -> bool {
    let number = |n: &str| {
        n.bytes().all(|b| b.is_ascii_digit()) && !n.is_empty() && (n == "0" || !n.starts_with('0'))
    };
    let id = |id: &str| {
        let plain = |b: u8| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-';
        !id.is_empty()
            && id.bytes().all(plain)
            && (!id.bytes().all(|b| b.is_ascii_digit()) || number(id))
    };
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let core: Vec<&str> = core.split('.').collect();
    version.len() <= 64
        && core.len() == 3
        && core.iter().all(|n| number(n) && n.parse::<i64>().is_ok())
        && pre.is_none_or(|pre| pre.split('.').all(id))
}

pub(crate) fn digest_fits(digest: &str) -> bool {
    digest
        .strip_prefix("k1:")
        .is_some_and(|hex| hex.len() == 64 && lower_hex(hex))
}

/// A name that Windows keeps for a device, with or without an extension.
fn device(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or_default();
    let stem = stem.to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| matches!(c, '1'..='9')))
}

fn path_fits(path: &str) -> bool {
    let segment = |s: &str| {
        let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-');
        !s.is_empty()
            && s.bytes().all(plain)
            && !s.starts_with('.')
            && !s.ends_with('.')
            && !device(s)
    };
    path.len() <= PATH && path.split('/').count() <= DEEP && path.split('/').all(segment)
}

/// The paths as a file system that ignores case would hold them: no two names
/// fall together, and no file is also a folder.
fn apart<'a>(paths: impl Iterator<Item = &'a str>) -> bool {
    // The small spelling of each file and folder: what it is, and as written.
    let mut seen: BTreeMap<String, (bool, &str)> = BTreeMap::new();
    for path in paths {
        let ends = path.match_indices('/').map(|(at, _)| at);
        for end in ends.chain([path.len()]) {
            let part = &path[..end];
            let file = end == path.len();
            let held = seen
                .entry(part.to_ascii_lowercase())
                .or_insert((file, part));
            if held.1 != part || held.0 != file {
                return false;
            }
        }
    }
    true
}

/// The digest over every file: its own digest, its size and its path.
pub(crate) fn digest(files: &BTreeMap<String, String>) -> String {
    let mut lines = String::new();
    for (path, text) in files {
        lines.push_str(&format!(
            "{}  {}  {path}\n",
            hex(text.as_bytes()),
            text.len()
        ));
    }
    format!("k1:{}", hex(lines.as_bytes()))
}

pub(crate) fn size(files: &BTreeMap<String, String>) -> u64 {
    files.values().map(|text| text.len() as u64).sum()
}

/// A JSON string. What needs no escape, which is nearly all of a source file,
/// is copied in runs.
fn quote(text: &str, out: &mut String) {
    out.push('"');
    let mut from = 0;
    for (at, byte) in text.bytes().enumerate() {
        if byte >= b' ' && byte != b'"' && byte != b'\\' {
            continue;
        }
        // Each byte that is escaped is one character of its own in UTF-8.
        out.push_str(&text[from..at]);
        from = at + 1;
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            8 => out.push_str("\\b"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            12 => out.push_str("\\f"),
            b'\r' => out.push_str("\\r"),
            _ => out.push_str(&format!("\\u{byte:04x}")),
        }
    }
    out.push_str(&text[from..]);
    out.push('"');
}

/// The one encoding of a package.
pub(crate) fn encode(name: &str, version: &str, files: &BTreeMap<String, String>) -> String {
    let mut out = "{\"files\":{".to_owned();
    for (at, (path, text)) in files.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        quote(path, &mut out);
        out.push(':');
        quote(text, &mut out);
    }
    out.push_str("},\"format\":1,\"name\":");
    quote(name, &mut out);
    out.push_str(",\"version\":");
    quote(version, &mut out);
    out.push('}');
    out
}

/// The rules of a package's files, from wherever they came.
pub(crate) fn check(name: &str, version: &str, files: &BTreeMap<String, String>) -> Result<()> {
    if !name_fits(name) || !version_fits(version) {
        return Err(refused("name or version"));
    }
    if files.is_empty() || files.len() > FILES || files.values().any(|text| text.len() > EACH) {
        return Err(refused("size"));
    }
    if !files.keys().all(|path| path_fits(path)) || !apart(files.keys().map(String::as_str)) {
        return Err(refused("path"));
    }
    let manifest = files
        .get("kscript.json")
        .ok_or_else(|| refused("manifest"))?;
    let info: Value = serde_json::from_str(manifest).map_err(|_| refused("manifest"))?;
    if crate::modules::member_count(manifest) != crate::modules::member_count(&info.to_string())
        || info["name"] != name
        || info["version"] != version
    {
        return Err(refused("manifest"));
    }
    Ok(())
}

/// The signature of the first line, and the package bytes after it.
pub(crate) fn split(file: &[u8]) -> Result<([u8; 64], &[u8])> {
    if file.len() > FILE_LIMIT || file.len() <= HEAD {
        return Err(refused("size"));
    }
    let (head, body) = file.split_at(HEAD);
    let digits = head
        .strip_prefix(WORD.as_bytes())
        .and_then(|rest| rest.strip_prefix(b" "))
        .and_then(|rest| rest.strip_suffix(b"\n"))
        .and_then(|digits| std::str::from_utf8(digits).ok())
        .filter(|digits| lower_hex(digits))
        .ok_or_else(|| refused("first line"))?;
    let mut signature = [0; 64];
    for (i, byte) in signature.iter_mut().enumerate() {
        let pair = &digits[2 * i..2 * i + 2];
        *byte = u8::from_str_radix(pair, 16).map_err(|_| refused("first line"))?;
    }
    Ok((signature, body))
}

/// Whether line 1 is the signature of this claim under the publisher's key,
/// which a release build has as `catalogue::PUBLISHER`. Without one, never.
pub(crate) fn signed_by(key: Option<&str>, claim: &Claim, signature: &[u8; 64]) -> bool {
    crate::catalogue::verified(claim.signed_text().as_bytes(), signature, key).is_ok()
}

/// The files of `file`, which is what `pin` records and what the publisher
/// vouches for. `vouched` answers for a claim and the signature of line 1; it
/// is asked before the bytes are parsed.
pub(crate) fn open(
    file: &[u8],
    pin: Pin,
    vouched: &dyn Fn(&Claim, &[u8; 64]) -> bool,
) -> Result<Files> {
    if !name_fits(pin.name) || !version_fits(pin.version) || !digest_fits(pin.digest) {
        return Err(refused("pin"));
    }
    let (signature, body) = split(file)?;
    let claim = Claim {
        pin,
        bytes: &hex(body),
    };
    if !vouched(&claim, &signature) {
        return Err(refused("publisher"));
    }
    let data: Value = serde_json::from_slice(body).map_err(|_| refused("encoding"))?;
    let files = data["files"]
        .as_object()
        .ok_or_else(|| refused("encoding"))?;
    let files: BTreeMap<String, String> = files
        .iter()
        .map(|(path, text)| Some((path.clone(), text.as_str()?.to_owned())))
        .collect::<Option<_>>()
        .ok_or_else(|| refused("encoding"))?;
    check(pin.name, pin.version, &files)?;
    // Written again it is the same bytes, so there is one reading of them: no
    // other key, no key twice and no other spelling of a text.
    if data["format"] != 1 || encode(pin.name, pin.version, &files).as_bytes() != body {
        return Err(refused("encoding"));
    }
    pinned(pin, &files)?;
    Ok(Files(files))
}

fn pinned(pin: Pin, files: &BTreeMap<String, String>) -> Result<()> {
    match digest(files) == pin.digest && size(files) == pin.size {
        true => Ok(()),
        false => Err(refused("digest")),
    }
}

/// `open` of the package file that `head`, a first line, and these files make
/// in the one encoding. The files are at hand, so nothing is read back from
/// the bytes: they are written here, which is the only reading of them.
pub(crate) fn open_files(
    head: &[u8],
    files: &BTreeMap<String, String>,
    pin: Pin,
    vouched: &dyn Fn(&Claim, &[u8; 64]) -> bool,
) -> Result<()> {
    if !name_fits(pin.name) || !version_fits(pin.version) || !digest_fits(pin.digest) {
        return Err(refused("pin"));
    }
    let mut file = head.to_vec();
    file.extend_from_slice(encode(pin.name, pin.version, files).as_bytes());
    let (signature, body) = split(&file)?;
    let claim = Claim {
        pin,
        bytes: &hex(body),
    };
    if !vouched(&claim, &signature) {
        return Err(refused("publisher"));
    }
    check(pin.name, pin.version, files)?;
    pinned(pin, files)
}

#[cfg(test)]
#[path = "package_file_tests.rs"]
mod tests;
