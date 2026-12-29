//! `kscript lib add acme/slugs@COMMIT`, or a version or a tag in its place:
//! the files of one commit of a GitHub repository, kept in the project and
//! locked by their digest. Only the
//! manifest, the sources that it names and LICENSE are fetched. Nothing of the
//! package runs, and it gets no right.
use super::change::Change;
use super::*;
use crate::version::Version;
use std::collections::BTreeMap;

const SOURCE: usize = 256 * 1024;
/// The list of the tags and branches of one repository.
const REFS: usize = 4 * 1024 * 1024;

/// The commit that `selector` stands for, and the version that it asked for.
struct Chosen {
    commit: String,
    version: Option<Version>,
}

fn missing(id: &str, message: &str) -> Value {
    let mut e = error("KS_PACKAGE_VERSION", message);
    e["package"] = json!(id);
    e
}

fn hash(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `latest`, `1` or `1.2`: the numbers that a version has to start with.
fn series(selector: &str) -> Option<Vec<&str>> {
    if matches!(selector, "latest" | "stable") {
        return Some(vec![]);
    }
    let selector = selector.strip_prefix('v').unwrap_or(selector);
    let parts: Vec<&str> = selector.split('.').collect();
    let number = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (parts.len() < 3 && parts.iter().all(number)).then_some(parts)
}

/// Each tag of a `git-upload-pack` advertisement with the commit that it
/// names. An annotated tag is followed by what it points to, as `NAME^{}`.
fn tags(listed: &[u8]) -> Option<BTreeMap<String, String>> {
    let mut tags = BTreeMap::new();
    let mut rest = listed;
    let mut ended = false;
    while !rest.is_empty() {
        let length = std::str::from_utf8(rest.get(..4)?).ok()?;
        let length = usize::from_str_radix(length, 16).ok()?;
        if length == 0 {
            ended = true;
            rest = &rest[4..];
            continue;
        }
        let line = rest.get(4..length)?;
        rest = &rest[length..];
        ended = false;
        // The first ref carries what the server can do, after a zero.
        let line = line.split(|&b| b == 0).next()?;
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        let Some((commit, name)) = line.trim_end().split_once(' ') else {
            continue;
        };
        let Some(name) = name.strip_prefix("refs/tags/") else {
            continue;
        };
        if !hash(commit) {
            return None;
        }
        match name.strip_suffix("^{}") {
            // The commit of an annotated tag replaces the tag itself.
            Some(name) => {
                tags.insert(name.to_owned(), commit.to_owned());
            }
            None => {
                tags.entry(name.to_owned())
                    .or_insert_with(|| commit.to_owned());
            }
        }
    }
    // A list that was cut short has no end, and might lack the newest tag.
    ended.then_some(tags)
}

/// A commit stands for itself. A version, a series or `latest` picks a tag
/// `1.2.3` or `v1.2.3`, never a release candidate unless it is named. Any
/// other word is the name of a tag. A branch is never followed.
fn choose(id: &str, selector: &str, fetch: &Fetch<'_>) -> Result<Chosen> {
    if hash(selector) {
        return Ok(Chosen {
            commit: selector.to_owned(),
            version: None,
        });
    }
    let url = format!("https://github.com/{id}.git/info/refs?service=git-upload-pack");
    let tags = fetch(&url, REFS)
        .and_then(|listed| tags(&listed))
        .ok_or_else(|| missing(id, "Could not read the tags of the repository"))?;
    let exact = Version::parse(selector).ok();
    let series = series(selector);
    if exact.is_none() && series.is_none() {
        let commit = tags.get(selector).ok_or_else(|| {
            missing(
                id,
                "The repository has no tag of this name. A commit is its 40 characters, and a branch is never followed",
            )
        })?;
        return Ok(Chosen {
            commit: commit.clone(),
            version: None,
        });
    }
    let fits = |version: &Version| match (&exact, &series) {
        (Some(exact), _) => version.compare(exact).is_eq(),
        (None, Some(series)) => {
            let text = version.text.split('+').next().unwrap_or_default();
            !text.contains('-') && series.iter().zip(text.split('.')).all(|(a, b)| *a == b)
        }
        (None, None) => false,
    };
    let mut found: Vec<(Version, &String)> = tags
        .iter()
        .filter_map(|(name, commit)| Some((Version::parse(name).ok()?, commit)))
        .filter(|(version, _)| fits(version))
        .collect();
    found.sort_by(|a, b| a.0.compare(&b.0));
    let Some((version, commit)) = found.pop() else {
        return Err(missing(id, "The repository has no tag of such a version"));
    };
    if found
        .last()
        .is_some_and(|(other, at)| other.compare(&version).is_eq() && *at != commit)
    {
        return Err(missing(
            id,
            "Two tags of this version point to different commits. Name the commit",
        ));
    }
    Ok(Chosen {
        commit: commit.clone(),
        version: Some(version),
    })
}

type Fetch<'a> = dyn Fn(&str, usize) -> Option<Vec<u8>> + 'a;

pub(super) fn add(root: &Path, id: &str, selector: &str, fetch: &Fetch<'_>) -> Result<Value> {
    // Checked before any request: the name becomes part of the address.
    let any = json!({"version":"0.0.0","commit":"0".repeat(40),"sha256":"0".repeat(64)});
    if !publisher::line(id, &any) {
        return Err(error(
            "KS_USAGE",
            "Give owner/repository@ and a version, a tag or the 40 characters of a commit",
        ));
    }
    let chosen = choose(id, selector, fetch)?;
    let commit = chosen.commit.as_str();
    let get = |file: &str, limit: usize| {
        let url = format!("https://raw.githubusercontent.com/{id}/{commit}/{file}");
        fetch(&url, limit)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| {
                let mut e = error(
                    "KS_PACKAGE_VERSION",
                    "That commit has no such file, or it could not be fetched",
                );
                e["package"] = json!(id);
                e["file"] = json!(file);
                e
            })
    };
    let manifest = get("kscript.json", 65536)?;
    let info: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
    if info["name"] != id {
        return Err(install::conflict(id, install::CHANGED));
    }
    if let Some(wanted) = &chosen.version {
        let says = info["version"]
            .as_str()
            .and_then(|v| Version::parse(v).ok());
        if says.is_none_or(|says| !says.compare(wanted).is_eq()) {
            return Err(missing(
                id,
                "The kscript.json at this tag names another version",
            ));
        }
    }
    let names = part_names(&info)?;
    let source = get("src/index.kscript", SOURCE)?;
    let mut parts = vec![];
    for name in &names {
        parts.push(get(name, SOURCE)?);
    }
    let line = json!({
        "version": info["version"],
        "commit": commit,
        "sha256": publisher::sha256(&digest(&manifest), &package_digest(&source, &parts)),
    });
    if !publisher::line(id, &line) {
        return Err(manifest_error());
    }
    let license = get("LICENSE", 65536).ok();

    // As every command that changes the libraries of the project.
    let _change = Change::begin(root)?;

    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let mut data = install::manifest(root, &app)?;
    let at = root.join(publisher::folder(id));
    let old = data["dependencies"][id].clone();
    if app.dependencies.contains_key(id) {
        if old["commit"] == commit {
            // The folder went: the same bytes come back, or none do.
            if at.exists() {
                return Err(install::conflict(id, install::CHANGED));
            }
            if old["sha256"] != line["sha256"] {
                return Err(error(
                    "KS_LOCK_DRIFT",
                    "That commit no longer has the bytes of the line",
                ));
            }
        } else if chosen.version.is_some() && old["version"] == line["version"] {
            // A release does not change. Somebody moved its tag.
            return Err(error(
                "KS_LOCK_DRIFT",
                "The tag of this version points to another commit than your line",
            ));
        } else if old.as_object().is_none_or(|line| {
            !line
                .keys()
                .all(|key| matches!(key.as_str(), "version" | "commit" | "sha256"))
        }) {
            // New code would run under rights given to the old.
            return Err(error(
                "KS_PACKAGE_CONFLICT",
                "This line holds rights. Remove it, add the new commit, read the code and write them again",
            ));
        }
    } else if at.exists() {
        return Err(install::conflict(id, install::CHANGED));
    }
    let libraries = root.join("libraries");
    if libraries.symlink_metadata().is_ok() && !regular(&libraries)?.is_dir() {
        return Err(denied());
    }
    // No package has a folder that starts with a dot.
    let kept = root.join(publisher::folder(id).replacen(
        "libraries/",
        &format!("libraries/.{}-", std::process::id()),
        1,
    ));
    let moved = at.symlink_metadata().is_ok();
    if moved {
        unchanged(&at, &old)?;
        if kept.symlink_metadata().is_ok() {
            return Err(install::conflict(id, install::CHANGED));
        }
        fs::rename(&at, &kept).map_err(|_| denied())?;
    }
    let mut written = || -> Result<()> {
        fs::create_dir_all(at.join("src")).map_err(|_| denied())?;
        let mut files = vec![("kscript.json", &manifest), ("src/index.kscript", &source)];
        files.extend(names.iter().copied().zip(&parts));
        files.extend(license.as_ref().map(|text| ("LICENSE", text)));
        for (name, text) in files {
            fs::File::create_new(at.join(name))
                .and_then(|mut file| file.write_all(text.as_bytes()))
                .map_err(|_| denied())?;
        }
        // A restored line stays as it is, with its rights.
        if old["commit"] != commit {
            data["dependencies"][id] = line.clone();
        }
        install::publish(root, &data, &[])
    };
    written().inspect_err(|_| {
        let _ = fs::remove_dir_all(&at);
        if moved {
            let _ = fs::rename(&kept, &at);
        }
    })?;
    // Only what this run set aside.
    if moved {
        let _ = fs::remove_dir_all(&kept);
    }
    Ok(json!({"package":id,"version":info["version"],"commit":commit,"sha256":line["sha256"]}))
}

/// A folder that moves to another commit is still what the line locks, and
/// holds nothing of the person's own that would go with it.
fn unchanged(at: &Path, line: &Value) -> Result<()> {
    let edited = || {
        error(
            "KS_PACKAGE_CONFLICT",
            "The folder of this package was changed. Move your changes away first",
        )
    };
    if !regular(at)?.is_dir() || !regular(&at.join("src"))?.is_dir() {
        return Err(edited());
    }
    let text = |name: &str| read(&at.join(name), &mut (4 * 1024 * 1024)).map_err(|_| edited());
    let manifest = fs::read_to_string(at.join("kscript.json")).map_err(|_| edited())?;
    let info: Value = serde_json::from_str(&manifest).map_err(|_| edited())?;
    let names = part_names(&info)?;
    let parts = names
        .iter()
        .map(|name| text(name))
        .collect::<Result<Vec<_>>>()?;
    let code = package_digest(&text("src/index.kscript")?, &parts);
    if line["sha256"] != publisher::sha256(&digest(&manifest), &code) {
        return Err(edited());
    }
    for folder in ["", "src"] {
        for entry in fs::read_dir(at.join(folder)).map_err(|_| edited())? {
            let name = entry.map_err(|_| edited())?.file_name();
            let name = name.to_str().ok_or_else(edited)?;
            let ours = match folder {
                "" => matches!(name, "kscript.json" | "LICENSE" | "src"),
                _ => name == "index.kscript" || names.contains(&&*format!("src/{name}")),
            };
            if !ours {
                return Err(edited());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_of_a_package_is_kept_with_its_digest_and_no_right() {
        let root = std::env::temp_dir().join(format!("ks-published-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{}}"#,
        )
        .unwrap();
        let commit = "a".repeat(40);
        let files = |url: &str, _: usize| {
            assert!(url.starts_with("https://raw.githubusercontent.com/acme/slugs/"));
            let text = match url.rsplit_once(&"a".repeat(40))?.1 {
                "/kscript.json" => {
                    r#"{"schemaVersion":1,"name":"acme/slugs","kind":"library","version":"1.2.0",
                    "exports":{".":"src/index.kscript"},"capabilities":[],"dependencies":{}}"#
                }
                "/src/index.kscript" => "export fn one(): int => 1\n",
                _ => return None,
            };
            Some(text.as_bytes().to_vec())
        };
        let added = add(&root, "acme/slugs", &commit, &files);
        fs::remove_dir_all(root.join("libraries/acme.slugs")).unwrap();
        let restored = add(&root, "acme/slugs", &commit, &files);
        let newer = "b".repeat(40);
        let changed = |url: &str, limit: usize| files(&url.replace(&newer, &commit), limit);
        let updated = add(&root, "acme/slugs", &newer, &changed);
        let manifest = fs::read_to_string(root.join("kscript.json")).unwrap();
        let again = add(&root, "acme/slugs", &newer, &changed);
        let other = add(&root, "kscript/slugs", &commit, &|_, _| {
            panic!("no request")
        });
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(added.unwrap()["version"], "1.2.0");
        assert!(
            restored.is_ok() && updated.is_ok(),
            "{restored:?} {updated:?}"
        );
        assert!(manifest.contains(&newer) && !manifest.contains("\"host\""));
        assert!(again.is_err() && other.is_err());
    }

    #[test]
    fn a_project_that_another_command_changes_is_left_alone() {
        let root = std::env::temp_dir().join(format!("ks-published-busy-{}", std::process::id()));
        fs::create_dir_all(root.join("libraries/.change")).unwrap();
        let manifest = r#"{"schemaVersion":1,"dependencies":{}}"#;
        fs::write(root.join("kscript.json"), manifest).unwrap();
        let held = fs::File::create(root.join("libraries/.change/lock")).unwrap();
        held.lock().unwrap();
        let added = add(&root, "acme/slugs", &"a".repeat(40), &package("acme/slugs"));
        let after = fs::read_to_string(root.join("kscript.json")).unwrap();
        drop(held);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(added.unwrap_err()["code"], "KS_PACKAGE_CONFLICT");
        assert_eq!(after, manifest);
    }

    fn package(id: &str) -> impl Fn(&str, usize) -> Option<Vec<u8>> {
        let id = id.to_owned();
        move |url: &str, _: usize| {
            let text = match url.rsplit_once('/')?.1 {
                "kscript.json" => format!(
                    r#"{{"schemaVersion":1,"name":"{id}","kind":"library","version":"1.0.0",
                    "exports":{{".":"src/index.kscript"}},"capabilities":[],"dependencies":{{}}}}"#
                ),
                "index.kscript" => "export fn one(): int => 1\n".into(),
                _ => return None,
            };
            Some(text.into_bytes())
        }
    }

    #[test]
    fn no_folder_but_the_packages_own_is_set_aside_or_removed() {
        let root = std::env::temp_dir().join(format!("ks-published-old-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{}}"#,
        )
        .unwrap();
        let (first, second) = ("a".repeat(40), "b".repeat(40));
        let (slugs, old) = (package("acme/slugs"), package("acme/old"));
        add(&root, "acme/old", &first, &old).unwrap();
        let other = root.join("libraries/acme.old/src/index.kscript");
        add(&root, "acme/slugs", &first, &slugs).unwrap();
        add(&root, "acme/slugs", &second, &slugs).unwrap();
        assert!(other.exists());
        // A move that fails puts its own folder back and leaves the other.
        let wrong = |url: &str, limit: usize| {
            let mut bytes = slugs(url, limit)?;
            if url.ends_with("kscript.json") {
                let text = String::from_utf8(bytes).ok()?;
                bytes = text
                    .replace("\"dependencies\":{}", "\"dependencies\":{},\"commands\":{}")
                    .into_bytes();
            }
            Some(bytes)
        };
        let failed = add(&root, "acme/slugs", &first, &wrong);
        assert!(failed.is_err(), "{failed:?}");
        assert!(other.exists() && root.join("libraries/acme.slugs/kscript.json").exists());
        // A folder that somebody changed stays as they have it.
        let edited = root.join("libraries/acme.slugs/notes.txt");
        fs::write(&edited, "mine").unwrap();
        assert!(add(&root, "acme/slugs", &first, &slugs).is_err());
        assert_eq!(fs::read_to_string(&edited).unwrap(), "mine");
        fs::remove_file(&edited).unwrap();
        let source = root.join("libraries/acme.slugs/src/index.kscript");
        fs::write(&source, "export fn one(): int => 2\n").unwrap();
        assert!(add(&root, "acme/slugs", &first, &slugs).is_err());
        assert!(fs::read_to_string(&source).unwrap().contains("=> 2"));
        let left = fs::read_dir(root.join("libraries")).unwrap().count();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(left, 2);
    }

    fn pkt(line: &str) -> String {
        format!("{:04x}{line}", line.len() + 4)
    }

    /// What GitHub answers for the refs of a repository with these tags.
    fn advertisement(tags: &[(&str, char)]) -> String {
        let commit = |c: char| c.to_string().repeat(40);
        let mut text = pkt("# service=git-upload-pack\n") + "0000";
        text += &pkt(&format!("{} HEAD\0caps\n", commit('f')));
        text += &pkt(&format!("{} refs/heads/main\n", commit('f')));
        for (name, at) in tags {
            text += &pkt(&format!("{} refs/tags/{name}\n", commit(*at)));
        }
        text + "0000"
    }

    const TAGS: &[(&str, char)] = &[
        ("v1.2.0", '1'),
        ("v1.10.0", '2'),
        ("1.10.3", '3'),
        ("v2.0.0", '4'),
        ("v2.1.0-rc.1", '5'),
        ("annotated", 'a'),
        ("annotated^{}", '6'),
        ("v3.0.0", '7'),
        ("3.0.0", '8'),
    ];

    fn chosen(selector: &str, listed: &str) -> Option<char> {
        let fetch = {
            let listed = listed.to_owned();
            move |url: &str, _: usize| {
                assert_eq!(
                    url,
                    "https://github.com/acme/slugs.git/info/refs?service=git-upload-pack"
                );
                Some(listed.clone().into_bytes())
            }
        };
        let found = choose("acme/slugs", selector, &fetch).ok()?;
        found.commit.chars().next()
    }

    #[test]
    fn a_version_a_series_or_a_tag_names_one_commit() {
        let listed = advertisement(TAGS);
        for (selector, commit) in [
            ("1.2.0", '1'),
            ("v1.2.0", '1'),
            ("1", '3'),
            ("1.10", '3'),
            ("1.2", '1'),
            ("2", '4'),
            ("2.1.0-rc.1", '5'),
            ("annotated", '6'),
        ] {
            assert_eq!(chosen(selector, &listed), Some(commit), "{selector}");
        }
        // No such version or tag, a branch, or two tags that disagree.
        for selector in ["1.3", "2.1", "4", "main", "HEAD", "3.0.0", "3", "latest"] {
            assert_eq!(chosen(selector, &listed), None, "{selector}");
        }
        let plain = advertisement(&[("v1.0.0", '1'), ("v2.0.0-rc.1", '2')]);
        assert_eq!(chosen("latest", &plain), Some('1'));
        // A list that was cut off, or that is none, picks nothing.
        for broken in [
            &plain[..plain.len() - 4],
            &plain[..plain.len() - 30],
            "<html>",
            "",
            "zzzz",
            "0003",
            "ffff",
        ] {
            assert_eq!(chosen("latest", broken), None, "{broken:?}");
        }
        assert!(tags(&advertisement(&[]).into_bytes()).is_some_and(|t| t.is_empty()));
    }

    #[test]
    fn a_tag_is_pinned_and_one_that_moved_is_refused() {
        let root = std::env::temp_dir().join(format!("ks-published-tag-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{}}"#,
        )
        .unwrap();
        let repository = |tags: &'static [(&str, char)]| {
            let files = package("acme/slugs");
            move |url: &str, limit: usize| match url.ends_with("git-upload-pack") {
                true => Some(advertisement(tags).into_bytes()),
                false => files(url, limit),
            }
        };
        // The manifest of `package` says 1.0.0.
        let wrong = add(
            &root,
            "acme/slugs",
            "2.0.0",
            &repository(&[("v2.0.0", '1')]),
        );
        assert!(wrong.is_err() && !root.join("libraries/acme.slugs").exists());
        add(&root, "acme/slugs", "1", &repository(&[("v1.0.0", '1')])).unwrap();
        let before = fs::read_to_string(root.join("kscript.json")).unwrap();
        assert!(before.contains(&"1".repeat(40)) && !before.contains("v1.0.0"));
        let moved = add(
            &root,
            "acme/slugs",
            "1.0.0",
            &repository(&[("v1.0.0", '2')]),
        );
        let after = fs::read_to_string(root.join("kscript.json")).unwrap();
        let left = fs::read_dir(root.join("libraries")).unwrap().count();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(moved.unwrap_err()["code"], "KS_LOCK_DRIFT");
        assert_eq!((before, left), (after, 1));
    }
}
