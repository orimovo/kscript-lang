//! What an editor adds to a load: the unsaved text of its open files, and a
//! record of what the load read.

use super::*;

/// The files of one or more loads.
#[derive(Default)]
pub(crate) struct Reads {
    /// The text of each open file. It wins over the file.
    pub open: BTreeMap<PathBuf, String>,
    /// The text of each file that was read.
    pub texts: BTreeMap<PathBuf, String>,
    /// Which file brought in which.
    pub edges: BTreeSet<(PathBuf, PathBuf)>,
    chain: Vec<PathBuf>,
}

impl Reads {
    pub(crate) fn of(open: BTreeMap<PathBuf, String>) -> Self {
        Self {
            open,
            ..Self::default()
        }
    }

    pub(super) fn read(&mut self, path: &Path, budget: &mut u64) -> Result<String> {
        let text = match self.open.get(path) {
            Some(text) => {
                *budget = budget.checked_sub(text.len() as u64).ok_or_else(|| {
                    error("KS_MODULE_LIMIT", text!("Module graph exceeds size limit"))
                })?;
                text.clone()
            }
            None => read(path, budget)?,
        };
        // A contract part is no import, but it is a file of the program.
        if let Some(from) = self.chain.last().filter(|from| *from != path) {
            self.edges.insert((from.clone(), path.to_owned()));
        }
        self.texts.insert(path.to_owned(), text.clone());
        Ok(text)
    }

    pub(super) fn enter(&mut self, path: &Path) {
        if let Some(from) = self.chain.last() {
            self.edges.insert((from.clone(), path.to_owned()));
        }
        self.chain.push(path.to_owned());
    }

    pub(super) fn leave(&mut self) {
        self.chain.pop();
    }

    /// The files that `path` reaches, itself included.
    pub(crate) fn reached(&self, path: &Path) -> BTreeSet<&Path> {
        let mut found = BTreeSet::new();
        let mut next: Vec<&Path> = self
            .texts
            .get_key_value(path)
            .map(|(path, _)| path.as_path())
            .into_iter()
            .collect();
        while let Some(path) = next.pop() {
            if found.insert(path) {
                let brought = self.edges.iter().filter(|(from, _)| from == path);
                next.extend(brought.map(|(_, to)| to.as_path()));
            }
        }
        found
    }
}

/// Loads a program for an editor, whose developer tools it may use.
pub(crate) fn load(
    path: &Path,
    reads: &mut Reads,
    mistakes: Option<&mut Mistakes>,
) -> Result<Vec<Module>> {
    let (app, library) = application(path)?;
    let mut graph = Graph::new(&app, app.selection(false)?, true, None);
    graph.mistakes = mistakes;
    graph.reads = Some(reads);
    graph.within(library);
    graph.visit(&app, app.entry.clone(), 0)?;
    link_factories(&mut graph.modules)?;
    #[cfg(feature = "host")]
    session_policy(&graph.modules)?;
    Ok(graph.modules)
}

/// Whether the project that a load of `path` reads is inside `root`. The
/// loader looks for one in the folders above a file.
pub(crate) fn stays_inside(path: &Path, root: &Path) -> bool {
    let near = |dir: &Path| project_root(dir).map(|found| found.map(Path::to_owned));
    let Some(Ok(project)) = path.parent().map(near) else {
        return false;
    };
    let Some(project) = project else { return true };
    if !project.starts_with(root) {
        return false;
    }
    // A test of a library reads the project around it.
    if !is_test_source(path) || library_manifest(&project).is_none() {
        return true;
    }
    match project.parent().map(near) {
        Some(Ok(around)) => around.is_none_or(|around| around.starts_with(root)),
        _ => false,
    }
}

/// The open file that an import of another one leads to.
pub(crate) type Resolve<'a> = &'a dyn Fn(&Path, &str) -> Option<PathBuf>;

/// Loads a program from open files alone. Nothing is read from a disk, so an
/// import of any other file or of a library stays unread.
pub(crate) fn load_open_files(
    entry: &Path,
    reads: &mut Reads,
    mistakes: Option<&mut Mistakes>,
    resolve: Resolve<'_>,
    test: &dyn Fn(&Path) -> bool,
) -> Result<Vec<Module>> {
    let mut loader = Buffers {
        reads,
        mistakes,
        resolve,
        test,
        modules: vec![],
        seen: BTreeMap::new(),
        budget: MAX_BYTES,
    };
    loader.visit(entry, 0)?;
    let mut modules = loader.modules;
    let open = member_libraries(&modules);
    for module in modules.iter().skip(1) {
        let stray = module.stmts.iter().find(|stmt| match &stmt.kind {
            S::Import { .. } | S::Reexport { .. } | S::Fn(_) => false,
            S::Type(_) | S::AddOn(_) | S::Constant { .. } => false,
            kind => !declares_block(kind, &module.imports, &open),
        });
        if let Some(stmt) = stray {
            let body = error(
                "KS_MODULE_BODY",
                "Imported modules may only declare functions, types, exported constants and imports",
            );
            return Err(at(body, &module.path, Some(stmt)));
        }
    }
    link_factories(&mut modules)?;
    Ok(modules)
}

struct Buffers<'a> {
    reads: &'a mut Reads,
    mistakes: Option<&'a mut Mistakes>,
    resolve: Resolve<'a>,
    test: &'a dyn Fn(&Path) -> bool,
    modules: Vec<Module>,
    seen: BTreeMap<PathBuf, Option<usize>>,
    budget: u64,
}

impl Buffers<'_> {
    fn visit(&mut self, path: &Path, depth: usize) -> Result<usize> {
        if let Some(id) = self.seen.get(path) {
            return id.ok_or_else(|| error("KS_IMPORT_CYCLE", text!("Cyclic module import")));
        }
        let id = self.modules.len();
        if depth > 32 {
            return Err(error(
                "KS_MODULE_LIMIT",
                text!("Too many modules or imports too deeply nested"),
            ));
        }
        self.reads.enter(path);
        let done = self.open(path, id, depth);
        self.reads.leave();
        done
    }

    fn open(&mut self, path: &Path, id: usize, depth: usize) -> Result<usize> {
        let source = self.reads.read(path, &mut self.budget)?;
        let test = (self.test)(path);
        let mut stmts = match (&mut self.mistakes, syntax::parse_source(&source, test)) {
            (_, Ok(stmts)) => stmts,
            (Some(mistakes), Err(_)) => return Err(mistakes.broken(path, &source, test)),
            (None, Err(e)) => return Err(at(e, path, None)),
        };
        if let Some(mistakes) = &mut self.mistakes {
            mistakes.apply(path, &source, &mut stmts);
        }
        self.seen.insert(path.to_owned(), None);
        self.modules
            .push(isolated(path.to_owned(), &source, vec![]));
        let mut imports = BTreeMap::new();
        for stmt in &stmts {
            let here = |e| at(e, path, Some(stmt));
            let unread = || {
                let mut e = error("KS_IMPORT", "This file is not read. Open its folder");
                e["unread"] = json!(true);
                here(e)
            };
            let (spec, alias) = match &stmt.kind {
                S::Import { path, alias, .. } => (path, alias),
                S::Reexport { .. } => return Err(unread()),
                _ => continue,
            };
            let target = (self.resolve)(path, spec).ok_or_else(unread)?;
            let known = self.seen.get(&target).copied().flatten();
            if imports.contains_key(alias)
                || known.is_some_and(|id| imports.values().any(|&i| i == id))
            {
                return Err(here(error(
                    "KS_DUPLICATE_IMPORT",
                    text!("Repeated import or module alias"),
                )));
            }
            let target = self.visit(&target, depth + 1).map_err(here)?;
            if !test && (self.test)(&self.modules[target].path) {
                return Err(here(error(
                    "KS_TEST_ONLY",
                    text!("Only .test.kscript files can import test modules"),
                )));
            }
            imports.insert(alias.clone(), target);
        }
        self.modules[id].stmts = stmts;
        self.modules[id].imports = imports;
        self.seen.insert(path.to_owned(), Some(id));
        Ok(id)
    }
}
