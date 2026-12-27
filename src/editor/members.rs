//! Members of a value whose type only the compiler knows: a loop variable, a
//! parameter without a written type, the result of a chain. The text up to the
//! receiver is checked, and the type it has there is read back.
use super::*;
use crate::values::FIELDS;

/// The file cut off behind the receiver, with what was open closed again.
fn cut(s: &str, at: usize, tokens: &[&str]) -> Option<(String, Vec<Stmt>)> {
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
    let mut text = s.get(..at)?.to_owned();
    text.extend(close.into_iter().rev());
    if let Ok(tree) = syntax::parse(&text) {
        return Some((text, tree));
    }
    // A condition or iterable can still be missing its block.
    text.insert_str(text.trim_end_matches('}').len(), " {}");
    let tree = syntax::parse(&text).ok()?;
    Some((text, tree))
}

/// The declaration of a type as the checker names it, in any loaded module.
fn declared<'a>(graph: &'a [Module], ty: &str) -> Option<(usize, &'a Refinement)> {
    if let Some(rule) = compiler::declaration(graph, 0, ty) {
        return Some((0, rule));
    }
    graph.iter().enumerate().skip(1).find_map(|(at, module)| {
        module.stmts.iter().find_map(|stmt| match &stmt.kind {
            S::Type(rule) if rule.name == ty => Some((at, rule)),
            _ => None,
        })
    })
}

/// What can follow `value.` and `value->`, where the receiver ends before
/// `start`, the first byte of the name being written.
pub(super) fn names(
    s: &str,
    start: usize,
    tokens: &[&str],
    project: &impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<Names> {
    let (&op, mut before) = tokens.split_last()?;
    if !matches!(op, "." | "?." | "->") {
        return None;
    }
    let mut at = s
        .get(..start)?
        .trim_end()
        .strip_suffix(op)?
        .trim_end()
        .len();
    let mut op = op;
    if op == "." && before.last() == Some(&"?") && s[..at].ends_with('?') {
        (op, before, at) = ("?.", &before[..before.len() - 1], at - 1);
    }
    // `list->sortBy(.` and `list->filter(.` name a field of an item.
    let item = op == "." && matches!(before.last(), Some(&("(" | ",")));
    if item {
        let (open, _) = call_args(before)?;
        let [receiver @ .., "->", _] = &before[..open] else {
            return None;
        };
        let arrow = before[open - 2].as_ptr() as usize - s.as_ptr() as usize;
        (before, at) = (receiver, s.get(..arrow)?.trim_end().len());
    }
    if before.is_empty() {
        return None;
    }
    let (text, tree) = cut(s, at, before)?;
    let graph = match project(&tree) {
        Some(graph) => graph,
        None => vec![modules::memory_source(&text, false).ok()?],
    };
    let mut types = compiler::ExpressionTypes::default();
    // What the rest of the file gets wrong does not hide the type.
    let _ = compiler::check_editor(&graph, &mut types, true);
    // The narrowest expression that ends here is the receiver itself.
    let (_, ty) = types
        .values
        .iter()
        .filter(|((_, end), _)| *end == at)
        .max_by_key(|((from, _), _)| *from)?;
    let mut ty = ty.as_str();
    if item {
        ty = ty.strip_suffix("[]").or_else(|| {
            let ty = ty.trim_end_matches('?');
            ty.strip_prefix("list<")?.strip_suffix('>')
        })?;
    }
    if op == "." && ty.ends_with('?') {
        return None;
    }
    let base = ty.trim_end_matches('?');
    let kind = compiler::receiver(base);
    let rule = declared(&graph, kind);
    let mut names: Names = vec![];
    if op == "->" {
        let kind = match rule {
            Some((_, rule)) if rule.base == "interface" => "map",
            Some((_, rule)) if rule.base == "enum" => "string",
            Some((_, rule)) => rule.base.as_str(),
            None => base,
        };
        for (receiver, name, ..) in crate::domain::methods() {
            if compiler::accepts_receiver(receiver, kind) {
                names.push((name.to_owned(), "()"));
            }
        }
    } else if let Some((module, rule)) = rule.filter(|(_, r)| r.base == "interface") {
        for (name, _) in &rule.members {
            if module == 0 || rule.access(name) != Some(true) {
                names.push((name.clone(), ""));
            }
        }
    } else {
        for &(receiver, field, _) in FIELDS {
            if receiver == kind {
                names.push((field.to_owned(), ""));
            }
        }
    }
    (!names.is_empty()).then_some(names)
}
