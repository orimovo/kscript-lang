//! `kscript lib add acme/slugs@COMMIT`: the files of one commit of a GitHub
//! repository, kept in the project and locked by their digest. Only the
//! manifest, the sources that it names and LICENSE are fetched. Nothing of the
//! package runs, and it gets no right.
use super::*;

const SOURCE: usize = 256 * 1024;

pub(super) fn add(
    root: &Path,
    id: &str,
    commit: &str,
    fetch: &dyn Fn(&str, usize) -> Option<Vec<u8>>,
) -> Result<Value> {
    // Checked before any request: both become part of the address.
    let any = json!({"version":"0.0.0","commit":commit,"sha256":"0".repeat(64)});
    if !publisher::line(id, &any) {
        return Err(error(
            "KS_USAGE",
            "Give owner/repository@ and the 40 characters of a commit, in lower case",
        ));
    }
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
    let kept = at.with_extension("old");
    if at.exists() {
        regular(&at)?;
        fs::rename(&at, &kept).map_err(|_| denied())?;
    }
    let mut written = || -> Result<()> {
        let libraries = root.join("libraries");
        if libraries.exists() && !regular(&libraries)?.is_dir() {
            return Err(denied());
        }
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
        let _ = fs::rename(&kept, &at);
    })?;
    let _ = fs::remove_dir_all(&kept);
    Ok(json!({"package":id,"version":info["version"],"commit":commit,"sha256":line["sha256"]}))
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
}
