//! Scoped calls are a compile-time protocol. The VM sees direct calls,
//! lexical slots and branches, with no handler objects or lookup tables.
use super::*;
use crate::syntax::Child;

pub(crate) fn scope_member(name: &str, prefix: &str) -> Option<String> {
    let suffix = name.strip_prefix(prefix)?;
    let mut chars = suffix.chars();
    let first = chars.next()?;
    first
        .is_ascii_uppercase()
        .then(|| format!("{}{}", first.to_ascii_lowercase(), chars.as_str()))
}

fn hook_name(prefix: &str, name: &str, at: Span) -> Result<String> {
    // Invert scope_member exactly. Never bind both Use and use to modifyUse.
    let mut chars = name.chars();
    let Some(first) = chars.next().filter(char::is_ascii_lowercase) else {
        return Err(err(
            "KS_CALL",
            at,
            "Expected a lower camelCase block member",
        ));
    };
    Ok(format!(
        "{prefix}{}{}",
        first.to_ascii_uppercase(),
        chars.as_str()
    ))
}

pub(crate) fn scope_child(block: &Function, child: &Function) -> bool {
    scope_hook(block, child)
        && !matches!(
            child.name.as_str(),
            "block" | "matches" | "finish" | "handle" | "context" | "field"
        )
        && !["leave", "modify", "optional", "required", "matches"]
            .iter()
            .any(|prefix| scope_member(&child.name, prefix).is_some())
}

pub(crate) fn scope_hook(block: &Function, child: &Function) -> bool {
    receiver_hook(block, child) && child.result == block.result
}

fn receiver_hook(block: &Function, child: &Function) -> bool {
    block.export
        && child.export
        && child.params.first().is_some_and(|p| {
            p.name == "self"
                && Some(&p.ty) == block.result.as_ref()
                && !p.optional
                && p.group.is_none()
                && p.default.is_none()
        })
}

pub(crate) fn scope_fields(args: &[Arg], brace: usize) -> Result<Vec<Child>> {
    let (_, fields) = args.split_at(args.partition_point(|arg| arg.start < brace));
    let mut members = vec![];
    for field in fields {
        let (Some(name), E::Name(kind)) = (&field.label, &field.value.kind) else {
            return Err(err(
                "KS_SIGNATURE",
                span(&field.value),
                "Expected a field type name",
            ));
        };
        members.push(Child {
            name: name.clone(),
            property: Some((field.value.start, kind.clone())),
            method: None,
            modifiers: vec![],
            args: vec![],
            children: None,
            body: None,
            start: field.start,
            end: field.end,
        });
    }
    Ok(members)
}

struct Contract<'a> {
    alias: &'a Expr,
    owner: usize,
    block: &'a Function,
    state: String,
    selection: Option<Selection>,
    exits: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Selection {
    test: usize,
    hit: usize,
    miss: usize,
    slot: usize,
    one: usize,
    two: usize,
}

// A return inside a handler must leave only that handler. The lexical
// environment stays in the enclosing frame, even for nested scoped calls.
pub(super) struct Handler {
    result: String,
    first_local: usize,
    exits: Vec<usize>,
}

impl Compiler<'_, '_> {
    fn scoped_export(&self, owner: usize, name: &str, at: Span) -> Result<usize> {
        let id = *self.cx.names[owner]
            .get(name)
            .ok_or_else(|| err("KS_CALL", at, &format!("Missing block export {name}")))?;
        self.check_access(owner, id, at)?;
        Ok(id)
    }

    fn exported(&self, owner: usize, name: &str) -> bool {
        self.cx.names[owner]
            .get(name)
            .is_some_and(|id| self.cx.functions[id - 1].1.export)
    }

    // Brace fields remain ordinary named arguments unless this library
    // defines a declaration contract. A direct .block() stays a normal call.
    pub(super) fn declaration_block(
        &mut self,
        owner: usize,
        init: usize,
        alias: &Expr,
        brace: usize,
        args: &[Arg],
    ) -> Option<Result<String>> {
        let block = self.cx.functions[init - 1].1;
        if !self.cx.names[owner]
            .get("field")
            .is_some_and(|id| receiver_hook(block, self.cx.functions[id - 1].1))
        {
            if self.cx.names[owner].iter().any(|(name, id)| {
                scope_member(name, "required").is_some()
                    && receiver_hook(block, self.cx.functions[*id - 1].1)
            }) {
                return Some(self.scoped_call(alias, args, &[]));
            }
            return None;
        }
        Some(scope_fields(args, brace).and_then(|members| {
            self.scoped_call(alias, &args[..args.len() - members.len()], &members)
        }))
    }

    pub(super) fn scoped_call(
        &mut self,
        alias: &Expr,
        args: &[Arg],
        children: &[Child],
    ) -> Result<String> {
        let E::Name(name) = &alias.kind else {
            unreachable!()
        };
        let owner = *self.cx.modules[self.module]
            .imports
            .get(name)
            .ok_or_else(|| err("KS_IMPORT", span(alias), "Import a block library directly"))?;
        let init = self.scoped_export(owner, "block", span(alias))?;
        let block = self.cx.functions[init - 1].1;
        let state = self.bind_call(owner, init, args, None)?;
        if !rule_id(&state).is_some_and(|id| {
            let decl = self.cx.declarations[id];
            decl.export && decl.base == "interface" && !state.ends_with('?')
        }) {
            return Err(err(
                "KS_SIGNATURE",
                span(alias),
                "A scoped block must return an exported interface",
            ));
        }
        let mut contract = Contract {
            alias,
            owner,
            block,
            state,
            selection: None,
            exits: vec![],
        };
        let mut declared = HashSet::new();
        let mut methods = HashSet::new();
        let at = self.at;
        for child in children {
            self.at = (child.start, child.start + child.name.len());
            if child.property.is_some() || child.method.is_some() {
                if !declared.insert(&child.name) {
                    return Err(err("KS_DUPLICATE", self.at, "Duplicate block declaration"));
                }
                if let Some((type_start, kind)) = &child.property {
                    let id = self.fixed_hook(&contract, "field", 3)?;
                    if !scope_hook(block, self.cx.functions[id - 1].1) {
                        return Err(err(
                            "KS_SIGNATURE",
                            self.at,
                            "field must return the block type",
                        ));
                    }
                    let text = |s: &str, start, end| Arg {
                        label: None,
                        start,
                        end,
                        value: Expr {
                            start,
                            end,
                            kind: E::Str(s.into()),
                        },
                    };
                    let fields = [
                        text(&child.name, child.start, child.start + child.name.len()),
                        text(kind, *type_start, child.end),
                    ];
                    self.bind_call(owner, id, &fields, Some((&contract.state, alias)))?;
                } else if let Some(method) = &child.method {
                    methods.insert(child.name.as_str());
                    self.block_method(&contract, method)?;
                }
            } else {
                self.block_child(&mut contract, child)?;
            }
        }
        self.at = at;
        for (&name, &id) in &self.cx.names[owner] {
            let f = self.cx.functions[id - 1].1;
            if let Some(member) = scope_member(name, "required")
                && receiver_hook(block, f)
                && !methods.contains(member.as_str())
            {
                return Err(err(
                    "KS_MISSING",
                    args.first()
                        .filter(|arg| arg.implicit_name().is_some())
                        .map_or(span(alias), |a| span(&a.value)),
                    &format!("Missing required block method {member}"),
                ));
            }
        }
        if let Some(s) = contract.selection {
            self.emit(Op::Call(s.miss, s.one));
            for i in contract.exits {
                self.patch(i)
            }
            self.clear_from(s.slot);
            self.live = s.slot;
            return Ok(self.cx.resolve(
                owner,
                self.cx.functions[s.miss - 1].1.result.as_deref().unwrap(),
            ));
        }
        Ok(contract.state)
    }

    fn fixed_hook(&self, c: &Contract, name: &str, count: usize) -> Result<usize> {
        let id = self.scoped_export(c.owner, name, self.at)?;
        let f = self.cx.functions[id - 1].1;
        if !receiver_hook(c.block, f)
            || f.params.len() != count
            || f.result.is_none()
            || f.params
                .iter()
                .any(|p| p.optional || p.group.is_some() || p.default.is_some())
        {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                &format!("Invalid block hook {name}"),
            ));
        }
        Ok(id)
    }

    fn block_method(&mut self, c: &Contract, method: &Function) -> Result<()> {
        let required = hook_name("required", &method.name, self.at)?;
        let optional = hook_name("optional", &method.name, self.at)?;
        let hook = if self.exported(c.owner, &required) {
            if self.exported(c.owner, &optional) {
                return Err(err("KS_SIGNATURE", self.at, "Ambiguous block method"));
            }
            required
        } else {
            optional
        };
        let id = self.scoped_export(c.owner, &hook, self.at)?;
        let f = self.cx.functions[id - 1].1;
        if !scope_hook(c.block, f) || !method.params.is_empty() || !matches!(f.params.len(), 1 | 2)
        {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                "Expected a parameterless method and a state hook",
            ));
        }
        self.fixed_hook(c, &hook, f.params.len())?;
        let value = f.params.get(1).map(|p| self.cx.resolve(c.owner, &p.ty));
        if let Some(result) = &method.result
            && value.as_ref() != Some(&self.cx.checked_type(self.module, result, self.at)?)
        {
            return Err(err("KS_SIGNATURE", self.at, "Incorrect method result type"));
        }
        let guard = hook_name("matches", &method.name, self.at)?;
        let first = self.live;
        let skip = if self.exported(c.owner, &guard) {
            let test = self.fixed_hook(c, &guard, 1)?;
            if self.cx.functions[test - 1].1.result.as_deref() != Some("bool") {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    "Expected a boolean method guard",
                ));
            }
            let slot = self.slot()?;
            self.emit(Op::Store(slot));
            self.emit(Op::Load(slot));
            self.emit(Op::Load(slot));
            let one = self.layout(vec![0]);
            self.emit(Op::Call(test, one));
            Some(self.emit(Op::BranchFalse(0)))
        } else {
            None
        };
        self.handler_body(&method.body, value.unwrap_or_default())?;
        let layout = self.layout((0..f.params.len()).collect());
        self.emit(Op::Call(id, layout));
        if let Some(skip) = skip {
            self.patch(skip);
            self.clear_from(first);
            self.live = first;
        }
        Ok(())
    }

    fn block_child(&mut self, c: &mut Contract, child: &Child) -> Result<()> {
        self.at = (child.start, child.end);
        let member = (child.start, child.start + child.name.len());
        let id = self.scoped_export(c.owner, &child.name, member)?;
        if !scope_child(c.block, self.cx.functions[id - 1].1) {
            return Err(err(
                "KS_SIGNATURE",
                member,
                "Expected an exported child taking and returning the block type",
            ));
        }
        let leave = hook_name("leave", &child.name, member)?;
        let group = self.exported(c.owner, &leave);
        let selection = self.exported(c.owner, "matches");
        let mut args = child.args.as_slice();
        let mut reference = None;
        if selection
            && !group
            && child.body.is_none()
            && let Some((last, rest)) = args.split_last()
            && (last.label.is_none() || last.label.as_deref() == Some("handler"))
            && matches!(last.value.kind, E::Name(_) | E::Property(_, _, false))
        {
            args = rest;
            reference = Some(&last.value);
        }
        self.bind_call(c.owner, id, args, Some((&c.state, c.alias)))?;
        if group {
            if !child.modifiers.is_empty() {
                return Err(err(
                    "KS_SIGNATURE",
                    member,
                    "Modifiers require a leaf child",
                ));
            }
            let end = self.fixed_hook(c, &leave, 1)?;
            if !scope_hook(c.block, self.cx.functions[end - 1].1) {
                return Err(err(
                    "KS_SIGNATURE",
                    member,
                    "Group exit must return the block type",
                ));
            }
            if let Some(children) = &child.children {
                for nested in children {
                    self.block_child(c, nested)?;
                }
            } else if let Some(stmts) = &child.body {
                for stmt in stmts {
                    let nested = Child::from_statement(stmt).ok_or_else(|| {
                        err(
                            "KS_SIGNATURE",
                            (stmt.start, stmt.end),
                            "Expected a child call",
                        )
                    })?;
                    self.block_child(c, &nested)?;
                }
            } else {
                return Err(err("KS_SIGNATURE", member, "Group requires children"));
            }
            self.at = member;
            self.bind_call(c.owner, end, &[], Some((&c.state, c.alias)))?;
            return Ok(());
        }
        for m in &child.modifiers {
            self.at = (m.start, m.start + m.name.len());
            let id =
                self.scoped_export(c.owner, &hook_name("modify", &m.name, self.at)?, self.at)?;
            if !scope_hook(c.block, self.cx.functions[id - 1].1) {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    "Expected a modifier taking and returning the block type",
                ));
            }
            self.bind_call(c.owner, id, &m.args, Some((&c.state, c.alias)))?;
        }
        self.at = member;
        if child.children.is_some() || (!selection && child.body.is_some()) {
            return Err(err("KS_SIGNATURE", member, "Unexpected child body"));
        }
        if !selection {
            return Ok(());
        }
        if child.body.is_none() && reference.is_none() {
            return Err(err(
                "KS_SIGNATURE",
                member,
                "This block requires a handler body",
            ));
        }
        if c.selection.is_none() {
            let test = self.fixed_hook(c, "matches", 1)?;
            let hit = self.fixed_hook(c, "handle", 2)?;
            let miss = self.fixed_hook(c, "finish", 1)?;
            if self.cx.functions[test - 1].1.result.as_deref() != Some("bool")
                || self.cx.functions[hit - 1].1.result != self.cx.functions[miss - 1].1.result
            {
                return Err(err(
                    "KS_SIGNATURE",
                    member,
                    "Expected matches(self): bool, handle(self, value) and finish(self) with matching results",
                ));
            }
            c.selection = Some(Selection {
                test,
                hit,
                miss,
                slot: self.slot()?,
                one: self.layout(vec![0]),
                two: self.layout(vec![0, 1]),
            });
        }
        let s = c.selection.unwrap();
        self.emit(Op::Store(s.slot));
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(s.test, s.one));
        let next = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(s.slot));
        let value = self
            .cx
            .resolve(c.owner, &self.cx.functions[s.hit - 1].1.params[1].ty);
        if let Some(target) = reference {
            self.handler_reference(c, target, &value, s)?;
        } else {
            self.handler_body(child.body.as_ref().unwrap(), value)?;
        }
        self.at = member;
        self.emit(Op::Call(s.hit, s.two));
        c.exits.push(self.emit(Op::Jump(0)));
        self.patch(next);
        self.emit(Op::Load(s.slot));
        Ok(())
    }

    fn handler_reference(
        &mut self,
        c: &Contract,
        target: &Expr,
        value: &str,
        s: Selection,
    ) -> Result<()> {
        self.at = span(target);
        let first = self.live;
        let mut args = vec![];
        self.scopes.push(HashMap::new());
        let parameterless = match &target.kind {
            E::Name(name) => {
                if let Some(b) = self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
                    if b.kind != "#lambda" {
                        return Err(err("KS_CALL", self.at, "Expected a handler function"));
                    }
                    self.lambdas[&b.slot].function.params.is_empty()
                } else {
                    self.cx.names[self.module]
                        .get(name.as_str())
                        .is_some_and(|id| self.cx.functions[id - 1].1.params.is_empty())
                }
            }
            E::Property(alias, name, false) => {
                matches!(&alias.kind, E::Name(n) if self.cx.modules[self.module].imports.get(n)
                    .and_then(|owner| self.cx.names[*owner].get(name.as_str()))
                    .is_some_and(|id| self.cx.functions[id-1].1.params.is_empty()))
            }
            _ => false,
        };
        if !parameterless && self.exported(c.owner, "context") {
            let id = self.fixed_hook(c, "context", 1)?;
            self.emit(Op::Load(s.slot));
            self.emit(Op::Call(id, s.one));
            let ty = self.cx.resolve(
                c.owner,
                self.cx.functions[id - 1].1.result.as_deref().unwrap(),
            );
            let slot = self.declare("#context", ty, false)?;
            self.emit(Op::Store(slot));
            args.push(Arg {
                label: None,
                start: target.start,
                end: target.end,
                value: Expr {
                    kind: E::Name("#context".into()),
                    start: target.start,
                    end: target.end,
                },
            });
        }
        let actual = self.call(target, &args)?;
        self.cast(&actual, value, None)?;
        self.pop_scope();
        self.clear_from(first);
        self.live = first;
        Ok(())
    }

    fn handler_body(&mut self, stmts: &[Stmt], result: String) -> Result<()> {
        if !result.is_empty() && !returns(stmts) {
            return Err(err(
                "KS_RETURN",
                self.at,
                "A block handler must return a value on every path",
            ));
        }
        let outer = self.handler.replace(Box::new(Handler {
            result,
            first_local: self.live,
            exits: vec![],
        }));
        let loops = std::mem::take(&mut self.loops);
        let regions = std::mem::take(&mut self.regions);
        self.block(stmts)?;
        self.regions = regions;
        self.loops = loops;
        let handler = std::mem::replace(&mut self.handler, outer).unwrap();
        if handler.result.is_empty() {
            self.emit(Op::Null);
        }
        for i in handler.exits {
            self.patch(i)
        }
        if handler.result.is_empty() {
            self.emit(Op::Pop);
        }
        Ok(())
    }

    pub(super) fn handler_return(&mut self, value: Option<&Expr>) -> Result<()> {
        if self.handler.as_ref().unwrap().result.is_empty() {
            if value.is_some() {
                return Err(err("KS_RETURN", self.at, "Unexpected method result"));
            }
            self.emit(Op::Null);
            return self.finish_exit(Exit::Return);
        }
        let value = value.ok_or_else(|| err("KS_RETURN", self.at, "Expected a handler result"))?;
        let expected = self.handler.as_ref().unwrap().result.clone();
        let actual = self.expr_for(value, &expected)?;
        self.cast(&actual, &expected, Some(value))?;
        self.finish_exit(Exit::Return)
    }
    pub(super) fn handler_exit(&mut self) {
        self.clear_from(self.handler.as_ref().unwrap().first_local);
        let i = self.emit(Op::Jump(0));
        self.handler.as_mut().unwrap().exits.push(i);
    }
}

// A local function captures lexical slots, never the call site's names.
// The declaration and each invocation share the compiler's expansion budget.
pub(super) struct Lambda {
    function: Function,
    bindings: HashMap<String, Binding>,
    size: usize,
}

impl Compiler<'_, '_> {
    pub(super) fn lambda(&mut self, name: &str, f: &Function, size: usize) -> Result<()> {
        if f.params
            .iter()
            .any(|p| p.default.is_some() || p.group.is_some() || p.optional)
        {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                "Expected required local parameters",
            ));
        }
        let count = self.scopes.iter().map(HashMap::len).sum::<usize>();
        self.lambda_work += size + count * 64;
        if self.lambda_work > 1_048_576 {
            return Err(err("KS_LIMIT", self.at, "Local function expansion limit"));
        }
        let bindings = self
            .scopes
            .iter()
            .flat_map(|s| s.iter().map(|(k, v)| (k.clone(), v.clone())))
            .collect();
        let slot = self.declare(name, "#lambda".into(), false)?;
        self.lambdas.insert(
            slot,
            std::rc::Rc::new(Lambda {
                function: f.clone(),
                bindings,
                size,
            }),
        );
        Ok(())
    }

    pub(super) fn lambda_call(&mut self, slot: usize, args: &[Arg]) -> Result<String> {
        let lambda = self.lambdas[&slot].clone();
        let f = &lambda.function;
        if args.len() != f.params.len() || args.iter().any(|a| a.label.is_some()) {
            return Err(err(
                "KS_ARGUMENT",
                self.at,
                "Expected positional local arguments",
            ));
        }
        self.lambda_work += lambda.size + lambda.bindings.len() * 64;
        if self.lambda_depth >= 12 || self.lambda_work > 1_048_576 {
            return Err(err("KS_LIMIT", self.at, "Local function expansion limit"));
        }
        let first = self.live;
        let mut kinds = vec![];
        for (arg, param) in args.iter().zip(&f.params) {
            let expected = self.cx.checked_type(self.module, &param.ty, self.at)?;
            let actual = self.expr_for(&arg.value, &expected)?;
            self.cast(&actual, &expected, Some(&arg.value))?;
            kinds.push(if expected == "any" { actual } else { expected });
        }
        let saved = std::mem::replace(
            &mut self.scopes,
            vec![lambda.bindings.clone(), HashMap::new()],
        );
        for (param, kind) in f.params.iter().zip(kinds).rev() {
            let local = self.declare(&param.name, kind, false)?;
            self.emit(Op::Store(local));
        }
        let ty =
            self.cx
                .checked_type(self.module, f.result.as_deref().unwrap_or("any"), self.at)?;
        self.lambda_depth += 1;
        let caught = std::mem::take(&mut self.caught);
        self.handler_body(&f.body, ty.clone())?;
        self.caught = caught;
        self.lambda_depth -= 1;
        self.pop_scope();
        self.scopes = saved;
        self.clear_from(first);
        self.live = first;
        Ok(ty)
    }
}
