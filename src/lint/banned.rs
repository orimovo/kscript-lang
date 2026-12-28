//! `check.ban`: imports and functions that a project, or the standard it takes
//! from a package, asks not to be used. The list is data and no code of the
//! package runs.
use super::Levels;
use crate::{
    maps::BTreeMap,
    modules::Module,
    naming::{self, Item},
    syntax::{E, S},
};
use serde_json::{Value, json};

/// What is banned in the files of the application that `graph` holds.
pub(super) fn warnings(graph: &[Module], levels: &Levels) -> Vec<Value> {
    // The project adds to the list of the standard and takes nothing from it.
    let mut list: BTreeMap<&str, &str> = BTreeMap::new();
    for check in [&levels.own, &levels.package] {
        for (target, why) in check["ban"].as_object().into_iter().flatten() {
            list.insert(target, why.as_str().unwrap_or_default());
        }
    }
    let mut found = vec![];
    if list.is_empty() {
        return found;
    }
    for (index, module) in graph.iter().enumerate() {
        if index != 0 && !module.is_local() {
            continue;
        }
        let file = module.path.to_string_lossy();
        let mut report = |target: &str, start: usize, end: usize| {
            if let Some(why) = list.get(target) {
                let message = [target, " is banned here: ", why].concat();
                found.push(json!({
                    "code":"KS_BANNED","severity":"warning",
                    "message":message,
                    "start":start,"end":end,"file":file
                }));
            }
        };
        let mut imports: BTreeMap<&str, &str> = BTreeMap::new();
        naming::visit(&module.stmts, &mut |item| match item {
            Item::Stmt(stmt) => {
                if let S::Import { path, alias, .. } = &stmt.kind {
                    imports.insert(alias, path);
                    report(path, stmt.start, stmt.end);
                }
            }
            Item::Expr(e) => {
                if let E::Property(recv, name, _, at) | E::Method(recv, name, _, at) = &e.kind
                    && let E::Name(alias) = &recv.kind
                    && let Some(path) = imports.get(alias.as_str())
                {
                    report(&[path, ".", name].concat(), *at, *at + name.len());
                }
            }
            _ => {}
        });
    }
    found
}
