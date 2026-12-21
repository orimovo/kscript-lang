//! Step 19: a relation between two block-declared models. A library exports a
//! generic record, such as `HasMany<T>`, and lists `relation` in its
//! `FieldType`. A field `posts: HasMany<Post>` then describes the other model
//! and the one field there that holds this model's ID. The library decides
//! what to query; the compiler never adds a query of its own.
use super::*;
use crate::syntax::FIELD_TYPE;

/// The suffix of the function that builds a model whose relations name no
/// further model, so two models can name each other. No source can spell it.
pub(crate) const PLAIN: &str = ".@plain";

impl Compiler<'_, '_> {
    /// The generic record's ID and the model it names, when a field of this
    /// kind is a relation of the library `owner`.
    fn related(&self, owner: usize, kind: &str) -> Option<(usize, usize)> {
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let (gid, args) = self.cx.instance_view(kind)?;
        let types = self.cx.lookup(owner, FIELD_TYPE)?;
        let asks = |d: &Refinement| d.optional.iter().any(|name| name == "relation");
        let [target] = args.as_slice() else {
            return None;
        };
        (self.cx.owner_of(gid) == owner && asks(self.cx.declarations[types]))
            .then_some((gid, rule_id(target).filter(|_| !target.ends_with('?'))?))
    }

    /// `{kind, by, model}` for a relation field of the model `record`. `model` is
    /// null while building the other side of a relation, which ends the chain.
    #[inline(never)]
    pub(super) fn relation(
        &self,
        owner: usize,
        kind: &str,
        record: Option<&str>,
        at: Span,
    ) -> Result<Option<Expr>> {
        let Some((gid, target)) = self.related(owner, kind) else {
            return Ok(None);
        };
        let fail = |text: &str| Err(err("KS_RELATION", at, text));
        let Some((module, _)) = self.record_model(target) else {
            return fail("A relation names another model");
        };
        let name = &self.cx.declarations[target].name;
        if exposure::library(&self.cx.modules[module], name) != Some(owner) {
            return fail("Both models of a relation need the same library");
        }
        let own = record
            .and_then(|record| self.cx.type_ids[self.module].get(format!("{record}.Id").as_str()));
        let Some(&own) = own else {
            return fail("A model with a relation needs a field of the library's Id type");
        };
        // In a model related to itself its own ID is no link.
        let decl = self.cx.declarations[target];
        let own_name = format!("{name}.Id");
        let key = (record == Some(name) && module == self.module)
            .then(|| decl.members.iter().find(|(_, ty)| *ty == own_name))
            .flatten()
            .map(|(field, _)| field);
        let mut links = self.cx.program.rules[target]
            .fields
            .iter()
            .filter(|(field, kind)| rule_id(kind) == Some(own) && Some(*field) != key);
        let (Some((by, _)), None) = (links.next(), links.next()) else {
            return fail("The other model needs exactly one field of this model's Id type");
        };
        let expr = |kind| Expr {
            kind,
            start: at.0,
            end: at.1,
        };
        let model = if self.function.is_some_and(|f| f.name.ends_with(PLAIN)) {
            E::Null
        } else {
            E::Call(Box::new(expr(self.plain_name(module, name, at)?)), vec![])
        };
        let text = |text: &str| expr(E::Str(text.into()));
        let fields = vec![
            ("kind".into(), text(&self.cx.declarations[gid].name)),
            ("by".into(), text(by)),
            ("model".into(), expr(model)),
        ];
        Ok(Some(expr(E::Map(fields, vec![]))))
    }

    /// The function that builds a model without its relations' models.
    fn plain_name(&self, module: usize, name: &str, at: Span) -> Result<E> {
        let plain = format!("{name}{PLAIN}");
        if module == self.module {
            return Ok(E::Name(plain));
        }
        let imports = &self.cx.modules[self.module].imports;
        let (alias, _) = imports.iter().find(|&(_, &m)| m == module).ok_or_else(|| {
            err(
                "KS_RELATION",
                at,
                "Import the file that declares the other model",
            )
        })?;
        let alias = Expr {
            kind: E::Name(alias.clone()),
            start: at.0,
            end: at.1,
        };
        Ok(E::Property(Box::new(alias), plain, false, at.0))
    }
}
