//! What a model's verb takes at the caret: the model's fields in
//! `Book->add({`, one of them in `sortBy(.` and in the condition
//! `where(.pages > 3 and .`, and its relations, step by step, in
//! `with([.books.`.
use super::*;

/// What is being written: a key of a record that has some, or the next word of
/// a path.
enum Want<'a> {
    Key(Vec<&'a str>),
    Word(Vec<&'a str>),
}

fn word(t: &str) -> bool {
    t.starts_with(|c: char| c.is_alphabetic() || c == '_')
}

/// A word that a further test of a condition follows.
fn joins(t: &str) -> bool {
    matches!(t, "and" | "or" | "not")
}

/// The nearest bracket that is still open, and the keys written since.
fn open<'a>(tokens: &[&'a str]) -> Option<(usize, Vec<&'a str>)> {
    let (mut depth, mut keys) = (0usize, vec![]);
    for (i, token) in tokens.iter().enumerate().rev() {
        match *token {
            ")" | "]" | "}" => depth += 1,
            "(" | "[" | "{" if depth > 0 => depth -= 1,
            "(" | "[" | "{" => return Some((i, keys)),
            ":" if depth == 0 && i > 0 => keys.push(tokens[i - 1]),
            _ => {}
        }
    }
    None
}

/// What the caret stands in, and the tokens before that argument.
fn wanted<'t, 'a>(tokens: &'t [&'a str]) -> Option<(Want<'a>, &'t [&'a str])> {
    if matches!(tokens.last()?, &("{" | ",")) {
        let (at, keys) = open(tokens).filter(|(at, _)| tokens[*at] == "{")?;
        return Some((Want::Key(keys), &tokens[..at]));
    }
    let (mut words, mut rest) = (vec![], tokens.strip_suffix(&["."])?);
    while let [before @ .., ".", name] = rest
        && word(name)
    {
        words.push(*name);
        rest = before;
    }
    words.reverse();
    if rest
        .last()
        .is_none_or(|t| !matches!(*t, "(" | "[" | "," | ":") && !joins(t))
    {
        return None;
    }
    let (at, _) = open(rest)?;
    let rest = if rest[at] == "[" { &rest[..at] } else { rest };
    Some((Want::Word(words), rest))
}

/// The model at the head of `Book->where(..)`, `Book()` or `models.Book()`,
/// as the module that declares it and its name.
fn head(tokens: &[&str], graph: &[Module]) -> Option<(usize, String)> {
    let mut rest = tokens;
    loop {
        if rest.last() == Some(&")") {
            let (at, _) = open(&rest[..rest.len() - 1])?;
            rest = &rest[..at];
        }
        let (name, before) = rest.split_last()?;
        if before.last() == Some(&"->") {
            rest = &before[..before.len() - 1];
            continue;
        }
        let module = match before {
            [.., alias, "."] => *graph[0].imports.get(*alias)?,
            _ => 0,
        };
        return Some((module, (*name).to_owned()));
    }
}

/// The model a relation field leads to, when its type is one of `library`'s.
fn target(graph: &[Module], library: usize, module: usize, ty: &str) -> Option<(usize, String)> {
    let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
    let (name, model) = ty.trim_end_matches('?').split_once('<')?;
    let own = |name: &str| match name.split_once('.') {
        Some((alias, name)) => Some((*graph[module].imports.get(alias)?, name.to_owned())),
        None => Some((module, name.to_owned())),
    };
    let listed = !name.contains('.') && listed_owner(graph, name) == Some(library);
    if !listed && own(name)?.0 != library {
        return None;
    }
    let types = compiler::declaration(graph, library, syntax::FIELD_TYPE)?;
    let relations = types.optional.iter().any(|name| name == "relation");
    own(model.strip_suffix('>')?).filter(|_| relations)
}

/// The file with a whole field where the caret has part of a key.
fn key_tree(s: &str, start: usize, end: usize, tokens: &[&str]) -> Option<Vec<Stmt>> {
    let field = "_: null";
    syntax::parse(&format!("{}{field}{}", &s[..start], &s[end..]))
        .ok()
        .or_else(|| recover(&s[..start], tokens, field))
}

pub(super) fn names(
    s: &str,
    start: usize,
    end: usize,
    tokens: &[&str],
    project: &impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<Names> {
    let (want, mut before) = wanted(tokens)?;
    let (mut at, mut args) = call_args(before)?;
    // Brackets inside a condition are no call.
    while let Some(last) = before[..at].last()
        && (joins(last) || *last == "(")
    {
        before = &before[..at];
        (at, args) = call_args(before)?;
    }
    let [receiver @ .., "->", verb] = &before[..at] else {
        return None;
    };
    let label = match before {
        [.., label, ":"] => Some(*label),
        _ => None,
    };
    let place = args.iter().filter(|a| a.get(1) != Some(&":")).count();
    let tree = match want {
        Want::Key(_) => syntax::parse(s)
            .ok()
            .or_else(|| key_tree(s, start, end, tokens)),
        Want::Word(_) => member_tree(s, start, tokens),
    };
    let graph = project(&tree?)?;
    let (mut module, mut model) = head(receiver, &graph)?;
    let library = compiler::model_library(&graph[module], &model)?;
    let verb = functions(&graph[library].stmts, true).find(|f| f.name == *verb)?;
    let params = || verb.params.iter().skip(1);
    let param = match label {
        Some(label) => params().find(|p| p.name == label),
        None => params().nth(place),
    };
    let mut ty = param.map_or("", |p| p.ty.trim_end_matches('?').trim_end_matches("[]"));
    // A condition stands anywhere.
    let filter = params().any(|p| p.ty.trim_end_matches('?') == "Self.Filter");
    if label.is_none() && filter && !matches!(ty, "Self.Field" | "Self.Path") {
        ty = match want {
            Want::Word(_) => "Self.Filter",
            Want::Key(_) => ty,
        };
    }
    let related = |module: usize, ty: &str| target(&graph, library, module, ty);
    let (used, suffix, relations) = match (want, ty) {
        (Want::Key(used), "Self" | "Self.New" | "Self.Partial") => (used, ": ", Some(false)),
        (Want::Word(path), "Self.Filter") if path.is_empty() => (path, "", Some(false)),
        (Want::Word(path), "Self.Field") if path.is_empty() => (path, "", None),
        (Want::Word(path), "Self.Path") => {
            for step in path {
                let from = compiler::declaration(&graph, module, &model)?;
                let (_, ty) = from.members.iter().find(|(name, _)| name == step)?;
                (module, model) = related(module, ty)?;
            }
            (vec![], "", Some(true))
        }
        _ => return None,
    };
    let fields = compiler::declaration(&graph, module, &model)?;
    let names = fields.members.iter().filter(|(name, ty)| {
        relations.is_none_or(|wanted| related(module, ty).is_some() == wanted)
            && !used.contains(&name.as_str())
    });
    Some(names.map(|(name, _)| (name.clone(), suffix)).collect())
}
