//! A default that is more than a literal, such as `= ["new"]`, `= PAGE + 1` or
//! `= clock.today()`. It becomes a hidden function of its own file, which every
//! call that leaves the argument out runs again. It takes the parameters before
//! it that it reads. A field of a struct keeps to constants, so that data from
//! outside never runs code.

use super::Module;
use crate::maps::HashSet;
use crate::naming::{Item, expr};
use crate::{
    Result,
    syntax::{E, Expr, Function, Param, S, Stmt, diagnostic_at},
};
use std::collections::BTreeMap;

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
    let records: Vec<HashSet<String>> = graph.iter().map(Module::own_records).collect();
    for (own, module) in graph.iter_mut().enumerate() {
        let bound: HashSet<String> = module.own_bindings();
        let imports = module.imports.clone();
        let record = |target: &Expr| match &target.kind {
            E::Name(name) => records[own].contains(name),
            E::Property(alias, name, false, _) => match &alias.kind {
                E::Name(alias) => {
                    (imports.get(alias)).is_some_and(|&owner| records[owner].contains(name))
                }
                _ => false,
            },
            _ => false,
        };
        let mut at = 0;
        while at < module.stmts.len() {
            at += 1;
            let Stmt { kind, start, end } = &mut module.stmts[at - 1];
            let S::Fn(f) = kind else { continue };
            // A type variable means something only at the call.
            if f.generic.is_some() || f.params.iter().all(|p| p.default.is_none()) {
                continue;
            }
            let params = f.params.clone();
            let field = records[own].contains(&f.name);
            // The bare name of a field is a member of an enum, as before.
            let mut named = bound.clone();
            if !field {
                named.extend(params.iter().map(|p| p.name.clone()));
            }
            let mut made = vec![];
            for (nth, p) in f.params.iter_mut().enumerate() {
                let Some(default) = &mut p.default else {
                    continue;
                };
                if !runs(default, &named) {
                    continue;
                }
                let moves = field.then(|| moving(default, &record)).flatten();
                let reads = check(default, &params, if field { 0 } else { nth })
                    .and_then(|reads| match moves {
                        Some(part) => {
                            Err(diagnostic_at("KS_DEFAULT", CONSTANT, part.start, part.end))
                        }
                        None => Ok(reads),
                    })
                    .map_err(|mut e| {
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
                        params: reads,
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
    /// The structs of the file. Their constructors only hold what they get.
    fn own_records(&self) -> HashSet<String> {
        let names = self.stmts.iter().filter_map(|s| match &s.kind {
            S::Type(t) => Some(t.name.clone()),
            _ => None,
        });
        names.collect()
    }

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

const CONSTANT: &str =
    "The default of a field is a constant: a value, or a list, map or struct made of constants";

/// The first part of a default that is not constant.
fn moving<'a>(e: &'a Expr, record: &dyn Fn(&Expr) -> bool) -> Option<&'a Expr> {
    let any = |parts: &[&'a Expr]| parts.iter().find_map(|part| moving(part, record));
    match &e.kind {
        E::Null
        | E::Bool(_)
        | E::Int(_)
        | E::Float(_)
        | E::Str(_)
        | E::Handle(_)
        | E::Duration(_)
        | E::Money(_)
        | E::Regex(_)
        | E::Route(..)
        | E::Fence { .. }
        | E::Name(_) => None,
        E::Property(x, _, false, _) | E::Unary(_, x) => any(&[x]),
        E::Binary(a, _, b) => any(&[a, b]),
        E::Ternary(a, b, c) => any(&[a, b, c]),
        E::Interpolate(parts) | E::List(parts) => parts.iter().find_map(|x| moving(x, record)),
        E::Map(items, _) => items.iter().find_map(|(_, x)| moving(x, record)),
        E::Call(target, args) if record(target) => {
            args.iter().find_map(|arg| moving(&arg.value, record))
        }
        _ => Some(e),
    }
}

/// Whether a default has to run. Literals and the names of constants and enum
/// members are values already. `bound` has the bindings and the parameters.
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
        "A default reads only the parameters before it, not {name}. Make this one nullable and use ?? in the body"
    )
}

/// The parameters that a default reads, which are some of the first `before`.
/// It cannot leave the call or fail it by itself.
fn check(default: &Expr, params: &[Param], before: usize) -> Result<Vec<Param>> {
    let refuse =
        |at: (usize, usize), message: &str| diagnostic_at("KS_DEFAULT", message, at.0, at.1);
    let mut own = HashSet::new();
    let mut functions: Vec<(usize, usize)> = vec![];
    let mut found = None;
    let mut taken: BTreeMap<usize, Param> = BTreeMap::new();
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
                found.get_or_insert(refuse((s.start, s.end), text!("A default cannot return")));
            }
            _ => {}
        },
        Item::Expr(e) => match &e.kind {
            E::Fn(_) => functions.push((e.start, e.end)),
            E::Throw(_) => {
                found.get_or_insert(refuse((e.start, e.end), text!("A default cannot throw")));
            }
            E::Name(name) if !own.contains(name.as_str()) => {
                // One of several alternatives says nothing by itself, and Self
                // is known only at the call.
                let readable = |i: usize| {
                    let p = &params[i];
                    i < before && name != "this" && p.group.is_none() && !p.ty.starts_with("Self")
                };
                match params.iter().position(|p| p.name == *name) {
                    Some(i) if readable(i) => {
                        let default = None;
                        let param = Param {
                            default,
                            ..params[i].clone()
                        };
                        taken.insert(i, param);
                    }
                    None if name != "this" => {}
                    _ => {
                        found.get_or_insert(refuse((e.start, e.end), &reads(name)));
                    }
                }
            }
            _ => {}
        },
    });
    found.map_or_else(|| Ok(taken.into_values().collect()), Err)
}
