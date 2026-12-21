//! Derived fields (`id from User`) and nested variants (`Outer.Name`).
use super::{Parser, Result, S, Stmt};
use std::collections::{HashMap, HashSet};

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
    if matches!(p.text(), "=" | "with") && !p.peek().newline {
        return Err(p
            .peek()
            .error("A derived field takes the type and rules of its source alone"));
    }
    Ok(format!("from {}", path.join(".")))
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
                if let Some((_, set)) = from.private.iter().find(|(n, _)| n == field) {
                    found.push((key.clone(), *set));
                    break;
                }
                let Some((_, next)) = from.members.iter().find(|(n, _)| n == field) else {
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
