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

/// One `action verb [/suffix]` of a library's resource table.
pub(crate) type Action<'a> = (&'a str, &'a str, &'a str);

/// The table such as `"index get, show get /:key"`, or nothing when it is not
/// plain ASCII of that shape.
pub(crate) fn table(entries: &str) -> Option<Vec<Action<'_>>> {
    fn word(w: &str) -> bool {
        !w.is_empty() && w.len() <= 64 && w.chars().all(|ch| ch.is_ascii_alphabetic())
    }
    fn segment(s: &str) -> bool {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.'))
    }
    fn entry(text: &str) -> Option<Action<'_>> {
        let mut parts = text.trim().split(' ');
        let (action, verb) = (parts.next()?, parts.next()?);
        let suffix = parts.next().unwrap_or("");
        let path =
            suffix.is_empty() || suffix.starts_with('/') && suffix[1..].split('/').all(segment);
        (parts.next().is_none() && word(action) && word(verb) && path)
            .then_some((action, verb, suffix))
    }
    if entries.len() > 1024 {
        return None;
    }
    entries.split(',').map(entry).collect()
}

/// The actions of `table` that `resource(..)` routes: those the module exports,
/// less what `only:` or `except:` leaves out. A failure says where and why.
pub(crate) fn chosen<'a>(
    child: &Child,
    table: Vec<Action<'a>>,
    exports: impl Fn(&str) -> bool,
) -> std::result::Result<Vec<Action<'a>>, (usize, usize, &'static str)> {
    let mut lists = child.args.iter().filter_map(|arg| {
        let label = arg.label.as_deref()?;
        matches!(label, "only" | "except").then_some((label, arg))
    });
    let list = lists.next();
    if let Some((_, second)) = lists.next() {
        return Err((
            second.start,
            second.end,
            text!("Give only: or except: once"),
        ));
    }
    let mut names = vec![];
    if let Some((label, arg)) = list {
        let shape = (
            arg.start,
            arg.end,
            text!("Write a list of actions, such as [index, show]"),
        );
        let E::List(items) = &arg.value.kind else {
            return Err(shape);
        };
        for item in items {
            let E::Name(name) = &item.kind else {
                return Err(shape);
            };
            let fail = |why| Err((item.start, item.end, why));
            if !table.iter().any(|(action, ..)| action == name) {
                return fail(text!("A resource has no action of this name"));
            }
            if label == "only" && !exports(name) {
                return fail(text!("The module does not export this action"));
            }
            names.push(name.as_str());
        }
    }
    let only = list.map(|(label, _)| label == "only");
    let stays = |action: &str| only.is_none_or(|only| names.contains(&action) == only);
    let routed = table.into_iter().filter(|&(a, ..)| exports(a) && stays(a));
    Ok(routed.collect())
}

/// The name that `->name(books)` gives the route of one action: `booksShow`.
pub(crate) fn action_name(name: &str, action: &str) -> String {
    let mut letters = action.chars();
    let first: String = letters
        .next()
        .map(|c| c.to_ascii_uppercase())
        .into_iter()
        .collect();
    format!("{name}{first}{}", letters.as_str())
}

/// The path of one action below `prefix`, whose keyed segment is named `key`.
pub(crate) fn action_path(prefix: &str, suffix: &str, key: &str) -> String {
    let mut path = prefix.trim_end_matches('/').to_owned();
    for part in suffix.split('/').skip(1) {
        path.push('/');
        if part == ":key" {
            path.push(':');
            path.push_str(key);
        } else {
            path.push_str(part);
        }
    }
    if path.is_empty() { "/".into() } else { path }
}

/// For a child that is a resource, each action it routes and its path.
pub(super) fn resource(
    graph: &[Module],
    lib: usize,
    at: usize,
    child: &Child,
) -> Option<Vec<(String, String)>> {
    let wanted = format!("{}Children", child.name);
    let stmts = &graph[lib].stmts;
    if stmts
        .iter()
        .any(|s| matches!(&s.kind, S::Fn(f) if f.name == child.name))
    {
        return None;
    }
    let entries = stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Constant { name, value, .. } if *name == wanted => match &value.kind {
            E::Str(text) => Some(text.as_str()),
            _ => None,
        },
        _ => None,
    })?;
    // What is wrong here is reported where the resource is compiled.
    let none = Some(vec![]);
    let mut positional = child.args.iter().filter(|a| a.label.is_none());
    let (Some(path), Some(E::Name(alias))) = (
        positional.next().and_then(|a| a.value.path()),
        positional.next().map(|a| &a.value.kind),
    ) else {
        return none;
    };
    let (Some(table), Some(&target)) = (table(entries), graph[at].imports.get(alias)) else {
        return none;
    };
    let params = |action: &str| {
        graph[target].stmts.iter().find_map(|s| match &s.kind {
            S::Fn(f) if f.export && f.name == action => Some(&f.params),
            _ => None,
        })
    };
    let Ok(actions) = chosen(child, table, |a| params(a).is_some()) else {
        return none;
    };
    let lead = usize::from(
        stmts
            .iter()
            .any(|s| matches!(&s.kind, S::Fn(f) if f.export && f.name == "context")),
    );
    let written = child.args.iter().find_map(|a| match &a.value.kind {
        E::Str(key) if a.label.as_deref() == Some("key") => Some(key.clone()),
        _ => None,
    });
    let key = written.unwrap_or_else(|| {
        actions
            .iter()
            .filter(|(.., suffix)| suffix.split('/').any(|s| s == ":key"))
            .find_map(|(a, ..)| params(a)?.get(lead).map(|p| p.name.clone()))
            .unwrap_or_else(|| "id".into())
    });
    let route =
        |(action, _, suffix): &Action| (action.to_string(), action_path(path, suffix, &key));
    Some(actions.iter().map(route).collect())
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
    (graph, lib, at): (&[Module], usize, usize),
) -> Result<()> {
    for child in items {
        // F17: a routes file's children keep the app block's prefixes. A
        // failure points at the listing, since the names are in another file.
        #[cfg(feature = "host")]
        if child.name == syntax::APP_MODULE {
            // Its first argument says which file its names are in.
            let listed = match child.args.first().map(|a| &a.value.kind) {
                Some(E::Int(module)) => *module as usize,
                _ => at,
            };
            collect(
                child.children.as_deref().unwrap_or(&[]),
                groups,
                prefix,
                out,
                (graph, lib, listed),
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
            collect(&nested, groups, prefix, out, (graph, lib, at))?;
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
                    text!("A named child needs literal arguments in every enclosing group"),
                ));
            };
            // A resource names each of its routes. Two verbs of one action
            // share a name.
            let named: Vec<(String, String)> = match resource(graph, lib, at, child) {
                Some(mut routes) => {
                    routes.dedup();
                    let name =
                        |(action, path): (String, String)| (action_name(word, &action), path);
                    routes.into_iter().map(name).collect()
                }
                None => vec![(word.clone(), path.to_owned())],
            };
            for (word, path) in named {
                if out.len() >= 256 {
                    return Err(fail("KS_MODULE_LIMIT", text!("Too many named children")));
                }
                if out.iter().any(|(w, _)| *w == word) {
                    return Err(fail("KS_DUPLICATE", text!("Duplicate child name")));
                }
                let mut args: Vec<&str> = prefix.iter().flatten().map(String::as_str).collect();
                args.push(&path);
                out.push((word, args.join("\n")));
            }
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
        for (at, module) in graph.iter().enumerate() {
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
                        let place = (&graph[..], lib, at);
                        failure = collect(items, &groups, &mut vec![], &mut out, place).err();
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

/// The functions and the type with which a program sends the files of the
/// `--public` folder by a route of its own.
#[cfg(feature = "host")]
pub(crate) const FILES: [&str; 3] = ["files", "Files", "handleFiles"];

/// Whether a file beside the module `routes`, which is `kscript/routes`, lists
/// one of [`FILES`] at its import or writes `Files` as a type, used or not.
/// Calls are looked for in the finished program.
#[cfg(feature = "host")]
pub(crate) fn names_files(graph: &[Module], routes: usize) -> bool {
    // Each alias, from every file: the routes of a file that `bootstrap` lists
    // are compiled with its own names, but written into the entry.
    let imports = graph.iter().flat_map(|module| &module.imports);
    let aliases: Vec<&str> = imports
        .filter(|(_, target)| **target == routes)
        .map(|(alias, _)| alias.as_str())
        .collect();
    let typed = |ty: &str| {
        ty.match_indices(".Files")
            .any(|(at, _)| aliases.iter().any(|alias| ty[..at].ends_with(alias)))
    };
    let others = graph.iter().enumerate().filter(|(id, _)| *id != routes);
    others.into_iter().any(|(_, module)| {
        let mut named = false;
        visit(&module.stmts, &mut |item| {
            named |= match item {
                Item::Function(f) => {
                    f.params.iter().any(|p| typed(&p.ty)) || f.result.as_deref().is_some_and(typed)
                }
                Item::Stmt(Stmt { kind, .. }) => match kind {
                    S::Import { alias, names, .. } => {
                        module.imports.get(alias) == Some(&routes)
                            && names.iter().any(|n| FILES.contains(&n.0.as_str()))
                    }
                    S::Type(d) => typed(&d.base) || d.members.iter().any(|m| typed(&m.1)),
                    S::Bind { ty, .. } => ty.as_deref().is_some_and(typed),
                    _ => false,
                },
                _ => false,
            };
        });
        named
    })
}
