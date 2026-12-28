//! Completion inside a block given to `alias.Name<Node, Edge>`: the members of
//! the node type where a node goes, and the fields of the edge type where the
//! name of a value goes. Each is asked as it would be in code.
use super::*;

struct Site<'s> {
    /// The file before the statement that holds the block.
    head: &'s str,
    kind: &'s str,
    values: bool,
}

fn site(before: &str) -> Option<Site<'_>> {
    let (mut open, mut at) = (None, 0);
    for line in before.split_inclusive('\n') {
        if let Some((header, label)) = line.split_once("```") {
            open = match open {
                Some(_) => None,
                None => Some((at, header, label.trim())),
            };
        }
        at += line.len();
    }
    let (start, header, label) = open?;
    let (_, written) = header.rsplit_once(&format!(" {label}."))?;
    let (node, edge) = written
        .split_once('<')?
        .1
        .split_once('>')?
        .0
        .split_once(',')?;
    let line = before[before.rfind('\n')? + 1..]
        .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_')
        .trim();
    let edge_of = line.split_once("--").or_else(|| line.split_once("->"));
    let (kind, values) = match edge_of {
        None if line.is_empty() => (node, false),
        Some((_, "")) => (node, false),
        Some((_, rest)) => {
            let (_, named) = rest.split_once(':')?;
            let last = named.trim_end();
            if !(last.is_empty() || last.ends_with(',')) {
                return None;
            }
            (edge, true)
        }
        None => return None,
    };
    Some(Site {
        head: &before[..start],
        kind: kind.trim(),
        values,
    })
}

pub(super) fn complete(
    s: &str,
    pos: usize,
    test_source: bool,
    project: &impl Fn(&[Stmt], Spelled<'_>) -> Option<Vec<Module>>,
) -> Option<crate::Result<Value>> {
    let found = site(s.get(..pos)?)?;
    let code = if found.values {
        format!(
            "{}fn genericBlock(edge: {}) {{ edge.",
            found.head, found.kind
        )
    } else {
        format!("{}{}.", found.head, found.kind)
    };
    let answer = complete_in(&code, code.len(), test_source, |tree| project(tree, &[]));
    Some(answer.map(|mut answer| {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let start = s[..pos].trim_end_matches(word).len();
        let needle = &s[start..pos];
        answer["start"] = json!(start);
        answer["end"] = json!(s.len() - s[pos..].trim_start_matches(word).len());
        if let Some(items) = answer["items"].as_array_mut() {
            // An enum lists its members under `values` too, and the ends of
            // an edge are not written as values.
            let hidden: &[&str] = if found.values {
                &["from", "to"]
            } else {
                &["values"]
            };
            items.retain(|item| {
                item.as_str().is_some_and(|name| {
                    name.starts_with(needle) && !name.ends_with(')') && !hidden.contains(&name)
                })
            });
        }
        answer
    }))
}
