//! `min: MAX`, `pattern: CODE` and `oneOf: SIZES`: the constants that the
//! rules of a type name, read from the source. Nothing runs.
use super::Module;
use crate::syntax::{E, Expr, Refinement, S};
use std::borrow::Cow;

type Span = (usize, usize);

/// A name that no rule can take, as a diagnostic says it.
pub(crate) struct Refused {
    pub code: &'static str,
    pub at: Span,
    pub message: &'static str,
}

/// The declaration with each constant that a rule names written in its
/// place.
pub(crate) fn named_values<'a>(
    modules: &[Module],
    owner: usize,
    decl: &'a Refinement,
    declared: Span,
) -> Result<Cow<'a, Refinement>, Refused> {
    let is_name = |e: &Expr| matches!(e.kind, E::Name(_) | E::Property(..));
    let pattern = decl
        .pattern
        .as_deref()
        .filter(|(_, flags, ..)| flags == "@");
    let bounds = |t: &Option<Box<str>>| t.as_deref().is_some_and(|t| t.starts_with('@'));
    if pattern.is_none() && !decl.written.iter().any(bounds) && !decl.choices.iter().any(is_name) {
        return Ok(Cow::Borrowed(decl));
    }
    let mut made = decl.clone();
    if let Some((name, _, start, end)) = pattern {
        let refused = || Refused {
            code: "KS_SYNTAX",
            at: (*start, *end),
            message: "Write a pattern: /[a-z]+/",
        };
        let path: Vec<&str> = name.split('.').collect();
        let found = written(modules, owner, &path, *start, 0);
        let (text, flags) = match found.map(|value| &value.kind) {
            Some(E::Regex(text)) => crate::syntax::pattern_parts(text)
                .map(|(text, flags)| (text.to_owned(), flags.to_owned()))
                .ok_or_else(refused)?,
            Some(E::Str(text)) => (text.clone(), String::new()),
            _ => return Err(refused()),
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
        let source: &str = &modules[owner].source;
        let key = ["min", "max"][side];
        let at = value_of(source, declared.0, key, named).unwrap_or(declared);
        let path: Vec<&str> = named.split('.').collect();
        let number = written(modules, owner, &path, at.0, 0).and_then(whole);
        let Some(number) = number else {
            return Err(Refused {
                code: "KS_SYNTAX",
                at,
                message: "A named bound is a const above the type, written as one whole number",
            });
        };
        made.written[side] = None;
        *[&mut made.min, &mut made.max][side] = Some(number);
    }
    made.choices.clear();
    for item in &decl.choices {
        let found = match &item.kind {
            E::Name(name) => written(modules, owner, &[name], item.start, 0),
            E::Property(base, name, false, _) => match &base.kind {
                E::Name(alias) => written(modules, owner, &[alias, name], item.start, 0),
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
            Some(value) => match &value.kind {
                E::List(items) if items.is_empty() && decl.one_of => {
                    return Err(Refused {
                        code: "KS_SYNTAX",
                        at: (item.start, item.end),
                        message: "oneOf requires at least one value",
                    });
                }
                E::List(items) => made.choices.extend(items.iter().map(at)),
                _ => made.choices.push(at(value)),
            },
            None => made.choices.push(item.clone()),
        }
    }
    Ok(Cow::Owned(made))
}

/// Where `named` stands as the value of the rule `key`, in the declaration
/// that starts at `from`.
fn value_of(source: &str, from: usize, key: &str, named: &str) -> Option<Span> {
    let rules = source.get(from..)?;
    let word = |c: char| c.is_alphanumeric() || c == '_';
    rules.match_indices(key).find_map(|(at, _)| {
        if rules[..at].ends_with(word) {
            return None;
        }
        let rest = rules[at + key.len()..].trim_start().strip_prefix(':')?;
        let value = rest.trim_start().strip_prefix(named)?;
        if value.starts_with(word) {
            return None;
        }
        let end = from + rules.len() - value.len();
        Some((end - named.len(), end))
    })
}

fn whole(value: &Expr) -> Option<i64> {
    match &value.kind {
        E::Int(n) => Some(*n),
        E::Unary(sign, of) if sign == "-" => match of.kind {
            E::Int(n) => n.checked_neg(),
            _ => None,
        },
        _ => None,
    }
}

/// What the const at `path`, a name or `alias.name`, is written as. Another
/// module gives an exported one only, and one of this file stands above
/// `before`.
fn written<'a>(
    modules: &'a [Module],
    owner: usize,
    path: &[&str],
    before: usize,
    depth: u8,
) -> Option<&'a Expr> {
    let module = &modules[owner];
    let (at, name, outside) = match path {
        [name] => match module.named.get(*name) {
            Some(alias) => (*module.imports.get(alias)?, *name, true),
            None => (owner, *name, false),
        },
        [alias, name] => (*module.imports.get(*alias)?, *name, true),
        _ => return None,
    };
    let stmts = modules[at].stmts.iter();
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
            written(modules, at, &[next], before, depth + 1)
        }
        _ => Some(value),
    }
}
