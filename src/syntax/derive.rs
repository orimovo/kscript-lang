//! Derived fields (`id from User`) and nested variants (`Outer.Name`).
use super::{E, Expr, Parser, Refinement, Result, S, Stmt};
use crate::maps::{HashMap, HashSet};

/// `struct Name {` inside a record body.
pub(super) fn nested_ahead(p: &Parser<'_>) -> bool {
    p.text() == "struct"
        && matches!(p.ahead(2), "{" | "with" | "<")
        && p.tokens
            .get(p.at + 1)
            .is_some_and(|t| t.word() && !t.newline)
}

/// `from Type` after a field name, on its line.
pub(super) fn from_ahead(p: &Parser<'_>) -> bool {
    p.text() == "from"
        && p.tokens
            .get(p.at + 1)
            .is_some_and(|t| t.word() && !t.newline)
}

/// Read `from [alias.]Type[.field]` as the member type `from Type.field`,
/// which the compiler resolves in the declaring module.
pub(super) fn source(p: &mut Parser<'_>, field: &str) -> Result<String> {
    p.bump();
    let mut path = vec![p.name()?];
    while p.text() == "." && path.len() < 4 {
        p.join();
        path.push(p.name()?);
    }
    // A capitalised last word is a type, so the field keeps its own name.
    if path.len() == 1
        || path
            .last()
            .is_some_and(|w| w.starts_with(char::is_uppercase))
    {
        path.push(field.to_owned());
    }
    if p.text() == "with" && !p.peek().newline {
        return Err(p.peek().error(text!(
            "A derived field takes the type and rules of its source alone"
        )));
    }
    Ok(format!("from {}", path.join(".")))
}

/// `country: "US"`: a string that is always this text. It is the field's only
/// value (`oneOf`) and its constructor default. The rule is declared as `name`.
pub(super) fn literal(
    p: &mut Parser<'_>,
    name: String,
    marked: bool,
) -> Result<(Refinement, Expr)> {
    let token = p.bump();
    let E::Str(text) = p.string(token)? else {
        return Err(token.error(text!("A literal field holds plain text")));
    };
    if marked {
        return Err(token.error(text!("A literal field is always present and public")));
    }
    let value = Expr {
        start: token.start,
        end: token.end,
        kind: E::Str(text),
    };
    let rule = Refinement {
        name,
        base: "string".into(),
        one_of: true,
        choices: vec![value.clone()],
        ..Refinement::default()
    };
    Ok((rule, value))
}

/// Once the whole file is read: a derived field carries the private mark of a
/// source in this file, and a nested variant is exported with its parent.
/// The compiler refuses a mark this cannot copy.
pub(super) fn finish(stmts: &mut [Stmt]) {
    let mut marks: Vec<(usize, Vec<(String, bool)>)> = vec![];
    let mut exported = HashSet::new();
    // By name, so a large file is read once.
    let records: HashMap<&str, _> = stmts
        .iter()
        .filter_map(|s| match &s.kind {
            S::Type(d) => Some((d.name.as_str(), d)),
            _ => None,
        })
        .collect();
    for (i, stmt) in stmts.iter().enumerate() {
        let S::Type(decl) = &stmt.kind else { continue };
        if decl.export {
            exported.insert(decl.name.clone());
        }
        let mut found = vec![];
        for (key, ty) in &decl.members {
            let mut ty = ty.as_str();
            // Bounded, so two records deriving from each other end.
            for _ in 0..32 {
                let Some((name, field)) = ty
                    .strip_prefix("from ")
                    .and_then(|spec| spec.rsplit_once('.'))
                else {
                    break;
                };
                let Some(from) = records.get(name) else {
                    break;
                };
                // The source and what it composes here, nearest first.
                let mut parts = vec![*from];
                let mut next = 0;
                while let Some(&part) = parts.get(next) {
                    next += 1;
                    for name in &part.with {
                        if let Some(&composed) = records.get(name.as_str())
                            && parts.len() <= 32
                            && !parts.iter().any(|p| p.name == composed.name)
                        {
                            parts.push(composed);
                        }
                    }
                }
                // Any `private` wins over `private set`.
                let mark = parts
                    .iter()
                    .flat_map(|p| p.private.iter().filter(|(n, _)| n == field))
                    .map(|(_, set)| *set)
                    .min();
                if let Some(set) = mark {
                    found.push((key.clone(), set));
                    break;
                }
                let member = parts
                    .iter()
                    .find_map(|p| p.members.iter().find(|(n, _)| n == field));
                let Some((_, next)) = member else {
                    break;
                };
                ty = next;
            }
        }
        if !found.is_empty() {
            marks.push((i, found));
        }
    }
    for (i, found) in marks {
        if let S::Type(decl) = &mut stmts[i].kind {
            decl.private.extend(found);
        }
    }
    let public = |name: &str| {
        name.split_once('.')
            .is_some_and(|(parent, _)| exported.contains(parent))
    };
    for stmt in stmts {
        match &mut stmt.kind {
            S::Type(decl) if public(&decl.name) => decl.export = true,
            // `#Name.method` is private to its record.
            S::Fn(f) if !f.name.starts_with('#') && public(&f.name) => f.export = true,
            _ => {}
        }
    }
}
