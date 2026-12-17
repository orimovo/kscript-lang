//! A program index of named block children (F12). A library opts in with an
//! exported enum `E`, `modifyName(self: S, name: E): S` and `index(): map`.
//! Every `->name(word)` in the graph becomes a member of `E`, and `index()`
//! returns `{word: "arg\narg"}`: the literal arguments of the enclosing groups
//! and then the child. The library owns their meaning. No library code runs.
use super::{Module, Result};
use crate::{
    naming::{Item, visit},
    syntax::{self, Child, E, Expr, S, Stmt},
};
use serde_json::json;

/// The enum a library's `modifyName` takes, when it also declares `index`.
pub(crate) fn contract(module: &Module) -> Option<&str> {
    let (mut index, mut name) = (false, None);
    for stmt in &module.stmts {
        match &stmt.kind {
            S::Fn(f) if f.export && f.name == "index" => {
                index = f.params.is_empty() && f.result.as_deref() == Some("map")
            }
            S::Fn(f) if f.export && f.name == "modifyName" => {
                if let [s, n] = &f.params[..]
                    && s.name == "self"
                    && f.result.as_ref() == Some(&s.ty)
                {
                    name = Some(n.ty.as_str());
                }
            }
            _ => {}
        }
    }
    name.filter(|&n| {
        index
            && module.stmts.iter().any(
                |s| matches!(&s.kind, S::Type(d) if d.export && d.base == "enum" && d.name == n),
            )
    })
}

fn literal(child: &Child) -> Option<&str> {
    match &child.args.first()?.value.kind {
        E::Str(s) if !s.contains('\n') => Some(s),
        _ => None,
    }
}

fn collect(
    items: &[Child],
    groups: &[String],
    prefix: &mut Vec<Option<String>>,
    out: &mut Vec<(String, String)>,
) -> Result<()> {
    for child in items {
        if groups.contains(&child.name) {
            prefix.push(literal(child).map(str::to_owned));
            let nested: Vec<Child> = match (&child.children, &child.body) {
                (Some(c), _) => c.clone(),
                (_, Some(body)) => body.iter().filter_map(Child::from_statement).collect(),
                _ => vec![],
            };
            collect(&nested, groups, prefix, out)?;
            prefix.pop();
            continue;
        }
        for m in child.modifiers.iter().filter(|m| m.name == "name") {
            // Anything else is left to the ordinary argument check.
            let [
                syntax::Arg {
                    label: None, value, ..
                },
            ] = &m.args[..]
            else {
                continue;
            };
            let E::Name(word) = &value.kind else { continue };
            let fail = |code, message| syntax::diagnostic_at(code, message, value.start, value.end);
            let Some(path) = literal(child).filter(|_| prefix.iter().all(Option::is_some)) else {
                return Err(fail(
                    "KS_ROUTE_NAME",
                    "A named child needs literal arguments in every enclosing group",
                ));
            };
            if out.len() >= 256 {
                return Err(fail("KS_MODULE_LIMIT", "Too many named children"));
            }
            if out.iter().any(|(w, _)| w == word) {
                return Err(fail("KS_DUPLICATE", "Duplicate child name"));
            }
            let mut args: Vec<&str> = prefix.iter().flatten().map(String::as_str).collect();
            args.push(path);
            out.push((word.clone(), args.join("\n")));
        }
    }
    Ok(())
}

/// F17: the `prefix:` an entry's `app` block gives each routes file, so
/// `routes.url` includes it. The loader registered the files as `#appN`.
fn app_prefixes(graph: &[Module]) -> std::collections::BTreeMap<usize, String> {
    let mut out = std::collections::BTreeMap::new();
    let Some(entry) = graph.first() else { return out };
    for stmt in &entry.stmts {
        let S::Expr(Expr { kind: E::Scope(target, _, children), .. }) = &stmt.kind else {
            continue;
        };
        if !matches!(&target.kind, E::Name(n) if n == "app") || entry.imports.contains_key("app") {
            continue;
        }
        for (i, child) in children.iter().enumerate() {
            let prefix = child.args.iter().find_map(|a| match (&a.label, &a.value.kind) {
                (Some(l), E::Str(p)) if l == "prefix" => Some(p.clone()),
                _ => None,
            });
            if let (Some(p), Some(&m)) = (prefix, entry.imports.get(&format!("#app{i}"))) {
                out.insert(m, p);
            }
        }
    }
    out
}

pub(super) fn link(graph: &mut [Module]) -> Result<()> {
    let prefixes = app_prefixes(graph);
    for lib in 0..graph.len() {
        let Some(name) = contract(&graph[lib]).map(str::to_owned) else {
            continue;
        };
        let groups: Vec<String> = graph[lib]
            .stmts
            .iter()
            .filter_map(|s| match &s.kind {
                S::Fn(f) if f.export => crate::compiler::scope_member(&f.name, "leave"),
                _ => None,
            })
            .collect();
        let mut out = vec![];
        for (id, module) in graph.iter().enumerate() {
            let base: Vec<Option<String>> = prefixes.get(&id).cloned().map(Some).into_iter().collect();
            for (i, stmt) in module.stmts.iter().enumerate() {
                let mut failure = None;
                visit(std::slice::from_ref(stmt), &mut |item| {
                    if let Item::Expr(Expr {
                        kind: E::Scope(target, _, items),
                        ..
                    }) = item
                        && let E::Name(alias) = &target.kind
                        && module.imports.get(alias) == Some(&lib)
                        && failure.is_none()
                    {
                        failure = collect(items, &groups, &mut base.clone(), &mut out).err();
                    }
                });
                if let Some(mut diagnostic) = failure {
                    diagnostic["file"] = json!(module.statement_file(i).to_string_lossy());
                    return Err(diagnostic);
                }
            }
        }
        for stmt in &mut graph[lib].stmts {
            let at = |kind| Expr {
                kind,
                start: stmt.start,
                end: stmt.end,
            };
            match &mut stmt.kind {
                S::Type(d) if d.base == "enum" && d.name == name && !out.is_empty() => {
                    d.members = out
                        .iter()
                        .map(|(w, _)| (w.clone(), "string".into()))
                        .collect();
                }
                S::Fn(f) if f.export && f.name == "index" => {
                    let entries = out
                        .iter()
                        .map(|(w, a)| (w.clone(), at(E::Str(a.clone()))))
                        .collect();
                    f.body = vec![Stmt {
                        kind: S::Return(Some(at(E::Map(entries)))),
                        start: stmt.start,
                        end: stmt.end,
                    }];
                }
                _ => {}
            }
        }
    }
    Ok(())
}
