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
            "A type is made on int, float, string, handle, email, uuid, money, duration, list<T> or another such type",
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
                    return Err(refused("min and max name two currencies"));
                }
                currency = Some(code.to_string());
                units
            }
            // Nothing needs a unit or a currency.
            ("duration" | "money", Val::Int(0)) => 0,
            ("duration", _) => return mistyped("Write this bound as a time, such as 1s"),
            ("money", _) => return mistyped("Write this bound as money, such as GBP1.00"),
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

/// The declaration with each constant that a rule names written in its
/// place: `min: MAX`, `pattern: CODE` and `oneOf: SIZES`.
pub(super) fn named_values<'a>(
    cx: &Context<'_>,
    owner: usize,
    decl: &'a Refinement,
    declared: Span,
) -> Result<std::borrow::Cow<'a, Refinement>> {
    let is_name = |e: &Expr| matches!(e.kind, E::Name(_) | E::Property(..));
    let pattern = decl
        .pattern
        .as_deref()
        .filter(|(_, flags, ..)| flags == "@");
    let bounds = |t: &Option<Box<str>>| t.as_deref().is_some_and(|t| t.starts_with('@'));
    if pattern.is_none() && !decl.written.iter().any(bounds) && !decl.choices.iter().any(is_name) {
        return Ok(std::borrow::Cow::Borrowed(decl));
    }
    let mut made = decl.clone();
    if let Some((name, _, start, end)) = pattern {
        let refused = || err("KS_SYNTAX", (*start, *end), "Write a pattern: /[a-z]+/");
        let path: Vec<&str> = name.split('.').collect();
        let (text, flags) = match cx.constant_written(owner, &path, *start, 0) {
            Some((_, value)) => match &value.kind {
                E::Regex(text) => crate::syntax::pattern_parts(text)
                    .map(|(text, flags)| (text.to_owned(), flags.to_owned()))
                    .ok_or_else(refused)?,
                E::Str(text) => (text.clone(), String::new()),
                _ => return Err(refused()),
            },
            None => return Err(refused()),
        };
        made.pattern = Some(Box::new((text, flags, *start, *end)));
    }
    for side in 0..2 {
        let Some(named) = decl.written[side]
            .as_deref()
            .and_then(|t| t.strip_prefix('@'))
        else {
            continue;
        };
        // Where the name first stands in the rules of this declaration.
        let source: &str = &cx.modules[owner].source;
        let rules = source.get(declared.0..).unwrap_or_default();
        let from = rules.find('{').unwrap_or(0);
        let found = rules[from..]
            .find(named)
            .map(|found| declared.0 + from + found);
        let at = found.map_or(declared, |start| (start, start + named.len()));
        let path: Vec<&str> = named.split('.').collect();
        let number = cx
            .constant_written(owner, &path, at.0, 0)
            .and_then(|(_, value)| match value.kind {
                E::Int(n) => Some(n),
                _ => None,
            });
        let Some(number) = number else {
            let text = "A named bound is a const above the type, written as one whole number";
            return Err(err("KS_SYNTAX", at, text));
        };
        made.written[side] = None;
        *[&mut made.min, &mut made.max][side] = Some(number);
    }
    made.choices.clear();
    for item in &decl.choices {
        let found = match &item.kind {
            E::Name(name) => cx.constant_written(owner, &[name], item.start, 0),
            E::Property(base, name, false, _) => match &base.kind {
                E::Name(alias) => cx.constant_written(owner, &[alias, name], item.start, 0),
                _ => None,
            },
            _ => None,
        };
        // An error sits at the name, which stands in this file.
        let at = |value: &Expr| Expr {
            start: item.start,
            end: item.end,
            ..value.clone()
        };
        match found {
            Some((_, value)) => match &value.kind {
                E::List(items) => made.choices.extend(items.iter().map(at)),
                _ => made.choices.push(at(value)),
            },
            None => made.choices.push(item.clone()),
        }
    }
    Ok(std::borrow::Cow::Owned(made))
}

impl Context<'_> {
    /// What the const at `path`, a name or `alias.name`, is written as, and
    /// the module that writes it. Another module gives an exported one only,
    /// and one of this file stands above `before`.
    fn constant_written(
        &self,
        owner: usize,
        path: &[&str],
        before: usize,
        depth: u8,
    ) -> Option<(usize, &Expr)> {
        let module = &self.modules[owner];
        let (at, name, outside) = match path {
            [name] => match module.named.get(*name) {
                Some(alias) => (*module.imports.get(alias)?, *name, true),
                None => (owner, *name, false),
            },
            [alias, name] => (*module.imports.get(*alias)?, *name, true),
            _ => return None,
        };
        let stmts = self.modules[at].stmts.iter();
        let mut stmts = stmts.filter(|stmt| outside || stmt.start < before);
        let value = stmts.find_map(|stmt| match &stmt.kind {
            S::Constant { name: n, value, .. } if n == name => Some(value),
            S::Bind {
                mode,
                name: n,
                value,
                ..
            } if !outside && mode == "const" && n == name => Some(value),
            _ => None,
        })?;
        match &value.kind {
            E::Name(next) if depth < 8 => {
                let before = if outside { value.start } else { before };
                self.constant_written(at, &[next], before, depth + 1)
            }
            _ => Some((at, value)),
        }
    }
}
