// F8: receiver-bound `Self` forms on `self` exports. A query library writes
// `fn where(self: Query, match: Self): Query` and `column: Self.Field`; the
// compiler binds `Self` to the block-declared model that started the chain.
use super::*;

/// A block-declared record interface and its `Field` enum.
pub(super) type Model = (usize, usize);

/// A parameter or result type written in terms of the receiver's model.
pub(crate) fn self_form(ty: &str) -> bool {
    matches!(ty.trim_end_matches('?'), "Self" | "Self[]" | "Self.Field")
}

impl Compiler<'_, '_> {
    /// A declared type as the declaring library's own body sees it. Inside
    /// the library a `Self` value is plain data: the fields as a map, a
    /// field word as its name.
    #[inline(never)]
    pub(super) fn own_type(&self, ty: &str) -> String {
        if !self_form(ty) {
            return self.cx.resolve(self.module, ty);
        }
        let nullable = if ty.ends_with('?') { "?" } else { "" };
        let base = match ty.trim_end_matches('?') {
            "Self" => "map",
            "Self.Field" => "string",
            _ => "list",
        };
        format!("{base}{nullable}")
    }

    /// `let Book = orm Book(...) { ... }` whose block declared `interface
    /// Book` and `enum Book.Field` in this module. Only a lowered declaration
    /// carries member spans, so a hand-written pair never tags a value.
    #[inline(never)]
    pub(super) fn declared_model(&self, name: &str, value: &Expr) -> Option<Model> {
        if self.function.is_some() || self.scopes.len() != 1 || !matches!(value.kind, E::Scope(..))
        {
            return None;
        }
        let record = self.cx.lookup(self.module, name)?;
        let fields = self.cx.lookup(self.module, &format!("{name}.Field"))?;
        let lowered = |id: usize| !self.cx.declarations[id].spans.is_empty();
        (lowered(record) && self.cx.program.rules[fields].variants.len() > 0)
            .then_some((record, fields))
    }

    /// A query keeps its model while a verb returns a type of the verb's own
    /// library, such as `Query`. A record result such as `Self` ends it.
    #[inline(never)]
    pub(super) fn keeps_model(&self, owner: usize, result: &str) -> bool {
        rule_id(result).is_some_and(|id| {
            self.cx.type_ids[owner].values().any(|&v| v == id)
                && self.cx.program.rules[id].variants.is_empty()
        })
    }

    /// Resolve a declared type, substituting the receiver's model for `Self`.
    #[inline(never)]
    pub(super) fn bound_type(
        &self,
        owner: usize,
        model: Option<Model>,
        ty: &str,
    ) -> Result<String> {
        if !self_form(ty) {
            return Ok(self.cx.resolve(owner, ty));
        }
        let Some((record, fields)) = model else {
            return Err(err(
                "KS_TYPE",
                self.at,
                "This method needs a receiver with a declared model",
            ));
        };
        let nullable = if ty.ends_with('?') { "?" } else { "" };
        Ok(match ty.trim_end_matches('?') {
            "Self" => format!("#{record}{nullable}"),
            "Self.Field" => format!("#{fields}{nullable}"),
            // Typed lists of user types are unsupported (R9).
            _ => "list".into(),
        })
    }

    /// `.title` where a `Self.Field` is expected names the field. The
    /// shorthand is read as a word and never compiled as a function.
    #[inline(never)]
    pub(super) fn field_word(&mut self, value: &Expr, expected: &str) -> Result<Option<String>> {
        let E::Fn(f) = &value.kind else {
            return Ok(None);
        };
        let [param] = f.params.as_slice() else {
            return Ok(None);
        };
        let [
            Stmt {
                kind: S::Return(Some(body)),
                ..
            },
        ] = f.body.as_slice()
        else {
            return Ok(None);
        };
        let E::Property(it, word, false, at) = &body.kind else {
            return Ok(None);
        };
        if param.name != crate::syntax::IMPLICIT
            || !matches!(&it.kind, E::Name(n) if n == crate::syntax::IMPLICIT)
        {
            return Ok(None);
        }
        let Some(id) = rule_id(expected) else {
            return Ok(None);
        };
        if self.cx.program.rules[id]
            .variants
            .binary_search(word)
            .is_err()
        {
            return Err(err(
                "KS_ENUM",
                (*at, at + word.len()),
                "Unknown field of this model",
            ));
        }
        let key = self.key(word);
        self.emit(Op::String(key));
        Ok(Some(format!("#{id}")))
    }

    /// Emit the named arguments that are model fields as one map, each
    /// checked against its field. `null` is always accepted (`IS NULL`).
    #[inline(never)]
    pub(super) fn model_fields(&mut self, record: usize, args: &[&Arg]) -> Result<()> {
        if args.len() > 10000 {
            return Err(err("KS_LIMIT", self.at, "Too many fields"));
        }
        let mut seen = HashSet::new();
        for arg in args {
            let label = arg.label.as_deref().unwrap_or_default();
            if !seen.insert(label) {
                return Err(err("KS_DUPLICATE", (arg.start, arg.end), "Duplicate field"));
            }
            let range = (arg.start, arg.end);
            let Some(kind) = self.cx.program.rules[record].fields.get(label).cloned() else {
                return Err(err("KS_LABEL", range, "Unknown field of this model"));
            };
            let expected = if kind.ends_with('?') {
                kind
            } else {
                format!("{kind}?")
            };
            let k = self.key(label);
            self.emit(Op::String(k));
            let actual = self.expr_for(&arg.value, &expected)?;
            self.cast(&actual, &expected, Some(&arg.value))?;
        }
        self.emit(Op::Map(args.len()));
        Ok(())
    }
}
