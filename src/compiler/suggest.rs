//! Diagnostics for a call of a name that does not exist, with the closest one
//! that does. `suggestion` is what to write; `fix` replaces the error's span.
use super::literals::near_miss;
use super::*;

/// Names from other languages and what KScript calls them. A `.` marks a
/// property. Used only where the receiver has the replacement.
const WORDS: &[(&str, &str)] = &[
    ("add", "push"),
    ("append", "push"),
    ("bool", "toBool"),
    ("concat", "union"),
    ("count", ".length"),
    ("delete", "remove"),
    ("distinct", "unique"),
    ("float", "toNumber"),
    ("includes", "contains"),
    ("int", "toInt"),
    ("len", ".length"),
    ("length", ".length"),
    ("lowercase", "lower"),
    ("number", "toNumber"),
    ("parseInt", "toInt"),
    ("put", "set"),
    ("size", ".length"),
    ("sort", "sortBy"),
    ("str", "toString"),
    ("string", "toString"),
    ("strip", "trim"),
    ("substring", "slice"),
    ("toLowerCase", "lower"),
    ("toUpperCase", "upper"),
    ("unshift", "prepend"),
    ("uppercase", "upper"),
];

// Source is untrusted and a name can be long.
pub(super) const LONGEST: usize = 64;

fn word(name: &str, has: impl Fn(&str) -> bool) -> Option<&'static str> {
    let known = |(from, to): &&(&str, &str)| *from == name && has(to);
    WORDS.iter().find(known).map(|(_, to)| *to)
}

impl Compiler<'_, '_> {
    /// `value->name(..)` that only the library of the type has, called in a
    /// file that does not import it.
    #[inline(never)]
    pub(super) fn unimported_method(&self, t: &str, base: &str, name: &str) -> Result<()> {
        let library = rule_id(t).map(|id| self.cx.owner_of(id));
        let hook = |prefix| super::scoped::hook_name(prefix, name, self.at).ok();
        let Some(owner) = library.filter(|&owner| {
            owner != self.module
                && !self.cx.modules[self.module]
                    .imports
                    .values()
                    .any(|&i| i == owner)
                && !crate::domain::methods().any(|m| accepts_receiver(m.0, base) && m.1 == name)
                // Also a method that a block of the library writes, as a job its `handle`.
                && [Some(name.to_owned()), hook("required"), hook("optional")]
                    .iter()
                    .flatten()
                    .filter_map(|name| self.cx.names[owner].get(name.as_str()))
                    .any(|&id| {
                        let f = self.cx.functions[id - 1].1;
                        f.export && f.params.first().is_some_and(|p| p.name == "self")
                    })
        }) else {
            return Ok(());
        };
        let library = &self.cx.modules[owner];
        let file = library.path.file_name().and_then(|name| name.to_str());
        let from = library.package().or(file).unwrap_or_default();
        let shown = self.cx.spell_kind(t);
        let text = format!("{shown} gets {name} from {from}. Import it in this file too");
        let mut error = err("KS_METHOD", self.at, &text);
        error["method"] = json!(name);
        error["import"] = json!(from);
        Err(error)
    }

    /// `value->name(..)` where the type has no such built-in.
    pub(super) fn unknown_method(&self, call: &Expr, t: &str, base: &str) -> Value {
        let E::Method(target, name, args, at) = &call.kind else {
            return err("KS_METHOD", self.at, "Unknown method");
        };
        let mut place = (*at, *at + name.len());
        if name.len() > LONGEST {
            return err("KS_METHOD", place, "Unknown method");
        }
        let named = || crate::domain::methods().filter(|m| accepts_receiver(m.0, base));
        let shown = self.cx.spell_kind(t);
        if named().any(|m| m.1 == name) {
            let mut counts: Vec<_> = named().filter(|m| m.1 == name).map(|m| m.2).collect();
            maps::sort(&mut counts);
            let text = format!("Wrong argument count for {name} on {shown}");
            let mut error = err("KS_METHOD", place, &text);
            error["method"] = json!(name);
            error["arguments"] = json!(counts);
            return error;
        }
        let kind = receiver(base);
        let record = rule_id(t).map(|id| &self.cx.program.rules[id]);
        let has = |to: &str| match to.strip_prefix('.') {
            Some(field) => FIELDS.iter().any(|f| f.0 == kind && f.1 == field),
            None => named().any(|m| m.1 == to),
        };
        let property = format!(".{name}");
        let own = record.is_some_and(|rule| {
            !name.starts_with('#')
                && rule.fields.contains_key(name)
                && rule.private(name) != Some(true)
        });
        let better = if own || has(&property) {
            Some(property)
        } else {
            word(name, has).map(str::to_owned).or_else(|| {
                let near = |to: &&str| near_miss(name.as_bytes(), to.as_bytes());
                let own = rule_id(t)
                    .into_iter()
                    .flat_map(|id| self.cx.method_names(id));
                let found = named().map(|m| m.1).find(near);
                found
                    .or_else(|| own.into_iter().find(near))
                    .map(str::to_owned)
            })
        };
        let mut text = format!("{shown} has no method {name}");
        let Some(better) = better else {
            let mut error = err("KS_METHOD", place, &text);
            error["method"] = json!(name);
            return error;
        };
        let field = better.starts_with('.');
        let suggestion = if field {
            better.clone()
        } else {
            format!("->{better}")
        };
        text = format!("{text}. Use {suggestion}");
        // A property replaces the arrow and the brackets too. Parentheses or
        // a line break before the arrow leave the edit to the reader.
        let exact = !field || args.is_empty() && target.end + 2 == *at;
        if field && exact {
            place = (target.end, call.end);
        }
        let mut error = err("KS_METHOD", place, &text);
        error["method"] = json!(name);
        error["suggestion"] = json!(suggestion);
        if exact {
            error["fix"] = json!(better);
        }
        error
    }

    /// `name(..)` or `alias.name(..)` where the module has no such function.
    pub(super) fn unknown_call(
        &self,
        owner: usize,
        target: &Expr,
        name: &str,
        args: &[Arg],
    ) -> Value {
        if name.len() > LONGEST {
            return err("KS_CALL", span(target), "Unknown function");
        }
        let plain = matches!(target.kind, E::Name(_));
        let mut text = format!("Unknown function {name}");
        // Offer only what this file may call.
        let near = self.cx.names[owner]
            .iter()
            .filter(|(to, id)| {
                !to.contains(['.', '#', '@'])
                    && (owner == self.module || self.cx.functions[**id - 1].1.export)
                    && near_miss(name.as_bytes(), to.as_bytes())
            })
            .map(|(to, _)| *to)
            .min();
        if let Some(near) = near {
            text = format!("{text}. Did you mean {near}?");
            let mut error = err("KS_CALL", span(target), &text);
            error["function"] = json!(name);
            error["suggestion"] = json!(near);
            if plain {
                error["fix"] = json!(near);
            }
            return error;
        }
        let method = |to: &str| crate::domain::methods().any(|m| m.1 == to);
        let better = word(name, |to| to.starts_with('.') || method(to))
            .or_else(|| crate::domain::methods().map(|m| m.1).find(|m| *m == name));
        let mut error = match (better.filter(|_| plain), args) {
            (Some(better), [first, rest @ ..]) if first.label.is_none() => {
                let call = if better.starts_with('.') {
                    better.to_owned()
                } else if rest.is_empty() {
                    format!("->{better}()")
                } else {
                    format!("->{better}(..)")
                };
                text = format!("{text}. Use value{call}");
                // Only a plain name or path can be written back exactly.
                let fix = dotted(&first.value)
                    .filter(|_| rest.is_empty())
                    .filter(|_| {
                        better.starts_with('.')
                            || crate::domain::methods().any(|m| m.1 == better && m.2 == 0)
                    })
                    .map(|value| format!("{value}{call}"));
                let at = if fix.is_some() { self.at } else { span(target) };
                let mut error = err("KS_CALL", at, &text);
                error["suggestion"] = json!(call);
                if let Some(fix) = fix {
                    error["fix"] = json!(fix);
                }
                error
            }
            _ => err("KS_CALL", span(target), &text),
        };
        error["function"] = json!(name);
        error
    }
}
