//! One record for a `Self` or `Self.Partial` parameter: `Note->add({..})` or
//! `Note->add(note)`. The parameter takes named fields or one argument in its
//! own place, never both, and where the argument stands decides. The library
//! gets a plain map either way, checked against a copy of the model's rule.
use super::*;

/// What a copy of a model's rule checks.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum View {
    /// A typed or parsed value: an optional field may be absent, and a private
    /// one needs the proof its type gave it.
    Value,
    /// Fields written at the call, which the compiler has seen: every one.
    Written,
    /// Some of the fields, each as the plain value a query compares.
    Some,
    /// The same with a relation among them, which the library answers for.
    Named,
    /// A generic record that holds this model's, which may lack relations.
    Returned(usize),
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
        "A relation is not part of the record. Leave it out",
    )
}

pub(super) fn unknown_label(at: Span) -> Value {
    err("KS_LABEL", at, "Unknown field of this model")
}

/// A record beside its own fields, reported at the first field.
pub(super) fn mixed(first: &Arg) -> Value {
    err(
        "KS_ARGUMENT",
        (first.start, first.end),
        "Give one record, or name its fields together",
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
        let relations = match view {
            View::Named => vec![],
            _ => self.relations(record),
        };
        let mut rule = self.program.rules[record].clone();
        let mut changed = !relations.is_empty();
        for name in &relations {
            rule.fields.remove(name);
            rule.optional.remove(name);
        }
        if view != View::Value {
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

    /// Whether data of this kind can hold a struct with private fields, which
    /// only its own file's literal may set.
    fn seals(&self, kind: &str, seen: &mut HashSet<usize>) -> bool {
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let Some(id) = rule_id(kind.trim_end_matches('?').trim_end_matches("[]")) else {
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
        partial: bool,
        fields: &[Written],
        whole: Span,
    ) -> Result<View> {
        let mut view = if partial { View::Some } else { View::Written };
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
            let key = self.key(name);
            self.emit(Op::String(key));
            self.field_value(value, &if partial { plain(&kind) } else { kind })?;
        }
        if !partial {
            for (name, from, default) in self.left_out(record, &written, true) {
                let key = self.key(name);
                self.emit(Op::String(key));
                let kind = self.cx.program.rules[record].fields[name].clone();
                self.default_argument(from, &kind, default)?;
                written.insert(name);
            }
            // A field without a default is written even when it may be null.
            let view = self.cx.view(record, View::Written);
            let mut needed = self.cx.program.rules[view].fields.keys();
            if let Some(missing) = needed.find(|name| !written.contains(name)) {
                let text = format!("Missing required field {missing}");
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
            self.emit(Op::Method(empty, 0));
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

    /// One argument that is the whole record of a `Self` or `Self.Partial`
    /// parameter.
    pub(super) fn whole_record(
        &mut self,
        record: usize,
        parameter: &crate::syntax::Param,
        value: &Expr,
        place: Place,
    ) -> Result<Option<Late>> {
        let partial = parameter.ty.starts_with(queries::PARTIAL);
        let optional = parameter.optional || parameter.ty.ends_with('?');
        if let E::Map(items, keys) = &value.kind
            && items.len() == keys.len()
        {
            return self.record_literal(record, partial, optional, value, place);
        }
        if partial {
            return self.partial_value(record, optional, value, place);
        }
        // A literal in a branch is written here too, so it names every field.
        // Its values are checked with the record it gives.
        let written = self.cx.view(record, View::Written);
        self.literal(value, &format!("#{written}"), false)?;
        let view = self.cx.view(record, View::Value);
        let expected = format!("#{view}");
        let actual = self.expr_for(value, &expected)?;
        let base = self.cx.underlying(&actual);
        if !is_hidden(&actual)
            && !matches!(base.trim_end_matches('?'), "map" | "any" | "null")
            && !base.contains('|')
        {
            return Err(err("KS_TYPE", span(value), "Expected one record"));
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

    fn record_literal(
        &mut self,
        record: usize,
        partial: bool,
        optional: bool,
        value: &Expr,
        place: Place,
    ) -> Result<Option<Late>> {
        let E::Map(items, keys) = &value.kind else {
            return Ok(None);
        };
        let at = span(value);
        if partial && items.is_empty() {
            if !optional {
                return Err(err("KS_MISSING", at, "Name at least one field"));
            }
            self.emit(Op::Null);
            return Ok(None);
        }
        // The fields are named in source, so a key the model lacks, a missing
        // one or a relation is refused as in any typed literal.
        let view = self.cx.view(
            record,
            match partial {
                true => View::Some,
                false => View::Written,
            },
        );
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
        let view = self.written_fields(record, partial, &fields, at)?;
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
                "Check the data as a struct first, or name the fields",
            ));
        };
        let fields = self.cx.program.rules[given].fields.clone();
        let mut empty = optional;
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
            // field, not even in the file that declares it.
            let private = self.cx.private_field(given, name);
            if private.is_some_and(|(module, set)| !set && module != self.module)
                || given != record && self.cx.private_field(record, name).is_some()
            {
                return Err(private_error(at));
            }
            empty &= self.cx.program.rules[given].optional.contains(name);
            // Only the types are compared here. The value is checked as one.
            let before = self.body.ops.len();
            self.cast(kind.trim_end_matches('?'), &plain(&wanted), None)?;
            self.body.ops.truncate(before);
            self.spans.truncate(before);
        }
        self.at = saved;
        let view = self.cx.view(record, View::Some);
        self.check(Check { view, empty, at }, place)
    }
}
