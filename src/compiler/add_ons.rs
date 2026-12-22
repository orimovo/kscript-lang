//! Library add-ons, plan step 18. `fn f(..)->a()->b() { .. }` compiles to
//! three more bodies: the written body, `b` around it and `a` around `b`. The
//! function itself asks its `->can` policies and then calls `a`. Every edge is
//! an ordinary direct call fixed while compiling, so the VM, images and
//! standalone builds need no support and no function value exists. Each body
//! belongs to the module that wrote it and is checked against its own grants.
use super::*;
use crate::naming::{self, Item, visit};
use crate::syntax::{AddOn, Param};
use exceptions::Exit;

/// The rule base of a type variable while an add-on is checked alone.
const OPAQUE: &str = "T";
/// Most functions made for add-ons in one program, and the source they copy.
const MAX_BODIES: usize = 2048;
const MAX_SOURCE: usize = 1_048_576;
/// Most argument copies made for `next()` calls in one program.
const MAX_FORWARDED: usize = 1_048_576;

/// What `next()` runs, with the arguments in the first slots of the frame.
#[derive(Clone)]
pub(super) struct Next {
    pub id: usize,
    kind: String,
    params: usize,
    /// How many loops surround the `finally` being compiled.
    cleanup: Option<usize>,
}

fn next_error(at: Span, message: &str) -> Value {
    err("KS_ADDON_NEXT", at, message)
}

fn is_next(e: &Expr) -> bool {
    matches!(&e.kind, E::Name(name) if name == "next")
}

/// The rules of an add-on's body that need no types.
pub(super) fn check_body(stmts: &[Stmt], add_on: &AddOn, at: Span) -> Result<()> {
    let Some(body) = &add_on.body else {
        return Ok(());
    };
    if add_on.result.is_none() {
        return Err(err(
            "KS_SIGNATURE",
            at,
            "An add-on with a body declares its result, as in on fn(..): T",
        ));
    }
    // `next()` never silently hides a function of the library.
    if stmts.iter().any(|s| match &s.kind {
        S::Fn(f) => f.name == "next",
        S::AddOn(a) => a.name == "next",
        S::Constant { name, .. } | S::Bind { name, .. } => name == "next",
        _ => false,
    }) {
        return Err(err(
            "KS_DUPLICATE",
            at,
            "A file with an add-on body cannot declare next",
        ));
    }
    let mut called: HashSet<*const Expr> = HashSet::new();
    let mut failure = None;
    let mut fail = |at: Span, message: &str| {
        failure.get_or_insert_with(|| next_error(at, message));
    };
    visit(body, &mut |item| match item {
        Item::Expr(e) => match &e.kind {
            E::Call(callee, args) if is_next(callee) => {
                called.insert(&**callee);
                if !args.is_empty() {
                    fail(
                        span(e),
                        "next() takes no arguments. It passes the caller's own",
                    );
                }
            }
            E::Name(_) if is_next(e) && !called.contains(&std::ptr::from_ref(e)) => {
                fail(span(e), "next is not a value. Call it as next()");
            }
            E::Fn(_) | E::Scope(..) | E::Parallel(_) => {
                naming::expr(e, &mut |inner| {
                    if let Item::Expr(e) = inner
                        && is_next(e)
                    {
                        fail(span(e), NESTED);
                    }
                });
            }
            _ => {}
        },
        Item::Stmt(stmt) => {
            let at = (stmt.start, stmt.end);
            let named = match &stmt.kind {
                S::Bind { name, .. } => name == "next",
                S::For(each) => each.name == "next" || each.value.as_deref() == Some("next"),
                S::Try(_, catches, _) => catches.iter().any(|c| c.name == "next"),
                S::Lambda(name, f) => {
                    visit(&f.body, &mut |inner| {
                        if let Item::Expr(e) = inner
                            && is_next(e)
                        {
                            fail(span(e), NESTED);
                        }
                    });
                    name == "next"
                }
                _ => false,
            };
            if named {
                fail(at, RESERVED);
            }
        }
        Item::Function(f) => {
            if let Some(p) = f.params.iter().find(|p| p.name == "next") {
                fail((p.start, p.end), RESERVED);
            }
        }
    });
    failure.map_or(Ok(()), Err)
}

const NESTED: &str = "Call next() in the add-on's own body, not in a function, block or parallel";
const RESERVED: &str = "next names the wrapped function here. Choose another name";

fn plain(name: &str, params: Vec<Param>, result: String, body: Vec<Stmt>) -> Function {
    Function {
        builder: None,
        generic: None,
        name: name.into(),
        export: false,
        params,
        result: Some(result),
        body,
    }
}

impl<'a> Context<'a> {
    /// The add-on `->name()` names in `module`, and the module declaring it.
    fn find_add_on(&self, module: usize, target: &Expr, at: Span) -> Result<(usize, &'a AddOn)> {
        let modules = self.modules;
        let (owner, name) = match &target.kind {
            E::Name(name) => (Some(module), name),
            // A listed name, rewritten to its import.
            E::Property(alias, name, ..) => match &alias.kind {
                E::Name(n) => (modules[module].imports.get(n).copied(), name),
                _ => (None, name),
            },
            _ => return Err(err("KS_CALL", at, "Expected a declared add-on")),
        };
        owner
            .and_then(|owner| {
                modules[owner].stmts.iter().find_map(|s| match &s.kind {
                    S::AddOn(a) if a.name == *name && (a.export || owner == module) => {
                        Some((owner, &**a))
                    }
                    _ => None,
                })
            })
            .ok_or_else(|| {
                err(
                    "KS_CALL",
                    at,
                    "Expected a declared add-on. Import it by name.",
                )
            })
    }

    /// Whether a function of `module` has the signature an add-on names.
    fn fits(&self, module: usize, f: &Function, owner: usize, add_on: &AddOn) -> bool {
        let mut bound: Vec<(&str, String)> = vec![];
        let mut same = |wanted: &str, actual: String| {
            let Some(var) = add_on.vars.iter().find(|v| *v == wanted) else {
                return self.resolve(owner, wanted) == actual;
            };
            match bound.iter().find(|(v, _)| v == var) {
                Some((_, kind)) => *kind == actual,
                None => {
                    bound.push((var, actual));
                    true
                }
            }
        };
        let params = add_on.params.as_ref().is_none_or(|params| {
            f.params.len() == params.len()
                && f.params.iter().zip(params).all(|(p, wanted)| {
                    p.group.is_none()
                        && !p.optional
                        && p.default.is_none()
                        && same(wanted, self.resolve(module, &p.ty))
                })
        });
        // As in a `fn(..)` type, no written result accepts any.
        params
            && add_on
                .result
                .as_deref()
                .is_none_or(|r| same(r, self.result_kind(module, f)))
    }

    fn result_kind(&self, module: usize, f: &Function) -> String {
        f.result
            .as_deref()
            .map_or_else(|| "any".into(), |r| self.resolve(module, r))
    }

    /// Make the bodies of every function with an add-on. A failure is kept
    /// for the function itself, so an editor still types the ones before it.
    pub(super) fn wrap_functions(&mut self) -> Vec<(usize, Function)> {
        let mut made = vec![];
        let mut source = 0;
        for index in 0..self.functions.len() {
            let (module, f) = self.functions[index];
            if f.body.iter().any(|s| matches!(s.kind, S::Apply(_))) {
                let outer = self.wrap(module, f, &mut made, &mut source);
                self.wrapped.insert(f, outer);
            }
        }
        made
    }

    fn wrap(
        &mut self,
        module: usize,
        f: &'a Function,
        made: &mut Vec<(usize, Function)>,
        source: &mut usize,
    ) -> Result<usize> {
        let kind = self.result_kind(module, f);
        let mut around = vec![];
        for stmt in &f.body {
            let S::Apply(target) = &stmt.kind else {
                continue;
            };
            let at = (stmt.start, stmt.end);
            if f.builder.is_some() || f.name.contains(['#', '@', '.']) {
                return Err(err(
                    "KS_ADDON_TARGET",
                    at,
                    "Add-ons go on declared functions",
                ));
            }
            let (owner, add_on) = self.find_add_on(module, target, at)?;
            if !self.fits(module, f, owner, add_on) {
                return Err(err(
                    "KS_ADDON_TARGET",
                    at,
                    "The add-on does not fit this function's signature",
                ));
            }
            let Some(body) = &add_on.body else {
                return Err(err(
                    "KS_ADDON_PENDING",
                    at,
                    "The add-on declares no body, so it cannot run",
                ));
            };
            // Using an add-on calls its library, with the same check.
            #[cfg(feature = "host")]
            self.check_grants(module, owner, at)?;
            *source += body.last().map_or(0, |s| s.end) - body.first().map_or(0, |s| s.start);
            around.push((owner, add_on, body));
            if *source > MAX_SOURCE || made.len() + around.len() >= MAX_BODIES {
                return Err(err("KS_LIMIT", at, "Too many add-ons in one program"));
            }
        }
        // IDs start at 1, after the functions declared so far.
        let first = self.functions.len() + 1;
        let mut inner = f.clone();
        inner
            .body
            .retain(|s| !matches!(s.kind, S::Guard(..) | S::Apply(_)));
        made.push((module, inner));
        // The last one written is the closest to the body.
        for (owner, add_on, body) in around.into_iter().rev() {
            let next = Next {
                id: first + made.len() - 1,
                kind: kind.clone(),
                params: f.params.len(),
                cleanup: None,
            };
            // The arguments only pass through, already checked, under names
            // the add-on cannot spell.
            let params = f
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| Param {
                    name: format!("#{i}"),
                    ty: "any".into(),
                    optional: false,
                    default: None,
                    group: None,
                    start: p.start,
                    end: p.end,
                })
                .collect();
            made.push((
                owner,
                plain(&add_on.name, params, kind.clone(), body.clone()),
            ));
            self.next.insert(first + made.len() - 1, next);
        }
        Ok(first + made.len() - 1)
    }

    /// Every add-on body as a function of its own. A type variable is a type
    /// nothing is known about, so the library is checked once, used or not.
    pub(super) fn add_on_bodies(&mut self) -> Vec<(usize, Function)> {
        let modules = self.modules;
        let mut made = vec![];
        let mut opaque = None;
        for (module, add_on) in modules.iter().enumerate().flat_map(|(m, module)| {
            module.stmts.iter().filter_map(move |s| match &s.kind {
                S::AddOn(a) => Some((m, a)),
                _ => None,
            })
        }) {
            let (Some(body), Some(result)) = (&add_on.body, &add_on.result) else {
                continue;
            };
            let result = if add_on.vars.contains(result) {
                format!("#{}", *opaque.get_or_insert_with(|| self.opaque()))
            } else {
                self.resolve(module, result)
            };
            made.push((module, plain(&add_on.name, vec![], result, body.clone())));
        }
        made
    }

    fn opaque(&mut self) -> usize {
        // IDs name declarations and rules alike, so pad as signatures do.
        while self.declarations.len() < self.program.rules.len() {
            self.declarations.push(&SIGNATURE);
        }
        self.declarations.push(&SIGNATURE);
        self.program.rules.push(Rule {
            base: OPAQUE,
            name: OPAQUE.into(),
            ..instances::placeholder()
        });
        self.program.rules.len() - 1
    }

    /// No value has the checking type, and no other part may meet its base.
    pub(super) fn forget_opaque(&mut self) {
        for rule in &mut self.program.rules {
            if rule.base == OPAQUE {
                rule.base = "map";
            }
        }
    }

    pub(super) fn check_opaque(&self, actual: &str, expected: &str, at: Span) -> Result<()> {
        if actual != expected
            && Some(actual) != expected.strip_suffix('?')
            && self.holds_opaque(expected)
        {
            return Err(err(
                "KS_TYPE",
                at,
                "An add-on returns what next() gave it, and nothing else fits every function",
            ));
        }
        Ok(())
    }

    /// Whether a kind is the checking type or a generic record of it. A record
    /// filled from an unchecked value would otherwise give one back as `T`.
    fn holds_opaque(&self, kind: &str) -> bool {
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let kind = kind.trim_end_matches(['?', '[', ']']);
        rule_id(kind).is_some_and(|id| self.program.rules[id].base == OPAQUE)
            || self
                .instance_view(kind)
                .is_some_and(|(_, args)| args.iter().any(|arg| self.holds_opaque(arg)))
    }

    /// Compile an add-on alone and keep only its failure.
    pub(super) fn check_add_on(
        &mut self,
        module: usize,
        f: &'a Function,
        #[cfg(feature = "lsp")] types: Option<&mut ExpressionTypes>,
    ) -> Result<()> {
        let (deferred, closures) = (self.deferred.len(), self.closures.len());
        let parallel = self.parallel.len();
        let mut c = Compiler::blank(self, module, Some(f));
        #[cfg(feature = "lsp")]
        {
            c.expression_types = types.filter(|_| module == 0);
        }
        c.next = Some(Next {
            id: 0,
            kind: f.result.clone().unwrap_or_default(),
            params: 0,
            cleanup: None,
        });
        let checked = c.build_function(f);
        self.deferred.truncate(deferred);
        self.closures.truncate(closures);
        self.parallel.truncate(parallel);
        checked
    }
}

impl Compiler<'_, '_> {
    /// After the guards of a function with add-ons: run the outermost one.
    pub(super) fn run_add_ons(&mut self) -> Result<()> {
        let outer = self
            .function
            .and_then(|f| Some((self.cx.wrapped.get(&std::ptr::from_ref(f))?, f)));
        let Some((outer, f)) = outer else {
            return Err(err(
                "KS_ADDON_TARGET",
                self.at,
                "Add-ons go on declared functions",
            ));
        };
        let (id, params) = (outer.clone()?, f.params.len());
        self.forward(id, params)?;
        self.emit(Op::Return);
        Ok(())
    }

    /// Call a body with this frame's own arguments, its first slots.
    fn forward(&mut self, id: usize, params: usize) -> Result<()> {
        self.cx.forwarded += params;
        if self.cx.forwarded > MAX_FORWARDED {
            return Err(err("KS_LIMIT", self.at, "Too many add-ons in one program"));
        }
        for slot in 0..params {
            self.emit(Op::Load(slot));
        }
        let layout = self.layout((0..params).collect());
        self.emit(Op::Call(id, layout));
        Ok(())
    }

    /// `next()` in an add-on: the wrapped function's result.
    pub(super) fn next_call(&mut self, target: &Expr) -> Result<Option<String>> {
        let Some(next) = self.next.as_ref().filter(|_| is_next(target)) else {
            return Ok(None);
        };
        let (id, kind, params) = (next.id, next.kind.clone(), next.params);
        self.forward(id, params)?;
        Ok(Some(kind))
    }

    /// Whether this is an add-on's own code. A local function expanded into
    /// it cannot call `next()`.
    fn wraps(&self) -> bool {
        self.next.is_some() && self.handler.is_none()
    }

    /// Raise a caught `Forbidden` again before any handler sees it.
    pub(super) fn pass_refusal(&mut self, slot: usize) {
        if self.wraps() {
            let other = self.filter_error(slot, "Forbidden");
            self.emit(Op::Load(slot));
            self.emit(Op::Raise);
            self.patch(other);
        }
    }

    pub(super) fn refusal_filter(&self, kind: Option<&str>, at: Span) -> Result<()> {
        let names = |kind: &str| {
            kind.split('|')
                .any(|part| part.rsplit('.').next() == Some("Forbidden"))
        };
        if self.wraps() && kind.is_some_and(names) {
            return Err(next_error(at, "An add-on cannot catch Forbidden"));
        }
        Ok(())
    }

    /// A `finally` of an add-on cannot leave early, which would drop the
    /// refusal it is running for.
    pub(super) fn cleanup_exit(&self, exit: Exit) -> Result<()> {
        if self.wraps()
            && let Some(loops) = self.next.as_ref().and_then(|next| next.cleanup)
            && (exit == Exit::Return || self.loops.len() <= loops)
        {
            return Err(next_error(
                self.at,
                "A finally in an add-on cannot return, break or continue out of it",
            ));
        }
        Ok(())
    }

    /// Compile a `finally` body. In an add-on, a failure of the cleanup never
    /// replaces a `Forbidden` on its way out.
    pub(super) fn cleanup(&mut self, body: &[Stmt], mode: usize, payload: usize) -> Result<()> {
        if !self.wraps() || body.is_empty() {
            return self.block(body);
        }
        let failure = self.slot()?;
        let loops = self.loops.len();
        let outer = self.next.as_mut().and_then(|n| n.cleanup.replace(loops));
        let guard = self.emit(Op::Guard(0));
        self.block(body)?;
        self.emit(Op::Unguard);
        let done = self.emit(Op::Jump(0));
        self.patch(guard);
        self.emit(Op::Store(failure));
        self.emit(Op::Load(mode));
        self.emit(Op::Int(-1));
        let equal = self.key("==");
        self.emit(Op::Binary(equal));
        let finished = self.emit(Op::BranchFalse(0));
        self.pass_refusal(payload);
        self.patch(finished);
        self.emit(Op::Load(failure));
        self.emit(Op::Raise);
        self.patch(done);
        if let Some(next) = &mut self.next {
            next.cleanup = outer;
        }
        Ok(())
    }
}
