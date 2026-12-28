//! A call at the top of a script of a function that throws, with nothing to
//! catch it. Only the strict standard warns about it.
use crate::{
    json::json,
    maps::BTreeSet,
    modules::Module,
    naming::{Item, visit},
    syntax::{E, Expr, S, Stmt},
};
use serde_json::Value;

/// Whether `stmts` catch nothing, and what they call or throw.
fn open(stmts: &[Stmt]) -> Option<(Vec<(&str, &Expr)>, bool)> {
    let (mut calls, mut throws, mut catches) = (vec![], false, false);
    visit(stmts, &mut |item| match item {
        Item::Stmt(stmt) => catches |= matches!(stmt.kind, S::Try(..)),
        Item::Expr(expr) => match &expr.kind {
            E::Catch(..) => catches = true,
            E::Throw(_) => throws = true,
            E::Call(target, _) => {
                if let E::Name(name) = &target.kind {
                    calls.push((name.as_str(), expr));
                }
            }
            _ => {}
        },
        Item::Function(_) => {}
    });
    // What a handler takes is not told apart, so any handler stands for all.
    (!catches).then_some((calls, throws))
}

pub(super) fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    let functions: Vec<_> = entry
        .stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            S::Fn(f) => Some((f.name.as_str(), open(&f.body)?)),
            _ => None,
        })
        .collect();
    // A function that calls one which throws lets the error through.
    let mut throwing = BTreeSet::new();
    loop {
        let found = functions.iter().find(|(name, (calls, throws))| {
            !throwing.contains(name) && (*throws || calls.iter().any(|c| throwing.contains(&c.0)))
        });
        let Some((name, _)) = found else {
            break;
        };
        throwing.insert(*name);
    }
    let mut found = vec![];
    for stmt in &entry.stmts {
        if matches!(stmt.kind, S::Fn(_)) {
            continue;
        }
        let Some((calls, _)) = open(std::slice::from_ref(stmt)) else {
            continue;
        };
        for (name, call) in calls {
            if throwing.contains(name) {
                found.push(json!({
                    "code":"KS_UNCAUGHT","severity":"warning",
                    "message":format!("{name} can throw, and nothing here catches it"),
                    "start":call.start,"end":call.end
                }));
            }
        }
    }
    found
}
