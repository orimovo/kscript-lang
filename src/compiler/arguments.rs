// Built-in options are lowered to the existing positional ABI. This table is
// also used by completion. A leading required argument is never a flag.
use super::*;
use patterns::Given;

pub(crate) fn method_flags(kind: &str, name: &str) -> Option<(usize, &'static [&'static str])> {
    match (receiver(kind), name) {
        ("string", "before" | "after") | ("list", "indexOf") => Some((1, &["last"])),
        ("string", "indexOf") => Some((1, &["ignoreCase", "last"])),
        ("string", "contains" | "startsWith" | "endsWith") => Some((1, &["ignoreCase"])),
        ("string", "replace") => Some((2, &["ignoreCase"])),
        ("list", "sortBy") => Some((1, &["descending"])),
        _ => None,
    }
}

// A parameter that takes one contextual word, as an enum parameter does.
// The word is checked at compile time and lowered to its string.
pub(crate) type Words = (usize, &'static str, &'static [&'static str]);
pub(crate) fn method_words(kind: &str, name: &str) -> Option<Words> {
    match (receiver(kind), name) {
        ("semver", "bump") => Some((0, "part", &["major", "minor", "patch"])),
        _ => None,
    }
}

impl Compiler<'_, '_> {
    fn word_argument(&mut self, a: &Arg, words: &[&str]) -> Result<()> {
        let at = (a.start, a.end);
        self.refuse_listed(&a.value, |w| words.contains(&w))?;
        let word = match &a.value.kind {
            E::Name(w) if !self.bound_word(w) => w,
            E::Str(w) => w,
            _ => {
                let t = self.expr(&a.value)?;
                return self.cast(&t, "string", Some(&a.value));
            }
        };
        if !words.contains(&word.as_str()) {
            return Err(err(
                "KS_ARGUMENT",
                at,
                &format!("Expected one of {}", words.join(", ")),
            ));
        }
        let key = self.key(word);
        self.emit(Op::String(key));
        Ok(())
    }

    pub(super) fn bound_word(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains_key(name))
            || self.cx.constants[self.module].contains_key(name)
            || self.cx.local_constants[self.module].contains_key(name)
            || self.builder_constant(name).is_some()
    }

    pub(super) fn builder_constant(&self, name: &str) -> Option<usize> {
        let builder = self.function?.builder.as_ref()?;
        let owner = *self.cx.modules[self.module].imports.get(&builder.alias)?;
        self.cx.constants[owner].get(name).copied()
    }

    pub(super) fn contextual(&mut self, value: &Expr, expected: &str) -> Option<String> {
        let E::Name(word) = &value.kind else {
            return None;
        };
        let id = rule_id(expected)?;
        if self.cx.program.rules[id]
            .variants
            .binary_search(word)
            .is_err()
            || self.bound_word(word)
        {
            return None;
        }
        let key = self.key(word);
        self.emit(Op::String(key));
        Some(format!("#{id}"))
    }

    /// The listed name written where a bare word, flag or `not flag` may
    /// stand. It was rewritten to a property of a zero-width alias.
    fn listed_word<'e>(&self, value: &'e Expr) -> Option<&'e str> {
        match &value.kind {
            E::Unary(op, value) if op == "not" => self.listed_word(value),
            E::Property(base, name, false, _)
                if base.start == base.end
                    && self.cx.modules[self.module].named.contains_key(name) =>
            {
                Some(name)
            }
            _ => None,
        }
    }

    /// A listed name must not quietly stand for a word the call would read.
    pub(super) fn refuse_listed(
        &self,
        value: &Expr,
        is_word: impl FnOnce(&str) -> bool,
    ) -> Result<()> {
        if self.listed_word(value).is_some_and(is_word) {
            return Err(err(
                "KS_ARGUMENT",
                (value.start, value.end),
                text!("An imported name hides this word. Use an explicit label or value"),
            ));
        }
        Ok(())
    }

    /// The same for a word of the expected enum.
    pub(super) fn refuse_listed_member(&self, value: &Expr, expected: &str) -> Result<()> {
        self.refuse_listed(value, |word| {
            rule_id(expected).is_some_and(|id| {
                let variants = &self.cx.program.rules[id].variants;
                variants.binary_search_by(|v| v.as_str().cmp(word)).is_ok()
            })
        })
    }

    pub(super) fn builtin_args(&mut self, base: &str, name: &str, args: &[Arg]) -> Result<Given> {
        // Positions that store or compare a value can take null, as can a
        // conversion fallback. Index and key positions cannot.
        let kind = receiver(base);
        let required = |position: usize| match (kind, name) {
            ("any", _) | ("string", "toInt" | "toNumber") => false,
            ("list", "push" | "prepend" | "contains" | "indexOf" | "countOf" | "remove")
            | ("map", "contains" | "jsonAs") => false,
            ("list", "insert" | "replaceAt") | ("map", "set" | "get") => position == 0,
            _ => true,
        };
        if let Some((position, label, words)) = method_words(base, name) {
            for (i, a) in args.iter().enumerate() {
                if a.label
                    .as_ref()
                    .is_some_and(|l| i != position || l != label)
                {
                    return Err(err(
                        "KS_LABEL",
                        (a.start, a.end),
                        text!("Expected a positional value"),
                    ));
                }
                if i == position {
                    self.word_argument(a, words)?;
                } else {
                    self.operand(&a.value, required(i))?;
                }
            }
            return Ok(Given {
                count: args.len(),
                ..Given::default()
            });
        }
        // The first argument can be a pattern, which decides the rest.
        let first = |cx: &mut Self, value: &Expr| -> Result<(Option<String>, Option<Given>)> {
            let kind = cx.operand(value, required(0))?;
            // A value of one of these types is never what these take: a list,
            // or for `common` a count.
            let wanted = match name {
                "union" | "difference" | "intersect" => Some(("a list", "int")),
                "common" => Some(("a count", "")),
                _ => None,
            };
            if let Some((wanted, also)) = wanted
                && receiver(base) == "list"
                && (matches!(kind.as_str(), "float" | "bool" | "string" | "map") || kind == also)
            {
                let text = format!("{name} takes {wanted}, and this is {kind}");
                return Err(err("KS_ARGUMENT", span(value), &text));
            }
            if name == "replace" && matches!(receiver(base), "string" | "any") {
                let function = args
                    .get(1)
                    .filter(|with| matches!(with.value.kind, E::Fn(_)));
                let given = cx.cx.underlying(&kind);
                // What an `any` holds is found when it runs.
                if given == "regex" || given == "any" && function.is_some() {
                    return Ok((None, Some(cx.replace_pattern(&kind, args)?)));
                }
                if function.is_some() && !is_hidden(&kind) {
                    let text = text!("A function needs a pattern to call it for: /[a-z]+/");
                    return Err(err("KS_TYPE", span(value), text));
                }
            }
            Ok((cx.first_argument(base, name, &kind, value)?, None))
        };
        let mut result = None;
        let Some((offset, flags)) = method_flags(base, name) else {
            if args.iter().any(|a| a.label.is_some()) {
                if let Some(error) = self.unwritten_list(base, name, self.at) {
                    return Err(error);
                }
                return Err(err(
                    "KS_LABEL",
                    self.at,
                    text!("This method takes positional values"),
                ));
            }
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    self.operand(&a.value, required(i))?;
                    continue;
                }
                let (kind, given) = first(self, &a.value)?;
                if let Some(given) = given {
                    return Ok(given);
                }
                result = kind;
            }
            return Ok(Given {
                count: args.len(),
                kind: result.filter(|_| args.len() == 1),
                done: false,
            });
        };
        let mut used = [None; 2];
        let mut positional = 0;
        let mut named = false;
        let start = self.live;
        for (i, a) in args.iter().enumerate() {
            let at = (a.start, a.end);
            if i < offset {
                if a.label.is_some() {
                    return Err(err("KS_LABEL", at, text!("Expected a positional value")));
                }
                if i > 0 {
                    self.operand(&a.value, required(i))?;
                } else if let (_, Some(given)) = first(self, &a.value)? {
                    return Ok(given);
                }
                continue;
            }
            let pos = i - offset;
            let word = match &a.value.kind {
                E::Name(n) => Some((n, true)),
                E::Unary(op, v) if op == "not" => match &v.kind {
                    E::Name(n) => Some((n, false)),
                    _ => None,
                },
                _ => None,
            };
            let index = |s: &str| flags.iter().position(|f| *f == s);
            if a.label.is_none() {
                self.refuse_listed(&a.value, |w| index(w).is_some())?;
            }
            let (slot, bit) = if let Some(label) = &a.label {
                named = true;
                (
                    index(label)
                        .ok_or_else(|| err("KS_LABEL", at, text!("Unknown method option")))?,
                    None,
                )
            } else if let Some((n, b)) = word
                && let Some(j) = index(n)
            {
                if self.bound_word(n) {
                    if named || j != pos {
                        return Err(err(
                            "KS_ARGUMENT",
                            at,
                            text!("A binding shadows this option. Use an explicit label"),
                        ));
                    }
                    (j, None)
                } else {
                    named = true;
                    (j, Some(b))
                }
            } else if named {
                return Err(err("KS_ARGUMENT", at, text!("Expected a named option")));
            } else {
                (pos, None)
            };
            if slot >= flags.len() {
                return Err(err("KS_METHOD", at, text!("Too many method arguments")));
            }
            if slot < positional || used[slot].is_some() {
                return Err(err("KS_DUPLICATE", at, text!("Duplicate method option")));
            }
            if let Some(b) = bit {
                used[slot] = Some(Op::Bool(b));
            } else if !named {
                self.operand(&a.value, required(i))?;
                positional += 1;
            } else {
                let t = self.expr(&a.value)?;
                self.cast(&t, "bool", Some(&a.value))?;
                let temp = self.slot()?;
                self.emit(Op::Store(temp));
                used[slot] = Some(Op::Load(temp));
            }
        }
        let count = used
            .iter()
            .rposition(Option::is_some)
            .map_or(positional, |i| i + 1);
        for op in used.into_iter().take(count).skip(positional) {
            self.emit(op.unwrap_or(Op::Bool(false)));
        }
        self.clear_from(start);
        self.live = start;
        Ok(Given {
            count: offset.min(args.len()) + count,
            ..Given::default()
        })
    }
}
