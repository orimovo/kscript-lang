//! The commands that are there only with a package. The command line knows
//! which package each of them needs, because it cannot run it without. What
//! the menu says of it, the installed package declares:
//!
//! "menu": {"schedule": {"summary": "Run the scheduled tasks", "group": "Development"}}
use super::*;

/// A command and its package.
const NEEDS: &[(&str, &str)] = &[
    ("mcp", MCP),
    #[cfg(feature = "host")]
    ("schedule", "kscript/schedule"),
    #[cfg(feature = "host")]
    ("worker", "kscript/queue"),
];

/// The headings of the menu. The first is where an entry without one goes.
const GROUPS: &[&str] = &["Developer tools", "Development", "Libraries", "Inspect"];

/// The entry of one command, when its package is there.
pub(crate) struct Entry {
    pub(crate) command: &'static str,
    pub(crate) package: &'static str,
    /// What the package says of it, and under which heading.
    pub(crate) listed: Option<(String, &'static str)>,
}

/// What a project or a person declares: the folder of each package, if it has
/// one. Help works in a broken project, so what cannot be read is not there.
fn declared(root: &Path) -> BTreeMap<String, Option<PathBuf>> {
    let Ok(app) = Package::load(root.to_owned(), None, PathBuf::new()) else {
        return BTreeMap::new();
    };
    let omit = app.selection(false).unwrap_or_default();
    let selected = app.dependencies.iter();
    let selected = selected.filter(|(_, dep)| dep.labels.is_disjoint(&omit));
    selected
        .map(|(id, dep)| (id.clone(), dep.path.as_ref().map(|at| root.join(at))))
        .collect()
}

/// One line that a terminal can show.
fn line(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(60).collect()
}

fn listed(command: &str, id: &str, folder: Option<&Path>) -> Option<(String, &'static str)> {
    let text = match folder {
        Some(folder) => read(&folder.join(MANIFEST), &mut 65536).ok()?,
        None => Catalogue::load().ok()?.package(id).ok()?.0.to_owned(),
    };
    let info: Value = serde_json::from_str(&text).ok()?;
    let entry = &info["menu"][command];
    let summary = line(entry["summary"].as_str()?);
    let group = GROUPS.iter().find(|group| entry["group"] == **group);
    Some((summary, group.unwrap_or(&GROUPS[0])))
}

/// Every command that needs a package, with its entry when the project or the
/// person has that package.
pub(crate) fn menu() -> Vec<(&'static str, &'static str, Option<Entry>)> {
    let own = crate::global_root().map(|root| declared(&root));
    let (project, own) = (declared(Path::new(".")), own.unwrap_or_default());
    let entry = |&(command, package): &(&'static str, &'static str)| {
        let folder = project.get(package).or_else(|| own.get(package));
        let there = folder.map(|folder| Entry {
            command,
            package,
            listed: listed(command, package, folder.as_deref()),
        });
        (command, package, there)
    };
    NEEDS.iter().map(entry).collect()
}
