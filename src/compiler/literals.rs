// A record literal written in source says which fields it means, so a key the
// declared type lacks is a mistake there. Values that are already typed, maps
// and parsed text keep projecting onto the declared fields at run time.
use super::*;

impl<'a> Compiler<'a, '_> {
    /// Check the literals `e` can produce against the declared type, and note
    /// each one's record, whose defaults code generation adds.
    pub(super) fn strict_literal(&self, e: &Expr, expected: &str) -> Result<()> {
        self.literal(e, expected, true)
    }

    /// Checks each plain value in a literal that is built as untyped data, so a
    /// mistake that can be seen here is still one while compiling.
    pub(super) fn plain_fields(&mut self, e: &Expr, expected: &str) -> Result<()> {
        let expected = expected.strip_prefix("hidden ").unwrap_or(expected);
        match &e.kind {
            E::Map(items, _) => {
                let Some(id) = rule_id(expected.trim_end_matches('?')) else {
                    return Ok(());
                };
                for (key, value) in items {
                    let kind = self.cx.program.rules[id].fields.get(key).cloned();
                    if let Some(kind) = kind.filter(|_| !key.starts_with('#')) {
                        self.plain_fields(value, &kind)?;
                    }
                }
                Ok(())
            }
            E::Int(_) | E::Str(_) | E::Float(_) | E::Bool(_) | E::Null | E::Name(_) => {
                let before = self.body.ops.len();
                let actual = self.expr_for(e, expected)?;
                self.cast(&actual, expected, Some(e))?;
                self.body.ops.truncate(before);
                self.spans.truncate(before);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Whether a literal can be built first and checked as one value after. Not
    /// where the type of a field gives its value a meaning: a private or hidden
    /// field, a function, or the bare word of an enum.
    pub(super) fn checked_whole(&self, e: &Expr, expected: &str) -> bool {
        if is_hidden(expected) {
            return false;
        }
        let expected = expected.trim_end_matches('?');
        let rule = rule_id(expected).map(|id| (id, &self.cx.program.rules[id]));
        if rule.is_some_and(|(_, rule)| rule.base == closures::FUNCTION) {
            return false;
        }
        match (&e.kind, rule) {
            (E::Map(items, _), Some((_, rule))) if rule.base == UNION => self
                .labelled(rule, items)
                .is_none_or(|member| self.checked_whole(e, member)),
            (E::Map(items, _), Some((id, rule))) => {
                let mut fields = rule.fields.keys().filter(|name| !name.starts_with('#'));
                fields.all(|name| self.cx.private_field(id, name).is_none())
                    && items.iter().all(|(name, value)| {
                        let kind = rule.fields.get(name);
                        kind.is_none_or(|kind| self.checked_whole(value, kind))
                    })
            }
            (E::List(items), _) => self
                .declared_item(expected)
                .is_none_or(|item| items.iter().all(|value| self.checked_whole(value, &item))),
            (E::Name(word), Some((_, rule))) => {
                rule.variants.binary_search(word).is_err() || self.bound_word(word)
            }
            _ => true,
        }
    }

    /// The kind of each item, when that is a declared type.
    fn declared_item(&self, expected: &str) -> Option<String> {
        let id = item_rule(expected)?;
        let rule = &self.cx.program.rules[id];
        // A list of lists names its own item type in a rule.
        Some(match rule.fields.get("#item") {
            Some(inner) if rule.base == "list" => format!("{inner}[]"),
            _ => format!("#{id}"),
        })
    }

    /// `own` is false in a list or a branch, where the check that runs later
    /// refuses a private field even in the file that declares it.
    pub(super) fn literal(&self, e: &Expr, expected: &str, own: bool) -> Result<()> {
        // A covered value is checked later too.
        let own = own && !is_hidden(expected);
        let expected = expected.strip_prefix("hidden ").unwrap_or(expected);
        let expected = expected.trim_end_matches('?');
        match &e.kind {
            E::Ternary(_, a, b) => {
                self.literal(a, expected, false)?;
                self.literal(b, expected, false)
            }
            E::Block(body) => match body.last() {
                Some(Stmt {
                    kind: S::Expr(value),
                    ..
                }) => self.literal(value, expected, false),
                _ => Ok(()),
            },
            E::Match(_, cases, fallback) => {
                for (_, result) in cases {
                    self.literal(result, expected, false)?;
                }
                match fallback {
                    Some((_, fallback)) => self.literal(fallback, expected, false),
                    None => Ok(()),
                }
            }
            E::Binary(a, op, b) if op == "??" => {
                self.literal(a, expected, false)?;
                self.literal(b, expected, false)
            }
            E::Catch(input, _, fallback) => {
                self.literal(input, expected, false)?;
                self.literal(fallback, expected, false)
            }
            E::List(items) => {
                let Some(item) = self.declared_item(expected) else {
                    return Ok(());
                };
                items.iter().try_for_each(|v| self.literal(v, &item, false))
            }
            // A literal the compiler made has fields and no key spans.
            E::Map(items, keys) if items.len() == keys.len() => {
                let Some(id) = rule_id(expected) else {
                    return Ok(());
                };
                let rule = &self.cx.program.rules[id];
                if let Some(member) = self.labelled(rule, items) {
                    return self.literal(e, member, false);
                }
                // Each record on the way down asks again, so remember what
                // passed. `map` refuses an oversized literal itself.
                let at = (self.module, span(e));
                if rule.base != "map" || items.len() > 10000 || self.record_at(at) == Some(id) {
                    return Ok(());
                }
                // The key set `map` uses, so the production CLI carries one.
                let mut written: HashSet<&String> = items.iter().map(|(k, _)| k).collect();
                let fields = || rule.fields.keys().filter(|k| !k.starts_with('#'));
                for ((key, value), &at) in items.iter().zip(keys) {
                    let Some(kind) = rule.fields.get(key).filter(|_| !key.starts_with('#')) else {
                        // What a library is given has no relations.
                        let whole = &self.cx.program.rules[self.cx.base_of(id)];
                        if whole.fields.contains_key(key) {
                            return Err(records::relation_error(at));
                        }
                        let unused = fields().filter(|f| !written.contains(f));
                        return Err(unknown_field(at, key, unused));
                    };
                    self.literal(value, kind, own)?;
                }
                let defaults = self.left_out(id, &written, own);
                written.extend(defaults.iter().map(|(name, ..)| *name));
                match fields().find(|f| !rule.optional.contains(*f) && !written.contains(f)) {
                    // In `row ?? {}` the empty record stands for a failure, so
                    // it is refused when it is reached. Alone, `map` refuses it.
                    Some(_) if items.is_empty() => Ok(()),
                    Some(missing) => Err(err(
                        "KS_FIELD",
                        span(e),
                        &format!("Missing required field {missing}"),
                    )),
                    None => {
                        let mut checked = self.checked.borrow_mut();
                        match checked.binary_search_by_key(&at, |c| (c.0, c.1)) {
                            Ok(slot) => checked[slot].2 = id,
                            Err(slot) => checked.insert(slot, (at.0, at.1, id)),
                        }
                        Ok(())
                    }
                }
            }
            _ => Ok(()),
        }
    }

    /// The record the literal written there was last held to.
    pub(super) fn record_at(&self, at: (usize, Span)) -> Option<usize> {
        let checked = self.checked.borrow();
        let slot = checked.binary_search_by_key(&at, |c| (c.0, c.1)).ok()?;
        Some(checked[slot].2)
    }

    /// The struct of a union that the literal's label names.
    fn labelled<'r>(&'r self, union: &'r Rule, items: &[(String, Expr)]) -> Option<&'r str> {
        let label = union.text.first().filter(|_| union.base == UNION)?;
        let (_, value) = items.iter().find(|(key, _)| key == label)?;
        let constant = self.inline_constant(value);
        let constant = constant.map(|index| &self.cx.constant_values[index].value);
        let text = match (&value.kind, constant) {
            (E::Str(text), _) => text.as_str(),
            (_, Some(Val::Str(text))) => text,
            _ => return None,
        };
        let rules = &self.cx.program.rules;
        let names = |kind: &&String| {
            let field = rule_id(kind).and_then(|id| rules[id].fields.get(label));
            field.and_then(|field| rules[rule_id(field)?].literal()) == Some(text)
        };
        union.fields.values().find(names).map(String::as_str)
    }

    /// The defaults of the fields a literal leaves out, each with the file
    /// that wrote it. A private field has one only in its own file, as another
    /// file's literal cannot make a struct that keeps one.
    pub(super) fn left_out(
        &self,
        id: usize,
        written: &HashSet<&String>,
        own: bool,
    ) -> Vec<Filled<'a>> {
        let mut found = self.defaults(self.cx.base_of(id));
        let fields = &self.cx.program.rules[id].fields;
        found.retain(|(name, _, default)| {
            let private = self.cx.private_field(id, name);
            // A label such as `kind: "cat"` is its rule's one choice, kept as
            // the constructor's default. A literal writes it.
            let rule = fields.get(*name).and_then(|kind| rule_id(kind));
            let rule = rule.and_then(|id| self.cx.declarations.get(id));
            let label = rule.is_some_and(|rule| {
                let choice = rule.choices.first();
                rule.name.contains('#') && choice.is_some_and(|c| span(c) == span(default))
            });
            fields.contains_key(*name)
                && !written.contains(name)
                && !label
                && private.is_none_or(|(module, _)| own && module == self.module)
        });
        found
    }

    /// Every default of a declared record, composed ones included.
    fn defaults(&self, id: usize) -> Vec<Filled<'a>> {
        let Some(decl) = self.cx.declarations.get(id) else {
            return vec![];
        };
        let owner = self.cx.owner_of(id);
        let named = self.cx.names[owner].get(decl.name.as_str());
        // Calling a live component draws it. Its fields are in its block.
        #[cfg(feature = "host")]
        let block = self.cx.names[owner].get(format!("{}.@block", decl.name).as_str());
        #[cfg(feature = "host")]
        let named = block.or(named);
        let Some(&made) = named else {
            return vec![];
        };
        let f = self.cx.functions[made - 1].1;
        let Some(S::Return(Some(result))) = f.body.first().map(|s| &s.kind) else {
            return vec![];
        };
        match &result.kind {
            // The constructor, whose literal has no key spans. Any other
            // function may have the name of a struct without a constructor.
            E::Map(items, keys) if items.len() != keys.len() => {
                let params = f.params.iter().enumerate();
                let default = |(i, p): (usize, &'a crate::syntax::Param)| {
                    let from = self.cx.default_owners.get(&(made, i));
                    Some((&p.name, *from.unwrap_or(&owner), p.default.as_ref()?))
                };
                params.filter_map(default).collect()
            }
            // A component or a model keeps its defaults on its fields.
            E::Scope(_, _, children) => {
                let own = children.iter().filter(|c| c.property.is_some());
                let default =
                    |c: &'a crate::syntax::Child| Some((&c.name, owner, &c.args.first()?.value));
                let mut found: Vec<_> = own.clone().filter_map(default).collect();
                let all = self.cx.traits(id, (0, 0)).unwrap_or_default();
                for &t in &all {
                    // Two composed structs that both have a field say nothing
                    // about its default, unless one composes the other.
                    let under = self.cx.traits(t, (0, 0)).unwrap_or_default();
                    let has = |t: usize, name| self.cx.program.rules[t].fields.contains_key(name);
                    found.extend(self.defaults(t).into_iter().filter(|(name, ..)| {
                        let mut others = all.iter().filter(|o| **o != t && !under.contains(o));
                        !own.clone().any(|c| c.name == **name) && !others.any(|&o| has(o, *name))
                    }));
                }
                found
            }
            _ => vec![],
        }
    }
}

/// A field, the file that wrote its default and the default.
type Filled<'a> = (&'a String, usize, &'a Expr);

pub(super) fn unknown_field<'a>(
    at: Span,
    key: &str,
    fields: impl Iterator<Item = &'a String>,
) -> Value {
    let mut message = "Unknown field".to_owned();
    if key.len() > 64 {
        return err("KS_FIELD", at, &message);
    }
    message = message + " " + key;
    // Only a near miss earns a suggestion.
    let near = { fields }.find(|field| near_miss(key.as_bytes(), field.as_bytes()));
    if let Some(field) = near {
        message = message + ". Did you mean " + field + "?";
    }
    let mut error = err("KS_FIELD", at, &message);
    if let Some(field) = near {
        error["fix"] = json!(field);
    }
    error
}

// One letter added, dropped or changed, or a neighbouring pair swapped.
pub(crate) fn near_miss(a: &[u8], b: &[u8]) -> bool {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    let same = a.iter().rev().zip(b.iter().rev());
    let end = same.take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[..a.len() - end], &b[..b.len() - end]);
    // Something must be shared, so one letter never suggests another.
    start + end > 0
        && (a.len() <= 1 && b.len() <= 1
            || a.len() == 2 && b.len() == 2 && a[0] == b[1] && a[1] == b[0])
}
