//! `tests.json`: the rights that the tests of a project ask for. It gives
//! nothing by itself. `kscript test --permit` takes them, when the lock of the
//! tests records the file as it is.

use crate::{Result, json::json, modules};
use serde_json::{Map, Value};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

pub(crate) const FILE: &str = "tests.json";
/// The most bytes of the file.
const LIMIT: u64 = 64 << 10;
/// The most entries looked at below a folder that the file lets a run change.
const ENTRIES: usize = 20_000;

/// Each key, its flag, and whether the flag may be given more than once.
const KEYS: [(&str, &str, bool); 8] = [
    ("read", "--read", false),
    ("write", "--write", false),
    ("edit", "--edit", false),
    ("env", "--read-env", true),
    ("service", "--service", false),
    ("exec", "--exec", true),
    ("listen", "--listen", false),
    ("connect", "--connect", false),
];
const SWITCHES: [&str; 3] = ["appData", "tempData", "downloads"];

/// What the file adds to a run.
#[derive(Default)]
pub(super) struct Permit {
    pub(super) grants: Vec<String>,
    pub(super) app_data: bool,
    pub(super) temp_data: bool,
    pub(super) downloads: bool,
}

fn wrong(message: &str) -> Value {
    let mut error = crate::diagnostic("KS_TEST_PERMIT", message);
    error["file"] = json!(FILE);
    error
}

/// The digest of the file, or nothing when the project has none.
pub(crate) fn digest(root: &Path) -> Result<Option<String>> {
    Ok(text(root)?.map(|text| recorded(&text)))
}

/// A checkout on Windows may end each line with one byte more.
fn recorded(text: &str) -> String {
    modules::digest(&text.replace("\r\n", "\n"))
}

fn text(root: &Path) -> Result<Option<String>> {
    let path = root.join(FILE);
    let Ok(found) = path.symlink_metadata() else {
        return Ok(None);
    };
    if !found.is_file() {
        return Err(wrong("tests.json is a plain file"));
    }
    let mut text = String::new();
    let read =
        std::fs::File::open(&path).and_then(|file| file.take(LIMIT + 1).read_to_string(&mut text));
    if read.is_err() || text.len() as u64 > LIMIT {
        return Err(wrong("tests.json is UTF-8 of at most 64 KiB"));
    }
    Ok(Some(text))
}

/// The keys of one `permit`, each checked for its form.
fn keys(value: &Value, into: &mut Map<String, Value>) -> Result<()> {
    let Some(object) = value.as_object() else {
        return Err(wrong("A permit is an object"));
    };
    for (key, value) in object {
        let listed = KEYS.iter().find(|(name, ..)| name == key);
        let many = listed.is_some_and(|(_, _, many)| *many);
        let text = |v: &Value| {
            v.as_str()
                .is_some_and(|s| !s.is_empty() && !s.starts_with('-'))
        };
        // An empty list takes a right away.
        let removed = value.as_array().is_some_and(Vec::is_empty);
        let fits = if SWITCHES.contains(&key.as_str()) {
            value.is_boolean() || removed
        } else if many {
            value.as_array().is_some_and(|all| all.iter().all(text))
        } else {
            listed.is_some() && (text(value) || removed)
        };
        if !fits {
            return Err(wrong(&format!(
                "`{}` is no right here, or its value has the wrong form",
                key.chars().take(40).collect::<String>()
            )));
        }
        into.insert(key.clone(), value.clone());
    }
    Ok(())
}

/// The permit for one environment: the top one, with the keys of the
/// environment in the place of its own.
fn chosen(text: &str, environment: &str) -> Result<Map<String, Value>> {
    let data: Value = serde_json::from_str(text).map_err(|_| wrong("tests.json is not JSON"))?;
    let only = |value: &Value, keys: &[&str]| {
        value
            .as_object()
            .is_some_and(|o| o.keys().all(|k| keys.contains(&k.as_str())))
    };
    if !only(&data, &["permit", "environments"]) {
        return Err(wrong("tests.json holds `permit` and `environments`"));
    }
    let mut found = Map::new();
    if let Some(top) = data.get("permit") {
        keys(top, &mut found)?;
    }
    if let Some(environments) = data.get("environments") {
        let Some(environments) = environments.as_object() else {
            return Err(wrong("`environments` is an object"));
        };
        // All are read, so that a mistake in one shows in every run.
        for (name, value) in environments {
            if !only(value, &["permit"]) {
                return Err(wrong("An environment here holds `permit` only"));
            }
            let mut over = Map::new();
            if let Some(permit) = value.get("permit") {
                keys(permit, &mut over)?;
            }
            if name == environment {
                found.extend(over);
            }
        }
    }
    Ok(found)
}

/// Whether the folder holds a file that decides what may run.
fn holds_project_files(folder: &Path) -> bool {
    let mut left = vec![folder.to_owned()];
    let mut seen = 0;
    while let Some(folder) = left.pop() {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return true;
        };
        for entry in entries {
            seen += 1;
            let Ok(entry) = entry else { return true };
            let name = entry.file_name();
            let name = name.to_string_lossy().to_ascii_lowercase();
            if seen > ENTRIES
                || matches!(name.as_str(), "kscript.json" | "tests.json")
                || name.starts_with("kscript.") && name.ends_with(".lock")
            {
                return true;
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                left.push(entry.path());
            }
        }
    }
    false
}

/// A folder of the project that the file names, with its links resolved.
fn folder(root: &Path, named: &str) -> Result<PathBuf> {
    let found = root.join(named).canonicalize().ok();
    found
        .filter(|path| path.is_dir() && path.starts_with(root))
        .ok_or_else(|| wrong("A folder in tests.json is one that exists inside the project"))
}

/// The rights that the file of the project at `root` gives a run that asked
/// for them. `given` are the flags of the command line, which stand before it.
pub(super) fn take(root: &Path, environment: &str, given: &[String]) -> Result<Permit> {
    let root = root
        .canonicalize()
        .map_err(|_| wrong("Cannot read tests.json"))?;
    let Some(text) = text(&root)? else {
        return Err(wrong("--permit needs a tests.json beside kscript.json"));
    };
    if modules::permitted(&root) != Some(recorded(&text)) {
        let mut error = wrong("The lock of the tests does not record tests.json as it is");
        error["help"] = json!("Review tests.json, then run kscript lock --tests.");
        return Err(error);
    }
    let found = chosen(&text, environment)?;
    let on = |key: &str| found.get(key).and_then(Value::as_bool) == Some(true);
    let mut permit = Permit {
        app_data: on("appData"),
        temp_data: on("tempData"),
        downloads: on("downloads"),
        ..Permit::default()
    };
    // The folders that the run may change, whoever gave them.
    let mut changed: Vec<PathBuf> = given
        .chunks_exact(2)
        .filter(|pair| matches!(pair[0].as_str(), "--write" | "--edit"))
        .filter_map(|pair| Path::new(&pair[1]).canonicalize().ok())
        .collect();
    let mut programs = Vec::new();
    for (key, flag, many) in KEYS {
        let values: Vec<&str> = match found.get(key) {
            Some(Value::String(value)) => vec![value],
            Some(Value::Array(all)) => all.iter().filter_map(Value::as_str).collect(),
            _ => continue,
        };
        // A flag that the person gave stands, and so does its value.
        if !many && given.iter().step_by(2).any(|g| g == flag) {
            continue;
        }
        for value in values {
            let value = match key {
                "read" | "write" | "edit" => {
                    let path = folder(&root, value)?;
                    if key != "read" {
                        if holds_project_files(&path) {
                            return Err(wrong(
                                "A folder to write in holds no kscript.json, lock or tests.json",
                            ));
                        }
                        changed.push(path.clone());
                    }
                    path.to_string_lossy().into_owned()
                }
                "exec" | "service" => {
                    let program = match value.split_once('=') {
                        Some((_, file)) if key == "exec" => file,
                        _ => value,
                    };
                    // `local` is a queue that the run makes itself.
                    if !(key == "service" && program == "local") {
                        programs.push(PathBuf::from(program));
                    }
                    value.to_owned()
                }
                _ => value.to_owned(),
            };
            permit.grants.extend([flag.to_owned(), value]);
        }
    }
    // A program that the run could write would run whatever a test wrote.
    for program in programs {
        let real = program.canonicalize().ok();
        let outside = real.filter(|real| {
            program.is_absolute()
                && !real.starts_with(&root)
                && !changed.iter().any(|folder| real.starts_with(folder))
        });
        if outside.is_none() {
            return Err(wrong(
                "A program in tests.json is an absolute path outside the project and every folder to write in",
            ));
        }
    }
    Ok(permit)
}
