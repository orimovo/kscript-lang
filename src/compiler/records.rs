//! One record for a `Self`, `Self.New` or `Self.Partial` parameter:
//! `Note->add({..})` or `Note->add(note)`. The parameter takes named fields or
//! one argument in its own place, never both, and where the argument stands
//! decides. The library gets a plain map either way, checked against a copy of
//! the model's rule.
use super::*;

/// What a copy of a model's rule checks.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum View {
    /// A typed or parsed value: an optional field may be absent, and a private
    /// one needs the proof its type gave it.
    Value,
    /// Fields written at the call, which the compiler has seen: every one.
    Written,
    /// A `Value` for `Self.New`, without the fields the library fills in.
    Fresh,
    /// The same for fields written at the call.
    New,
    /// Some of the fields, each as the plain value a query compares.
    Some,
    /// The same with a relation among them, which the library answers for.
    Named,
    /// A generic record that holds this model's, which may lack relations.
    Returned(usize),
}

/// The enum in which a library names the types it fills in.
const FILLED: &str = "Filled";

impl View {
    /// What a parameter of the type `ty` takes, written at the call.
    pub(super) fn of(ty: &str) -> Self {
        match ty.trim_end_matches('?') {
            queries::PARTIAL => Self::Some,
            queries::NEW => Self::New,
            _ => Self::Written,
        }
    }
}

/// A written field of a record.
pub(super) type Written<'e> = (&'e String, Span, &'e Expr);

/// A record whose check waits until the arguments after it are evaluated.
pub(super) struct Late {
    slot: usize,
    pub(super) param: usize,
    check: Check,
}

#[derive(Clone, Copy)]
struct Check {
    view: usize,
    /// An empty record is no record, for `values?: Self.Partial`.
    empty: bool,
    at: Span,
}

/// Where a record stands in its call.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub(super) param: usize,
    /// No argument follows.
    pub(super) last: bool,
}

pub(super) fn relation_error(at: Span) -> Value {
    err(
        "KS_ARGUMENT",
        at,
        text!("A relation is not part of the record. Leave it out"),
    )
}

fn filled_error(name: &str, at: Span) -> Value {
    let text = format!("The library fills in {name}. Leave it out");
    err("KS_ARGUMENT", at, &text)
}

pub(super) fn unknown_label(at: Span) -> Value {
    err("KS_LABEL", at, text!("Unknown field of this model"))
}

/// A record beside its own fields, reported at the first field.
pub(super) fn mixed(first: &Arg) -> Value {
    err(
        "KS_ARGUMENT",
        (first.start, first.end),
        text!("Give one record, or name its fields together"),
    )
}

impl Context<'_> {
    /// The rule that checks a record of the model `record` before its library
    /// gets it. Relations are not the record's own data, so no copy has them.
    pub(super) fn view(&mut self, record: usize, view: View) -> usize {
        let made = |v: &&(usize, View, usize)| (v.0, v.1) == (record, view);
        if let Some(&(.., copy)) = self.views.iter().find(made) {
            return copy;
        }
        let mut without = match view {
            View::Named => vec![],
            _ => self.relations(record),
        };
        let mut rule = self.program.rules[record].clone();
        if matches!(view, View::Fresh | View::New) {
            // The database has not made these yet, so no rule reads them.
            let filled = self.filled(record);
            let mut checks = vec![];
            for terms in rule.checks.split_inclusive(|term| term == ";") {
                let reads = |term: &String| {
                    let name = term.strip_prefix(['.', '*']);
                    name.is_some_and(|name| filled.iter().any(|field| field == name))
                };
                if !terms.iter().any(reads) {
                    checks.extend_from_slice(terms);
                }
            }
            rule.checks = checks;
            without.extend(filled);
        }
        let mut changed = !without.is_empty();
        for name in &without {
            rule.fields.remove(name);
            rule.optional.remove(name);
        }
        if !matches!(view, View::Value | View::Fresh) {
            changed |= !rule.numbers.is_empty() || !rule.optional.is_empty();
            rule.numbers.clear();
            rule.text.clear();
            rule.optional.clear();
        }
        if matches!(view, View::Some | View::Named) {
            changed = true;
            rule.checks = partial_checks(&rule);
            rule.optional.extend(rule.fields.keys().cloned());
            for kind in rule.fields.values_mut() {
                *kind = plain(kind);
            }
        }
        let mut copy = record;
        if changed {
            copy = self.program.rules.len();
            self.program.rules.push(rule);
            self.copies.insert(copy, record);
        }
        self.views.push((record, view, copy));
        copy
    }

    /// The fields of the model `record` that its library fills in: those with
    /// a type its `Filled` enum names, such as an ID the database numbers.
    pub(super) fn filled(&self, record: usize) -> Vec<String> {
        let decl = self.declarations[record];
        let module = &self.modules[self.owner_of(record)];
        let Some(library) = exposure::library(module, &decl.name) else {
            return vec![];
        };
        let Some(types) = self.lookup(library, FILLED) else {
            return vec![];
        };
        let names = &self.program.rules[types].variants;
        // Only an `Id` key is filled in. Another key is given with the row.
        let key = exposure::written_key(module, decl)
            .filter(|&(_, word)| word == "Id" && names.iter().any(|n| n == "Id"))
            .map(|(field, _)| field);
        let filled = |(name, kind): &(&String, &String)| {
            let id = rule_id(kind.trim_end_matches('?'));
            key == Some(name)
                || id
                    .and_then(|id| Some((id, self.declarations.get(id)?)))
                    .is_some_and(|(id, d)| names.contains(&d.name) && self.owner_of(id) == library)
        };
        let fields = self.program.rules[record].fields.iter().filter(filled);
        fields.map(|(name, _)| name.clone()).collect()
    }

    /// `Self.New` needs the library to say which types it fills in.
    pub(super) fn names_filled(&self, owner: usize, at: Span) -> Result<()> {
        let types = self.lookup(owner, FILLED);
        let names = types.map(|id| &self.program.rules[id].variants);
        if names.is_some_and(|names| {
            !names.is_empty() && names.iter().all(|name| self.lookup(owner, name).is_some())
        }) {
            return Ok(());
        }
        let text = "Self.New needs the library's own types it fills in, as in enum Filled { Id }";
        Err(err("KS_TYPE", at, text))
    }

    /// Whether data of this kind can hold a struct with private fields, which
    /// only its own file's literal may set.
    fn seals(&self, kind: &str, seen: &mut HashSet<usize>) -> bool {
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let Some(id) = rule_id(innermost(kind)) else {
            return false;
        };
        let rule = &self.program.rules[id];
        if !seen.insert(id) || !matches!(rule.base, "map" | "list" | UNION) {
            return false;
        }
        rule.base == "map" && !rule.numbers.is_empty()
            || rule.fields.values().any(|kind| self.seals(kind, seen))
    }
}

/// A query compares what is stored, so it takes the plain value, and `null`
/// for a column without one.
pub(super) fn plain(kind: &str) -> String {
    let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
    format!("{}?", kind.trim_end_matches('?'))
}

/// The rules between fields, each run only when every field it reads is there.
fn partial_checks(rule: &Rule) -> Vec<String> {
    let mut checks = vec![];
    for terms in rule.checks.split_inclusive(|term| term == ";") {
        let mut names: Vec<&str> = vec![];
        for term in terms {
            if let Some(name) = term.strip_prefix(['.', '*'])
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        checks.extend(names.iter().map(|name| {
            let nullable = rule.fields.get(*name).is_some_and(|k| k.ends_with('?'));
            format!("{}{name}", if nullable { "^" } else { "~" })
        }));
        checks.extend_from_slice(terms);
    }
    checks
}

impl Compiler<'_, '_> {
    /// Emit written fields of the model `record`, then the defaults of those
    /// left out, as one map. `whole` is where a missing field is reported.
    /// Returns what the map holds, for its check.
    pub(super) fn written_fields(
        &mut self,
        record: usize,
        mut view: View,
        fields: &[Written],
        whole: Span,
    ) -> Result<View> {
        let partial = view == View::Some;
        let filled = match view {
            View::New => self.cx.filled(record),
            _ => vec![],
        };
        if fields.len() > 10000 {
            return Err(err("KS_LIMIT", self.at, "Too many keys"));
        }
        let mut written = HashSet::new();
        for &(name, at, value) in fields {
            if !written.insert(name) {
                return Err(err("KS_DUPLICATE", at, "Duplicate field"));
            }
            let Some(kind) = self.cx.program.rules[record].fields.get(name).cloned() else {
                return Err(unknown_label(at));
            };
            if self.cx.is_relation(record, &kind) {
                if !partial {
                    return Err(relation_error(at));
                }
                view = View::Named;
            }
            if filled.contains(name) {
                return Err(filled_error(name, at));
            }
            // Naming a private field is writing or asking for it.
            if self
                .cx
                .private_field(record, name)
                .filter(|&(module, _)| module != self.module)
                .map(|(_, set)| set)
                .is_some_and(|set| {
                    // Reading it is allowed, and a filter that names its
                    // fields cannot be told from a write.
                    set && partial
                })
            {
                let text = format!(
                    "{name} is private set, so only its own file writes it. To filter by it, write .{name} == value"
                );
                return Err(err("KS_PRIVATE", at, &text));
            } else if self
                .cx
                .private_field(record, name)
                .is_some_and(|(module, _)| module != self.module)
            {
                return Err(private_error(at));
            }
            let key = self.key(name);
            self.emit(Op::String(key));
            self.field_value(value, &if partial { plain(&kind) } else { kind })?;
        }
        if !partial {
            let creating = view == View::New;
            for (name, from, default) in self.left_out(record, &written, true, creating) {
                if filled.contains(name) {
                    continue;
                }
                let key = self.key(name);
                self.emit(Op::String(key));
                let kind = self.cx.program.rules[record].fields[name].clone();
                self.default_argument(from, &kind, default)?;
                written.insert(name);
            }
            // A field without a default is written even when it may be null.
            let view = self.cx.view(record, view);
            let mut needed = self.cx.program.rules[view].fields.keys();
            if let Some(missing) = needed.find(|name| !written.contains(name)) {
                let mut text = format!("Missing required field {missing}");
                if self
                    .cx
                    .private_field(record, missing)
                    .is_some_and(|(module, _)| module != self.module)
                {
                    text += ". It is private set and has no default, so only its own file creates this record";
                }
                return Err(err("KS_FIELD", whole, &text));
            }
        }
        self.emit(Op::Map(written.len()));
        Ok(view)
    }

    /// A field's value, checked against its type. Where a `catch` takes the
    /// failure, the check waits for the whole record, which names each field
    /// that fails. What the compiler can tell is refused here either way.
    fn field_value(&mut self, value: &Expr, expected: &str) -> Result<()> {
        let nested = matches!(value.kind, E::Map(..) | E::List(_));
        let late = self.catching && !(nested && self.cx.seals(expected, &mut HashSet::new()));
        let actual = if late && nested {
            self.strict_literal(value, expected)?;
            self.with_ids(value, expected)?
        } else {
            self.expr_for(value, expected)?
        };
        let before = self.body.ops.len();
        self.cast(&actual, expected, Some(value))?;
        let check = match self.body.ops.last() {
            // A union narrowed to one struct marks the value and cannot fail.
            Some(Op::Refine(id, ..)) => {
                self.cx.program.rules[*id].base != UNION || rule_id(expected) == Some(*id)
            }
            Some(Op::Cast(_)) => true,
            _ => false,
        };
        if late && check && self.body.ops.len() == before + 1 {
            self.body.ops.pop();
            self.spans.pop();
        }
        Ok(())
    }

    /// Emit the check of a map of written fields, or keep it for later.
    pub(super) fn checked_fields(
        &mut self,
        record: usize,
        view: View,
        place: Place,
        at: Span,
    ) -> Result<Option<Late>> {
        // Each field was checked where it is written, so without a `catch`
        // only a rule between fields is left.
        let rules = !self.cx.program.rules[record].checks.is_empty();
        if !self.catching && !rules {
            return Ok(None);
        }
        let view = self.cx.view(record, view);
        let empty = false;
        self.check(Check { view, empty, at }, place)
    }

    fn check(&mut self, check: Check, place: Place) -> Result<Option<Late>> {
        if !self.catching || place.last {
            return self.run_check(check).map(|()| None);
        }
        let slot = self.slot()?;
        self.emit(Op::Store(slot));
        Ok(Some(Late {
            slot,
            param: place.param,
            check,
        }))
    }

    /// The check that waited for the arguments after its record.
    pub(super) fn late_check(&mut self, late: &Late) -> Result<()> {
        self.emit(Op::Load(late.slot));
        self.run_check(late.check)?;
        self.clear_from(late.slot);
        self.live = late.slot;
        Ok(())
    }

    fn run_check(&mut self, check: Check) -> Result<()> {
        let op = match self.catching {
            true => Op::Boundary(self.key(&format!("#{}", check.view))),
            false => Op::Refine(check.view, false, false),
        };
        let pc = self.emit(op);
        self.spans[pc] = check.at;
        if check.empty {
            let slot = self.slot()?;
            self.emit(Op::Store(slot));
            self.emit(Op::Load(slot));
            let empty = self.key("isEmpty");
            self.emit(Op::Method(empty as u32, 0));
            let held = self.emit(Op::BranchFalse(0));
            self.emit(Op::Null);
            let done = self.emit(Op::Jump(0));
            self.patch(held);
            self.emit(Op::Load(slot));
            self.patch(done);
            self.clear_from(slot);
            self.live = slot;
        }
        Ok(())
    }

    /// One argument that is the whole record of a `Self`, `Self.New` or
    /// `Self.Partial` parameter.
    pub(super) fn whole_record(
        &mut self,
        record: usize,
        parameter: &crate::syntax::Param,
        value: &Expr,
        place: Place,
    ) -> Result<Option<Late>> {
        let form = View::of(&parameter.ty);
        let optional = parameter.optional || parameter.ty.ends_with('?');
        if let E::Map(items, keys) = &value.kind
            && items.len() == keys.len()
        {
            return self.record_literal(record, form, optional, value, place);
        }
        if form == View::Some {
            return self.partial_value(record, optional, value, place);
        }
        // A literal in a branch is written here too, so it names every field.
        // Its values are checked with the record it gives.
        let written = self.cx.view(record, form);
        self.literal(value, &format!("#{written}"), false)?;
        let whole = form == View::Written;
        let view = self
            .cx
            .view(record, if whole { View::Value } else { View::Fresh });
        let expected = format!("#{view}");
        let actual = self.expr_for(value, &expected)?;
        let base = self.cx.underlying(&actual);
        if !is_hidden(&actual)
            && !matches!(base.trim_end_matches('?'), "map" | "any" | "null")
            && !base.contains('|')
        {
            return Err(err("KS_TYPE", span(value), text!("Expected one record")));
        }
        let mut actual = actual;
        let fresh = view == self.cx.view(record, View::Fresh);
        let mut view = view;
        // A struct that names no hidden or private field is the author's list
        // of what is written, so the record may come from it.
        if self.refuse_sealed(record, &actual, span(value))? {
            view = self.cx.opened(view);
        }
        let expected = format!("#{view}");
        if fresh && form == View::New && self.fill_new(record, view, &actual, span(value))? {
            actual = "map".into();
        }
        let before = self.body.ops.len();
        self.cast(&actual, &expected, Some(value))?;
        if self.body.ops.len() == before || !matches!(self.body.ops.last(), Some(Op::Refine(..))) {
            return Ok(None);
        }
        self.body.ops.pop();
        self.spans.pop();
        let (at, empty) = (span(value), false);
        self.check(Check { view, empty, at }, place)
    }

    /// A struct of another type never becomes a model with a hidden field:
    /// the model's own value is read from the library or written in code.
    pub(super) fn other_shape(&self, actual: &str, expected: &str, at: Span) -> Result<()> {
        let Some(record) = rule_id(expected.trim_end_matches('?')) else {
            return Ok(());
        };
        let rules = &self.cx.program.rules;
        let closed = self.cx.takes_no_data(record);
        let shaped = closed
            && rule_id(actual.trim_end_matches('?')).is_some_and(|id| {
                let given = &rules[id];
                given.base == "map"
                    && !given.fields.is_empty()
                    && !self.same_model(actual.trim_end_matches('?'), record)
            });
        if !shaped {
            return Ok(());
        }
        let model = &self.cx.declarations[record].name;
        let text = format!(
            "A value of another type cannot become a {model}, which has a hidden field. Write its fields, as in {{name: value.name}}"
        );
        Err(err("KS_HIDDEN", at, &text))
    }

    /// Who chooses the field of a write, code or data, is decided where it is
    /// written. A name in quotes or of a constant and a written `{...}` are
    /// code. Anything else is data: it takes a model's mark off the value, and
    /// does not compile on a value typed as the model.
    pub(super) fn chosen_fields(&mut self, base: &str, method: &str, args: &[Arg]) -> Result<()> {
        let written = args
            .first()
            .is_some_and(|arg| match (method, &arg.value.kind) {
                ("merge", kind) => matches!(kind, E::Map(..)),
                (_, E::Str(_)) => true,
                _ => self.inline_constant(&arg.value).is_some(),
            });
        if written {
            return Ok(());
        }
        let model = rule_id(base.trim_end_matches('?')).filter(|&id| self.cx.closed(id));
        if let Some(record) = model.filter(|_| method != "remove") {
            let model = &self.cx.declarations[record].name;
            let text = format!(
                "{model} has a hidden field, so {method} names its fields in code, as in set(\"name\", value)"
            );
            let at = args.first().map_or((0, 0), |arg| (arg.start, arg.end));
            return Err(err("KS_HIDDEN", at, &text));
        }
        let data = self.key("#data");
        self.emit(Op::Method(data as u32, 0));
        Ok(())
    }

    /// Another struct's value, which may be data, names no hidden or private
    /// field of the model. Says whether `actual` is nothing but such structs.
    fn refuse_sealed(&self, record: usize, actual: &str, at: Span) -> Result<bool> {
        let mut shaped = true;
        for part in actual.trim_end_matches('?').split('|') {
            let part = part.trim_end_matches('?');
            let id = rule_id(part).filter(|_| !self.same_model(part, record));
            let Some(given) = id.map(|id| &self.cx.program.rules[id]) else {
                shaped = false;
                continue;
            };
            if given.base == UNION {
                for kind in given.fields.values() {
                    shaped &= self.refuse_sealed(record, kind, at)?;
                }
            } else if given.base == "map" && !given.fields.is_empty() {
                for name in given.fields.keys() {
                    self.sealed_field(record, name, at)?;
                }
            } else {
                shaped = false;
            }
        }
        Ok(shaped)
    }

    /// A record of another shape cannot reach this field of the model.
    fn sealed_field(&self, record: usize, name: &str, at: Span) -> Result<()> {
        let fields = &self.cx.program.rules[record].fields;
        let Some(kind) = fields.get(name) else {
            return Ok(());
        };
        let (code, mark) = match self.cx.private_field(record, name) {
            Some(_) => ("KS_PRIVATE", "private"),
            None if is_hidden(kind) => ("KS_HIDDEN", "hidden"),
            None => return Ok(()),
        };
        let model = &self.cx.declarations[record].name;
        let text = format!(
            "{name} is {mark} in {model}. A record of another shape cannot filter on it or write it. Name it at the call, as in {name}: value"
        );
        Err(err(code, at, &text))
    }

    /// With another struct's value on the stack for `Self.New`, put the default
    /// or `null` under each field it may lack. One with neither is refused
    /// here, as the value could never be saved.
    fn fill_new(&mut self, record: usize, view: usize, actual: &str, at: Span) -> Result<bool> {
        let Some(given) = rule_id(actual).map(|id| &self.cx.program.rules[id]) else {
            return Ok(false);
        };
        if given.base != "map" || given.fields.is_empty() || self.same_model(actual, record) {
            return Ok(false);
        }
        let has = |name: &String| given.fields.contains_key(name) && !given.optional.contains(name);
        let rule = &self.cx.program.rules[view];
        let lacks = |(name, _): &(&String, &String)| !has(name);
        let lacking = rule.fields.iter().filter(lacks);
        let mut lacking: Vec<_> = lacking.map(|(n, k)| (n.clone(), k.clone())).collect();
        let written = rule.fields.keys().filter(|name| has(name)).collect();
        let defaults = self.left_out(record, &written, true, false);
        let filled = |name: &String| defaults.iter().find(|(n, ..)| *n == name).copied();
        lacking.retain(|(name, _)| filled(name).is_some() || !rule.optional.contains(name));
        let missing =
            |(name, kind): &&(String, String)| filled(name).is_none() && !kind.ends_with('?');
        if let Some((name, _)) = lacking.iter().find(missing) {
            let text = format!("The value may lack {name}, which has no default. Name the fields");
            return Err(err("KS_FIELD", at, &text));
        }
        if lacking.is_empty() {
            return Ok(false);
        }
        let slot = self.slot()?;
        self.emit(Op::Store(slot));
        let filled_in = |(_, kind): &&(String, String)| !kind.ends_with('?');
        let names: Vec<_> = lacking.iter().filter(filled_in).map(|l| &l.0).collect();
        self.leave_out_nulls(slot, &names);
        for (name, kind) in &lacking {
            let key = self.key(name);
            self.emit(Op::String(key));
            match filled(name) {
                Some((_, from, default)) => self.default_argument(from, kind, default)?,
                None => {
                    self.emit(Op::Null);
                }
            }
        }
        self.emit(Op::Map(lacking.len()));
        self.emit(Op::Load(slot));
        let merge = self.key("merge");
        self.emit(Op::Method(merge as u32, 1));
        self.clear_from(slot);
        self.live = slot;
        Ok(true)
    }

    /// `name?: T` may be given as `null`, which means the same as leaving it
    /// out. Takes such fields out of the record in `slot`.
    fn leave_out_nulls(&mut self, slot: usize, names: &[&String]) {
        let [get, remove] = ["get", "remove"].map(|name| self.key(name));
        for name in names {
            let key = self.key(name);
            self.emit(Op::Load(slot));
            self.emit(Op::String(key));
            self.emit(Op::Null);
            self.emit(Op::Method(get as u32, 2));
            let given = self.emit(Op::KeepValue(0));
            self.emit(Op::Load(slot));
            self.emit(Op::String(key));
            self.emit(Op::Method(remove as u32, 1));
            self.emit(Op::Store(slot));
            self.emit(Op::Null);
            self.patch(given);
            self.emit(Op::Pop);
        }
    }

    /// Whether a value of this type is the model's own record, or a view of it.
    fn same_model(&self, actual: &str, record: usize) -> bool {
        let own = |id: usize| self.cx.copies.get(&id).copied().unwrap_or(id);
        rule_id(actual).is_some_and(|id| own(id) == own(record))
    }

    fn record_literal(
        &mut self,
        record: usize,
        form: View,
        optional: bool,
        value: &Expr,
        place: Place,
    ) -> Result<Option<Late>> {
        let E::Map(items, keys) = &value.kind else {
            return Ok(None);
        };
        let at = span(value);
        if form == View::Some && items.is_empty() {
            if !optional {
                return Err(err("KS_MISSING", at, text!("Name at least one field")));
            }
            self.emit(Op::Null);
            return Ok(None);
        }
        // The fields are named in source, so a key the model lacks, a missing
        // one or a relation is refused as in any typed literal.
        let filled = match form {
            View::New => self.cx.filled(record),
            _ => vec![],
        };
        let mut names = items.iter().zip(keys);
        if let Some(((name, _), &at)) = names.find(|((name, _), _)| filled.contains(name)) {
            return Err(filled_error(name, at));
        }
        let view = self.cx.view(record, form);
        self.literal(value, &format!("#{view}"), true)?;
        for ((name, _), &at) in items.iter().zip(keys) {
            if let Some((module, _)) = self.cx.private_field(record, name)
                && module != self.module
            {
                return Err(private_error(at));
            }
        }
        let fields: Vec<Written> = items
            .iter()
            .zip(keys)
            .map(|((name, value), &at)| (name, at, value))
            .collect();
        let view = self.written_fields(record, form, &fields, at)?;
        self.checked_fields(record, view, place, at)
    }

    /// A struct whose every field is one of the model's. The library gets the
    /// fields the value holds.
    fn partial_value(
        &mut self,
        record: usize,
        optional: bool,
        value: &Expr,
        place: Place,
    ) -> Result<Option<Late>> {
        let at = span(value);
        let actual = self.expr(value)?;
        if is_hidden(&actual) {
            return Err(hidden_error(at));
        }
        if actual != "null" {
            present(&actual, at)?;
        }
        let given = rule_id(&actual).filter(|&id| {
            let rule = &self.cx.program.rules[id];
            rule.base == "map" && !rule.fields.is_empty()
        });
        let Some(given) = given else {
            return Err(err(
                "KS_TYPE",
                at,
                text!("Check the data as a struct first, or name the fields"),
            ));
        };
        let fields = self.cx.program.rules[given].fields.clone();
        let mut empty = optional;
        let mut open = vec![];
        let saved = std::mem::replace(&mut self.at, at);
        for (name, kind) in &fields {
            let wanted = self.cx.program.rules[record].fields.get(name).cloned();
            let related = wanted
                .as_ref()
                .is_some_and(|kind| self.cx.is_relation(record, kind));
            // A model's own relations are not part of it.
            if given == record && related {
                continue;
            }
            let Some(wanted) = wanted.filter(|_| !related) else {
                let text = format!("The model has no field {name}. Name the fields instead");
                return Err(err("KS_FIELD", at, &text));
            };
            // Another struct's value may be data, which never sets a private
            // or hidden field, not even in the file that declares it.
            let private = self.cx.private_field(given, name);
            if private.is_some_and(|(module, set)| !set && module != self.module) {
                return Err(private_error(at));
            }
            if given != record {
                self.sealed_field(record, name, at)?;
            }
            let left_out = self.cx.program.rules[given].optional.contains(name);
            empty &= left_out;
            if left_out && !wanted.ends_with('?') {
                open.push(name);
            }
            // Only the types are compared here. The value is checked as one.
            let before = self.body.ops.len();
            self.cast(kind.trim_end_matches('?'), &plain(&wanted), None)?;
            self.body.ops.truncate(before);
            self.spans.truncate(before);
        }
        self.at = saved;
        if !open.is_empty() {
            let slot = self.slot()?;
            self.emit(Op::Store(slot));
            self.leave_out_nulls(slot, &open);
            self.emit(Op::Load(slot));
            self.clear_from(slot);
            self.live = slot;
        }
        let view = self.cx.view(record, View::Some);
        self.check(Check { view, empty, at }, place)
    }
}
