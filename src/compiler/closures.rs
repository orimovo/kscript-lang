//! Function values. A function used as a value compiles once into a
//! separate body. Its parameters take the first frame slots and the
//! bindings it reads are copied when the value is created, as for block
//! methods. Callbacks and direct calls of a `let` function still expand
//! inline, so only values that escape pay for a frame.
use super::*;
use crate::{refinement::Rule, syntax::signature_types};
use scoped::Lambda;
use std::rc::Rc;

/// The kind of every function value.
pub(super) const FUNCTION: &str = "function";

/// What the next call gives back to its caller.
pub(super) enum Back {
    /// These slots, as a layout of pairs.
    Layout(usize),
    /// What the function calling itself changes. Its value was made by the
    /// instruction named, which is filled in once its body is known.
    Own(usize),
}

/// A function that calls itself and changes outer `var`s, in its own body.
pub(super) struct Recur {
    slot: usize,
    signature: u32,
    /// Where each call of it makes its value and says what it gives back.
    sites: Vec<(usize, usize)>,
}

fn passed_on(at: Span) -> Value {
    let message = "A local function that changes an outer var is called by its name, not passed on";
    err("KS_IMMUTABLE", at, message)
}

impl Compiler<'_, '_> {
    // Emit a function value for a resolved `fn`, local or declared function.
    // Each use of the same function shares one body, so `f == f` holds.
    pub(super) fn closure(&mut self, lambda: &Rc<Lambda>) -> Result<String> {
        let by_name = std::mem::take(&mut self.by_name);
        self.lambda_work += lambda.size + lambda.bindings.len() * 64;
        if self.lambda_depth >= 12 || self.lambda_work > 1_048_576 {
            return Err(err("KS_LIMIT", self.at, "Function value limit"));
        }
        let declared = match lambda.declared {
            Some((owner, id)) => {
                self.check_access(owner, id, self.at)?;
                let f = self.cx.functions[id - 1].1;
                if f.params
                    .iter()
                    .any(|p| p.optional || p.group.is_some() || p.default.is_some())
                {
                    return Err(err(
                        "KS_SIGNATURE",
                        self.at,
                        "A function value takes required positional parameters",
                    ));
                }
                Some((owner, id, f))
            }
            None => None,
        };
        let (params, result) = self.signature_of(lambda)?;
        let arity = params.len();
        let spelled = self.cx.spell(&params, &result);
        let signature = self.cx.signature(params, result, spelled);
        let key = match lambda.declared {
            Some((owner, id)) => Key::Declared(self.module, owner, id),
            None => Key::Local(self.module, Rc::as_ptr(lambda) as usize),
        };
        let index = match self.cx.closures.iter().position(|c| c.key == key) {
            Some(i) => i,
            None => {
                let compiled = self.closure_body(lambda, key, declared, arity)?;
                self.cx.closures.push(compiled);
                self.cx.closures.len() - 1
            }
        };
        let compiled = &self.cx.closures[index];
        let (body, captures) = (compiled.body, compiled.captures.clone());
        let written = compiled.written.clone();
        if !by_name && !written.is_empty() {
            return Err(passed_on(self.at));
        }
        // Copy each capture the body reads. A local function needs a value
        // first, built in a temporary slot.
        let first = self.live;
        let mut layout = vec![];
        let mut back = vec![];
        for (binding, dest) in captures {
            if written.contains(&dest) {
                back.extend([dest, binding.slot]);
            }
            let source = if binding.kind == "#lambda" {
                let inner = self.local_lambda(binding.slot)?.clone();
                self.closure(&inner)?;
                let temp = self.slot()?;
                self.emit(Op::Store(temp));
                temp
            } else {
                binding.slot
            };
            layout.extend([source, dest]);
        }
        let layout = self.layout(layout);
        self.emit(Op::Closure(body as u32, layout as u32, signature as u32));
        if !written.is_empty() {
            self.pending = Some(Back::Layout(self.layout(back)));
        }
        if self.live != first {
            self.clear_from(first);
            self.live = first;
        }
        Ok(FUNCTION.into())
    }

    /// The value of a local function that calls itself, with what it reads as
    /// it is now. Gives the kind of the value.
    pub(super) fn own_value(&mut self, lambda: &Rc<Lambda>) -> Result<String> {
        let kind = self.own_kind(lambda)?;
        self.closure(lambda)?;
        Ok(kind)
    }

    fn own_kind(&mut self, lambda: &Lambda) -> Result<String> {
        let (params, result) = self.signature_of(lambda)?;
        let spelled = self.cx.spell(&params, &result);
        Ok(format!("#{}", self.cx.signature(params, result, spelled)))
    }

    // The resolved parameter and result kinds of a function value.
    fn signature_of(&self, lambda: &Lambda) -> Result<(Vec<String>, String)> {
        let (owner, f) = match lambda.declared {
            Some((owner, id)) => (owner, self.cx.functions[id - 1].1),
            None => (self.module, &lambda.function),
        };
        let kind = |t: &str| match lambda.declared {
            Some(_) => Ok(self.cx.resolve(owner, t)),
            None => self.cx.checked_type(owner, t, self.at),
        };
        let params = f
            .params
            .iter()
            .map(|p| kind(&p.ty))
            .collect::<Result<_>>()?;
        Ok((params, kind(f.result.as_deref().unwrap_or("any"))?))
    }

    // A function value written where a `fn(..)` type is expected. An `fn`
    // expression takes the parameter and result types it leaves out from the
    // slot. A mismatch is reported at the value.
    pub(super) fn typed_function(&mut self, e: &Expr, expected: &str) -> Result<Option<String>> {
        let Some(id) = rule_id(expected) else {
            return Ok(None);
        };
        if self.cx.program.rules[id].base != FUNCTION {
            return Ok(None);
        }
        let saved = self.at;
        self.at = span(e);
        let Some(mut lambda) = self.function_value(e)? else {
            self.at = saved;
            return Ok(None);
        };
        let (params, result) = self.cx.signature_parts(id);
        if let E::Fn(f) = &e.kind
            && f.params.len() == params.len()
        {
            let f = &mut Rc::get_mut(&mut lambda).expect("a new lambda").function;
            for (param, kind) in f.params.iter_mut().zip(&params) {
                if param.ty == "any" {
                    param.ty.clone_from(kind);
                }
            }
            if f.result.is_none() && result != "any" {
                f.result = Some(result);
            }
        }
        let (params, result) = self.signature_of(&lambda)?;
        let spelled = self.cx.spell(&params, &result);
        if !self.cx.matches_signature(&params, &result, id) {
            return Err(self.signature_error(id, &spelled, span(e)));
        }
        self.closure(&lambda)?;
        self.at = saved;
        Ok(Some(format!("#{id}")))
    }

    fn signature_error(&self, expected: usize, actual: &str, at: Span) -> Value {
        let expected = &self.cx.program.rules[expected].name;
        // Two modules may give different types one name.
        let note = match expected == actual {
            true => " from a different declaration",
            false => "",
        };
        err(
            "KS_TYPE",
            at,
            &format!("Expected {expected}, got {actual}{note}"),
        )
    }

    // A value that is not written here. A typed one is compared now. Any
    // other function is checked when it enters the typed slot.
    pub(super) fn cast_function(
        &mut self,
        actual: &str,
        expected: &str,
        id: usize,
        choice: bool,
        at: Span,
    ) -> Result<()> {
        let nullable = expected.ends_with('?');
        if actual == expected || Some(actual) == expected.strip_suffix('?') {
            return Ok(());
        }
        if let Some(from) = rule_id(actual)
            && self.cx.program.rules[from].base == FUNCTION
        {
            if actual.ends_with('?') && !nullable {
                present(actual, at)?;
            }
            let (params, result) = self.cx.signature_parts(from);
            if !self.cx.matches_signature(&params, &result, id) {
                let spelled = self.cx.program.rules[from].name.clone();
                return Err(self.signature_error(id, &spelled, at));
            }
            return Ok(());
        }
        if !(self.callable(actual) || actual == "null" && nullable) {
            return Err(err(
                "KS_TYPE",
                at,
                &format!("Expected {}", self.cx.program.rules[id].name),
            ));
        }
        let pc = self.emit(Op::Refine(id, nullable, choice));
        self.spans[pc] = at;
        Ok(())
    }

    // Compile the body of a function value. Return it with the captures it reads.
    fn closure_body(
        &mut self,
        lambda: &Rc<Lambda>,
        key: Key,
        declared: Option<(usize, usize, &Function)>,
        arity: usize,
    ) -> Result<Compiled> {
        #[cfg(feature = "debug")]
        let mut debug = self.debug.as_ref().map(|_| DebugInfo {
            module: self.module,
            name: "fn".into(),
            ..Default::default()
        });
        let mut child = Compiler {
            #[cfg(feature = "debug")]
            debug: debug.as_mut(),
            #[cfg(feature = "lsp")]
            expression_types: self.expression_types.as_deref_mut(),
            cx: self.cx,
            module: self.module,
            function: None,
            copied: self.copied,
            scopes: vec![HashMap::new(), HashMap::new()],
            model: None,
            receiver_model: None,
            self_checks: vec![],
            catching: false,
            result_model: None,
            query_result: None,
            live: 0,
            body: Body {
                slots: 0,
                ops: vec![],
                #[cfg(any(feature = "host", feature = "parallel-exec"))]
                joins: Default::default(),
            },
            lambdas: HashMap::new(),
            lambda_work: self.lambda_work,
            lambda_depth: self.lambda_depth + 1,
            regions: vec![],
            caught: vec![],
            loops: vec![],
            // A function value is compiled once, so no check carries into it.
            facts: Facts::new(),
            takes_this: false,
            direct: false,
            assigned: vec![],
            leaned: vec![],
            held: Default::default(),
            expanding: 0,
            next: None,
            checked: Default::default(),
            required: vec![],
            handler: None,
            no_address: None,
            at: self.at,
            spans: vec![],
            wanted: None,
            reads: None,
            placed: None,
            dropped: Default::default(),
            place: None,
            stacked: None,
            updating: None,
            plain_call: None,
            picked_call: false,
            own_result: None,
            returned: (usize::MAX, updates::Back::Other),
            kept: None,
            recur: None,
            pending: None,
            by_name: false,
        };
        // Arguments arrive unchecked, so the body checks each declared type.
        let mut captures = vec![];
        // Where the body makes the value that its own name reads.
        let mut own = None;
        if let Some((owner, id, f)) = declared {
            for (i, param) in f.params.iter().enumerate() {
                let kind = child.cx.resolve(owner, &param.ty);
                child.declare(&format!("#{i}"), kind.clone(), false)?;
                child.check_parameter(i, &kind)?;
            }
            for i in 0..arity {
                child.emit(Op::Load(i));
            }
            let layout = child.layout((0..arity).collect());
            child.emit(Op::Call(id as u32, layout as u32));
        } else {
            let f = &lambda.function;
            for (i, param) in f.params.iter().enumerate() {
                let kind = child.cx.checked_type(self.module, &param.ty, self.at)?;
                child.declare(&param.name, kind.clone(), false)?;
                child.check_parameter(i, &kind)?;
            }
            // A captured local function becomes a function value of its own.
            captures = child.capture_scope(lambda.bindings.iter().collect(), true)?;
            for name in &lambda.outer {
                if let Some(binding) = child.scopes[0].get_mut(name) {
                    binding.mutable = true;
                }
            }
            if let Some(name) = &lambda.own {
                let kind = child.own_kind(lambda)?;
                let signature = rule_id(&kind).expect("a signature") as u32;
                let slot = child.declare(name, kind, false)?;
                // The body and what it captures are known once it is compiled.
                own = Some((child.emit(Op::Closure(0, 0, signature)), signature));
                let empty = child.layout(vec![]) as u32;
                child.body.ops[own.expect("just set").0] = Op::Closure(0, empty, signature);
                child.emit(Op::Store(slot));
                if !lambda.outer.is_empty() {
                    child.recur = Some(Recur {
                        slot,
                        signature,
                        sites: vec![],
                    });
                }
            }
            let result = child.cx.checked_type(
                self.module,
                f.result.as_deref().unwrap_or("any"),
                self.at,
            )?;
            match lambda.typed {
                true => child.raising_body(&f.body, result)?,
                false if f.result.is_none() => child.open_body(&f.body, result)?,
                false => child.handler_body(&f.body, result)?,
            }
        }
        child.emit(Op::Return);
        let mut used = child.read_slots();
        // A call by name makes its own value, so a read of the slot passes the
        // function on.
        let recur = child.recur.take();
        // Of the outer `var`s it may write, those it does: a `var` of its own
        // can have the name of one. A call of a function declared here writes
        // what that one gives back. Where the body calls itself, what it
        // gives back is not filled in yet.
        let written: Vec<usize> = lambda
            .outer
            .iter()
            .filter_map(|name| child.scopes[0].get(name))
            .map(|binding| binding.slot)
            .filter(|&slot| {
                let own = |at| {
                    recur
                        .as_ref()
                        .is_some_and(|r| r.sites.iter().any(|&(_, gives)| gives == at))
                };
                child.body.ops.iter().enumerate().any(|(at, op)| match *op {
                    Op::Store(to) => to == slot,
                    Op::SetPath(to, _) => to as usize == slot,
                    Op::Back(layout) if !own(at) => child.cx.program.slots[layout]
                        .chunks_exact(2)
                        .any(|pair| pair[1] == slot),
                    _ => false,
                })
            })
            .collect();
        let passed = recur.as_ref().is_some_and(|r| used.contains(&r.slot));
        if passed && !written.is_empty() {
            return Err(passed_on(self.at));
        }
        // What is only written is held too, as it is given back.
        used.extend(written.iter().copied());
        child.pop_scope();
        child.pop_scope();
        self.lambda_work = child.lambda_work;
        captures.retain(|(_, dest)| used.contains(dest));
        if let Some((at, signature)) = own {
            // It hands itself the captures that it holds. `defer` gives it
            // this number.
            let body = child.cx.functions.len() + 1 + child.cx.deferred.len();
            let slots = captures.iter().flat_map(|&(_, slot)| [slot, slot]);
            let layout = child.layout(slots.collect());
            child.body.ops[at] = Op::Closure(body as u32, layout as u32, signature);
            if let Some(recur) = recur {
                let held = captures
                    .iter()
                    .filter(|(_, slot)| written.contains(slot))
                    .flat_map(|&(_, slot)| [slot, slot]);
                let back = child.layout(held.collect());
                for (made, gives) in recur.sites {
                    child.body.ops[made] = Op::Closure(body as u32, layout as u32, signature);
                    child.body.ops[gives] = Op::Back(back);
                }
            }
        }
        let body = child.defer();
        Ok(Compiled {
            key,
            _lambda: lambda.clone(),
            body,
            captures,
            written,
        })
    }

    // Give each visible binding a slot of this child frame, in lexical order.
    // Return the outer bindings with their new slots.
    pub(super) fn capture_scope(
        &mut self,
        visible: Vec<(&String, &Binding)>,
        functions: bool,
    ) -> Result<Vec<(Binding, usize)>> {
        let visible = ordered(visible);
        let mut captures = vec![];
        for (name, binding) in visible {
            if self.scopes[1].contains_key(name) {
                continue;
            }
            let slot = self.slot()?;
            let mut copy = binding.clone();
            copy.slot = slot;
            copy.mutable = false;
            if functions && copy.kind == "#lambda" {
                copy.kind = FUNCTION.into();
            }
            #[cfg(feature = "debug")]
            {
                copy.start_pc = 0;
            }
            self.scopes[0].insert(name.clone(), copy);
            captures.push((binding.clone(), slot));
        }
        Ok(captures)
    }

    // Store a finished child body after the program's functions.
    pub(super) fn defer(self) -> usize {
        let body = self.cx.functions.len() + 1 + self.cx.deferred.len();
        self.cx.deferred.push(DeferredBody {
            module: self.module,
            body: self.body,
            spans: self.spans,
            #[cfg(feature = "debug")]
            debug: self.debug.map(std::mem::take),
        });
        body
    }

    // Check an argument of a function value against its declared type.
    fn check_parameter(&mut self, slot: usize, kind: &str) -> Result<()> {
        if kind == "any" {
            return Ok(());
        }
        self.emit(Op::Load(slot));
        self.cast("any", kind, None)?;
        self.emit(Op::Store(slot));
        Ok(())
    }

    // Slots a finished body reads, including those copied by nested values.
    pub(super) fn read_slots(&self) -> HashSet<usize> {
        let mut used = HashSet::new();
        for op in &self.body.ops {
            match *op {
                Op::Load(slot) => {
                    used.insert(slot);
                }
                Op::LocalField(slot, _, _) => {
                    used.insert(slot as usize);
                }
                Op::Attach(_, _, layout) | Op::Closure(_, layout, _) => used.extend(
                    self.cx.program.slots[layout as usize]
                        .iter()
                        .step_by(2)
                        .copied(),
                ),
                _ => {}
            }
        }
        used
    }

    // Resolve a name, import member or `fn` expression used as a value.
    pub(super) fn function_expression(&mut self, e: &Expr) -> Result<Option<String>> {
        match self.function_value(e)? {
            Some(lambda) => self.closure(&lambda).map(Some),
            None => Ok(None),
        }
    }

    // Call a function value, such as `handlers[0](x)` or a `function`
    // parameter. The callee checks the argument count and types.
    pub(super) fn value_call(&mut self, target: &Expr, args: &[Arg]) -> Result<String> {
        if let Some(arg) = args.iter().find(|a| a.label.is_some()) {
            return Err(err(
                "KS_LABEL",
                (arg.start, arg.end),
                "A function value takes positional arguments",
            ));
        }
        let called = self.at;
        let t = match self.recurs(target) {
            Some((signature, kind)) => {
                let made = self.emit(Op::Closure(0, 0, signature));
                self.pending = Some(Back::Own(made));
                kind
            }
            None => self.expr(target)?,
        };
        present(&t, span(target))?;
        if !self.callable(&t) {
            return Err(err(
                "KS_CALL",
                span(target),
                &format!("Expected a function, got {}", self.cx.spell_kind(&t)),
            ));
        }
        self.apply_typed(&t, args, span(target), called)
    }

    /// The signature and kind of the function whose body this is, when `target`
    /// names it and it gives outer `var`s back.
    fn recurs(&self, target: &Expr) -> Option<(u32, String)> {
        let recur = self.recur.as_ref()?;
        let E::Name(name) = &target.kind else {
            return None;
        };
        let binding = self.find(name).ok().filter(|b| b.slot == recur.slot)?;
        Some((recur.signature, binding.kind.clone()))
    }

    /// Before the call itself: says what the call gives back.
    fn give_back(&mut self, back: Option<Back>) {
        match back {
            Some(Back::Layout(layout)) => {
                self.emit(Op::Back(layout));
            }
            Some(Back::Own(made)) => {
                let gives = self.emit(Op::Back(0));
                if let Some(recur) = &mut self.recur {
                    recur.sites.push((made, gives));
                }
                // The call may change any `var` that it gives back.
                self.facts.clear();
            }
            None => {}
        }
    }

    // Call the function value on the stack, whose kind is `t`.
    pub(super) fn apply_typed(
        &mut self,
        t: &str,
        args: &[Arg],
        target: Span,
        called: Span,
    ) -> Result<String> {
        let back = self.pending.take();
        let signature = self.typed(t).map(|id| self.cx.signature_parts(id));
        let Some((params, result)) = signature else {
            for arg in args {
                self.expr(&arg.value)?;
            }
            self.give_back(back);
            let pc = self.emit(Op::Apply(args.len()));
            self.spans[pc] = target;
            return Ok("any".into());
        };
        if args.len() != params.len() {
            return Err(err(
                "KS_ARGUMENT",
                called,
                &format!("Expected {} arguments", params.len()),
            ));
        }
        for (arg, expected) in args.iter().zip(&params) {
            let actual = self.expr_for(&arg.value, expected)?;
            self.cast(&actual, expected, Some(&arg.value))?;
        }
        self.give_back(back);
        let pc = self.emit(Op::Apply(args.len()));
        self.spans[pc] = target;
        self.cast_result(&result, called)?;
        let echoes = params.first().is_some_and(|p| updates::echoes(p, &result));
        let back = match echoes {
            true => updates::Back::First,
            false => updates::Back::Other,
        };
        self.returned = (self.body.ops.len(), back);
        Ok(result)
    }

    // The signature of a kind such as `#3`, when it is a typed function.
    pub(super) fn typed(&self, kind: &str) -> Option<usize> {
        rule_id(kind).filter(|&id| self.cx.program.rules[id].base == FUNCTION)
    }

    // Check the result of a call through a typed slot. A sealed result was
    // already proven, since only its declaring module can create one.
    pub(super) fn cast_result(&mut self, result: &str, at: Span) -> Result<()> {
        if result == "any" || self.cx.sealed_result(result) {
            return Ok(());
        }
        let saved = self.at;
        self.at = at;
        self.cast("any", result, None)?;
        self.at = saved;
        Ok(())
    }

    // Whether a value of this kind may hold a function.
    pub(super) fn callable(&self, kind: &str) -> bool {
        let underlying = self.cx.underlying(kind);
        underlying
            .split('|')
            .map(|part| part.trim_end_matches('?'))
            .any(|part| part == FUNCTION || part == "any")
    }
}

impl Context<'_> {
    // Intern every written `fn(..)` type. IDs follow the declared types, and
    // equal signatures share one, so record fields and values compare by ID.
    pub(super) fn intern_signatures(&mut self, first: usize) -> Result<Vec<Rule>> {
        let base = self.declarations.len();
        let mut rules: Vec<Rule> = vec![];
        for (owner, module) in self.modules.iter().enumerate().skip(first) {
            let mut written = vec![];
            written_signatures(&module.stmts, &mut written);
            for (spelled, at) in written {
                self.intern_written(owner, spelled, at, base, &mut rules)
                    .map_err(|e| in_module(module, e))?;
            }
        }
        Ok(rules)
    }

    fn intern_written(
        &mut self,
        owner: usize,
        spelled: &str,
        at: Span,
        base: usize,
        rules: &mut Vec<Rule>,
    ) -> Result<()> {
        if self.signatures.contains_key(&(owner, spelled.to_owned())) {
            return Ok(());
        }
        let Some((params, result)) = signature_types(spelled) else {
            return Ok(());
        };
        let mut kinds = vec![];
        for part in params.iter().chain([&result]) {
            let plain = part.strip_prefix("hidden ").unwrap_or(part);
            if plain.starts_with("fn(") {
                self.intern_written(owner, plain, at, base, rules)?;
            }
            // `resolve` marks a hidden kind once, whether written or declared.
            kinds.push(self.checked_type(owner, part, at)?);
        }
        let result = kinds.pop().unwrap_or_default();
        let sealed = self.sealed_result(&result);
        let rule = signature_rule(kinds, result, sealed, spelled.to_owned());
        let id = *self
            .signature_ids
            .entry(rule.fields.clone())
            .or_insert_with(|| {
                rules.push(rule);
                base + rules.len() - 1
            });
        self.signatures.insert((owner, spelled.to_owned()), id);
        Ok(())
    }

    // The signature of a function value's own declaration.
    pub(super) fn signature(
        &mut self,
        params: Vec<String>,
        result: String,
        spelled: String,
    ) -> usize {
        let sealed = self.sealed_result(&result);
        let rule = signature_rule(params, result, sealed, spelled);
        let rules = &mut self.program.rules;
        *self
            .signature_ids
            .entry(rule.fields.clone())
            .or_insert_with(|| {
                rules.push(rule);
                rules.len() - 1
            })
    }

    pub(super) fn signature_parts(&self, id: usize) -> (Vec<String>, String) {
        let fields = &self.program.rules[id].fields;
        let params = (0..fields.len() - 1)
            .map(|i| fields[&i.to_string()].clone())
            .collect();
        (params, fields[crate::refinement::RESULT].clone())
    }

    pub(super) fn sealed_result(&self, result: &str) -> bool {
        let kind = result.strip_prefix("hidden ").unwrap_or(result);
        rule_id(kind)
            .or_else(|| self.held_rule(kind))
            .is_some_and(|id| self.sealed(id))
    }

    // Parameters must be identical. The result must be assignable, and one
    // left as `any` is checked at each call.
    pub(super) fn matches_signature(
        &self,
        params: &[String],
        result: &str,
        expected: usize,
    ) -> bool {
        let (wanted, to) = self.signature_parts(expected);
        if params != wanted {
            return false;
        }
        if result == to || to == "any" || to.strip_suffix('?') == Some(result) {
            return true;
        }
        !self.sealed_result(&to) && result == "any"
    }

    // The source spelling of resolved kinds, for diagnostics.
    pub(super) fn spell(&self, params: &[String], result: &str) -> String {
        let params: Vec<_> = params.iter().map(|p| self.spell_kind(p)).collect();
        let result = match result {
            "any" => String::new(),
            result => format!(": {}", self.spell_kind(result)),
        };
        format!("fn({}){result}", params.join(", "))
    }

    pub(super) fn spell_kind(&self, kind: &str) -> String {
        if let Some(inner) = kind.strip_prefix("hidden ") {
            return format!("hidden {}", self.spell_kind(inner));
        }
        let plain = kind.trim_end_matches('?');
        let suffix = &kind[plain.len()..];
        if let Some(item) = entry(plain) {
            return format!("map<{}>{suffix}", self.spell_kind(item));
        }
        let (item, list) = match plain.strip_suffix("[]") {
            Some(item) => (item, true),
            None => (plain, false),
        };
        let name = match rule_id(item) {
            Some(id) => self
                .instance_name(id)
                .unwrap_or_else(|| self.program.rules[id].name.clone()),
            None => item.to_owned(),
        };
        match list {
            true => format!("list<{name}>{suffix}"),
            false => format!("{name}{suffix}"),
        }
    }
}

fn signature_rule(params: Vec<String>, result: String, sealed: bool, name: String) -> Rule {
    let params = params.into_iter().enumerate();
    let mut fields = crate::values::ordered(params.map(|(i, kind)| (i.to_string(), kind)));
    fields.insert(crate::refinement::RESULT.into(), result);
    Rule {
        shape: 0,
        base: FUNCTION,
        min: None,
        max: None,
        // A sealed result must be declared by the function itself.
        one_of: sealed,
        fold: 0,
        pattern: None,
        numbers: vec![],
        text: vec![],
        variants: vec![],
        checks: vec![],
        hooks: vec![],
        fields,
        optional: Default::default(),
        name,
        hidden: false,
    }
}

// Every `fn(..)` type written in a module, with a span to report it at.
fn written_signatures<'a>(stmts: &'a [Stmt], found: &mut Vec<(&'a str, Span)>) {
    use crate::naming::{Item, visit};
    let mut at = (0, 0);
    fn add<'a>(ty: &'a str, at: Span, found: &mut Vec<(&'a str, Span)>) {
        let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
        if ty.starts_with("fn(") {
            found.push((ty, at));
        }
    }
    visit(stmts, &mut |item| match item {
        Item::Stmt(stmt) => {
            at = (stmt.start, stmt.end);
            match &stmt.kind {
                S::Bind { ty: Some(ty), .. } | S::Constant { ty: Some(ty), .. } => {
                    add(ty, at, found)
                }
                S::Type(decl) => {
                    for (i, (_, kind)) in decl.members.iter().enumerate() {
                        // A signature naming a type variable has no ID of its own.
                        if decl
                            .params
                            .iter()
                            .any(|v| kind.split(|c: char| !c.is_alphanumeric()).any(|w| w == v))
                        {
                            continue;
                        }
                        add(kind, decl.spans.get(i).copied().unwrap_or(at), found);
                    }
                }
                S::Fn(f) => function_signatures(f, at, found),
                _ => {}
            }
        }
        Item::Function(f) => function_signatures(f, at, found),
        Item::Expr(_) => {}
    });
    fn function_signatures<'a>(f: &'a Function, at: Span, found: &mut Vec<(&'a str, Span)>) {
        for p in &f.params {
            add(&p.ty, (p.start, p.end), found);
        }
        if let Some(result) = &f.result {
            add(result, at, found);
        }
    }
}

// A compiled function value body. Holding the lambda keeps its address,
// and so its key, from being reused while the cache entry exists.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Key {
    Declared(usize, usize, usize),
    Local(usize, usize),
}

impl Compiled {
    /// The body of a value of a declared function, and that function's.
    #[cfg(feature = "testing")]
    pub(super) fn wraps(&self) -> Option<(usize, usize)> {
        match self.key {
            Key::Declared(_, _, id) => Some((self.body, id)),
            Key::Local(..) => None,
        }
    }
}

pub(super) struct Compiled {
    key: Key,
    _lambda: Rc<Lambda>,
    body: usize,
    captures: Vec<(Binding, usize)>,
    /// The slots of the body that are given back to the caller.
    written: Vec<usize>,
}

// Keep the callback forms in one place for iteration.
pub(super) enum Callback {
    Inline(Rc<Lambda>),
    Value(usize),
}
