use super::{MARKER, folder};
use std::fs;
use std::path::PathBuf;

/// A folder of this test alone, empty and gone with it.
struct Base(PathBuf);

impl Base {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let dir = dir.join(format!("kscript-apps-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    /// Windows takes no slash in a path that begins as this one does.
    fn at(&self, name: &str) -> PathBuf {
        let parts = name.split('/');
        parts.fold(self.0.clone(), |path, part| path.join(part))
    }

    fn of(&self, app: &str, kind: &str) -> Result<PathBuf, &'static str> {
        folder(app, kind, Some(&self.0))
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn each_application_and_kind_has_a_folder_of_its_own() {
    let base = Base::new("own");
    let config = base.of("acme/notes", "config").unwrap();
    assert_eq!(config, base.at("acme/notes/config"));
    assert!(config.join(MARKER).is_file());
    assert_eq!(base.of("acme/notes", "config"), Ok(config.clone()));
    assert_ne!(base.of("acme/notes", "data").unwrap(), config);
    assert_ne!(base.of("acme/other", "config").unwrap(), config);
    #[cfg(unix)]
    for made in ["acme", "acme/notes", "acme/notes/config"] {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(base.at(made)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o700);
    }
}

#[test]
fn a_folder_of_another_program_stays_as_it_is() {
    let base = Base::new("taken");
    let other = base.at("acme/notes");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("mail.db"), "theirs").unwrap();
    assert_eq!(base.of("acme/notes", "data"), Err("KS_APP_FOLDER"));
    assert_eq!(fs::read_dir(&other).unwrap().count(), 1);
    // An empty one is nobody's.
    fs::remove_file(other.join("mail.db")).unwrap();
    assert!(base.of("acme/notes", "data").is_ok());
    // A file has the name.
    fs::write(base.at("file"), "").unwrap();
    assert_eq!(base.of("file/notes", "data"), Err("KS_APP_FOLDER"));
}

#[test]
fn a_name_never_leads_out_of_the_folders() {
    let base = Base::new("names");
    for name in [
        "", "..", "a/..", "/a", "a//b", "a\\b", "con", "a/nul", "c:x", MARKER,
    ] {
        assert_eq!(base.of(name, "data"), Err("KS_APP_NAME"), "{name}");
    }
    assert_eq!(base.of("a/b", "../data"), Err("KS_ARGUMENT"));
    let near = PathBuf::from("here");
    assert_eq!(folder("a/b", "data", Some(&near)), Err("KS_APP_FOLDER"));
    assert_eq!(fs::read_dir(&base.0).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn a_link_below_the_folder_of_the_system_is_refused() {
    use std::os::unix::fs::symlink;
    let base = Base::new("links");
    let elsewhere = base.at("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, base.at("acme")).unwrap();
    assert_eq!(base.of("acme/notes", "data"), Err("KS_APP_FOLDER"));
    // A marker that is a link says nothing.
    fs::create_dir_all(base.at("b/notes")).unwrap();
    fs::write(base.at("real"), "").unwrap();
    symlink(base.at("real"), base.at("b/notes").join(MARKER)).unwrap();
    assert_eq!(base.of("b/notes", "data"), Err("KS_APP_FOLDER"));
    // The person's own link to another disk is followed.
    symlink(&elsewhere, base.at("disk")).unwrap();
    let made = folder("acme/notes", "data", Some(&base.at("disk"))).unwrap();
    assert_eq!(made, base.at("elsewhere/acme/notes/data"));
}
