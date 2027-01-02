//! `map<V>`: a map with text keys whose values are `V`. A map written out is
//! checked value by value here; any other map is checked where it enters.
use super::*;
use crate::refinement::{entry, innermost, within};

impl Context<'_> {
    /// The declared type that a list holds, or that a map holds at any depth.
    /// A list of lists of one is no type yet.
    pub(super) fn held_rule(&self, kind: &str) -> Option<usize> {
        let plain = kind.trim_end_matches('?');
        if !plain.contains("map<") {
            return item_rule(plain);
        }
        within(plain)?;
        rule_id(innermost(plain))
    }

    /// The rule that checks a `list<T>` or `map<V>` of a declared type, made
    /// once. `None` for any other kind.
    pub(super) fn container_rule(&mut self, kind: &str) -> Option<usize> {
        self.held_rule(kind)?;
        if let Some(item) = item_rule(kind) {
            return Some(self.list_rule(item));
        }
        let plain = kind.trim_end_matches('?');
        let base = match entry(plain) {
            Some(_) => "dict",
            None => "list",
        };
        let name = self.written_kind(plain);
        Some(self.item_rules(base, within(plain)?, &name))
    }

    /// The `base` rule over `item`, named `name` when it is new.
    pub(super) fn item_rules(&mut self, base: &'static str, item: &str, name: &str) -> usize {
        let rules = &mut self.program.rules;
        let held =
            |r: &Rule| r.base == base && r.fields.get("#item").is_some_and(|kind| &**kind == item);
        if let Some(id) = rules.iter().position(held) {
            return id;
        }
        let mut rule = instances::placeholder();
        rule.base = base;
        rule.fields.insert("#item".into(), item.into());
        rule.name = name.into();
        rules.push(rule);
        rules.len() - 1
    }
}

impl Compiler<'_, '_> {
    /// `{a: x}` where a `map<V>` is expected: each value is written as a `V`.
    pub(super) fn map_items(&mut self, e: &Expr, expected: &str) -> Result<Option<String>> {
        let plain = expected.trim_end_matches('?');
        let (E::Map(items, spans), Some(item)) = (&e.kind, entry(plain)) else {
            return Ok(None);
        };
        // One that the compiler made has no key spans, and stays as it is.
        if items.len() != spans.len() || items.len() > 10000 {
            return Ok(None);
        }
        // A value of a hidden type is covered as it enters.
        let kind = self.item_kind(item);
        let saved = self.at;
        self.at = span(e);
        self.cx.nesting += 1;
        let mut keys = HashSet::new();
        for (key, value) in items {
            if !keys.insert(key) {
                return Err(err("KS_DUPLICATE", span(value), text!("Duplicate map key")));
            }
            let k = self.key(key);
            self.emit(Op::String(k));
            let actual = self.expr_for(value, &kind)?;
            self.cast(&actual, &kind, Some(value))?;
        }
        self.emit(Op::Map(items.len()));
        self.cx.nesting -= 1;
        self.at = saved;
        Ok(Some(plain.to_owned()))
    }

    /// The methods of a map that name its values. The others are those of
    /// every map.
    pub(super) fn map_method(
        &mut self,
        base: &str,
        name: &str,
        args: &[Arg],
    ) -> Result<Option<String>> {
        let base = base.trim_end_matches('?');
        let Some(item) = entry(base) else {
            return Ok(None);
        };
        if args.iter().any(|a| a.label.is_some()) {
            return Ok(None);
        }
        // A value of a hidden type keeps its cover in and out.
        let held = self.item_kind(item);
        let kind = match (name, args) {
            ("get", [key]) => {
                self.operand(&key.value, true)?;
                match item {
                    "any" => item.to_owned(),
                    _ => format!("{held}?"),
                }
            }
            ("get", [key, other]) => {
                self.operand(&key.value, true)?;
                let given = self.expr_for(&other.value, &held)?;
                // A missing value may be asked for as `null`.
                if given == "null" {
                    format!("{held}?")
                } else {
                    self.cast(&given, &held, Some(&other.value))?;
                    held
                }
            }
            ("set", [key, value]) => {
                self.operand(&key.value, true)?;
                let given = self.expr_for(&value.value, &held)?;
                self.cast(&given, &held, Some(&value.value))?;
                base.to_owned()
            }
            ("merge", [other]) => {
                let given = self.expr_for(&other.value, base)?;
                self.cast(&given, base, Some(&other.value))?;
                base.to_owned()
            }
            ("remove", [key]) => {
                self.operand(&key.value, true)?;
                base.to_owned()
            }
            ("sortKeys", []) => base.to_owned(),
            ("values", []) => format!("{item}[]"),
            _ => return Ok(None),
        };
        let k = self.key(name);
        self.emit(Op::Method(k as u32, args.len() as u32));
        Ok(Some(kind))
    }
}
