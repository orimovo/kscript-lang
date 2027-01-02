use super::*;
use crate::syntax::Catch;

// Each protected region has a single cleanup block. Remember which exit
// brought us here so nested finally clauses do not duplicate user code.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Exit {
    Return,
    Break,
    Continue,
}

pub(super) struct Region {
    loops: usize,
    mode: usize,
    pending: Vec<(Exit, usize)>,
    /// Set while the `finally` is compiled: where the failure that it runs for
    /// is kept. Nothing leaves such a region by jumping to its cleanup.
    kept: Option<usize>,
}

/// Where a handler starts and what it takes, for a debugger that has to know
/// whether anything will catch an exception. A filter with `if` may take it.
#[cfg(feature = "debug")]
pub(crate) struct Handler {
    pub at: usize,
    kinds: Vec<Option<String>>,
    passes_refusal: bool,
}
#[cfg(feature = "debug")]
impl Handler {
    pub fn takes(&self, kind: &str) -> bool {
        !(self.passes_refusal && kind == "Forbidden")
            && self.kinds.iter().any(|kinds| {
                kinds.as_deref().is_none_or(|kinds| {
                    kinds
                        .split('|')
                        .any(|part| part.rsplit('.').next() == Some(kind))
                })
            })
    }
}

/// The variable behind `err->where()`. No program can write its name.
fn origin(name: &str) -> String {
    format!("{name} where")
}

impl Compiler<'_, '_> {
    /// Whether the text of a handler may ask `err->where()`.
    fn asks_origin(&self, (start, end): Span) -> bool {
        let source = &self.cx.modules[self.module].source;
        source.get(start..end).is_none_or(|s| s.contains("where"))
    }

    fn declare_origin(&mut self, name: &str) -> Result<usize> {
        let kind = format!("#{}?", self.cx.origin_rule());
        self.declare(&origin(name), kind, false)
    }

    /// `err->where()` on the name of a `catch`.
    pub(super) fn origin_of(&mut self, v: &Expr, args: &[Arg]) -> Option<String> {
        let E::Name(name) = &v.kind else { return None };
        let scope = self.scopes.iter().rev().find(|s| s.contains_key(name))?;
        let kept = scope
            .get(&origin(name))
            .filter(|_| args.is_empty())?
            .clone();
        // A function of this file for the error wins, as over any built-in.
        let own = self.cx.names[self.module].get("where");
        let own = own.map(|id| &self.cx.functions[id - 1].1.params);
        if own.is_some_and(|params| params.first().is_some_and(|p| p.name == "self")) {
            return None;
        }
        self.emit(Op::Load(kept.slot));
        Some(kept.kind)
    }

    /// The handler that starts here takes one of these.
    #[cfg(feature = "debug")]
    pub(super) fn note_handler<'k>(&mut self, kinds: impl IntoIterator<Item = Option<&'k str>>) {
        let passes_refusal = self.wraps();
        if let Some(info) = &mut self.debug {
            info.handlers.push(Handler {
                at: self.body.ops.len(),
                kinds: kinds.into_iter().map(|k| k.map(str::to_owned)).collect(),
                passes_refusal,
            });
        }
    }
    pub(super) fn in_try(&self) -> bool {
        self.regions.iter().any(|r| r.kept.is_none())
    }
    pub(super) fn leave_region(&mut self, exit: Exit) -> bool {
        let loops = self.loops.len();
        let leaves = |region: &Region| exit == Exit::Return || loops <= region.loops;
        let found = self.regions.iter().rposition(|r| r.kept.is_none());
        let inside = found.map_or(0, |at| at + 1);
        let left: Vec<(usize, usize)> = self.regions[inside..]
            .iter()
            .filter(|r| leaves(r))
            .filter_map(|r| Some((r.mode, r.kept?)))
            .collect();
        for (mode, payload) in left {
            self.keep_mistake(mode, payload);
        }
        let Some(at) = found else {
            return false;
        };
        let region = &self.regions[at];
        if !leaves(region) {
            return false;
        }
        let mode = region.mode;
        self.emit(Op::Unguard);
        if exit == Exit::Return {
            self.emit(Op::Store(mode + 1));
        }
        self.emit(Op::Int(exit as i64));
        self.emit(Op::Store(mode));
        let jump = self.emit(Op::Jump(0));
        self.regions[at].pending.push((exit, jump));
        true
    }
    /// A `finally` that returns or leaves a loop would drop the mistake it runs
    /// for, which only a `catch` that names it may take. The mistake goes on.
    fn keep_mistake(&mut self, mode: usize, payload: usize) {
        let equal = self.key("==");
        self.emit(Op::Load(mode));
        self.emit(Op::Int(-1));
        self.emit(Op::Binary(equal));
        let passed = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(payload));
        let ordinary = self.key("#ordinary");
        self.emit(Op::Method(ordinary as u32, 0));
        let mistake = self.emit(Op::BranchFalse(0));
        let thrown = self.emit(Op::Jump(0));
        self.patch(mistake);
        self.emit(Op::Load(payload));
        self.emit(Op::Raise);
        self.patch(passed);
        self.patch(thrown);
    }
    pub(super) fn finish_exit(&mut self, exit: Exit) -> Result<()> {
        if exit != Exit::Return {
            self.may_leave_loop()?;
        }
        self.cleanup_exit(exit)?;
        if self.leave_region(exit) {
            return Ok(());
        }
        if exit == Exit::Return {
            if self.handler.is_some() {
                self.handler_exit();
            } else {
                self.emit_return()?;
            }
        } else {
            let active = self
                .loops
                .last()
                .ok_or_else(|| err("KS_LOOP", self.at, text!("Expected an enclosing loop")))?;
            self.clear_from(active.first_local);
            let mark = self.emit(Op::Jump(0));
            let l = self.loops.last_mut().unwrap();
            if exit == Exit::Break {
                l.breaks.push(mark)
            } else {
                l.continues.push(mark)
            }
        }
        Ok(())
    }
    pub(super) fn filter_error(&mut self, slot: usize, kind: &str) -> usize {
        let field = self.key("type");
        let equal = self.key("==");
        let mut found = vec![];
        for (i, part) in kind.split('|').enumerate() {
            if i > 0 {
                found.push(self.emit(Op::KeepTrue(0)));
            }
            // `alias.Name` is the error's own name at run time.
            let word = self.key(part.rsplit('.').next().unwrap_or(part));
            self.emit(Op::LocalField(slot as u32, field as u32, false));
            self.emit(Op::String(word));
            self.emit(Op::Binary(equal));
        }
        for jump in found {
            self.patch(jump)
        }
        self.emit(Op::BranchFalse(0))
    }
    /// A `catch` after that of its parent never runs.
    fn not_taken(&self, kind: &str, below: &[&str], ids: &[usize], at: Span) -> Result<()> {
        let taken = |part: &str| {
            below.contains(&part.rsplit('.').next().unwrap_or(part))
                || self.named_error(part).is_some_and(|id| ids.contains(&id))
        };
        if kind.split('|').all(taken) {
            let text = text!("An earlier catch of the parent takes this error");
            return Err(err("KS_UNREACHABLE", at, text));
        }
        Ok(())
    }
    /// The type a declared `error` gives a handler's binding, when the clause
    /// names exactly one.
    fn declared_error(&self, kind: &str) -> Option<String> {
        if kind.contains('|') {
            return None;
        }
        crate::compiler::declaration(self.cx.modules, self.module, kind)
            .filter(|decl| decl.error)
            .map(|_| self.cx.resolve(self.module, kind))
    }
    /// Check a caught failure against its declared payload, then give the
    /// binding that type. A failure that only claims the name stays fatal.
    fn typed_failure(
        &mut self,
        slot: usize,
        name: &str,
        kind: Option<&str>,
        at: Span,
    ) -> Result<bool> {
        // `alias.Name` must name an exported error, as a type would.
        for part in kind.unwrap_or_default().split('|') {
            if part.contains('.') && self.declared_error(part).is_none() {
                return Err(err("KS_TYPE", at, &super::unknown_type(part)));
            }
        }
        let Some(ty) = kind.and_then(|k| self.declared_error(k)) else {
            return Ok(false);
        };
        // A child is checked as itself, so it keeps its own fields. A value
        // that no declaration made has only a name, which two may share.
        let children = match kind.and_then(|k| self.named_error(k)) {
            Some(id) => self.cx.descendants(id),
            None => vec![],
        };
        let mut checked = vec![];
        let type_key = self.key("type");
        let equal = self.key("==");
        for &child in &children {
            let name = self.cx.declarations[child].name.as_str();
            let alone = children
                .iter()
                .filter(|&&id| self.cx.declarations[id].name == name)
                .count()
                == 1;
            self.emit(Op::Load(slot));
            self.emit(Op::Mark);
            self.emit(Op::Int(child as i64 + 1));
            self.emit(Op::Binary(equal));
            if alone {
                let marked = self.emit(Op::KeepTrue(0));
                self.emit(Op::Load(slot));
                self.emit(Op::Mark);
                self.emit(Op::Int(0));
                self.emit(Op::Binary(equal));
                let other = self.emit(Op::KeepFalse(0));
                let word = self.key(name);
                self.emit(Op::LocalField(slot as u32, type_key as u32, false));
                self.emit(Op::String(word));
                self.emit(Op::Binary(equal));
                self.patch(other);
                self.patch(marked);
            }
            let other = self.emit(Op::BranchFalse(0));
            self.emit(Op::Load(slot));
            self.cast("any", &format!("#{child}"), None)?;
            self.emit(Op::Store(slot));
            checked.push(self.emit(Op::Jump(0)));
            self.patch(other);
        }
        self.emit(Op::Load(slot));
        self.cast("any", &ty, None)?;
        self.emit(Op::Store(slot));
        for jump in checked {
            self.patch(jump);
        }
        if let Some(binding) = self.scopes.last_mut().and_then(|scope| scope.get_mut(name)) {
            binding.kind = ty;
        }
        Ok(true)
    }
    /// A `throw` of a declared error checks its payload like a typed value.
    pub(super) fn throw_declared(&mut self, value: &Expr) -> Result<bool> {
        let E::Map(fields, keys) = &value.kind else {
            return Ok(false);
        };
        let Some((
            _,
            Expr {
                kind: E::Str(name),
                start,
                end,
            },
        )) = fields.iter().find(|(key, _)| key == "type")
        else {
            return Ok(false);
        };
        let said = fields.iter().any(|(key, _)| key == "message");
        let Some(ty) = self.declared_error(name) else {
            if !said {
                return Err(err(
                    "KS_SYNTAX",
                    (*start, *end),
                    text!("Expected type and message"),
                ));
            }
            // `alias.Name` must name an exported error, as a type would.
            if name.contains('.') {
                return Err(err("KS_TYPE", (*start, *end), &super::unknown_type(name)));
            }
            self.error_names(name, (*start, *end));
            return Ok(false);
        };
        // A payload names only declared fields, so a misspelling is not
        // dropped silently when the value is checked.
        if let Some(declared) = rule_id(&ty) {
            for (i, (key, field)) in fields.iter().enumerate() {
                if !self.cx.program.rules[declared].fields.contains_key(key) {
                    let at = keys.get(i).copied().unwrap_or_else(|| span(field));
                    return Err(err("KS_FIELD", at, text!("Unknown error field")));
                }
            }
        }
        let mut checked = value.clone();
        if let E::Map(fields, keys) = &mut checked.kind {
            let declarations = &self.cx.declarations;
            let id = self.cx.lookup(self.module, name);
            let above = match id {
                Some(id) => self.cx.traits(id, (*start, *end))?,
                None => vec![],
            };
            let family = id.into_iter().chain(above);
            for (key, default) in family.flat_map(|id| &declarations[id].defaults) {
                if !fields.iter().any(|(written, _)| written == key) {
                    let mut default = default.clone();
                    (default.start, default.end) = (value.start, value.end);
                    fields.push((key.clone(), default));
                    keys.push((value.start, value.end));
                }
            }
            for (key, field) in fields.iter_mut() {
                if key == "type"
                    && let E::Str(text) = &mut field.kind
                {
                    *text = text.rsplit('.').next().unwrap_or(text).to_owned();
                }
            }
        }
        let actual = self.expr_for(&checked, &ty)?;
        self.cast(&actual, &ty, Some(&checked))?;
        self.mark_answer(&ty);
        Ok(true)
    }
    pub(super) fn return_value(&mut self, v: Option<&Expr>) -> Result<()> {
        self.may_return()?;
        if self.handler.is_some() {
            return self.handler_return(v);
        }
        let f = self
            .function
            .ok_or_else(|| err("KS_RETURN", self.at, text!("Return outside a function")))?;
        let expected = f.result.as_ref().map(|t| self.own_type(t));
        // What an action returns is data until it is merged. Its checked copy
        // names the type, for the literals in its fields.
        #[cfg(feature = "host")]
        if let (Some(e), Some((record, method))) = (v, f.name.split_once(".@")) {
            let method = method.strip_prefix("action:").unwrap_or(method);
            let copy = format!("{record}.@check_{method}");
            if let Some(&id) = self.cx.names[self.module].get(copy.as_str())
                && let Some(patch) = &self.cx.functions[id - 1].1.result
            {
                self.literal(e, &self.own_type(patch), false)?;
            }
        }
        let actual = if let Some(e) = v {
            self.model = None;
            let actual = self.expr_for(e, expected.as_deref().unwrap_or("any"))?;
            // A step that returns `Book.Query` hands back rows of `Book`.
            if let Some(ty) = &f.result {
                self.query_given(self.module, ty, self.model)?;
            }
            actual
        } else {
            self.emit(Op::Null);
            "null".into()
        };
        if let Some(t) = expected {
            let before = self.body.ops.len();
            self.cast(&actual, &t, v)?;
            // What the data of a run gives back is caught as `Type`, as at
            // other typed boundaries.
            if self.body.ops.len() > before {
                self.catchable(self.body.ops.len() - 1, &t);
                // The check belongs to the call: no `try` of the function
                // sees it, so it waits until the function has left them.
                let at = self.body.ops.len() - 1;
                if self.in_try() && matches!(self.body.ops[at], Op::Boundary(_)) {
                    self.late_result = self.body.ops.pop().zip(self.spans.pop());
                }
            }
        }
        if self.in_try() {
            return self.finish_exit(Exit::Return);
        }
        // This return has been checked above, outside every `try`.
        let late = self.late_result.take();
        let done = self.finish_exit(Exit::Return);
        self.late_result = late;
        done
    }
    // Turn the check at `at` into one that raises a catchable failure.
    pub(super) fn catchable(&mut self, at: usize, expected: &str) {
        // A list of a declared type is checked through its own synthetic
        // rule, so name that rule.
        let named = match self.body.ops.get(at) {
            Some(Op::Refine(id, nullable, _)) => {
                format!("#{id}{}", if *nullable { "?" } else { "" })
            }
            Some(Op::Cast(_)) => expected.to_owned(),
            _ => return,
        };
        let k = self.key(&named);
        self.body.ops[at] = Op::Boundary(k);
    }
    /// Compile `e` as untyped data, which a later check gives the type
    /// `expected`. That check sees only numbers, so whose model an ID is of is
    /// compared here, while each field still has its own type.
    pub(super) fn with_ids(&mut self, e: &Expr, expected: &str) -> Result<String> {
        let expected = expected.strip_prefix("hidden ").unwrap_or(expected);
        let named = self.id_entry(e, expected)?;
        let expected = named.as_deref().unwrap_or(expected);
        let record = rule_id(expected).filter(|&id| self.cx.program.rules[id].base == "map");
        let saved = self.at;
        self.at = span(e);
        let kind = match (&e.kind, record, item_rule(expected)) {
            (E::Map(items, keys), Some(id), _) => {
                self.untyped_map(items, keys, Some(id), self.at)?;
                "map".into()
            }
            (E::List(items), _, Some(item)) if items.len() <= 10000 => {
                for value in items {
                    self.with_ids(value, &format!("#{item}"))?;
                }
                self.emit(Op::List(items.len()));
                "list".into()
            }
            (E::Catch(input, kind, fallback), _, _) => self.recover(
                input,
                kind.as_deref(),
                fallback,
                Some(expected),
                false,
                false,
            )?,
            _ => self.expr(e)?,
        };
        self.at = saved;
        for (wanted, given) in [
            (rule_id(expected), rule_id(&kind)),
            (item_rule(expected), item_rule(&kind)),
        ] {
            if let Some(wanted) = wanted {
                self.same_model_id(wanted, given, span(e))?;
            }
        }
        Ok(kind)
    }
    // A boundary inside the guard checks the input against the declared type
    // and raises a catchable `Type` failure. The fallback is checked outside
    // the guard, so a fallback of the wrong type stays fatal. `statement`
    // allows `=> return value` when the recovery is a whole binding. When the
    // handler does not admit `Type`, `typed` is false and the caller checks the
    // result against `expected`.
    pub(super) fn recover(
        &mut self,
        input: &Expr,
        kind: Option<&str>,
        fallback: &Expr,
        expected: Option<&str>,
        typed: bool,
        statement: bool,
    ) -> Result<String> {
        let boundary = expected.filter(|_| typed);
        if let Some(kind) = kind {
            self.error_names(kind, (input.end, fallback.start));
        }
        // Built as data and checked when it runs, so its literals are noted here.
        if let Some(expected) = expected {
            self.literal(input, expected, false)?;
            if !typed {
                self.literal(fallback, expected, false)?;
            }
        }
        let mistakes = names_mistake(kind);
        let guard = self.emit(Op::Guard(0, mistakes));
        // A record the input gives a library is checked inside the guard.
        let outer = self.catching;
        self.catching |= kind.is_none_or(|kind| kind.split('|').any(|part| part == "Type"));
        let mut normal = match boundary {
            Some(expected) => {
                // A literal map or list is checked as one value, so each
                // of its fields fails at this boundary rather than fatally.
                let actual = if matches!(input.kind, E::Map(..) | E::List(_)) {
                    self.with_ids(input, expected)?
                } else {
                    self.expr_for(input, expected)?
                };
                // Library `Self` results checked anywhere in the input,
                // such as in either branch of a ternary, belong to this
                // boundary too. Bodies compiled apart keep their own checks.
                for i in 0..self.self_checks.len() {
                    let at = self.self_checks[i];
                    if at > guard {
                        self.catchable(at, expected);
                    }
                }
                let before = self.body.ops.len();
                // The boundary checks a possibly null value at run time.
                let actual = if nullable(&actual) && !accepts_null(expected) {
                    "any".into()
                } else {
                    actual
                };
                self.cast(&actual, expected, Some(input))?;
                if self.body.ops.len() > before {
                    self.catchable(self.body.ops.len() - 1, expected);
                }
                expected.to_owned()
            }
            None => self.with_ids(input, expected.unwrap_or("any"))?,
        };
        self.catching = outer;
        self.can_fail(guard, kind, (input.end, fallback.start));
        self.emit(Op::Unguard);
        let end = self.emit(Op::Jump(0));
        self.patch(guard);
        #[cfg(feature = "debug")]
        self.note_handler([kind]);
        self.scopes.push(HashMap::new());
        let slot = self.declare("err", "map".into(), false)?;
        self.emit(Op::Store(slot));
        // Read before anything else can fail.
        if self.asks_origin(span(fallback)) {
            let came = self.declare_origin("err")?;
            self.emit(Op::Where);
            self.emit(Op::Store(came));
        }
        self.pass_refusal(slot);
        let skip = kind.map(|k| self.filter_kind(slot, k));
        // The type sits between `catch` and the `=>` before the fallback.
        let at = kind
            .and_then(|k| {
                let before = self.cx.modules[self.module].source.get(..fallback.start)?;
                let end = before[..before.rfind("=>")?].trim_end().len();
                let first = k.split('|').next().unwrap_or(k);
                let start = before[..end].rfind("catch")?;
                Some((start + before[start + 5..end].find(first)? + 5, end))
            })
            .unwrap_or_else(|| span(fallback));
        self.refusal_filter(kind, at)?;
        self.typed_failure(slot, "err", kind, at)?;
        self.caught.push(slot);
        let other = match &fallback.kind {
            E::Unary(op, value) if op == "return" && statement => {
                self.return_value(Some(value))?;
                None
            }
            _ => {
                let t = match boundary {
                    Some(expected) => {
                        let t = self.expr_for(fallback, expected)?;
                        self.cast(&t, expected, Some(fallback))?;
                        expected.to_owned()
                    }
                    None => self.with_ids(fallback, expected.unwrap_or("any"))?,
                };
                Some(t)
            }
        };
        self.caught.pop();
        self.clear_from(slot);
        self.live = slot;
        self.pop_scope();
        if let Some(skip) = skip {
            let done = self.emit(Op::Jump(0));
            self.patch(skip);
            self.emit(Op::Load(slot));
            self.emit(Op::Raise);
            self.patch(done);
        }
        self.patch(end);
        if let Some(other) = other
            && other != normal
        {
            normal = "any".into();
        }
        Ok(normal)
    }
    pub(super) fn protected(
        &mut self,
        body: &[Stmt],
        catches: &[Catch],
        cleanup: &[Stmt],
    ) -> Result<()> {
        let mode = self.slot()?;
        let payload = self.slot()?;
        let asks = |catch: &Catch| {
            let from = catch.filter.as_ref().map(|test| test.start);
            let from = from.or(catch.body.first().map(|stmt| stmt.start));
            let to = catch.body.last().map(|stmt| stmt.end);
            let to = to.or(catch.filter.as_ref().map(|test| test.end));
            from.zip(to).is_some_and(|within| self.asks_origin(within))
        };
        let asked: Vec<bool> = catches.iter().map(asks).collect();
        let came = match asked.contains(&true) {
            true => Some(self.slot()?),
            false => None,
        };
        self.regions.push(Region {
            loops: self.loops.len(),
            mode,
            pending: vec![],
            kept: None,
        });
        // A `finally` runs for every failure, and a mistake then goes on.
        let mistakes = !cleanup.is_empty()
            || catches
                .iter()
                .any(|catch| names_mistake(catch.kind.as_deref()));
        let guard = self.emit(Op::Guard(0, mistakes));
        let entry = self.facts.clone();
        let mut after = None;
        self.block(body)?;
        for catch in catches {
            self.can_fail(guard, catch.kind.as_deref(), catch.kind_at);
        }
        if !exits(body) {
            merge(&mut after, &self.facts);
        }
        // A catch can start after any part of the body.
        self.facts = entry;
        self.forget_assigned(body);
        let failed_entry = self.facts.clone();
        let mut success = vec![self.emit(Op::Jump(0))];
        self.patch(guard);
        #[cfg(feature = "debug")]
        self.note_handler(catches.iter().map(|catch| catch.kind.as_deref()));
        // A catch may itself throw. Save the original independently of
        // the handler's local binding for a bare rethrow.
        self.emit(Op::Store(payload));
        // Read before anything else can fail.
        if let Some(came) = came {
            self.emit(Op::Where);
            self.emit(Op::Store(came));
        }
        // Establish the handler with a clean operand stack.
        let second = self.emit(Op::Guard(0, mistakes));
        // Raised under the second guard, so the cleanup still runs.
        if !catches.is_empty() {
            self.pass_refusal(payload);
        }
        // The errors that an earlier `catch` of their parent takes.
        let (mut below, mut below_ids) = (vec![], vec![]);
        for (catch, asked) in catches.iter().zip(asked) {
            self.refusal_filter(catch.kind.as_deref(), catch.kind_at)?;
            if let Some(kind) = &catch.kind {
                self.error_names(kind, catch.kind_at);
            }
            self.facts = failed_entry.clone();
            self.scopes.push(HashMap::new());
            let slot = self.declare(&catch.name, "map".into(), false)?;
            self.emit(Op::Load(payload));
            self.emit(Op::Store(slot));
            if let Some(came) = came.filter(|_| asked) {
                let own = self.declare_origin(&catch.name)?;
                self.emit(Op::Load(came));
                self.emit(Op::Store(own));
            }
            if let Some(kind) = &catch.kind {
                self.not_taken(kind, &below, &below_ids, catch.kind_at)?;
                if catch.filter.is_none() {
                    for part in kind.split('|') {
                        match self.named_error(part) {
                            Some(id) => below_ids.extend(self.cx.descendants(id)),
                            None => below.extend(self.cx.below(part)),
                        }
                    }
                }
            }
            let kind = catch.kind.as_deref();
            let skip = match kind {
                Some(kind) => Some(self.filter_kind(slot, kind)),
                // Without a name it does not take a mistake.
                None if mistakes => {
                    self.emit(Op::Load(slot));
                    let ordinary = self.key("#ordinary");
                    self.emit(Op::Method(ordinary as u32, 0));
                    Some(self.emit(Op::BranchFalse(0)))
                }
                None => None,
            };
            let typed = self.typed_failure(slot, &catch.name, kind, catch.kind_at)?;
            // A bare `throw` in a typed handler rethrows the checked copy, so
            // nothing outside the declaration travels on.
            self.caught.push(if typed { slot } else { payload });
            let filter = if let Some(test) = &catch.filter {
                self.condition(test)?;
                Some(self.emit(Op::BranchFalse(0)))
            } else {
                None
            };
            self.scoped_statements(&catch.body)?;
            if !exits(&catch.body) {
                merge(&mut after, &self.facts);
            }
            self.caught.pop();
            self.pop_scope();
            self.live = slot;
            success.push(self.emit(Op::Jump(0)));
            for i in skip.into_iter().chain(filter) {
                self.patch(i)
            }
        }
        self.emit(Op::Unguard);
        self.emit(Op::Load(payload));
        self.patch(second);
        #[cfg(feature = "debug")]
        self.note_handler([]);
        self.emit(Op::Store(payload));
        self.emit(Op::Int(-1));
        self.emit(Op::Store(mode));
        let failed = self.emit(Op::Jump(0));
        for i in success {
            self.patch(i)
        }
        self.emit(Op::Unguard);
        self.emit(Op::Int(-2));
        self.emit(Op::Store(mode));
        let region = self.regions.pop().unwrap();
        self.patch(failed);
        for &(_, i) in &region.pending {
            self.patch(i)
        }
        self.facts = failed_entry;
        for catch in catches {
            self.forget_assigned(&catch.body);
        }
        self.regions.push(Region {
            loops: self.loops.len(),
            mode,
            pending: vec![],
            kept: Some(payload),
        });
        self.cleanup(cleanup, mode, payload)?;
        self.regions.pop();
        if let Some(after) = after {
            self.facts = after;
            self.forget_assigned(cleanup);
        }
        let eq = self.key("==");
        for exit in [Exit::Return, Exit::Break, Exit::Continue] {
            if !region.pending.iter().any(|&(e, _)| e == exit) {
                continue;
            }
            self.emit(Op::Load(mode));
            self.emit(Op::Int(exit as i64));
            self.emit(Op::Binary(eq));
            let next = self.emit(Op::BranchFalse(0));
            if exit == Exit::Return {
                self.emit(Op::Load(payload));
            }
            self.finish_exit(exit)?;
            self.patch(next);
        }
        self.emit(Op::Load(mode));
        self.emit(Op::Int(-1));
        self.emit(Op::Binary(eq));
        let done = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(payload));
        self.emit(Op::Raise);
        self.patch(done);
        self.clear_from(mode);
        self.live = mode;
        Ok(())
    }

    /// Notes a name of `kind` that nothing between `guard` and here fails with.
    fn can_fail(&mut self, guard: usize, kind: Option<&str>, within: Span) {
        let module = &self.cx.modules[self.module];
        if self.module != 0 && !module.is_local() {
            return;
        }
        for part in kind.unwrap_or_default().split('|') {
            let ops = &self.body.ops[guard + 1..];
            if !crate::faults::NAMES.contains(&part) || ops.iter().any(|op| may(op, part)) {
                continue;
            }
            let text = module.source.get(within.0..within.1).unwrap_or_default();
            let start = within.0 + text.find(part).unwrap_or_default();
            let message = format!("Nothing here can fail with {part}, so this catch never runs");
            let mut note = err("KS_CATCH_UNUSED", (start, start + part.len()), &message);
            note["severity"] = "warning".into();
            note["file"] = json!(module.path.to_string_lossy());
            if !self.cx.notes.contains(&note) {
                self.cx.notes.push(note);
            }
        }
    }
}

/// Whether a `catch` with this type names a mistake in a value.
fn names_mistake(kind: Option<&str>) -> bool {
    kind.is_some_and(|kind| {
        kind.split('|')
            .any(|part| crate::faults::NAMES.contains(&part))
    })
}

/// Whether an instruction can fail with the mistake `name`. A call can hold
/// any other instruction.
fn may(op: &Op, name: &str) -> bool {
    match op {
        Op::Call(..) | Op::Apply(_) | Op::Invoke(..) | Op::Method(..) => true,
        // A check of a type can go too deep, and so can what a function takes
        // with it.
        Op::Refine(..)
        | Op::Cast(_)
        | Op::CastOwn(..)
        | Op::Boundary(_)
        | Op::Parse(_)
        | Op::Closure(..)
            if name == "Limit" =>
        {
            true
        }
        _ if name == "Limit" => false,
        #[cfg(feature = "host")]
        Op::Host(_) => true,
        Op::Index | Op::SetPath(..) => name != "Math",
        Op::Field(..) | Op::LocalField(..) => matches!(name, "Key" | "Null"),
        Op::Map(_) => name == "Key",
        Op::AddInt | Op::SubInt | Op::MulInt => name == "Math",
        Op::Binary(_) | Op::Compare(_) | Op::Unary(_) => matches!(name, "Math" | "Null"),
        _ => false,
    }
}
