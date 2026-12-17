//! A program index of named block children (F12). A library opts in with an
//! exported enum `E`, `modifyName(self: S, name: E): S` and `index(): map => {}`.
//! Every `->name(word)` in the graph becomes a member of `E`, and `index()`
//! returns `{word: {call, args}}` with the literal arguments of enclosing
//! groups and the child. The library owns their meaning. No library code runs.
use super::{Module, Result};
use crate::{
    naming::{Item, visit},
    syntax::{self, Child, E, Expr, S, Stmt},
};
use serde_json::{Value, json};

/// The enum a library's `modifyName` takes, when it also declares `index`.
pub(crate) fn contract(module: &Module) -> Option<&str> {
    let mut index = false;
    let mut name = None;
    for stmt in &module.stmts {
        let S::Fn(f) = &stmt.kind else { continue };
        if !f.export {
            continue;
        }
        if f.name == "index"
            && f.params.is_empty()
            && f.result.as_deref() == Some("map")
            && matches!(&f.body[..], [Stmt { kind: S::Return(Some(Expr { kind: E::Map(m), .. })), .. }] if m.is_empty() || index_filled(m))
        {
            index = true;
        }
        if f.name == "modifyName"
            && let [s, n] = &f.params[..]
            && s.name == "self"
            && f.result.as_ref() == Some(&s.ty)
        {
            name = Some(n.ty.as_str());
        }
    }
    let name = name.filter(|_| index)?;
    module
        .stmts
        .iter()
        .any(|s| matches!(&s.kind, S::Type(d) if d.export && d.base == "enum" && d.name == name))
        .then_some(name)
}

// A filled index holds only synthetic entries. Never mistake user data for one.
fn index_filled(entries: &[(String, Expr)]) -> bool {
    entries
        .iter()
        .all(|(_, e)| matches!(&e.kind, E::Map(m) if m.len() == 2 && m[0].0 == "call"))
}

struct Named {
    word: String,
    call: String,
    args: Vec<String>,
}

fn literal(child: &Child) -> Option<String> {
    match &child.args.first()?.value.kind {
        E::Str(s) => Some(s.clone()),
        _ => None,
    }
}

fn collect(
    items: &[Child],
    groups: &[String],
    prefix: &mut Vec<Option<String>>,
    out: &mut Vec<Named>,
) -> Result<()> {
    for child in items {
        if groups.contains(&child.name) {
            prefix.push(literal(child));
            let nested: Vec<Child> = match (&child.children, &child.body) {
                (Some(c), _) => c.clone(),
                (None, Some(body)) => body.iter().filter_map(Child::from_statement).collect(),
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
            let at = |code, message| syntax::diagnostic_at(code, message, value.start, value.end);
            let mut args: Vec<String> = prefix.iter().flatten().cloned().collect();
            match literal(child) {
                Some(path) if args.len() == prefix.len() => args.push(path),
                _ => {
                    return Err(at(
                        "KS_ROUTE_NAME",
                        "A named child needs literal arguments in every enclosing group",
                    ));
                }
            }
            if out.iter().any(|n| n.word == *word) {
                return Err(at("KS_DUPLICATE", "Duplicate child name"));
            }
            out.push(Named {
                word: word.clone(),
                call: child.name.clone(),
                args,
            });
        }
    }
    Ok(())
}

fn located(module: &Module, index: usize, mut diagnostic: Value) -> Value {
    diagnostic["file"] = json!(module.statement_file(index).to_string_lossy());
    diagnostic
}

pub(super) fn link(graph: &mut [Module]) -> Result<()> {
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
        for module in graph.iter() {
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
                        failure = collect(items, &groups, &mut vec![], &mut out).err();
                    }
                });
                if let Some(diagnostic) = failure {
                    return Err(located(module, i, diagnostic));
                }
            }
        }
        if out.len() > 256 {
            return Err(json!({"code":"KS_MODULE_LIMIT","message":"Too many named children"}));
        }
        for stmt in &mut graph[lib].stmts {
            match &mut stmt.kind {
                S::Type(d) if d.base == "enum" && d.name == name && !out.is_empty() => {
                    d.members = out
                        .iter()
                        .map(|n| (n.word.clone(), "string".into()))
                        .collect();
                }
                S::Fn(f) if f.export && f.name == "index" => {
                    if let [
                        Stmt {
                            kind: S::Return(Some(e)),
                            ..
                        },
                    ] = &mut f.body[..]
                    {
                        let (start, end) = (e.start, e.end);
                        let at = |kind| Expr { kind, start, end };
                        e.kind = E::Map(
                            out.iter()
                                .map(|n| {
                                    let args =
                                        n.args.iter().map(|a| at(E::Str(a.clone()))).collect();
                                    let entry = vec![
                                        ("call".into(), at(E::Str(n.call.clone()))),
                                        ("args".into(), at(E::List(args))),
                                    ];
                                    (n.word.clone(), at(E::Map(entry)))
                                })
                                .collect(),
                        );
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
