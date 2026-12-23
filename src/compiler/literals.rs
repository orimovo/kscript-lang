// A record literal written in source says which fields it means, so a key the
// declared type lacks is a mistake there. Values that are already typed, maps
// and parsed text keep projecting onto the declared fields at run time.
use super::*;

impl Compiler<'_, '_> {
    /// Check the literals `e` can produce against the declared type. This only
    /// reports: code generation and runtime projection are unchanged.
    pub(super) fn strict_literal(&self, e: &Expr, expected: &str) -> Result<()> {
        let expected = expected.strip_prefix("hidden ").unwrap_or(expected);
        let expected = expected.trim_end_matches('?');
        match &e.kind {
            E::Ternary(_, a, b) => {
                self.strict_literal(a, expected)?;
                self.strict_literal(b, expected)
            }
            E::Match(_, cases, fallback) => {
                for (_, result) in cases {
                    self.strict_literal(result, expected)?;
                }
                match fallback {
                    Some((_, fallback)) => self.strict_literal(fallback, expected),
                    None => Ok(()),
                }
            }
            E::Binary(a, op, b) if op == "??" => {
                self.strict_literal(a, expected)?;
                self.strict_literal(b, expected)
            }
            E::List(items) => {
                let Some(id) = item_rule(expected) else {
                    return Ok(());
                };
                let rule = &self.cx.program.rules[id];
                // A list of lists names its own item type in a rule.
                let item = match rule.fields.get("#item") {
                    Some(inner) if rule.base == "list" => format!("{inner}[]"),
                    _ => format!("#{id}"),
                };
                items.iter().try_for_each(|v| self.strict_literal(v, &item))
            }
            E::Map(items, keys) if !keys.is_empty() => {
                let Some(id) = rule_id(expected) else {
                    return Ok(());
                };
                let rule = &self.cx.program.rules[id];
                // Each record on the way down asks again, so remember what
                // passed. `map` refuses an oversized literal itself.
                let seen = (self.module, span(e), id);
                if rule.base != "map"
                    || items.len() > 10000
                    || self.checked.borrow().binary_search(&seen).is_ok()
                {
                    return Ok(());
                }
                // The key set `map` uses, so the production CLI carries one.
                let written: HashSet<&String> = items.iter().map(|(k, _)| k).collect();
                let fields = || rule.fields.keys().filter(|k| !k.starts_with('#'));
                for ((key, value), &at) in items.iter().zip(keys) {
                    let Some(kind) = rule.fields.get(key).filter(|_| !key.starts_with('#')) else {
                        let unused = fields().filter(|f| !written.contains(f));
                        return Err(unknown_field(at, key, unused));
                    };
                    self.strict_literal(value, kind)?;
                }
                match fields().find(|f| !rule.optional.contains(*f) && !written.contains(f)) {
                    Some(missing) => Err(err(
                        "KS_FIELD",
                        span(e),
                        &format!("Missing required field {missing}"),
                    )),
                    None => {
                        let mut checked = self.checked.borrow_mut();
                        let slot = checked.binary_search(&seen).unwrap_or_else(|slot| slot);
                        checked.insert(slot, seen);
                        Ok(())
                    }
                }
            }
            _ => Ok(()),
        }
    }
}

fn unknown_field<'a>(at: Span, key: &str, fields: impl Iterator<Item = &'a String>) -> Value {
    let mut message = "Unknown field".to_owned();
    if key.len() > 64 {
        return err("KS_FIELD", at, &message);
    }
    message = message + " " + key;
    // Only a near miss earns a suggestion.
    let near = { fields }.find(|field| near_miss(key.as_bytes(), field.as_bytes()));
    if let Some(field) = near {
        message = message + ". Did you mean " + field + "?";
    }
    let mut error = err("KS_FIELD", at, &message);
    if let Some(field) = near {
        error["fix"] = json!(field);
    }
    error
}

// One letter added, dropped or changed, or a neighbouring pair swapped.
pub(super) fn near_miss(a: &[u8], b: &[u8]) -> bool {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    let same = a.iter().rev().zip(b.iter().rev());
    let end = same.take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[..a.len() - end], &b[..b.len() - end]);
    // Something must be shared, so one letter never suggests another.
    start + end > 0
        && (a.len() <= 1 && b.len() <= 1
            || a.len() == 2 && b.len() == 2 && a[0] == b[1] && a[1] == b[0])
}
