//! A default that is more than a literal, such as `= ["new"]`, `= PAGE + 1` or
//! `= datetime.now()`. It becomes a hidden function without parameters of its
//! own file, which every call that leaves the argument out runs again.

use super::Module;
use crate::maps::HashSet;
use crate::naming::{Item, expr};
use crate::{
    Result,
    syntax::{E, Expr, Function, S, Stmt, diagnostic_at},
};

/// The hidden function that `default` calls.
pub(crate) fn computed(default: &Expr) -> Option<&str> {
    match &default.kind {
        E::Call(target, args) if args.is_empty() => match &target.kind {
            E::Name(name) if hidden(name) => Some(name),
            _ => None,
        },
        _ => None,
    }
}

/// Whether a function holds a default. No source name starts like this.
pub(crate) fn hidden(function: &str) -> bool {
    function.starts_with("#default ")
}

pub(super) fn hoist(graph: &mut [Module]) -> Result<()> {
    for module in graph {
        let bound: HashSet<String> = module.own_bindings();
        let mut at = 0;
        while at < module.stmts.len() {
            at += 1;
            let Stmt { kind, start, end } = &mut module.stmts[at - 1];
            let S::Fn(f) = kind else { continue };
            // A type variable means something only at the call.
            if f.generic.is_some() || f.params.iter().all(|p| p.default.is_none()) {
                continue;
            }
            let names: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
            let mut made = vec![];
            for p in &mut f.params {
                let Some(default) = &mut p.default else {
                    continue;
                };
                if !runs(default, &bound) {
                    continue;
                }
                check(default, &names).map_err(|mut e| {
                    e["file"] = crate::json::json!(module.path.to_string_lossy());
                    e
                })?;
                let name = format!("#default {} of {}", p.name, f.name);
                let place = (default.start, default.end);
                let site = |kind| Expr {
                    kind,
                    start: place.0,
                    end: place.1,
                };
                let call = site(E::Call(Box::new(site(E::Name(name.clone()))), vec![]));
                let value = std::mem::replace(default, call);
                made.push(Stmt {
                    start: *start,
                    end: *end,
                    kind: S::Fn(Function {
                        builder: None,
                        generic: None,
                        name,
                        export: false,
                        params: vec![],
                        // Left out, an optional field is null and not this.
                        result: Some(p.ty.clone()),
                        body: vec![Stmt {
                            start: place.0,
                            end: place.1,
                            kind: S::Return(Some(value)),
                        }],
                    }),
                });
            }
            let count = made.len();
            for stmt in made {
                module.stmts.insert(at, stmt);
            }
            for (first, _) in &mut module.part_starts {
                if *first >= at {
                    *first += count;
                }
            }
            at += count;
        }
    }
    Ok(())
}

impl Module {
    /// The names that `let` and `const` give at the top of the file. An
    /// exported constant is no binding.
    fn own_bindings(&self) -> HashSet<String> {
        let names = self.stmts.iter().filter_map(|s| match &s.kind {
            S::Bind { name, .. } => Some(name.clone()),
            _ => None,
        });
        names.collect()
    }
}

/// Whether a default has to run. Literals and the names of constants and enum
/// members are values already.
fn runs(e: &Expr, bound: &HashSet<String>) -> bool {
    match &e.kind {
        E::Null
        | E::Bool(_)
        | E::Int(_)
        | E::Float(_)
        | E::Str(_)
        | E::Route(..)
        | E::Fence { .. }
        | E::Handle(_)
        | E::Duration(_)
        | E::Money(_) => false,
        E::List(items) => !items.is_empty(),
        E::Map(items, _) => !items.is_empty(),
        E::Unary(op, x) => op != "-" || !matches!(x.kind, E::Int(_)),
        E::Name(name) => bound.contains(name),
        E::Property(base, _, false, _) if matches!(base.kind, E::Name(_) | E::Property(..)) => {
            runs(base, bound)
        }
        _ => true,
    }
}

/// What to say about a default that reads `name` of the call.
pub(crate) fn reads(name: &str) -> String {
    format!(
        "A default cannot read the parameter or field {name}. Make this one nullable and use ?? in the body"
    )
}

/// A default stands apart from the call: it reads no other parameter, and it
/// cannot leave or fail it by itself.
fn check(default: &Expr, params: &[String]) -> Result<()> {
    let refuse =
        |at: (usize, usize), message: &str| diagnostic_at("KS_DEFAULT", message, at.0, at.1);
    let mut own = HashSet::new();
    let mut functions: Vec<(usize, usize)> = vec![];
    let mut found = None;
    expr(default, &mut |item| match item {
        Item::Function(f) => own.extend(f.params.iter().map(|p| p.name.as_str())),
        Item::Stmt(s) => match &s.kind {
            S::Bind { name, .. } | S::Lambda(name, _) => {
                own.insert(name.as_str());
            }
            S::For(each) => {
                own.insert(each.name.as_str());
                own.extend(each.value.as_deref());
            }
            S::Return(_) if !functions.iter().any(|f| f.0 <= s.start && s.end <= f.1) => {
                found.get_or_insert(refuse((s.start, s.end), "A default cannot return"));
            }
            _ => {}
        },
        Item::Expr(e) => match &e.kind {
            E::Fn(_) => functions.push((e.start, e.end)),
            E::Throw(_) => {
                found.get_or_insert(refuse((e.start, e.end), "A default cannot throw"));
            }
            E::Name(name)
                if (name == "this" || params.contains(name)) && !own.contains(name.as_str()) =>
            {
                found.get_or_insert(refuse((e.start, e.end), &reads(name)));
            }
            _ => {}
        },
    });
    found.map_or(Ok(()), Err)
}
