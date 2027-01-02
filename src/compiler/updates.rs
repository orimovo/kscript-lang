//! Method calls whose value is dropped. `names->push(x)` on its own line is
//! `names = names->push(x)`: a call that gives back the type it was called on
//! updates its `var`, whoever wrote the method. Where the result has nowhere to
//! go the build fails. `xs->pop()` shortens its `var` wherever it is written.
use super::*;

/// Built-in list methods whose items are not the receiver's items.
const RESHAPES: [&str; 7] = ["chunk", "flatten", "map", "pluck", "split", "window", "zip"];

/// What the declaration of a called function says about its result.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Back {
    /// The first argument's type.
    First,
    /// The function never returns a value.
    Nothing,
    /// It returns a value and declares no type for it.
    Undeclared,
    Other,
}

impl Back {
    pub(super) fn of(f: &Function, gives_value: impl Fn(&Function) -> bool) -> Self {
        let (first, back) = match &f.generic {
            Some(g) => (g.params.first(), g.result.as_ref()),
            None => (f.params.first().map(|p| &p.ty), f.result.as_ref()),
        };
        match back {
            None if gives_value(f) => Self::Undeclared,
            None => Self::Nothing,
            Some(t) if first.is_some_and(|f| echoes(f, t)) => Self::First,
            Some(_) => Self::Other,
        }
    }
}

/// Whether a result of type `back` can be the changed first argument.
pub(super) fn echoes(first: &str, back: &str) -> bool {
    // `accept(limit: int): int?` acts and reports, so `T?` for a `T` is not one.
    back != "any" && (first == back || first.strip_suffix('?') == Some(back))
}

/// A name for an error. Source is untrusted and a name can be long.
pub(super) fn short(name: &str) -> &str {
    &name[..name.floor_char_boundary(suggest::LONGEST)]
}

impl Context<'_> {
    /// Whether a function of the module `owner` can return a value.
    /// `=> save(x)` returns none when `save` does not.
    pub(super) fn gives_value(&self, owner: usize, f: &Function) -> bool {
        if let [
            Stmt {
                kind: S::Return(Some(value)),
                ..
            },
        ] = f.body.as_slice()
            && let E::Call(callee, _) = &value.kind
            && let E::Name(name) = &callee.kind
            && !f.params.iter().any(|p| p.name == *name)
            && let Some(&id) = self.names[owner].get(name.as_str())
        {
            let called = self.functions[id - 1].1;
            return called.result.is_some() || gives_value(&called.body);
        }
        gives_value(&f.body)
    }
}

/// Whether running `body` can return a value.
pub(super) fn gives_value(body: &[Stmt]) -> bool {
    body.iter().any(|s| match &s.kind {
        S::Return(value) => value.is_some(),
        S::If(branches, last) => {
            branches.iter().any(|(_, body)| gives_value(body)) || gives_value(last)
        }
        S::While(_, body) => gives_value(body),
        S::For(each) => gives_value(&each.body),
        S::Try(body, catches, last) => {
            gives_value(body) || catches.iter().any(|c| gives_value(&c.body)) || gives_value(last)
        }
        _ => crate::naming::arm_blocks(s).into_iter().any(gives_value),
    })
}

/// A call whose value its statement drops, while it is compiled.
pub(super) struct Dropped {
    /// The call is the whole statement, so an update has a place to go.
    alone: bool,
    /// The receiver's type, once known.
    receiver: Option<String>,
    /// It runs a built-in.
    builtin: bool,
    settled: bool,
    /// Nothing is left on the stack.
    stored: bool,
}

/// Dropped calls by the address of their node, which outlives the statement.
pub(super) type Drops = HashMap<usize, Dropped>;

pub(super) fn node(e: &Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

/// The calls that give `e` its value, when nothing reads that value.
fn drops(e: &Expr) -> Drops {
    let mut found = Drops::new();
    let mut pending = vec![(e, true)];
    while let Some((e, alone)) = pending.pop() {
        match &e.kind {
            E::Method(..) | E::Call(..) => {
                let call = Dropped {
                    alone,
                    receiver: None,
                    builtin: false,
                    settled: false,
                    stored: false,
                };
                found.insert(node(e), call);
            }
            E::Match(_, cases, fallback) => {
                pending.extend(cases.iter().map(|(_, value)| (value, false)));
                pending.extend(fallback.iter().map(|(_, value)| (&**value, false)));
            }
            E::Catch(value, _, fallback) => {
                pending.extend([(&**value, false), (&**fallback, false)]);
            }
            E::Ternary(_, yes, no) => pending.extend([(&**yes, false), (&**no, false)]),
            E::Safe(_, call) => pending.push((call, false)),
            E::Binary(a, op, b) => match op.as_str() {
                "??" => pending.extend([(&**a, false), (&**b, false)]),
                "and" | "or" | "&&" | "||" => pending.push((b, false)),
                _ => {}
            },
            _ => {}
        }
    }
    found
}

/// The bindings that the statement `e` may assign by a bare method call: its
/// own, the one behind `?->` and those of the arms of a `match`. Used before
/// types are known.
pub(super) fn may_update<'a>(e: &'a Expr, found: &mut Vec<&'a str>) {
    let receiver = match &e.kind {
        E::Method(target, ..) => target,
        E::Safe(receiver, call) if matches!(call.kind, E::Method(..)) => receiver,
        E::Match(_, cases, fallback) => {
            let arms = cases.iter().map(|(_, value)| value);
            for arm in arms.chain(fallback.iter().map(|(_, value)| &**value)) {
                may_update(arm, found);
            }
            return;
        }
        _ => return,
    };
    if let E::Name(root) = &receiver.kind {
        found.push(root);
    }
}

/// The binding and the steps under it, outermost first, that `e` reads.
pub(super) fn target(e: &Expr) -> (&Expr, Vec<&Expr>) {
    let (mut root, mut steps) = (e, vec![]);
    while let E::Index(from, _) | E::Property(from, _, false, _) = &root.kind {
        steps.push(root);
        root = from;
    }
    steps.reverse();
    (root, steps)
}

/// Whether `e` reads the binding `name` at the keys `path`, so that an
/// assignment there stores back what came from it. Only a key that is a
/// literal or a name is known to be the same one.
pub(super) fn reads(e: &Expr, name: &str, path: &[Expr]) -> bool {
    let (root, steps) = target(e);
    let same = |a: &Expr, b: &Expr| match (&a.kind, &b.kind) {
        (E::Str(a), E::Str(b)) | (E::Name(a), E::Name(b)) => a == b,
        (E::Int(a), E::Int(b)) => a == b,
        _ => false,
    };
    matches!(&root.kind, E::Name(root) if root == name)
        && steps.len() == path.len()
        && keys(&steps).iter().zip(path).all(|(a, b)| same(a, b))
}

fn keys(steps: &[&Expr]) -> Vec<Expr> {
    let key = |step: &&Expr| match &step.kind {
        E::Index(_, key) => (**key).clone(),
        E::Property(_, field, ..) => Expr {
            kind: E::Str(field.clone()),
            start: step.start,
            end: step.end,
        },
        _ => unreachable!("target() keeps only steps"),
    };
    steps.iter().map(key).collect()
}

#[derive(PartialEq)]
enum Gives {
    /// The receiver's own type.
    Same,
    /// A list of something else.
    Items,
    /// Something that may be a changed receiver under another type.
    Wider,
    /// The receiver is untyped, so nothing says what comes back.
    Unknown,
    Other,
}

/// Where the code of a call starts.
pub(super) struct Mark {
    ops: usize,
    checks: usize,
    #[cfg(any(feature = "host", feature = "parallel-exec"))]
    joins: usize,
    #[cfg(feature = "debug")]
    debug: (usize, usize, usize),
}

/// Whether an assignment to `to` takes a `from` although they differ: an int
/// for a float, and text for an email or the reverse.
fn takes(to: &str, from: &str) -> bool {
    to == "float" && from == "int"
        || text_native(to) && from == "string"
        || to == "string" && text_native(from)
}

impl Compiler<'_, '_> {
    /// Call before compiling the receiver of `call`.
    pub(super) fn call_mark(&self, call: &Expr, name: &str) -> Option<Mark> {
        if name != "pop" && !self.dropped.contains_key(&node(call)) {
            return None;
        }
        Some(self.mark())
    }

    /// Where the code stands, to take back what comes after.
    pub(super) fn mark(&self) -> Mark {
        Mark {
            ops: self.body.ops.len(),
            checks: self.self_checks.len(),
            #[cfg(any(feature = "host", feature = "parallel-exec"))]
            joins: self.body.joins.len(),
            #[cfg(feature = "debug")]
            debug: self.debug.as_ref().map_or((0, 0, 0), |d| {
                (d.statements.len(), d.locals.len(), d.handlers.len())
            }),
        }
    }

    pub(super) fn call_receiver(&mut self, call: &Expr, kind: &str) {
        if let Some(drop) = self.dropped.get_mut(&node(call)) {
            drop.receiver = Some(kind.to_owned());
        }
    }

    pub(super) fn rewind(&mut self, mark: &Mark) {
        self.body.ops.truncate(mark.ops);
        self.spans.truncate(mark.ops);
        self.self_checks.truncate(mark.checks);
        self.returned = (usize::MAX, Back::Other);
        #[cfg(any(feature = "host", feature = "parallel-exec"))]
        self.body.joins.truncate(mark.joins);
        #[cfg(feature = "debug")]
        if let Some(info) = &mut self.debug {
            info.statements.truncate(mark.debug.0);
            info.locals.truncate(mark.debug.1);
            info.handlers.truncate(mark.debug.2);
        }
    }

    fn gives(&self, receiver: &str, result: &str, reshapes: bool) -> Gives {
        if rule_id(receiver).is_some()
            && receiver.trim_end_matches('?') == result
            && !nullable(result)
        {
            return Gives::Same;
        }
        let (from, to) = (self.cx.underlying(receiver), self.cx.underlying(result));
        let from = from.trim_end_matches('?');
        if super::receiver(from) == "any" {
            return Gives::Unknown;
        }
        // An update never makes its binding null.
        if nullable(result) {
            return Gives::Other;
        }
        if super::receiver(from) == "list" && super::receiver(&to) == "list" {
            let item = |t: &str| t.strip_suffix("[]").unwrap_or("any").to_owned();
            return match !reshapes && item(from) == item(&to) {
                true => Gives::Same,
                false => Gives::Items,
            };
        }
        if rule_id(result).is_none() && from == to {
            Gives::Same
        } else {
            Gives::Other
        }
    }

    /// Whether a declared result may be a changed receiver under another type:
    /// any result that the written assignment could store or that could store
    /// the receiver.
    fn related(&self, receiver: &str, result: &str) -> bool {
        // `->hide()` and `->reveal()` give the same value.
        let plain = |t: &str| {
            t.trim_end_matches('?')
                .trim_start_matches("hidden ")
                .to_owned()
        };
        let (receiver, result) = (plain(receiver), plain(result));
        if result == "any" || result.split('|').any(|part| part == receiver) {
            return true;
        }
        if self.gives(&receiver, &result, false) != Gives::Other {
            return true;
        }
        let (from, to) = (self.cx.underlying(&receiver), self.cx.underlying(&result));
        let record = |t: &str| matches!(t, "map" | "tagged");
        // A refinement and its base, or two refinements of one base.
        if from == to && !record(&from) && *from != *UNION {
            return true;
        }
        if takes(&from, &to) {
            return true;
        }
        let (a, b) = (rule_id(&receiver), rule_id(&result));
        if record(&from) && record(&to) {
            let (Some(a), Some(b)) = (a, b) else {
                return true;
            };
            if self.fits(b, a) {
                return true;
            }
        }
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        self.stands(a, b) || self.stands(b, a)
    }

    /// Whether the record `from` has every field that `to` requires, with a
    /// type it takes. A record that requires nothing would match anything.
    fn fits(&self, from: usize, to: usize) -> bool {
        let rules = &self.cx.program.rules;
        let (from, to) = (&rules[from], &rules[to]);
        let mut required = to
            .fields
            .iter()
            .filter(|(name, _)| !name.starts_with('#') && !to.optional.contains(*name))
            .peekable();
        let same = |a: &str, b: &str| {
            let plain = |t: &str| {
                let t = t.trim_end_matches('?').trim_start_matches("hidden ");
                self.cx.underlying(t).into_owned()
            };
            let (a, b) = (plain(a), plain(b));
            a == b || a == "any" || b == "any" || takes(&b, &a)
        };
        required.peek().is_some()
            && required.all(|(name, kind)| from.fields.get(name).is_some_and(|k| same(k, kind)))
    }

    /// Whether a value of `from` can stand for `to`: a type it composes, a
    /// contract it meets, a union that holds it or an instance of its generic.
    fn stands(&self, from: usize, to: usize) -> bool {
        let rules = &self.cx.program.rules;
        let holds = |to: usize| {
            let name = |id: usize| rules[id].name.split('<').next();
            from == to
                || self
                    .cx
                    .traits(from, self.at)
                    .is_ok_and(|all| all.contains(&to))
                || self.cx.contract(&format!("#{to}")).is_some()
                    && self.cx.satisfies(self.module, from, to, self.at).is_ok()
                || rules[to].name.contains('<')
                    && name(from) == name(to)
                    && self.cx.owner_of(from) == self.cx.owner_of(to)
        };
        holds(to) || rules[to].base == UNION && self.cx.union_members(to).any(holds)
    }

    /// `rows[key()]->push(x)`: compile the keys once, first, so that compiling
    /// the path again never repeats them. Some once the call is compiled.
    pub(super) fn held_call(&mut self, call: &Expr) -> Result<Option<String>> {
        let E::Method(value, name, args, at) = &call.kind else {
            return Ok(None);
        };
        let pops = name == "pop" && args.is_empty();
        if !pops && !self.dropped.get(&node(call)).is_some_and(|d| d.alone) {
            return Ok(None);
        }
        let (root, steps) = target(value);
        let mutable = may_name(root)
            .and_then(|name| self.find(name).ok())
            .is_some_and(|b| b.mutable);
        if !mutable || keys(&steps).iter().all(simple) {
            return Ok(None);
        }
        let first = self.live;
        let (read, _) = self.held_keys(root, &steps)?;
        let held = Expr {
            kind: E::Method(Box::new(read), name.clone(), args.clone(), *at),
            start: call.start,
            end: call.end,
        };
        let moved = self.dropped.remove(&node(call));
        let dropped = moved.is_some();
        self.dropped.extend(moved.map(|drop| (node(&held), drop)));
        let kind = self.expr(&held)?;
        if dropped && let Some(mut drop) = self.dropped.remove(&node(&held)) {
            drop.settled = true;
            self.dropped.insert(node(call), drop);
        }
        self.release_keys(first);
        Ok(Some(kind))
    }

    /// The `var` a call writes, or why it cannot.
    pub(super) fn written(&mut self, root: &Expr, name: &str) -> Result<Binding> {
        let method = short(name);
        let binding = match &root.kind {
            E::Name(name) => {
                self.note_write(name);
                self.find(name).ok()
            }
            _ => None,
        };
        // The editor treats an update as a write of the binding.
        #[cfg(feature = "lsp")]
        if binding.is_some()
            && let Some(types) = &mut self.expression_types
            && types.updates.len() < 8192
        {
            types.updates.insert(root.start);
        }
        binding.filter(|b| b.mutable).ok_or_else(|| {
            let mut error = err(
                "KS_IMMUTABLE",
                self.at,
                &format!("->{method} changes the value it is called on, and this is not a var"),
            );
            error["method"] = json!(method);
            error["help"] = json!(if name == "pop" {
                text!("Call it on a var. To read the last item of any list, use ->last().")
            } else {
                text!("Call it on a var to update that var, or keep the result, as in let next = value->change().")
            });
            error
        })
    }

    fn unused(&self, name: &str, why: &str, help: &str) -> Value {
        let mut error = err("KS_UNUSED_RESULT", self.at, why);
        error["method"] = json!(name);
        error["help"] = json!(help);
        error
    }

    /// `call` reached a built-in on a receiver of type `t`, and its arguments
    /// are not compiled yet. Some once it is compiled in full.
    pub(super) fn builtin_update(
        &mut self,
        call: &Expr,
        t: &str,
        mark: &Mark,
    ) -> Result<Option<String>> {
        let E::Method(value, name, args, at) = &call.kind else {
            return Ok(None);
        };
        let (root, steps) = target(value);
        let binding = may_name(root).and_then(|name| self.find(name).ok());
        // Under a declared list, the item type is known though reading is not.
        let mut kind = t.to_owned();
        if super::receiver(t) == "any"
            && !steps.is_empty()
            && let Some(b) = &binding
            && let Some(found) = self.path_kind(b, steps.len())
        {
            kind = found;
        }
        let base = self.cx.underlying(&kind).into_owned();
        if name == "pop" && args.is_empty() && matches!(super::receiver(&base), "list" | "any") {
            if super::receiver(&base) == "any" {
                return Err(err(
                    "KS_TYPE",
                    self.at,
                    text!(
                        "->pop() needs a value known to be a list. Read it into a var declared as a list"
                    ),
                ));
            }
            return self.pop(root, &steps, &base, call, mark).map(Some);
        }
        let Some(drop) = self.dropped.get_mut(&node(call)) else {
            return Ok(None);
        };
        drop.receiver = Some(kind.clone());
        drop.builtin = true;
        let alone = drop.alone;
        let Some((.., result)) = crate::domain::methods()
            .find(|(recv, n, ..)| n == name && accepts_receiver(recv, &base))
        else {
            return Ok(None);
        };
        // The table names no item type, but these keep the receiver's items.
        let shape = super::receiver(&base);
        let result = match shape == result && matches!(shape, "list" | "map") {
            true => &base,
            false => result,
        };
        if steps.is_empty()
            || !alone
            || self.gives(&kind, result, RESHAPES.contains(&name.as_str())) != Gives::Same
        {
            return Ok(None);
        }
        // Compile `rows[i]->push(x)` as `rows[i] = rows[i]->push(x)`, with each
        // key evaluated once and before the read.
        let binding = self.written(root, name)?;
        self.rewind(mark);
        let first = self.live;
        let (read, path) = self.held_keys(root, &steps)?;
        let value = Expr {
            kind: E::Method(Box::new(read), name.clone(), args.clone(), *at),
            start: call.start,
            end: call.end,
        };
        self.assign_path(&binding, "", &path, "=", &value)?;
        self.release_keys(first);
        if let Some(drop) = self.dropped.get_mut(&node(call)) {
            drop.settled = true;
            drop.stored = true;
        }
        Ok(Some(kind))
    }

    /// `xs->pop()`: the last item, after storing the list without it. An empty
    /// list fails as `xs[xs.length - 1]` does, and stays as it was.
    fn pop(
        &mut self,
        root: &Expr,
        steps: &[&Expr],
        base: &str,
        call: &Expr,
        mark: &Mark,
    ) -> Result<String> {
        let binding = self.written(root, "pop")?;
        self.rewind(mark);
        let first = self.live;
        let (read, path) = self.held_keys(root, steps)?;
        let site = |kind| Expr {
            kind,
            start: call.start,
            end: call.end,
        };
        let length = site(E::Property(
            Box::new(read.clone()),
            "length".into(),
            false,
            call.start,
        ));
        let last = site(E::Binary(
            Box::new(length),
            "-".into(),
            Box::new(site(E::Int(1))),
        ));
        let item = site(E::Index(Box::new(read.clone()), Box::new(last.clone())));
        self.expr(&item)?;
        let rest = Arg {
            label: None,
            value: last,
            start: call.start,
            end: call.end,
        };
        let rest = site(E::Method(
            Box::new(read),
            "take".into(),
            vec![rest],
            call.start,
        ));
        if path.is_empty() {
            let kind = self.expr(&rest)?;
            self.updating = Some(binding.slot);
            let name = may_name(root).unwrap_or_default();
            let stored = self.assign_binding(name, &binding, &kind, &rest, None);
            self.updating = None;
            stored?;
        } else {
            self.assign_path(&binding, "", &path, "=", &rest)?;
        }
        self.release_keys(first);
        if let Some(drop) = self.dropped.get_mut(&node(call)) {
            drop.settled = true;
        }
        Ok(self.item_kind(base.strip_suffix("[]").unwrap_or("any")))
    }

    /// The read of a path and its keys, so that using both evaluates each key
    /// once. Ends with `release_keys`.
    fn held_keys(&mut self, root: &Expr, steps: &[&Expr]) -> Result<(Expr, Vec<Expr>)> {
        let mut path = keys(steps);
        self.scopes.push(HashMap::new());
        // Keys that only read a name cannot change one another.
        if !path.iter().all(simple) {
            for (index, key) in path.iter_mut().enumerate() {
                if matches!(key.kind, E::Str(_) | E::Int(_)) {
                    continue;
                }
                let kind = self.operand(key, true)?;
                let slot = self.slot()?;
                self.emit(Op::Store(slot));
                let name = format!("#key{index}");
                key.kind = E::Name(name.clone());
                self.scopes.last_mut().unwrap().insert(
                    name,
                    Binding {
                        listed: None,
                        written: false,
                        task: false,
                        slot,
                        kind,
                        mutable: false,
                        model: None,
                        #[cfg(feature = "debug")]
                        start_pc: self.body.ops.len(),
                    },
                );
            }
        }
        let mut read = root.clone();
        for (step, key) in steps.iter().zip(&path) {
            let from = Box::new(read);
            read = Expr {
                kind: match &step.kind {
                    E::Property(_, field, optional, at) => {
                        E::Property(from, field.clone(), *optional, *at)
                    }
                    _ => E::Index(from, Box::new(key.clone())),
                },
                start: step.start,
                end: step.end,
            };
        }
        Ok((read, path))
    }

    fn release_keys(&mut self, first: usize) {
        // Not `pop_scope`: a debugger must not list the keys.
        self.scopes.pop();
        self.clear_from(first);
        self.live = first;
    }

    /// Store the value on the stack in a whole binding, checked as `value`.
    pub(super) fn assign_binding<'e>(
        &mut self,
        name: &str,
        b: &Binding,
        actual: &str,
        value: impl Into<Option<&'e Expr>>,
        model: Option<queries::Model>,
    ) -> Result<()> {
        self.cast(actual, &b.kind, value.into())?;
        self.give_model(name, model)?;
        // A method was called on it, so the binding still holds a value.
        let present = (b.slot, String::new());
        let held =
            matches!(self.updating, Some(slot) if slot == b.slot) && self.facts.contains(&present);
        self.emit(Op::Store(b.slot));
        self.forget(b.slot);
        self.assigned.push(b.slot);
        // An inlined function runs where it is called, so only
        // a direct assignment can prove the binding present.
        if held
            || self.expanding == 0
                && !nullable(actual)
                && !matches!(actual, "null" | "any" | "any?")
                && !actual.contains('|')
        {
            self.learn(Facts::from([present]));
        }
        Ok(())
    }

    /// The binding is given the rows of `model`. It keeps the one it had when
    /// that is the same, and else has none from here on.
    pub(super) fn give_model(&mut self, name: &str, model: Option<queries::Model>) -> Result<()> {
        let mut scopes = self.scopes.iter_mut().rev();
        let Some(b) = scopes.find_map(|scope| scope.get_mut(name)) else {
            return Ok(());
        };
        if b.model.is_none() || b.model == model {
            return Ok(());
        }
        b.model = None;
        let slot = b.slot;
        if self.held.contains(&slot) {
            return Err(err(
                "KS_TYPE",
                self.at,
                &format!(
                    "A function was made while {name} held these rows. Keep them in a let, or give other rows a new name"
                ),
            ));
        }
        // A loop that already read it would do so again after this.
        let read = |l: &Loop| slot < l.first_local && self.leaned[l.mark..].contains(&slot);
        if self.loops.iter().any(read) {
            return Err(err(
                "KS_TYPE",
                self.at,
                &format!("{name} is used as these rows in this loop. Give other rows a new name"),
            ));
        }
        Ok(())
    }

    /// `e` is compiled as `kind`. If its value is dropped, store it or refuse.
    pub(super) fn settle(&mut self, e: &Expr, kind: &str) -> Result<()> {
        let Some(drop) = self.dropped.get(&node(e)).filter(|d| !d.settled) else {
            return Ok(());
        };
        // `returned` is about the last call emitted.
        let back = match self.returned {
            (end, back) if end == self.body.ops.len() => back,
            _ => Back::Other,
        };
        let (alone, builtin) = (drop.alone, drop.builtin);
        let E::Method(value, name, ..) = &e.kind else {
            if back == Back::First {
                let mut error = self.unused(
                    "",
                    text!("This function gives back its first argument's type, and the result is dropped"),
                    text!("Assign the result, as in value = change(value)."),
                );
                error.as_object_mut().unwrap().remove("method");
                if let E::Call(callee, _) = &e.kind
                    && let Some(name) = dotted(callee)
                {
                    error["function"] = json!(short(&name));
                }
                return Err(error);
            }
            return Ok(());
        };
        let name = short(name);
        let Some(receiver) = drop.receiver.clone() else {
            return Ok(());
        };
        if back == Back::Nothing {
            return Ok(());
        }
        if back == Back::Undeclared {
            return Err(self.unused(
                name,
                &format!(
                    "->{name} declares no result type, so this cannot tell if it updates the value"
                ),
                "Declare the method's result type, give it a { } body that returns nothing, or assign the result.",
            ));
        }
        let reshapes = builtin && RESHAPES.contains(&name);
        let gives = match self.gives(&receiver, kind, reshapes) {
            // A contract holds a struct, never plain data.
            _ if !builtin
                && kind.trim_end_matches('?') == "map"
                && self.cx.contract(&receiver).is_some() =>
            {
                Gives::Other
            }
            // Plain data that only running could check against the record.
            Gives::Same if !builtin && rule_id(&receiver).is_some() && kind == "map" => {
                Gives::Wider
            }
            // A built-in that may give anything, such as `get`, changes nothing.
            Gives::Other if !(builtin && kind == "any") && self.related(&receiver, kind) => {
                Gives::Wider
            }
            gives => gives,
        };
        match gives {
            Gives::Wider => {
                return Err(self.unused(
                    name,
                    &format!("->{name} may give back a changed value under another type, and it is dropped"),
                    text!("Assign the result, or declare the method to return the receiver's own type."),
                ));
            }
            Gives::Other => return Ok(()),
            // The table names no item type for a built-in that keeps items.
            Gives::Items if reshapes || !builtin => {
                return Err(self.unused(
                    name,
                    &format!("->{name} gives a list of other items, and the result is dropped"),
                    text!(
                        "Assign the result to a new binding. To run code for each item, use for."
                    ),
                ));
            }
            Gives::Unknown => {
                return Err(self.unused(
                    name,
                    &format!("The type of this value is not known, so ->{name} cannot update it"),
                    text!("Assign the result, as in value = value->change(), or declare the type of the value."),
                ));
            }
            _ => {}
        }
        let (root, steps) = target(value);
        let binding = self.written(root, name)?;
        if !alone {
            return Err(self.unused(
                name,
                &format!("->{name} updates a var only as a statement of its own"),
                text!("Move the call to its own line, or assign the result."),
            ));
        }
        if !steps.is_empty() {
            return Err(err("KS_TYPE", self.at, REBUILD));
        }
        // The verb of a query gives back a query of the same model, as does a
        // method that says it returns `X.Query`.
        let said = self.query_result.filter(|(at, _)| *at == span(e));
        let model = said.map(|(_, model)| model).or(self.result_model);
        self.updating = Some(binding.slot);
        let name = may_name(root).unwrap_or_default();
        let stored = self.assign_binding(name, &binding, kind, e, model);
        self.updating = None;
        stored?;
        if let Some(drop) = self.dropped.get_mut(&node(e)) {
            drop.settled = true;
            drop.stored = true;
        }
        Ok(())
    }

    pub(super) fn expression_statement(&mut self, e: &Expr) -> Result<()> {
        // `names?->push(x)` alone on a line updates a var as `->` does.
        if let E::Safe(receiver, call) = &e.kind
            && place(receiver)
            && let E::Method(_, name, args, at) = &call.kind
        {
            let node = |kind| Expr {
                kind,
                start: e.start,
                end: e.end,
            };
            let null = node(E::Null);
            let present = E::Binary(receiver.clone(), "!=".into(), Box::new(null));
            let call = E::Method(receiver.clone(), name.clone(), args.clone(), *at);
            let call = Stmt {
                kind: S::Expr(node(call)),
                start: e.start,
                end: e.end,
            };
            return self.statements(&[Stmt {
                kind: S::If(vec![(node(present), vec![call])], vec![]),
                start: e.start,
                end: e.end,
            }]);
        }
        // A local function in the arguments has statements of its own.
        let outer = std::mem::replace(&mut self.dropped, drops(e));
        self.place = Some((node(e), true));
        self.expr(e)?;
        let inner = std::mem::replace(&mut self.dropped, outer);
        if !inner.get(&node(e)).is_some_and(|d| d.stored) {
            self.emit(Op::Pop);
        }
        Ok(())
    }

    /// A last expression that leaves its value to be shown, unless it updates a
    /// `var`. With `show` it is an expression alone, which drops nothing.
    #[cfg(all(feature = "host", feature = "ide"))]
    pub(super) fn shown_statement(&mut self, e: &Expr, show: bool) -> Result<Option<String>> {
        let found = if show { Drops::new() } else { drops(e) };
        let outer = std::mem::replace(&mut self.dropped, found);
        let kind = self.expr(e);
        let inner = std::mem::replace(&mut self.dropped, outer);
        let stored = inner.get(&node(e)).is_some_and(|d| d.stored);
        kind.map(|kind| (!stored).then_some(kind))
    }
}

/// Whether `e` only makes a value: nothing in it can fail or be noticed. An
/// index, a field, a call or arithmetic on names can stop the run, so a line
/// of one is kept. A bare `null` says "do nothing" on purpose.
pub(super) fn idle(e: &Expr) -> bool {
    !matches!(e.kind, E::Null) && quiet(e)
}

fn quiet(e: &Expr) -> bool {
    match &e.kind {
        E::Null | E::Bool(_) | E::Int(_) | E::Float(_) | E::Str(_) | E::Handle(_) => true,
        E::Duration(_) | E::Money(_) | E::Regex(_) | E::Route(..) | E::Name(_) | E::Fn(_) => true,
        E::Interpolate(parts) | E::List(parts) => parts.iter().all(quiet),
        E::Map(entries, _) => entries.iter().all(|(_, value)| quiet(value)),
        E::Unary(op, x) => matches!(op.as_str(), "-" | "+" | "not") && quiet(x),
        E::Binary(a, op, b) => {
            matches!(op.as_str(), "==" | "!=" | "===" | "!==" | "??") && quiet(a) && quiet(b)
        }
        E::Ternary(a, b, c) => quiet(a) && quiet(b) && quiet(c),
        _ => false,
    }
}

/// A name or a path of fields and simple keys, which reads the same twice.
fn place(e: &Expr) -> bool {
    match &e.kind {
        E::Name(_) => true,
        E::Property(of, ..) => place(of),
        E::Index(of, key) => simple(key) && place(of),
        _ => false,
    }
}

/// A key that costs nothing to compile again and changes nothing.
pub(super) fn all_simple(steps: &[&Expr]) -> bool {
    keys(steps).iter().all(simple)
}

fn simple(key: &Expr) -> bool {
    matches!(key.kind, E::Str(_) | E::Int(_) | E::Name(_))
}

fn may_name(root: &Expr) -> Option<&str> {
    match &root.kind {
        E::Name(name) => Some(name),
        _ => None,
    }
}
