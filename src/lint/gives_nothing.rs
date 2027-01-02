//! A `fn` block that never returns a value gives `null` each time it is
//! called. `map` and the sorts use what it gives, so that is likely a mistake,
//! though the program runs.
use crate::json::json;
use crate::modules::Module;
use crate::naming::{Item, visit};
use crate::syntax::{E, Expr, S, Stmt};
use serde_json::Value;

pub(super) fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    let mut found = vec![];
    visit(&entry.stmts, &mut |item| {
        let Item::Expr(e) = item else { return };
        let E::Method(_, name, args, _) = &e.kind else {
            return;
        };
        if !matches!(name.as_str(), "map" | "sortBy" | "max" | "min") {
            return;
        }
        let Some(block) = args.first().map(|a| &a.value) else {
            return;
        };
        if !matches!(&block.kind, E::Fn(f) if gives_nothing(&f.body)) {
            return;
        }
        found.push(warning(name, block));
    });
    found
}

fn warning(name: &str, block: &Expr) -> Value {
    json!({
        "code": "KS_RETURN",
        "severity": "warning",
        "message": format!("This fn block never returns a value, and {name} uses what it gives"),
        "start": block.start,
        "end": block.end,
    })
}

/// Whether no path of a function block gives a value or throws.
fn gives_nothing(body: &[Stmt]) -> bool {
    let mut gives = false;
    visit(body, &mut |item| match item {
        Item::Stmt(s) => gives |= matches!(s.kind, S::Return(Some(_))),
        Item::Expr(e) => gives |= matches!(e.kind, E::Throw(_)),
        Item::Function(_) => {}
    });
    !gives
}
