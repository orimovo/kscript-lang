//! Index only sources reached by the package resolver from explicitly granted
//! entry points. Client URIs and unsaved imports never become filesystem paths.
use super::{Document, Server};
use crate::{
    compiler,
    modules::{self, Module},
    syntax::{self, S, Stmt},
    values::MAX_BYTES,
};
use serde_json::json;
use std::{collections::HashMap, fmt::Write, fs, path::Path};

#[derive(Default)]
pub(crate) struct Workspace {
    pub(super) files: HashMap<String, Snapshot>,
    roots: HashMap<String, Vec<Module>>,
    pub(super) omit_fmt: bool,
}

pub(super) struct Snapshot {
    pub doc: Document,
    entry: String,
    is_part: bool,
    // Keep both strings so an edited alias cannot redirect a checked edge.
    imports: HashMap<String, (String, String)>,
    pub parts: Vec<String>,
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
        for ancestor in dir.ancestors().collect::<Vec<_>>().into_iter().rev() {
            if !modules::regular(ancestor)?.is_dir() {
                return Err(invalid());
            }
        }
        let root = dir.canonicalize().map_err(|_| invalid())?;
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
        let mut budget = 4 * MAX_BYTES;
        for path in entries.into_iter().take(64) {
            let Ok(graph) = modules::load(&path, true) else {
                continue;
            };
            if modules::lock(&graph, false, false).is_err() {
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
            if compiler::compile(&graph).is_ok() {
                workspace.insert(graph);
            }
        }
        Ok(workspace)
    }

    fn insert(&mut self, mut graph: Vec<Module>) -> Option<()> {
        let uris = graph
            .iter()
            .map(|m| file_uri(&m.path))
            .collect::<Option<Vec<_>>>()?;
        let mut snapshots = Vec::new();
        for (uri, module) in uris.iter().zip(&mut graph) {
            let mut imports = HashMap::new();
            for stmt in std::mem::take(&mut module.stmts) {
                if let S::Import { path, alias } = stmt.kind {
                    let target = uris[module.imports[&alias]].clone();
                    imports.insert(alias, (path, target));
                }
            }
            let mut parts = vec![];
            for (path, text) in std::mem::take(&mut module.parts) {
                let part = file_uri(&path)?;
                parts.push(part.clone());
                snapshots.push((
                    part,
                    Snapshot {
                        doc: Document::new(0, text),
                        entry: uris[0].clone(),
                        is_part: true,
                        imports: HashMap::new(),
                        parts: vec![],
                    },
                ));
            }
            snapshots.push((
                uri.clone(),
                Snapshot {
                    doc: Document::new(0, std::mem::take(&mut module.source)),
                    entry: uris[0].clone(),
                    is_part: false,
                    imports,
                    parts,
                },
            ));
        }
        self.files.extend(snapshots);
        self.roots.insert(uris[0].clone(), graph);
        Some(())
    }

    pub(super) fn imported(&self, uri: &str, alias: &str, path: &str) -> Option<&str> {
        let (spec, target) = self.files.get(uri)?.imports.get(alias)?;
        (path == spec).then_some(target)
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
        let tree = syntax::parse(&doc.text)?;
        if !self.workspace.roots.contains_key(uri) {
            if file.is_part
                && let Some(stmt) = tree
                    .iter()
                    .find(|s| !matches!(s.kind, S::Type(_) | S::Constant { .. }))
            {
                return Err(
                    json!({"code":"KS_MODULE_BODY","message":"Expected a type or constant declaration","start":stmt.start,"end":stmt.end}),
                );
            }
            let Some(graph) = self.graph(&file.entry, uri, &doc.text, &tree) else {
                // The rest of an incomplete workspace can contain types
                // this declaration depends on.
                return if file.is_part { Ok(()) } else { doc.check() };
            };
            // Keep the original module identities and authority. In particular
            // a dependency never becomes the entry just because it was opened.
            if let Err(error) = compiler::compile(&graph)
                && error["file"]
                    .as_str()
                    .and_then(|p| file_uri(Path::new(p)))
                    .as_deref()
                    == Some(uri)
            {
                return Err(error);
            }
            return Ok(());
        }
        let Some(graph) = self.graph(uri, uri, &doc.text, &tree) else {
            return doc.check();
        };
        compiler::check_editor(&graph, &mut doc.types).map_err(|error| {
            // A dependency's byte offsets have no meaning in the entry buffer.
            if error["file"]
                .as_str()
                .is_some_and(|path| Some(path) != graph[0].path.to_str())
            {
                json!({"code":error["code"],"message":"Check the imported module for errors"})
            } else {
                error
            }
        })?;
        // Refactor previews still rebind a single file.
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
    ) -> Option<Vec<Module>> {
        let mut graph = self.workspace.roots.get(entry)?.clone();
        let mut budget = 4 * MAX_BYTES;
        for (i, module) in graph.iter_mut().enumerate() {
            let key = file_uri(&module.path)?;
            let file = self.workspace.files.get(&key)?;
            let text = if key == uri {
                source
            } else {
                &self.snapshot(&key)?.text
            };
            budget = budget.checked_sub(text.len())?;
            module.source = text.into();
            module.stmts = if key == uri {
                tree.to_vec()
            } else {
                syntax::parse(text).ok()?
            };
            let mut remaining = module.imports.clone();
            for stmt in &module.stmts {
                match &stmt.kind {
                    S::Import { path, alias } => {
                        self.workspace.imported(&key, alias, path)?;
                        remaining.remove(alias)?;
                    }
                    S::Fn(_) | S::Type(_) | S::Constant { .. } => {}
                    _ if i > 0 => return None,
                    _ => {}
                }
            }
            if !remaining.is_empty() {
                return None;
            }
            for (index, part) in file.parts.iter().enumerate() {
                let text = if part == uri {
                    source
                } else {
                    &self.snapshot(part)?.text
                };
                budget = budget.checked_sub(text.len())?;
                let types = syntax::parse(text).ok()?;
                if !types
                    .iter()
                    .all(|stmt| matches!(stmt.kind, S::Type(_) | S::Constant { .. }))
                {
                    return None;
                }
                module.overlay_part(index, text)?;
                module.stmts.extend(types);
            }
        }
        Some(graph)
    }
}
