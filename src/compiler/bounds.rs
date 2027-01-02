//! What a `type` is made on, and its `min` and `max` as numbers. A rule holds
//! a bound as one `i64`: a whole number, a length, milliseconds, minor units
//! of money or the order of a float.
use super::*;

/// The values a `type` can be made on, besides another such type and a list.
const BASES: &[&str] = &[
    "duration", "email", "float", "handle", "int", "money", "string", "uuid",
];

/// What the rule of a `type` checks values as.
pub(super) struct Made {
    pub base: &'static str,
    /// The type this one adds its rules to.
    pub of: Option<usize>,
    /// What a list holds.
    pub item: Option<String>,
    pub hidden: bool,
}

impl Context<'_> {
    /// Whether a type, or one that it is made on, covers its values.
    pub(super) fn covered(&self, mut id: usize) -> bool {
        for _ in 0..32 {
            let decl = self.declarations[id];
            match self.lookup(self.owner_of(id), &decl.base) {
                Some(next) if !decl.hidden && next != id => id = next,
                _ => return decl.hidden,
            }
        }
        false
    }

    pub(super) fn made_on(&self, owner: usize, decl: &Refinement, at: Span) -> Result<Made> {
        let mut made = Made {
            base: "",
            of: None,
            item: None,
            hidden: decl.hidden,
        };
        let (mut owner, mut written) = (owner, decl.base.as_str());
        // Each step is one type further down. A circle never ends.
        for _ in 0..32 {
            if let Some(&base) = BASES.iter().find(|&&base| base == written) {
                made.base = base;
                return Ok(made);
            }
            if let Some(item) = written.strip_suffix("[]") {
                made.base = "list";
                made.item = Some(self.checked_type(owner, item, at)?);
                return Ok(made);
            }
            let resolved = self.resolve(owner, written);
            let parent = rule_id(resolved.strip_prefix("hidden ").unwrap_or(&resolved))
                .and_then(|id| Some((id, *self.declarations.get(id)?)))
                .filter(|(_, found)| {
                    !found.sealed
                        && !matches!(found.base.as_str(), "interface" | "enum" | "json" | "set")
                        && found.base != crate::syntax::UNION
                });
            let Some((id, found)) = parent else {
                break;
            };
            made.of = made.of.or(Some(id));
            made.hidden |= found.hidden;
            (owner, written) = (self.owner_of(id), found.base.as_str());
        }
        Err(err(
            "KS_TYPE",
            at,
            text!(
                "A type is made on int, float, string, handle, email, uuid, money, duration, list<T> or another such type"
            ),
        ))
    }
}

/// The bounds of `decl` as its rule holds them, and the currency they name.
pub(super) fn bounds(
    decl: &Refinement,
    base: &str,
    at: Span,
) -> Result<([Option<i64>; 2], Option<String>)> {
    let refused = |text: &str| err("KS_REFINEMENT", at, text);
    let mistyped = |text: &str| Err(err("KS_TYPE", at, text));
    let mut currency: Option<String> = None;
    let mut held = [decl.min, decl.max];
    for (bound, written) in held.iter_mut().zip(&decl.written) {
        let Some(number) = *bound else { continue };
        let value = match written {
            Some(text) => Val::literal(text).map_err(|_| refused("Invalid bound"))?,
            None => Val::Int(number),
        };
        *bound = Some(match (base, value) {
            ("float", Val::Float(n)) => crate::refinement::ordered(n),
            ("float", Val::Int(n)) => crate::refinement::ordered(n as f64),
            ("duration", Val::Duration(ms)) => ms,
            ("money", Val::Money(code, units)) => {
                if currency.as_deref().is_some_and(|other| other != &*code) {
                    return Err(refused(text!("min and max name two currencies")));
                }
                currency = Some(code.to_string());
                units
            }
            // Nothing needs a unit or a currency.
            ("duration" | "money", Val::Int(0)) => 0,
            ("duration", _) => return mistyped(text!("Write this bound as a time, such as 1s")),
            ("money", _) => return mistyped(text!("Write this bound as money, such as GBP1.00")),
            (_, Val::Int(n)) if base == "int" || n >= 0 => n,
            _ => return Err(refused("Invalid bounds")),
        });
    }
    if held[0].zip(held[1]).is_some_and(|(min, max)| min > max) {
        return Err(refused("Invalid bounds"));
    }
    Ok((held, currency))
}

/// A bound of a rule as `describe` gives it: a number, or for money and time
/// the text that writes it.
pub(super) fn described(rule: &Rule, bound: Option<i64>) -> serde_json::Value {
    match (rule.base, bound) {
        ("money" | "duration", Some(n)) => crate::words::bound_text(rule, n).into(),
        ("float", Some(n)) => f64::from_bits(crate::refinement::ordered_bits(n)).into(),
        _ => bound.into(),
    }
}
