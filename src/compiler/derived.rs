//! `field from Type.name` takes the type, rules and marks of the source field,
//! so a changed source applies to it. A nested variant only adds fields.
use super::{Context, Result, Span, err, is_hidden, private_error, rule_id, type_owner};
use crate::{
    modules::Module,
    syntax::{Refinement, S},
};
use std::collections::HashMap;

/// How a derived member's type is written, as `from Type.field`.
pub(super) const FROM: &str = "from ";

pub(super) struct Derived {
    /// The resolved type, an inline rule of the source included.
    pub(super) kind: String,
    /// The strictest mark on the source: `private set` is `true`.
    mark: Option<bool>,
    /// Another file marked the source `private`, so only it may name it.
    foreign: bool,
}

/// The records and their modules by name, for `link_marks`.
type Records<'a> = Vec<HashMap<&'a str, &'a Refinement>>;

/// Whether a source in another file is `private set`. A `private` one is left
/// to the compiler, which refuses it, as it does every mark missed here.
fn sets_only(graph: &[Module], records: &Records<'_>, owner: usize, spec: &str) -> bool {
    let (mut owner, mut spec, mut found) = (owner, spec, false);
    let record = |owner, name| {
        let (module, name) = type_owner(graph, owner, name)?;
        Some((module, *records[module].get(name)?))
    };
    // Bounded, so two records deriving from each other end.
    for _ in 0..32 {
        let Some((name, field)) = spec.rsplit_once('.') else {
            break;
        };
        let mut parts: Vec<_> = record(owner, name).into_iter().collect();
        let mut next = 0;
        while let Some(&(module, decl)) = parts.get(next) {
            next += 1;
            for part in decl.with.iter().filter_map(|name| record(module, name)) {
                if parts.len() <= 32 && !parts.iter().any(|p| std::ptr::eq(p.1, part.1)) {
                    parts.push(part);
                }
            }
        }
        for (_, decl) in &parts {
            match decl.access(field) {
                Some(true) => return false,
                Some(false) => found = true,
                None => {}
            }
        }
        let source = parts.iter().find_map(|(module, decl)| {
            let (_, kind) = decl.members.iter().find(|(n, _)| n == field)?;
            Some((*module, kind.strip_prefix(FROM)?))
        });
        let Some(from) = source else { break };
        (owner, spec) = from;
    }
    found
}

/// Once every file is linked: a field derived from another file's `private
/// set` field is `private set` too, for the file that derives it. The parser
/// already copied the marks of sources in the same file.
pub(crate) fn link_marks(graph: &mut [Module]) {
    let mut records: Records<'_> = vec![];
    let mut marks = vec![];
    for (owner, module) in graph.iter().enumerate() {
        for (index, stmt) in module.stmts.iter().enumerate() {
            let S::Type(decl) = &stmt.kind else { continue };
            for (field, kind) in &decl.members {
                let Some(spec) = kind.strip_prefix(FROM) else {
                    continue;
                };
                if decl.access(field).is_some() {
                    continue;
                }
                if records.is_empty() {
                    records = graph
                        .iter()
                        .map(|m| {
                            m.stmts
                                .iter()
                                .filter_map(|s| match &s.kind {
                                    S::Type(d) => Some((d.name.as_str(), d)),
                                    _ => None,
                                })
                                .collect()
                        })
                        .collect();
                }
                if sets_only(graph, &records, owner, spec) {
                    marks.push((owner, index, field.clone()));
                }
            }
        }
    }
    for (owner, index, field) in marks {
        if let S::Type(decl) = &mut graph[owner].stmts[index].kind {
            decl.private.push((field, true));
        }
    }
}

impl Context<'_> {
    pub(super) fn derived(&self, owner: usize, spec: &str, at: Span) -> Result<Derived> {
        let (file, mut owner, mut spec) = (owner, owner, spec);
        let (mut mark, mut foreign) = (None::<bool>, false);
        // Bounded, so two records deriving from each other end.
        for _ in 0..32 {
            let (name, field) = spec.rsplit_once('.').unwrap_or_default();
            let id = self.lookup(owner, name).filter(|&id| {
                let decl = self.declarations[id];
                decl.base == "interface"
                    && decl.contract.is_empty()
                    && decl.params.is_empty()
                    && !decl.error
            });
            let Some(id) = id else {
                return Err(err(
                    "KS_TYPE",
                    at,
                    "Expected a visible struct to derive from",
                ));
            };
            let contributors = self.contributors(id, at)?;
            let found = contributors.iter().find_map(|&c| {
                let decl = self.declarations[c];
                let member = decl.members.iter().find(|(n, _)| n == field)?;
                Some((c, decl, member.1.as_str()))
            });
            let Some((c, decl, kind)) = found.filter(|_| field != "#class") else {
                return Err(err("KS_FIELD", at, "Unknown field to derive from"));
            };
            let module = self.owner_of(c);
            // The strictest mark wins: any `private` over `private set`.
            for &c in &contributors {
                if let Some(hidden) = self.declarations[c].access(field) {
                    mark = Some(!hidden && mark != Some(false));
                    foreign |= hidden && self.owner_of(c) != file;
                }
            }
            if let Some(next) = kind.strip_prefix(FROM) {
                (owner, spec) = (module, next);
                continue;
            }
            let kind = self.checked_type(module, kind, at)?;
            return Ok(Derived {
                kind: self.inline_rule(module, &decl.name, field, kind),
                mark,
                foreign,
            });
        }
        Err(err("KS_LIMIT", at, "Fields derive from each other"))
    }

    /// Where a field is written in a record's constructor, else `fallback`.
    fn field_at(&self, owner: usize, decl: &Refinement, field: &str, fallback: Span) -> Span {
        self.modules[owner]
            .stmts
            .iter()
            .find_map(|stmt| match &stmt.kind {
                S::Fn(f) if f.name == decl.name => f.params.iter().find(|p| p.name == field),
                _ => None,
            })
            .map_or(fallback, |p| (p.start, p.end))
    }

    /// A derived member keeps its source's private mark. A `private` source is
    /// only named in its own file. `private set` is then set by the file that
    /// derives it, which never makes a value of the source.
    pub(super) fn check_derived(
        &self,
        owner: usize,
        decl: &Refinement,
        field: &str,
        kind: &str,
        at: Span,
    ) -> Result<()> {
        let Some(spec) = kind.strip_prefix(FROM) else {
            return Ok(());
        };
        // The field's own span, looked up only for a diagnostic.
        let here = || self.field_at(owner, decl, field, at);
        let source = self.derived(owner, spec, at).map_err(|mut error| {
            (error["start"], error["end"]) = (here().0.into(), here().1.into());
            error
        })?;
        if source.foreign || source.mark != decl.access(field).map(|hidden| !hidden) {
            return Err(private_error(here()));
        }
        Ok(())
    }

    /// Only the file that marks a private field declares it. Any other part of
    /// a composed struct, marked or not, could set it, read it, give it a
    /// default or clear the one it has.
    pub(super) fn check_marks(&self, id: usize, traits: &[usize], at: Span) -> Result<()> {
        let parts = || std::iter::once(&id).chain(traits);
        let mut files: HashMap<&str, usize> = HashMap::new();
        for &part in parts() {
            for (field, _) in &self.declarations[part].private {
                files.entry(field).or_insert_with(|| self.owner_of(part));
            }
        }
        if files.is_empty() {
            return Ok(());
        }
        for &part in parts() {
            let file = self.owner_of(part);
            for (field, _) in &self.declarations[part].members {
                if files
                    .get(field.as_str())
                    .is_some_and(|&marked| marked != file)
                {
                    let own = self.declarations[id];
                    return Err(private_error(self.field_at(
                        self.owner_of(id),
                        own,
                        field,
                        at,
                    )));
                }
            }
        }
        Ok(())
    }

    /// A nested variant cannot declare a field its parent already has, which
    /// could make it optional or loosen it.
    pub(super) fn check_variant(
        &self,
        owner: usize,
        decl: &Refinement,
        traits: &[usize],
        at: Span,
    ) -> Result<()> {
        // `Enum#name` payload records are not variants.
        if !decl.name.contains('.') || decl.name.contains('#') {
            return Ok(());
        }
        for (field, _) in &decl.members {
            if traits
                .iter()
                .any(|&t| self.declarations[t].members.iter().any(|(n, _)| n == field))
            {
                return Err(err(
                    "KS_DUPLICATE",
                    self.field_at(owner, decl, field, at),
                    "A nested struct already has this field from its parent",
                ));
            }
        }
        Ok(())
    }

    /// The `name` of `alias.Outer.name(..)`, the constructor of an imported
    /// nested variant. A local one is an ordinary dotted name.
    pub(super) fn imported_variant(
        &self,
        module: usize,
        alias: &str,
        outer: &str,
        name: &str,
    ) -> Option<(usize, String)> {
        let target = *self.modules[module].imports.get(alias)?;
        let variant = format!("{outer}.{name}");
        self.names[target]
            .contains_key(variant.as_str())
            .then_some((target, variant))
    }

    /// A constructor parameter's type as `describe` writes it.
    pub(super) fn param_kind(&self, owner: usize, kind: &str) -> String {
        if kind.starts_with(FROM) {
            return self.derived_kind(owner, kind);
        }
        kind.to_owned()
    }

    /// The source type of a derived field as `describe` writes it.
    pub(super) fn derived_kind(&self, owner: usize, kind: &str) -> String {
        let resolved = self.resolve(owner, kind);
        let plain = resolved.strip_prefix("hidden ").unwrap_or(&resolved);
        let mark = if is_hidden(&resolved) { "hidden " } else { "" };
        let name = plain.trim_end_matches('?');
        let inline = rule_id(name)
            .map(|id| self.declarations[id])
            .filter(|decl| decl.name.contains('#'));
        match inline {
            Some(decl) => format!("{mark}{}{}", decl.base, &plain[name.len()..]),
            None => format!("{mark}{}", self.written_kind(plain)),
        }
    }
}
