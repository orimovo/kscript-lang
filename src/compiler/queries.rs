// F8: receiver-bound `Self` forms on `self` exports. A library writes
// `fn dispatch(self: Spec, payload: Self)` for every field of the model,
// `fn where(self: Query, match: Self.Partial)` for some of them and `column:
// Self.Field` for one name. The compiler binds each to the block-declared
// model that started the chain.
use super::*;

/// A block-declared record interface and its `Field` enum.
pub(super) type Model = (usize, usize);

/// Some of the model's fields. Only a parameter takes it.
pub(super) const PARTIAL: &str = "Self.Partial";

/// A parameter that collects the named arguments that are model fields.
pub(super) fn collects(ty: &str) -> bool {
    matches!(ty, "Self" | PARTIAL)
}

/// A parameter or result type written in terms of the receiver's model.
pub(crate) fn self_form(ty: &str) -> bool {
    matches!(
        ty.trim_end_matches('?'),
        "Self" | PARTIAL | "Self[]" | "Self.Field" | "Self.Field[]"
    ) || header_form(ty)
}

/// The word of a written `.author` and where it starts.
pub(super) fn dotted(value: &Expr) -> Option<(&str, usize)> {
    let E::Fn(f) = &value.kind else {
        return None;
    };
    let ([param], [stmt]) = (f.params.as_slice(), f.body.as_slice()) else {
        return None;
    };
    let S::Return(Some(body)) = &stmt.kind else {
        return None;
    };
    let E::Property(it, word, false, at) = &body.kind else {
        return None;
    };
    let implicit = crate::syntax::IMPLICIT;
    (param.name == implicit && matches!(&it.kind, E::Name(n) if n == implicit))
        .then_some((word.as_str(), *at))
}

/// `Self.queues`: one of the blocks the receiver's header lists under a label.
pub(crate) fn header_form(ty: &str) -> bool {
    // Host builds only: the production CLI keeps its size.
    cfg!(feature = "host")
        && ty
            .trim_end_matches('?')
            .strip_prefix("Self.")
            .is_some_and(|label| {
                label.starts_with(|c: char| c.is_ascii_lowercase())
                    && label.chars().all(|c| c.is_ascii_alphanumeric())
            })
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
            "Self" | PARTIAL => "map",
            "Self.Field" => "string",
            _ if header_form(ty) => "string",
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
        (lowered(record) && !self.cx.program.rules[fields].variants.is_empty())
            .then_some((record, fields))
    }

    /// The model behind a block-declared record type `#id`, with the module
    /// that declared it. Only a lowered declaration carries member spans.
    #[inline(never)]
    pub(super) fn record_model(&self, record: usize) -> Option<(usize, Model)> {
        let decl = self.cx.declarations.get(record)?;
        if decl.spans.is_empty() {
            return None;
        }
        let module = (0..self.cx.type_ids.len())
            .find(|&m| self.cx.type_ids[m].get(decl.name.as_str()) == Some(&record))?;
        let fields = *self.cx.type_ids[module].get(format!("{}.Field", decl.name).as_str())?;
        (!self.cx.program.rules[fields].variants.is_empty()).then_some((module, (record, fields)))
    }

    /// A model factory call, `Book()` in its own module or `models.Book()`
    /// through an import, tags its value like the script-level binding.
    #[inline(never)]
    pub(super) fn factory_model(&self, owner: usize, name: &str) -> Option<Model> {
        let record = *self.cx.type_ids[owner].get(name)?;
        self.record_model(record).map(|(_, model)| model)
    }

    /// `Book()` or `models.Book()`: a zero-argument model factory.
    #[inline(never)]
    pub(super) fn call_model(&self, callee: &Expr) -> Option<Model> {
        let (owner, name) = match &callee.kind {
            E::Name(name) if self.find(name).is_err() => (self.module, name),
            E::Property(alias, name, false, _) => match &alias.kind {
                E::Name(a) if self.find(a).is_err() => {
                    (*self.cx.modules[self.module].imports.get(a)?, name)
                }
                _ => return None,
            },
            _ => return None,
        };
        let id = *self.cx.names[owner].get(name.as_str())?;
        let f = self.cx.functions[id - 1].1;
        if !f.params.is_empty() || (owner != self.module && !f.export) {
            return None;
        }
        self.factory_model(owner, name)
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
            // The declaring library calling its own verb: `Self` is plain data.
            if cfg!(feature = "host") && owner == self.module {
                return Ok(self.own_type(ty));
            }
            return Err(err(
                "KS_TYPE",
                self.at,
                "This method needs a receiver with a declared model",
            ));
        };
        let nullable = if ty.ends_with('?') { "?" } else { "" };
        Ok(match ty.trim_end_matches('?') {
            "Self" => format!("#{record}{nullable}"),
            PARTIAL => format!("map{nullable}"),
            "Self.Field" => format!("#{fields}{nullable}"),
            label if header_form(label) => {
                let Some(id) = self.header_enum(record, &label["Self.".len()..]) else {
                    return Err(err(
                        "KS_TYPE",
                        self.at,
                        "The receiver's header lists no such blocks",
                    ));
                };
                format!("#{id}{nullable}")
            }
            // Typed lists of user types are unsupported (R9).
            _ => "list".into(),
        })
    }

    /// The enum of the blocks a header lists under `label`, declared next to
    /// the record by the block that lowered it.
    #[inline(never)]
    pub(super) fn header_enum(&self, record: usize, label: &str) -> Option<usize> {
        let decl = self.cx.declarations.get(record)?;
        if decl.spans.is_empty() {
            return None;
        }
        // Only the module that declared the record can own its enum.
        let owner = (0..self.cx.type_ids.len())
            .find(|&m| self.cx.type_ids[m].get(decl.name.as_str()) == Some(&record))?;
        let id = *self.cx.type_ids[owner].get(format!("{}.{label}", decl.name).as_str())?;
        (!self.cx.program.rules[id].variants.is_empty()).then_some(id)
    }

    /// `Reading` or `alias.Reading` where a header list's enum is expected
    /// names one of the listed blocks, read as a word. Another name is
    /// `KS_ENUM`; any other expression keeps its ordinary type check.
    #[inline(never)]
    pub(super) fn header_word(&mut self, value: &Expr, expected: &str) -> Result<Option<String>> {
        let (word, at) = match &value.kind {
            E::Name(word) => (word, value.start),
            E::Property(target, word, false, at) if matches!(target.kind, E::Name(_)) => {
                (word, *at)
            }
            _ => return Ok(None),
        };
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
                (at, at + word.len()),
                "Not one of the blocks this header lists",
            ));
        }
        // The block must come from the module the header named it from. An
        // alias this module does not import names nothing.
        let from = match &value.kind {
            E::Property(target, ..) => match &target.kind {
                E::Name(alias) => self.cx.modules[self.module].imports.get(alias).copied(),
                _ => None,
            },
            _ => Some(self.module),
        };
        let listed = self.cx.declarations[id]
            .members
            .iter()
            .find(|m| &m.0 == word)
            .and_then(|m| m.1.parse::<usize>().ok());
        if from.is_none() || from != listed {
            return Err(err(
                "KS_ENUM",
                (at, at + word.len()),
                "Not the block this header lists",
            ));
        }
        let key = self.key(word);
        self.emit(Op::String(key));
        Ok(Some(format!("#{id}")))
    }

    /// `.title` where a `Self.Field` is expected names the field. The
    /// shorthand is read as a word and never compiled as a function.
    #[inline(never)]
    pub(super) fn field_word(&mut self, value: &Expr, expected: &str) -> Result<Option<String>> {
        let Some((word, at)) = dotted(value) else {
            return Ok(None);
        };
        let Some(id) = rule_id(expected) else {
            return Ok(None);
        };
        if self.cx.program.rules[id]
            .variants
            .binary_search_by(|v| v.as_str().cmp(word))
            .is_err()
        {
            return Err(err(
                "KS_ENUM",
                (at, at + word.len()),
                "Unknown field of this model",
            ));
        }
        let key = self.key(word);
        self.emit(Op::String(key));
        Ok(Some(format!("#{id}")))
    }

    /// `[.posts, .profile]` where a `list<Self.Field>` is expected: each word
    /// is checked against the model, so only a written list is taken.
    #[inline(never)]
    pub(super) fn field_words(
        &mut self,
        value: &Expr,
        fields: Option<usize>,
    ) -> Result<Option<String>> {
        let Some(fields) = fields else {
            return Ok(None);
        };
        if matches!(value.kind, E::Null) {
            return Ok(None);
        }
        let E::List(items) = &value.kind else {
            return Err(err(
                "KS_ARGUMENT",
                span(value),
                "Write the fields in place, as in [.title]",
            ));
        };
        let expected = format!("#{fields}");
        for item in items {
            let actual = match self.field_word(item, &expected)? {
                Some(kind) => kind,
                None => self.expr_for(item, &expected)?,
            };
            self.cast(&actual, &expected, Some(item))?;
        }
        self.emit(Op::List(items.len()));
        Ok(Some("list".into()))
    }

    /// At a labelled argument that names a model field, emit the run of
    /// model fields that starts there as one map and return where it ends.
    /// Each field is checked against its type. For `Self.Partial` a `null`
    /// means `IS NULL`. `Self` takes the record's own types and every field.
    #[inline(never)]
    pub(super) fn field_run(
        &mut self,
        f: &Function,
        partial: bool,
        (record, _): Model,
        args: &[Arg],
        index: usize,
        done: bool,
    ) -> Result<Option<usize>> {
        let arg = &args[index];
        let Some(label) = &arg.label else {
            return Ok(None);
        };
        let param = |l: &String| f.params.iter().any(|p| p.name == *l);
        let fields = &self.cx.program.rules[record].fields;
        if param(label) {
            if fields.contains_key(label.as_str()) {
                return Err(err(
                    "KS_ARGUMENT",
                    (arg.start, arg.end),
                    "Field name is also a parameter",
                ));
            }
            return Ok(None);
        }
        if done {
            return Err(err(
                "KS_ARGUMENT",
                (arg.start, arg.end),
                "Keep the model fields together",
            ));
        }
        let end = args[index..]
            .iter()
            .position(|a| a.label.as_ref().is_none_or(param))
            .map_or(args.len(), |n| index + n);
        let run = &args[index..end];
        if run.len() > 10000 {
            return Err(err("KS_LIMIT", self.at, "Too many keys"));
        }
        for (i, arg) in run.iter().enumerate() {
            let range = (arg.start, arg.end);
            let label = arg.label.as_deref().unwrap_or_default();
            if run[..i].iter().any(|a| a.label == arg.label) {
                return Err(err("KS_DUPLICATE", range, "Duplicate field"));
            }
            let Some(kind) = self.cx.program.rules[record].fields.get(label).cloned() else {
                return Err(err("KS_LABEL", range, "Unknown field of this model"));
            };
            let expected = if partial {
                // A query compares what is stored, so it takes the plain
                // value. A hidden one must be revealed here.
                let kind = kind.strip_prefix("hidden ").unwrap_or(&kind);
                let null = if kind.ends_with('?') { "" } else { "?" };
                format!("{kind}{null}")
            } else if self.is_relation(record, &kind) {
                return Err(err(
                    "KS_ARGUMENT",
                    range,
                    "A relation is not part of the record. Leave it out",
                ));
            } else {
                kind
            };
            let k = self.key(label);
            self.emit(Op::String(k));
            let actual = self.expr_for(&arg.value, &expected)?;
            self.cast(&actual, &expected, Some(&arg.value))?;
        }
        let rest = if partial {
            0
        } else {
            self.other_fields(record, run)?
        };
        self.emit(Op::Map(run.len() + rest));
        Ok(Some(end))
    }

    /// Whether a field of this kind is a relation of the library that
    /// declared the model. The rows it names are not the record's own data.
    fn is_relation(&self, record: usize, kind: &str) -> bool {
        let name = &self.cx.declarations[record].name;
        let module = &self.cx.modules[self.cx.owner_of(record)];
        exposure::library(module, name).is_some_and(|library| self.related(library, kind).is_some())
    }

    /// Emit the default of each field of the model that `given` leaves out and
    /// return how many. A field without one must be written, even when it may
    /// be null, as in a record literal.
    #[inline(never)]
    pub(super) fn other_fields(&mut self, record: usize, given: &[Arg]) -> Result<usize> {
        let owner = self.cx.owner_of(record);
        let (modules, decl) = (self.cx.modules, self.cx.declarations[record]);
        let fields: Vec<(String, String)> = self.cx.program.rules[record]
            .fields
            .iter()
            .filter(|(name, _)| {
                !name.starts_with('#') && !given.iter().any(|a| a.label.as_ref() == Some(name))
            })
            .map(|(name, kind)| (name.clone(), kind.clone()))
            .collect();
        let mut count = 0;
        for (name, kind) in fields {
            if self.is_relation(record, &kind) {
                continue;
            }
            let written = exposure::field_child(&modules[owner], &decl.name, &name);
            let Some(default) = written.and_then(|child| child.args.first()) else {
                let text = format!("Missing required field {name}");
                return Err(err("KS_FIELD", self.at, &text));
            };
            let key = self.key(&name);
            self.emit(Op::String(key));
            self.default_argument(owner, &kind, &default.value)?;
            count += 1;
        }
        Ok(count)
    }
}
