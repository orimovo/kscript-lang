//! A built-in never stands in for a type's own method. Where the type of a value
//! is not written, the call picks when it runs: the value's own method if it is
//! of a type that has one, else the built-in. Where the type is written and the
//! method cannot be called from here, `check` says so.
use super::*;

/// In the second place of `Op::Unwritten`: the end of a pick.
const END: u32 = u32::MAX;
/// The same, before the call that a pick makes.
pub(super) const PICKED_CALL: u32 = u32::MAX - 1;

/// Each branch of a pick compiles its arguments again, so picks among arguments
/// multiply. This is the most times any one call is compiled for them: eight
/// nested where one type has the method, four where three do.
const MOST_COPIES: usize = 256;

/// The methods of a map that a struct takes too, so that one of the same name
/// is easy to mean and get.
const NAMED_ALIKE: [&str; 13] = [
    "contains", "entries", "get", "has", "isEmpty", "keys", "merge", "remove", "set", "sortKeys",
    "toString", "type", "values",
];

/// Whether `value` is only constants, names, written-out functions and lists
/// and maps of these, so that building it calls nothing.
fn runs_nothing(value: &Expr) -> bool {
    match &value.kind {
        E::Null | E::Bool(_) | E::Int(_) | E::Float(_) | E::Str(_) | E::Name(_) => true,
        E::Duration(_) | E::Money(_) => true,
        E::List(items) => items.iter().all(runs_nothing),
        E::Map(items, _) => items.iter().all(|(_, value)| runs_nothing(value)),
        // A type written on each side takes nothing from the parameter.
        E::Fn(f) => f.result.is_some() && f.params.iter().all(|p| p.ty != "any"),
        _ => false,
    }
}

/// A pick as the check of its result needs it: the call written, where it
/// ends, and for each method the jump out of its branch and the words that say
/// which method ran and what it gives.
pub(super) struct OwnResult {
    node: usize,
    end: usize,
    jumps: Vec<(usize, usize)>,
}

/// A pick as emitted: its body, the ops it covers, the method and its name.
struct Pick {
    body: usize,
    start: usize,
    end: usize,
    method: usize,
    name: usize,
    /// Where the mark of its call stands.
    call: Option<usize>,
}

/// What a call may change before it fails.
struct Before {
    mark: updates::Mark,
    live: usize,
    scopes: usize,
    regions: usize,
    caught: usize,
    loops: usize,
    expanding: usize,
    lambda_depth: usize,
    catching: bool,
    deferred: usize,
    closures: usize,
    parallel: usize,
    kept: usize,
}

impl Context<'_> {
    /// Whether the type `id` declares the method `name`, itself or by `with`.
    fn declares(&self, id: usize, name: &str) -> bool {
        let Some(decl) = self.declarations.get(id).filter(|d| !d.name.is_empty()) else {
            return false;
        };
        let key = format!("#{}.{name}", decl.name);
        self.names[self.owner_of(id)].contains_key(key.as_str())
            || self.stamped.contains_key(&(id, name.to_owned()))
    }

    /// The method `name` of the type `id` and its module, whatever imports.
    fn own_method(&self, id: usize, name: &str) -> Option<(usize, usize)> {
        if let Some(&stamp) = self.stamped.get(&(id, name.to_owned())) {
            return Some(stamp);
        }
        let module = self.owner_of(id);
        let key = format!("#{}.{name}", self.declarations[id].name);
        let &method = self.names[module].get(key.as_str())?;
        (!self.self_only.contains(&method)).then_some((module, method))
    }

    /// Every type of the program that has a method `name`. A file that imports
    /// none of them can still be given their values.
    fn types_with(&self, name: &str) -> Vec<usize> {
        (0..self.declarations.len())
            .filter(|&id| self.base_of(id) == id && self.program.rules[id].base == "map")
            .filter(|&id| self.declares(id, name) && self.own_method(id, name).is_some())
            .collect()
    }

    /// A call where no type is written runs no method that needs a right. It
    /// fails instead of running the built-in, which the writer did not mean.
    /// Before the checks of rights, which then see no call of such a method.
    pub(super) fn resolve_picks(&mut self, sources: &[(String, Vec<Span>)]) {
        let picks = self.emitted_picks();
        #[cfg(feature = "host")]
        let needing = self.needing_a_right(sources, &picks);
        #[cfg(not(feature = "host"))]
        let (needing, _) = (HashSet::<usize>::new(), sources);
        self.note_names(&needing);
        // Nothing could take `this` back where the type is not written.
        let mut needing = needing;
        needing.extend(self.takes.iter().copied());
        let named = self.program.bodies.len();
        for pick in picks {
            let body = match pick.body.checked_sub(named) {
                Some(i) => &mut self.deferred[i].body,
                None => &mut self.program.bodies[pick.body],
            };
            if needing.contains(&pick.method) {
                let refused = Op::Unwritten(pick.method as u32, pick.name as u32);
                body.ops[pick.start..=pick.end].fill(refused);
            } else {
                let marks = [Some(pick.start), pick.call, Some(pick.end)];
                for at in marks.into_iter().flatten() {
                    body.ops[at] = Op::Jump(at + 1);
                }
            }
        }
    }

    /// Every pick in every body. One may stand among the arguments of another.
    fn emitted_picks(&self) -> Vec<Pick> {
        let named = self.program.bodies.iter();
        let bodies = named.chain(self.deferred.iter().map(|d| &d.body));
        let mut found = vec![];
        for (body, ops) in bodies.map(|body| &body.ops).enumerate() {
            let mut open: Vec<Pick> = vec![];
            for (at, op) in ops.iter().enumerate() {
                match *op {
                    Op::Unwritten(_, END) => {
                        if let Some(pick) = open.pop() {
                            found.push(Pick { end: at, ..pick });
                        }
                    }
                    // Its own arguments hold their picks before it.
                    Op::Unwritten(_, PICKED_CALL) => {
                        if let Some(pick) = open.last_mut() {
                            pick.call = Some(at);
                        }
                    }
                    Op::Unwritten(method, name) => open.push(Pick {
                        body,
                        start: at,
                        end: at,
                        method: method as usize,
                        name: name as usize,
                        call: None,
                    }),
                    _ => {}
                }
            }
        }
        found
    }

    /// The bodies that use a right, or lead to one that does. The method that
    /// a pick calls is left out: it runs only where it needs none.
    #[cfg(feature = "host")]
    fn needing_a_right(&self, sources: &[(String, Vec<Span>)], picks: &[Pick]) -> HashSet<usize> {
        use super::scoped::{FUNCTIONS, RIGHTS, reached};
        if picks.is_empty() {
            return HashSet::new();
        }
        let bodies = self.bodies(sources);
        // The arguments of a picked call run like any code. The call alone
        // is left out.
        let called: HashSet<(usize, usize)> = picks
            .iter()
            .filter_map(|pick| Some((pick.body, pick.call? + 1)))
            .collect();
        let skipped = &called;
        let outside = |body: usize| {
            let ops = bodies[body].1.ops.iter().enumerate();
            ops.filter(move |&(at, _)| !skipped.contains(&(body, at)))
                .map(|(_, &op)| op)
        };
        // What a package with no rights could not call.
        let guarded = |module: usize| {
            let m = &self.modules[module];
            !self.application(module)
                && (!crate::modules::Grants::default().covers(&m.grants)
                    || m.service_access
                    || m.listen_access
                    || m.host_adapter() && m.package() != Some("kscript/terminal"))
        };
        let mut implementations: HashMap<usize, Vec<usize>> = HashMap::new();
        for id in 0..bodies.len() {
            for op in outside(id) {
                match op {
                    Op::Attach(signature, body, _) => implementations
                        .entry(signature as usize)
                        .or_default()
                        .push(body as usize),
                    Op::Closure(body, _, _) => implementations
                        .entry(FUNCTIONS)
                        .or_default()
                        .push(body as usize),
                    _ => {}
                }
            }
        }
        let mut needing = HashSet::new();
        loop {
            let known = needing.len();
            for (id, &(module, _, _)) in bodies.iter().enumerate() {
                let any = |signature| {
                    let ids = implementations.get(&signature).into_iter().flatten();
                    ids.into_iter().any(|id| needing.contains(id))
                };
                let uses = |op: Op| match op {
                    // The compiler's own notes of a drawn page are no right.
                    Op::Host(k) => {
                        let name = &*self.program.strings[k];
                        self.application(module) && !matches!(name, "hostNote" | "hostSeal")
                            || RIGHTS.iter().any(|right| right.calls.contains(&name))
                    }
                    Op::Apply(_) => any(FUNCTIONS),
                    Op::Invoke(signature, _, _) => any(signature as usize),
                    op => reached(&op).is_some_and(|id| needing.contains(&id)),
                };
                if guarded(module)
                    || outside(id).any(uses)
                    || self.next.get(&id).is_some_and(|n| needing.contains(&n.id))
                {
                    needing.insert(id);
                }
            }
            if needing.len() == known {
                return needing;
            }
        }
    }

    /// Say at a method that has a built-in's name what a caller without its
    /// type gets.
    fn note_names(&mut self, needing: &HashSet<usize>) {
        for (module, names) in self.names.iter().enumerate() {
            let source = &self.modules[module];
            if !source.is_local() && module != 0 {
                continue;
            }
            for stmt in &source.stmts {
                let S::Fn(function) = &stmt.kind else {
                    continue;
                };
                let Some((_, name)) = function
                    .name
                    .strip_prefix('#')
                    .and_then(|n| n.split_once('.'))
                else {
                    continue;
                };
                let meant = NAMED_ALIKE.contains(&name)
                    && names
                        .get(function.name.as_str())
                        .is_some_and(|id| needing.contains(id));
                if !meant {
                    continue;
                }
                let text = source.source.get(stmt.start..stmt.end).unwrap_or_default();
                let start = stmt.start + text.find(name).unwrap_or_default();
                let message = format!(
                    "{name} has the name of a built-in and needs a right: callers without the type get the built-in"
                );
                let mut note = err("KS_BUILT_IN_NAME", (start, start + name.len()), &message);
                note["severity"] = "warning".into();
                note["file"] = json!(source.path.to_string_lossy());
                if !self.notes.contains(&note) {
                    self.notes.push(note);
                }
            }
        }
    }

    /// Give each checked value of a type that a call picks between its type.
    pub(super) fn mark_shapes(&mut self) {
        for id in 0..self.program.rules.len() {
            let base = self.base_of(id);
            if self.picked.contains(&base) {
                let closed = self.program.rules[id].shape & crate::values::CLOSED;
                self.program.rules[id].shape = closed | (base as u32 + 1);
            }
        }
        for &(twin, of) in &self.twins {
            self.program.rules[twin].shape = self.program.rules[of].shape;
        }
        // A struct that no call picks between is built as any other map.
        for op in self
            .program
            .bodies
            .iter_mut()
            .flat_map(|body| &mut body.ops)
        {
            if let Op::MapAs(n, k) = *op
                && self.program.rules[k as usize].shape == 0
            {
                *op = Op::Map(n as usize);
            }
        }
    }
}

impl Compiler<'_, '_> {
    /// Say where a value of no known type is asked for a method of a declared
    /// type that no pick covers: such a method is found through the type the
    /// receiver has where it is written.
    #[cold]
    #[inline(never)]
    pub(super) fn note_type_lost(&mut self, name: &str) {
        let module = &self.cx.modules[self.module];
        if self.module != 0 && !module.is_local() {
            return;
        }
        // A method is a function named `#Type.method`. A struct's is found
        // when the call runs, so only one of a `type` block can be lost.
        let (mut of, mut sure) = (None, "cannot");
        for (_, f) in &self.cx.functions {
            if let Some((owner, method)) = f.name.strip_prefix('#').and_then(|n| n.split_once('.'))
                && method == name
            {
                let declared = self.cx.declarations.iter().find(|d| d.name == owner);
                match declared.is_some_and(|d| d.base != "interface") {
                    true => of = of.or(Some(owner)),
                    false => sure = "may not",
                }
            }
        }
        let Some(of) = of else { return };
        // A built-in of the name answers in its place, and nothing else says so.
        let message = match built_in("any", name) || crate::domain::methods().any(|m| m.1 == name) {
            true => format!(
                "`{of}` has its own `{name}`. The type of this value is not known here, so the built-in `{name}` runs; give the value its type to call `{of}`'s"
            ),
            false => format!(
                "The type of this value is not known here, so `{name}` of `{of}` {sure} be found. Give the value its type, as in let value: {of} = .."
            ),
        };
        let mut note = err(TYPE_LOST, self.at, &message);
        note["severity"] = "warning".into();
        note["file"] = json!(module.path.to_string_lossy());
        if !self.cx.notes.contains(&note) {
            self.cx.notes.push(note);
        }
    }

    /// The types whose own `name` a call on `t` may run, when `t` does not
    /// give the method. Only a type that this file could write: any other
    /// value gets the built-in. `toJson` is written by the static type, as
    /// docs/language.md says, and `type` is what a value is asked for.
    pub(super) fn picks(&mut self, v: &Expr, t: &str, base: &str, name: &str) -> Vec<usize> {
        if matches!(name, "toJson" | "type") {
            return vec![];
        }
        let mut types: Vec<usize> = if let Some(id) = rule_id(t) {
            match self.cx.program.rules[id].base == UNION {
                true => self
                    .cx
                    .union_members(id)
                    .map(|of| self.cx.base_of(of))
                    .filter(|&of| self.cx.declares(of, name))
                    .collect(),
                // A written type whose file is not imported here.
                false => {
                    let of = self.cx.base_of(id);
                    let own = self.cx.declares(of, name);
                    own.then_some(of).into_iter().collect()
                }
            }
        } else if receiver(base) != "any" || self.path_type(v).is_some() {
            // Under a declared list or map the item has a written type,
            // though it reads as `any`.
            vec![]
        } else {
            self.cx.types_with(name)
        };
        // A method for composing types only is not one a value of `of` has.
        types.retain(|&of| self.could_write(of) && self.cx.own_method(of, name).is_some());
        crate::maps::sort(&mut types);
        types.dedup();
        types
    }

    /// Whether this file could write the type `of`: its own, one that another
    /// file of its package exports, or one that a package it imports exports.
    fn could_write(&self, of: usize) -> bool {
        let owner = self.cx.owner_of(of);
        if owner == self.module {
            return true;
        }
        let modules = self.cx.modules;
        let local = |m: usize| m == 0 || modules[m].is_local();
        let together =
            |a: usize, b: usize| local(a) && local(b) || modules[a].same_package(&modules[b]);
        self.cx.declarations[of].export
            && (together(owner, self.module)
                || (0..modules.len()).any(|file| {
                    together(file, self.module)
                        && modules[file].imports.values().any(|&to| to == owner)
                }))
    }

    /// The written type of the item at `v`, where its method `name` is called
    /// by it: a struct that declares one, or a union.
    pub(super) fn written_item(&self, v: &Expr, t: &str, name: &str) -> Option<String> {
        if rule_id(t).is_some() || receiver(&self.cx.underlying(t)) != "any" {
            return None;
        }
        let kind = self.path_type(v)?;
        let id = rule_id(&kind)?;
        let calls = self.cx.program.rules[id].base == UNION || self.cx.declares(id, name);
        calls.then(|| kind.trim_end_matches('?').to_owned())
    }

    /// The type that a declared list or map gives the item at `v`, though the
    /// item itself reads as `any`.
    fn path_type(&self, v: &Expr) -> Option<String> {
        let (root, steps) = updates::target(v);
        let E::Name(name) = &root.kind else {
            return None;
        };
        if steps.is_empty() {
            return None;
        }
        let binding = self.find(name).ok()?;
        self.path_kind(&binding, steps.len())
            .filter(|kind| receiver(&self.cx.underlying(kind)) != "any")
    }

    /// Emit a call that picks when it runs. The receiver is on the stack.
    pub(super) fn pick(&mut self, e: &Expr, t: &str, types: &[usize]) -> Result<String> {
        let outer = self.cx.pick_copies;
        let copies = outer.max(1).saturating_mul(types.len() + 1);
        if outer > 0 && copies > MOST_COPIES {
            let message = text!(
                "Calls on values with no written type are nested too deep. Give the value a type"
            );
            return Err(err("KS_LIMIT", self.at, message));
        }
        self.cx.pick_copies = copies;
        let picked = self.branches(e, t, types);
        self.cx.pick_copies = outer;
        picked
    }

    /// The branch of each type, then the built-in.
    fn branches(&mut self, e: &Expr, t: &str, types: &[usize]) -> Result<String> {
        let E::Method(v, name, args, at) = &e.kind else {
            unreachable!()
        };
        let method = updates::short(name);
        let first = self.live;
        let held = self.slot()?;
        self.emit(Op::Store(held));
        let (mut done, mut fits, mut hidden) = (vec![], false, false);
        let mut ran = vec![];
        for &of in types {
            let (_, method_id) = self.cx.own_method(of, method).unwrap_or_default();
            let before = self.mark();
            self.emit(Op::Load(held));
            self.emit(Op::IsStruct(of));
            let next = self.emit(Op::BranchFalse(0));
            // Which right the method needs is known once every body is.
            let word = self.key(method);
            self.emit(Op::Unwritten(method_id as u32, word as u32));
            let gives = match self.attempt(|c| c.call_own(of, method, args, held, v)) {
                Ok(kind) => kind,
                Err(mistake) if mistake["code"] == "KS_LIMIT" => return Err(mistake),
                Err(_) => {
                    self.rewind(&before);
                    continue;
                }
            };
            (fits, hidden) = (true, hidden || is_hidden(&gives));
            let owner = &self.cx.declarations[of].name;
            let words = format!("{owner}.{method} {}", self.spelled_member(&gives));
            self.cx.picked.insert(of);
            self.emit(Op::Unwritten(method_id as u32, END));
            self.emit(Op::Clear(held as u32, (held + 1) as u32));
            let out = self.emit(Op::Jump(0));
            done.push(out);
            ran.push((out, self.key(&words)));
            self.patch(next);
        }
        // The built-in, compiled from the receiver again where that only reads
        // a binding, so that it can still write to it.
        let (root, steps) = updates::target(v);
        let reads = matches!(root.kind, E::Name(_)) && updates::all_simple(&steps);
        let written;
        let plain = if reads {
            self.emit(Op::Clear(held as u32, (held + 1) as u32));
            e
        } else {
            let holder = "#receiver";
            let binding = Binding {
                listed: None,
                task: false,
                written: false,
                slot: held,
                kind: t.to_owned(),
                mutable: false,
                model: None,
                #[cfg(feature = "debug")]
                start_pc: self.body.ops.len(),
            };
            self.scopes
                .push(HashMap::from([(holder.to_owned(), binding)]));
            let read = Expr {
                kind: E::Name(holder.into()),
                start: v.start,
                end: v.end,
            };
            written = Expr {
                kind: E::Method(Box::new(read), name.clone(), args.clone(), *at),
                start: e.start,
                end: e.end,
            };
            &written
        };
        let outer = self.plain_call.replace(updates::node(plain));
        let built_in = self.attempt(|c| c.expression(plain));
        self.plain_call = outer;
        if !reads {
            self.scopes.pop();
        }
        match built_in {
            Ok(kind) => hidden |= is_hidden(&kind),
            // Wrong for every type and for the built-in too.
            Err(mistake) if !fits => return Err(mistake),
            Err(mistake) => self.refuse(mistake)?,
        }
        if !reads {
            self.emit(Op::Clear(held as u32, (held + 1) as u32));
        }
        for jump in done {
            self.patch(jump);
        }
        self.live = first;
        self.returned = (usize::MAX, updates::Back::Other);
        self.result_model = None;
        self.own_result = Some(OwnResult {
            node: updates::node(e),
            end: self.body.ops.len(),
            jumps: ran,
        });
        Ok(match hidden {
            true => "hidden any".into(),
            false => "any".into(),
        })
    }

    /// Where the check at `start` is all that follows a pick of `value`, give
    /// each method its own, so a failure says which of them ran. Inside
    /// `catch` the one check is left, to be made catchable.
    pub(super) fn name_picked(&mut self, start: usize, value: &Expr) {
        let Some(result) = self.own_result.take() else {
            return;
        };
        let [Op::Cast(kind)] = self.body.ops[start..] else {
            return;
        };
        if self.catching || result.end != start || result.node != updates::node(value) {
            return;
        }
        let span = self.spans[start];
        let mut ends = vec![self.emit(Op::Jump(0))];
        for (jump, words) in result.jumps {
            self.patch(jump);
            let pc = self.emit(Op::CastOwn(kind as u32, words as u32));
            self.spans[pc] = span;
            ends.push(self.emit(Op::Jump(0)));
        }
        for jump in ends {
            self.patch(jump);
        }
    }

    /// The method of the type `of` on the value in `held`, checked as that type.
    fn call_own(
        &mut self,
        of: usize,
        name: &str,
        args: &[Arg],
        held: usize,
        v: &Expr,
    ) -> Result<String> {
        let (owner, method) = self.cx.own_method(of, name).unwrap_or_default();
        self.emit(Op::Load(held));
        let own = format!("#{of}");
        self.picked_call = true;
        self.bind_call(owner, method, args, Some((&own, v)))
    }

    /// An argument of a picked call, and whether it was built as the
    /// parameter's type.
    pub(super) fn picked_argument(
        &mut self,
        value: &Expr,
        expected: &str,
    ) -> Result<(String, bool)> {
        if runs_nothing(value) {
            return Ok((self.expr_for(value, expected)?, true));
        }
        Ok((self.expr(value)?, false))
    }

    /// Whether the instructions from `start` check a value when they run.
    pub(super) fn checks_since(&self, start: usize) -> bool {
        self.body.ops[start..].iter().any(|op| {
            matches!(
                op,
                Op::Cast(_) | Op::CastChoice(_) | Op::Refine(..) | Op::Parse(_) | Op::Boundary(_)
            )
        })
    }

    /// A picked call runs only where its arguments fit with no run-time check.
    pub(super) fn fits_picked(&self, picked: bool, checks: bool) -> Result<()> {
        match picked && checks {
            true => Err(err("KS_TYPE", self.at, "Arguments do not fit")),
            false => Ok(()),
        }
    }

    /// Fail when the branch is taken: the call cannot be made from here.
    fn refuse(&mut self, mistake: Value) -> Result<()> {
        let code = mistake["code"].as_str().unwrap_or("KS_METHOD");
        if code == "KS_LIMIT" {
            return Err(mistake);
        }
        let code = self.key(code);
        self.emit(Op::Fail(code));
        Ok(())
    }

    /// Run `call`, and take back what it emitted if it fails.
    fn attempt(&mut self, call: impl FnOnce(&mut Self) -> Result<String>) -> Result<String> {
        let before = Before {
            mark: self.mark(),
            live: self.live,
            scopes: self.scopes.len(),
            regions: self.regions.len(),
            caught: self.caught.len(),
            loops: self.loops.len(),
            expanding: self.expanding,
            lambda_depth: self.lambda_depth,
            catching: self.catching,
            deferred: self.cx.deferred.len(),
            closures: self.cx.closures.len(),
            parallel: self.cx.parallel.len(),
            kept: self.kept.as_ref().map_or(0, Vec::len),
        };
        // Each branch is compiled for the same place.
        let place = (self.wanted.clone(), self.reads.clone(), self.placed.clone());
        let result = call(self);
        (self.wanted, self.reads, self.placed) = place;
        (self.model, self.receiver_model) = (None, None);
        if result.is_err() {
            self.rewind(&before.mark);
            self.live = before.live;
            self.scopes.truncate(before.scopes);
            self.regions.truncate(before.regions);
            self.caught.truncate(before.caught);
            self.loops.truncate(before.loops);
            self.expanding = before.expanding;
            self.lambda_depth = before.lambda_depth;
            self.catching = before.catching;
            self.cx.deferred.truncate(before.deferred);
            self.cx.closures.truncate(before.closures);
            self.cx.parallel.truncate(before.parallel);
            if let Some(kept) = &mut self.kept {
                kept.truncate(before.kept);
            }
        }
        result
    }
}
