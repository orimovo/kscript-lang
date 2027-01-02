//! A package of another publisher, from a git repository (parity row 15-135).
//! `"acme/slugs": {"version": .., "commit": .., "sha256": ..}` in an
//! application, with `git` and `dir` where it is not github.com/acme/slugs. The line locks the bytes of
//! its manifest and code. The package has the rights written beside the line,
//! and reaches nothing of the project that such a line does not name.
use super::*;

#[cfg(test)]
mod tests;

/// Where a project keeps it. Neither half has a dot, so two identities never
/// share a folder, also not with a `libraries/<owner>-<name>`.
pub(super) fn folder(id: &str) -> String {
    format!("libraries/{}", id.replacen('/', ".", 1))
}

/// Whether this is a whole line.
pub(super) fn line(id: &str, line: &Value) -> bool {
    let hex = |key: &str, length| {
        line[key].as_str().is_some_and(|s| {
            s.len() == length && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
    };
    let release = |s: &str| !s.starts_with(['v', 'V']) && crate::version::Version::parse(s).is_ok();
    name(id)
        && hex("commit", 40)
        && hex("sha256", 64)
        && line["version"].as_str().is_some_and(release)
        && origin(line)
}

/// Where a line or a library's dependency says a package is: `git`, an address
/// for git, and `dir`, the folder of a repository that has several. Without
/// `git` it is the repository of the same name on GitHub.
pub(super) fn origin(line: &Value) -> bool {
    let address = |url: &str| {
        (url.starts_with("https://") || url.starts_with("ssh://"))
            && url.len() <= 512
            && url.bytes().all(|b| b.is_ascii_graphic())
    };
    let folder = |dir: &str| super::identifier_part(dir) && dir.len() <= 100;
    line.get("git")
        .is_none_or(|url| url.as_str().is_some_and(address))
        && line
            .get("dir")
            .is_none_or(|dir| line.get("git").is_some() && dir.as_str().is_some_and(folder))
}

/// GitHub gives an account 39 characters and a repository 100.
fn name(id: &str) -> bool {
    identity(id)
        && id.split_once('/').is_some_and(|(owner, repository)| {
            owner.len() <= 39 && repository.len() <= 100 && !ours(owner) && !device(owner)
        })
}

/// `kscript`, a name that starts with it, or one that reads like it. Those
/// come from the signed catalogue only.
fn ours(owner: &str) -> bool {
    let read: Vec<u8> = owner
        .bytes()
        .filter(|&b| b != b'-')
        .map(|b| match b {
            b'1' | b'l' => b'i',
            b'5' => b's',
            b => b,
        })
        .collect();
    read.starts_with(b"kscript") || crate::compiler::near_miss(&read, b"kscript")
}

/// Windows cannot make a folder `con.name`.
fn device(owner: &str) -> bool {
    matches!(
        owner.as_bytes(),
        b"con"
            | b"prn"
            | b"aux"
            | b"nul"
            | [b'c', b'o', b'm', b'0'..=b'9']
            | [b'l', b'p', b't', b'0'..=b'9']
    )
}

/// The `sha256` of a line, from the digest of kscript.json and that of the
/// code, as `package_digest` has it.
pub(super) fn sha256(manifest: &str, code: &str) -> String {
    digest(&[manifest, code].concat())
}

pub(super) fn refused() -> Value {
    error(
        "KS_MANIFEST",
        text!(
            "A package from git adds no commands or folders, finds no blocks of the project, brings no copy of a package, and shares only kscript packages and packages from git"
        ),
    )
}

/// Whether the manifest is the release of the line, and asks for nothing that
/// such a package may not have.
pub(super) fn check(library: &Package, line: &Value) -> Result<()> {
    let manifest = library.manifest.as_ref();
    if manifest.is_none_or(|m| m["version"] != line["version"]) {
        return Err(error(
            "KS_LOCK_DRIFT",
            text!("Installed package manifest differs from the selected version"),
        ));
    }
    let brings = library.dependencies.values().any(|dep| !dep.shared());
    if library.has_commands || !library.folders.is_empty() || brings {
        return Err(refused());
    }
    Ok(())
}
