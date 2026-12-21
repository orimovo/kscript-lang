//! `field from Type.name` takes the type, rules and marks of the source field,
//! so a changed source applies to it. A nested variant only adds fields.
use super::{Context, Result, Span, err, is_hidden, private_error, rule_id};
use crate::syntax::{Refinement, S};

/// How a derived member's type is written, as `from Type.field`.
pub(super) const FROM: &str = "from ";

pub(super) struct Derived {
    /// The resolved type, an inline rule of the source included.
    pub(super) kind: String,
    optional: bool,
    /// The module that marked the source `private` or `private set`, and
    /// whether it is the latter.
    mark: Option<(usize, bool)>,
}

impl Context<'_> {
    pub(super) fn derived(&self, owner: usize, spec: &str, at: Span) -> Result<Derived> {
        let (mut owner, mut spec) = (owner, spec);
        let (mut optional, mut mark) = (None, None);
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
            optional.get_or_insert(decl.optional.iter().any(|n| n == field));
            // The strictest mark wins: any `private` over `private set`.
            mark = mark
                .into_iter()
                .chain(contributors.iter().filter_map(|&c| {
                    let hidden = self.declarations[c].access(field)?;
                    Some((self.owner_of(c), !hidden))
                }))
                .min_by_key(|&(_, set)| set);
            if let Some(next) = kind.strip_prefix(FROM) {
                (owner, spec) = (module, next);
                continue;
            }
            let kind = self.checked_type(module, kind, at)?;
            return Ok(Derived {
                kind: self.inline_rule(module, &decl.name, field, kind),
                optional: optional.unwrap_or_default(),
                mark,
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

    /// A derived member keeps its source's `?` and private mark. A mark can
    /// only be kept in the file that wrote it.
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
        let kept = decl.access(field).map(|hidden| !hidden);
        if source
            .mark
            .is_some_and(|(module, set)| module != owner || kept != Some(set))
        {
            return Err(private_error(here()));
        }
        if decl.optional.iter().any(|n| n == field) != source.optional {
            return Err(err(
                "KS_TYPE",
                here(),
                "Write `?` on a derived field only when its source has it",
            ));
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
