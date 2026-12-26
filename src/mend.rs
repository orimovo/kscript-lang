//! `kscript check FILE --fix`: makes the changes that the compiler is certain
//! of, and checks again until none is left. Any other mistake is reported as
//! without it.
use crate::{Result, codes, in_place, json::json, modules::mistakes};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::Metadata,
    path::{Path, PathBuf},
};

/// One change can uncover the next mistake. Ends a run that never settles.
const ROUNDS: usize = 100;

pub(crate) fn run(named: &Path, check: &mut dyn FnMut() -> Result<Value>) -> Result<Value> {
    if in_place::named_link(named) {
        return in_place::read(named).and(Ok(Value::Null));
    }
    let entry = named.canonicalize().unwrap_or_default();
    let folder = entry.parent().unwrap_or(&entry);
    // The project of the program, or its folder when it has none.
    let root = folder
        .ancestors()
        .find(|dir| dir.join("kscript.json").is_file())
        .unwrap_or(folder);
    let mut fixed = vec![];
    let mut left: BTreeSet<PathBuf> = BTreeSet::new();
    // Each file as it was before the check that found its mistakes. Without
    // that text it is read, and the next check tells where they are in it.
    let mut texts: BTreeMap<PathBuf, (String, Metadata)> = BTreeMap::new();
    let mut rounds = 0;
    loop {
        // A program without mistakes can have warnings with a certain fix.
        let (mistakes, result) = match check() {
            Ok(done) => {
                let found = done["diagnostics"].as_array().into_iter().flatten();
                let certain = found.filter(|warning| warning["certain"] == true);
                (certain.cloned().collect(), Ok(done))
            }
            Err(first) => (mistakes::split(first.clone()).0, Err(first)),
        };
        let finish = |mut result: Result<Value>, fixed: &[Value]| {
            match &mut result {
                Ok(value) | Err(value) => value["fixed"] = json!(fixed),
            }
            result
        };
        if rounds == ROUNDS || result.is_ok() && mistakes.is_empty() {
            return finish(result, &fixed);
        }
        rounds += 1;
        let mut files: BTreeMap<PathBuf, Vec<Value>> = BTreeMap::new();
        for mut mistake in mistakes {
            codes::enrich(&mut mistake);
            let path = PathBuf::from(mistake["file"].as_str().unwrap_or_default());
            if mistake["certain"] == true && !left.contains(&path) && own(root, &path) {
                files.entry(path).or_default().push(mistake);
            }
        }
        let mut on = false;
        for (path, mistakes) in files {
            let known = texts.remove(&path);
            on |= known.is_none();
            let done = known.map_or(Ok(vec![]), |(before, meta)| {
                mend(&path, &before, &meta, mistakes)
            });
            let next = done.and_then(|done| {
                on |= !done.is_empty();
                fixed.extend(done);
                in_place::read(&path)
            });
            match next {
                Ok(text) => drop(texts.insert(path, text)),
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
        if !on {
            return finish(result, &fixed);
        }
    }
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
    let mut folders = real.ancestors().skip(1);
    !within.iter().any(other)
        && folders.all(|folder| {
            // One that cannot be read could name any folder.
            let libraries = in_place::installed(folder);
            libraries.is_ok_and(|all| !all.iter().any(|library| real.starts_with(library)))
        })
}

/// Makes the changes to one file, and tells what each of them was.
fn mend(
    path: &Path,
    before: &str,
    meta: &Metadata,
    mut mistakes: Vec<Value>,
) -> Result<Vec<Value>> {
    mistakes.sort_by_key(|mistake| mistake["start"].as_u64());
    let (mut after, mut end, mut done) = (String::new(), 0, vec![]);
    for mistake in mistakes {
        let Some(edit) = crate::fixes::edit(before, &mistake) else {
            continue;
        };
        if edit.start < end {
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
        in_place::write(path, before, &after, meta)?;
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::{own, run};
    use crate::json::json;
    use std::fs;

    /// Whoever saves the file while it is checked keeps what was written.
    #[test]
    fn a_file_that_changes_during_the_check_is_corrected_where_it_is_wrong() {
        let name = format!("ks-mend-late-{}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("main.kscript");
        fs::write(&path, "echo a->size()\n").unwrap();
        let mut saved = false;
        let result = run(&path, &mut || {
            let text = fs::read_to_string(&path).unwrap();
            let Some(start) = text.find("->size()") else {
                return Ok(json!({}));
            };
            if !std::mem::replace(&mut saved, true) {
                fs::write(&path, format!("// First\n{text}")).unwrap();
            }
            Err(json!({
                "code":"KS_METHOD","file":path.to_str().unwrap(),"message":"",
                "start":start,"end":start + 8,"fix":".length","certain":true
            }))
        });
        let left = fs::read_to_string(&path).unwrap();
        let _ = fs::remove_dir_all(&root);
        assert_eq!(left, "// First\necho a.length\n");
        assert_eq!(result.unwrap()["fixed"].as_array().unwrap().len(), 1);
    }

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
