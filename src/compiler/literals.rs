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
                self.strict_literal(fallback, expected)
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
                    || self.checked.borrow().contains(&seen)
                {
                    return Ok(());
                }
                let written: HashSet<&str> = items.iter().map(|(k, _)| k.as_str()).collect();
                let fields = || rule.fields.keys().filter(|k| !k.starts_with('#'));
                for ((key, value), &at) in items.iter().zip(keys) {
                    let Some(kind) = rule.fields.get(key).filter(|_| !key.starts_with('#')) else {
                        let unused = fields().filter(|f| !written.contains(f.as_str()));
                        return Err(unknown_field(at, key, unused));
                    };
                    self.strict_literal(value, kind)?;
                }
                match fields()
                    .find(|f| !rule.optional.contains(*f) && !written.contains(f.as_str()))
                {
                    Some(missing) => Err(err(
                        "KS_FIELD",
                        span(e),
                        &format!("Missing required field {missing}"),
                    )),
                    None => {
                        self.checked.borrow_mut().insert(seen);
                        Ok(())
                    }
                }
            }
            _ => Ok(()),
        }
    }
}

fn unknown_field<'a>(at: Span, key: &str, fields: impl Iterator<Item = &'a String>) -> Value {
    // Only a near miss earns a suggestion, and a long key is not compared.
    let near = fields
        .filter(|_| key.len() <= 64)
        .filter(|field| field.len() <= 64)
        .map(|field| (distance(key, field), field))
        .filter(|&(d, field)| d <= 2 && d < field.chars().count())
        .min_by_key(|&(d, _)| d);
    let mut message = "Unknown field".to_owned();
    if key.len() <= 64 {
        message = format!("Unknown field {key}");
    }
    let mut error = err("KS_FIELD", at, &message);
    if let Some((_, field)) = near {
        error["message"] = json!(format!("{message}. Did you mean {field}?"));
        error["fix"] = json!(field);
    }
    error
}

// Edits to turn one name into the other, counting a swapped pair as one.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            rows[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let swap = usize::from(a[i - 1] != b[j - 1]);
                let mut best = (rows[i - 1][j] + 1)
                    .min(rows[i][j - 1] + 1)
                    .min(rows[i - 1][j - 1] + swap);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    best = best.min(rows[i - 2][j - 2] + 1);
                }
                best
            };
        }
    }
    rows[a.len()][b.len()]
}
