//! Step 19: a model is returned only when its declaration is `exposed`.
//! A block library that declares record types opts in with an
//! `exposed: bool` parameter on `block`. In a program that holds one, a route
//! handler's result must then be a type whose whole shape the compiler knows,
//! so no unexposed model can travel in it. Everything else is refused.
use super::*;

const FLAG: &str = "exposed";

fn opted_in(module: &Module) -> bool {
    let typed = |s: &Stmt| matches!(&s.kind, S::Fn(f) if f.typed_field());
    module.stmts.iter().any(typed)
        && module.stmts.iter().any(|s| {
            matches!(&s.kind, S::Fn(f) if f.export
                && f.name == "block"
                && f.params.iter().any(|p| p.name == FLAG && p.ty == "bool"))
        })
}

fn scalar(ty: &str) -> bool {
    !matches!(ty, "list" | "map" | "function")
        && (crate::values::TYPES.contains(&ty) || text_native(ty))
}

/// The header of the block that declared the record type `name`.
fn header<'a>(module: &'a Module, name: &str) -> Option<(&'a str, &'a [Arg])> {
    module.stmts.iter().find_map(|stmt| {
        let value = match &stmt.kind {
            S::Bind {
                name: n,
                value,
                mode,
                ..
            } if mode == "let" && n == name => value,
            S::Fn(f) if f.export && f.name == name && f.params.is_empty() => {
                match f.body.as_slice() {
                    [
                        Stmt {
                            kind: S::Return(Some(value)),
                            ..
                        },
                    ] => value,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let E::Scope(target, args, _) = &value.kind else {
            return None;
        };
        let E::Name(alias) = &target.kind else {
            return None;
        };
        (args.first().and_then(Arg::implicit_name) == Some(name))
            .then_some((alias.as_str(), args.as_slice()))
    })
}

impl Compiler<'_, '_> {
    /// The mark decides what may leave the server, so only a written constant
    /// sets it: never a variable or an expression.
    pub(super) fn exposure_flag(&self, owner: usize, args: &[Arg]) -> Result<()> {
        if !opted_in(&self.cx.modules[owner]) {
            return Ok(());
        }
        for arg in args.iter().filter(|a| a.implicit_name().is_none()) {
            let at = (arg.start, arg.end);
            match (&arg.label, &arg.value.kind) {
                (Some(label), value) if label == FLAG && !matches!(value, E::Bool(_)) => {
                    return Err(err("KS_CONST", at, "exposed is written as true or false"));
                }
                (None, E::Name(name))
                    if name == FLAG
                        && (self.find(FLAG).is_ok()
                            || self.cx.constants[self.module].contains_key(FLAG)) =>
                {
                    return Err(err(
                        "KS_ARGUMENT",
                        at,
                        "A local shadows this flag. Write exposed: true or exposed: false",
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Refuse a handler result that is, or could hold, an unexposed model.
    /// `response` is the type of the block's `handle` value.
    pub(super) fn returnable(&self, actual: &str, response: &str, at: Span) -> Result<()> {
        // The library's own response record is a reply, not app data: its
        // header map is part of that protocol.
        let reply = rule_id(response).is_some() && actual.trim_end_matches('?') == response;
        if reply || !self.cx.modules.iter().any(opted_in) {
            return Ok(());
        }
        self.visible(actual, at, &mut HashSet::new())
    }

    /// A view's own markup is not checked, but a model posing as a view (a
    /// program's own `declare` returning one) is still not a view.
    pub(super) fn renderable(&self, actual: &str, at: Span) -> Result<()> {
        let item = actual.trim_end_matches('?').trim_end_matches("[]");
        if rule_id(item).is_some_and(|id| self.unexposed(id).is_some()) {
            return self.visible(item, at, &mut HashSet::new());
        }
        Ok(())
    }

    fn visible(&self, ty: &str, at: Span, seen: &mut HashSet<usize>) -> Result<()> {
        let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
        let ty = ty.trim_end_matches('?');
        if let Some(item) = ty.strip_suffix("[]") {
            return self.visible(item, at, seen);
        }
        let opaque = || {
            err(
                "KS_EXPOSE",
                at,
                "This result could hold an unexposed model. Declare the handler's result as a struct, a list<T> of one or a scalar",
            )
        };
        let Some(id) = rule_id(ty) else {
            return if scalar(ty) { Ok(()) } else { Err(opaque()) };
        };
        if !seen.insert(id) {
            return Ok(());
        }
        if let Some(name) = self.unexposed(id) {
            let mut diag = err(
                "KS_EXPOSE",
                at,
                "An unexposed model cannot be returned. Mark the model exposed, or return a struct with only its public fields",
            );
            diag["model"] = name.into();
            return Err(diag);
        }
        let rule = &self.cx.program.rules[id];
        match rule.base {
            "map" if !rule.fields.is_empty() => {}
            "list" | "tagged" => {}
            // A refinement or a string enum is its scalar base. Any other
            // kind of rule is refused until it is understood here.
            base if scalar(base) => return Ok(()),
            _ => return Err(opaque()),
        }
        for (field, kind) in &rule.fields {
            // A private value is sealed, so no output writes it.
            if rule.private(field) != Some(true) {
                self.visible(kind, at, seen)?;
            }
        }
        Ok(())
    }

    /// The name of the model behind `#id` when it is not exposed.
    fn unexposed(&self, id: usize) -> Option<&str> {
        let name = self.cx.declarations.get(id)?.name.as_str();
        let module =
            (0..self.cx.type_ids.len()).find(|&m| self.cx.type_ids[m].get(name) == Some(&id))?;
        let module = &self.cx.modules[module];
        let (alias, args) = header(module, name)?;
        let library = &self.cx.modules[*module.imports.get(alias)?];
        let exposed = args
            .iter()
            .skip(1)
            .any(|a| match (&a.label, &a.value.kind) {
                (Some(label), E::Bool(true)) => label == FLAG,
                (None, E::Name(word)) => word == FLAG,
                _ => false,
            });
        (opted_in(library) && !exposed).then_some(name)
    }
}
