//! `kscript check FILE --fix`: makes the changes that the compiler is certain
//! of, and checks again until none is left. Any other mistake is reported as
//! without it.
use crate::{Result, codes, in_place, json::json, modules::mistakes};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// One change can uncover the next mistake. Ends a run that never settles.
const ROUNDS: usize = 100;

pub(crate) fn run(entry: &Path, check: &mut dyn FnMut() -> Result<Value>) -> Result<Value> {
    let entry = entry.canonicalize().unwrap_or_default();
    let folder = entry.parent().unwrap_or(&entry);
    // The project of the program, or its folder when it has none.
    let root = folder
        .ancestors()
        .find(|dir| dir.join("kscript.json").is_file())
        .unwrap_or(folder);
    let mut fixed = vec![];
    let mut left: BTreeSet<PathBuf> = BTreeSet::new();
    for _ in 0..ROUNDS {
        let mut first = match check() {
            Ok(mut done) => {
                done["fixed"] = json!(fixed);
                return Ok(done);
            }
            Err(first) => first,
        };
        let mut files: BTreeMap<PathBuf, Vec<Value>> = BTreeMap::new();
        for mut mistake in mistakes::split(first.clone()).0 {
            codes::enrich(&mut mistake);
            let path = PathBuf::from(mistake["file"].as_str().unwrap_or_default());
            if mistake["certain"] == true && !left.contains(&path) && own(root, &path) {
                files.entry(path).or_default().push(mistake);
            }
        }
        let before = fixed.len();
        for (path, mistakes) in files {
            match mend(&path, mistakes) {
                Ok(done) => fixed.extend(done),
                // Another program changed it, or it cannot be written.
                Err(error) => {
                    left.insert(path.clone());
                    eprintln!(
                        "{}: {}",
                        crate::terminal::clean(&codes::shorten(&path.to_string_lossy())),
                        error["message"].as_str().unwrap_or_default()
                    );
                }
            }
        }
        if fixed.len() == before {
            first["fixed"] = json!(fixed);
            return Err(first);
        }
    }
    check()
}

/// A source of this project, and not of a library that was installed for it.
fn own(root: &Path, path: &Path) -> bool {
    let Ok(real) = path.canonicalize() else {
        return false;
    };
    let Ok(within) = real.strip_prefix(root) else {
        return false;
    };
    let other = |name: &std::ffi::OsStr| {
        let name = name.to_string_lossy();
        name.starts_with('.') || matches!(&*name, "target" | "node_modules")
    };
    let folders = real.ancestors().skip(1);
    !within.iter().any(other)
        && !folders
            .flat_map(in_place::installed)
            .any(|library| real.starts_with(library))
}

/// Makes the changes to one file, and tells what each of them was.
fn mend(path: &Path, mut mistakes: Vec<Value>) -> Result<Vec<Value>> {
    let (before, meta) = in_place::read(path)?;
    mistakes.sort_by_key(|mistake| mistake["start"].as_u64());
    let (mut after, mut end, mut done) = (String::new(), 0, vec![]);
    for mistake in mistakes {
        // The mistake was read from the file, which can be another by now.
        let Some(edit) = crate::fixes::edit(&before, &mistake) else {
            continue;
        };
        if edit.start < end || mistake["edits"][0] != edit.json() {
            continue;
        }
        let old = &before[edit.start..edit.end];
        done.push(json!({
            "code":mistake["code"],"file":mistake["file"],"span":mistake["span"],
            "from":old,"to":edit.text
        }));
        after += &before[end..edit.start];
        after += &edit.text;
        end = edit.end;
    }
    after += &before[end..];
    if !done.is_empty() {
        in_place::write(path, &before, &after, &meta)?;
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::own;
    use std::fs;

    #[test]
    fn an_installed_library_is_not_the_projects_own() {
        let name = format!("ks-mend-{}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        for folder in ["app/lib/mine", "app/lib/theirs", "app/.hidden"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let app = root.join("app");
        let manifest =
            r#"{"dependencies":{"a":{"path":"lib/mine"},"b":{"path":"lib/theirs","pin":"x"}}}"#;
        fs::write(app.join("kscript.json"), manifest).unwrap();
        let of = |file: &str| {
            let path = app.join(file);
            fs::write(&path, "echo 1\n").unwrap();
            own(&app, &path)
        };
        let found = [
            "main.kscript",
            "lib/mine/a.kscript",
            "lib/theirs/a.kscript",
            ".hidden/a.kscript",
            "../outside.kscript",
        ]
        .map(of);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(found, [true, true, false, false, false]);
    }
}
