//! A `let` cannot be changed, so one that holds a map written in the program
//! keeps the keys written there. Reading another with `.name` fails each time
//! that line runs.
use crate::json::json;
use crate::modules::Module;
use crate::naming::{Item, visit};
use crate::syntax::{E, S};
use serde_json::Value;
use std::collections::HashMap;

/// Whether a `catch` of `names`, such as `Key | Index`, takes a missing key.
fn takes_key(names: &str) -> bool {
    names.split('|').any(|name| name.trim() == "Key")
}

pub(super) fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    // A name declared twice may hold another value where it is read, so only a
    // name declared once in the file is looked at.
    let mut declared: HashMap<&str, usize> = HashMap::new();
    let mut maps: HashMap<&str, Vec<&str>> = HashMap::new();
    // Where a missing key is expected: under `catch Key`.
    let mut handled = vec![];
    // The keys that the file asks about with `in`.
    let mut asked = vec![];
    let mut reads = vec![];
    for name in entry.imports.keys() {
        *declared.entry(name.as_str()).or_default() += 1;
    }
    visit(&entry.stmts, &mut |item| match item {
        Item::Stmt(stmt) => match &stmt.kind {
            S::Bind {
                mode,
                name,
                ty,
                value,
            } => {
                *declared.entry(name.as_str()).or_default() += 1;
                if mode == "let"
                    && ty.is_none()
                    && let E::Map(fields, _) = &value.kind
                {
                    maps.insert(name, fields.iter().map(|(key, _)| key.as_str()).collect());
                }
            }
            S::Constant { name, .. } => *declared.entry(name.as_str()).or_default() += 1,
            S::For(each) => {
                for name in std::iter::once(&each.name).chain(&each.value) {
                    *declared.entry(name.as_str()).or_default() += 1;
                }
            }
            S::Try(body, catches, _) => {
                for catch in catches {
                    *declared.entry(catch.name.as_str()).or_default() += 1;
                }
                if catches
                    .iter()
                    .any(|c| c.kind.as_deref().is_some_and(takes_key))
                {
                    handled.extend(body.iter().map(|s| (s.start, s.end)));
                }
            }
            _ => {}
        },
        Item::Function(function) => {
            for param in &function.params {
                *declared.entry(param.name.as_str()).or_default() += 1;
            }
        }
        Item::Expr(e) => match &e.kind {
            E::Catch(tried, Some(kind), _) if takes_key(kind) => {
                handled.push((tried.start, tried.end));
            }
            E::Binary(key, op, map) if op == "in" => {
                if let (E::Str(key), E::Name(map)) = (&key.kind, &map.kind) {
                    asked.push((map.as_str(), key.as_str()));
                }
            }
            E::Method(map, method, args, _) if method == "has" => {
                if let (E::Name(map), Some(E::Str(key))) =
                    (&map.kind, args.first().map(|a| &a.value.kind))
                {
                    asked.push((map.as_str(), key.as_str()));
                }
            }
            // A map has `length` besides its keys.
            E::Property(base, key, _, _) if key != "length" => {
                if let E::Name(name) = &base.kind {
                    reads.push((name.as_str(), key.as_str(), e.start, e.end));
                }
            }
            _ => {}
        },
    });
    let mut found = vec![];
    for (name, key, start, end) in reads {
        let Some(keys) = maps.get(name) else {
            continue;
        };
        if declared.get(name) != Some(&1)
            || keys.contains(&key)
            || asked.contains(&(name, key))
            || handled.iter().any(|&(a, b)| a <= start && end <= b)
        {
            continue;
        }
        let near = crate::modules::nearest(key, keys.iter().copied());
        let hint = match near {
            Some(near) => format!(". Did you mean {near}?"),
            None if keys.is_empty() => ". It has no keys".into(),
            None => format!(". Its keys are {}", keys.join(", ")),
        };
        found.push(json!({
            "code": "KS_KEY",
            "severity": "warning",
            "message": format!("The map {name} has no key {key}{hint}"),
            "start": start,
            "end": end,
        }));
    }
    found
}
