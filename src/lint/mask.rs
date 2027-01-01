//! A literal drawing of `kscript/mask` that its `define` would refuse when the
//! script runs. Only what is written is read.
use crate::{
    json::json,
    maps::{BTreeMap, BTreeSet},
    modules::Module,
    naming::{Item, visit},
    syntax::{Arg, E, Expr, S, block_text},
};
use serde_json::Value;
use std::borrow::Cow;

fn drawn<'a>(
    value: &'a Expr,
    alias: &str,
    bound: &BTreeMap<&str, Cow<'a, str>>,
) -> Option<Cow<'a, str>> {
    match &value.kind {
        E::Str(text) => Some(Cow::Borrowed(text.as_str())),
        E::Fence {
            label,
            body,
            indent,
            ..
        } if label == alias => Some(block_text(body, indent)),
        E::Name(name) => bound.get(name.as_str()).cloned(),
        _ => None,
    }
}

pub(super) fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    let mut found = vec![];
    for stmt in &entry.stmts {
        let S::Import { path, alias, .. } = &stmt.kind else {
            continue;
        };
        if path != "kscript/mask" {
            continue;
        }
        let mut bound = BTreeMap::new();
        visit(&entry.stmts, &mut |item| {
            if let Item::Stmt(stmt) = item
                && let S::Bind { name, value, .. } = &stmt.kind
            {
                let text = match &value.kind {
                    E::Str(body) => Cow::Borrowed(body.as_str()),
                    E::Fence { body, indent, .. } => block_text(body, indent),
                    _ => return,
                };
                bound.insert(name.as_str(), text);
            }
        });
        visit(&entry.stmts, &mut |item| {
            let Item::Expr(expr) = item else {
                return;
            };
            let (receiver, name, args): (&Expr, &str, &[Arg]) = match &expr.kind {
                E::Method(receiver, name, args, _) => (receiver, name, args),
                E::Call(target, args) => match &target.kind {
                    E::Property(receiver, name, ..) => (receiver, name, args),
                    _ => return,
                },
                _ => return,
            };
            if name != "define" || !matches!(&receiver.kind, E::Name(n) if n == alias) {
                return;
            }
            let layout = args.get(1).and_then(|arg| drawn(&arg.value, alias, &bound));
            let Some(layout) = layout else {
                return;
            };
            let cells: BTreeSet<char> = layout
                .chars()
                .filter(|c| !matches!(c, '\n' | '\r'))
                .collect();
            let mut warn = |at: &Expr, start: usize, end: usize, message: String| {
                let _ = at;
                found.push(json!({"code":"KS_MASK","message":message,"start":start,"end":end}));
            };
            if layout.trim().is_empty() {
                let arg = &args[1];
                warn(
                    &arg.value,
                    arg.start,
                    arg.end,
                    "The drawing is empty".into(),
                );
                return;
            }
            for arg in args.iter().skip(2) {
                let E::Map(entries, places) = &arg.value.kind else {
                    continue;
                };
                for (i, (key, value)) in entries.iter().enumerate() {
                    let mut letters = key.chars();
                    let one = letters.next().filter(|_| letters.next().is_none());
                    if one.is_none_or(|c| !cells.contains(&c)) {
                        let (start, end) = places.get(i).copied().unwrap_or((arg.start, arg.end));
                        warn(
                            value,
                            start,
                            end,
                            format!("The drawing has no symbol {key:?}"),
                        );
                    }
                }
            }
        });
    }
    found
}
