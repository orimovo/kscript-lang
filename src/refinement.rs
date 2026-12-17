// A rule is data only. The same code checks constants and dynamic inputs in
// both backends. Values keep the representation of their base type.
use crate::{gc::Shared, values::Val};
use std::collections::BTreeMap;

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
    pub numbers: Vec<i64>,
    pub text: Vec<String>,
    pub variants: Vec<String>,
    pub fields: BTreeMap<String, String>,
    /// The declared name, reported as `expected` by a catchable boundary.
    pub name: String,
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
                let raw = items.get(key).ok_or("KS_FIELD")?;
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

// Cold path after a failed check: follow the first failing declared field.
// Each level re-validates one field at its own depth, so the walk stays
// within the same depth limit as `validate`.
pub fn locate(mut input: Val, ty: &str, rules: &[Rule]) -> (String, String) {
    let mut path = String::new();
    let mut ty = ty;
    for depth in 0..48 {
        let Some(rule) = rule_id(ty).map(|id| &rules[id]) else {
            break;
        };
        let Ok(Val::Map(items)) = input.clone().coerce(rule.base) else {
            break;
        };
        let failing = rule.fields.iter().find(|(key, kind)| {
            items.get(*key).is_none_or(|raw| {
                !(raw.ty() == kind.trim_end_matches('?')
                    || *kind == "any"
                    || kind.ends_with('?') && matches!(raw, Val::Null))
                    && match rule_id(kind) {
                        Some(id) => rules[id].validate(raw.clone(), rules, depth + 1).is_err(),
                        None => raw.clone().coerce(kind).is_err(),
                    }
            })
        });
        let Some((key, kind)) = failing else {
            break;
        };
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(key);
        ty = kind;
        match items.get(key) {
            Some(raw) => input = raw.clone(),
            None => break,
        }
    }
    let expected = match rule_id(ty) {
        Some(id) if ty.ends_with('?') => format!("{}?", rules[id].name),
        Some(id) => rules[id].name.clone(),
        None => ty.to_owned(),
    };
    (path, expected)
}
