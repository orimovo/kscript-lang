//! Diagnostics for a call of a name that does not exist, with the closest one
//! that does. `suggestion` is what to write; `fix` replaces the error's span.
use super::literals::near_miss;
use super::*;
use crate::values::{Method, table};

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
    ("isMatch", "matches"),
    ("json", "toJson"),
    ("len", ".length"),
    ("length", ".length"),
    ("lowercase", "lower"),
    ("match", "find"),
    ("matchAll", "findAll"),
    ("match_all", "findAll"),
    ("number", "toNumber"),
    ("parseInt", "toInt"),
    ("put", "set"),
    ("replaceAll", "replace"),
    ("search", "find"),
    ("size", ".length"),
    ("sort", "sortBy"),
    ("str", "toString"),
    ("string", "toString"),
    ("strip", "trim"),
    ("substring", "slice"),
    ("test", "matches"),
    ("toLowerCase", "lower"),
    ("titleCase", "title"),
    ("title_case", "title"),
    ("toTitleCase", "title"),
    ("toUpperCase", "upper"),
    ("ucwords", "title"),
    ("unshift", "prepend"),
    ("uppercase", "upper"),
];

table!(
    PACKED = &{
        let mut rows = [("", "", 0, ""); WORDS.len()];
        let mut i = 0;
        while i < rows.len() {
            rows[i] = (WORDS[i].0, "", 0, WORDS[i].1);
            i += 1;
        }
        rows
    }
);

/// Those of `WORDS` that mean just the same, so that a tool can write them.
const SAME: &[&str] = &[
    "append",
    "count",
    "includes",
    "len",
    "length",
    "lowercase",
    "size",
    "str",
    "string",
    "strip",
    "toLowerCase",
    "toUpperCase",
    "uppercase",
];

// Source is untrusted and a name can be long.
pub(super) const LONGEST: usize = 64;

fn word(name: &str, has: impl Fn(&str) -> bool) -> Option<&'static str> {
    let known = |(from, _, _, to): &Method| *from == name && has(to);
    PACKED.iter().find(known).map(|(_, _, _, to)| to)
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

    /// A method of an imported library, on a value of no written type. Nothing
    /// finds it at run time, so say here what to write.
    pub(super) fn untyped_library_method(&self, base: &str, name: &str) -> Result<()> {
        if receiver(base) != "any" || crate::domain::methods().any(|m| m.1 == name) {
            return Ok(());
        }
        let module = &self.cx.modules[self.module];
        let found = module.imports.iter().find_map(|(alias, &owner)| {
            if !module.exposes(alias, name) {
                return None;
            }
            let id = *self.cx.names[owner].get(name)?;
            let f = self.cx.functions[id - 1].1;
            let first = f.params.first().filter(|p| p.name == "self")?;
            (f.export && first.ty != "any").then_some((alias, first.ty.clone()))
        });
        let Some((alias, takes)) = found else {
            return Ok(());
        };
        let how = match crate::syntax::is_hidden_alias(alias) {
            true => String::new(),
            false => format!(", or call {alias}.{name}(value)"),
        };
        let text = format!("{name} is a method of {takes}. Give the value that type{how}");
        let mut error = err("KS_METHOD", self.at, &text);
        error["method"] = json!(name);
        Err(error)
    }

    /// A name that is none of a short list, with the near one when there is one.
    #[cold]
    pub(super) fn not_among<'a>(
        code: &str,
        text: &str,
        (name, at): (&str, (usize, usize)),
        among: impl Iterator<Item = &'a str>,
    ) -> Value {
        let near = |known: &&str| near_miss(name.as_bytes(), known.as_bytes());
        let Some(near) = among.filter(|_| name.len() <= LONGEST).find(near) else {
            return err(code, at, text);
        };
        let mut error = err(code, at, &format!("{text}. Did you mean {near}?"));
        // The place of the mistake can be wider than the name that is wrong.
        error["replace"] = json!([at.0, at.0 + name.len()]);
        error["fix"] = json!(near);
        error
    }

    /// `alias.name(..)` in a file without that import.
    #[cold]
    pub(super) fn unknown_alias(
        &self,
        receiver: &Expr,
        (alias, name): (&str, &str),
        call: (usize, usize),
    ) -> Value {
        if alias == "console" && matches!(name, "log" | "info" | "warn" | "error" | "debug") {
            let mut error = err("KS_IMPORT", call, text!("Write echo to print a value"));
            error["fix"] = json!("echo");
            return error;
        }
        err("KS_IMPORT", span(receiver), text!("Unknown import alias"))
    }

    #[cold]
    pub(super) fn unknown_name(&self, name: &str) -> Value {
        let text = format!("Unknown name {name}");
        let near = |known: &&String| {
            !known.contains(['#', '@', '.']) && near_miss(name.as_bytes(), known.as_bytes())
        };
        let known = self.scopes.iter().flat_map(|scope| scope.keys());
        let near = known.filter(near).min().filter(|_| name.len() <= LONGEST);
        if let Some(error) = self.constant_name(name) {
            return error;
        }
        if let Some(error) = self.out_of_reach(name) {
            return error;
        }
        let Some(near) = near else {
            if matches!(name, "nil" | "None" | "undefined") {
                return self.foreign("KS_NAME", &format!("{text}. Write null"), "null", name);
            }
            return err("KS_NAME", self.at, &text);
        };
        let text = format!("{text}. Did you mean {near}?");
        let mut error = err("KS_NAME", self.at, &text);
        // The place can be the statement around the name.
        if self.at.1 - self.at.0 == name.len() {
            error["fix"] = json!(near);
        }
        error
    }

    /// A constant that a function tries to change, or one that is named
    /// above the line that declares it.
    fn constant_name(&self, name: &str) -> Option<Value> {
        if self.cx.hoisted.contains_key(&(self.module, name)) && self.function.is_some() {
            let text = format!("{name} is a constant and cannot be changed");
            return Some(err("KS_IMMUTABLE", self.at, &text));
        }
        let below = self.cx.modules[self.module].stmts.iter().any(|s| {
            s.start > self.at.0
                && matches!(&s.kind, S::Bind { name: n, .. } | S::Constant { name: n, .. } if n == name)
        });
        (self.function.is_none() && below).then(|| {
            let text = format!("{name} is declared below; move it above this line");
            err("KS_NAME", self.at, &text)
        })
    }

    /// The first name in the value of a `const` that a later line declares.
    pub(super) fn named_below(&mut self, value: &Expr) -> Option<Value> {
        let mut found = None;
        crate::naming::expr(value, &mut |item| {
            if let crate::naming::Item::Expr(e) = item
                && let E::Name(name) = &e.kind
                && found.is_none()
                && !self.scopes.iter().any(|s| s.contains_key(name))
            {
                found = Some((name.clone(), span(e)));
            }
        });
        let (name, at) = found?;
        self.at = at;
        self.constant_name(&name)
    }

    /// A name of the script body that a function reads. It says why not, and
    /// where the name is made.
    fn out_of_reach(&self, name: &str) -> Option<Value> {
        self.function?;
        let stmts = &self.cx.modules[self.module].stmts;
        let (declared, constant) = stmts.iter().find_map(|stmt| match &stmt.kind {
            S::Bind {
                mode,
                name: bound,
                value,
                ..
            } if bound == name => {
                // A `const` points at its value, the part to change.
                let constant = (mode == "const").then_some((value.start, value.end));
                Some(((stmt.start, stmt.end), constant))
            }
            _ => None,
        })?;
        let text = format!(
            "{name} is a value of the script body, which a function cannot see, because it is \
             made when the script runs. Pass it as a parameter, or make it a constant made of \
             constants"
        );
        let mut error = err("KS_NAME", self.at, &text);
        let (start, end) = constant.unwrap_or(declared);
        error["related"] = json!({"start": start, "end": end});
        Some(error)
    }

    /// A word of another language, with the edit when its place is known.
    fn foreign(&self, code: &str, text: &str, ours: &str, written: &str) -> Value {
        let mut error = err(code, self.at, text);
        // The place can be the statement around the name.
        if self.at.1 - self.at.0 == written.len() {
            error["fix"] = json!(ours);
        }
        error
    }

    /// A function of this file takes a list of one type as `self`, and the
    /// receiver is a `var` with no written type.
    pub(super) fn unwritten_list(&self, base: &str, name: &str, at: Span) -> Option<Value> {
        let var = self.on_var.as_deref().filter(|_| base == "list")?;
        let id = *self.cx.names[self.module].get(name)?;
        let first = self.cx.functions[id - 1].1.params.first()?;
        let item = first.ty.strip_suffix("[]")?;
        (first.name == "self" && item != "any").then(|| {
            let shown = self.cx.spell_kind(&first.ty);
            let text = format!(
                "{var} has no written item type, and {name} takes {shown}. If that is what it holds, write `var {var}: {shown} = ..`"
            );
            err("KS_TYPE", at, &text)
        })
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
        if base == "regex"
            && let Some(text) = self.on_pattern(target, name, args)
        {
            return err("KS_METHOD", place, &text);
        }
        if named().any(|m| m.1 == name) {
            let mut counts: Vec<_> = named().filter(|m| m.1 == name).map(|m| m.2).collect();
            maps::sort(&mut counts);
            let text = match name == "sum" && receiver(base) == "list" {
                true => text!("sum takes no key: write list->map(.field)->sum()").to_owned(),
                false => format!("Wrong argument count for {name} on {shown}"),
            };
            let mut error = err("KS_METHOD", place, &text);
            error["method"] = json!(name);
            error["arguments"] = json!(counts);
            return error;
        }
        let kind = receiver(base);
        let record = rule_id(t).map(|id| &self.cx.program.rules[id]);
        let has = |to: &str| match to.strip_prefix('.') {
            Some(field) => fields().any(|f| f.0 == kind && f.1 == field),
            None => named().any(|m| m.1 == to),
        };
        let property = format!(".{name}");
        let own = record.is_some_and(|rule| {
            !name.starts_with('#')
                && rule.fields.contains_key(name)
                && rule.private(name) != Some(true)
        });
        // `json` of a text reads it, and of any other value writes it.
        let parses = name == "json" && kind == "string" && has("parseJson");
        let better = if parses {
            Some("parseJson".to_owned())
        } else if own || has(&property) {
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
        if let Some(error) = self.unwritten_list(base, name, place) {
            return error;
        }
        let mut text = format!("{shown} has no method {name}");
        // Writing CSV is a method of a library, so no name alone says it.
        if better.is_none() && matches!(name.as_str(), "to_csv" | "toCsv" | "toCSV") {
            text += text!(". Use encode of kscript/convert with to: Format.csv");
        }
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
            let takes = || named().any(|m| m.1 == better && m.2 == args.len());
            let same = SAME.contains(&name.as_str()) && (field || takes());
            // A comment between the brackets would go with them.
            let source = &self.cx.modules[self.module].source;
            let empty = || {
                let brackets = source.get(*at + name.len()..call.end);
                brackets.is_some_and(|text| text.split_whitespace().collect::<String>() == "()")
            };
            error["certain"] = json!((own || same) && (!field || empty()));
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
        let mut error = self.no_function(owner, target, name, args);
        // Of `alias.name`, it is the member that has to change.
        if !matches!(target.kind, E::Name(_)) {
            error["named"] = json!(name);
        }
        error
    }

    fn no_function(&self, owner: usize, target: &Expr, name: &str, args: &[Arg]) -> Value {
        if name.len() > LONGEST {
            return err("KS_CALL", span(target), text!("Unknown function"));
        }
        let plain = matches!(target.kind, E::Name(_));
        // An adapter of another release is refused here, in a file that the
        // reader did not write.
        #[cfg(feature = "host")]
        if plain
            && name.starts_with("host")
            && let Some(package) = self.cx.modules[self.module].unreviewed()
        {
            let text = format!("This compiler has not reviewed this copy of {package}");
            let mut error = err("KS_CALL", span(target), &text);
            error["function"] = json!(name);
            error["package"] = json!(package);
            error["help"] = json!(format!(
                "Replace it with the {package} of this release's catalogue, then run kscript lock."
            ));
            return error;
        }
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
        if plain && matches!(name, "print" | "println" | "printf") {
            let text = format!("{text}. Write echo value");
            let mut error = err("KS_CALL", span(target), &text);
            error["function"] = json!(name);
            if args.len() == 1 && args[0].label.is_none() {
                error["fix"] = json!("echo");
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
                    // The brackets hold the value and no comment, and no
                    // record has a field of this name for something else.
                    let source = &self.cx.modules[self.module].source;
                    let written = source.get(at.0..at.1).unwrap_or_default();
                    let written: String = written.split_whitespace().collect();
                    let value = fix.strip_suffix(&call).unwrap_or_default();
                    let mut rules = self.cx.program.rules.iter();
                    let field = better.strip_prefix('.');
                    let other = field.is_some_and(|f| rules.any(|r| r.fields.contains_key(f)));
                    let plain = written == format!("{name}({value})");
                    error["certain"] = json!(SAME.contains(&name) && plain && !other);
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
