// A record literal written in source says which fields it means, so a key the
// declared type lacks is a mistake there. Values that are already typed, maps
// and parsed text keep projecting onto the declared fields at run time.
use super::*;
use crate::{refinement::Rule, syntax::Child};

pub(super) const CIRCLE: &str =
    "This default leads back to itself. Write the field that closes the circle";

impl<'a> Compiler<'a, '_> {
    /// Check the literals `e` can produce against the declared type, and note
    /// each one's record, whose defaults code generation adds.
    pub(super) fn strict_literal(&self, e: &Expr, expected: &str) -> Result<()> {
        self.literal(e, expected, true)
    }

    /// ```` ```json Repo ```` is `text->parseJson()` checked as `Repo`, and
    /// the block is held to that type here already.
    pub(super) fn typed_block(
        &mut self,
        block: &Expr,
        (body, from): (&str, usize),
        shape: &(String, usize, usize),
    ) -> Result<String> {
        let (written, start, end) = shape;
        let at = (*start, *end);
        if self.blocks().contains_key("json") {
            let text = text!("A block that a library reads takes no type");
            return Err(err("KS_TYPE", at, text));
        }
        let kind = self.cx.checked_type(self.module, written, at)?;
        self.check_block(body, from, &kind, at)?;
        let text = self.key(body);
        self.emit(Op::String(text));
        let method = self.key("parseJson");
        self.emit(Op::Method(method as u32, 0));
        self.spans[self.body.ops.len() - 1] = (block.start, block.end);
        self.cast("any", &kind, None)?;
        Ok(kind)
    }

    /// The check that the program runs, run while building. A type with a
    /// `check:` is held to its other rules. One with a `tidy:` changes what
    /// it takes first, so only the JSON is read here.
    fn check_block(&self, body: &str, from: usize, kind: &str, at: Span) -> Result<()> {
        let value = crate::codec::parse_or_stop(body).map_err(|stop| {
            let stop = from + stop;
            err(
                "KS_BAD_JSON",
                (stop, stop + 1),
                text!("This json block is not JSON"),
            )
        })?;
        let rules = &self.cx.program.rules;
        let hooked = self.cx.kind_runs_code(kind);
        if hooked && self.cx.kind_tidies(kind) {
            return Ok(());
        }
        let bare: Vec<Rule>;
        let rules = match hooked {
            true => {
                let bare_of = |rule: &Rule| Rule {
                    hooks: vec![],
                    ..rule.clone()
                };
                bare = rules.iter().map(bare_of).collect();
                &bare[..]
            }
            false => &rules[..],
        };
        let Err(code) = Rule::kind(kind, value.clone(), rules, 0, false) else {
            return Ok(());
        };
        let failure = crate::refinement::locate(value, kind, rules, false).remove(0);
        let (path, expected) = (&failure.path, &failure.expected);
        let place = match &*failure.code {
            _ if path.is_empty() => String::new(),
            "KS_FIELD" => format!(": {path} is missing"),
            "KS_REFINEMENT" => format!(": {path} breaks a rule of its type"),
            _ => format!(": {path} must be {expected}"),
        };
        let name = crate::refinement::name(kind, rules);
        let text = format!("This block does not fit {name}{place}");
        Err(err(&code, at, &text))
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
            E::Match(_, cases, fallback) => {
                for (_, result) in cases {
                    self.literal(result, expected, false)?;
                }
                match fallback {
                    Some((_, fallback)) => self.literal(fallback, expected, false),
                    None => Ok(()),
                }
            }
            E::Block(stmts) => {
                for last in arms::results(stmts) {
                    self.literal(last, expected, false)?;
                }
                Ok(())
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
                let defaults = self.left_out(id, &written, own, false);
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

    /// Tells a default that never ends where it is written, also when nothing
    /// uses it.
    pub(super) fn check_circle(&mut self, owner: usize, kind: &str, child: &Child) -> Result<()> {
        // Only a settings library, which needs a host, is told apart by it.
        #[cfg(not(feature = "host"))]
        let _ = owner;
        let value = child.args.first().map(|arg| &arg.value);
        let Some(value) = value.filter(|value| empties::empty(value).is_none()) else {
            return Ok(());
        };
        // A settings block has held its defaults to their types already.
        #[cfg(feature = "host")]
        if self.cx.modules[owner].settings_library() {
            return Ok(());
        }
        // What is wrong with the type is told where the field is described.
        let at = (value.start, value.end);
        let Ok(kind) = self.cx.checked_type(self.module, kind, at) else {
            return Ok(());
        };
        // Noted here, so that the library's data has the same fields whatever
        // uses the record first. A mistake in it is told where it is built.
        let _ = self.strict_literal(value, &kind);
        let mut path = vec![(self.module, span(value))];
        self.endless(value, &kind, true, &mut path, &mut HashSet::new())
    }

    /// Follows the record literals of a default into the defaults they leave
    /// out, as building it would. Nothing is built, as a name in it may not be
    /// bound here, so a circle is the only mistake this tells.
    fn endless(
        &mut self,
        e: &Expr,
        expected: &str,
        own: bool,
        path: &mut Vec<(usize, Span)>,
        seen: &mut HashSet<(usize, Span)>,
    ) -> Result<()> {
        let own = own && !is_hidden(expected);
        let expected = expected.strip_prefix("hidden ").unwrap_or(expected);
        let expected = expected.trim_end_matches('?');
        match &e.kind {
            E::Ternary(_, a, b) | E::Catch(a, _, b) => {
                self.endless(a, expected, false, path, seen)?;
                self.endless(b, expected, false, path, seen)
            }
            E::Binary(a, op, b) if op == "??" => {
                self.endless(a, expected, false, path, seen)?;
                self.endless(b, expected, false, path, seen)
            }
            E::Match(_, cases, fallback) => {
                let results = cases.iter().map(|(_, result)| result);
                for result in results.chain(fallback.iter().map(|(_, result)| &**result)) {
                    self.endless(result, expected, false, path, seen)?;
                }
                Ok(())
            }
            E::List(items) => {
                let Some(item) = self.declared_item(expected) else {
                    return Ok(());
                };
                items
                    .iter()
                    .try_for_each(|v| self.endless(v, &item, false, path, seen))
            }
            E::Map(items, keys) if items.len() == keys.len() => {
                let Some(id) = rule_id(expected) else {
                    return Ok(());
                };
                let rule = &self.cx.program.rules[id];
                if let Some(member) = self.labelled(rule, items).map(str::to_owned) {
                    return self.endless(e, &member, own, path, seen);
                }
                if rule.base != "map" {
                    return Ok(());
                }
                let (fields, optional) = (rule.fields.clone(), rule.optional.clone());
                let written: HashSet<&String> = items.iter().map(|(key, _)| key).collect();
                for (key, value) in items {
                    if let Some(kind) = fields.get(key) {
                        self.endless(value, kind, own, path, seen)?;
                    }
                }
                let left = self.left_out(id, &written, own, false);
                // One that misses a field is refused and not filled.
                if fields.keys().any(|field| {
                    !field.starts_with('#')
                        && !optional.contains(field)
                        && !written.contains(field)
                        && !left.iter().any(|(name, ..)| *name == field)
                }) {
                    return Ok(());
                }
                for (name, from, default) in left {
                    let at = (from, span(default));
                    // An empty list or map takes no defaults.
                    if empties::empty(default).is_some() {
                        continue;
                    }
                    if path.contains(&at) {
                        let mistake = err("KS_DEFAULT", at.1, CIRCLE);
                        return Err(in_module(&self.cx.modules[from], mistake));
                    }
                    if path.len() < 64 && seen.insert(at) {
                        path.push(at);
                        let here = std::mem::replace(&mut self.module, from);
                        let told = self.endless(default, &fields[name], true, path, seen);
                        self.module = here;
                        path.pop();
                        told?;
                    }
                }
                Ok(())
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
        // A new record takes the default of a `private set` field, whoever
        // creates it: the field is not chosen there.
        creating: bool,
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
                && private
                    .is_none_or(|(module, set)| creating && set || own && module == self.module)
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
