//! What the last runs of a project found, for `--failed` and `--changed`. It
//! holds file paths, test names and digests, and nothing a test saw.

use crate::modules;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct History {
    root: PathBuf,
    store: PathBuf,
    files: Map<String, Value>,
    /// Nothing was remembered before this run.
    pub first: bool,
}

impl History {
    /// Kept beside the person's own KScript files, never in the project.
    pub(super) fn open(root: &Path) -> Option<Self> {
        let root = root.canonicalize().ok()?;
        let key = modules::digest(&root.to_string_lossy());
        let store = crate::global_root()
            .ok()?
            .join("test-runs")
            .join(format!("{}.json", &key[..24]));
        let kept = fs::read_to_string(&store)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|mut kept| match kept["files"].take() {
                Value::Object(files) => Some(files),
                _ => None,
            });
        Some(Self {
            root,
            store,
            first: kept.is_none(),
            files: kept.unwrap_or_default(),
        })
    }

    fn key(&self, file: &Path) -> String {
        let real = file.canonicalize().unwrap_or_else(|_| file.to_owned());
        let inside = real.strip_prefix(&self.root).unwrap_or(&real);
        inside.to_string_lossy().replace('\\', "/")
    }

    /// The names that failed the last time each of them ran.
    pub(super) fn failed(&self, file: &Path) -> BTreeSet<String> {
        self.files
            .get(&self.key(file))
            .and_then(|kept| kept["failed"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect()
    }

    /// Whether what the file tests is what it was at its last whole run.
    pub(super) fn unchanged(&self, file: &Path, digest: &str) -> bool {
        self.files
            .get(&self.key(file))
            .is_some_and(|kept| kept["digest"] == digest)
    }

    /// A run of some cases of a file. `all_failures` is a run that leaves no
    /// remembered failure out. `whole` is a run of every case.
    pub(super) fn record(
        &mut self,
        file: &Path,
        ran: &[(String, bool)],
        all_failures: bool,
        whole: bool,
        digest: Option<String>,
    ) {
        if ran.is_empty() && !all_failures {
            return;
        }
        let mut failed = if all_failures {
            BTreeSet::new()
        } else {
            self.failed(file)
        };
        for (name, passed) in ran {
            // A whole table that failed before its rows were made.
            let table = name.split('[').next().unwrap_or(name);
            failed.remove(table);
            failed.remove("suite");
            if *passed {
                failed.remove(name);
            } else {
                failed.insert(name.clone());
            }
        }
        let key = self.key(file);
        let kept = self.files.entry(key).or_insert_with(|| json!({}));
        kept["failed"] = json!(failed);
        if whole {
            kept["digest"] = json!(digest);
        }
    }

    /// A run that cannot be remembered is still a run.
    pub(super) fn save(&self) {
        let Some(folder) = self.store.parent() else {
            return;
        };
        let text = json!({"schemaVersion":1,"files":self.files}).to_string();
        let part = self
            .store
            .with_extension(format!("{}.part", std::process::id()));
        if fs::create_dir_all(folder).is_ok()
            && fs::write(&part, text).is_ok()
            && fs::rename(&part, &self.store).is_err()
        {
            let _ = fs::remove_file(&part);
        }
    }
}

/// One digest of all that a test file runs: its sources, the project's
/// manifest and lock, and the program when the test asks it.
pub(super) fn digest(file: &Path, root: &Path) -> Option<String> {
    // A run can take files of several projects. Each has its own manifest.
    let real = file.canonicalize().ok()?;
    let own = modules::project_root(real.parent()?).ok()?;
    let root = own.unwrap_or(root);
    let mut paths = BTreeSet::new();
    let mut add = |file: &Path| {
        let graph = modules::load(file, true).ok()?;
        let asks = graph
            .iter()
            .any(|m| m.package() == Some("kscript/test-app"));
        paths.extend(graph.iter().map(|m| m.path.clone()));
        Some(asks)
    };
    if add(file)?
        && let Some(main) = modules::app_main(root).ok()?
    {
        add(&main)?;
    }
    let lists = ["kscript.json", "kscript.lock", "kscript.dev.lock"];
    paths.extend(lists.map(|name| root.join(name)));
    let mut all = String::new();
    for path in paths {
        let text = fs::read_to_string(&path).unwrap_or_default();
        all += &format!("{}\n{}\n", path.display(), modules::digest(&text));
    }
    Some(modules::digest(&all))
}
