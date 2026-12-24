//! Index only sources reached by the package resolver from explicitly granted
//! entry points. Client URIs and unsaved imports never become filesystem paths.
use super::{Document, Server};
use crate::json::json;
use crate::{
    compiler,
    modules::{
        self, Module,
        open::{Spelled, member_alias},
    },
    syntax::{self, S, Stmt},
    values::MAX_BYTES,
};
use std::{
    collections::HashMap,
    fmt::Write,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct Workspace {
    pub(super) files: HashMap<String, Snapshot>,
    roots: HashMap<String, Vec<Module>>,
    pub(super) omit_fmt: bool,
    root: Option<PathBuf>,
    policy: Option<[String; 3]>,
}

pub(super) struct Snapshot {
    pub doc: Document,
    path: PathBuf,
    pub owner: String,
    entry: String,
    // Keep both strings so an edited alias cannot redirect a checked edge.
    imports: HashMap<String, (String, String)>,
    pub parts: Vec<String>,
    // Inside a pinned dependency in any graph that reaches it: an edit would
    // break the pin, so refactors refuse.
    pinned: bool,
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

// Only an explicit refactor can recheck disk state. Never resolve a client URI,
// follow an edited import, or read a new file while handling a notification.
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

fn file_uri(path: &Path) -> Option<String> {
    let name = path.to_str()?;
    #[cfg(windows)]
    let name = {
        let name = name.strip_prefix(r"\\?\").unwrap_or(name);
        if name.as_bytes().get(1) != Some(&b':') {
            return None;
        }
        format!("/{}", name.replace('\\', "/"))
    };
    let mut uri = String::from("file://");
    for byte in name.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                uri.push(byte as char)
            }
            _ => write!(uri, "%{byte:02X}").ok()?,
        }
    }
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

impl Workspace {
    pub(crate) fn load(dir: Option<&Path>) -> crate::Result<Self> {
        let mut workspace = Self::default();
        let Some(dir) = dir else { return Ok(workspace) };
        let invalid = || json!({"code":"KS_LSP_WORKSPACE","message":"Expected a readable workspace directory without links and at most 4096 directory entries."});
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
        workspace.policy = Some(policy(&root).ok_or_else(invalid)?);
        modules::check_tool(&root, "kscript/lsp", "KS_LSP_OMITTED")?;
        workspace.omit_fmt = modules::check_fmt(&root).is_err();
        let mut entries = vec![];
        for (i, file) in fs::read_dir(&root).map_err(|_| invalid())?.enumerate() {
            if i >= 4096 {
                return Err(invalid());
            }
            let file = file.map_err(|_| invalid())?;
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
        // Tests and the programs of the lock are entry points in any folder.
        // Another file further down is not until one of them imports it.
        let mut below = vec![];
        let _ = tests(&root, 0, &mut 4096, &mut below);
        below.extend(modules::recorded(&root));
        for path in below {
            if !entries.contains(&path) {
                entries.push(path);
            }
        }
        let mut budget = 4 * MAX_BYTES;
        for path in entries.into_iter().take(64) {
            if single_file(&path).is_none() {
                continue;
            }
            let Ok(mut graph) = modules::load(&path, true) else {
                continue;
            };
            let test = modules::is_test_source(&path);
            let checked =
                modules::verify(&graph, test, modules::Mode::Check, modules::Demand::Rights);
            if checked.is_err() || compiler::compile(&graph).is_err() {
                continue;
            }
            // Only the checked graph decides whether the file is indexed. The
            // members it does not name yet come on top.
            if graph.iter().any(|m| !m.members.is_empty())
                && let Ok(open) = modules::open::load_open(&path, None, true, &[])
            {
                graph = open;
            }
            // Reject the complete graph, including imports and contract parts,
            // before publishing any names, paths or hashes from it.
            if graph.iter().any(|m| {
                // A project above the folder that was granted is not read into it.
                !m.path.starts_with(&root)
                    || single_file(&m.path).is_none()
                    || m.parts.iter().any(|(part, _)| single_file(part).is_none())
            }) {
                continue;
            }
            let size: usize = graph
                .iter()
                .map(|m| m.source.len() + m.parts.iter().map(|(_, s)| s.len()).sum::<usize>())
                .sum();
            let files: usize = graph.iter().map(|m| 1 + m.parts.len()).sum();
            if size > budget || files + workspace.files.len() > 512 {
                continue;
            }
            budget -= size;
            workspace.insert(graph);
        }
        workspace.root = Some(root);
        Ok(workspace)
    }

    pub(super) fn selected(&self) -> bool {
        self.root.is_some()
    }

    pub(super) fn check_policy(&self) -> Option<()> {
        let root = self.root.as_ref()?;
        directory(root)?;
        (policy(root)? == *self.policy.as_ref()?).then_some(())
    }

    fn insert(&mut self, mut graph: Vec<Module>) -> Option<()> {
        let uris = graph
            .iter()
            .map(|m| file_uri(&m.path))
            .collect::<Option<Vec<_>>>()?;
        let packages: Vec<_> = graph
            .iter()
            .map(|m| m.package().map(str::to_owned))
            .collect();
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
                        entry: uris[0].clone(),
                        path,
                        owner: uri.clone(),
                        imports: HashMap::new(),
                        parts: vec![],
                        pinned: module.pinned,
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
                    entry: uris[0].clone(),
                    path: module.path.clone(),
                    owner: uri.clone(),
                    imports,
                    parts,
                    pinned: module.pinned,
                },
            ));
        }
        for (uri, snapshot) in &mut snapshots {
            snapshot.pinned |= self.files.get(uri).is_some_and(|old| old.pinned);
        }
        self.files.extend(snapshots);
        self.roots.insert(uris[0].clone(), graph);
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

    pub(super) fn check_document(&self, uri: &str, doc: &mut Document) -> crate::Result<()> {
        let Some(file) = self.workspace.files.get(uri) else {
            return doc.check();
        };
        let tree = syntax::parse_source(&doc.text, doc.test_source)?;
        if !self.workspace.roots.contains_key(uri) {
            if file.owner != uri
                && let Some(stmt) = tree
                    .iter()
                    .find(|s| !matches!(s.kind, S::Type(_) | S::AddOn(_) | S::Constant { .. }))
            {
                return Err(
                    json!({"code":"KS_MODULE_BODY","message":"Expected a type or constant declaration","start":stmt.start,"end":stmt.end}),
                );
            }
            // Keep the original module identities and authority. In particular
            // a dependency never becomes the entry just because it was opened.
            let here = |found: &serde_json::Value| {
                let path = found["file"].as_str();
                path.and_then(|p| file_uri(Path::new(p))).as_deref() == Some(uri)
            };
            let graph = match self.graph(&file.entry, uri, &doc.text, &tree) {
                Some(Err(error)) if here(&error) => return Err(error),
                Some(graph) => graph,
                // The rest of an incomplete workspace can contain types
                // this declaration depends on.
                None if file.owner != uri => return Ok(()),
                None => return doc.check(),
            };
            match graph.and_then(|graph| compiler::compile(&graph)) {
                Err(error) if here(&error) => return Err(error),
                Err(_) => {}
                Ok(compiled) => {
                    doc.notes = compiled.notes.into_iter().filter(here).collect();
                }
            }
            return Ok(());
        }
        let Some(graph) = self.graph(uri, uri, &doc.text, &tree) else {
            return doc.check();
        };
        let entry = file.path.to_str();
        // A dependency's byte offsets have no meaning in the entry buffer.
        let elsewhere = |error: serde_json::Value| {
            if error["file"]
                .as_str()
                .is_some_and(|path| Some(path) != entry)
            {
                json!({"code":error["code"],"message":"Check the imported module for errors"})
            } else {
                error
            }
        };
        let graph = graph.map_err(elsewhere)?;
        let notes = compiler::check_editor(&graph, &mut doc.types).map_err(elsewhere)?;
        doc.notes = notes
            .into_iter()
            .filter(|n| n["file"].as_str() == entry)
            .collect();
        // Single-file refactors have no project context.
        doc.valid = graph.len() == 1;
        Ok(())
    }

    // Reuse the resolver's metadata and indices, rebuilding syntax from the
    // latest buffers. No new import edges or executable contract files.
    pub(super) fn graph(
        &self,
        entry: &str,
        uri: &str,
        source: &str,
        tree: &[Stmt],
    ) -> Option<crate::Result<Vec<Module>>> {
        self.rebuild(
            entry,
            Some((uri, source, tree)),
            &HashMap::new(),
            &mut (4 * MAX_BYTES),
            None,
        )
    }

    /// The graph a completion reads: the open file has every member of its
    /// bundles, also by the `names` the completion gave them.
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
        if file.owner != uri || file.entry == uri {
            return None;
        }
        let mut graph = self.open_graph(&file.entry, uri, source, tree, names)?;
        let own = graph.iter().position(|m| m.path == file.path)?;
        graph[0] = graph[own].clone();
        Some(graph)
    }

    // The same module can participate in multiple entry graphs. Reject the
    // whole change if one importer has drifted, fails to bind, or exceeds the
    // aggregate source budget. An open overlay takes precedence over disk.
    pub(super) fn validate_rename(&self, uri: &str, edits: &HashMap<String, String>) -> Option<()> {
        self.workspace.check_policy()?;
        let owner = &self.workspace.files.get(uri)?.owner;
        let (mut before, mut after) = (4 * MAX_BYTES, 4 * MAX_BYTES);
        let mut checked = false;
        for (entry, graph) in &self.workspace.roots {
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
            for (edits, budget) in [(&none, &mut before), (edits, &mut after)] {
                let graph = self.rebuild(entry, None, edits, budget, None)?.ok()?;
                compiler::compile(&graph).ok()?;
            }
            checked = true;
        }
        checked.then_some(())
    }

    fn rebuild(
        &self,
        entry: &str,
        active: Option<(&str, &str, &[Stmt])>,
        edits: &HashMap<String, String>,
        budget: &mut usize,
        open: Option<Spelled<'_>>,
    ) -> Option<crate::Result<Vec<Module>>> {
        let mut graph = self.workspace.roots.get(entry)?.clone();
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
