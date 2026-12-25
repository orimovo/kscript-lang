//! A program index of named block children (F12). A library opts in with an
//! exported enum `E`, `modifyName(self: S, name: E): S` and `index(): map`.
//! Every `->name(word)` in the graph becomes a member of `E`, and `index()`
//! returns `{word: "arg\narg"}`: the literal arguments of the enclosing groups
//! and then the child. The library owns their meaning. No library code runs.
use super::{Module, Result};
use crate::json::json;
use crate::{
    naming::{Item, visit},
    syntax::{self, Child, E, Expr, S, Stmt},
};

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
    child
        .args
        .first()?
        .value
        .path()
        .filter(|s| !s.contains('\n'))
}

fn collect(
    items: &[Child],
    groups: &[String],
    prefix: &mut Vec<Option<String>>,
    out: &mut Vec<(String, String)>,
) -> Result<()> {
    for child in items {
        // F17: a routes file's children keep the app block's prefixes. A
        // failure points at the listing, since the names are in another file.
        #[cfg(feature = "host")]
        if child.name == syntax::APP_MODULE {
            collect(
                child.children.as_deref().unwrap_or(&[]),
                groups,
                prefix,
                out,
            )
            .map_err(|mut d| {
                d["start"] = json!(child.start);
                d["end"] = json!(child.end);
                d
            })?;
            continue;
        }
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
                    // Only the placeholder is replaced, never a `->can`
                    // guard or an add-on written on the function.
                    f.body.truncate(crate::syntax::prefix_count(f));
                    f.body.push(Stmt {
                        kind: S::Return(Some(at(E::Map(entries, vec![])))),
                        start: stmt.start,
                        end: stmt.end,
                    });
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// `kscript/routes` answers a path that no route has with the file of the
/// `--public` folder, which would pass by the guard of a route that sends it.
/// So the library's `autoFiles(): bool` stays false unless nothing outside it
/// and `kscript/http` names its `files`, `Files` or `handleFiles`, or
/// `serveFile`. A mention counts, used or not: a program that may send files
/// itself sends them all.
#[cfg(feature = "host")]
pub(super) fn auto_files(graph: &mut [Module]) {
    let has = |m: &Module, name: &str| {
        m.stmts
            .iter()
            .any(|s| matches!(&s.kind, S::Fn(f) if f.export && f.name == name))
    };
    let routes: Vec<usize> = (0..graph.len())
        .filter(|&m| has(&graph[m], "autoFiles") && has(&graph[m], "files"))
        .collect();
    // A package can bring a version of `kscript/http` of its own.
    let http: Vec<usize> = (0..graph.len())
        .filter(|&m| !routes.is_empty() && has(&graph[m], "serveFile"))
        .collect();
    // Each spelling, from every file: the routes of a file that `bootstrap`
    // lists are compiled with its own names, but written into the entry.
    let mut spelled = vec![];
    let mut own = false;
    for (id, module) in graph.iter().enumerate() {
        for (alias, target) in &module.imports {
            let names: &[&str] = if routes.contains(target) {
                &["files", "Files", "handleFiles"]
            } else if http.contains(target) {
                &["serveFile"]
            } else {
                continue;
            };
            spelled.extend(names.iter().map(|&name| (alias.as_str(), name)));
            own |= !routes.contains(&id)
                && module.stmts.iter().any(|s| {
                    matches!(&s.kind, S::Import { alias: a, names: listed, .. }
                        if a == alias && listed.iter().any(|n| names.contains(&n.0.as_str())))
                });
        }
    }
    let named = |alias: &str, name: &str| spelled.contains(&(alias, name));
    let typed = |ty: &str| {
        ty.match_indices(".Files").any(|(at, _)| {
            let before = &ty[..at];
            spelled.iter().any(|(alias, _)| before.ends_with(alias))
        })
    };
    for (id, module) in graph.iter().enumerate() {
        if own || routes.contains(&id) || http.contains(&id) {
            continue;
        }
        visit(&module.stmts, &mut |item| {
            own |= match item {
                Item::Expr(Expr {
                    kind: E::Property(base, name, ..) | E::Method(base, name, ..),
                    ..
                }) => matches!(&base.kind, E::Name(alias) if named(alias, name)),
                Item::Function(f) => {
                    f.params.iter().any(|p| typed(&p.ty)) || f.result.as_deref().is_some_and(typed)
                }
                Item::Stmt(Stmt { kind, .. }) => match kind {
                    S::Type(d) => typed(&d.base) || d.members.iter().any(|m| typed(&m.1)),
                    S::Bind { ty, .. } => ty.as_deref().is_some_and(typed),
                    _ => false,
                },
                _ => false,
            };
        });
    }
    if own {
        return;
    }
    for r in routes {
        for stmt in &mut graph[r].stmts {
            let (start, end) = (stmt.start, stmt.end);
            if let S::Fn(f) = &mut stmt.kind
                && f.export
                && f.name == "autoFiles"
            {
                let yes = Expr {
                    kind: E::Bool(true),
                    start,
                    end,
                };
                f.body.truncate(crate::syntax::prefix_count(f));
                f.body.push(Stmt {
                    kind: S::Return(Some(yes)),
                    start,
                    end,
                });
            }
        }
    }
}
