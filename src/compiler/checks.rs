//! `tidy:` and `check:` on a type: the functions that typed input runs. The
//! compiler writes a function of its own that calls each, so that names,
//! arguments and the result are resolved as anywhere else, and then proves that
//! it needs no host.
use super::*;
use crate::syntax::Param;

pub(super) const CONSTANT: &str =
    "A constant cannot have a type with a tidy or check: no code runs while building. Use let";
#[cfg(feature = "host")]
const HOST: &str = "A tidy or check cannot use the host, so no file, network, service, setting, time or random numbers";
const OUTPUT: &str = "A tidy or check cannot write output";
const SLOT: &str = "A tidy or check cannot use an add-on's slot";
const NESTED: &str = "A tidy or check cannot use a type that has a tidy or check";

/// The rule that a kind such as `hidden #3?` or `#3[]` names.
fn named_rule(kind: &str) -> Option<usize> {
    let id = &kind[kind.find('#')? + 1..];
    let end = id.find(|c: char| !c.is_ascii_digit()).unwrap_or(id.len());
    id[..end].parse().ok()
}

/// What `tidy:` or `check:` names, as written.
pub(super) fn written(named: &Expr) -> String {
    match &named.kind {
        E::Name(name) => name.clone(),
        E::Property(base, name, ..) => format!("{}.{name}", written(base)),
        _ => String::new(),
    }
}

/// The function that the type names for `tidy:` or for `check:`.
fn named_by(decl: &Refinement, tidy: bool) -> Option<&Expr> {
    if tidy {
        decl.tidy.as_deref()
    } else {
        decl.check.as_deref()
    }
}

/// `fn #check(#value: base): bool { return named(#value) }`, and for `tidy:`
/// the same with `base` as the result.
fn caller(base: &str, result: &str, named: &Expr) -> Function {
    let (start, end) = (named.start, named.end);
    Function {
        builder: None,
        generic: None,
        name: "#check".into(),
        export: false,
        params: vec![Param {
            name: "#value".into(),
            ty: base.to_owned(),
            optional: false,
            default: None,
            group: None,
            written: false,
            start,
            end,
        }],
        result: Some(result.to_owned()),
        body: caller_body("#value", named),
    }
}

/// `return named(parameter)`
fn caller_body(parameter: &str, named: &Expr) -> Vec<Stmt> {
    let (start, end) = (named.start, named.end);
    let at = |kind| Expr { start, end, kind };
    let value = vec![Arg {
        label: None,
        value: at(E::Name(parameter.into())),
        start,
        end,
    }];
    let call = E::Call(Box::new(named.clone()), value);
    vec![Stmt {
        kind: S::Return(Some(at(call))),
        start,
        end,
    }]
}

impl Context<'_> {
    /// Each function of a rule: the rule, whether it tidies, the file that
    /// declares the type and the caller.
    pub(super) fn check_functions(&self) -> Vec<(usize, bool, usize, Function)> {
        let mut made = vec![];
        for (id, rule) in self.program.rules.iter().enumerate() {
            for hook in &rule.hooks {
                let Some(&decl) = self.declarations.get(id) else {
                    continue;
                };
                if hook.reads.is_some() {
                    if let Some(reader) = &decl.reader {
                        let mut call = caller("string", &decl.name, &reader.function);
                        call.params[0].name = "#json".into();
                        call.body = caller_body("#json", &reader.function);
                        made.push((id, hook.tidy, self.owner_of(id), call));
                    }
                    continue;
                }
                let Some(named) = named_by(decl, hook.tidy) else {
                    continue;
                };
                let result = if hook.tidy { &decl.base } else { "bool" };
                let caller = caller(&decl.base, result, named);
                made.push((id, hook.tidy, self.owner_of(id), caller));
            }
        }
        made
    }

    /// Whether a value of this type runs code, its own or that of a part.
    pub(super) fn runs_code(&self, id: usize) -> bool {
        self.reaches(id, |hook| hook.reads.is_none())
    }

    /// Whether a value of this type is changed by a `tidy:` as it is checked.
    pub(super) fn kind_tidies(&self, kind: &str) -> bool {
        named_rule(kind).is_some_and(|id| self.reaches(id, |hook| hook.tidy))
    }

    fn reaches(&self, id: usize, found: fn(&crate::refinement::Hook) -> bool) -> bool {
        let rules = &self.program.rules;
        let mut seen = vec![id];
        let mut at = 0;
        while let Some(&id) = seen.get(at) {
            at += 1;
            let Some(rule) = rules.get(id) else {
                continue;
            };
            if rule.hooks.iter().any(found) {
                return true;
            }
            for next in rule.fields.values().filter_map(|kind| named_rule(kind)) {
                if !seen.contains(&next) {
                    seen.push(next);
                }
            }
        }
        false
    }

    /// The same for a kind as the compiler writes it.
    pub(super) fn kind_runs_code(&self, kind: &str) -> bool {
        named_rule(kind).is_some_and(|id| self.runs_code(id))
    }

    /// Whether the check of this rule gives data to a reader: of the struct
    /// itself, or of the items of a list or a map of it. The copy that checks
    /// a struct which the program writes does not.
    fn reads_data(&self, id: usize, depth: u8) -> bool {
        let Some(rule) = self.program.rules.get(id) else {
            return false;
        };
        if rule
            .hooks
            .iter()
            .any(|hook| hook.reads.is_some() && !hook.tidy)
        {
            return true;
        }
        let item = rule.fields.get("#item").and_then(|kind| named_rule(kind));
        depth < 8 && item.is_some_and(|item| self.reads_data(item, depth + 1))
    }

    /// Whether data becomes a value of this kind by running code.
    fn kind_converts_by_code(&self, kind: &str) -> bool {
        named_rule(kind).is_some_and(|id| self.reaches(id, |_| true))
    }

    /// Looks at every body that a check can reach, also those of the function
    /// values and methods that it makes, whether or not it calls them.
    pub(super) fn check_checks(&self) -> Result<()> {
        let bodies: Vec<&Body> = self
            .program
            .bodies
            .iter()
            .chain(self.deferred.iter().map(|d| &d.body))
            .collect();
        let rules = self.program.rules.iter().enumerate();
        for (id, hook) in rules.flat_map(|(id, rule)| rule.hooks.iter().map(move |h| (id, h))) {
            let mut seen = vec![false; bodies.len()];
            let mut pending = vec![hook.body];
            while let Some(body) = pending.pop() {
                if seen.get(body) == Some(&true) {
                    continue;
                }
                let (Some(seen), Some(body)) = (seen.get_mut(body), bodies.get(body)) else {
                    return Err(self.check_error(
                        id,
                        hook,
                        text!("A tidy or check could not be followed"),
                    ));
                };
                *seen = true;
                // A list or a map that the program writes holds items that
                // are checked each on its own.
                let mut literal = false;
                for &op in &body.ops {
                    let written = literal;
                    literal = matches!(op, Op::List(_) | Op::Map(_) | Op::MapAs(..));
                    crate::vm::named(op, |next| pending.push(next));
                    let strings = &self.program.strings;
                    let message = match op {
                        #[cfg(feature = "host")]
                        Op::Host(_) => HOST,
                        Op::Echo => OUTPUT,
                        Op::Method(k, _) if strings[k as usize].starts_with("#slot") => SLOT,
                        Op::Refine(k, ..)
                            if self.runs_code(k) || !written && self.reads_data(k, 0) =>
                        {
                            NESTED
                        }
                        // A conversion from data may call a reader too.
                        Op::Cast(k) | Op::Boundary(k) | Op::Parse(k)
                            if self.kind_converts_by_code(&strings[k]) =>
                        {
                            NESTED
                        }
                        _ => continue,
                    };
                    let message = match hook.reads {
                        Some(_) => "The function that json reads with uses its argument alone",
                        None => message,
                    };
                    return Err(self.check_error(id, hook, message));
                }
            }
        }
        Ok(())
    }

    /// At the `tidy:` or `check:` of the type, in the file that declares it.
    fn check_error(&self, id: usize, hook: &crate::refinement::Hook, message: &str) -> Value {
        let named = self.declarations.get(id).and_then(|d| match hook.reads {
            Some(_) => d.reader.as_ref().map(|reader| &reader.function),
            None => named_by(d, hook.tidy),
        });
        let Some(named) = named else {
            return err("KS_CHECK", (0, 0), message);
        };
        let error = err("KS_CHECK", span(named), message);
        in_module(&self.modules[self.owner_of(id)], error)
    }
}
