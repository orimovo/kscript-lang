use crate::{
    compiler::{self, Extension},
    modules::{self, Module},
    syntax::{self, E, S, Stmt},
    values::FIELDS,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

// cursor() can only return finished top-level statements. Give the parser a
// complete member and close the surrounding expression and blocks so it can
// recover the enclosing declarations even while the user is still typing.
fn member_tree(source: &str, at: usize, tokens: &[&str]) -> Option<Vec<Stmt>> {
    if let Ok(tree) = syntax::parse(source) {
        return Some(tree);
    }
    let mut close = Vec::new();
    for &token in tokens {
        match token {
            "(" => close.push(')'),
            "[" => close.push(']'),
            "{" => close.push('}'),
            ")" | "]" | "}" => {
                close.pop()?;
            }
            _ => {}
        }
    }
    let mut recovered = source[..at].to_owned();
    recovered.push_str(if tokens.last() == Some(&"->") {
        "_()"
    } else {
        "_"
    });
    recovered.extend(close.into_iter().rev());
    syntax::parse(&recovered).ok().or_else(|| {
        // A condition or iterable can still be missing its block.
        recovered.insert_str(recovered.trim_end_matches('}').len(), " {}");
        syntax::parse(&recovered).ok()
    })
}

// The second component records nullability introduced by optional parameters
// and choices, which is not spelled in the declared type.
type Scope<'a> = HashMap<&'a str, (&'a str, bool)>;

fn inferred<'a>(
    value: &E,
    bindings: &Scope<'a>,
    fence: &impl Fn(&str) -> &'a str,
) -> (&'a str, bool) {
    let ty = match value {
        E::Name(name) => {
            return bindings
                .get(name.as_str())
                .copied()
                .unwrap_or(("any", false));
        }
        E::Bool(_) => "bool",
        E::Int(_) => "int",
        E::Float(_) => "float",
        E::Str(_) | E::Interpolate(_) => "string",
        E::Fence { label, .. } => fence(label),
        E::Money(_) => "money",
        E::Duration(_) => "duration",
        E::Handle(_) => "handle",
        E::List(_) => "list",
        E::Map(_) => "map",
        _ => "any",
    };
    (ty, false)
}

fn binding_type<'a>(
    decls: &'a [Stmt],
    at: usize,
    var: &str,
    op: &str,
    graph: Option<&'a [Module]>,
) -> Option<&'a str> {
    let fence = |label: &str| {
        if !decls
            .iter()
            .any(|s| matches!(&s.kind, S::Import { alias, .. } if alias == label))
        {
            return "string";
        }
        graph
            .and_then(|g| compiler::docblock_result(g, 0, label))
            .unwrap_or("any")
    };
    // Follow only the path to the caret. Unknown values must still shadow
    // outer names. An initializer sees the previous binding, if any.
    let mut bindings = Scope::new();
    let mut block = decls;
    loop {
        let (before, rest) = block.split_at(block.partition_point(|s| s.end <= at));
        for stmt in before {
            if let S::Bind {
                name, ty, value, ..
            } = &stmt.kind
            {
                let binding = ty.as_deref().map_or_else(
                    || inferred(&value.kind, &bindings, &fence),
                    |ty| (ty, false),
                );
                bindings.insert(name, binding);
            }
        }
        let contains = |body: &[Stmt]| {
            body.first().is_some_and(|s| s.start <= at) && body.last().is_some_and(|s| at < s.end)
        };
        block = match &rest.first()?.kind {
            S::Fn(f) if contains(&f.body) => {
                bindings.clear(); // Functions do not capture top-level bindings.
                for p in &f.params {
                    let nullable = p.group.is_some() || p.optional && p.default.is_none();
                    bindings.insert(&p.name, (&p.ty, nullable));
                }
                &f.body
            }
            S::Fn(_) | S::Type(_) | S::Import { .. } => return None,
            S::If(_, yes, _) if contains(yes) => yes,
            S::If(_, _, no) if contains(no) => no,
            S::While(_, body) if contains(body) => body,
            S::For(name, items, body) if contains(body) => {
                let range = matches!(&items.kind, E::Binary(_, op, _) if matches!(op.as_str(), ".." | "..="));
                bindings.insert(name, (if range { "int" } else { "any" }, false));
                body
            }
            _ => break,
        };
    }
    let Some(&(ty, nullable)) = bindings.get(var) else {
        // A single literal token can also be the receiver. Let the parser
        // recognise it so quoted text, numbers and handles agree with locals.
        let parsed = syntax::parse(var).ok()?;
        let S::Expr(value) = &parsed.first()?.kind else {
            return None;
        };
        return (!matches!(value.kind, E::Name(_)))
            .then(|| inferred(&value.kind, &bindings, &fence).0);
    };
    if op == "." && (nullable || ty.ends_with('?')) {
        return None;
    }
    if op == "->" && ty.trim_end_matches('?').ends_with("[]") {
        return Some(ty.trim_end_matches('?'));
    }
    let kind = compiler::receiver(ty);
    for stmt in decls {
        if let S::Type(rule) = &stmt.kind
            && rule.name == kind
        {
            return Some(&rule.base);
        }
    }
    Some(kind)
}

fn functions(stmts: &[Stmt], public: bool) -> impl Iterator<Item = &syntax::Function> {
    stmts.iter().filter_map(move |stmt| match &stmt.kind {
        S::Fn(f) if !public || f.export => Some(f),
        _ => None,
    })
}

// Isolated LSP buffers never open files. A project completion must honour
// locks even when the caret is inside a partially written call.
fn project(path: &Path, decls: &[Stmt], dev: bool) -> Option<Vec<Module>> {
    if path.as_os_str().is_empty() || !decls.iter().any(|s| matches!(&s.kind, S::Import { .. })) {
        return None;
    }
    let graph = modules::load_with(path, Some(decls.to_vec()), dev).ok()?;
    modules::lock(&graph, false, false).ok()?;
    for &id in graph[0].imports.values() {
        compiler::signatures(&graph, id, 1).ok()?;
    }
    Some(graph)
}

fn extensions<'a>(graph: &'a [Module], kind: &str) -> BTreeMap<&'a str, Extension<'a>> {
    let exports = graph[0].imports.iter().flat_map(|(alias, &owner)| {
        functions(&graph[owner].stmts, true).map(move |f| (alias.as_str(), owner, f))
    });
    compiler::extensions(kind, exports)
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
            "[" | "{" => return None,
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

pub fn complete(path: &Path, s: &str, pos: usize, dev: bool) -> crate::Result<Value> {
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
            let insertion = format!("{name}{suffix}");
            if !items.contains(&insertion) {
                items.push(insertion);
            }
        }
    };
    let parens = if after.starts_with('(') { "" } else { "()" };
    if let [.., receiver, op @ ("." | "?." | "->")] = tokens.as_slice() {
        if matches!(tokens.as_slice(), [.., "." | "?." | "->", _, _]) {
            return Ok(empty);
        }
        let Some(tree) = member_tree(s, start, &tokens) else {
            return Ok(empty);
        };
        let graph = project(path, &tree, dev);
        if let Some(kind) = binding_type(&tree, start, receiver, op, graph.as_deref()) {
            if *op == "->" {
                let methods = graph
                    .as_deref()
                    .map(|g| extensions(g, kind))
                    .unwrap_or_default();
                for (recv, n, _, _) in crate::domain::methods() {
                    if compiler::accepts_receiver(recv, kind) && !methods.contains_key(n) {
                        offer(n, parens)
                    }
                }
                for (name, method) in methods {
                    if matches!(method, Extension::Export(..)) {
                        offer(name, parens)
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
            && let Some(graph) = graph
            && let Some(&owner) = graph[0].imports.get(*receiver)
        {
            for f in functions(&graph[owner].stmts, true) {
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
        let graph;
        let params = match &tokens[..at] {
            [.., "." | "?." | "->", _, "->", _] => return Ok(empty),
            [.., receiver, "->", name] => {
                let Some(tree) = member_tree(s, start, &tokens) else {
                    return Ok(empty);
                };
                let Some(g) = project(path, &tree, dev) else {
                    return Ok(empty);
                };
                graph = g;
                let Some(kind) = binding_type(&tree, start, receiver, "->", Some(&graph)) else {
                    return Ok(empty);
                };
                let Some(Extension::Export(_, _, fun)) = extensions(&graph, kind).remove(*name)
                else {
                    return Ok(empty);
                };
                Some(&fun.params[1..])
            }
            [.., "->" | "?." | "fn", _] => return Ok(empty),
            [.., alias, ".", name] => {
                // A lock covers imports after the caret too. Use a recovered
                // prefix only if the complete source cannot be parsed.
                let Some(g) = project(path, &syntax::parse(s).unwrap_or(decls), dev) else {
                    return Ok(empty);
                };
                graph = g;
                let Some(&owner) = graph[0].imports.get(*alias) else {
                    return Ok(empty);
                };
                functions(&graph[owner].stmts, true)
                    .find(|f| f.name == *name)
                    .map(|f| f.params.as_slice())
            }
            [.., name] => functions(&decls, false)
                .find(|f| f.name == *name)
                .map(|f| f.params.as_slice()),
            _ => return Ok(empty),
        };
        let Some(params) = params else {
            return Ok(empty);
        };
        let mut used = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let explicit = match *arg {
                [name, ":", ..] | ["not", name] => Some(*name),
                [flag] if params.iter().any(|p| p.name == *flag && p.ty == "bool") => Some(*flag),
                _ => None,
            };
            if let Some(p) = explicit
                .and_then(|n| params.iter().find(|p| p.name == n))
                .or_else(|| params.get(i))
            {
                used.push(p)
            }
        }
        for param in params {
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
