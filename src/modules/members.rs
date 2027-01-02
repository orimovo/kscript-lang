//! Bundles. The entry file of a library may write
//! `export import "owner/name" as member`. A file that imports the library as
//! `web` then has that member as `web.member`: the same module, types and
//! methods as a direct import of `owner/name`.
//!
//! A member is loaded only when the file names it, and from the declarations
//! of the application, never from those of the bundle. The file that names it
//! is its importer, so the bundle holds no right and passes none on.
//!
//! `Module::imports` holds each member a file names under the alias
//! `web.member`, which no source can declare. Every later pass therefore sees
//! an ordinary import.

use super::named::{Walk, declared};
use super::{Graph, Module, at_span, error};
use crate::json::json;
use crate::maps::BTreeMap;
use crate::{
    Result,
    naming::{Item, visit},
    syntax::{self, E, Names, S, Stmt},
};
use serde_json::Value;
use std::path::Path;

/// A library a bundle offers under a name of its own.
#[derive(Clone, Debug)]
pub(crate) struct Member {
    pub name: String,
    /// The library's identity, `owner/name`.
    pub id: String,
    /// Where an editor has loaded the library.
    #[cfg(feature = "lsp")]
    pub module: Option<usize>,
}

/// The import a block word such as `view` stands for: the file's own alias of
/// that name, else the member of that name. A member of a member is no block
/// word, and a word that means two libraries means neither.
pub(crate) fn word<'a>(
    imports: &'a BTreeMap<String, usize>,
    word: &str,
) -> Option<(&'a str, usize)> {
    if let Some((alias, &id)) = imports.get_key_value(word) {
        return Some((alias, id));
    }
    let mut found = imports
        .iter()
        .filter(|(alias, _)| alias.split_once('.').is_some_and(|(_, m)| m == word));
    let (alias, &id) = found.next()?;
    found
        .all(|(_, &other)| other == id)
        .then_some((alias.as_str(), id))
}

/// The members the entry file of a library offers. Any other file has none.
/// The statements from `entry` on come from its contract files.
pub(super) fn offered(
    library: bool,
    shared: impl Fn(&str) -> bool,
    path: &Path,
    source: &str,
    stmts: &[Stmt],
    entry: usize,
) -> Result<Vec<Member>> {
    let mut members: Vec<Member> = vec![];
    if !stmts.iter().any(|s| matches!(s.kind, S::Reexport { .. })) {
        return Ok(members);
    }
    let (stmts, contracts) = stmts.split_at(entry);
    let mut exported: Vec<&str> = contracts
        .iter()
        .filter_map(|s| Some(declared(s)?.0))
        .collect();
    for stmt in stmts {
        let (name, at, refused) = match &stmt.kind {
            S::Reexport {
                path,
                member,
                path_at,
                at,
            } => {
                members.push(Member {
                    name: member.clone(),
                    id: path.clone(),
                    #[cfg(feature = "lsp")]
                    module: None,
                });
                // A library of its own choosing would reach every application
                // that uses the bundle without being declared there.
                let refused = match (library, shared(path)) {
                    // As a block word it would replace the block that brings
                    // in a program's route files, and drop their guards.
                    _ if member == "bootstrap" => {
                        Some((text!("The language has a bootstrap block of its own"), *at))
                    }
                    (false, _) => Some((
                        text!("Only the entry file of a library may export an import"),
                        (stmt.start, stmt.end),
                    )),
                    (_, false) => Some((
                        "Declare this library as {\"shared\": true} in the bundle's kscript.json",
                        *path_at,
                    )),
                    _ => None,
                };
                (member.as_str(), *at, refused)
            }
            _ => match declared(stmt) {
                Some((name, true)) => {
                    let written = source.get(stmt.start..stmt.end).unwrap_or_default();
                    let start = stmt.start + written.find(name).unwrap_or_default();
                    (name, (start, start + name.len()), None)
                }
                _ => continue,
            },
        };
        let twice = exported.contains(&name) && members.iter().any(|m| m.name == name);
        let twice = twice.then_some((text!("The library already exports this name"), at));
        if let Some((message, span)) = refused.or(twice) {
            return Err(at_span(error("KS_REEXPORT", message), path, Some(span)));
        }
        exported.push(name);
    }
    Ok(members)
}

/// Puts the members a file named into its names, once every pass that writes
/// source has run. A second run changes nothing. Returns a declaration that
/// takes the alias of a bundle.
pub(super) fn rename(module: &mut Module) -> Option<Clash> {
    rename_in(&mut module.stmts, &module.imports)
}

pub(super) fn rename_in(stmts: &mut [Stmt], imports: &BTreeMap<String, usize>) -> Option<Clash> {
    let reserved: Vec<&str> = imports
        .keys()
        .filter_map(|alias| Some(alias.split_once('.')?.0))
        .collect();
    if reserved.is_empty() {
        return None;
    }
    let own = own(stmts);
    let mut members = Members {
        imports,
        reserved: &reserved,
        own: &own,
        words: vec![],
    };
    walk(stmts, &mut members)
}

/// The statement and the span of a name that is an alias already.
type Clash = (usize, (usize, usize));

/// What a walk knows of the bundles a file imports.
pub(super) struct Members<'a> {
    pub imports: &'a BTreeMap<String, usize>,
    /// The aliases of the bundles.
    pub reserved: &'a [&'a str],
    /// The names the file declares or lists, which are never block words.
    pub own: &'a [String],
    /// The block words that are no alias of the file, where each is written.
    pub words: Vec<(String, usize, usize)>,
}

/// The names the file declares or lists.
fn own(stmts: &[Stmt]) -> Vec<String> {
    let mut own = vec![];
    for stmt in stmts {
        if let S::Import { names, .. } = &stmt.kind {
            for (name, ..) in names {
                own.push(name.clone());
            }
        } else if let Some((name, _)) = declared(stmt) {
            own.push(name.to_owned());
        }
    }
    own
}

/// Renames each loaded member and collects the other block words.
fn walk<'a>(stmts: &mut [Stmt], members: &mut Members<'a>) -> Option<Clash> {
    let named = BTreeMap::new();
    let mut walk = Walk {
        named: &named,
        members: Some(members),
        clash: None,
        views: None,
        #[cfg(all(feature = "host", feature = "ide"))]
        jobs: None,
        mask: None,
    };
    stmts.iter_mut().enumerate().find_map(|(index, stmt)| {
        walk.stmt(stmt);
        Some((index, walk.clash.take()?))
    })
}

/// Where the modules of a graph come from.
pub(super) trait Loader {
    fn modules(&mut self) -> &mut Vec<Module>;
    /// The member `name` of the bundle `owner`.
    fn member(&mut self, owner: usize, name: &str, depth: usize) -> Result<usize>;

    /// Loads each member that the file `id` names, and gives it the alias
    /// `web.member`.
    fn members(
        &mut self,
        id: usize,
        path: &Path,
        stmts: &mut [Stmt],
        imports: &mut BTreeMap<String, usize>,
        parts: &[(std::path::PathBuf, String)],
        depth: usize,
    ) -> Result<()> {
        let mut bundles: Vec<(String, usize)> = imports
            .iter()
            .filter(|(_, m)| !self.modules()[**m].members.is_empty())
            .map(|(alias, &m)| (alias.clone(), m))
            .collect();
        if bundles.is_empty() {
            return Ok(());
        }
        for stmt in stmts.iter() {
            let S::Import { alias, names, .. } = &stmt.kind else {
                continue;
            };
            let Some(m) = imports.get(alias) else {
                continue;
            };
            for (name, start, end) in names {
                if self.modules()[*m].member(name).is_some() {
                    let mut e = error("KS_IMPORT", text!("The name is a member of the library"));
                    let hidden = syntax::is_hidden_alias(alias);
                    let alias = if hidden { "web" } else { alias };
                    e["help"] = json!(format!(
                        "Import the library as {alias} and write {alias}.{name} where you use it."
                    ));
                    return Err(at_span(e, path, Some((*start, *end))));
                }
            }
        }
        // An import that only lists names has no alias to write a member after.
        bundles.retain(|(alias, _)| !syntax::is_hidden_alias(alias));
        let heads: Vec<&str> = bundles.iter().map(|(alias, _)| alias.as_str()).collect();
        let own = own(stmts);
        let taken = |clash: Option<Clash>, module: &Module| match clash {
            Some((index, span)) => Err(at_span(
                error("KS_DUPLICATE", text!("The name is the alias of an import")),
                module.statement_file(index),
                Some(span),
            )),
            None => Ok(()),
        };
        let mut found = Members {
            imports,
            reserved: &heads,
            own: &own,
            words: vec![],
        };
        taken(walk(stmts, &mut found), &self.modules()[id])?;
        let source = std::mem::take(&mut self.modules()[id].source);
        let names = Names::read(&source, &heads);
        for (from, to) in &names.slots {
            // A slot may hold a block too.
            if source[*from..*to].contains('{')
                && let Ok(e) = syntax::fragment(&source[..*to], *from)
            {
                let mut slot = [Stmt {
                    start: e.start,
                    end: e.end,
                    kind: S::Expr(e),
                }];
                walk(&mut slot, &mut found);
            }
        }
        let mut words = found.words;
        // The markup of a function or a component is typed by the word `view`.
        visit(stmts, &mut |item| {
            let at = match item {
                Item::Function(f) => syntax::returned_fence(f)
                    .filter(|(label, ..)| {
                        *label == "html" && f.result.as_deref().is_none_or(syntax::view_html)
                    })
                    .and_then(|_| match &f.body.last()?.kind {
                        S::Return(Some(e)) => Some((e.start, e.start + "```html".len())),
                        _ => None,
                    }),
                Item::Expr(syntax::Expr {
                    kind: E::Scope(_, _, children),
                    ..
                }) => children
                    .iter()
                    .find(|c| c.name == "#html")
                    .map(|c| (c.start, c.end)),
                _ => None,
            };
            words.extend(at.map(|(start, end)| ("view".to_owned(), start, end)));
        });
        for chain in &names.found {
            self.chain(id, chain, imports, depth)
                .map_err(|(e, span)| at_span(e, path, Some(span)))?;
        }
        for (file, text) in parts {
            for chain in &Names::read(text, &heads).found {
                self.chain(id, chain, imports, depth)
                    .map_err(|(e, span)| at_span(e, file, Some(span)))?;
            }
        }
        for (word, start, end) in words {
            if !imports.contains_key(&word) {
                self.word(id, &bundles, &word, (start, end), imports, depth)
                    .map_err(|e| at_span(e, path, Some((start, end))))?;
            }
        }
        self.modules()[id].source = source;
        let mut found = Members {
            imports,
            reserved: &heads,
            own: &own,
            words: vec![],
        };
        taken(walk(stmts, &mut found), &self.modules()[id])
    }

    /// Follows `web.html` in `web.html.render`, and `web.a.b` where a member
    /// is itself a bundle.
    fn chain(
        &mut self,
        id: usize,
        chain: &[(&str, usize)],
        imports: &mut BTreeMap<String, usize>,
        depth: usize,
    ) -> std::result::Result<(), (Value, (usize, usize))> {
        let mut alias = chain[0].0.to_owned();
        let mut passed = vec![imports[&alias]];
        for &(name, at) in &chain[1..] {
            let owner = passed[passed.len() - 1];
            let bundle = &self.modules()[owner];
            let span = (at, at + name.len());
            if bundle.member(name).is_none() {
                if bundle.members.is_empty()
                    || bundle
                        .stmts
                        .iter()
                        .filter_map(declared)
                        .any(|(n, _)| n == name)
                {
                    break;
                }
                return Err((unknown(bundle, &alias, name), span));
            }
            let target = self
                .member(owner, name, depth + 1 + passed.len())
                .map_err(|e| (e, span))?;
            if passed.contains(&target) {
                return Err((
                    error("KS_IMPORT_CYCLE", text!("Cyclic module import")),
                    span,
                ));
            }
            alias = format!("{alias}.{name}");
            imports.insert(alias.clone(), target);
            self.brought(id, &alias, (chain[0].1, span.1));
            passed.push(target);
        }
        Ok(())
    }

    fn word(
        &mut self,
        id: usize,
        bundles: &[(String, usize)],
        word: &str,
        at: (usize, usize),
        imports: &mut BTreeMap<String, usize>,
        depth: usize,
    ) -> Result<()> {
        let mut found: Option<(&str, usize, &Member)> = None;
        let modules = &*self.modules();
        for (alias, m) in bundles {
            let Some(member) = modules[*m].member(word) else {
                continue;
            };
            if let Some((_, _, first)) = found
                && first.id != member.id
            {
                let mut e = error("KS_MEMBER_AMBIGUOUS", text!("Two imports offer this word"));
                e["packages"] = json!([first.id, member.id]);
                e["help"] = json!(format!(
                    "Import the one you mean yourself, as import \"{}\" as {word}.",
                    first.id
                ));
                return Err(e);
            }
            found = found.or(Some((alias, *m, member)));
        }
        if let Some((alias, m, _)) = found {
            let target = self.member(m, word, depth + 2)?;
            let alias = format!("{alias}.{word}");
            imports.insert(alias.clone(), target);
            self.brought(id, &alias, at);
        }
        Ok(())
    }

    /// Keeps the first place that names a member, where a missing permission
    /// is reported.
    fn brought(&mut self, id: usize, alias: &str, at: (usize, usize)) {
        #[cfg(not(feature = "host"))]
        let _ = (id, alias, at);
        #[cfg(feature = "host")]
        {
            let places = &mut self.modules()[id].brought;
            match places.iter_mut().find(|(a, _)| a == alias) {
                Some((_, first)) if at.0 < first.0 => *first = at,
                Some(_) => {}
                None => places.push((alias.to_owned(), at)),
            }
        }
    }
}

impl Loader for Graph<'_> {
    fn modules(&mut self) -> &mut Vec<Module> {
        &mut self.modules
    }

    /// From the package the application chose for the identity.
    fn member(&mut self, owner: usize, name: &str, depth: usize) -> Result<usize> {
        let member = self.modules[owner].member(name);
        let id = member.map(|m| m.id.clone()).unwrap_or_default();
        let bundle = self.modules[owner].package().map(str::to_owned);
        let package = bundle.as_ref().and_then(|b| self.packages.get(b)).cloned();
        let package = package.ok_or_else(|| error("KS_IMPORT", "Unknown bundle"))?;
        let library = self.library(&package, &id).map_err(|mut e| {
            if e["code"] == "KS_IMPORT" {
                e["package"] = json!(id);
                if !self.app.dependencies.contains_key(&id) {
                    let bundle = bundle.unwrap_or_default();
                    e["help"] = json!(format!(
                        "{id} is not installed. Run kscript lib add {bundle}, which adds what it needs."
                    ));
                }
            }
            e
        })?;
        self.visit(&library, library.entry.clone(), depth)
    }
}

/// `web.nope`, with the member it may mean.
#[cold]
fn unknown(bundle: &Module, alias: &str, name: &str) -> Value {
    let mut e = error("KS_IMPORT", text!("The library has no such member"));
    let mut names = bundle.members.iter().map(|m| m.name.as_str());
    let near = names
        .clone()
        .find(|m| crate::compiler::near_miss(name.as_bytes(), m.as_bytes()));
    if let Some(near) = near {
        e["suggestion"] = json!(format!("{alias}.{near}"));
        e["fix"] = json!(near);
    }
    let mut known = names.next().unwrap_or_default().to_owned();
    for name in names {
        known = known + ", " + name;
    }
    e["help"] = json!(format!("{alias} has {known}."));
    e
}
