//! What a person names their proxy and its certificates by, for the downloads of
//! KScript. The names come from the environment of the process only, never from
//! a project's files, and nothing else of it reaches a downloader.
use std::{ffi::OsString, fs::File, path::PathBuf};

pub(crate) const PASSED: [&str; 6] = [
    "https_proxy",
    "HTTPS_PROXY",
    "no_proxy",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "CURL_CA_BUNDLE",
];

/// The test runner sets this for the programs that it starts.
pub(crate) const NO_DOWNLOADS: &str = "KSCRIPT_NO_DOWNLOADS";

/// The certificate file that the person named and the name they used, taken in
/// curl's own order. An empty value names none. One that cannot be read stops
/// the download: curl must not fall back to another set.
pub(crate) fn certificates(
    value: impl Fn(&str) -> Option<OsString>,
) -> Result<Option<(&'static str, PathBuf)>, &'static str> {
    let names = [
        (
            "CURL_CA_BUNDLE",
            text!("CURL_CA_BUNDLE names a file that is missing or cannot be read"),
        ),
        (
            "SSL_CERT_FILE",
            text!("SSL_CERT_FILE names a file that is missing or cannot be read"),
        ),
    ];
    for (name, unreadable) in names {
        let Some(file) = value(name).filter(|value| !value.is_empty()) else {
            continue;
        };
        let read = File::open(&file).and_then(|file| file.metadata());
        if !read.is_ok_and(|found| found.is_file()) {
            return Err(unreadable);
        }
        // The downloader is started in another folder.
        let whole = std::path::absolute(file).map_err(|_| unreadable)?;
        return Ok(Some((name, whole)));
    }
    Ok(None)
}

/// What the bootstrap of `kscript update` is given. On Unix it starts with an
/// empty environment and gets the names that are set. On Windows it has the
/// environment already, and `install.ps1` reads the certificate file from
/// CURL_CA_BUNDLE alone.
pub(crate) fn for_update(
    windows: bool,
    value: impl Fn(&str) -> Option<OsString>,
) -> Result<Vec<(&'static str, OsString)>, &'static str> {
    let file = certificates(&value)?;
    if windows {
        let file = file.map(|(_, file)| ("CURL_CA_BUNDLE", file.into_os_string()));
        return Ok(file.into_iter().collect());
    }
    let given = |name| {
        let whole = file.as_ref().filter(|(chosen, _)| *chosen == name);
        let found = whole.map(|(_, file)| file.clone().into_os_string());
        Some((name, found.or_else(|| value(name))?))
    };
    Ok(PASSED.into_iter().filter_map(given).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_is_given_the_six_names_and_no_other() {
        // Every name is set, and both certificate names name this file.
        let file = std::env::current_exe().unwrap().into_os_string();
        let all = |_: &str| Some(file.clone());
        let names = |windows| -> Vec<_> {
            let given = for_update(windows, all).unwrap();
            given.into_iter().map(|(name, _)| name).collect()
        };
        assert_eq!(names(false), PASSED);
        assert_eq!(names(true), ["CURL_CA_BUNDLE"]);
        assert_eq!(for_update(false, |_| None), Ok(Vec::new()));
        // Windows takes the file of either name.
        let other = |name: &str| (name == "SSL_CERT_FILE").then(|| file.clone());
        let given = for_update(true, other).unwrap();
        assert_eq!(given, [("CURL_CA_BUNDLE", file.clone())]);
    }

    #[test]
    fn an_unreadable_certificate_file_stops_an_update() {
        let missing = |name: &str| (name == "SSL_CERT_FILE").then(|| "/no/such/file".into());
        for windows in [false, true] {
            let refused = for_update(windows, missing).unwrap_err();
            assert!(refused.starts_with("SSL_CERT_FILE"), "{refused}");
        }
    }
}
