//! `type AnyMember = UsaMember | GbMember`: one of several structs. The rule's
//! `fields` hold a type per member, and `text` the literal field that tells
//! untyped data apart, if there is one. A value entering from a member's own
//! type is marked as that member, so `match` needs no literal field.
use super::*;

impl<'a> Context<'a> {
    /// Check each union's members once every struct has its rule.
    pub(super) fn finish_unions(&mut self, first: usize) -> Result<()> {
        for owner in first..self.modules.len() {
            let module = &self.modules[owner];
            for (index, stmt) in module.stmts.iter().enumerate() {
                let S::Type(decl) = &stmt.kind else { continue };
                if decl.base != UNION {
                    continue;
                }
                let mut members = vec![];
                for (at, (_, ty)) in decl.members.iter().enumerate() {
                    let at = match decl.spans.get(at) {
                        Some(&at) => at,
                        None => written_at(module, (stmt.start, stmt.end), at),
                    };
                    let checked = self
                        .union_member(owner, ty, at)
                        .and_then(|id| match members.contains(&id) {
                            true => Err(err("KS_DUPLICATE", at, "The struct is already named")),
                            false => Ok(id),
                        })
                        .map_err(|e| in_declaration(module, index, e))?;
                    members.push(checked);
                }
                let id = self.type_ids[owner][decl.name.as_str()];
                self.unions = true;
                let label = self.label(&members);
                // `HTTPLog.Id | HttpLog.Id`: both would be stored as `http_log`,
                // and one model's relation would read the other's rows.
                if label.is_none()
                    && let Some(&at) = decl.spans.first()
                {
                    let text = "Two of these models are written the same way in lower case";
                    return Err(in_declaration(module, index, err("KS_DUPLICATE", at, text)));
                }
                let shared: Vec<String> = self.program.rules[members[0]]
                    .fields
                    .keys()
                    .filter(|name| {
                        members
                            .iter()
                            .any(|&m| self.program.rules[m].optional.contains(*name))
                    })
                    .filter(|name| self.shared_field(id, name).is_some())
                    .cloned()
                    .collect();
                let rule = &mut self.program.rules[id];
                rule.text = label.into_iter().collect();
                // An absent shared field reads as null, like a struct's.
                rule.optional.extend(shared);
            }
        }
        Ok(())
    }

    fn union_member(&self, owner: usize, ty: &str, at: Span) -> Result<usize> {
        self.lookup(owner, ty)
            .filter(|&id| self.plain_struct(id))
            .ok_or_else(|| {
                err(
                    "KS_TYPE",
                    at,
                    "A union joins visible structs without type parameters",
                )
            })
    }

    /// A struct written as one: no enum, contract, error, model or generic.
    fn plain_struct(&self, id: usize) -> bool {
        self.declarations.get(id).is_some_and(|decl| {
            decl.base == "interface"
                && decl.contract.is_empty()
                && decl.params.is_empty()
                && decl.spans.is_empty()
                && !decl.error
        }) && self.program.rules[id].base == "map"
    }

    /// The field that is a different literal in every member, and that data
    /// can supply.
    fn label(&self, members: &[usize]) -> Option<String> {
        let literal = |id: usize, field: &str| {
            let rule = &self.program.rules[id];
            let kind = rule.fields.get(field).filter(|kind| !kind.ends_with('?'))?;
            let plain = rule.private(field).is_none() && !rule.optional.contains(field);
            self.program
                .rules
                .get(rule_id(kind).filter(|_| plain)?)?
                .literal()
        };
        let fields = self.program.rules[members[0]].fields.keys();
        { fields }
            .find(|field| {
                let mut seen = HashSet::new();
                members
                    .iter()
                    .all(|&id| literal(id, field).is_some_and(|text| seen.insert(text)))
            })
            .cloned()
    }

    /// A union a block lowered from `Post.Id | Video.Id`.
    pub(super) fn id_union(&self, id: usize) -> bool {
        self.program.rules[id].base == UNION
            && self
                .declarations
                .get(id)
                .is_some_and(|d| !d.spans.is_empty())
    }

    /// The model ID type a member of such a union holds.
    pub(super) fn held_id(&self, member: &str) -> Option<usize> {
        let rule = self.program.rules.get(rule_id(member)?)?;
        rule_id(rule.fields.get("id")?)
    }

    /// The text that marks the model of ID `model` in the union `kind`.
    pub(super) fn id_label(&self, kind: &str, model: usize) -> Option<&str> {
        let id = rule_id(kind).filter(|&id| self.id_union(id))?;
        let rules = &self.program.rules;
        let mut members = rules[id].fields.values();
        let member = members.find(|member| self.held_id(member) == Some(model))?;
        let label = rules[rule_id(member)?].fields.get("type")?;
        rules[rule_id(label)?].literal()
    }

    pub(super) fn union_members(&self, id: usize) -> impl Iterator<Item = usize> {
        self.program.rules[id]
            .fields
            .values()
            .filter_map(|k| rule_id(k))
    }

    /// The type of a field every member has with that very type. A `private`
    /// one is read only after a match, under its own struct's rules.
    pub(super) fn shared_field(&self, id: usize, name: &str) -> Option<String> {
        let kind = |id: usize| {
            let rule = &self.program.rules[id];
            rule.fields
                .get(name)
                .filter(|_| !name.starts_with('#') && rule.private(name) != Some(true))
        };
        let mut members = self.union_members(id);
        let first = kind(members.next()?)?;
        members
            .all(|id| kind(id) == Some(first))
            .then(|| first.clone())
    }

    /// `toJson` on a union writes its fields, which must not replace what a
    /// member's own `toJson` leaves out.
    pub(super) fn plain_json(&self, id: usize, at: Span) -> Result<()> {
        let own = |id: usize| self.method_of(self.owner_of(id), id, "toJson").is_some();
        match self.union_members(id).any(own) {
            true => Err(err(
                "KS_METHOD",
                at,
                "A struct in this union has its own toJson. Match the union first",
            )),
            false => Ok(()),
        }
    }

    /// A union that a type holds, or only one without a literal field with
    /// `open`. A tagged enum is read from data only by an explicit `decode`.
    fn holds_union(&self, ty: &str, decode: bool, open: bool) -> Option<usize> {
        let id = held_rule(ty).filter(|_| self.unions)?;
        let key = (id, decode, open);
        if let Some(found) = self.held.borrow().get(&key) {
            return *found;
        }
        // A list of work, as a chain of types can be longer than the stack.
        let found = self.held_by(id, decode, |id| {
            let rule = &self.program.rules[id];
            rule.base == UNION && (!open || rule.text.is_empty())
        });
        self.held.borrow_mut().insert(key, found);
        found
    }

    /// The first type `wanted` accepts among `id` and every type it holds,
    /// through a tagged enum too with `tagged`.
    fn held_by(&self, id: usize, tagged: bool, wanted: impl Fn(usize) -> bool) -> Option<usize> {
        let (mut seen, mut left) = (HashSet::from([id]), vec![id]);
        while let Some(id) = left.pop() {
            if wanted(id) {
                return Some(id);
            }
            let rule = &self.program.rules[id];
            if matches!(rule.base, "map" | "list" | UNION) || rule.base == "tagged" && tagged {
                let next = rule.fields.values().filter_map(|kind| held_rule(kind));
                left.extend(next.filter(|&id| seen.insert(id)));
            }
        }
        None
    }

    /// Whether a type is sealed or holds a sealed one at any depth.
    pub(super) fn holds_sealed(&self, ty: &str) -> bool {
        let Some(id) = held_rule(ty) else {
            return false;
        };
        if let Some(&found) = self.sealed_in.borrow().get(&id) {
            return found;
        }
        let found = self.held_by(id, true, |id| self.sealed(id)).is_some();
        self.sealed_in.borrow_mut().insert(id, found);
        found
    }

    /// Whether the struct `id` marks `field` as `written`.
    pub(super) fn written_field(&self, id: usize, field: &str) -> bool {
        let Ok(made) = self.contributors(self.base_of(id), (0, 0)) else {
            return false;
        };
        let named = |t: usize| self.declarations.get(t).map(|d| &d.written);
        made.into_iter()
            .any(|t| named(t).is_some_and(|w| w.iter().any(|w| w == field)))
    }

    /// Whether a type is a struct with a `written` field, or holds one.
    pub(super) fn holds_written(&self, ty: &str) -> bool {
        let none = || self.declarations.iter().all(|d| d.written.is_empty());
        if *self.no_written.get_or_init(none) {
            return false;
        }
        let writes = |id: usize| {
            let rule = &self.program.rules[id];
            rule.base == "map" && rule.fields.keys().any(|f| self.written_field(id, f))
        };
        held_rule(ty).is_some_and(|id| self.held_by(id, true, writes).is_some())
    }

    /// Whether `actual` marks every field that `expected` marks, so each such
    /// field of a value was written where it was made.
    pub(super) fn same_marks(&self, actual: &str, expected: &str) -> bool {
        let plain = |ty: &str| {
            let item = ty.trim_end_matches('?').trim_end_matches("[]");
            (ty.matches("[]").count(), rule_id(item))
        };
        let ((from_depth, Some(from)), (depth, Some(to))) = (plain(actual), plain(expected))
        else {
            return false;
        };
        let rule = &self.program.rules[to];
        from_depth == depth
            && rule.base == "map"
            && rule.fields.iter().all(|(field, kind)| {
                match self.written_field(to, field) {
                    true => self.written_field(from, field),
                    false => !self.holds_written(kind),
                }
            })
    }

    /// Untyped data can become this type: every union in it can be told apart,
    /// and nothing in it must be written in the program.
    pub(super) fn decodable(&self, ty: &str, at: Span) -> Result<()> {
        if self.holds_written(ty) {
            return Err(err(super::written::CODE, at, super::written::DATA));
        }
        self.told_apart(ty, true, at)
    }

    fn told_apart(&self, ty: &str, decode: bool, at: Span) -> Result<()> {
        match self.holds_union(ty, decode, true) {
            Some(id) => Err(err(
                "KS_TYPE",
                at,
                &format!(
                    "Untyped data cannot become {}: give each of its structs the same literal field with its own text",
                    self.program.rules[id].name
                ),
            )),
            None => Ok(()),
        }
    }

    /// The same for a value of type `actual`. One that is already typed keeps
    /// its marks, as long as both sides hold the same union.
    pub(super) fn check_decode(&self, actual: &str, expected: &str, at: Span) -> Result<()> {
        if !self.unions || matches!(actual, "null" | "bool") {
            return Ok(());
        }
        let plain = |ty: &str| ty.trim_end_matches('?').trim_end_matches("[]").to_owned();
        let (from, to) = (rule_id(&plain(actual)), rule_id(&plain(expected)));
        if let (Some(from), Some(to)) = (from, to)
            && let (from, to) = (&self.program.rules[from], &self.program.rules[to])
            && (from.base, to.base) == ("map", "map")
        {
            return to
                .fields
                .iter()
                .filter(|(field, kind)| {
                    let given = from.fields.get(*field).map(|k| k.trim_end_matches('?'));
                    given != Some(kind.trim_end_matches('?'))
                })
                .try_for_each(|(_, kind)| self.told_apart(kind, false, at));
        }
        self.told_apart(expected, false, at)
    }
}

/// The rule a type, or a list of it, is checked by.
fn held_rule(ty: &str) -> Option<usize> {
    let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
    rule_id(ty.trim_end_matches('?').trim_end_matches("[]"))
}

/// Where the source writes a union's member number `index`.
pub(super) fn written_at(module: &Module, whole: Span, index: usize) -> Span {
    let text = module.source.get(whole.0..whole.1);
    text.and_then(|text| crate::syntax::union_member(text, index))
        .map_or(whole, |(from, to)| (whole.0 + from, whole.0 + to))
}

impl Compiler<'_, '_> {
    /// A value enters a union from one of its structs, from a union of some
    /// of them or as untyped data. No other struct is taken for a member.
    pub(super) fn cast_union(
        &mut self,
        actual: &str,
        expected: &str,
        id: usize,
        value: Option<&Expr>,
        choice: bool,
    ) -> Result<()> {
        let at = value.map_or(self.at, span);
        let nullable = expected.ends_with('?');
        if actual == "null" && nullable {
            return Ok(());
        }
        let rules = &self.cx.program.rules;
        let has = |member: usize| self.cx.union_members(id).any(|m| m == member);
        let target = match rule_id(actual) {
            Some(from) if has(from) => self.union_entry(id, from),
            Some(from) if rules[from].base == UNION && self.cx.union_members(from).all(has) => id,
            Some(_) => {
                let text = format!("Expected a struct of {}", rules[id].name);
                return Err(err("KS_TYPE", at, &text));
            }
            None => {
                let base = actual.trim_end_matches('?');
                if !(matches!(base, "any" | "map")
                    || base.contains('|')
                    || choice && base == "bool")
                {
                    return Err(err("KS_TYPE", at, "Expected a struct of the union"));
                }
                if value.is_some() {
                    self.cx.told_apart(expected, false, at)?;
                }
                id
            }
        };
        let pc = self.emit(Op::Refine(target, nullable, choice));
        self.spans[pc] = at;
        Ok(())
    }

    /// The union narrowed to one member: checking against it marks the value.
    fn union_entry(&mut self, id: usize, member: usize) -> usize {
        let mut rule = self.cx.program.rules[id].clone();
        let kind = format!("#{member}");
        rule.fields.retain(|_, held| *held == kind);
        rule.text.clear();
        let rules = &mut self.cx.program.rules;
        let same = |r: &Rule| r.base == UNION && r.fields == rule.fields && r.name == rule.name;
        rules.iter().position(same).unwrap_or_else(|| {
            rules.push(rule);
            rules.len() - 1
        })
    }

    /// `{type: "post", id: p.id}` where `Post.Id | Video.Id` is expected is
    /// checked as the struct its `type` names, so another model's ID is refused.
    #[inline(never)]
    pub(super) fn id_entry(&self, e: &Expr, expected: &str) -> Result<Option<String>> {
        let (E::Map(items, _), Some(id)) = (&e.kind, rule_id(expected)) else {
            return Ok(None);
        };
        let kind = items.iter().find(|(key, _)| key == "type");
        let Some((_, value)) = kind.filter(|_| self.cx.id_union(id)) else {
            return Ok(None);
        };
        let constant = self.inline_constant(value);
        let constant = constant.map(|index| &self.cx.constant_values[index].value);
        let text = match (&value.kind, constant) {
            (E::Str(text), _) => text.as_str(),
            (_, Some(Val::Str(text))) => text,
            // Nothing could compare the ID beside it with the model.
            _ => {
                return Err(err(
                    "KS_CONST",
                    span(value),
                    "type is written as text or a constant here",
                ));
            }
        };
        let mut members = self.cx.program.rules[id].fields.values();
        let named = |member: &&String| {
            let label = self.cx.held_id(member);
            let label = label.and_then(|model| self.cx.id_label(expected, model));
            label == Some(text)
        };
        match members.find(named) {
            Some(member) => Ok(Some(member.clone())),
            None => Err(err(
                "KS_TYPE",
                span(value),
                "This names no model the field can hold",
            )),
        }
    }

    /// `[a, b]` where a list of a type holding unions is expected: each item
    /// enters with its own type, which the list would forget.
    pub(super) fn union_items(&mut self, e: &Expr, expected: &str) -> Result<Option<String>> {
        let (E::List(items), Some(item)) = (&e.kind, item_rule(expected)) else {
            return Ok(None);
        };
        let kind = format!("#{item}");
        let found = self.cx.holds_union(&kind, false, false);
        if found.is_none() || items.len() > 10000 {
            return Ok(None);
        }
        for value in items {
            let actual = self.expr_for(value, &kind)?;
            self.cast(&actual, &kind, Some(value))?;
        }
        self.emit(Op::List(items.len()));
        Ok(Some(format!("{kind}[]")))
    }

    /// The struct a match arm or argument names, unless a binding has that name.
    pub(super) fn named_struct(&self, pattern: &Expr) -> Option<usize> {
        let name = dotted(pattern)?;
        let root = name.split('.').next().unwrap_or(&name);
        if self.scopes.iter().any(|scope| scope.contains_key(root)) {
            return None;
        }
        self.cx
            .lookup(self.module, &name)
            .filter(|&id| self.cx.plain_struct(id))
    }

    /// `any` or a struct has no members to select, so an arm naming a struct
    /// would compare the value with its constructor and never run.
    pub(super) fn refuse_struct_arms(&self, cases: &[(Expr, Expr)]) -> Result<()> {
        let arm = cases.iter().find(|(p, _)| self.named_struct(p).is_some());
        arm.map_or(Ok(()), |(pattern, _)| {
            Err(err(
                "KS_TYPE",
                span(pattern),
                "Only a union matches by struct. Give the value a union type first",
            ))
        })
    }

    /// How this file writes a member's type.
    pub(super) fn spelled_member(&self, kind: &str) -> String {
        let Some(id) = rule_id(kind) else {
            return kind.to_owned();
        };
        let name = self.cx.declarations[id].name.as_str();
        let here = |name: &str| self.cx.lookup(self.module, name) == Some(id);
        if here(name) {
            return name.to_owned();
        }
        self.cx.modules[self.module]
            .imports
            .keys()
            .filter(|alias| !crate::syntax::is_hidden_alias(alias))
            .map(|alias| format!("{alias}.{name}"))
            .find(|name| here(name))
            .unwrap_or_else(|| name.to_owned())
    }

    /// `match m { UsaMember => m.zip ... }` over the value in `slot`. Inside
    /// an arm the matched variable has that struct's type.
    pub(super) fn union_match(
        &mut self,
        id: usize,
        subject: &str,
        slot: usize,
        e: &Expr,
    ) -> Result<String> {
        let E::Match(input, cases, fallback) = &e.kind else {
            unreachable!()
        };
        let mut arms = vec![];
        for (pattern, _) in cases {
            let fields = &self.cx.program.rules[id].fields;
            let member = match self.cx.id_union(id) {
                true => dotted(pattern)
                    .and_then(|name| self.cx.lookup(self.module, &name))
                    .and_then(|model| {
                        let holds = |kind: &str| self.cx.held_id(kind) == Some(model);
                        fields.iter().find(|(_, kind)| holds(kind))
                    }),
                false => self.named_struct(pattern).and_then(|member| {
                    let kind = format!("#{member}");
                    fields.iter().find(|(_, k)| **k == kind)
                }),
            };
            let member = member.map(|(n, k)| (n.clone(), k.clone()));
            arms.push(member.ok_or_else(|| {
                err("KS_TYPE", span(pattern), "Expected a name this union joins")
            })?);
        }
        let named: Vec<_> = arms
            .iter()
            .zip(cases)
            .map(|((name, _), (pattern, _))| (Some(name.clone()), span(pattern)))
            .collect();
        self.match_coverage(id, subject.ends_with('?'), &named, cases, fallback, e)?;
        self.forget(slot);
        let is = self.key("#is");
        let (mut done, mut kinds) = (vec![], vec![]);
        for (i, ((_, kind), (_, value))) in arms.into_iter().zip(cases).enumerate() {
            // Every other member is ruled out before a closed match's last arm.
            let last = fallback.is_none() && i + 1 == cases.len();
            let next = (!last).then(|| {
                let mark = Rule::member_mark(&kind, &self.cx.program.rules).unwrap_or_default();
                self.emit(Op::Load(slot));
                self.emit(Op::Int(mark.into()));
                self.emit(Op::Binary(is));
                self.emit(Op::BranchFalse(0))
            });
            let mut scope = HashMap::new();
            if let E::Name(name) = &input.kind {
                scope.insert(
                    name.clone(),
                    Binding {
                        written: false,
                        slot,
                        kind,
                        mutable: false,
                        model: None,
                        #[cfg(feature = "debug")]
                        start_pc: self.body.ops.len(),
                    },
                );
            }
            self.scopes.push(scope);
            kinds.push(self.expr(value)?);
            self.pop_scope();
            if let Some(next) = next {
                done.push(self.emit(Op::Jump(0)));
                self.patch(next);
            }
        }
        if let Some((_, fallback)) = fallback {
            kinds.push(self.expr(fallback)?);
        }
        for jump in done {
            self.patch(jump);
        }
        self.clear_from(slot);
        self.live = slot;
        Ok(match kinds.windows(2).all(|pair| pair[0] == pair[1]) {
            true => kinds.remove(0),
            false => "any".into(),
        })
    }
}
