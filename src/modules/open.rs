//! Bundles in an editor. A file that is being written may name any member of
//! the bundles it imports, so an editor loads them all. It then offers a
//! member before the file names it, and checks a changed file without reading
//! another one.

use super::members::Loader;
use super::*;

/// `web.html`, the alias of a member. No source can declare it.
pub(crate) fn member_alias(alias: &str) -> bool {
    !alias.starts_with('#') && alias.contains('.')
}

/// Each name in the text a completion reads, with the member it stands for.
pub(crate) type Spelled<'a> = &'a [(String, String)];

impl Module {
    /// The version of the package the file belongs to.
    pub(crate) fn version(&self) -> Option<&str> {
        self.manifest.as_ref()?["version"].as_str()
    }

    /// Gives a member the second alias that a completion reads it by.
    pub(crate) fn spell(&mut self, names: Spelled<'_>) {
        for (name, alias) in names {
            if let Some(&id) = self.imports.get(alias) {
                self.imports.insert(name.clone(), id);
            }
        }
    }
}

impl Graph<'_> {
    /// Loads each member of the bundles that the application's own files
    /// import, named or not. One that does not load stays unknown.
    fn open(&mut self) {
        // The members that are named already, in libraries too.
        for id in 0..self.modules.len() {
            for (alias, member) in self.modules[id].imports.clone() {
                if let Some((bundle, name)) =
                    alias.rsplit_once('.').filter(|_| member_alias(&alias))
                    && let Some(&owner) = self.modules[id].imports.get(bundle)
                {
                    self.found(owner, name, member);
                }
            }
        }
        let mut next = VecDeque::new();
        for (id, module) in self.modules.iter().enumerate().filter(|(_, m)| m.local) {
            for (alias, &owner) in &module.imports {
                if !alias.contains(['#', '.']) && !self.modules[owner].members.is_empty() {
                    next.push_back((id, alias.clone(), owner));
                }
            }
        }
        // A bundle may offer a bundle, and that one the first again.
        let mut left = 1024;
        while let Some((id, alias, owner)) = next.pop_front() {
            for name in self.modules[owner]
                .members
                .iter()
                .map(|m| m.name.clone())
                .collect::<Vec<_>>()
            {
                if left == 0 {
                    return;
                }
                left -= 1;
                let known = self.modules.len();
                let Ok(member) = self.member(owner, &name, alias.matches('.').count() + 2) else {
                    self.modules.truncate(known);
                    self.seen.retain(|_, id| id.is_some_and(|id| id < known));
                    continue;
                };
                self.found(owner, &name, member);
                let alias = format!("{alias}.{name}");
                if !self.modules[member].members.is_empty() && alias.matches('.').count() < 4 {
                    next.push_back((id, alias.clone(), member));
                }
                self.modules[id].imports.insert(alias, member);
            }
        }
    }

    fn found(&mut self, owner: usize, name: &str, member: usize) {
        let mut members = self.modules[owner].members.iter_mut();
        if let Some(entry) = members.find(|m| m.name == name) {
            entry.module = Some(member);
        }
    }
}

/// The graph of an application with every member its files could name.
/// `partial` stands for the statements of the file on disk, and `names` are
/// the ones a completion reads the members by.
pub(crate) fn load_open(
    path: &Path,
    partial: Option<Vec<Stmt>>,
    dev: bool,
    names: Spelled<'_>,
) -> Result<Vec<Module>> {
    let app = application(path)?;
    let mut graph = Graph::new(&app, app.selection(false)?, dev, partial);
    graph.visit(&app, app.entry.clone(), 0)?;
    graph.open();
    let mut modules = graph.modules;
    locked(&modules)?;
    modules[0].spell(names);
    link_factories(&mut modules)?;
    Ok(modules)
}

/// Whether the project still fits its lock. A member that only the open file
/// names is not in the lock yet. Its package has a pin, and the bytes of any
/// file the lock does hold must match.
fn locked(modules: &[Module]) -> Result<()> {
    let mut plain = modules.to_vec();
    for module in plain.iter_mut().filter(|m| m.local) {
        module.imports.retain(|alias, _| !member_alias(alias));
    }
    let plain = reached(plain);
    let covered = lock_covers(&plain, false, false).map(|_| ());
    let name = lock_name(modules);
    let path = modules[0].path.with_file_name(name);
    if !lock_exists(&path)? {
        return covered;
    }
    let text = read(&path, &mut (4 * 1024 * 1024))?;
    let mut stored: Value =
        serde_json::from_str(&text).map_err(|_| error("KS_LOCK", "Invalid lockfile"))?;
    let (all, _) = lock_data(modules)?;
    let old = &stored["files"];
    for (path, file) in all["files"].as_object().into_iter().flatten() {
        if old
            .get(path)
            .is_some_and(|old| old["sha256"] != file["sha256"])
        {
            return Err(drift(name, Some((path, "package-changed")), ""));
        }
    }
    if covered.is_ok() {
        return covered;
    }
    let (expected, _) = lock_data(&plain)?;
    let Some(files) = stored["files"].as_object_mut() else {
        return covered;
    };
    for file in files.values_mut().filter(|f| f.get("sha256").is_none()) {
        if let Some(imports) = file["imports"].as_object_mut() {
            imports.retain(|alias, _| !member_alias(alias));
        }
    }
    files.retain(|path, _| expected["files"].get(path).is_some());
    if stored == expected { Ok(()) } else { covered }
}

/// The modules that the entry reaches, with their places updated.
fn reached(modules: Vec<Module>) -> Vec<Module> {
    let mut places = vec![None; modules.len()];
    let mut next = vec![0];
    while let Some(id) = next.pop() {
        if places[id].replace(0).is_none() {
            next.extend(modules[id].imports.values().copied());
        }
    }
    for (place, id) in places.iter_mut().flatten().zip(0..) {
        *place = id;
    }
    let kept = modules.into_iter().zip(places.clone());
    kept.filter(|(_, place)| place.is_some())
        .map(|(mut module, _)| {
            for id in module.imports.values_mut() {
                *id = places[*id].unwrap_or_default();
            }
            for member in &mut module.members {
                member.module = member.module.and_then(|id| places[id]);
            }
            module
        })
        .collect()
}

/// A loaded graph whose files an editor has changed. It never reads a file.
struct Loaded(Vec<Module>);

impl Loader for Loaded {
    fn modules(&mut self) -> &mut Vec<Module> {
        &mut self.0
    }

    fn member(&mut self, owner: usize, name: &str, _: usize) -> Result<usize> {
        let member = self.0[owner].member(name);
        member.and_then(|m| m.module).ok_or_else(|| {
            let mut e = error(
                "KS_IMPORT",
                "The library was not there when the editor started",
            );
            e["package"] = json!(member.map(|m| &m.id));
            e
        })
    }
}

/// Gives each changed file the members it names now, and leaves out the
/// modules that no file reaches any more.
///
/// With `open`, the file at that place is the one a completion reads. It keeps
/// every member, and what it names may be unfinished.
pub(crate) fn rename_members(
    modules: Vec<Module>,
    open: Option<(usize, Spelled<'_>)>,
) -> Result<Vec<Module>> {
    let mut graph = Loaded(modules);
    for id in 0..graph.0.len() {
        let module = &mut graph.0[id];
        let every = std::mem::take(&mut module.imports);
        let mut stmts = std::mem::take(&mut module.stmts);
        let (path, parts) = (module.path.clone(), module.parts.clone());
        #[cfg(feature = "host")]
        module.brought.clear();
        let mut imports = every.clone();
        imports.retain(|alias, _| !member_alias(alias));
        let names = open.filter(|(at, _)| *at == id).map(|(_, names)| names);
        for (name, alias) in names.into_iter().flatten() {
            imports.extend(every.get(alias).map(|&member| (name.clone(), member)));
        }
        let named = graph.members(id, &path, &mut stmts, &mut imports, &parts, 0);
        if names.is_some() {
            imports.extend(every);
        } else {
            named?;
        }
        graph.0[id].stmts = stmts;
        graph.0[id].imports = imports;
    }
    Ok(reached(graph.0))
}

/// Reads the members a file names as one alias, `web.html`, and a block word
/// as the alias it stands for. `members` holds each alias with the identity of
/// its library.
pub(crate) fn name_members(stmts: &mut [Stmt], members: &[(String, String)]) {
    let place = |id: &String| members.iter().position(|(_, other)| other == id);
    let mut imports: BTreeMap<String, usize> = members
        .iter()
        .filter_map(|(alias, id)| Some((alias.clone(), place(id)?)))
        .collect();
    for (stmt, id) in stmts.iter().zip(members.len()..) {
        if let S::Import { alias, .. } = &stmt.kind {
            imports.insert(alias.clone(), id);
        }
    }
    members::rename_in(stmts, &imports);
}

/// `html.tag` in a file whose `web` offers `html`: the error says to write
/// `web.html`.
#[cold]
pub(super) fn suggested(modules: &[Module], mut e: Value) -> Value {
    if e.get("suggestion").is_some() || !matches!(e["code"].as_str(), Some("KS_NAME" | "KS_IMPORT"))
    {
        return e;
    }
    let file = e["file"].as_str();
    let module = modules
        .iter()
        .find(|m| m.path.to_str() == file)
        .unwrap_or(&modules[0]);
    let at = |key: &str| e[key].as_u64().unwrap_or_default() as usize;
    let written = module
        .source
        .get(at("start")..at("end"))
        .unwrap_or_default();
    let (name, _) = written.split_once('.').unwrap_or((written, ""));
    let bundle = module.imports.iter().find(|(alias, owner)| {
        !alias.contains(['#', '.']) && modules[**owner].member(name).is_some()
    });
    if let Some((alias, _)) = bundle.filter(|_| !module.imports.contains_key(name)) {
        let fix = format!("{alias}.{written}");
        e["suggestion"] = json!(format!("{alias}.{name}"));
        e["help"] = json!(format!(
            "{name} is a member of {alias}. Write {alias}.{name}."
        ));
        e["fix"] = json!(fix);
    }
    e
}
