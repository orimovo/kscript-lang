// F8: receiver-bound `Self` forms on `self` exports. A library writes
// `fn dispatch(self: Spec, payload: Self)` for every field of the model,
// `fn where(self: Query, match: Self.Partial)` for some of them, `column:
// Self.Field` for one name and `list<Self.Path>` for relations of relations.
// `Self.New` is `Self` without the fields the library fills in, and
// `Self.Filter` a condition such as `.pages > 300`.
// The compiler binds each to the block-declared model that started the chain.
use super::*;

/// A block-declared record interface and its `Field` enum.
pub(super) type Model = (usize, usize);

/// Some of the model's fields. Only a parameter takes it.
pub(super) const PARTIAL: &str = "Self.Partial";

/// Every field but those the library fills in, such as a numbered ID. Only a
/// parameter takes it.
pub(super) const NEW: &str = "Self.New";

/// One relation after another, `.books.notes`. Only a parameter takes it.
pub(super) const PATH: &str = "Self.Path";
const PATHS: &str = "Self.Path[]";

/// The most relations one path names.
const MAX_PATH: usize = 8;

/// A form that stands for what a caller writes, so no result is one.
pub(super) fn written_form(ty: &str) -> bool {
    matches!(
        ty.trim_end_matches('?'),
        PARTIAL | NEW | PATH | PATHS | filters::FILTER
    )
}

/// A parameter that collects the named arguments that are model fields.
pub(super) fn collects(ty: &str) -> bool {
    whole(ty) || ty == PARTIAL
}

/// A parameter that takes every field, less those the library fills in.
pub(super) fn whole(ty: &str) -> bool {
    matches!(ty, "Self" | NEW)
}

/// `Paged<Self>` with `item` for each `Self`, the result of a verb that puts
/// its records in a generic one. `None` for any other type.
pub(super) fn holding(ty: &str, item: &str) -> Option<String> {
    let plain = ty.trim_end_matches('?');
    let (head, args) = instances::split_instance(plain)?;
    if !args.contains(&"Self") {
        return None;
    }
    let args: Vec<_> = args
        .into_iter()
        .map(|arg| if arg == "Self" { item } else { arg })
        .collect();
    Some(format!("{head}<{}>{}", args.join(", "), &ty[plain.len()..]))
}

/// A parameter or result type written in terms of the receiver's model.
pub(crate) fn self_form(ty: &str) -> bool {
    matches!(
        ty.trim_end_matches('?'),
        "Self"
            | PARTIAL
            | NEW
            | "Self[]"
            | "Self.Field"
            | "Self.Field[]"
            | PATH
            | PATHS
            | filters::FILTER
    ) || header_form(ty)
}

/// The word of a written `.author` and where it starts.
pub(super) fn dotted(value: &Expr) -> Option<(&str, usize)> {
    match dotted_path(value)?.as_slice() {
        [word] => Some(*word),
        _ => None,
    }
}

/// The words of a written `.books.notes`, each with where it starts.
fn dotted_path(value: &Expr) -> Option<Vec<(&str, usize)>> {
    let E::Fn(f) = &value.kind else {
        return None;
    };
    let ([param], [stmt]) = (f.params.as_slice(), f.body.as_slice()) else {
        return None;
    };
    let S::Return(Some(body)) = &stmt.kind else {
        return None;
    };
    let (mut words, mut rest) = (vec![], body);
    while let E::Property(base, word, false, at) = &rest.kind {
        words.push((word.as_str(), *at));
        rest = base;
    }
    words.reverse();
    let implicit = crate::syntax::IMPLICIT;
    let own = param.name == implicit && matches!(&rest.kind, E::Name(n) if n == implicit);
    (own && !words.is_empty()).then_some(words)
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
        if let Some(own) = holding(ty, "map") {
            return self.cx.resolve(self.module, &own);
        }
        if !self_form(ty) {
            return self.cx.resolve(self.module, ty);
        }
        let nullable = if ty.ends_with('?') { "?" } else { "" };
        let base = match ty.trim_end_matches('?') {
            "Self" | PARTIAL | NEW | filters::FILTER => "map",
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
        let holds = holding(ty, "map").is_some();
        if !holds && !self_form(ty) {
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
        if let Some(held) = holding(ty, &format!("#{record}")) {
            return Ok(self.cx.resolve(owner, &held));
        }
        let nullable = if ty.ends_with('?') { "?" } else { "" };
        Ok(match ty.trim_end_matches('?') {
            "Self" => format!("#{record}{nullable}"),
            PARTIAL | NEW | filters::FILTER => format!("map{nullable}"),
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
            "Self[]" => format!("#{record}[]{nullable}"),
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
        let Some(words) = dotted_path(value) else {
            return Ok(None);
        };
        let (word, at) = words[0];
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
        if let Some(&(word, at)) = words.get(1) {
            return Err(err(
                "KS_RELATION",
                (at, at + word.len()),
                "This verb takes one level. Name only the first word",
            ));
        }
        let key = self.key(word);
        self.emit(Op::String(key));
        Ok(Some(format!("#{id}")))
    }

    /// What a `Self.Field` parameter of a model takes: a field word, its
    /// text, or a value of an enum whose members are all fields. Data never
    /// names a column, and no hidden or private field is one.
    #[inline(never)]
    pub(super) fn column(
        &mut self,
        value: &Expr,
        expected: &str,
        record: usize,
    ) -> Result<Option<String>> {
        if matches!(value.kind, E::Null) {
            return Ok(None);
        }
        let at = span(value);
        if let Some(kind) = self.field_word(value, expected)? {
            if let Some(words) = dotted_path(value) {
                let (word, start) = words[0];
                self.open_column(record, word, (start, start + word.len()))?;
            }
            return Ok(Some(kind));
        }
        // One field written in place: its text, its bare name or `Enum.member`.
        let written = match &value.kind {
            E::Str(word) => Some(word),
            E::Name(word) if self.find(word).is_err() && self.inline_constant(value).is_none() => {
                Some(word)
            }
            E::Property(_, word, false, _)
                if self.cx.enum_member(self.module, value)?.is_some() =>
            {
                Some(word)
            }
            _ => None,
        };
        if let Some(word) = written {
            if self.cx.program.rules[record].fields.contains_key(word) {
                self.open_column(record, word, at)?;
                // The type check below sees the member itself.
                return match value.kind {
                    E::Str(_) => Ok(None),
                    _ => self.expr_for(value, expected).map(Some),
                };
            }
        }
        // The type check names an unknown member of the model.
        if matches!(value.kind, E::Str(_)) {
            return Ok(None);
        }
        let actual = self.expr_for(value, expected)?;
        let kind = match expected.ends_with('?') {
            true => actual.trim_end_matches('?'),
            false => &actual,
        };
        present(kind, at)?;
        let members = rule_id(kind)
            .map(|id| &self.cx.program.rules[id])
            .filter(|rule| rule.base != "tagged" && !rule.variants.is_empty())
            .map(|rule| rule.variants.clone());
        if kind != "null" {
            let Some(members) = members else {
                let text = "A column is a field word or a value of an enum of this model's fields, not text. For a sort chosen by the visitor declare an enum of the fields you allow";
                return Err(err("KS_TYPE", at, text));
            };
            for member in &members {
                if !self.cx.program.rules[record]
                    .fields
                    .contains_key(member.as_str())
                {
                    let model = &self.cx.declarations[record].name;
                    let text = format!("{member} is not a field of {model}");
                    return Err(err("KS_FIELD", at, &text));
                }
                self.open_column(record, member, at)?;
            }
        }
        Ok(Some(actual))
    }

    /// A query's answer would tell what a hidden or private field holds.
    fn open_column(&self, record: usize, name: &str, at: Span) -> Result<()> {
        let kind = self.cx.program.rules[record].fields.get(name);
        let private = self.cx.private_field(record, name);
        let (code, mark) = if private.is_some_and(|(_, set)| !set) {
            ("KS_PRIVATE", "private")
        } else if kind.is_some_and(|kind| is_hidden(kind)) {
            ("KS_HIDDEN", "hidden")
        } else {
            return Ok(());
        };
        let model = &self.cx.declarations[record].name;
        let text = format!(
            "{name} is {mark} in {model}, so it cannot be used as a column. A condition compares it, as in .{name} == value"
        );
        Err(err(code, at, &text))
    }

    /// `[.books, .books.notes]` where a `list<Self.Path>` is expected, or one
    /// path for a `Self.Path`. The library gets each as its steps, `{name,
    /// relation}`, with the relation as its own model's field describes it.
    /// `Ok(None)` leaves a null, or the library's own call, to the type check.
    #[inline(never)]
    pub(super) fn relation_paths(
        &mut self,
        value: &Expr,
        written: &str,
        model: Option<Model>,
    ) -> Result<Option<String>> {
        let Some((record, _)) = model.filter(|_| !matches!(value.kind, E::Null)) else {
            return Ok(None);
        };
        if written.starts_with(PATHS) {
            let E::List(items) = &value.kind else {
                return Err(unwritten_path(value));
            };
            for item in items {
                self.relation_path(item, record)?;
            }
            self.emit(Op::List(items.len()));
        } else {
            self.relation_path(value, record)?;
        }
        Ok(Some("list".into()))
    }

    fn relation_path(&mut self, value: &Expr, record: usize) -> Result<()> {
        let words = match &value.kind {
            // A bare word, as for a field. A binding of that name is a value.
            E::Name(word) if self.find(word).is_err() && self.inline_constant(value).is_none() => {
                vec![(word.as_str(), value.start)]
            }
            _ => dotted_path(value).ok_or_else(|| unwritten_path(value))?,
        };
        if words.len() > MAX_PATH {
            let text = format!("A path names at most {MAX_PATH} relations");
            return Err(err("KS_LIMIT", span(value), &text));
        }
        let (name, relation) = (self.key("name"), self.key("relation"));
        let mut model = record;
        for &(word, start) in &words {
            let at = (start, start + word.len());
            let Some(kind) = self.cx.program.rules[model].fields.get(word).cloned() else {
                return Err(err("KS_ENUM", at, "Unknown field of this model"));
            };
            let module = &self.cx.modules[self.cx.owner_of(model)];
            let library = exposure::library(module, &self.cx.declarations[model].name);
            let held = library.and_then(|library| {
                let (_, target) = self.cx.related(library, &kind)?;
                Some((library, target))
            });
            let Some((library, target)) = held else {
                return Err(err("KS_RELATION", at, "This field is not a relation"));
            };
            #[cfg(feature = "lsp")]
            if let Some(types) = &mut self.expression_types {
                let owner = self.cx.declarations[model].name.clone();
                let owner = (self.cx.owner_of(model) == 0).then_some(owner);
                let text = format!("{word}: {}", self.cx.written_kind(&kind));
                types.paths.insert(at, (owner, text));
            }
            self.emit(Op::String(name));
            let key = self.key(word);
            self.emit(Op::String(key));
            self.emit(Op::String(relation));
            self.relation_step(library, model, word, &kind, at)?;
            self.emit(Op::Map(2));
            model = target;
        }
        self.emit(Op::List(words.len()));
        Ok(())
    }

    /// Emit what the library was told of the relation `word` of `model`.
    fn relation_step(
        &mut self,
        library: usize,
        model: usize,
        word: &str,
        kind: &str,
        at: Span,
    ) -> Result<()> {
        let modules = self.cx.modules;
        let module = self.cx.owner_of(model);
        let name = &self.cx.declarations[model].name;
        let child = exposure::field_child(&modules[module], name, word);
        let options: Vec<_> = child
            .into_iter()
            .flat_map(|child| &child.modifiers)
            .filter(|modifier| modifier.option())
            .collect();
        let wanted = self.cx.lookup(library, crate::syntax::FIELD_TYPE);
        let members = wanted.map(|id| &self.cx.declarations[id].members);
        let wanted = members.and_then(|m| m.iter().find(|(name, _)| name == "relation"));
        let wanted = wanted.map_or("any", |(_, kind)| kind.trim_end_matches('?'));
        let wanted = self.cx.resolve(library, wanted);
        // It names models as their own file does, not as the caller may.
        #[cfg(feature = "lsp")]
        let types = self.expression_types.take();
        let caller = std::mem::replace(&mut self.module, module);
        let scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
        let mut step = self.relation(library, kind, Some(name), &options, at);
        if let (Err(_), Some(child)) = (&step, child) {
            // The mistake is in the model, so it is reported there.
            let at = (child.start, child.end);
            step = self
                .relation(library, kind, Some(name), &options, at)
                .map_err(|e| in_module(&modules[module], e));
        }
        if let Some(step) = step? {
            let actual = self.expr_for(&step, &wanted)?;
            self.cast(&actual, &wanted, Some(&step))?;
        }
        self.scopes = scopes;
        self.module = caller;
        #[cfg(feature = "lsp")]
        {
            self.expression_types = types;
        }
        Ok(())
    }

    /// `[.posts, .profile]` where a `list<Self.Field>` is expected: each word
    /// is checked against the model, so only a written list is taken.
    #[inline(never)]
    pub(super) fn field_words(
        &mut self,
        value: &Expr,
        model: Option<Model>,
    ) -> Result<Option<String>> {
        let Some((record, fields)) = model else {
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
            let actual = match self.column(item, &expected, record)? {
                Some(kind) => kind,
                None => self.expr_for(item, &expected)?,
            };
            self.cast(&actual, &expected, Some(item))?;
        }
        self.emit(Op::List(items.len()));
        Ok(Some("list".into()))
    }

    /// At a labelled argument that names a model field, emit the run of
    /// model fields that starts there as one map and return where it ends and
    /// what it holds. `done` says the call already has its record.
    #[inline(never)]
    pub(super) fn field_run(
        &mut self,
        f: &Function,
        form: records::View,
        (record, _): Model,
        args: &[Arg],
        index: usize,
        done: bool,
    ) -> Result<Option<(usize, records::View)>> {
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
        // A misspelt parameter is no field beside a record.
        if !fields.contains_key(label.as_str()) {
            return Err(records::unknown_label((arg.start, arg.end)));
        }
        if done {
            return Err(records::mixed(arg));
        }
        let end = args[index..]
            .iter()
            .position(|a| a.label.as_ref().is_none_or(param))
            .map_or(args.len(), |n| index + n);
        let run = &args[index..end];
        // A record as well, in the parameter's own name or by itself.
        let own = f.params.iter().find(|p| collects(&p.ty));
        let own = own.map(|p| p.name.as_str());
        if args[end..].iter().any(|a| match &a.label {
            Some(label) => Some(label.as_str()) == own,
            None => matches!(a.value.kind, E::Map(..)),
        }) {
            return Err(records::mixed(arg));
        }
        let mut fields: Vec<records::Written> = Vec::with_capacity(run.len());
        for arg in run {
            let at = (arg.start, arg.end);
            fields.extend(arg.label.as_ref().map(|name| (name, at, &arg.value)));
        }
        let view = self.written_fields(record, form, &fields, self.at)?;
        Ok(Some((end, view)))
    }
}

fn unwritten_path(value: &Expr) -> Value {
    err(
        "KS_ARGUMENT",
        span(value),
        "Write the relations in place, as in [.books.notes]",
    )
}
