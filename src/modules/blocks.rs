//! The blocks of an application as data for a library. A library function
//! whose whole body is `projectBlocks("..")` gives them, so a command or a
//! deploy script finds every model and migration without a list of files.
use super::*;
use syntax::{Arg, E, Expr};

const FIND: &str = "projectBlocks";
const EVENTS: &str = "kscript/event";
/// Before the import that lets a library call the application's block. No
/// source can write it, and it is no part of a lock.
pub(super) const ALIAS: &str = "#blocks:";
/// Before the name of the function made for a block that is not exported.
const LOCAL: &str = "#block:";

fn expr(kind: E, at: (usize, usize)) -> Expr {
    Expr {
        kind,
        start: at.0,
        end: at.1,
    }
}

/// What a function asks for, if finding blocks is all it does.
fn wanted(stmt: &Stmt) -> Option<(&str, (usize, usize))> {
    let S::Fn(f) = &stmt.kind else { return None };
    let [
        Stmt {
            kind: S::Return(Some(value)),
            ..
        },
    ] = f.body.as_slice()
    else {
        return None;
    };
    let E::Call(target, args) = &value.kind else {
        return None;
    };
    match (&target.kind, args.as_slice()) {
        (
            E::Name(name),
            [
                Arg {
                    label: None, value, ..
                },
            ],
        ) if name == FIND && f.params.is_empty() => match &value.kind {
            E::Str(what) => Some((what, (value.start, value.end))),
            _ => None,
        },
        _ => None,
    }
}

/// A named block, `migration addNotes { .. }`, as the module it is in sees it.
fn scope(stmt: &Stmt) -> Option<(bool, &String, &Expr)> {
    named_block(stmt).filter(|(_, name, value)| {
        matches!(&value.kind, E::Scope(_, args, _)
            if args.first().and_then(Arg::implicit_name) == Some(name))
    })
}

/// Where nobody looked, as in a library that an editor has open, a library
/// finds nothing.
pub(super) fn none(graph: &mut [Module]) {
    for module in graph.iter_mut().filter(|m| m.package || m.project.library) {
        for stmt in &mut module.stmts {
            let Some((_, span)) = wanted(stmt) else {
                continue;
            };
            if let S::Fn(f) = &mut stmt.kind {
                f.body[0].kind = S::Return(Some(expr(E::List(vec![]), span)));
            }
        }
    }
}

impl Graph<'_> {
    /// Puts what the program has in place of each question. Runs before the
    /// blocks of the program are linked.
    pub(super) fn find_blocks(&mut self) -> Result<()> {
        self.twins()?;
        let packages: Vec<_> = self.packages.values().cloned().collect();
        for package in packages {
            let Some(&Some(id)) = self.seen.get(&package.entry) else {
                continue;
            };
            if !self.modules[id].package {
                continue;
            }
            for at in 0..self.modules[id].stmts.len() {
                let Some((what, span)) = wanted(&self.modules[id].stmts[at]) else {
                    continue;
                };
                let what = what.to_owned();
                // Nothing on its line lets one from GitHub look through the
                // project.
                if self.published(&package) {
                    let path = &self.modules[id].path;
                    return Err(at_span(super::publisher::refused(), path, Some(span)));
                }
                // What a library's own blocks are is for its command. No other
                // program carries them for it.
                let own = package.name.as_deref() == Some(what.as_str());
                let found = if own && self.command.as_ref() != Some(&what) {
                    vec![]
                } else {
                    self.blocks(&package, &what).map_err(|e| {
                        // An error in a file of the project keeps that file.
                        if e["file"].is_string() {
                            return e;
                        }
                        at_span(e, &self.modules[id].path, Some(span))
                    })?
                };
                let mut items = vec![];
                for (module, name, file) in found {
                    let alias = format!("{ALIAS}{module}");
                    let made = E::Property(
                        Box::new(expr(E::Name(alias.clone()), span)),
                        name.clone(),
                        false,
                        span.0,
                    );
                    self.modules[id].imports.insert(alias, module);
                    let name = name.strip_prefix(LOCAL).unwrap_or(&name).to_owned();
                    items.push(expr(
                        E::Map(
                            vec![
                                ("file".into(), expr(E::Str(file), span)),
                                ("name".into(), expr(E::Str(name), span)),
                                (
                                    "block".into(),
                                    expr(E::Call(Box::new(expr(made, span)), vec![]), span),
                                ),
                            ],
                            vec![],
                        ),
                        span,
                    ));
                }
                if let S::Fn(f) = &mut self.modules[id].stmts[at].kind {
                    f.body[0].kind = S::Return(Some(expr(E::List(items), span)));
                }
            }
        }
        Ok(())
    }

    /// Two `event` blocks of one name would be one event, so a listener of
    /// one would run for the other. No library can see its own blocks.
    fn twins(&self) -> Result<()> {
        let Some(owner) = self
            .packages
            .get(EVENTS)
            .and_then(|library| self.seen.get(&library.entry).copied().flatten())
        else {
            return Ok(());
        };
        let mut found: BTreeMap<&str, &Module> = BTreeMap::new();
        for module in self.modules.iter().filter(|m| !m.package && m.local) {
            for stmt in &module.stmts {
                let Some((_, name, value)) = scope(stmt) else {
                    continue;
                };
                let E::Scope(target, ..) = &value.kind else {
                    continue;
                };
                let E::Name(alias) = &target.kind else {
                    continue;
                };
                if module.imports.get(alias) != Some(&owner) {
                    continue;
                }
                if let Some(first) = found.insert(name, module) {
                    let root = &module.project.root;
                    let shown = |m: &Module| {
                        m.path
                            .strip_prefix(root)
                            .unwrap_or(&m.path)
                            .display()
                            .to_string()
                    };
                    let mut e = error(
                        "KS_DUPLICATE",
                        &format!(
                            "Two events have the name {name}, in {} and {}. Rename one of them",
                            shown(first),
                            shown(module)
                        ),
                    );
                    e["help"] = json!("A listener names its event, so each needs its own name.");
                    return Err(at(e, &module.path, Some(stmt)));
                }
            }
        }
        Ok(())
    }

    /// The module, the function that makes the block, and its file without
    /// the ending.
    fn blocks(&mut self, package: &Package, what: &str) -> Result<Vec<(usize, String, String)>> {
        let file = |module: &Module| {
            let name = module.path.file_name().and_then(|name| name.to_str());
            name.and_then(|name| name.strip_suffix(".kscript"))
                .unwrap_or_default()
                .to_owned()
        };
        let mut found = vec![];
        if package.folders.iter().any(|f| folder_name(f) == what) {
            let own = |alias: &str| {
                let rest = alias
                    .strip_prefix("#folder:")
                    .or_else(|| alias.strip_prefix("#listed:"));
                rest.and_then(|rest| rest.split_once(':'))
                    .is_some_and(|(name, _)| name == what)
            };
            for (_, &id) in self.modules[0].imports.iter().filter(|(a, _)| own(a)) {
                let module = &self.modules[id];
                let mut blocks = module
                    .stmts
                    .iter()
                    .filter_map(scope)
                    .filter(|(export, ..)| *export);
                let (Some((_, name, _)), None) = (blocks.next(), blocks.next()) else {
                    let e = error("KS_FOLDER", "Export one named block from this file");
                    return Err(at(e, &module.path, module.stmts.first()));
                };
                found.push((id, name.clone(), file(module)));
            }
            crate::maps::arrange(&mut found, &mut |a, b| a.2.cmp(&b.2));
            return Ok(found);
        }
        let own = package.name.as_deref() == Some(what);
        let owner = (own || package.dependencies.contains_key(what)).then(|| {
            let library = self.packages.get(what)?;
            self.seen.get(&library.entry).copied().flatten()
        });
        let Some(owner) = owner else {
            return Err(error(
                "KS_FOLDER",
                "A library finds blocks in its own folders, and those of a library it imports",
            ));
        };
        for id in 0..self.modules.len() {
            if self.modules[id].package || !self.modules[id].local {
                continue;
            }
            let module = &self.modules[id];
            let mut made = vec![];
            for (export, name, value) in module.stmts.iter().filter_map(scope) {
                let E::Scope(target, ..) = &value.kind else {
                    continue;
                };
                let E::Name(alias) = &target.kind else {
                    continue;
                };
                if owner.is_none() || module.imports.get(alias).copied() != owner {
                    continue;
                }
                if export {
                    found.push((id, name.clone(), file(module)));
                } else {
                    // The entry keeps its block to itself. A function that
                    // makes it again is what a library can call.
                    let name = format!("{LOCAL}{name}");
                    found.push((id, name.clone(), file(module)));
                    let exported = module
                        .stmts
                        .iter()
                        .any(|stmt| matches!(&stmt.kind, S::Fn(f) if f.name == name));
                    if !exported {
                        made.push(factory(name, value));
                    }
                }
            }
            let end = module
                .part_starts
                .first()
                .map_or(module.stmts.len(), |p| p.0);
            for stmt in made {
                self.modules[id].stmts.insert(end, stmt);
            }
        }
        Ok(found)
    }

    /// Takes what the entry declares, without what it does: neither its
    /// statements nor its `main` run.
    #[cfg(feature = "ide")]
    pub(super) fn declared(&mut self) -> Vec<Stmt> {
        let stmts = std::mem::take(&mut self.modules[0].stmts);
        let imports = self.modules[0].imports.clone();
        let keep = |stmt: &Stmt| match &stmt.kind {
            S::Import { .. } | S::Reexport { .. } => true,
            S::Fn(f) if f.name == "main" => false,
            S::Fn(_) | S::Type(_) | S::AddOn(_) | S::Constant { .. } => true,
            S::Bind { value, .. } if views_block(value) => true,
            S::Bind { value, .. } | S::Expr(value) if self.opens_members(&imports, value) => true,
            // `find_blocks` looks at it, and building it does no work.
            _ => scope(stmt).is_some(),
        };
        stmts.into_iter().filter(keep).collect()
    }

    /// Makes the program one call of a library, `command(["migrate"])`. What
    /// the entry declares stays, and nothing it would do runs.
    #[cfg(feature = "ide")]
    pub(super) fn only_call(&mut self, library: &str, function: &str, args: &[String]) {
        let target = self
            .packages
            .get(library)
            .and_then(|package| self.seen.get(&package.entry).copied().flatten());
        let Some(target) = target else { return };
        let mut kept = self.declared();
        let own = |stmt: &Stmt| wanted(stmt).is_some_and(|(what, _)| what == library);
        if self.modules[target].stmts.iter().any(own) {
            // Its blocks can name each other, which only functions can. No
            // other block of the entry is a part of the command then.
            self.export_blocks(&mut kept, &[Some(target)]);
            kept.retain(|stmt| {
                !matches!(&stmt.kind, S::Bind { value, .. } if !views_block(value))
                    || scope(stmt).is_none()
            });
            self.command = Some(library.to_owned());
        }
        let zero = (0, 0);
        let alias = "#command";
        let words = args.iter().map(|word| expr(E::Str(word.clone()), zero));
        let called = E::Property(
            Box::new(expr(E::Name(alias.into()), zero)),
            function.into(),
            false,
            0,
        );
        let words = Arg {
            label: None,
            value: expr(E::List(words.collect()), zero),
            start: 0,
            end: 0,
        };
        let result = expr(E::Call(Box::new(expr(called, zero)), vec![words]), zero);
        let text = E::Method(Box::new(result), "toJson".into(), vec![], 0);
        kept.push(Stmt {
            kind: S::Echo(expr(text, zero)),
            start: 0,
            end: 0,
        });
        self.modules[0].stmts = kept;
        self.modules[0].imports.insert(alias.into(), target);
    }
}

pub(super) fn factory(name: String, value: &Expr) -> Stmt {
    Stmt {
        start: value.start,
        end: value.end,
        kind: S::Fn(syntax::Function {
            builder: None,
            generic: None,
            name,
            export: true,
            params: vec![],
            result: None,
            body: vec![Stmt {
                start: value.start,
                end: value.end,
                kind: S::Return(Some(value.clone())),
            }],
        }),
    }
}

/// The statements of the entry, which imports `library` in any case.
#[cfg(feature = "ide")]
pub(super) fn with_import(entry: &Path, library: &str) -> Result<Vec<Stmt>> {
    let source = read(entry, &mut { MAX_BYTES })?;
    let mut stmts = syntax::parse_source(&source, false).map_err(|e| at(e, entry, None))?;
    let imported = stmts
        .iter()
        .any(|stmt| matches!(&stmt.kind, S::Import { path, .. } if path == library));
    if !imported {
        stmts.insert(
            0,
            Stmt {
                kind: S::Import {
                    path: library.into(),
                    alias: "#import:command".into(),
                    names: vec![],
                },
                start: 0,
                end: 0,
            },
        );
    }
    Ok(stmts)
}

/// The project's main program with one call of `library` in place of what it
/// does.
#[cfg(feature = "ide")]
pub(crate) fn load_call(
    entry: &Path,
    library: &str,
    function: &str,
    args: &[String],
) -> Result<Vec<Module>> {
    let (app, _) = application(entry)?;
    let stmts = with_import(&app.entry, library)?;
    let mut graph = Graph::new(&app, app.selection(false)?, true, Some(stmts));
    graph.visit(&app, app.entry.clone(), 0)?;
    // A handler may name a route that only the bootstrap block leads to.
    index::link(&mut graph.modules)?;
    graph.only_call(library, function, args);
    graph.find_blocks()?;
    link_factories(&mut graph.modules)?;
    session_policy(&graph.modules)?;
    Ok(graph.modules)
}
