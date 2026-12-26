//! Library add-ons, plan step 18. `fn f(..)->a()->b() { .. }` compiles to
//! three more bodies: the written body, `b` around it and `a` around `b`. The
//! function itself asks its `->can` policies and then calls `a`. Every edge is
//! an ordinary direct call fixed while compiling, so the VM, images and
//! standalone builds need no support and no function value exists. Each body
//! belongs to the module that wrote it and is checked against its own grants.
use super::*;
use crate::naming::{self, Item, visit};
use crate::syntax::{AddOn, Arg, Param};
use exceptions::Exit;

/// The rule base of a type variable while an add-on is checked alone.
const OPAQUE: &str = "T";
/// What an add-on can take. Values of these types are written in source.
const INPUTS: &[&str] = &["int", "float", "bool", "string", "duration"];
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
    /// The wrapped function's identity, for `call.key`, and the name of the
    /// `slot` this one use of the add-on has. Both are digests.
    function: String,
    slot: String,
    /// Whether this use reads or writes the slot.
    keeps: bool,
}

/// What `f->forget(..)` of a function with kept results drops.
#[derive(Clone)]
pub(super) struct Forget {
    /// The function's identity, as `call.key` has it.
    function: String,
    /// The slot of each of its uses of an add-on.
    slots: Vec<String>,
}

/// One use of an add-on that reads `call.key` or `slot`.
pub(super) struct Keyed {
    module: usize,
    at: Span,
    /// The body its `next()` runs.
    wraps: usize,
}

fn next_error(at: Span, message: &str) -> Value {
    err("KS_ADDON_NEXT", at, message)
}

fn input_error(at: Span, message: &str) -> Value {
    err("KS_ADDON_ARGUMENT", at, message)
}

fn is_next(e: &Expr) -> bool {
    is_name(e, "next")
}

fn is_name(e: &Expr, wanted: &str) -> bool {
    matches!(&e.kind, E::Name(name) if name == wanted)
}

const SKIPS: &str = "The function runs a ->can further in, which a kept value would skip. Write the ->can on this function";

fn slot_error(at: Span, message: &str) -> Value {
    err("KS_ADDON_SLOT", at, message)
}

fn is_key(e: &Expr) -> bool {
    matches!(&e.kind, E::Property(target, name, false, _) if name == "key" && is_name(target, "call"))
}

/// The method of `slot.get(..)` or `slot.put(..)`.
fn slot_method(e: &Expr) -> Option<&str> {
    match &e.kind {
        E::Property(target, name, false, _) if is_name(target, "slot") => {
            Some(name).filter(|n| matches!(n.as_str(), "get" | "put"))
        }
        _ => None,
    }
    .map(String::as_str)
}

/// Whether a body names `call`, `slot`, or both.
fn keyed(body: &[Stmt]) -> (bool, bool) {
    let mut found = (false, false);
    visit(body, &mut |item| {
        if let Item::Expr(e) = item {
            found.0 |= is_name(e, "call");
            found.1 |= is_name(e, "slot");
        }
    });
    found
}

/// The rules of an add-on's body that need no types.
pub(super) fn check_body(module: &Module, add_on: &AddOn, at: Span) -> Result<()> {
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
    // None of these silently hides a name of the library.
    let (call, slot) = keyed(body);
    let reserved = |name: &str| match name {
        "next" => true,
        "call" => call,
        "slot" => slot,
        _ => false,
    };
    if module.stmts.iter().any(|s| match &s.kind {
        S::Fn(f) => reserved(&f.name),
        S::AddOn(a) => reserved(&a.name),
        S::Constant { name, .. } | S::Bind { name, .. } => reserved(name),
        _ => false,
    }) || ["call", "slot"]
        .iter()
        .any(|name| reserved(name) && module.imports.contains_key(*name))
        || add_on.inputs.iter().any(|p| reserved(&p.name))
    {
        return Err(err(
            "KS_DUPLICATE",
            at,
            "A file cannot declare next, or call or slot where an add-on uses them",
        ));
    }
    let mut called: HashSet<*const Expr> = HashSet::new();
    let mut failure = None;
    let mut misused = None;
    let inner_name = |e: &Expr| is_next(e) || is_name(e, "call") || is_name(e, "slot");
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
            E::Property(target, ..) if is_key(e) || slot_method(e).is_some() => {
                called.insert(&**target);
                if !is_key(e) && !called.contains(&std::ptr::from_ref(e)) {
                    misused.get_or_insert(span(e));
                }
            }
            E::Call(callee, _) if slot_method(callee).is_some() => {
                called.insert(&**callee);
            }
            E::Name(name)
                if matches!(name.as_str(), "call" | "slot")
                    && !called.contains(&std::ptr::from_ref(e)) =>
            {
                misused.get_or_insert(span(e));
            }
            E::Name(_) if is_next(e) && !called.contains(&std::ptr::from_ref(e)) => {
                fail(span(e), "next is not a value. Call it as next()");
            }
            E::Fn(_) | E::Scope(..) | E::Parallel(_) => {
                naming::expr(e, &mut |inner| {
                    if let Item::Expr(e) = inner
                        && inner_name(e)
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
                S::Bind { name, .. } => reserved(name),
                S::For(each) => reserved(&each.name) || each.value.as_deref().is_some_and(reserved),
                S::Try(_, catches, _) => catches.iter().any(|c| reserved(&c.name)),
                S::Lambda(name, f) => {
                    visit(&f.body, &mut |inner| {
                        if let Item::Expr(e) = inner
                            && inner_name(e)
                        {
                            fail(span(e), NESTED);
                        }
                    });
                    reserved(name)
                }
                _ => false,
            };
            if named {
                fail(at, RESERVED);
            }
        }
        Item::Function(f) => {
            if let Some(p) = f.params.iter().find(|p| reserved(&p.name)) {
                fail((p.start, p.end), RESERVED);
            }
        }
    });
    if let Some(e) = failure {
        return Err(e);
    }
    misused.map_or(Ok(()), |at| {
        Err(slot_error(
            at,
            "Use call.key, slot.get(call.key) and slot.put(call.key, value, 5m)",
        ))
    })
}

const NESTED: &str = "Use this in the add-on's own body, not in a function, block or parallel";
const RESERVED: &str = "This name belongs to the add-on's call here. Choose another name";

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

/// Whether a function is a declared one, which `->name()` can follow.
fn takes_add_ons(f: &Function) -> bool {
    f.builder.is_none() && !f.name.contains(['#', '@', '.'])
}

/// The add-ons a function can take, for completion and offline discovery.
/// It asks the checks of the `->` itself. Only what the function's body
/// reaches is left for the build (`check_keyed_calls`).
pub(crate) struct Fits<'a>(Context<'a>);

impl<'a> Fits<'a> {
    pub(crate) fn new(modules: &'a [Module]) -> Result<Self> {
        Context::new(modules, 0, false).map(Self)
    }

    /// The names `module` can write after the header of its function `f`.
    pub(crate) fn of(&self, module: usize, f: &Function) -> Vec<&'a str> {
        let modules = self.0.modules;
        let from = &modules[module];
        if !takes_add_ons(f) {
            return vec![];
        }
        let own = add_ons(from).map(|a| (module, a));
        let listed = from.named.iter().filter_map(|(name, alias)| {
            let owner = *from.imports.get(alias)?;
            let found = add_ons(&modules[owner]).find(|a| a.export && a.name == *name)?;
            Some((owner, found))
        });
        own.chain(listed)
            .filter(|(owner, a)| self.0.takes(module, f, *owner, a))
            .map(|(_, a)| a.name.as_str())
            .collect()
    }
}

/// The add-ons a module declares that have something to run.
fn add_ons(module: &Module) -> impl Iterator<Item = &AddOn> {
    module.stmts.iter().filter_map(|s| match &s.kind {
        S::AddOn(a) if a.body.is_some() => Some(&**a),
        _ => None,
    })
}

/// An add-on as data, without the value of any default.
pub(crate) fn describe(add_on: &AddOn) -> Value {
    let parameters: Vec<_> = add_on
        .inputs
        .iter()
        .map(|p| json!({"name": p.name, "type": p.ty, "default": p.default.is_some()}))
        .collect();
    json!({
        "name": add_on.name,
        "typeParameters": add_on.vars,
        "parameters": parameters,
        "on": add_on.target(),
    })
}

/// Every add-on of the program for `kscript describe FILE`. Each function
/// written in an application file also gets the names that `fits` it.
pub(crate) fn list(modules: &[Module], functions: &mut Value) -> Result<Vec<Value>> {
    let mut found = vec![];
    for (id, module) in modules.iter().enumerate() {
        for (index, s) in module.stmts.iter().enumerate() {
            if let S::AddOn(a) = &s.kind
                && a.body.is_some()
            {
                let mut item = describe(a);
                // The offsets are in this file, not the module's own.
                let file = module.statement_file(index);
                if file != module.path {
                    item["file"] = json!(file);
                }
                item["module"] = json!(id);
                item["exported"] = json!(a.export);
                item["start"] = json!(s.start);
                item["end"] = json!(s.end);
                found.push(item);
            }
        }
    }
    if found.is_empty() {
        return Ok(found);
    }
    // Constructors and named blocks are functions nobody wrote with `fn`.
    let mut written = HashMap::new();
    for (id, module) in modules.iter().enumerate().filter(|(_, m)| m.is_local()) {
        for s in module.own_statements() {
            let S::Fn(f) = &s.kind else { continue };
            let text = module.source.get(s.start..).unwrap_or_default();
            let text = text.strip_prefix("export").unwrap_or(text).trim_start();
            if text.starts_with("fn") {
                written.insert((id, f.name.as_str()), f);
            }
        }
    }
    let fits = Fits::new(modules)?;
    for symbol in functions.as_array_mut().into_iter().flatten() {
        let id = symbol["module"].as_u64().unwrap_or(0) as usize;
        let name = symbol["name"].as_str().unwrap_or_default();
        let names = written
            .get(&(id, name))
            .map_or_else(Vec::new, |f| fits.of(id, f));
        if !names.is_empty() {
            symbol["fits"] = json!(names);
        }
    }
    Ok(found)
}

impl<'a> Context<'a> {
    /// Whether `->name()` of this add-on passes every check of the `->`.
    fn takes(&self, module: usize, f: &Function, owner: usize, add_on: &AddOn) -> bool {
        let at = (0, 0);
        let (call, slot) = keyed(add_on.body.as_deref().unwrap_or_default());
        let kind = self.result_kind(module, f);
        #[cfg(feature = "host")]
        if self.check_grants(module, owner, at).is_err() {
            return false;
        }
        self.fits(module, f, owner, add_on)
            && (!(call || slot)
                || self
                    .check_keyed(module, f, slot.then_some(kind.as_str()), at)
                    .is_ok())
    }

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

    /// What an add-on declares it takes, used or not.
    pub(super) fn check_inputs(&self, module: usize, add_on: &AddOn) -> Result<()> {
        for (i, p) in add_on.inputs.iter().enumerate() {
            let at = (p.start, p.end);
            let name = p.name.as_str();
            // One name never means both an argument and something else.
            if name == "next"
                || add_on.inputs[..i].iter().any(|other| other.name == name)
                || self.modules[module].imports.contains_key(name)
                || self.constants[module].contains_key(name)
                || self.local_constants[module].contains_key(name)
            {
                return Err(err("KS_DUPLICATE", at, "The name is already declared"));
            }
            if !INPUTS.contains(&p.ty.as_str()) {
                return Err(input_error(
                    at,
                    "An add-on takes only int, float, bool, string or duration",
                ));
            }
            if let Some(default) = &p.default {
                self.input(module, None, p, default)?;
            }
        }
        Ok(())
    }

    /// The constant `e` names in `module`.
    fn named_constant(&self, module: usize, e: &Expr) -> Option<&Constant> {
        let index = self
            .exported_constant(module, e)
            .or_else(|| match &e.kind {
                E::Name(name) => *self.local_constants[module].get(name.as_str())?,
                _ => None,
            })?;
        Some(&self.constant_values[index])
    }

    /// The literal an argument or default stands for in `module`.
    fn input(&self, module: usize, f: Option<&Function>, p: &Param, e: &Expr) -> Result<E> {
        let refuse = || {
            input_error(
                span(e),
                "Expected a literal or a named constant of the declared type",
            )
        };
        // The function's own parameter is a caller's value, not a constant.
        if let E::Name(name) = &e.kind
            && f.is_some_and(|f| f.params.iter().any(|p| p.name == *name))
        {
            return Err(refuse());
        }
        let value = match self.named_constant(module, e) {
            Some(constant) => {
                let kind = constant.kind.as_str();
                if is_hidden(kind) || rule_id(kind).is_some_and(|id| self.program.rules[id].hidden)
                {
                    return Err(refuse());
                }
                let value = constant.value.clone();
                if text_native(kind) {
                    value.coerce(kind)
                } else {
                    Ok(value)
                }
            }
            None => rule_literal(e, &self.blocks[module]).ok_or_else(refuse)?,
        };
        Ok(match (p.ty.as_str(), value.map_err(|_| refuse())?) {
            ("int", Val::Int(n)) => E::Int(n),
            ("float", Val::Float(n)) => E::Float(n),
            ("float", Val::Int(n)) => E::Float(n as f64),
            ("bool", Val::Bool(b)) => E::Bool(b),
            ("string", Val::Str(s)) => E::Str(s.to_string()),
            ("duration", value @ Val::Duration(_)) => E::Duration(value.text()),
            _ => return Err(refuse()),
        })
    }

    /// Bind the arguments at a `->`, checked, as the first lines of the
    /// add-on's body.
    fn inputs(
        &self,
        module: usize,
        f: &Function,
        owner: usize,
        add_on: &AddOn,
        args: &[Arg],
        at: Span,
    ) -> Result<Vec<Stmt>> {
        let mut given: Vec<Option<E>> = vec![None; add_on.inputs.len()];
        let mut named = false;
        for (position, arg) in args.iter().enumerate() {
            let range = (arg.start, arg.end);
            let word = match &arg.value.kind {
                _ if arg.label.is_some() => None,
                E::Name(name) => Some((name, true)),
                E::Unary(op, value) if op == "not" => match &value.kind {
                    E::Name(name) => Some((name, false)),
                    _ => None,
                },
                _ => None,
            };
            let find = |name: &str| add_on.inputs.iter().position(|p| p.name == name);
            let flag = word.and_then(|(name, on)| {
                let i = find(name).filter(|&i| add_on.inputs[i].ty == "bool")?;
                Some((i, name, on))
            });
            let (i, value) = if let Some((i, name, on)) = flag {
                // Anything else of that name could be meant.
                let from = &self.modules[module];
                if f.params.iter().any(|p| p.name == *name)
                    || from.imports.contains_key(name)
                    || from.stmts.iter().any(|s| match &s.kind {
                        S::Fn(f) => f.name == *name,
                        S::AddOn(a) => a.name == *name,
                        S::Constant { name: n, .. } | S::Bind { name: n, .. } | S::Lambda(n, _) => {
                            n == name
                        }
                        _ => false,
                    })
                {
                    return Err(input_error(range, "Another name hides this flag. Label it"));
                }
                named = true;
                (i, E::Bool(on))
            } else {
                let i = match &arg.label {
                    Some(label) => {
                        named = true;
                        find(label)
                    }
                    None => Some(position).filter(|&i| !named && i < given.len()),
                }
                .ok_or_else(|| input_error(range, "The add-on takes no such argument"))?;
                let value = self.input(module, Some(f), &add_on.inputs[i], &arg.value)?;
                (i, value)
            };
            if given[i].replace(value).is_some() {
                return Err(input_error(range, "Duplicate argument"));
            }
        }
        let mut bound = vec![];
        for (p, value) in add_on.inputs.iter().zip(given) {
            let kind = match (value, &p.default) {
                (Some(value), _) => value,
                (None, Some(default)) => self.input(owner, None, p, default)?,
                (None, None) => {
                    let text = format!("The add-on needs its argument {}", p.name);
                    return Err(input_error(at, &text));
                }
            };
            let (start, end) = (p.start, p.end);
            bound.push(Stmt {
                kind: S::Bind {
                    mode: "let".into(),
                    name: p.name.clone(),
                    ty: Some(p.ty.clone()),
                    value: Expr { kind, start, end },
                },
                start,
                end,
            });
        }
        Ok(bound)
    }

    /// Make the bodies of every function with an add-on. A failure is kept
    /// for the function itself, so an editor still types the ones before it.
    pub(super) fn wrap_functions(&mut self) -> Vec<(usize, Function)> {
        let mut made = vec![];
        let mut source = 0;
        for index in 0..self.functions.len() {
            let (module, f) = self.functions[index];
            if f.body.iter().any(|s| matches!(s.kind, S::Apply(..))) {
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
        let mut uses = vec![];
        for stmt in &f.body {
            let S::Apply(target, args) = &stmt.kind else {
                continue;
            };
            let at = (stmt.start, stmt.end);
            if !takes_add_ons(f) {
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
            let mut given = self.inputs(module, f, owner, add_on, args, at)?;
            for s in &given {
                if let S::Bind { value, .. } = &s.kind
                    && let E::Str(text) = &value.kind
                {
                    *source += text.len();
                }
            }
            let (call, slot) = keyed(body);
            if call || slot {
                self.check_keyed(module, f, slot.then_some(kind.as_str()), at)?;
                uses.push((around.len(), at, slot));
            }
            given.extend(body.iter().cloned());
            around.push((owner, add_on, given));
            if *source > MAX_SOURCE || made.len() + around.len() >= MAX_BODIES {
                return Err(err("KS_LIMIT", at, "Too many add-ons in one program"));
            }
        }
        // IDs start at 1, after the functions declared so far.
        let first = self.functions.len() + 1;
        let mut inner = f.clone();
        inner
            .body
            .retain(|s| !matches!(s.kind, S::Guard(..) | S::Apply(..)));
        made.push((module, inner));
        let function = if uses.is_empty() {
            String::new()
        } else {
            self.identity(module, &f.name)
        };
        let mut slots = vec![];
        // The last one written is the closest to the body.
        for (place, (owner, add_on, body)) in around.into_iter().enumerate().rev() {
            let id = first + made.len() - 1;
            let mut slot = String::new();
            let mut keeps = false;
            if let Some(&(_, at, kept)) = uses.iter().find(|(used, ..)| *used == place) {
                // The place tells two uses of one add-on apart.
                let name = format!("{function} {place} {owner} {}", add_on.name);
                slot = crate::modules::digest(&name);
                keeps = kept;
                if kept {
                    slots.push(slot.clone());
                }
                self.keyed.push(Keyed {
                    module,
                    at,
                    wraps: id,
                });
            }
            let next = Next {
                id,
                kind: kind.clone(),
                params: f.params.len(),
                cleanup: None,
                function: function.clone(),
                slot,
                keeps,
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
                    // A call of the wrapped function is checked as one of it.
                    written: p.written,
                    start: p.start,
                    end: p.end,
                })
                .collect();
            made.push((owner, plain(&add_on.name, params, kind.clone(), body)));
            self.next.insert(first + made.len() - 1, next);
        }
        let outer = first + made.len() - 1;
        if !slots.is_empty() {
            // It takes what the function takes, so that a call of `->forget`
            // is checked and filled as a call of the function is.
            let params = f.params.clone();
            let forget = plain(&f.name, params, "null".into(), vec![]);
            made.push((module, forget));
            let id = first + made.len() - 1;
            self.forgetters.insert(id, Forget { function, slots });
            self.forgettable.insert(f, id);
        }
        Ok(outer)
    }

    /// Tells a function of this program from every other one, and from itself
    /// once any source changes. No path or name can be read from it.
    fn identity(&mut self, module: usize, name: &str) -> String {
        let modules = self.modules;
        let program = self.identity.get_or_insert_with(|| {
            let all: Vec<_> = modules.iter().map(Module::fingerprint).collect();
            crate::modules::digest(&all.join(" "))
        });
        crate::modules::digest(&format!("{program} {module} {name}"))
    }

    /// Refuse early what never has a key or is never kept. `kept` is the kind
    /// a slot would hold. Values nested deeper are refused as the program runs.
    fn check_keyed(&self, module: usize, f: &Function, kept: Option<&str>, at: Span) -> Result<()> {
        let closed = |kind: &str| {
            is_hidden(kind)
                || kind.trim_end_matches('?') == "function"
                || rule_id(kind).or_else(|| item_rule(kind)).is_some_and(|id| {
                    let rule = &self.program.rules[id];
                    rule.hidden || rule.base == "function"
                })
        };
        if f.params
            .iter()
            .any(|p| closed(&self.resolve(module, &p.ty)))
        {
            return Err(slot_error(
                at,
                "This add-on makes a key of every argument. A hidden value or function has none",
            ));
        }
        if kept.is_some_and(|kind| closed(kind) || self.holds_sealed(kind)) {
            return Err(slot_error(
                at,
                "This add-on keeps results. A hidden or sealed value or a function is never kept",
            ));
        }
        Ok(())
    }

    /// A key covers the arguments and nothing else. So the wrapped function
    /// and the add-on must not read the current request, or a kept value could answer someone
    /// else, nor ask a guard of its own, which a kept value would skip.
    pub(super) fn check_keyed_calls(&self) -> Result<()> {
        if self.keyed.is_empty() {
            return Ok(());
        }
        let bodies: Vec<&Body> = self
            .program
            .bodies
            .iter()
            .chain(self.deferred.iter().map(|d| &d.body))
            .collect();
        let mut callers: Vec<Vec<usize>> = vec![vec![]; bodies.len()];
        let mut reason: Vec<Option<&str>> = vec![None; bodies.len()];
        let mut pending = vec![];
        for (id, body) in bodies.iter().enumerate() {
            if self.guard_hooks.contains(&id) {
                reason[id] = Some(SKIPS);
            }
            for &op in &body.ops {
                match op {
                    // A function value is made in a body that is followed, or
                    // is an argument, which has no key.
                    Op::Call(to, _)
                    | Op::Closure(to, _, _)
                    | Op::Attach(_, to, _)
                    | Op::Invoke(to, _, _) => callers[to as usize].push(id),
                    Op::String(k) if &*self.program.strings[k] == scoped::REFUSED => {
                        reason[id] = Some(SKIPS);
                    }
                    #[cfg(feature = "host")]
                    Op::Host(k)
                        if matches!(
                            &*self.program.strings[k],
                            "hostReceive"
                                | "hostReceiveBytes"
                                | "hostSocket"
                                | "hostNote"
                                | "hostTell"
                                | "hostSend"
                                | "hostSendFile"
                                | "hostSendRange"
                                | "hostNear"
                                | "hostSendPublic"
                                | "hostCookie"
                                | "hostReceiveRaw"
                                | "hostBodyAccept"
                                | "hostBodyParts"
                                | "hostBodyBytes"
                                | "hostBodySave"
                                | "hostPeer"
                        ) =>
                    {
                        reason[id].get_or_insert(
                            "The function uses the current request, which is not in its key. Pass what it needs as arguments",
                        );
                    }
                    _ => {}
                }
            }
            if reason[id].is_some() {
                pending.push(id);
            }
        }
        while let Some(id) = pending.pop() {
            for &caller in &callers[id] {
                if reason[caller].is_none() {
                    reason[caller] = reason[id];
                    pending.push(caller);
                }
            }
        }
        for keyed in &self.keyed {
            // The add-on follows what it wraps. It may keep a value of its own.
            if let Some(message) = reason[keyed.wraps].or(reason[keyed.wraps + 1]) {
                let error = slot_error(keyed.at, message);
                return Err(in_module(&self.modules[keyed.module], error));
            }
        }
        Ok(())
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
            let mut params = add_on.inputs.clone();
            for p in &mut params {
                p.default = None;
            }
            made.push((module, plain(&add_on.name, params, result, body.clone())));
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
            shape: 0,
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
            function: String::new(),
            slot: String::new(),
            keeps: false,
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
        self.emit(Op::Call(id as u32, layout as u32));
        Ok(())
    }

    /// `call.key` in an add-on: a digest of the function and every argument.
    pub(super) fn call_key(&mut self, e: &Expr) -> Result<bool> {
        let Some(next) = self.next.as_ref().filter(|_| is_key(e)) else {
            return Ok(false);
        };
        let (function, params) = (next.function.clone(), next.params);
        self.cx.forwarded += params;
        if self.cx.forwarded > MAX_FORWARDED {
            return Err(err("KS_LIMIT", self.at, "Too many add-ons in one program"));
        }
        let function = self.key(&function);
        self.emit(Op::String(function));
        for slot in 0..params {
            self.emit(Op::Load(slot));
        }
        let name = self.key("#slotKey");
        self.emit(Op::Method(name as u32, params as u32));
        Ok(true)
    }

    /// The body of what `f->forget(..)` calls when it names one call: drops
    /// that call's key from each slot.
    pub(super) fn forget_body(&mut self, forget: Forget, params: usize) {
        for slot in forget.slots {
            let slot = self.key(&slot);
            self.emit(Op::String(slot));
            let function = self.key(&forget.function);
            self.emit(Op::String(function));
            for slot in 0..params {
                self.emit(Op::Load(slot));
            }
            let name = self.key("#slotKey");
            self.emit(Op::Method(name as u32, params as u32));
            let name = self.key("#slotForget");
            self.emit(Op::Method(name as u32, 1));
            self.emit(Op::Pop);
        }
    }

    /// `rates->forget()` drops every kept result of a function, and with
    /// arguments the result of that one call. `None` for every other call.
    pub(super) fn forget_call(&mut self, target: &Expr, args: &[Arg]) -> Result<Option<String>> {
        let local = |name: &str| self.scopes.iter().any(|s| s.contains_key(name));
        let (owner, name) = match &target.kind {
            E::Name(name) if !local(name) => (self.module, name),
            E::Property(alias, name, false, _) => {
                let E::Name(alias) = &alias.kind else {
                    return Ok(None);
                };
                let owner = self.cx.modules[self.module].imports.get(alias);
                match owner.filter(|_| !local(alias)) {
                    Some(&owner) => (owner, name),
                    None => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        let Some(&id) = self.cx.names[owner].get(name.as_str()) else {
            return Ok(None);
        };
        let f = self.cx.functions[id - 1].1;
        let Some(&forgetter) = self.cx.forgettable.get(&std::ptr::from_ref(f)) else {
            return Ok(None);
        };
        self.reachable(owner, id, span(target))?;
        if args.is_empty() {
            let Some(forget) = self.cx.forgetters.get(&forgetter).cloned() else {
                return Ok(None);
            };
            for slot in forget.slots {
                let slot = self.key(&slot);
                self.emit(Op::String(slot));
                let name = self.key("#slotForget");
                self.emit(Op::Method(name as u32, 0));
                self.emit(Op::Pop);
            }
            self.emit(Op::Null);
            return Ok(Some("null".into()));
        }
        #[cfg(feature = "host")]
        self.check_steering(owner, id, span(target))?;
        self.bind_call(owner, forgetter, args, None).map(Some)
    }

    /// Before an add-on that keeps results does anything: what was cleared
    /// after this point is not kept by it.
    pub(super) fn take_ticket(&mut self) -> Result<()> {
        let Some(next) = self.next.as_ref().filter(|n| n.keeps) else {
            return Ok(());
        };
        let slot = self.key(&next.slot.clone());
        self.emit(Op::String(slot));
        let name = self.key("#slotTicket");
        self.emit(Op::Method(name as u32, 0));
        let kept = self.slot()?;
        self.emit(Op::Store(kept));
        self.ticket = Some(kept);
        Ok(())
    }

    /// `slot.get(call.key)` and `slot.put(call.key, value, age)`.
    fn slot_call(&mut self, method: &str, args: &[Arg], at: Span) -> Result<String> {
        let Some(next) = &self.next else {
            unreachable!("only an add-on has a slot")
        };
        let (kind, slot) = (next.kind.clone(), next.slot.clone());
        let slot = self.key(&slot);
        self.emit(Op::String(slot));
        let count = if method == "get" { 1 } else { 3 };
        if args.len() != count || args.iter().any(|a| a.label.is_some()) {
            return Err(slot_error(
                at,
                "Expected slot.get(call.key) or slot.put(call.key, value, 5m)",
            ));
        }
        // Any other key could hand one caller what another one's arguments
        // gave, past the guards of both.
        if !self.call_key(&args[0].value)? {
            return Err(slot_error(
                (args[0].start, args[0].end),
                "A slot is read and written only under call.key",
            ));
        }
        if let [_, value, age] = args {
            let actual = self.expr_for(&value.value, &kind)?;
            self.cast(&actual, &kind, Some(&value.value))?;
            let actual = self.expr(&age.value)?;
            self.cast(&actual, "duration", Some(&age.value))?;
            match self.ticket {
                Some(kept) => self.emit(Op::Load(kept)),
                None => self.emit(Op::Null),
            };
            let name = self.key("#slotPut");
            self.emit(Op::Method(name as u32, 4));
            return Ok("null".into());
        }
        let name = self.key("#slotGet");
        self.emit(Op::Method(name as u32, 1));
        let found = if kind == "any" || kind.ends_with('?') {
            kind
        } else {
            format!("{kind}?")
        };
        if found != "any" {
            // Hold it to the declared result again. One that fails is a miss.
            self.fits_or_null(&found)?;
        }
        Ok(found)
    }

    /// The value on the stack, or null when it is not of this type.
    pub(super) fn fits_or_null(&mut self, kind: &str) -> Result<()> {
        let kept = self.slot()?;
        self.emit(Op::Store(kept));
        let guard = self.emit(Op::Guard(0, false));
        self.emit(Op::Load(kept));
        // A list of a declared type is checked through a rule of its own.
        let checked = match item_rule(kind) {
            Some(item) => format!("#{}?", self.cx.list_rule(item)),
            None => kind.to_owned(),
        };
        let ty = self.key(&checked);
        self.emit(Op::Boundary(ty));
        self.emit(Op::Unguard);
        let done = self.emit(Op::Jump(0));
        self.patch(guard);
        self.emit(Op::Pop);
        self.emit(Op::Null);
        self.patch(done);
        Ok(())
    }

    /// `next()` in an add-on: the wrapped function's result.
    pub(super) fn next_call(&mut self, target: &Expr, args: &[Arg]) -> Result<Option<String>> {
        if self.next.is_some()
            && let Some(method) = slot_method(target)
        {
            return self.slot_call(method, args, span(target)).map(Some);
        }
        let Some(next) = self.next.as_ref().filter(|_| is_next(target)) else {
            return Ok(None);
        };
        let (id, kind, params) = (next.id, next.kind.clone(), next.params);
        self.forward(id, params)?;
        Ok(Some(kind))
    }

    /// Whether this is an add-on's own code. A local function expanded into
    /// it cannot call `next()`.
    pub(super) fn wraps(&self) -> bool {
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
        let guard = self.emit(Op::Guard(0, false));
        self.block(body)?;
        self.emit(Op::Unguard);
        let done = self.emit(Op::Jump(0));
        self.patch(guard);
        #[cfg(feature = "debug")]
        self.note_handler([]);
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
