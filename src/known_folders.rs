//! The folders that a person knows by name, as in `--read known:downloads`.
//! Only the command line names one. They are found as a window program finds
//! them (docs/desktop.md), so a moved or renamed one is not missed.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn variable(name: &str) -> Option<PathBuf> {
    let value = env::var_os(name).filter(|value| !value.is_empty());
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

/// `None` for a name that is none of these, and for a folder that is not set up.
pub(crate) fn folder(name: &str) -> Option<PathBuf> {
    let home = variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    if name == "home" {
        return Some(home);
    }
    // The name below the home folder, on Linux in `user-dirs.dirs`, and on
    // Windows in the registry.
    let (plain, linux, windows) = match name {
        "desktop" => ("Desktop", "XDG_DESKTOP_DIR", "Desktop"),
        "documents" => ("Documents", "XDG_DOCUMENTS_DIR", "Personal"),
        "downloads" => (
            "Downloads",
            "XDG_DOWNLOAD_DIR",
            "{374DE290-123F-4565-9164-39C4925E467B}",
        ),
        "music" => ("Music", "XDG_MUSIC_DIR", "My Music"),
        "pictures" => ("Pictures", "XDG_PICTURES_DIR", "My Pictures"),
        "videos" if cfg!(target_os = "macos") => ("Movies", "", ""),
        "videos" => ("Videos", "XDG_VIDEOS_DIR", "My Video"),
        _ => return None,
    };
    let moved = if cfg!(windows) {
        in_registry(&home, windows)
    } else if cfg!(target_os = "macos") {
        None
    } else {
        let file = home.join(".config/user-dirs.dirs");
        fs::read_to_string(file)
            .ok()
            .and_then(|text| in_user_dirs(&text, &home, linux))
    };
    let found = moved.unwrap_or_else(|| home.join(plain));
    // One that is switched off points at the home folder, which is far more
    // than its name says.
    (found != home).then_some(found)
}

/// A line such as `XDG_DOCUMENTS_DIR="$HOME/Dokumente"`.
fn in_user_dirs(text: &str, home: &Path, name: &str) -> Option<PathBuf> {
    let line = text
        .lines()
        .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix('='))?;
    let path = line.trim().strip_prefix('"')?.strip_suffix('"')?;
    match path.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
        None => Some(PathBuf::from(path)).filter(|path| path.is_absolute()),
    }
}

/// Windows can have the folder elsewhere, for one in OneDrive.
#[cfg(windows)]
fn in_registry(home: &Path, name: &str) -> Option<PathBuf> {
    let system = variable("SystemRoot")?;
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
    let output = std::process::Command::new(system.join(r"System32\reg.exe"))
        .args(["query", key, "/v", name])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let value = text
        .lines()
        .find_map(|line| Some(line.split_once("REG_")?.1.split_once("    ")?.1.trim()))?;
    let path = match value.strip_prefix("%USERPROFILE%") {
        Some(rest) => home.join(rest.trim_start_matches('\\')),
        None => PathBuf::from(value),
    };
    path.is_absolute().then_some(path)
}

#[cfg(not(windows))]
fn in_registry(_: &Path, _: &str) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_folder_is_read_from_the_settings_of_the_desktop() {
        let home = Path::new("/home/joan");
        let text = "# one\nXDG_DOWNLOAD_DIR=\"$HOME/Herunter\"\nXDG_MUSIC_DIR=\"/media/music\"\n\
            XDG_DESKTOP_DIR=\"$HOME/\"\nXDG_VIDEOS_DIR=\"relative\"\n";
        let found = |name| in_user_dirs(text, home, name);
        assert_eq!(found("XDG_DOWNLOAD_DIR"), Some(home.join("Herunter")));
        assert_eq!(found("XDG_MUSIC_DIR"), Some("/media/music".into()));
        // Switched off: the home folder itself, which `folder` refuses.
        assert_eq!(found("XDG_DESKTOP_DIR"), Some(home.join("")));
        assert_eq!(found("XDG_VIDEOS_DIR"), None);
        assert_eq!(found("XDG_PICTURES_DIR"), None);
    }
}
