//! `kscript check DIR` and `check FILE FILE…`: every script, also those that
//! nothing imports, with each mistake and warning told once.
use crate::{Result, json::json, modules, modules::mistakes};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

/// More scripts than this are checked folder by folder.
const MOST: usize = 4096;

/// The scripts below `folder`, but for those of a hidden or a build folder, of
/// an installed library and of another project. No link is followed.
fn scripts(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) -> Result<()> {
    let unread = |_| json!({"code":"KS_INPUT","message":text!("Cannot read the folder to check")});
    let mut entries: Vec<_> = fs::read_dir(folder)
        .map_err(unread)?
        .collect::<std::io::Result<_>>()
        .map_err(unread)?;
    crate::maps::arrange(&mut entries, &mut |a, b| a.file_name().cmp(&b.file_name()));
    for entry in entries {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || matches!(&*name, "target" | "node_modules") {
            continue;
        }
        let kind = entry.file_type().map_err(unread)?;
        let path = entry.path();
        if kind.is_dir() && depth < 32 && !modules::has_manifest(&path)? {
            scripts(&path, depth + 1, found)?;
        } else if kind.is_file() && name.ends_with(".kscript") {
            if found.len() == MOST {
                return Err(
                    json!({"code":"KS_INPUT","message":text!("Too many scripts to check at once. Name a smaller folder")}),
                );
            }
            found.push(path);
        }
    }
    Ok(())
}

/// The scripts that the words after `check` name, when they name a folder or
/// more than one. The words are left as a check of the first one, with its
/// other words.
pub(crate) fn targets(args: &mut Vec<String>) -> Result<Option<Vec<String>>> {
    if args.first().is_none_or(|command| command != "check") {
        return Ok(None);
    }
    let named = args[1..]
        .iter()
        .take_while(|word| !word.starts_with('-'))
        .count();
    let folder = |word: &String| !word.ends_with(".kscript") && Path::new(word).is_dir();
    let words = &args[1..1 + named];
    // Any other word is for the command to refuse, as it did before.
    let script = |word: &String| folder(word) || word.ends_with(".kscript");
    if !words.iter().any(folder) && named < 2 || !words.iter().all(script) {
        return Ok(None);
    }
    let mut files = vec![];
    for word in words {
        if folder(word) {
            // As for one script: a link can lead out of the project.
            let link = Path::new(word.trim_end_matches(['/', '\\'])).symlink_metadata();
            if link.is_ok_and(|found| found.is_symlink()) {
                return Err(
                    json!({"code":"KS_INPUT","message":text!("Name the folder itself, not a link to it")}),
                );
            }
            scripts(Path::new(word), 0, &mut files)?;
        } else {
            files.push(PathBuf::from(word));
        }
    }
    // A program first: what it reaches is checked as part of it.
    let other = |file: &PathBuf| file.file_name().is_none_or(|name| name != "main.kscript");
    crate::maps::arrange(&mut files, &mut |a, b| other(a).cmp(&other(b)));
    let files: Vec<String> = files
        .into_iter()
        .filter_map(|file| file.to_str().map(str::to_owned))
        .collect();
    let Some(first) = files.first() else {
        return Err(json!({"code":"KS_INPUT","message":text!("There is no script to check")}));
    };
    args.splice(1..1 + named, [first.clone()]);
    Ok(Some(files))
}

/// Checks each of `files`, and gathers what was found.
pub(crate) fn run(
    files: &[String],
    dev: bool,
    check: &mut dyn FnMut(&str) -> Result<Value>,
) -> Result<Value> {
    let place = |found: &Value| {
        let text = |key: &str| found[key].as_str().unwrap_or_default().to_owned();
        (
            text("file"),
            found["start"].as_u64(),
            text("code"),
            text("message"),
        )
    };
    let mut seen = BTreeSet::new();
    let mut reached = BTreeSet::new();
    let (mut errors, mut warnings, mut fixed) = (vec![], vec![], vec![]);
    let (mut more, mut checked) = (0, 0);
    for file in files {
        let Ok(path) = Path::new(file).canonicalize() else {
            return Err(
                json!({"code":"KS_INPUT","message":text!("Cannot read source file"),"file":file}),
            );
        };
        // What a program before reached has told its mistakes there. Read by
        // itself it still has warnings of its own to give.
        let known = reached.contains(&path);
        checked += 1;
        match check(file) {
            Ok(done) => {
                let found = done["diagnostics"].as_array().into_iter().flatten();
                warnings.extend(found.filter(|one| seen.insert(place(one))).cloned());
                fixed.extend(done["fixed"].as_array().into_iter().flatten().cloned());
            }
            Err(first) => {
                fixed.extend(first["fixed"].as_array().into_iter().flatten().cloned());
                if !known {
                    let (found, rest) = mistakes::split(first);
                    more += rest.as_u64().unwrap_or_default();
                    errors.extend(found.into_iter().filter(|one| seen.insert(place(one))));
                }
            }
        }
        let graph = modules::load(&path, dev).ok().into_iter().flatten();
        reached.extend(graph.map(|module| module.path.clone()));
    }
    let Some(mut first) = mistakes::joined(errors) else {
        let mut result = json!({"diagnostics":warnings,"files":checked});
        if !fixed.is_empty() {
            result["fixed"] = json!(fixed);
        }
        return Ok(result);
    };
    if more > 0 {
        first["more"] = json!(more);
    }
    if !fixed.is_empty() {
        first["fixed"] = json!(fixed);
    }
    Err(first)
}
