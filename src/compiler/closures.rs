//! Function values. A function used as a value compiles once into a
//! separate body. Its parameters take the first frame slots and the
//! bindings it reads are copied when the value is created, as for block
//! methods. Callbacks and direct calls of a `let` function still expand
//! inline, so only values that escape pay for a frame.
use super::*;
use scoped::Lambda;
use std::rc::Rc;

/// The kind of every function value.
pub(super) const FUNCTION: &str = "function";

impl Compiler<'_, '_> {
    // Emit a function value for a resolved `fn`, local or declared function.
    // Each use of the same function shares one body, so `f == f` holds.
    pub(super) fn closure(&mut self, lambda: &Rc<Lambda>) -> Result<String> {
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
        let arity = match declared {
            Some((_, _, f)) => f.params.len(),
            None => lambda.function.params.len(),
        };
        let key = match lambda.declared {
            Some((owner, id)) => Key::Declared(self.module, owner, id),
            None => Key::Local(self.module, Rc::as_ptr(lambda) as usize),
        };
        if !self.cx.closures.contains_key(&key) {
            let compiled = self.closure_body(lambda, declared, arity)?;
            self.cx.closures.insert(key, compiled);
        }
        let compiled = &self.cx.closures[&key];
        let (body, captures) = (compiled.body, compiled.captures.clone());
        // Copy each capture the body reads. A local function needs a value
        // first, built in a temporary slot.
        let first = self.live;
        let mut layout = vec![];
        for (binding, dest) in captures {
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
        self.emit(Op::Closure(body, layout, arity));
        if self.live != first {
            self.clear_from(first);
            self.live = first;
        }
        Ok(FUNCTION.into())
    }

    // Compile the body of a function value. Return it with the captures it reads.
    fn closure_body(
        &mut self,
        lambda: &Rc<Lambda>,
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
            scopes: vec![HashMap::new(), HashMap::new()],
            live: 0,
            body: Body {
                slots: 0,
                ops: vec![],
            },
            lambdas: HashMap::new(),
            lambda_work: self.lambda_work,
            lambda_depth: self.lambda_depth + 1,
            regions: vec![],
            caught: vec![],
            loops: vec![],
            handler: None,
            at: self.at,
            spans: vec![],
        };
        // Arguments arrive unchecked, so the body checks each declared type.
        let mut captures = vec![];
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
            child.emit(Op::Call(id, layout));
        } else {
            let f = &lambda.function;
            for (i, param) in f.params.iter().enumerate() {
                let kind = child.cx.checked_type(self.module, &param.ty, self.at)?;
                child.declare(&param.name, kind.clone(), false)?;
                child.check_parameter(i, &kind)?;
            }
            // Assign capture slots in lexical order. A captured local
            // function becomes a function value of its own.
            let visible: BTreeMap<_, _> = lambda.bindings.iter().collect();
            for (name, binding) in visible {
                if child.scopes[1].contains_key(name) {
                    continue;
                }
                let slot = child.slot()?;
                let mut copy = binding.clone();
                copy.slot = slot;
                copy.mutable = false;
                if copy.kind == "#lambda" {
                    copy.kind = FUNCTION.into();
                }
                #[cfg(feature = "debug")]
                {
                    copy.start_pc = 0;
                }
                child.scopes[0].insert(name.clone(), copy);
                captures.push((binding.clone(), slot));
            }
            let result = child.cx.checked_type(
                self.module,
                f.result.as_deref().unwrap_or("any"),
                self.at,
            )?;
            child.handler_body(&f.body, result)?;
        }
        child.emit(Op::Return);
        let used = child.read_slots();
        child.pop_scope();
        child.pop_scope();
        self.lambda_work = child.lambda_work;
        let body = child.cx.functions.len() + 1 + child.cx.deferred.len();
        child.cx.deferred.push(DeferredBody {
            module: self.module,
            body: child.body,
            spans: child.spans,
            #[cfg(feature = "debug")]
            debug: child.debug.map(std::mem::take),
        });
        captures.retain(|(_, dest)| used.contains(dest));
        Ok(Compiled {
            _lambda: lambda.clone(),
            body,
            captures,
        })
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
                Op::Load(slot) | Op::LocalField(slot, _, _) => {
                    used.insert(slot);
                }
                Op::Attach(_, _, layout) | Op::Closure(_, layout, _) => {
                    used.extend(self.cx.program.slots[layout].iter().step_by(2).copied())
                }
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
        let t = self.expr(target)?;
        if !self.callable(&t) {
            return Err(err(
                "KS_CALL",
                span(target),
                &format!("Expected a function, got {t}"),
            ));
        }
        for arg in args {
            self.expr(&arg.value)?;
        }
        let pc = self.emit(Op::Apply(args.len()));
        self.spans[pc] = span(target);
        Ok("any".into())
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

// A compiled function value body. Holding the lambda keeps its address,
// and so its key, from being reused while the cache entry exists.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Key {
    Declared(usize, usize, usize),
    Local(usize, usize),
}

pub(super) struct Compiled {
    _lambda: Rc<Lambda>,
    body: usize,
    captures: Vec<(Binding, usize)>,
}

// Keep the callback forms in one place for iteration.
pub(super) enum Callback {
    Inline(Rc<Lambda>),
    Value(usize),
}
