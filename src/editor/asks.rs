//! The words that fit in `ask email free in User.email`, a line of a struct:
//! its fields, what the libraries of the visible models answer, the models of
//! the libraries that answer that word, and the columns.
use super::*;

/// What the library `module` answers: `free` for its hook `askFree`.
fn answers(module: &Module) -> impl Iterator<Item = String> + '_ {
    module.stmts.iter().filter_map(|stmt| match &stmt.kind {
        S::Fn(f) if f.export && f.params.len() == 4 && f.result.as_deref() == Some("bool") => {
            let mut rest = f.name.strip_prefix("ask")?.chars();
            let first = rest.next().filter(|c| c.is_ascii_uppercase())?;
            Some(format!("{}{}", first.to_ascii_lowercase(), rest.as_str()))
        }
        _ => None,
    })
}

/// The models that `owner` declares, each with its library.
fn models(graph: &[Module], owner: usize) -> impl Iterator<Item = (&str, usize)> {
    let module = &graph[owner];
    module
        .stmts
        .iter()
        .filter_map(move |stmt| match &stmt.kind {
            S::Type(t) if owner == 0 || t.export => {
                Some((t.name.as_str(), compiler::model_library(module, &t.name)?))
            }
            _ => None,
        })
}

/// The fields of a declaration that an ask may name.
fn readable(decl: &Refinement) -> impl Iterator<Item = (&str, &str)> {
    let fields = decl
        .members
        .iter()
        .filter(|(n, _)| decl.access(n).is_none());
    fields
        .map(|(name, ty)| (name.as_str(), ty.trim_end_matches('?')))
        .filter(|(_, ty)| !ty.contains("hidden ") && !matches!(*ty, "any" | "map"))
}

/// `None` when the caret is not in an `ask` line.
pub(super) fn words(
    s: &str,
    caret: usize,
    tokens: &[&str],
    project: &impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<Vec<String>> {
    let at = tokens.iter().rposition(|t| *t == "ask")?;
    // Tokens borrow from the source, so an address gives an offset.
    let cut = (tokens[at].as_ptr() as usize).checked_sub(s.as_ptr() as usize)?;
    if s.get(cut..caret)?.contains('\n') {
        return None;
    }
    let around = struct_around(tokens, at)?;
    let line = &tokens[at + 1..];
    if matches!(line.first(), Some(&(":" | "?"))) {
        return None;
    }
    let tree = recover(s.get(..cut)?, &tokens[..at], "")?;
    let graph = project(&tree);
    let find = |name: &str| declaration(&tree, graph.as_deref(), 0, name);
    let structs = composed(around, &find)?;
    let one = |ty: &str| find(ty).is_none_or(|d| d.base != "interface");
    let fields = structs.iter().flat_map(|d| readable(d));
    let list = |ty: &str| ty.starts_with("list<") || ty.ends_with("[]");
    let graph = graph.as_deref().unwrap_or_default();
    // The own file first, then each import in the order of its name.
    let mut files: Vec<(&str, usize)> = vec![];
    if let Some(own) = graph.first() {
        files.extend(
            own.imports
                .iter()
                .map(|(alias, &owner)| (alias.as_str(), owner)),
        );
        files.sort_unstable();
        files.insert(0, ("", 0));
    }
    let seen = || files.iter().flat_map(|&(_, owner)| models(graph, owner));
    let columns = |owner: usize, model: &str| {
        let decl = declaration(&tree, Some(graph), owner, model);
        decl.into_iter()
            .flat_map(readable)
            .map(|(name, _)| name.to_owned())
            .collect()
    };
    Some(match line {
        [] => fields
            .filter(|(_, ty)| one(ty))
            .map(|(name, _)| name.to_owned())
            .collect(),
        [field] => {
            let mut words: Vec<String> = seen().flat_map(|(_, of)| answers(&graph[of])).collect();
            words.sort_unstable();
            words.dedup();
            // The one word that takes a list.
            let mut many = structs.iter().flat_map(|d| readable(d));
            if many.any(|(name, ty)| name == *field && list(ty)) {
                words.retain(|word| word == "exists");
            }
            words
        }
        [_, _] => vec!["in".into()],
        [_, word, "in"] => {
            let answered = |of: usize| answers(&graph[of]).any(|answer| answer == *word);
            let mut names = vec![];
            for &(alias, owner) in &files {
                let mut found = models(graph, owner).filter(|&(_, of)| answered(of));
                match alias {
                    "" => names.extend(found.map(|(name, _)| name.to_owned())),
                    _ => names.extend(found.next().map(|_| alias.to_owned())),
                }
            }
            names
        }
        [_, word, "in", name, "."] => match files.iter().find(|(alias, _)| alias == name) {
            Some(&(_, owner)) => models(graph, owner)
                .filter(|&(_, of)| answers(&graph[of]).any(|answer| answer == *word))
                .map(|(name, _)| name.to_owned())
                .collect(),
            None if graph.is_empty() => vec![],
            None => columns(0, name),
        },
        [_, _, "in", alias, ".", model, "."] => {
            let file = files.iter().find(|(name, _)| name == alias);
            file.map_or(vec![], |&(_, owner)| columns(owner, model))
        }
        _ => vec![],
    })
}
