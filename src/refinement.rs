// A rule is data only. The same code checks constants and dynamic inputs in
// both backends. Values keep the representation of their base type.
use crate::{gc::Shared, values::Val};
use std::collections::{BTreeMap, BTreeSet};

// Source names never contain '#'. A numeric ID refers to one declaration
// in one module, even when multiple imports use the same type name.
pub fn rule_id(t: &str) -> Option<usize> {
    t.trim_end_matches('?').strip_prefix('#')?.parse().ok()
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub base: &'static str,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub one_of: bool,
    pub fold: u8,
    pub numbers: Vec<i64>,
    pub text: Vec<String>,
    pub variants: Vec<String>,
    pub fields: BTreeMap<String, String>,
    /// Fields declared `name?: T`. An absent one reads as `null`.
    pub optional: BTreeSet<String>,
    /// The declared name, reported as `expected` by a catchable boundary.
    pub name: String,
}

/// Mapping flags in fixed order: trim, then lower or upper.
pub fn fold(flags: u8, text: &str) -> String {
    let text = if flags & 1 != 0 { text.trim() } else { text };
    match flags {
        f if f & 2 != 0 => text.to_lowercase(),
        f if f & 4 != 0 => text.to_uppercase(),
        _ => text.to_owned(),
    }
}

impl Rule {
    pub fn check(
        &self,
        input: Val,
        nullable: bool,
        choice: bool,
        rules: &[Rule],
    ) -> Result<Val, String> {
        if (nullable && matches!(input, Val::Null)) || (choice && matches!(input, Val::Bool(false)))
        {
            return Ok(Val::Null);
        }
        self.validate(input, rules, 0)
    }

    fn validate(&self, input: Val, rules: &[Rule], depth: usize) -> Result<Val, String> {
        let value = input.coerce(self.base)?;
        if let Val::Map(items) = &value {
            // Recursive interfaces follow the input, never the declaration
            // graph alone. Bound the stack even for a deeply nested input.
            if depth >= 48 {
                return Err("KS_RESOURCE_LIMIT".into());
            }
            let mut copy = None;
            for (key, kind) in &self.fields {
                let Some(raw) = items.get(key) else {
                    // An absent optional field stays absent and reads as null.
                    if self.optional.contains(key) {
                        continue;
                    }
                    return Err("KS_FIELD".into());
                };
                if raw.ty() == kind.trim_end_matches('?')
                    || kind == "any"
                    || kind.ends_with('?') && matches!(raw, Val::Null)
                {
                    continue;
                }
                let checked = match rule_id(kind) {
                    Some(id) => rules[id].validate(raw.clone(), rules, depth + 1)?,
                    None => raw.clone().coerce(kind)?,
                };
                // Preserve aliases to the original map. Only allocate a new
                // map when conversion changes a field's representation.
                if checked != *raw {
                    copy.get_or_insert_with(|| (**items).clone())
                        .insert(key.clone(), checked);
                }
            }
            if let Some(fields) = copy {
                let mut checked = Shared::new(fields);
                checked.metadata = items.metadata.clone();
                let converted = Val::Map(checked);
                converted.check_text_limits()?;
                return Ok(converted);
            }
            return Ok(value);
        }
        if !self.variants.is_empty() {
            let Val::Str(name) = &value else {
                return Err("KS_TYPE".into());
            };
            return self
                .variants
                .binary_search_by(|variant| variant.as_str().cmp(name))
                .map(|_| value)
                .map_err(|_| "KS_ENUM".into());
        }
        let value = match &value {
            Val::Str(s) if self.fold != 0 => {
                let mapped = fold(self.fold, s);
                if mapped == **s {
                    value
                } else {
                    Val::Str(mapped.into())
                }
            }
            _ => value,
        };
        let (n, listed) = match &value {
            Val::Int(n) => (*n, self.numbers.binary_search(n).is_ok()),
            Val::Str(s) => (
                s.chars().count() as i64,
                self.text.binary_search_by(|t| t.as_str().cmp(s)).is_ok(),
            ),
            // A checked handle includes its leading @ and is ASCII.
            Val::Handle(s) => (
                (s.len() - 1) as i64,
                self.text.binary_search_by(|v| v.as_str().cmp(s)).is_ok(),
            ),
            _ => return Err("KS_TYPE".into()),
        };
        if listed != self.one_of
            || self.min.is_some_and(|min| n < min)
            || self.max.is_some_and(|max| n > max)
        {
            Err("KS_REFINEMENT".into())
        } else {
            Ok(value)
        }
    }
}

// Cold path after a failed check: one pass to the first failing declared
// field, so the cost stays linear in the input. Names come from declarations.
pub fn locate(input: Val, ty: &str, rules: &[Rule]) -> (String, String) {
    let mut keys = vec![];
    let expected = fault(input, ty, rules, 0, &mut keys).unwrap_or_else(|| name(ty, rules));
    keys.reverse();
    (keys.join("."), expected)
}

fn name(ty: &str, rules: &[Rule]) -> String {
    match rule_id(ty) {
        Some(id) if ty.ends_with('?') => format!("{}?", rules[id].name),
        Some(id) => rules[id].name.clone(),
        None => ty.to_owned(),
    }
}

fn fault(
    input: Val,
    ty: &str,
    rules: &[Rule],
    depth: usize,
    keys: &mut Vec<String>,
) -> Option<String> {
    if ty.ends_with('?') && matches!(input, Val::Null) {
        return None;
    }
    let Some(rule) = rule_id(ty).map(|id| &rules[id]) else {
        return input.coerce(ty).err().map(|_| ty.to_owned());
    };
    if rule.fields.is_empty() || depth >= 48 {
        return rule
            .validate(input, rules, depth)
            .err()
            .map(|_| name(ty, rules));
    }
    let Ok(Val::Map(items)) = input.coerce(rule.base) else {
        return Some(name(ty, rules));
    };
    for (key, kind) in &rule.fields {
        let found = match items.get(key) {
            None if rule.optional.contains(key) => None,
            None => Some(name(kind, rules)),
            Some(raw) if raw.ty() == kind.trim_end_matches('?') || kind == "any" => None,
            // Report an optional field's declared type, not its nullable read.
            Some(raw) if rule.optional.contains(key) => fault(
                raw.clone(),
                kind.trim_end_matches('?'),
                rules,
                depth + 1,
                keys,
            ),
            Some(raw) => fault(raw.clone(), kind, rules, depth + 1, keys),
        };
        if found.is_some() {
            keys.push(key.clone());
            return found;
        }
    }
    None
}
