//! A call at the top of a script of a function that throws, with nothing to
//! catch it. Only the strict standard warns about it.
use crate::{
    json::json,
    maps::{BTreeMap, BTreeSet},
    modules::Module,
    naming::{Item, visit},
    syntax::{E, Expr, S, Stmt},
};
use serde_json::Value;

/// The most errors that one warning names. One more is kept, to say there are.
const MOST: usize = 20;

/// A function, by the file it is in and its name.
type Key<'a> = (usize, &'a str);

/// The calls of some statements that catch nothing, and the errors thrown there
/// by name. A throw with no name of its own counts, and names nothing.
struct Open<'a> {
    calls: Vec<(Key<'a>, &'a Expr)>,
    throws: bool,
    names: BTreeSet<&'a str>,
}

/// What `stmts` of the file `at` call or throw, unless they catch something.
/// What a handler takes is not told apart, so any handler stands for all.
fn open<'a>(graph: &'a [Module], at: usize, stmts: &'a [Stmt]) -> Option<Open<'a>> {
    let mut found = Open {
        calls: vec![],
        throws: false,
        names: BTreeSet::new(),
    };
    let mut catches = false;
    // `alias.name(…)`, also a listed name of an import.
    let imported = |receiver: &'a Expr, name: &'a str| match &receiver.kind {
        E::Name(alias) => graph[at].imports.get(alias).map(|&owner| (owner, name)),
        _ => None,
    };
    visit(stmts, &mut |item| match item {
        Item::Stmt(stmt) => catches |= matches!(stmt.kind, S::Try(..)),
        Item::Expr(expr) => match &expr.kind {
            E::Catch(..) => catches = true,
            E::Throw(value) => {
                found.throws = true;
                if let Some(value) = value
                    && let E::Map(fields, _) = &value.kind
                    && let Some((_, kind)) = fields.iter().find(|(key, _)| key == "type")
                    && let E::Str(kind) = &kind.kind
                {
                    found.names.insert(&**kind);
                }
            }
            E::Method(receiver, name, _, _) => {
                if let Some(key) = imported(receiver, name) {
                    found.calls.push((key, expr));
                }
            }
            E::Call(target, _) => match &target.kind {
                E::Name(name) => found.calls.push(((at, name.as_str()), expr)),
                E::Property(receiver, name, _, _) => {
                    if let Some(key) = imported(receiver, name) {
                        found.calls.push((key, expr));
                    }
                }
                _ => {}
            },
            _ => {}
        },
        Item::Function(_) => {}
    });
    (!catches).then_some(found)
}

pub(super) fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    let functions: Vec<(Key, Open)> = graph
        .iter()
        .enumerate()
        .flat_map(|(at, module)| {
            module
                .stmts
                .iter()
                .filter_map(move |stmt| match &stmt.kind {
                    S::Fn(f) => Some(((at, f.name.as_str()), open(graph, at, &f.body)?)),
                    _ => None,
                })
        })
        .collect();
    // A function that calls one which throws lets the error through, with its
    // name. Only the callers of one that changed are looked at again, and a list
    // stops growing at `MOST`, so the work grows with the calls.
    let mut callers: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
    let mut throwing: BTreeMap<Key, BTreeSet<&str>> = BTreeMap::new();
    let mut changed = vec![];
    for (key, open) in &functions {
        for (called, _) in &open.calls {
            callers.entry(*called).or_default().push(*key);
        }
        if open.throws {
            throwing.insert(*key, open.names.iter().take(MOST + 1).copied().collect());
            changed.push(*key);
        }
    }
    while let Some(key) = changed.pop() {
        let Some(from) = throwing.get(&key).cloned() else {
            continue;
        };
        for &caller in callers.get(&key).map_or(&[][..], Vec::as_slice) {
            let new = !throwing.contains_key(&caller);
            let names = throwing.entry(caller).or_default();
            let before = names.len();
            for name in &from {
                if names.len() > MOST {
                    break;
                }
                names.insert(*name);
            }
            if new || names.len() > before {
                changed.push(caller);
            }
        }
    }
    let mut found = vec![];
    for stmt in &entry.stmts {
        if matches!(stmt.kind, S::Fn(_)) {
            continue;
        }
        let Some(open) = open(graph, 0, std::slice::from_ref(stmt)) else {
            continue;
        };
        for (key, call) in open.calls {
            let Some(names) = throwing.get(&key) else {
                continue;
            };
            let more = if names.len() > MOST { " and more" } else { "" };
            let names: Vec<_> = names.iter().copied().take(MOST).collect();
            let what = if names.is_empty() {
                "".to_owned()
            } else {
                format!(" {}{more}", names.join(", "))
            };
            found.push(json!({
                "code":"KS_UNCAUGHT","severity":"warning",
                "message":format!("{} can throw{what}, and nothing here catches it", key.1),
                "throws":names,
                "start":call.start,"end":call.end
            }));
        }
    }
    found
}
