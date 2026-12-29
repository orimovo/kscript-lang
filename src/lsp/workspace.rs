//! Index only sources reached by the package resolver from explicitly granted
//! folders. A client URI names a file only inside one of them, and unsaved
//! imports never become filesystem paths.
use super::{Document, Server};
use crate::json::json;
use crate::{
    compiler,
    maps::{BTreeMap, BTreeSet},
    modules::{
        self, Module,
        buffers::{self, Reads},
        open::{Spelled, member_alias},
    },
    syntax::{self, E, S, Stmt},
    values::MAX_BYTES,
};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// A script of a project, not yet read.
pub(super) struct Script {
    pub uri: String,
    path: PathBuf,
    pub stamp: Option<(u64, SystemTime)>,
}

impl Script {
    pub(super) fn read(&self) -> Option<String> {
        text(&self.path)
    }
}

/// The folders one server takes, and the projects of them it holds.
pub(crate) const FOLDERS: usize = 8;
const PROJECTS: usize = 8;
const ENTRIES: usize = 64;
const FILES: usize = 512;
/// More changes than this in one message are read as a new project.
const CHANGES: usize = 256;
const LOCKS: [&str; 2] = ["kscript.libs.lock", "kscript.dev.lock"];

#[derive(Default)]
pub(crate) struct Workspace {
    pub(super) files: HashMap<String, Snapshot>,
    roots: HashMap<String, Root>,
    pub(super) omit_fmt: bool,
    granted: Vec<PathBuf>,
    /// The projects whose files are held, the one used last at the end.
    projects: Vec<Project>,
}

struct Project {
    root: PathBuf,
    policy: [String; 3],
}

/// A program and what it reached when it was read.
struct Root {
    graph: Vec<Module>,
    project: PathBuf,
}

pub(super) struct Snapshot {
    pub doc: Document,
    path: PathBuf,
    pub owner: String,
    // Keep both strings so an edited alias cannot redirect a checked edge.
    imports: HashMap<String, (String, String)>,
    pub parts: Vec<String>,
    // Inside a pinned dependency in any graph that reaches it: an edit would
    // break the pin, so refactors refuse.
    pinned: bool,
    project: PathBuf,
    /// The size and time of the file when it was read. An editor that cannot
    /// watch files compares them.
    stamp: Option<(u64, SystemTime)>,
}

/// More entries of one folder than this are not offered.
const MAX_LISTED: usize = 2048;
/// More scripts of a project than this are not read for names to offer.
const MAX_OFFERED_FILES: usize = 256;

/// A file or folder name that an import can spell.
fn plain(name: &str) -> bool {
    !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn directory(path: &Path) -> Option<()> {
    for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if !modules::regular(dir).ok()?.is_dir() {
            return None;
        }
    }
    Some(())
}

// An edit to a multiply linked inode could also change a file outside the
// selected project. Directory link counts have different semantics.
fn single_file(path: &Path) -> Option<fs::Metadata> {
    let meta = modules::regular(path).ok()?;
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return None;
    }
    meta.is_file().then_some(meta)
}

// Preserve missing files as well as their contents. Changes to the project
// manifest, selection or development lock require a fresh resolver snapshot.
fn policy(root: &Path) -> Option<[String; 3]> {
    let digest = |name: &str, limit: u64| {
        let path = root.join(name);
        if path
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Some(String::new());
        }
        let meta = single_file(&path)?;
        if meta.len() > limit {
            return None;
        }
        let mut text = String::new();
        fs::File::open(path)
            .ok()?
            .take(limit + 1)
            .read_to_string(&mut text)
            .ok()?;
        (text.len() as u64 <= limit).then(|| modules::digest(&text))
    };
    Some([
        digest("kscript.json", 65536)?,
        digest("kscript.libs.lock", 65536)?,
        digest("kscript.dev.lock", 4 * 1024 * 1024)?,
    ])
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = path.symlink_metadata().ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// The text of a file that is no link and not too large.
fn text(path: &Path) -> Option<String> {
    directory(path.parent()?)?;
    let meta = single_file(path)?;
    let limit = MAX_BYTES as u64;
    if meta.len() > limit {
        return None;
    }
    let mut text = String::new();
    let file = fs::File::open(path).ok()?;
    file.take(limit + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= limit).then_some(text)
}

impl Snapshot {
    pub(super) fn current(&self, open: bool) -> Option<()> {
        directory(self.path.parent()?)?;
        let meta = single_file(&self.path)?;
        if open {
            return Some(());
        }
        let size = self.doc.text.len() as u64;
        if meta.len() != size {
            return None;
        }
        let mut text = String::new();
        fs::File::open(&self.path)
            .ok()?
            .take(size + 1)
            .read_to_string(&mut text)
            .ok()?;
        (text == self.doc.text).then_some(())
    }
}

pub(super) fn encoded(name: &str) -> String {
    let mut uri = String::new();
    for byte in name.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                uri.push(byte as char)
            }
            _ => _ = write!(uri, "%{byte:02X}"),
        }
    }
    uri
}

fn decoded(uri: &str) -> Option<String> {
    let mut bytes = vec![];
    let mut rest = uri.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let mut digit = || char::from(rest.next()?).to_digit(16);
                u8::try_from(digit()? * 16 + digit()?).ok()?
            }
            b'?' | b'#' => return None,
            _ => byte,
        });
    }
    let name = String::from_utf8(bytes).ok()?;
    #[cfg(windows)]
    let name = match name.as_bytes() {
        [b'/', drive, b':', ..] => format!("/{}{}", drive.to_ascii_uppercase() as char, &name[2..]),
        _ => name,
    };
    Some(name)
}

pub(super) fn file_uri(path: &Path) -> Option<String> {
    let name = path.to_str()?;
    #[cfg(windows)]
    let name = {
        let name = name.strip_prefix(r"\\?\").unwrap_or(name);
        if name.as_bytes().get(1) != Some(&b':') {
            return None;
        }
        format!("/{}", name.replace('\\', "/"))
    };
    #[cfg(windows)]
    let name = name.as_str();
    let uri = format!("file://{}", encoded(name));
    (uri.len() <= 8192).then_some(uri)
}

/// The test files in the folders of a project, in order. A folder with a
/// manifest is another project or a library.
fn tests(dir: &Path, depth: usize, budget: &mut usize, found: &mut Vec<PathBuf>) -> Option<()> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .ok()?
        .take(*budget + 1)
        .flatten()
        .collect();
    *budget = budget.checked_sub(files.len())?;
    files.sort_by_key(fs::DirEntry::file_name);
    for file in files {
        let (path, name) = (file.path(), file.file_name());
        let name = name.to_string_lossy();
        if name.starts_with('.') || matches!(&*name, "target" | "node_modules") {
            continue;
        }
        let Ok(meta) = modules::regular(&path) else {
            continue;
        };
        if meta.is_file() {
            if depth > 0 && modules::is_test_source(&path) {
                found.push(path);
            }
        } else if depth < 32 && !modules::has_manifest(&path).unwrap_or(true) {
            tests(&path, depth + 1, budget, found)?;
        }
    }
    Some(())
}

/// The programs of a project: the files in its folder, its tests, and the
/// programs of its lock. Another file further down is one of them only when
/// one of them imports it.
fn entries(root: &Path) -> Option<Vec<PathBuf>> {
    let mut entries = vec![];
    for (i, file) in fs::read_dir(root).ok()?.enumerate() {
        if i >= 4096 {
            return None;
        }
        let file = file.ok()?;
        if file
            .file_name()
            .to_str()
            .is_some_and(|s| !s.starts_with('.') && s.ends_with(".kscript"))
            && file.file_type().is_ok_and(|t| t.is_file())
        {
            entries.push(file.path());
        }
    }
    entries.sort();
    let mut below = vec![];
    let _ = tests(root, 0, &mut 4096, &mut below);
    below.extend(modules::recorded(root));
    for path in below {
        if !entries.contains(&path) {
            entries.push(path);
        }
    }
    Some(entries)
}

/// The paths that a `bootstrap` block lists.
fn listed_paths(e: &syntax::Expr) -> impl Iterator<Item = &String> {
    let children = match &e.kind {
        E::Scope(target, _, children) if matches!(&target.kind, E::Name(name) if name == "bootstrap") => {
            children.as_slice()
        }
        _ => &[],
    };
    children
        .iter()
        .filter_map(|child| match &child.args.first()?.value.kind {
            E::Str(path) => Some(path),
            _ => None,
        })
}

/// What a file imports, by its own names.
fn imports(tree: &[Stmt]) -> BTreeSet<(&str, &str)> {
    tree.iter()
        .filter_map(|stmt| match &stmt.kind {
            S::Import { path, alias, .. } => Some((alias.as_str(), path.as_str())),
            _ => None,
        })
        .collect()
}

impl Workspace {
    /// Takes the folders that the person who started the server chose. No
    /// message of a client adds one.
    pub(crate) fn load(folders: &[PathBuf]) -> crate::Result<Self> {
        let mut workspace = Self::default();
        let invalid = || json!({"code":"KS_LSP_WORKSPACE","message":"Expected a readable workspace directory without links and at most 4096 directory entries."});
        for dir in folders {
            // Inspect components from the root before following any child. As
            // elsewhere in the resolver the directory tree must stay stationary.
            let dir = std::path::absolute(dir).map_err(|_| invalid())?;
            #[cfg(windows)]
            {
                use std::path::{Component, Prefix};
                if !matches!(dir.components().next(), Some(Component::Prefix(prefix))
                    if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
                {
                    return Err(invalid());
                }
            }
            // Walk slices of the original path. Rebuilding a verbatim Windows
            // path component by component can lose the drive's root separator.
            directory(&dir).ok_or_else(invalid)?;
            let root = dir.canonicalize().map_err(|_| invalid())?;
            if workspace.granted.contains(&root) {
                continue;
            }
            modules::check_tool(&root, "kscript/lsp", "KS_LSP_OMITTED")?;
            workspace.omit_fmt |= modules::check_fmt(&root).is_err();
            workspace.granted.push(root.clone());
            workspace
                .hold(&root, &BTreeMap::new())
                .ok_or_else(invalid)?;
        }
        Ok(workspace)
    }

    pub(super) fn selected(&self) -> bool {
        !self.granted.is_empty()
    }

    /// The granted folder and the path that a client's URI names in it. The
    /// path is only text so far.
    pub(super) fn path(&self, uri: &str) -> Option<(&Path, PathBuf)> {
        let name = decoded(uri.strip_prefix("file://")?)?;
        let inside = |root: &PathBuf| {
            let base = decoded(file_uri(root)?.strip_prefix("file://")?)?;
            let rest = name.strip_prefix(base.trim_end_matches('/'))?;
            let mut path = root.clone();
            for part in rest.strip_prefix('/')?.split('/') {
                let odd = part.contains(['\\', '\0']) || cfg!(windows) && part.contains(':');
                if part.is_empty() || part == "." || part == ".." || odd {
                    return None;
                }
                path.push(part);
            }
            Some(path)
        };
        let places = self.granted.iter();
        places
            .filter_map(|root| Some((root.as_path(), inside(root)?)))
            .max_by_key(|(root, _)| root.as_os_str().len())
    }

    /// The scripts and the folders, each with a `/`, that an import in `uri`
    /// can name under `typed`, such as `./lib/`. Only names are read, and
    /// only inside the granted folder.
    pub(super) fn listing(&self, uri: &str, typed: &str) -> Vec<String> {
        let found = || {
            let (root, path) = self.path(uri)?;
            let mut folder = path.parent()?.to_owned();
            for part in typed.split_terminator('/') {
                match part {
                    "." => {}
                    ".." => _ = folder.pop(),
                    _ if plain(part) => folder.push(part),
                    _ => return None,
                }
                if !folder.starts_with(root) {
                    return None;
                }
            }
            directory(&folder)?;
            let mut names: Vec<String> = fs::read_dir(&folder)
                .ok()?
                .take(MAX_LISTED)
                .filter_map(|entry| {
                    let entry = entry.ok()?;
                    let name = entry.file_name().into_string().ok()?;
                    // A link is neither a folder nor a file here.
                    let kind = entry.file_type().ok()?;
                    let script = kind.is_file() && name.ends_with(".kscript");
                    (plain(&name) && (kind.is_dir() || script) && entry.path() != path)
                        .then(|| name + if kind.is_dir() { "/" } else { "" })
                })
                .collect();
            names.sort_unstable();
            Some(names)
        };
        found().unwrap_or_default()
    }

    /// The scripts of the project of `uri` that it could import, each with what
    /// changes when its file does: none of a test, of a hidden or build folder, of a project
    /// inside this one, or through a link. Nothing above the granted folder.
    pub(super) fn scripts(&self, uri: &str) -> Vec<Script> {
        let found = || {
            let (root, path) = self.path(uri)?;
            directory(path.parent()?)?;
            let mut folders = vec![self.project(root, &path)];
            let (mut scripts, mut seen, mut size) = (vec![], 0, 0);
            while let Some(folder) = folders.pop() {
                let mut entries: Vec<_> = fs::read_dir(&folder)
                    .ok()?
                    .take(MAX_LISTED)
                    .filter_map(|entry| entry.ok())
                    .collect();
                entries.sort_by_key(fs::DirEntry::file_name);
                for entry in entries {
                    seen += 1;
                    if seen > MAX_LISTED || scripts.len() == MAX_OFFERED_FILES {
                        return Some(scripts);
                    }
                    let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    let file = entry.path();
                    // A link is neither a folder nor a file here.
                    let Ok(kind) = entry.file_type() else {
                        continue;
                    };
                    if !plain(&name) || matches!(name.as_str(), "target" | "node_modules") {
                        continue;
                    }
                    if kind.is_dir() && !modules::has_manifest(&file).unwrap_or(true) {
                        folders.push(file);
                    } else if kind.is_file()
                        && name.ends_with(".kscript")
                        && !modules::is_test_source(&file)
                        && file != path
                        && let Some(meta) = single_file(&file)
                        && meta.len() <= MAX_BYTES as u64
                        && let Some(uri) = file_uri(&file)
                    {
                        size += meta.len() as usize;
                        if size > 4 * MAX_BYTES {
                            return Some(scripts);
                        }
                        let stamp = stamp(&file);
                        scripts.push(Script {
                            uri,
                            path: file,
                            stamp,
                        });
                    }
                }
            }
            Some(scripts)
        };
        found().unwrap_or_default()
    }

    /// What changes when the manifest or a lock of the file's project does.
    pub(super) fn state(&self, uri: &str) -> Option<(PathBuf, [String; 3])> {
        let (root, path) = self.path(uri)?;
        directory(path.parent()?)?;
        let project = self.project(root, &path);
        let state = policy(&project)?;
        Some((project, state))
    }

    /// The source of a library that the manifest of the project chose, as the
    /// loader finds it installed. Nothing is fetched, run or written.
    pub(super) fn library(&self, uri: &str, name: &str) -> Option<Vec<String>> {
        const ALIAS: &str = "offered";
        let path = self.readable(uri)?;
        let asked = format!("import \"{name}\" as {ALIAS}\n");
        let mut reads = Reads::of(BTreeMap::from([(path.clone(), asked)]));
        let graph = buffers::load(&path, &mut reads, None).ok()?;
        let module = graph.get(*graph.first()?.imports.get(ALIAS)?)?;
        // Nothing from outside the granted folders, as for the index.
        let granted = self.granted.iter().find(|root| path.starts_with(root))?;
        let held = |file: &Path| file.starts_with(granted) && single_file(file).is_some();
        if !held(&module.path) || !module.parts.iter().all(|(part, _)| held(part)) {
            return None;
        }
        let parts = module.parts.iter().map(|(_, text)| text.to_string());
        Some(
            std::iter::once(module.source.to_string())
                .chain(parts)
                .collect(),
        )
    }

    /// The libraries that the manifest of the file's project chose.
    pub(super) fn chosen(&self, uri: &str) -> Vec<String> {
        let found = || {
            let (root, path) = self.path(uri)?;
            // A linked folder would lead the read out of the granted folder.
            directory(path.parent()?)?;
            let manifest = self.project(root, &path).join(modules::MANIFEST);
            let meta = single_file(&manifest)?;
            (meta.len() <= 64 * 1024).then_some(())?;
            let data: serde_json::Value =
                serde_json::from_str(&crate::jsonc::plain(fs::read_to_string(manifest).ok()?))
                    .ok()?;
            let names = data["dependencies"].as_object()?.keys();
            // The name is written into the file as it is offered.
            let named = names.filter(|name| modules::package_name(name));
            Some(named.cloned().collect())
        };
        found().unwrap_or_default()
    }

    /// The path of a URI that a load may start at.
    pub(super) fn readable(&self, uri: &str) -> Option<PathBuf> {
        let (root, path) = self.path(uri)?;
        directory(path.parent()?)?;
        let meta = single_file(&path)?;
        (meta.len() <= MAX_BYTES as u64 && buffers::stays_inside(&path, root)).then_some(path)
    }

    /// The nearest project of a file, at or below the granted folder.
    fn project(&self, root: &Path, path: &Path) -> PathBuf {
        let folders = path.ancestors().skip(1);
        folders
            .take_while(|dir| dir.starts_with(root))
            .find(|dir| modules::has_manifest(dir).unwrap_or(false))
            .unwrap_or(root)
            .to_owned()
    }

    /// How the project of `uri` formats it, or `None` when it leaves it out.
    #[cfg(feature = "fmt")]
    pub(super) fn fmt_settings(&self, uri: &str) -> Option<crate::fmt_settings::Settings> {
        let found = || {
            let path = self.readable(uri)?;
            let (root, _) = self.path(uri)?;
            let project = self.project(root, &path);
            let manifest = project.join("kscript.json");
            let plain = manifest
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_file() && meta.len() <= 64 * 1024);
            let text =
                crate::jsonc::plain(std::fs::read_to_string(plain.then_some(manifest)?).ok()?);
            let data: serde_json::Value = serde_json::from_str(&text).ok()?;
            let settings = crate::fmt_settings::read(data.get("fmt")?)?;
            let below = path.strip_prefix(&project).ok()?;
            let parts: Vec<_> = below.iter().map(|part| part.to_string_lossy()).collect();
            Some((settings, parts.join("/")))
        };
        match found() {
            Some((settings, below)) => (!settings.excludes(&below)).then_some(settings),
            None => Some(Default::default()),
        }
    }

    /// Reads the project of an open file, unless it is held already.
    pub(super) fn learn(&mut self, uri: &str, open: &BTreeMap<PathBuf, String>) {
        let Some(path) = self.readable(uri) else {
            return;
        };
        let Some((root, _)) = self.path(uri) else {
            return;
        };
        let known = self.files.get(uri).map(|file| file.project.clone());
        let project = known.unwrap_or_else(|| self.project(root, &path));
        match self.projects.iter().position(|held| held.root == project) {
            Some(at) => {
                let held = self.projects.remove(at);
                self.projects.push(held);
            }
            None => _ = self.hold(&project, open),
        }
        if !self.files.contains_key(uri) {
            self.index(&project, &path, open);
        }
    }

    /// Reads a whole project. The one that was not used for longest goes.
    fn hold(&mut self, root: &Path, open: &BTreeMap<PathBuf, String>) -> Option<()> {
        self.release(root);
        let policy = policy(root)?;
        let entries = entries(root)?;
        self.projects.push(Project {
            root: root.to_owned(),
            policy,
        });
        if self.projects.len() > PROJECTS {
            let oldest = self.projects[0].root.clone();
            self.release(&oldest);
        }
        for path in entries.into_iter().take(ENTRIES) {
            self.index(root, &path, open);
        }
        Some(())
    }

    fn release(&mut self, root: &Path) {
        self.projects.retain(|held| held.root != root);
        self.roots.retain(|_, entry| entry.project != root);
        self.prune();
    }

    /// Forgets each file that no program reaches.
    fn prune(&mut self) {
        let mut used = HashSet::new();
        for root in self.roots.values() {
            for module in &root.graph {
                let Some(uri) = file_uri(&module.path) else {
                    continue;
                };
                let file = self.files.get(&uri);
                used.extend(file.into_iter().flat_map(|file| file.parts.iter().cloned()));
                used.insert(uri);
            }
        }
        self.files.retain(|uri, _| used.contains(uri));
    }

    /// Reads one program. Its mistakes do not matter here, but every file has
    /// to load and to fit the lock.
    fn index(
        &mut self,
        project: &Path,
        path: &Path,
        open: &BTreeMap<PathBuf, String>,
    ) -> Option<()> {
        let granted = self.granted.iter().find(|root| project.starts_with(root))?;
        directory(path.parent()?)?;
        single_file(path)?;
        if !buffers::stays_inside(path, granted) {
            return None;
        }
        let key = file_uri(path)?;
        let own = |root: &&Root| root.project == project;
        if !self.roots.contains_key(&key) && self.roots.values().filter(own).count() >= ENTRIES {
            return None;
        }
        let mut reads = Reads::of(open.clone());
        let mut graph = buffers::load(path, &mut reads, None).ok()?;
        let test = modules::is_test_source(path);
        modules::verify(&graph, test, modules::Mode::Check, modules::Demand::Rights).ok()?;
        // Only the checked graph decides whether the file is indexed. The
        // members it does not name yet come on top.
        if graph.iter().any(|m| !m.members.is_empty())
            && let Ok(open) = modules::open::load_open(path, None, true, &[], Some(&mut reads))
        {
            graph = open;
        }
        // Reject the complete graph, including imports and contract parts,
        // before publishing any names, paths or hashes from it.
        if graph.iter().any(|m| {
            // A project above the folder that was granted is not read into it.
            !m.path.starts_with(granted)
                || single_file(&m.path).is_none()
                || m.parts.iter().any(|(part, _)| single_file(part).is_none())
        }) {
            return None;
        }
        let texts = |m: &Module| m.parts.iter().map(|(_, s)| s.len()).sum::<usize>();
        let size: usize = graph.iter().map(|m| m.source.len() + texts(m)).sum();
        let files: usize = graph.iter().map(|m| 1 + m.parts.len()).sum();
        let held = || self.files.values().filter(|file| file.project == project);
        let held_size: usize = held().map(|file| file.doc.text.len()).sum();
        if size + held_size > 4 * MAX_BYTES || files + held().count() > FILES {
            return None;
        }
        self.insert(graph, project, open)
    }

    /// The programs that reach a file. One of them can be the file itself.
    pub(super) fn entries(&self, path: &Path) -> Vec<PathBuf> {
        let Some(uri) = file_uri(path) else {
            return vec![];
        };
        let owner = self.files.get(&uri).map(|file| &file.owner);
        let owner = owner.and_then(|owner| self.files.get(owner));
        let Some(owner) = owner else {
            return vec![];
        };
        let mut entries: Vec<_> = self
            .roots
            .values()
            .filter(|root| root.graph.iter().any(|m| m.path == owner.path))
            .map(|root| root.graph[0].path.clone())
            .collect();
        entries.sort();
        entries
    }

    /// Reads the files that changed on disk again. Unsaved text wins, and a
    /// path outside the granted folders or through a link is not looked at.
    pub(super) fn refresh(&mut self, uris: &BTreeSet<String>, open: &BTreeMap<PathBuf, String>) {
        let paths: BTreeSet<(PathBuf, PathBuf)> = uris
            .iter()
            .filter_map(|uri| self.path(uri))
            .filter(|(_, path)| path.parent().is_some_and(|dir| directory(dir).is_some()))
            .map(|(root, path)| (root.to_owned(), path))
            .collect();
        let mut whole = BTreeSet::new();
        let mut again = BTreeMap::new();
        for (root, path) in &paths {
            let name = path.file_name().and_then(|name| name.to_str());
            let name = name.unwrap_or_default();
            let folder = path.parent().unwrap_or(root);
            if name == "kscript.json" || LOCKS.contains(&name) || paths.len() > CHANGES {
                // A new manifest also takes its folder out of the project above.
                let held = self.projects.iter().map(|held| &held.root);
                whole.extend(held.filter(|held| folder.starts_with(held)).cloned());
                continue;
            }
            if !name.ends_with(".kscript") {
                continue;
            }
            let Some(uri) = file_uri(path) else {
                continue;
            };
            let project = self.project(root, path);
            let new = open.get(path).cloned().or_else(|| text(path));
            let Some(file) = self.files.get_mut(&uri) else {
                let held = self.projects.iter().any(|held| held.root == project);
                if held && new.is_some() && (folder == project || modules::is_test_source(path)) {
                    again.insert(path.clone(), project);
                }
                continue;
            };
            file.stamp = stamp(path);
            let same = new.as_ref().is_some_and(|new| {
                let test = file.doc.test_source;
                // While a file has a syntax mistake, what it imported stays.
                *new == file.doc.text
                    || match (
                        syntax::parse_source(new, test),
                        syntax::parse_source(&file.doc.text, test),
                    ) {
                        (Ok(new), Ok(old)) => imports(&new) == imports(&old),
                        (Err(_), _) => true,
                        _ => false,
                    }
            });
            if let Some(new) = new.filter(|_| same) {
                file.doc = Document::new(0, new, file.doc.test_source);
                continue;
            }
            for entry in self.entries(path) {
                let Some(uri) = file_uri(&entry) else {
                    continue;
                };
                if let Some(root) = self.roots.get(&uri) {
                    again.insert(entry, root.project.clone());
                }
            }
        }
        for project in &whole {
            self.hold(project, open);
        }
        for (entry, project) in again
            .iter()
            .filter(|(_, project)| !whole.contains(*project))
        {
            if let Some(uri) = file_uri(entry) {
                self.roots.remove(&uri);
            }
            self.prune();
            self.index(project, entry, open);
        }
    }

    /// The held files of the project of `uri` that are not as they were read.
    pub(super) fn stale(&self, uri: &str) -> BTreeSet<String> {
        let Some((root, path)) = self.path(uri) else {
            return BTreeSet::new();
        };
        let known = self.files.get(uri).map(|file| file.project.clone());
        let project = known.unwrap_or_else(|| self.project(root, &path));
        let files = self.files.iter();
        let mut stale: BTreeSet<String> = files
            .filter(|(_, file)| file.project == project && file.stamp != stamp(&file.path))
            .map(|(uri, _)| uri.clone())
            .collect();
        let held = self.projects.iter().find(|held| held.root == project);
        if held.is_some_and(|held| policy(&project).as_ref() != Some(&held.policy)) {
            stale.extend(file_uri(&project.join("kscript.json")));
        }
        stale
    }

    /// Whether the project of a file still has the manifest and the locks
    /// that it was read with.
    pub(super) fn check_policy(&self, uri: &str) -> Option<()> {
        let project = &self.files.get(uri)?.project;
        directory(project)?;
        let held = self.projects.iter().find(|held| held.root == *project)?;
        (policy(project)? == held.policy).then_some(())
    }

    fn insert(
        &mut self,
        mut graph: Vec<Module>,
        project: &Path,
        open: &BTreeMap<PathBuf, String>,
    ) -> Option<()> {
        let uris = graph
            .iter()
            .map(|m| file_uri(&m.path))
            .collect::<Option<Vec<_>>>()?;
        let packages: Vec<_> = graph
            .iter()
            .map(|m| m.package().map(str::to_owned))
            .collect();
        // The text of an open file is not the one on disk.
        let stamp = |path: &Path| stamp(path).filter(|_| !open.contains_key(path));
        let mut snapshots = Vec::new();
        for (uri, module) in uris.iter().zip(&mut graph) {
            let mut imports = HashMap::new();
            for stmt in std::mem::take(&mut module.stmts) {
                if let S::Import { path, alias, .. } = stmt.kind {
                    let target = uris[module.imports[&alias]].clone();
                    imports.insert(alias, (path, target));
                }
            }
            for (alias, &id) in &module.imports {
                if member_alias(alias)
                    && let Some(package) = packages[id].clone()
                {
                    imports.insert(alias.clone(), (package, uris[id].clone()));
                }
            }
            // F17: the files an entry's app block lists.
            for (spec, alias) in &module.listed {
                if let Some(&id) = module.imports.get(alias) {
                    imports.insert(alias.clone(), (spec.clone(), uris[id].clone()));
                }
            }
            let mut parts = vec![];
            for (path, text) in std::mem::take(&mut module.parts) {
                let part = file_uri(&path)?;
                parts.push(part.clone());
                snapshots.push((
                    part,
                    Snapshot {
                        doc: Document::new(0, text, modules::is_test_source(&path)),
                        stamp: stamp(&path),
                        path,
                        owner: uri.clone(),
                        imports: HashMap::new(),
                        parts: vec![],
                        pinned: module.pinned,
                        project: project.to_owned(),
                    },
                ));
            }
            snapshots.push((
                uri.clone(),
                Snapshot {
                    doc: Document::new(
                        0,
                        std::mem::take(&mut module.source),
                        modules::is_test_source(&module.path),
                    ),
                    stamp: stamp(&module.path),
                    path: module.path.clone(),
                    owner: uri.clone(),
                    imports,
                    parts,
                    pinned: module.pinned,
                    project: project.to_owned(),
                },
            ));
        }
        for (uri, snapshot) in &mut snapshots {
            snapshot.pinned |= self.files.get(uri).is_some_and(|old| old.pinned);
        }
        self.files.extend(snapshots);
        let project = project.to_owned();
        self.roots.insert(uris[0].clone(), Root { graph, project });
        Some(())
    }

    /// Whether a refactor may write to this indexed file.
    pub(super) fn editable(&self, uri: &str) -> bool {
        self.files.get(uri).is_some_and(|file| !file.pinned)
    }

    pub(super) fn imported(&self, uri: &str, alias: &str, path: &str) -> Option<&str> {
        let (spec, target) = self.files.get(uri)?.imports.get(alias)?;
        (path == spec).then_some(target)
    }

    /// The members of the bundles a file imports: the alias each has in the
    /// file, and the identity of the library.
    pub(super) fn members(&self, uri: &str) -> impl Iterator<Item = (&str, &str)> {
        let imports = self.files.get(uri).into_iter().flat_map(|f| &f.imports);
        imports
            .filter(|(alias, _)| member_alias(alias))
            .map(|(alias, (id, _))| (alias.as_str(), id.as_str()))
    }
}

impl Server {
    pub(super) fn snapshot(&self, uri: &str) -> Option<&Document> {
        self.documents
            .get(uri)
            .or_else(|| self.workspace.files.get(uri).map(|file| &file.doc))
    }

    pub(super) fn snapshots(&self) -> Vec<(&String, &Document)> {
        let mut files: Vec<_> = self
            .documents
            .iter()
            .filter(|(key, _)| {
                !self.workspace.selected() || self.workspace.files.contains_key(*key)
            })
            .chain(
                self.workspace
                    .files
                    .iter()
                    .filter(|(key, _)| !self.documents.contains_key(*key))
                    .map(|(key, file)| (key, &file.doc)),
            )
            .collect();
        files.sort_by_key(|(uri, _)| *uri);
        files
    }

    /// Reads the programs of an open file again when it is clean and imports
    /// something new, so that its names lead there.
    pub(super) fn relearn(&mut self, uri: &str) {
        let Some(doc) = self.documents.get(uri).filter(|doc| doc.issues.is_empty()) else {
            return;
        };
        let Some(file) = self.workspace.files.get(uri) else {
            let open = self.open_texts();
            return self.workspace.learn(uri, &open);
        };
        let tree = |doc: &Document| syntax::parse_source(&doc.text, doc.test_source);
        if let (Ok(now), Ok(known)) = (tree(doc), tree(&file.doc))
            && imports(&now) == imports(&known)
        {
            return;
        }
        let (path, open) = (file.path.clone(), self.open_texts());
        for entry in self.workspace.entries(&path) {
            let Some(root) = file_uri(&entry).and_then(|uri| self.workspace.roots.get(&uri)) else {
                continue;
            };
            let project = root.project.clone();
            self.workspace.index(&project, &entry, &open);
        }
        self.workspace.prune();
    }

    /// The graph a completion reads: the open file has every member of its
    /// bundles, also by the `names` the completion gave them. It reuses the
    /// resolver's metadata and indices and rebuilds syntax from the latest
    /// buffers, without new import edges or executable contract files.
    pub(super) fn open_graph(
        &self,
        entry: &str,
        uri: &str,
        source: &str,
        tree: &[Stmt],
        names: Spelled<'_>,
    ) -> Option<Vec<Module>> {
        self.rebuild(
            entry,
            Some((uri, source, tree)),
            &HashMap::new(),
            &mut (4 * MAX_BYTES),
            Some(names),
        )?
        .ok()
    }

    /// Completion in a module that only an entry imports, such as a view
    /// naming a route (F12). Link the entry's graph so program-wide data is
    /// filled, then present this module in the entry's place. Only
    /// completion reads it; checks and edits keep the original identities.
    pub(super) fn imported_graph(
        &self,
        uri: &str,
        source: &str,
        tree: &[Stmt],
        names: Spelled<'_>,
    ) -> Option<Vec<Module>> {
        let file = self.workspace.files.get(uri)?;
        if file.owner != uri {
            return None;
        }
        let entries = self.workspace.entries(&file.path);
        let mut graphs = entries
            .iter()
            .filter(|entry| **entry != file.path)
            .filter_map(|entry| self.open_graph(&file_uri(entry)?, uri, source, tree, names));
        let mut graph = graphs.next()?;
        let own = graph.iter().position(|m| m.path == file.path)?;
        graph[0] = graph[own].clone();
        Some(graph)
    }

    // The same module can participate in multiple entry graphs. Reject the
    // whole change if one importer has drifted, fails to bind, or exceeds the
    // aggregate source budget. An open overlay takes precedence over disk.
    pub(super) fn validate_rename(&self, uri: &str, edits: &HashMap<String, String>) -> Option<()> {
        self.workspace.check_policy(uri)?;
        let owner = &self.workspace.files.get(uri)?.owner;
        let (mut before, mut after) = (4 * MAX_BYTES, 4 * MAX_BYTES);
        let mut checked = false;
        for (entry, Root { graph, .. }) in &self.workspace.roots {
            if !graph
                .iter()
                .any(|m| self.workspace.files[owner].path == m.path)
            {
                continue;
            }
            for module in graph {
                let key = file_uri(&module.path)?;
                let file = self.workspace.files.get(&key)?;
                for path in std::iter::once(&key).chain(&file.parts) {
                    self.workspace
                        .files
                        .get(path)?
                        .current(self.documents.contains_key(path))?;
                }
            }
            let none = HashMap::new();
            let bootstrap = graph.iter().any(|m| !m.listed.is_empty());
            for (edits, budget) in [(&none, &mut before), (edits, &mut after)] {
                let graph = match bootstrap {
                    true => self.reload(entry, edits, budget)?,
                    false => self.rebuild(entry, None, edits, budget, None)?.ok()?,
                };
                compiler::compile(&graph).ok()?;
            }
            checked = true;
        }
        checked.then_some(())
    }

    /// `rebuild` of a program with a `bootstrap` block. The loader rewrites
    /// that block and joins its files, so parsing each file again is not
    /// enough: the program is loaded again over the text that is held. It has
    /// to name the same files as before, so none that only unsaved text names
    /// is read.
    fn reload(
        &self,
        entry: &str,
        edits: &HashMap<String, String>,
        budget: &mut usize,
    ) -> Option<Vec<Module>> {
        let held = &self.workspace.roots.get(entry)?.graph;
        let mut texts = BTreeMap::new();
        for module in held {
            let key = file_uri(&module.path)?;
            let parts = &self.workspace.files.get(&key)?.parts;
            for uri in std::iter::once(&key).chain(parts) {
                let doc = self.snapshot(uri)?;
                let text = edits.get(uri).unwrap_or(&doc.text);
                *budget = budget.checked_sub(text.len())?;
                for stmt in syntax::parse_source(text, doc.test_source).ok()? {
                    let same = match &stmt.kind {
                        S::Import { path, alias, .. } => {
                            self.workspace.imported(uri, alias, path).is_some()
                        }
                        S::Reexport { path, member, .. } => (module.members.iter())
                            .any(|held| held.name == *member && held.id == *path),
                        S::Expr(e) => listed_paths(e)
                            .all(|path| module.listed.iter().any(|(spec, _)| spec == path)),
                        _ => true,
                    };
                    if !same {
                        return None;
                    }
                }
                texts.insert(self.workspace.files.get(uri)?.path.clone(), text.clone());
            }
        }
        let mut reads = Reads::of(texts);
        let mut graph = buffers::load(&held.first()?.path, &mut reads, None).ok()?;
        if graph.iter().any(|m| !m.members.is_empty()) {
            graph = modules::open::rename_members(graph, None).ok()?;
        }
        let same = graph.len() == held.len()
            && graph
                .iter()
                .zip(held)
                .all(|(new, old)| new.path == old.path && new.imports == old.imports);
        same.then_some(graph)
    }

    fn rebuild(
        &self,
        entry: &str,
        active: Option<(&str, &str, &[Stmt])>,
        edits: &HashMap<String, String>,
        budget: &mut usize,
        open: Option<Spelled<'_>>,
    ) -> Option<crate::Result<Vec<Module>>> {
        let mut graph = self.workspace.roots.get(entry)?.graph.clone();
        let read = |uri: &str| {
            if let Some((_, source, tree)) = active.filter(|(key, ..)| *key == uri) {
                return Some((source, tree.to_vec()));
            }
            let doc = self.snapshot(uri)?;
            let text = edits.get(uri).unwrap_or(&doc.text);
            Some((
                text.as_str(),
                syntax::parse_source(text, doc.test_source).ok()?,
            ))
        };
        for module in &mut graph {
            let key = file_uri(&module.path)?;
            let file = self.workspace.files.get(&key)?;
            let (text, tree) = read(&key)?;
            *budget = budget.checked_sub(text.len())?;
            module.source = text.into();
            module.stmts = tree;
            let mut remaining = module.imports.clone();
            remaining.retain(|alias, _| !member_alias(alias));
            for stmt in &module.stmts {
                if let S::Import { path, alias, .. } = &stmt.kind {
                    self.workspace.imported(&key, alias, path)?;
                    remaining.remove(alias)?;
                }
            }
            if !remaining.is_empty() {
                return None;
            }
            // Which libraries a bundle offers was read with the graph.
            let offered = module.stmts.iter().filter_map(|stmt| match &stmt.kind {
                S::Reexport { path, member, .. } => Some((member, path)),
                _ => None,
            });
            if !offered.eq(module.members.iter().map(|m| (&m.name, &m.id))) {
                return None;
            }
            for (index, part) in file.parts.iter().enumerate() {
                let (text, types) = read(part)?;
                *budget = budget.checked_sub(text.len())?;
                // The loader's rule: a record's constructor is a declaration.
                if modules::code_in(&types).is_some() {
                    return None;
                }
                module.overlay_part(index, text)?;
                module.stmts.extend(types);
            }
        }
        if graph.iter().any(|m| !m.members.is_empty()) {
            let place = |uri| {
                let file = self.workspace.files.get(uri)?;
                graph.iter().position(|m| m.path == file.path)
            };
            let open = active.and_then(|(uri, ..)| Some((place(uri)?, open?)));
            graph = match modules::open::rename_members(graph, open) {
                Ok(graph) => graph,
                Err(error) => return Some(Err(error)),
            };
        }
        // The loader's rule for an imported module, once each library is read.
        let open = modules::member_libraries(&graph);
        let declares = |module: &Module| {
            module.stmts.iter().all(|stmt| match &stmt.kind {
                S::Import { .. }
                | S::Reexport { .. }
                | S::Fn(_)
                | S::Type(_)
                | S::AddOn(_)
                | S::Constant { .. } => true,
                kind => modules::declares_block(kind, &module.imports, &open),
            })
        };
        if !graph.iter().skip(1).all(declares) {
            return None;
        }
        modules::link_factories(&mut graph).ok()?;
        Some(Ok(graph))
    }
}
