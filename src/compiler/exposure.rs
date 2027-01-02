//! Step 19: a model is returned only when its declaration is `exposed`.
//! A block library that declares record types opts in with an
//! `exposed: bool` parameter on `block`. In a program that holds one, a route
//! handler's result must then be a type whose whole shape the compiler knows,
//! so no unexposed model can travel in it. Everything else is refused, except
//! a field of an exposed model that holds an unexposed one: that field is left
//! out of the result, and `check` and the editor say so.
use super::*;
use crate::syntax::Child;

const FLAG: &str = "exposed";

/// `Model.field` and the unexposed model it holds, by rule and field.
type Skipped = maps::BTreeMap<(usize, String), (String, String)>;

/// The declared type a field, a list or a nullable one holds.
fn held(ty: &str) -> Option<usize> {
    let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
    rule_id(innermost(ty))
}

/// The same type, naming the copy of a rule that has one. A list of lists has
/// no element rule, so it cannot lose a field.
fn renamed(ty: &str, copies: &maps::BTreeMap<usize, usize>, at: Span) -> Result<String> {
    let Some((id, copy)) = held(ty).and_then(|id| Some((id, copies.get(&id)?))) else {
        return Ok(ty.into());
    };
    if ty.contains("[][]") {
        return Err(unseen(at));
    }
    Ok(ty.replacen(&format!("#{id}"), &format!("#{copy}"), 1))
}

fn unseen(at: Span) -> Value {
    err(
        "KS_EXPOSE",
        at,
        text!(
            "This result could hold an unexposed model. Declare the handler's result as a struct, a list<T> of one or a scalar"
        ),
    )
}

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

/// The block that declared the record type `name`: its library, header and
/// fields.
pub(super) fn declared<'a>(
    module: &'a Module,
    name: &str,
) -> Option<(&'a str, &'a [Arg], &'a [Child])> {
    declared_in(&module.stmts, name)
}

pub(super) fn declared_in<'a>(
    stmts: &'a [Stmt],
    name: &str,
) -> Option<(&'a str, &'a [Arg], &'a [Child])> {
    stmts.iter().find_map(|stmt| {
        let value = match &stmt.kind {
            S::Bind {
                name: n,
                value,
                mode,
                ..
            } if mode == "let" && n == name => value,
            // Also the private factory of a block that binds no value.
            S::Fn(f) if f.name == name && f.params.is_empty() => match f.body.as_slice() {
                [
                    Stmt {
                        kind: S::Return(Some(value)),
                        ..
                    },
                ] => value,
                _ => return None,
            },
            _ => return None,
        };
        let E::Scope(target, args, children) = &value.kind else {
            return None;
        };
        let E::Name(alias) = &target.kind else {
            return None;
        };
        (args.first().and_then(Arg::implicit_name) == Some(name)).then_some((
            alias.as_str(),
            args.as_slice(),
            children.as_slice(),
        ))
    })
}

/// The library module whose block declared the record type `name`.
pub(crate) fn library(module: &Module, name: &str) -> Option<usize> {
    module.imports.get(declared(module, name)?.0).copied()
}

/// The written field `field` of the model `name`.
pub(super) fn field_child<'a>(module: &'a Module, name: &str, field: &str) -> Option<&'a Child> {
    let (_, _, children) = declared(module, name)?;
    children
        .iter()
        .find(|c| c.property.is_some() && c.name == field)
}

/// The field a model declares with the library's own `Id`: its key. A field
/// written `Cat.Id` holds another row's.
/// The key field of a model's record, and which of `KEY_TYPES` it is written
/// with.
pub(super) fn written_key<'a>(
    module: &'a Module,
    record: &Refinement,
) -> Option<(&'a str, &'static str)> {
    let (alias, _, children) = declared(module, &record.name)?;
    let own = |field: &str| {
        let is_own = |ty: &str| ty.strip_prefix(record.name.as_str()) == Some(".Id");
        record
            .members
            .iter()
            .any(|(n, ty)| n == field && is_own(ty))
    };
    children.iter().find_map(|child| {
        let (_, ty) = child.property.as_ref()?;
        let qualified = ty
            .strip_prefix(alias)
            .and_then(|rest| rest.strip_prefix('.'));
        let word = crate::modules::KEY_TYPES
            .into_iter()
            .find(|&word| qualified == Some(word) || ty == word)?;
        own(&child.name).then_some((child.name.as_str(), word))
    })
}

pub(super) fn key_field<'a>(module: &'a Module, record: &Refinement) -> Option<&'a str> {
    written_key(module, record).map(|(field, _)| field)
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
                    return Err(err(
                        "KS_CONST",
                        at,
                        text!("exposed is written as true or false"),
                    ));
                }
                (None, E::Name(name))
                    if name == FLAG
                        && (self.find(FLAG).is_ok()
                            || self.cx.constants[self.module].contains_key(FLAG)) =>
                {
                    return Err(err(
                        "KS_ARGUMENT",
                        at,
                        text!("A local shadows this flag. Write exposed: true or exposed: false"),
                    ));
                }
                _ => {}
            }
        }
        self.composes_exposed(args)
    }

    /// `with [Secret]` copies the fields of `Secret`, so an exposed model may
    /// compose only exposed ones, however far down.
    fn composes_exposed(&self, args: &[Arg]) -> Result<()> {
        let Some(first) = args.first() else {
            return Ok(());
        };
        let at = (first.start, first.end);
        let types = &self.cx.type_ids[self.module];
        let Some(&id) = first.implicit_name().and_then(|name| types.get(name)) else {
            return Ok(());
        };
        if !self
            .cx
            .model_exposed(id)
            .is_some_and(|(_, exposed)| exposed)
        {
            return Ok(());
        }
        for part in self.cx.traits(id, at)? {
            if let Some(name) = self.cx.unexposed(part) {
                let mut diag = err(
                    "KS_EXPOSE",
                    at,
                    text!(
                        "An exposed model cannot take its fields from an unexposed one. Mark that model exposed, or write the public fields here"
                    ),
                );
                diag["model"] = name.into();
                return Err(diag);
            }
        }
        Ok(())
    }

    /// Refuse a handler result that is, or could hold, an unexposed model,
    /// and drop the fields of exposed models that hold one from the value on
    /// the stack. `response` is the type of the block's `handle` value.
    pub(super) fn returnable(&mut self, actual: &str, response: &str, at: Span) -> Result<()> {
        // The library's own response record is a reply, not app data: its
        // header map is part of that protocol.
        let reply = rule_id(response).is_some() && actual.trim_end_matches('?') == response;
        if reply || !self.cx.modules.iter().any(opted_in) {
            return Ok(());
        }
        let mut skipped = Skipped::new();
        let mut seen = HashSet::new();
        self.cx.visible(actual, at, &mut seen, &mut skipped)?;
        if skipped.is_empty() {
            return Ok(());
        }
        self.project(actual, at, &seen, &skipped)?;
        let names = |n: fn(&(String, String)) -> &str| {
            let mut found: Vec<_> = skipped.values().map(n).collect();
            maps::sort(&mut found);
            found.dedup();
            found.join(", ")
        };
        let (fields, models) = (names(|s| &s.0), names(|s| &s.1));
        let mut note = err(
            "KS_SKIPPED",
            at,
            &format!("Left out of the response: {fields}. Not exposed: {models}"),
        );
        note["severity"] = "warning".into();
        note["file"] = json!(self.cx.modules[self.module].path.to_string_lossy());
        if !self.cx.notes.contains(&note) {
            self.cx.notes.push(note);
        }
        Ok(())
    }

    /// A view's own markup is not checked, but a model posing as a view (a
    /// program's own `declare` returning one) is still not a view.
    pub(super) fn renderable(&self, actual: &str, at: Span) -> Result<()> {
        let item = innermost(actual);
        if rule_id(item).is_some_and(|id| self.cx.unexposed(id).is_some()) {
            return self
                .cx
                .visible(item, at, &mut HashSet::new(), &mut Skipped::new());
        }
        Ok(())
    }

    /// Check the value on the stack against a copy of its type without the
    /// skipped fields. A checked record keeps only its declared fields.
    fn project(
        &mut self,
        ty: &str,
        at: Span,
        seen: &HashSet<usize>,
        skipped: &Skipped,
    ) -> Result<()> {
        // Every type that loses a field, or holds one that does, is copied.
        let mut copies = ordered(skipped.keys().map(|(id, _)| (*id, 0)));
        let kept = |id: usize, field: &String| !skipped.contains_key(&(id, field.clone()));
        loop {
            let more: Vec<usize> = seen
                .iter()
                .copied()
                .filter(|id| !copies.contains_key(id))
                .filter(|&id| {
                    let rule = &self.cx.program.rules[id];
                    rule.fields.iter().any(|(field, kind)| {
                        rule.private(field) != Some(true)
                            && held(kind).is_some_and(|inner| copies.contains_key(&inner))
                    })
                })
                .collect();
            if more.is_empty() {
                break;
            }
            copies.extend(more.into_iter().map(|id| (id, 0)));
        }
        for (&id, copy) in &mut copies {
            // A tagged value is known by its own type, so it loses nothing.
            if self.cx.program.rules[id].base != "map" {
                return Err(unseen(at));
            }
            *copy = self.cx.program.rules.len();
            self.cx.program.rules.push(instances::placeholder());
        }
        for (&id, &copy) in &copies {
            let mut rule = self.cx.program.rules[id].clone();
            rule.fields.retain(|field, _| kept(id, field));
            rule.optional.retain(|field| kept(id, field));
            let private: Vec<_> = rule
                .fields
                .keys()
                .filter(|field| rule.private(field) == Some(true))
                .cloned()
                .collect();
            for (field, kind) in &mut rule.fields {
                if !private.contains(field) {
                    *kind = renamed(kind, &copies, at)?;
                }
            }
            self.cx.send_without_relations(id, &mut rule);
            self.cx.program.rules[copy] = rule;
        }
        let kind = renamed(ty, &copies, at)?;
        let plain = kind.trim_end_matches('?');
        let id = match (rule_id(plain), plain.strip_suffix("[]")) {
            (Some(id), _) => id,
            (None, Some(item)) if rule_id(item).is_some() => {
                let mut rule = instances::placeholder();
                rule.base = "list";
                rule.fields.insert("#item".into(), item.into());
                self.cx.program.rules.push(rule);
                self.cx.program.rules.len() - 1
            }
            (None, _) if entry(plain).is_some() => {
                self.cx.container_rule(plain).ok_or_else(|| unseen(at))?
            }
            _ => return Err(unseen(at)),
        };
        let pc = self.emit(Op::Refine(id, ty.ends_with('?'), false));
        self.spans[pc] = at;
        Ok(())
    }
}

impl Context<'_> {
    /// Refuse the type of an error field that is sent to visitors and could
    /// hold more than was declared.
    pub(super) fn sendable(&self, ty: &str, at: Span) -> Result<()> {
        let mut skipped = Skipped::new();
        let seen = self.visible(ty, at, &mut HashSet::new(), &mut skipped);
        match seen.is_ok() && skipped.is_empty() {
            true => Ok(()),
            false => Err(err(
                "KS_EXPOSE",
                at,
                text!(
                    "An exposed error sends this field. Give it a type that says all it can hold, or leave out exposed"
                ),
            )),
        }
    }

    /// `skipped` receives each field of an exposed model to leave out, by the
    /// model's rule and the field, with both names.
    fn visible(
        &self,
        ty: &str,
        at: Span,
        seen: &mut HashSet<usize>,
        skipped: &mut Skipped,
    ) -> Result<()> {
        let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
        let ty = ty.trim_end_matches('?');
        if let Some(item) = within(ty) {
            return self.visible(item, at, seen, skipped);
        }
        let Some(id) = rule_id(ty) else {
            return if scalar(ty) { Ok(()) } else { Err(unseen(at)) };
        };
        if !seen.insert(id) {
            return Ok(());
        }
        if let Some(name) = self.unexposed(id) {
            let mut diag = err(
                "KS_EXPOSE",
                at,
                text!(
                    "An unexposed model cannot be returned. Mark the model exposed, or return a struct with only its public fields"
                ),
            );
            diag["model"] = name.into();
            return Err(diag);
        }
        let rule = &self.program.rules[id];
        match rule.base {
            "map" if !rule.fields.is_empty() => {}
            "list" | "tagged" | UNION => {}
            // A refinement or a string enum is its scalar base. Any other
            // kind of rule is refused until it is understood here.
            base if scalar(base) => return Ok(()),
            _ => return Err(unseen(at)),
        }
        let model = self.model_exposed(id).map(|(name, _)| name);
        for (field, kind) in &rule.fields {
            // A private value is sealed, so no output writes it.
            if rule.private(field) == Some(true) {
                continue;
            }
            if let Some(model) = model
                && let Some(inner) = self.holds_unexposed(kind, &mut HashSet::new())
            {
                let names = (format!("{model}.{field}"), inner.to_owned());
                skipped.insert((id, field.clone()), names);
                continue;
            }
            self.visible(kind, at, seen, skipped)?;
        }
        Ok(())
    }

    /// The unexposed model a type holds, without looking inside an exposed
    /// one: that model leaves out its own fields.
    fn holds_unexposed(&self, ty: &str, seen: &mut HashSet<usize>) -> Option<&str> {
        let id = held(ty)?;
        if !seen.insert(id) {
            return None;
        }
        match self.model_exposed(id) {
            Some((name, exposed)) => (!exposed).then_some(name),
            None => {
                let rule = &self.program.rules[id];
                rule.fields
                    .iter()
                    .filter(|(field, _)| rule.private(field) != Some(true))
                    .find_map(|(_, kind)| self.holds_unexposed(kind, seen))
            }
        }
    }

    /// The name of the model behind `#id` when it is not exposed.
    fn unexposed(&self, id: usize) -> Option<&str> {
        self.model_exposed(id)
            .and_then(|(name, exposed)| (!exposed).then_some(name))
    }

    /// The model behind `#id` of a library that opted in, and its mark.
    #[cfg(feature = "host")]
    pub(super) fn is_model(&self, id: usize) -> bool {
        self.model_exposed(id).is_some()
    }

    fn model_exposed(&self, id: usize) -> Option<(&str, bool)> {
        let name = self.declarations.get(id)?.name.as_str();
        let module = (0..self.type_ids.len()).find(|&m| self.type_ids[m].get(name) == Some(&id))?;
        let module = &self.modules[module];
        let (alias, args, _) = declared(module, name)?;
        let library = &self.modules[*module.imports.get(alias)?];
        let exposed = args
            .iter()
            .skip(1)
            .any(|a| match (&a.label, &a.value.kind) {
                (Some(label), E::Bool(true)) => label == FLAG,
                (None, E::Name(word)) => word == FLAG,
                _ => false,
            });
        opted_in(library).then_some((name, exposed))
    }
}
