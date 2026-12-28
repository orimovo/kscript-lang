//! The folders that the system keeps for one application: `hostApp`, under
//! `--app-data`. A script says which kind of folder and what to do there. The
//! compiler writes the name of the application into the program, so no script
//! reaches the folder of another name. Rules: docs/security.md, "Folders of an
//! application".
use crate::system::{Checked, MARKER, metadata, plain};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const TAKEN: &str = "KS_APP_FOLDER";

/// The folder of one kind, made when it is not there. `given` takes the place
/// of the system's own.
pub fn folder(app: &str, kind: &str, given: Option<&Path>) -> Checked<PathBuf> {
    if app.is_empty() || !app.split('/').all(plain) {
        return Err("KS_APP_NAME");
    }
    let set = variable("KSCRIPT_APP_DATA");
    let (base, last) = match given.map(Path::to_path_buf).or(set) {
        Some(base) => (Some(base), kind),
        None => system(kind),
    };
    if !["config", "data", "cache", "state", "logs"].contains(&kind) {
        return Err("KS_ARGUMENT");
    }
    let base = base.filter(|base| base.is_absolute()).ok_or(TAKEN)?;
    // Up to here a link is one that the person made. Below it there is none.
    fs::create_dir_all(&base).map_err(|_| TAKEN)?;
    let mut path = base.canonicalize().map_err(|_| TAKEN)?;
    for part in app.split('/') {
        path.push(part);
        make(&path)?;
    }
    claim(&path)?;
    if !last.is_empty() {
        path.push(last);
        make(&path)?;
        claim(&path)?;
    }
    // A disk that takes `Notes` for `notes` has one name for it, which is the
    // one to compare with other paths.
    path.canonicalize().map_err(|_| TAKEN)
}

/// A folder of the person's own that a flag names, such as
/// `--read known:downloads`. Only the person who types the flag gives it.
pub fn known(name: &str) -> Option<PathBuf> {
    let home = variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let (setting, usual) = match name {
        "home" => return Some(home),
        "desktop" => ("XDG_DESKTOP_DIR", "Desktop"),
        "documents" => ("XDG_DOCUMENTS_DIR", "Documents"),
        "downloads" => ("XDG_DOWNLOAD_DIR", "Downloads"),
        "music" => ("XDG_MUSIC_DIR", "Music"),
        "pictures" => ("XDG_PICTURES_DIR", "Pictures"),
        "videos" => ("XDG_VIDEOS_DIR", "Videos"),
        _ => return None,
    };
    // macOS calls the folder of videos Movies.
    let usual = match usual {
        "Videos" if cfg!(target_os = "macos") => "Movies",
        other => other,
    };
    // Linux lets a person move and rename these, and says so in this file.
    let moved = (!cfg!(any(windows, target_os = "macos")))
        .then(|| {
            let config = variable("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
            let text = fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
            let line = text
                .lines()
                .find_map(|line| line.trim().strip_prefix(setting)?.strip_prefix("=\""))?;
            let path = line.strip_suffix('"')?;
            let path = match path.strip_prefix("$HOME/") {
                Some(below) => home.join(below),
                None => PathBuf::from(path),
            };
            // The home folder stands for "none" there.
            (path.is_absolute() && path != home).then_some(path)
        })
        .flatten();
    Some(moved.unwrap_or_else(|| home.join(usual)))
}

fn variable(name: &str) -> Option<PathBuf> {
    let value = std::env::var_os(name).filter(|value| !value.is_empty());
    value.map(PathBuf::from)
}

/// Where the system keeps folders of this kind, and a last part below the name.
fn system(kind: &str) -> (Option<PathBuf>, &'static str) {
    let home = |rest: &str| variable("HOME").map(|home| home.join(rest));
    if cfg!(windows) {
        return match kind {
            "config" => (variable("APPDATA"), ""),
            "cache" => (variable("LOCALAPPDATA"), "Cache"),
            "state" => (variable("LOCALAPPDATA"), "State"),
            "logs" => (variable("LOCALAPPDATA"), "Logs"),
            _ => (variable("LOCALAPPDATA"), ""),
        };
    }
    if cfg!(target_os = "macos") {
        let folder = match kind {
            "cache" => "Library/Caches",
            "logs" => "Library/Logs",
            _ => "Library/Application Support",
        };
        return (home(folder), "");
    }
    let (name, folder, last) = match kind {
        "config" => ("XDG_CONFIG_HOME", ".config", ""),
        "cache" => ("XDG_CACHE_HOME", ".cache", ""),
        "state" => ("XDG_STATE_HOME", ".local/state", ""),
        "logs" => ("XDG_STATE_HOME", ".local/state", "logs"),
        _ => ("XDG_DATA_HOME", ".local/share", ""),
    };
    // The standard says to pass over one that is not absolute.
    let set = variable(name).filter(|path| path.is_absolute());
    (set.or_else(|| home(folder)), last)
}

/// A folder that only this user may look into, or the one that is there.
fn make(path: &Path) -> Checked<()> {
    #[cfg(unix)]
    let made =
        std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(path);
    #[cfg(not(unix))]
    let made = fs::create_dir(path);
    match made {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(TAKEN),
        Err(_) if !metadata(path).is_ok_and(|meta| meta.is_dir()) => Err(TAKEN),
        _ => Ok(()),
    }
}

/// Only a folder that KScript made, or an empty one, is the application's. One
/// that another program filled under this name stays as it is.
fn claim(path: &Path) -> Checked<()> {
    let marker = path.join(MARKER);
    let marked = || metadata(&marker).is_ok_and(|found| found.regular());
    if marked() {
        return Ok(());
    }
    let mut found = fs::read_dir(path).map_err(|_| TAKEN)?;
    if found.next().is_none() {
        match fs::File::create_new(&marker) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err("KS_IO"),
            _ => {}
        }
    }
    // Another start of the application can have been faster.
    marked().then_some(()).ok_or(TAKEN)
}

#[cfg(test)]
mod tests;
