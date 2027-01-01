// Loops and list callbacks. Both lower to the ordinary counter, bound and
// jump instructions, so the interpreter and standalone output share them.
use super::*;
use crate::syntax::ForLoop;
use closures::Callback;
use scoped::Lambda;
use std::rc::Rc;

/// How a loop inside the loop over the parts of a struct was left by `break`,
/// and how many slots it held.
#[derive(Default)]
struct Left {
    breaks: Vec<usize>,
    slots: usize,
}

impl Compiler<'_, '_> {
    pub(super) fn for_loop(&mut self, l: &ForLoop) -> Result<()> {
        self.each(l, &l.items, None)
    }

    /// The method that gives the next part of a struct, if it has one. Looked
    /// up in the file that declares the struct, whoever loops over it.
    fn part_method(&self, kind: &str) -> Option<usize> {
        let id = rule_id(kind.trim_end_matches('?'))?;
        let record = self.cx.base_of(id);
        if self.cx.program.rules[id].base != "map" || record >= self.cx.declarations.len() {
            return None;
        }
        let name = format!("#{}.part", self.cx.declarations[record].name);
        let own = self.cx.names[self.cx.owner_of(id)].get(name.as_str());
        let composed = || self.cx.stamped.get(&(id, "part".into())).map(|(_, id)| *id);
        own.copied().or_else(composed)
    }

    /// `for item in pages` over a struct with `fn part(): Part?`, whose value
    /// is on the stack. Each part holds `items` and the `rest` to ask next, so
    /// the loop holds one part at a time.
    fn each_part(&mut self, l: &ForLoop, kind: &str, method: usize) -> Result<()> {
        let e = &l.items;
        let shape = |this: &Self| {
            let kind = this.cx.spell_kind(kind);
            let text = format!(
                "A loop over {kind} takes one name and needs fn part(): Part?, where Part has items: list<T> and rest: {kind}"
            );
            err("KS_TYPE", span(e), &text)
        };
        let plain = self.cx.functions[method - 1].1.params.len() == 1;
        if !plain || l.value.is_some() {
            return Err(shape(self));
        }
        self.forget_assigned(&l.body);
        let entry = self.facts.clone();
        self.scopes.push(HashMap::new());
        let first = self.live;
        let source = self.bind("#source", kind.into(), true)?;
        self.emit(Op::Store(source));
        let begin = self.body.ops.len();
        let at = |kind| Expr {
            kind,
            start: e.start,
            end: e.end,
        };
        let named = |name: &str| Box::new(at(E::Name(name.into())));
        let call = at(E::Method(named("#source"), "part".into(), vec![], e.start));
        let part = self.expr(&call)?;
        let known = part.strip_suffix('?').and_then(rule_id);
        let fields = known.map(|id| &self.cx.program.rules[id].fields);
        let field = |name| fields.and_then(|f| f.get(name)).map(String::as_str);
        if field("rest") != Some(kind) || !field("items").is_some_and(|k| k.ends_with("[]")) {
            return Err(shape(self));
        }
        let held = self.bind("#part", part.trim_end_matches('?').into(), false)?;
        self.emit(Op::Store(held));
        self.emit(Op::Load(held));
        self.emit(Op::Null);
        let same = self.key("!=");
        self.emit(Op::Binary(same));
        let end = self.emit(Op::BranchFalse(0));
        let rest = self.key("rest");
        self.emit(Op::LocalField(held as u32, rest as u32, false));
        self.emit(Op::Store(source));
        let items = at(E::Property(named("#part"), "items".into(), false, e.start));
        let mut left = Left::default();
        self.each(l, &items, Some(&mut left))?;
        self.emit(Op::Jump(begin));
        for jump in left.breaks {
            self.patch(jump);
        }
        self.patch(end);
        self.live = left.slots;
        self.clear_from(first);
        self.live = first;
        self.pop_scope();
        self.facts = entry;
        Ok(())
    }

    fn each(&mut self, l: &ForLoop, e: &Expr, left: Option<&mut Left>) -> Result<()> {
        let range = match &e.kind {
            E::Binary(a, op, b) if matches!(op.as_str(), ".." | "..=") => Some((a, b, op == "..=")),
            _ => None,
        };
        if let Some(step) = &l.step {
            let Some((a, b, inclusive)) = range else {
                return Err(err(
                    "KS_ARGUMENT",
                    span(step),
                    "A step needs a range, such as 3..0 by -1",
                ));
            };
            return self.stepped_range(l, a, b, inclusive, step);
        }
        if range.is_some() && l.value.is_some() {
            return Err(err("KS_TYPE", span(e), "Use for key, value with a map"));
        }
        // What the second name of `for key, value` holds.
        let mut values = "any".to_owned();
        // A struct that comes in parts has a loop around the one for its items.
        let mut before = None;
        if range.is_none() {
            let kind = self.expr(e)?;
            if let Some(method) = self.part_method(&kind) {
                present(&kind, span(e))?;
                return self.each_part(l, &kind, method);
            }
            before = Some(kind);
        }
        self.forget_assigned(&l.body);
        let entry = self.facts.clone();
        self.scopes.push(HashMap::new());
        let (counter, bound) = (self.slot()?, self.slot()?);
        let mut collection = None;
        let mut inclusive = false;
        let mut skip = None;
        if let Some((a, b, closed)) = range {
            inclusive = closed;
            for (val, slot) in [(a, counter), (b, bound)] {
                let kind = self.expr(val)?;
                self.cast(&kind, "int", Some(val))?;
                self.emit(Op::Store(slot));
            }
            // A reversed range is empty. Count down with an explicit step.
            if !matches!((&a.kind, &b.kind), (E::Int(x), E::Int(y)) if x <= y) {
                self.emit(Op::Load(counter));
                self.emit(Op::Load(bound));
                let k = self.key("<=");
                self.emit(Op::Binary(k));
                skip = Some(self.emit(Op::BranchFalse(0)));
            }
        } else {
            let slot = self.slot()?;
            let t = before.unwrap_or_default();
            let (items, kind) = self.iterable(&t, e, l.value.is_some())?;
            let typed = self.cx.underlying(&t);
            if let Some(item) = crate::refinement::entry(typed.trim_end_matches('?')) {
                values = self.item_kind(item);
            }
            if let Some(method) = items {
                let k = self.key(method);
                self.emit(Op::Method(k as u32, 0));
            }
            self.emit(Op::Store(slot));
            self.emit(Op::Load(slot));
            let key = self.key("length");
            self.emit(Op::Field(key, false));
            self.emit(Op::Store(bound));
            self.emit(Op::Int(0));
            self.emit(Op::Store(counter));
            collection = Some((slot, kind));
        }
        // Direct ranges use the iteration variable as the counter and never allocate a list.
        let begin = self.body.ops.len();
        // Inclusive ranges terminate at Advance, including at i64::MAX.
        let end = (!inclusive).then(|| self.emit(Op::RangeEnd(counter as u32, bound as u32, 0)));
        if let Some((slot, kind)) = &collection {
            let slot = *slot;
            if let Some(value) = &l.value {
                // Each map entry is a [key, value] pair.
                let pair = self.slot()?;
                self.emit(Op::Load(slot));
                self.emit(Op::Load(counter));
                self.emit(Op::Index);
                self.emit(Op::Store(pair));
                for (i, (name, kind)) in [(&l.name, kind.clone()), (value, values.clone())]
                    .into_iter()
                    .enumerate()
                {
                    let local = self.declare(name, kind, false)?;
                    self.emit(Op::Load(pair));
                    self.emit(Op::Int(i as i64));
                    self.emit(Op::Index);
                    self.emit(Op::Store(local));
                }
            } else {
                let item = self.declare(&l.name, kind.clone(), false)?;
                self.emit(Op::Load(slot));
                self.emit(Op::Load(counter));
                self.emit(Op::Index);
                self.emit(Op::Store(item));
            }
        } else {
            self.range_variable(&l.name, counter)?;
        }
        self.begin_loop_body();
        self.scoped_statements(&l.body)?;
        if let Some(left) = left {
            let held = self.loops.last_mut().unwrap();
            left.breaks = std::mem::take(&mut held.breaks);
            left.slots = held.first_local;
        }
        self.loop_end(begin, end, Some((counter, bound)))?;
        if let Some(skip) = skip {
            self.patch(skip);
        }
        // Empty, exhausted and broken iterations join here. The collection
        // and current item occupy consecutive slots after the two integers.
        if let Some((slot, _)) = collection {
            self.clear_from(slot);
        }
        self.live = counter;
        self.pop_scope();
        self.facts = entry;
        Ok(())
    }

    // Lists iterate their items, maps their keys in sorted order and text
    // its characters. Return the conversion method and the variable kinds.
    fn iterable(
        &mut self,
        t: &str,
        e: &Expr,
        pairs: bool,
    ) -> Result<(Option<&'static str>, String)> {
        present(t, span(e))?;
        let underlying = self.cx.underlying(t);
        let base = underlying.trim_end_matches('?');
        let dynamic = base == "any" || base.contains('|');
        if pairs {
            if !(dynamic || receiver(base) == "map") {
                return Err(err("KS_TYPE", span(e), "Use for key, value with a map"));
            }
            return Ok((Some("#pairs"), "string".into()));
        }
        if let Some(item) = base.strip_suffix("[]") {
            return Ok((None, item.into()));
        }
        Ok(match base {
            "list" => (None, "any".into()),
            "map" | "string" => (Some("#items"), "string".into()),
            _ if entry(base).is_some() => (Some("#items"), "string".into()),
            _ if dynamic => (Some("#items"), "any".into()),
            _ => {
                return Err(err(
                    "KS_TYPE",
                    span(e),
                    &format!("Expected a list, map or string, got {base}"),
                ));
            }
        })
    }

    fn range_variable(&mut self, name: &str, counter: usize) -> Result<()> {
        if self.cx.modules[self.module].imports.contains_key(name) {
            return Err(err("KS_DUPLICATE", self.at, "Loop variable shadows import"));
        }
        if crate::syntax::money_literal(name) {
            return Err(err("KS_DUPLICATE", self.at, "Reserved for a money literal"));
        }
        self.forget(counter);
        self.scopes.last_mut().unwrap().insert(
            name.into(),
            Binding {
                task: false,
                written: false,
                slot: counter,
                kind: "int".into(),
                mutable: false,
                model: None,
                #[cfg(feature = "debug")]
                start_pc: self.body.ops.len(),
            },
        );
        Ok(())
    }

    // `for i in a..b by step` with a nonzero integer literal step. The sign
    // selects the comparison, so the loop never runs past its bound.
    fn stepped_range(
        &mut self,
        l: &ForLoop,
        a: &Expr,
        b: &Expr,
        inclusive: bool,
        step: &Expr,
    ) -> Result<()> {
        let written = match &step.kind {
            E::Int(n) => Some(*n),
            E::Unary(op, x) if op == "-" => match x.kind {
                E::Int(n) => n.checked_neg(),
                _ => None,
            },
            _ => None,
        };
        if written == Some(0) {
            let message = "A range step is not 0. Use a step such as by -1";
            return Err(err("KS_ARGUMENT", span(step), message));
        }
        if l.value.is_some() {
            return Err(err(
                "KS_TYPE",
                span(&l.items),
                "Use for key, value with a map",
            ));
        }
        self.scopes.push(HashMap::new());
        let (counter, bound) = (self.slot()?, self.slot()?);
        for (val, slot) in [(a, counter), (b, bound)] {
            let kind = self.expr(val)?;
            self.cast(&kind, "int", Some(val))?;
            self.emit(Op::Store(slot));
        }
        // A step that only the run knows is read once, before the first turn.
        let by = match written {
            Some(_) => None,
            None => Some(self.run_step(step)?),
        };
        self.range_variable(&l.name, counter)?;
        self.forget_assigned(&l.body);
        let entry = self.facts.clone();
        let (up, down) = match inclusive {
            false => ("<", ">"),
            true => ("<=", ">="),
        };
        let (up, down) = (self.key(up), self.key(down));
        let begin = self.body.ops.len();
        let end = match (written, by) {
            (Some(n), _) => {
                self.emit(Op::Load(counter));
                self.emit(Op::Load(bound));
                self.emit(Op::Binary(if n > 0 { up } else { down }));
                self.emit(Op::BranchFalse(0))
            }
            (None, by) => {
                // The sign of the step chooses the direction on each turn.
                self.emit(Op::Load(by.expect("a step read above")));
                self.emit(Op::Int(0));
                let above = self.key(">");
                self.emit(Op::Binary(above));
                let falling = self.emit(Op::BranchFalse(0));
                self.emit(Op::Load(counter));
                self.emit(Op::Load(bound));
                self.emit(Op::Binary(up));
                let join = self.emit(Op::Jump(0));
                self.patch(falling);
                self.emit(Op::Load(counter));
                self.emit(Op::Load(bound));
                self.emit(Op::Binary(down));
                self.patch(join);
                self.emit(Op::BranchFalse(0))
            }
        };
        self.begin_loop_body();
        self.scoped_statements(&l.body)?;
        let lp = self.loops.pop().unwrap();
        for i in lp.continues {
            self.patch(i)
        }
        self.emit(Op::Load(counter));
        match (written, by) {
            (Some(n), _) => self.emit(Op::Int(n)),
            (None, by) => self.emit(Op::Load(by.expect("a step read above"))),
        };
        self.emit(Op::AddInt);
        self.emit(Op::Store(counter));
        self.emit(Op::Jump(begin));
        self.patch(end);
        for i in lp.breaks {
            self.patch(i)
        }
        self.live = counter;
        self.pop_scope();
        self.facts = entry;
        Ok(())
    }

    /// The slot that holds a range step of the run. A step of 0 would never
    /// end, and data can cause it, so it is a failure that can be caught.
    fn run_step(&mut self, step: &Expr) -> Result<usize> {
        let slot = self.slot()?;
        let kind = self.expr(step)?;
        self.cast(&kind, "int", Some(step))?;
        self.emit(Op::Store(slot));
        self.emit(Op::Load(slot));
        self.emit(Op::Int(0));
        let equal = self.key("==");
        self.emit(Op::Binary(equal));
        let moves = self.emit(Op::BranchFalse(0));
        let text = |text: &str| Expr {
            kind: E::Str(text.into()),
            start: step.start,
            end: step.end,
        };
        let fields = vec![
            ("type".to_owned(), text("Argument")),
            ("message".to_owned(), text("A range step cannot be 0")),
        ];
        let map = Expr {
            kind: E::Map(fields, vec![(step.start, step.end); 2]),
            start: step.start,
            end: step.end,
        };
        self.expr(&Expr {
            kind: E::Throw(Some(Box::new(map))),
            start: step.start,
            end: step.end,
        })?;
        self.emit(Op::Pop);
        self.patch(moves);
        Ok(slot)
    }

    // Resolve a function value: an `fn` expression, a shorthand such as
    // `.name`, a local function or a declared function's name.
    pub(super) fn function_value(&mut self, e: &Expr) -> Result<Option<Rc<Lambda>>> {
        // `App` stands for its values, although a factory holds its name.
        #[cfg(feature = "host")]
        if self.settings_block(e).is_some() {
            return Ok(None);
        }
        let found = match &e.kind {
            E::Fn(f) => Some(Rc::new(self.local_function(f, e.end - e.start)?)),
            E::Name(name) => match self.scopes.iter().rev().find_map(|s| s.get(name)) {
                Some(b) if b.kind == "#lambda" => Some(self.local_lambda(b.slot)?.clone()),
                Some(_) => None,
                None => self.cx.names[self.module]
                    .get(name.as_str())
                    .filter(|_| self.inline_constant(e).is_none())
                    .map(|&id| Rc::new(Lambda::declared(self.module, id))),
            },
            E::Property(receiver, name, false, _) => {
                let (owner, name) = match self.imported_variant(receiver, name) {
                    // `cards.Card.ui`, a function a block of another file lifted.
                    Some(lifted) => lifted,
                    None => {
                        let E::Name(alias) = &receiver.kind else {
                            return Ok(None);
                        };
                        if self.scopes.iter().any(|s| s.contains_key(alias)) {
                            return Ok(None);
                        }
                        match self.cx.modules[self.module].imports.get(alias) {
                            Some(&owner) => (owner, name.clone()),
                            // `Card.ui`, which a block of this file lifted.
                            None => (self.module, format!("{alias}.{name}")),
                        }
                    }
                };
                self.cx.names[owner]
                    .get(name.as_str())
                    .map(|&id| Rc::new(Lambda::declared(owner, id)))
            }
            _ => None,
        };
        if let Some(lambda) = &found
            && let Some((owner, id)) = lambda.declared
            && !self.value_keeps_the_rule(owner, id)
        {
            return Err(err(
                written::CODE,
                span(e),
                "This function takes SQL, so it is no value here. Call it by name",
            ));
        }
        // As a value it would be called with whatever a built-in, or another
        // function, gives it.
        #[cfg(feature = "host")]
        if let Some(lambda) = &found
            && let Some((owner, id)) = lambda.declared
            && self.hands_to_handlers(owner)
            && self.cx.may_take_function(owner, id)
        {
            let mut refusal = err(
                "KS_GRANT",
                span(e),
                "A package without handlers cannot take this function of a package that has them as a value. Call it by name",
            );
            self.cx.modules[self.module].wants(&mut refusal, vec![], &[("handlers", true)]);
            return Err(refusal);
        }
        // A value could be called from any file with any arguments, so a
        // constructor that takes private fields is never one.
        if let Some(lambda) = &found
            && let Some((owner, id)) = lambda.declared
            && self
                .cx
                .constructs(owner, id)
                .is_some_and(|record| !self.cx.program.rules[record].numbers.is_empty())
        {
            return Err(err(
                "KS_PRIVATE",
                span(e),
                "A struct with private fields has no constructor value. Call it by name",
            ));
        }
        Ok(found)
    }

    // `items->map(f)`, `->filter(f)`, `->count(f)` and `->sortBy(f, descending?)` expand
    // a resolved callback once, inside a loop over the receiver on the stack.
    // Any other function value is applied through its own frame.
    /// `countOf`, `indexOf` and `split` of a list run a check that they are
    /// given, as `filter` does. `None` when the argument is a value to find.
    pub(super) fn checked_search(
        &mut self,
        t: &str,
        name: &str,
        args: &[Arg],
    ) -> Result<Option<String>> {
        let Some(first) = args.first() else {
            return Ok(None);
        };
        if !self.is_check(&first.value)? {
            return Ok(None);
        }
        match name {
            "countOf" => self.callback_method(t, "count", args).map(Some),
            "split" => self.callback_method(t, "#split", args).map(Some),
            // The answers of the check are searched for `true`, so `last`
            // means what it does for a value.
            _ => {
                self.callback_method(t, "#found", &args[..1])?;
                let mut wanted = args.to_vec();
                wanted[0].value.kind = E::Bool(true);
                let given = self.builtin_args("list", name, &wanted)?;
                let key = self.key(name);
                self.emit(Op::Method(key as u32, given.count as u32));
                Ok(Some("int".into()))
            }
        }
    }

    // Whether a value is known to be a function while the script is compiled.
    pub(super) fn is_check(&mut self, e: &Expr) -> Result<bool> {
        if let E::Name(name) = &e.kind
            && self.scopes.iter().any(|scope| scope.contains_key(name))
        {
            let kind = self.find(name)?.kind.clone();
            let dynamic = self
                .cx
                .underlying(&kind)
                .split('|')
                .any(|part| part.trim_end_matches('?') == "any");
            return Ok(kind == "#lambda" || !dynamic && self.callable(&kind));
        }
        Ok(matches!(e.kind, E::Fn(_)) || self.function_value(e)?.is_some())
    }

    /// The element of a list whose values `plus` adds up.
    pub(super) fn summed(&self, list: &str) -> Option<String> {
        let item = list.strip_suffix("[]")?;
        let id = rule_id(item).filter(|_| !item.ends_with('?'))?;
        self.cx.method_of(self.module, id, "plus")?;
        Some(item.to_owned())
    }

    /// `items->sum()` of a list of such structs, on the stack: the items added
    /// by their `plus` from the first one, or `null` for none.
    pub(super) fn struct_sum(&mut self, t: &str, item: &str, at: &Expr) -> Result<String> {
        self.scopes.push(HashMap::new());
        let start = self.live;
        self.cast(t, "list", None)?;
        let items = self.slot()?;
        self.emit(Op::Store(items));
        let (counter, bound, total) = (self.slot()?, self.slot()?, self.slot()?);
        let next = self.bind("#summed", item.into(), false)?;
        self.emit(Op::Load(items));
        let length = self.key("length");
        self.emit(Op::Field(length, false));
        self.emit(Op::Store(bound));
        self.emit(Op::Null);
        self.emit(Op::Store(total));
        self.emit(Op::Int(0));
        self.emit(Op::Store(counter));
        let begin = self.body.ops.len();
        let end = self.emit(Op::RangeEnd(counter as u32, bound as u32, 0));
        self.emit(Op::Load(items));
        self.emit(Op::Load(counter));
        self.emit(Op::Index);
        self.emit(Op::Store(next));
        // The first item starts the total.
        self.emit(Op::Load(counter));
        self.emit(Op::Int(0));
        let equal = self.key("==");
        self.emit(Op::Binary(equal));
        let rest = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(next));
        let started = self.emit(Op::Jump(0));
        self.patch(rest);
        self.emit(Op::Load(total));
        let placeholder = |kind| Expr {
            kind,
            start: at.start,
            end: at.end,
        };
        let held = placeholder(E::Null);
        let other = placeholder(E::Name("#summed".into()));
        let sum = self.struct_operator(item, "+", &held, &other)?;
        let sum = sum.ok_or_else(|| err("KS_TYPE", self.at, "sum needs plus"))?;
        self.cast(&sum, item, None)?;
        self.patch(started);
        self.emit(Op::Store(total));
        let advance = self.emit(Op::Advance(counter as u32, bound as u32, 0));
        self.emit(Op::Jump(begin));
        self.patch(end);
        self.patch(advance);
        self.emit(Op::Load(total));
        self.clear_from(start);
        self.live = start;
        self.pop_scope();
        Ok(format!("{item}?"))
    }

    /// `items->max()` and `->min()` without a key: each item is its own.
    pub(super) fn extreme(&mut self, t: &str, name: &str) -> Result<String> {
        self.cast(t, "list", None)?;
        let start = self.live;
        let items = self.slot()?;
        self.emit(Op::Store(items));
        self.best(items, items, name);
        self.clear_from(start);
        self.live = start;
        Ok("any".into())
    }

    fn best(&mut self, items: usize, keys: usize, name: &str) {
        self.emit(Op::Load(items));
        self.emit(Op::Load(keys));
        self.emit(Op::Bool(name == "max"));
        let best = self.key("#best");
        self.emit(Op::Method(best as u32, 2));
    }

    pub(super) fn callback_method(&mut self, t: &str, name: &str, args: &[Arg]) -> Result<String> {
        // A failure of the call as a whole is told at the call, not at the
        // last thing that its function does.
        let at = self.at;
        let extreme = matches!(name, "max" | "min");
        let most = if name == "sortBy" { 2 } else { 1 };
        if args.is_empty() || args.len() > most {
            return Err(err(
                "KS_METHOD",
                self.at,
                "Unknown method or wrong argument count",
            ));
        }
        if args[0].label.is_some() {
            return Err(err(
                "KS_LABEL",
                (args[0].start, args[0].end),
                "Expected a positional function",
            ));
        }
        let inline = self.function_value(&args[0].value)?;
        let underlying = self.cx.underlying(t).into_owned();
        let base = underlying.trim_end_matches('?');
        let element = base.strip_suffix("[]").unwrap_or("any").to_owned();
        let result = if extreme {
            "any".to_owned()
        } else if name == "count" {
            "int".to_owned()
        } else if !matches!(name, "map" | "#found" | "#split") && base.ends_with("[]") {
            base.to_owned()
        } else {
            "list".to_owned()
        };
        // The callback repeats for each item.
        if let Some(lambda) = &inline {
            self.forget_assigned(&lambda.function.body);
        }
        let start = self.live;
        self.cast(t, "list", None)?;
        let items = self.slot()?;
        self.emit(Op::Store(items));
        // A function value held in a binding or returned by a call runs
        // through its own frame. Check its kind before the loop.
        let callback = match inline {
            Some(lambda) => Callback::Inline(lambda),
            None => {
                let kind = self.expr(&args[0].value)?;
                if !self.callable(&kind) {
                    return Err(err(
                        "KS_ARGUMENT",
                        (args[0].start, args[0].end),
                        "Expected a function, such as fn(x) => x or .name",
                    ));
                }
                let slot = self.slot()?;
                self.emit(Op::Store(slot));
                Callback::Value(slot)
            }
        };
        let out = self.slot()?;
        self.emit(Op::List(0));
        self.emit(Op::Store(out));
        let (counter, bound, item) = (self.slot()?, self.slot()?, self.slot()?);
        self.emit(Op::Load(items));
        let length = self.key("length");
        self.emit(Op::Field(length, false));
        self.emit(Op::Store(bound));
        self.emit(Op::Int(0));
        self.emit(Op::Store(counter));
        let push = self.key("push");
        let begin = self.body.ops.len();
        let end = self.emit(Op::RangeEnd(counter as u32, bound as u32, 0));
        self.emit(Op::Load(items));
        self.emit(Op::Load(counter));
        self.emit(Op::Index);
        self.emit(Op::Store(item));
        let mut skip = None;
        if name == "filter" || name == "count" {
            let kind = self.callback(&callback, item, &element)?;
            self.boolean(&kind, &args[0].value)?;
            skip = Some(self.emit(Op::BranchFalse(0)));
            self.emit(Op::Load(out));
            self.emit(Op::Load(item));
        } else {
            // Map collects results. sortBy collects one key per item, and a
            // search one answer of its check per item.
            self.emit(Op::Load(out));
            let kind = self.callback(&callback, item, &element)?;
            if name.starts_with('#') {
                self.boolean(&kind, &args[0].value)?;
            }
        }
        self.emit(Op::Method(push as u32, 1));
        self.emit(Op::Store(out));
        if let Some(skip) = skip {
            self.patch(skip);
        }
        let advance = self.emit(Op::Advance(counter as u32, bound as u32, 0));
        self.emit(Op::Jump(begin));
        self.patch(end);
        self.patch(advance);
        if extreme {
            self.at = at;
            self.best(items, out, name);
        } else if name == "sortBy" {
            self.emit(Op::Load(items));
            self.emit(Op::Load(out));
            self.descending(args.get(1))?;
            self.at = at;
            let sort = self.key("#sortBy");
            self.emit(Op::Method(sort as u32, 2));
        } else if name == "#split" {
            self.emit(Op::Load(items));
            self.emit(Op::Load(out));
            let split = self.key("#splitBy");
            self.emit(Op::Method(split as u32, 1));
        } else {
            self.emit(Op::Load(out));
            if name == "count" {
                // Count the kept items rather than returning them.
                self.emit(Op::Field(length, false));
            }
        }
        self.clear_from(start);
        self.live = start;
        Ok(result)
    }

    /// `text->replace(pattern, fn(m) => ..)` with both on the stack. Some
    /// thousand matches are found at a time, because a list has a limit and a
    /// text has none for its matches. Answers the kind of `with`,
    /// which is then on the stack too, when it is no function.
    pub(super) fn replace_each(&mut self, element: &str, with: &Expr) -> Result<Option<String>> {
        let mut inline = self.function_value(with)?;
        // A result of another type is refused where it is written.
        if let Some(lambda) = inline.as_mut().and_then(Rc::get_mut)
            && lambda.declared.is_none()
        {
            let result = &mut lambda.function.result;
            result.get_or_insert_with(|| "string".into());
        }
        if let Some(lambda) = &inline {
            self.forget_assigned(&lambda.function.body);
        }
        let start = self.live;
        let callback = match inline {
            Some(lambda) => Callback::Inline(lambda),
            None => {
                let kind = self.expr(with)?;
                if !self.callable(&kind) {
                    return Ok(Some(kind));
                }
                let slot = self.slot()?;
                self.emit(Op::Store(slot));
                Callback::Value(slot)
            }
        };
        let (pattern, text, items) = (self.slot()?, self.slot()?, self.slot()?);
        self.emit(Op::Store(pattern));
        self.emit(Op::Store(text));
        let (out, done, state) = (self.slot()?, self.slot()?, self.slot()?);
        let empty = self.key("");
        self.emit(Op::String(empty));
        self.emit(Op::Store(done));
        self.emit(Op::Int(0));
        self.emit(Op::Store(state));
        let round = self.body.ops.len();
        self.emit(Op::Load(text));
        self.emit(Op::Load(pattern));
        self.emit(Op::Load(state));
        let find = self.key("#round");
        self.emit(Op::Method(find as u32, 2));
        self.emit(Op::Store(items));
        self.emit(Op::List(0));
        self.emit(Op::Store(out));
        let (counter, bound, item) = (self.slot()?, self.slot()?, self.slot()?);
        self.emit(Op::Load(items));
        let length = self.key("length");
        self.emit(Op::Field(length, false));
        self.emit(Op::Store(bound));
        // The first item is where the next round starts.
        self.emit(Op::Int(1));
        self.emit(Op::Store(counter));
        let begin = self.body.ops.len();
        let end = self.emit(Op::RangeEnd(counter as u32, bound as u32, 0));
        self.emit(Op::Load(items));
        self.emit(Op::Load(counter));
        self.emit(Op::Index);
        self.emit(Op::Store(item));
        self.emit(Op::Load(out));
        let kind = self.callback(&callback, item, element)?;
        self.cast(&kind, "string", None)?;
        let push = self.key("push");
        self.emit(Op::Method(push as u32, 1));
        self.emit(Op::Store(out));
        let advance = self.emit(Op::Advance(counter as u32, bound as u32, 0));
        self.emit(Op::Jump(begin));
        self.patch(end);
        self.patch(advance);
        self.emit(Op::Load(text));
        self.emit(Op::Load(items));
        self.emit(Op::Load(out));
        self.emit(Op::Load(done));
        self.emit(Op::Load(state));
        let join = self.key("#replaced");
        self.emit(Op::Method(join as u32, 4));
        self.emit(Op::Store(done));
        self.emit(Op::Load(items));
        self.emit(Op::Int(0));
        self.emit(Op::Index);
        self.emit(Op::Store(state));
        self.emit(Op::Load(state));
        self.emit(Op::Int(0));
        let less = self.key("<");
        self.emit(Op::Binary(less));
        self.emit(Op::BranchFalse(round));
        self.emit(Op::Load(done));
        self.clear_from(start);
        self.live = start;
        Ok(None)
    }

    // Push the callback's result for the item in the given slot.
    fn callback(&mut self, callback: &Callback, item: usize, element: &str) -> Result<String> {
        match callback {
            Callback::Inline(lambda) => {
                self.emit(Op::Load(item));
                self.apply(lambda, element)
            }
            Callback::Value(slot) => {
                self.emit(Op::Load(*slot));
                self.emit(Op::Load(item));
                self.emit(Op::Apply(1));
                Ok("any".into())
            }
        }
    }

    // The optional `descending` flag, a labelled bool or a positional bool.
    fn descending(&mut self, arg: Option<&Arg>) -> Result<()> {
        let Some(arg) = arg else {
            self.emit(Op::Bool(false));
            return Ok(());
        };
        let at = (arg.start, arg.end);
        if let Some(label) = &arg.label {
            if label != "descending" {
                return Err(err("KS_LABEL", at, "Unknown method option"));
            }
        } else {
            self.refuse_listed(&arg.value, |word| word == "descending")?;
            let flag = match &arg.value.kind {
                E::Name(n) => Some((n, true)),
                E::Unary(op, v) if op == "not" => match &v.kind {
                    E::Name(n) => Some((n, false)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((n, on)) = flag
                && n == "descending"
                && !self.bound_word(n)
            {
                self.emit(Op::Bool(on));
                return Ok(());
            }
        }
        let t = self.expr(&arg.value)?;
        self.boolean(&t, &arg.value)
    }
}
