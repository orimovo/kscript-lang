use crate::{
    compiler, modules,
    syntax::{self, E, S, Stmt},
    values::{FIELDS, METHODS},
};
use serde_json::{Value, json};
use std::path::Path;

fn binding_type<'a>(decls: &'a [Stmt], var: &str) -> Option<&'a str> {
    decls.iter().rev().find_map(|stmt| {
        let S::Bind {
            name, ty, value, ..
        } = &stmt.kind
        else {
            return None;
        };
        if name != var {
            return None;
        }
        if let Some(t) = ty {
            let declared = t.trim_end_matches('?');
            for stmt in decls {
                if let S::Type(rule) = &stmt.kind
                    && rule.name == declared
                {
                    return Some(rule.base.as_str());
                }
            }
            return Some(declared);
        }
        Some(match value.kind {
            E::Bool(_) => "bool",
            E::Int(_) => "int",
            E::Float(_) => "float",
            E::Str(_) | E::Interpolate(_) => "string",
            E::Money(_) => "money",
            E::Duration(_) => "duration",
            E::Handle(_) => "handle",
            E::List(_) => "list",
            E::Map(_) => "map",
            _ => return None,
        })
    })
}

fn functions(stmts: &[Stmt], public: bool) -> impl Iterator<Item = &syntax::Function> {
    stmts.iter().filter_map(move |stmt| match &stmt.kind {
        S::Fn(f) if !public || f.export => Some(f),
        _ => None,
    })
}

fn imported(path: &Path, source: &str, prefix: Vec<Stmt>, alias: &str) -> Option<Vec<Stmt>> {
    // A lock covers imports after the caret too. For incomplete source,
    // use the recovered prefix only if its graph still passes verification.
    let decls = syntax::parse(source).unwrap_or(prefix);
    let mut graph = modules::load_with(path, Some(decls)).ok()?;
    let id = *graph[0].imports.get(alias)?;
    modules::lock(&graph, false, false).ok()?;
    compiler::signatures(&graph[id], 1).ok()?;
    Some(graph.swap_remove(id).stmts)
}

// Only collect arguments at this call's nesting level.
fn call_args<'a>(tokens: &'a [&'a str]) -> Option<(usize, Vec<&'a [&'a str]>)> {
    let mut depth = 0;
    let mut end = tokens.len();
    let mut args = vec![];
    for (i, token) in tokens.iter().enumerate().rev() {
        match *token {
            ")" | "]" | "}" => depth += 1,
            "(" if depth == 0 => {
                if i + 1 < end {
                    args.push(&tokens[i + 1..end]);
                }
                args.reverse();
                return Some((i, args));
            }
            "(" | "[" | "{" if depth > 0 => depth -= 1,
            "," if depth == 0 => {
                if i + 1 < end {
                    args.push(&tokens[i + 1..end])
                }
                end = i;
            }
            _ => {}
        }
    }
    None
}

pub fn complete(path: &Path, s: &str, pos: usize) -> crate::Result<Value> {
    let prefix = s.get(..pos).ok_or_else(crate::usage)?;
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let start = prefix.trim_end_matches(word).len();
    let end = s.len() - s[pos..].trim_start_matches(word).len();
    let needle = &s[start..pos];
    let after = s[end..].trim_start();
    let empty = json!({"items":[],"start":start,"end":end});
    let Some((decls, mut tokens)) = syntax::cursor(&prefix[..start]) else {
        return Ok(empty);
    };
    if let Some(answer) = crate::frontend::complete(s, pos)
        && !answer["items"].as_array().unwrap().is_empty()
    {
        return Ok(answer);
    }
    let mut items = Vec::new();
    let mut offer = |name: &str, suffix: &str| {
        if name.starts_with(needle) {
            items.push(format!("{name}{suffix}"))
        }
    };
    let parens = if after.starts_with('(') { "" } else { "()" };
    if let [.., receiver, op @ ("." | "?." | "->")] = tokens.as_slice() {
        if let Some(kind) = binding_type(&decls, receiver) {
            if *op == "->" {
                for &(recv, n, _, _) in METHODS {
                    if recv == kind {
                        offer(n, parens)
                    }
                }
            } else {
                for &(recv, n, _) in FIELDS {
                    if recv == kind {
                        offer(n, "")
                    }
                }
            }
        } else if *op == "."
            && let Some(stmts) = imported(path, s, decls, receiver)
        {
            for f in functions(&stmts, true) {
                offer(&f.name, parens)
            }
        }
    } else {
        let negated = tokens.last() == Some(&"not");
        if negated {
            tokens.pop();
        }
        if !matches!(tokens.last(), Some(&"(" | &",")) {
            return Ok(empty);
        }
        let Some((at, args)) = call_args(&tokens) else {
            return Ok(empty);
        };
        let (stmts, public, name) = match &tokens[..at] {
            [.., alias, ".", name] => {
                let Some(stmts) = imported(path, s, decls, alias) else {
                    return Ok(empty);
                };
                (stmts, true, *name)
            }
            [.., name] => (decls, false, *name),
            _ => return Ok(empty),
        };
        let Some(fun) = functions(&stmts, public).find(|f| f.name == name) else {
            return Ok(empty);
        };
        let mut used = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let explicit = match *arg {
                [name, ":", ..] | ["not", name] => Some(*name),
                [flag] if fun.params.iter().any(|p| p.name == *flag && p.ty == "bool") => {
                    Some(*flag)
                }
                _ => None,
            };
            if let Some(p) = explicit
                .and_then(|n| fun.params.iter().find(|p| p.name == n))
                .or_else(|| fun.params.get(i))
            {
                used.push(p)
            }
        }
        for param in &fun.params {
            if used
                .iter()
                .any(|p| p.name == param.name || p.group.is_some() && param.group == p.group)
            {
                continue;
            }
            let flag = param.ty == "bool";
            if !negated || flag {
                offer(
                    &param.name,
                    if flag || after.starts_with(':') {
                        ""
                    } else {
                        ": "
                    },
                )
            }
        }
    }
    Ok(json!({"items":items,"start":start,"end":end}))
}
