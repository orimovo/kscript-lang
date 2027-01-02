//! Scoped calls lower to direct calls and branches. Declared methods
//! are separate bodies attached to the completed interface value.
use super::*;
use crate::syntax::{Child, FIELD_TYPE, FITS_CALL, Param};

/// The `FieldType` members the compiler answers: whether a field has a
/// default, where the ID it holds is stored, whether the library fills it
/// and whether it is `private set`.
const HAS_DEFAULT: &str = "hasDefault";
const REFERENCES: &str = "references";
const FILLED: &str = "filled";
const SET_PRIVATELY: &str = "setPrivately";
/// The member through which a library asks for the check of a stored value.
const FITS: &str = "fits";
const FITS_TYPE: &str = "fn(any): bool";
#[cfg(feature = "host")]
mod after;
#[cfg(feature = "host")]
mod asks;
#[cfg(feature = "host")]
mod inject;
#[cfg(feature = "host")]
mod reads;
#[cfg(feature = "host")]
mod refused;

pub(crate) fn scope_member(name: &str, prefix: &str) -> Option<String> {
    let suffix = name.strip_prefix(prefix)?;
    let mut chars = suffix.chars();
    let first = chars.next()?;
    first
        .is_ascii_uppercase()
        .then(|| format!("{}{}", first.to_ascii_lowercase(), chars.as_str()))
}

pub(super) fn hook_name(prefix: &str, name: &str, at: Span) -> Result<String> {
    // Invert scope_member exactly. Never bind both Use and use to modifyUse.
    let mut chars = name.chars();
    let Some(first) = chars.next().filter(char::is_ascii_lowercase) else {
        return Err(err(
            "KS_CALL",
            at,
            text!("Expected a lower camelCase block member"),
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
            "block"
                | "matches"
                | "finish"
                | "handle"
                | "handleText"
                | "context"
                | "field"
                | "member"
                | "fail"
                | "param"
                | "reject"
                | "expectFiles"
                | "takeFiles"
        )
        && ![
            "leave", "modify", "guard", "optional", "required", "matches",
        ]
        .iter()
        .any(|prefix| scope_member(&child.name, prefix).is_some())
}

pub(crate) fn scope_hook(block: &Function, child: &Function) -> bool {
    receiver_hook(block, child) && child.result == block.result
}

pub(crate) fn receiver_hook(block: &Function, child: &Function) -> bool {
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

/// `->refused(page)` of a leaf calls this hook. No library writes a modifier.
pub(crate) const PAGE_HOOK: &str = "handleRefused";
pub(crate) const PAGE_MODIFIER: &str = "refused";
/// `->reads(Name)` of a leaf names the mapping of its JSON body.
pub(crate) const READS_MODIFIER: &str = "reads";

/// Whether this block tells a form from JSON, so that a mapping may read the
/// JSON alone.
pub(crate) fn form_receiver(block: &Function, hook: &Function) -> bool {
    hook.name == "form"
        && hook.params.len() == 1
        && hook.result != block.result
        && receiver_hook(block, hook)
}

/// Whether this block shows a refused form with a page of the application.
pub(crate) fn page_hook(block: &Function, hook: &Function) -> bool {
    cfg!(feature = "host")
        && hook.name == PAGE_HOOK
        && hook.params.len() == 3
        && receiver_hook(block, hook)
}

pub(crate) fn scope_fields(args: &[Arg], brace: usize) -> Result<Vec<Child>> {
    let (_, fields) = args.split_at(args.partition_point(|arg| arg.start < brace));
    let mut members = vec![];
    for field in fields {
        let (Some(name), E::Name(kind)) = (&field.label, &field.value.kind) else {
            return Err(err(
                "KS_SIGNATURE",
                span(&field.value),
                text!("Expected a field type name"),
            ));
        };
        members.push(Child {
            set_privately: false,
            name: name.clone(),
            property: Some((field.value.start, kind.clone())),
            method: None,
            action: false,
            computed: false,
            look: false,
            rule: None,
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
    // Lazy guards of the enclosing groups, outermost first. Each holds the
    // guard hook and the application expression the hook never receives.
    guards: Vec<(usize, Arg, Vec<Arg>)>,
    // The module each group guard was written in (F17: an app entry).
    guard_modules: Vec<usize>,
    // Models a leaf's guards bind, as (parameter, record, slot). The first
    // guard binds, later guards and the handler reuse that record.
    shared: Vec<(String, String, usize)>,
    // Typed route segments of the enclosing groups and the current leaf.
    typed: Vec<Typed>,
    // The leaf's segments no guard or handler parameter has read yet.
    unchecked: Vec<Typed>,
    // The handler's own `->can` policies, asked before a rejection that
    // would otherwise tell a refused caller about the body or a record.
    deferred: Option<Deferred>,
    // The hook that reads the leaf's form with files, called for its typed
    // body, and the jumps of a form it refuses.
    #[cfg(feature = "host")]
    take: Option<usize>,
    #[cfg(feature = "host")]
    refused: Vec<usize>,
    // The slots that got the raw request before that.
    #[cfg(feature = "host")]
    requests: Vec<usize>,
    // One past the highest shared slot, cleared where the exits land.
    top: usize,
    // The literal path of each enclosing group, `None` when not literal.
    paths: Vec<Option<String>>,
    // The leaf has a guard taking parameters. Its handler then reads path
    // segments only, so the guard and the handler see one record. Holds the
    // leaf's full literal path when every part is literal.
    keyed: Option<Option<String>>,
    // The leaf's full literal path, `None` when any part is not literal.
    leaf: Option<String>,
    // The record the block declares through its name, which a method hook's
    // `Self` parameter stands for.
    record: Option<String>,
    // `->refused(page)` of the current leaf.
    #[cfg(feature = "host")]
    page: Option<refused::Page>,
    // `->reads(Mapping)` of the current leaf, as the mapping's rule.
    #[cfg(feature = "host")]
    reads: Option<String>,
    // `->timeout(30s)` of the current leaf, in milliseconds.
    #[cfg(feature = "host")]
    timeout: Option<i64>,
    // `asks: check` of the enclosing groups, outermost first.
    #[cfg(feature = "host")]
    budgets: Vec<asks::Budget>,
    // The one of the current leaf, and the records its handler holds that a
    // question about their model leaves out.
    #[cfg(feature = "host")]
    budget: Option<asks::Budget>,
    #[cfg(feature = "host")]
    edited: Vec<asks::Edited>,
    // Every child of the block and the module that has it, for `to: signIn`.
    #[cfg(feature = "host")]
    tree: &'a [Child],
    #[cfg(feature = "host")]
    home: usize,
    // The declared function of the current leaf.
    #[cfg(feature = "host")]
    handler: Option<(usize, usize)>,
}

#[derive(Clone, Copy)]
struct Selection {
    test: usize,
    hit: usize,
    // The optional `handleText(self, value: string)` hook.
    text: Option<usize>,
    miss: usize,
    fail: Option<usize>,
    // The optional `send(self, answer)` hook, which ends every answer.
    #[cfg(feature = "host")]
    send: Option<usize>,
    slot: usize,
    one: usize,
    two: usize,
}

/// Where typed parameters are filled: a handler (state already loaded and
/// inside the `fail` guard) or a lazy guard (state in a local slot).
#[derive(Clone, Copy)]
struct Site {
    // The text hook: `param` for a handler, `pathParam` for a guard.
    hook: &'static str,
    slot: usize,
    loaded: bool,
    guarded: bool,
    #[cfg_attr(not(feature = "host"), allow(dead_code))]
    one: usize,
    two: usize,
    hit: usize,
}

/// A route literal's `:name<Type>`, with its type resolved where written.
#[derive(Clone)]
struct Typed {
    name: String,
    ty: String,
    // The module and span of the literal.
    module: usize,
    start: usize,
    end: usize,
}

#[derive(Clone)]
struct Deferred {
    owner: usize,
    // Each `->can` statement of the handler, as its body runs it.
    guards: Vec<(Expr, Vec<String>)>,
    // The parameter filled from the older `context` hook.
    context: Option<String>,
}

/// Which selection hook a handler's returns feed. Without a `handleText`
/// hook every return is `Value`, checked against `handle`'s value type. With
/// one, every return must agree: text (a `string` or a refinement of it)
/// binds `handleText`, a value of a named hook's own type binds that hook and
/// anything else binds `handle`. Mixing them in one handler is `KS_TYPE`,
/// whichever comes first.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Hook {
    Value,
    Open,
    Text,
    Typed,
    // A hook picked by the handler's declared result type (F22).
    Named(usize),
}

// A return inside a handler must leave only that handler. The lexical
// environment stays in the enclosing frame, even for nested scoped calls.
pub(super) struct Handler {
    result: String,
    hook: Hook,
    first_local: usize,
    exits: Vec<usize>,
    // A route handler, whose returns are data for a client.
    data: bool,
    // The block has a `handleText`.
    text: bool,
    // The block's `handleX(self, value: T)` hooks by the exact type `T`.
    named: Vec<(String, usize)>,
    // A caller may catch a result of the wrong type.
    raises: bool,
    // The check of a result that a `try` of the body itself must not catch.
    late: Option<(Op, Span)>,
    // A function value with no written result may end without one.
    open: bool,
}

/// What a refusal says. Also how a compiled guard is told from other code.
pub(super) const REFUSED: &str = "Refused by a policy";

impl Compiler<'_, '_> {
    fn scoped_export(&self, owner: usize, name: &str, at: Span) -> Result<usize> {
        let id = *self.cx.names[owner]
            .get(name)
            .ok_or_else(|| err("KS_CALL", at, &format!("Missing block export {name}")))?;
        self.check_access(owner, id, at)?;
        Ok(id)
    }

    /// How many leading parameters the library fills itself: one when it
    /// exports a `context` hook (the older handler shape), else none.
    fn ctx_skip(&self, c: &Contract) -> usize {
        usize::from(self.exported(c.owner, "context"))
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
        let hook = |name: &str| {
            self.cx.names[owner]
                .get(name)
                .is_some_and(|id| receiver_hook(block, self.cx.functions[id - 1].1))
        };
        if !(hook("field") || cfg!(feature = "host") && hook("member")) {
            if self.cx.names[owner].iter().any(|(name, id)| {
                (scope_member(name, "required").is_some()
                    || scope_member(name, "optional").is_some())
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
            .ok_or_else(|| {
                err(
                    "KS_IMPORT",
                    span(alias),
                    text!("Import a block library directly"),
                )
            })?;
        let init = self.scoped_export(owner, "block", span(alias))?;
        let block = self.cx.functions[init - 1].1;
        let name = args.first().filter(|arg| arg.implicit_name().is_some());
        match (block.block_name(), name) {
            (None, Some(arg)) => {
                return Err(err(
                    "KS_SIGNATURE",
                    span(&arg.value),
                    text!("This block does not accept a name"),
                ));
            }
            // Command registrations can supply the same name explicitly
            // without declaring a local binding.
            (Some(param), None)
                if param.default.is_none()
                    && !args.iter().any(|arg| arg.label.as_deref() == Some("name")) =>
            {
                return Err(err(
                    "KS_SIGNATURE",
                    span(alias),
                    text!("This block requires a name"),
                ));
            }
            _ => {}
        }
        self.exposure_flag(owner, args)?;
        // `routes(after: stamp) { .. }` covers every answer, a 404 too.
        #[cfg(feature = "host")]
        let (mut afters, mut own) = (vec![], args.to_vec());
        #[cfg(feature = "host")]
        own.retain(|arg| {
            let after = arg
                .label
                .as_deref()
                .is_some_and(|l| self.is_after(owner, l));
            if after {
                afters.push(self.after(&arg.value));
            }
            !after
        });
        #[cfg(feature = "host")]
        let args = own.as_slice();
        let state = match self.default_table(owner, block, args)? {
            Some(table) => {
                let args: Vec<Arg> = args.iter().cloned().chain([table]).collect();
                self.bind_call(owner, init, &args, None)?
            }
            None => self.bind_call(owner, init, args, None)?,
        };
        if !rule_id(&state).is_some_and(|id| {
            let decl = self.cx.declarations[id];
            decl.export && decl.base == "interface" && !state.ends_with('?')
        }) {
            return Err(err(
                "KS_SIGNATURE",
                span(alias),
                text!("A scoped block must return an exported interface"),
            ));
        }
        let mut contract = Contract {
            alias,
            owner,
            block,
            state,
            selection: None,
            exits: vec![],
            guards: vec![],
            guard_modules: vec![],
            shared: vec![],
            typed: vec![],
            unchecked: vec![],
            deferred: None,
            #[cfg(feature = "host")]
            take: None,
            #[cfg(feature = "host")]
            refused: vec![],
            #[cfg(feature = "host")]
            requests: vec![],
            top: 0,
            paths: vec![],
            keyed: None,
            leaf: None,
            #[cfg(feature = "host")]
            page: None,
            #[cfg(feature = "host")]
            reads: None,
            #[cfg(feature = "host")]
            timeout: None,
            #[cfg(feature = "host")]
            budgets: vec![],
            #[cfg(feature = "host")]
            budget: None,
            #[cfg(feature = "host")]
            edited: vec![],
            #[cfg(feature = "host")]
            tree: children,
            #[cfg(feature = "host")]
            home: self.module,
            #[cfg(feature = "host")]
            handler: None,
            record: args
                .first()
                .and_then(|arg| arg.implicit_name())
                .map(str::to_owned),
        };
        let record = args.first().and_then(Arg::implicit_name);
        let mut declared = HashSet::new();
        let mut methods = HashSet::new();
        let mut callbacks = vec![];
        let at = self.at;
        for child in children {
            self.at = (child.start, child.start + child.name.len());
            if child.look {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    text!("Only a component such as Card has a look"),
                ));
            }
            if child.rule.is_some() {
                // The declared record checks it, so the library never sees it.
                let typed = |id: &usize| self.cx.functions[id - 1].1.typed_field();
                if record.is_none() || !self.cx.names[owner].get("field").is_some_and(typed) {
                    return Err(err(
                        "KS_SYNTAX",
                        (child.start, child.end),
                        text!("Only a block that declares a record, such as a model, takes a rule"),
                    ));
                }
            } else if child.name == "#with" {
                let own = children.iter().filter(|c| c.property.is_some());
                let own: Vec<_> = own.map(|c| c.name.as_str()).collect();
                self.trait_fields(&contract, args, child, &own)?;
            } else if child.property.is_some() || child.method.is_some() {
                if !declared.insert(&child.name) {
                    return Err(err(
                        "KS_DUPLICATE",
                        self.at,
                        text!("Duplicate block declaration"),
                    ));
                }
                if let Some((type_start, kind)) = &child.property {
                    let id = self.fixed_hook(&contract, "field", 3)?;
                    if !scope_hook(block, self.cx.functions[id - 1].1) {
                        return Err(err(
                            "KS_SIGNATURE",
                            self.at,
                            text!("field must return the block type"),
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
                    let typed = self.cx.functions[id - 1].1.typed_field();
                    let ty = if typed {
                        let ty = self.field_type(owner, kind, *type_start, child, None, record)?;
                        self.check_circle(owner, kind, child)?;
                        ty
                    } else if let Some(flag) = child.modifiers.first() {
                        return Err(err(
                            "KS_ARGUMENT",
                            (flag.start, flag.end),
                            text!("This block field takes no flags"),
                        ));
                    } else if let Some(arg) = child.args.first() {
                        return Err(err(
                            "KS_SIGNATURE",
                            span(&arg.value),
                            text!("This block field takes no default"),
                        ));
                    } else {
                        text(kind, *type_start, child.end).value
                    };
                    let fields = [
                        text(&child.name, child.start, child.start + child.name.len()),
                        Arg {
                            label: None,
                            start: *type_start,
                            end: child.end,
                            value: ty,
                        },
                    ];
                    self.bind_call(owner, id, &fields, Some((&contract.state, alias)))?;
                } else if let Some(method) = &child.method {
                    methods.insert(child.name.as_str());
                    // A method the library names (`requiredX` or `optionalX`) stays a
                    // block method. Any other method is an open member.
                    let named = ["required", "optional"].iter().any(|prefix| {
                        hook_name(prefix, &child.name, self.at)
                            .is_ok_and(|hook| self.exported(owner, &hook))
                    });
                    let open = cfg!(feature = "host") && self.exported(owner, "member") && !named;
                    // Without a component nothing would check or expose it.
                    let typed = |id: &usize| self.cx.functions[id - 1].1.typed_field();
                    if (child.action || child.computed)
                        && !(open && self.cx.names[owner].get("field").is_some_and(typed))
                    {
                        return Err(err(
                            "KS_SIGNATURE",
                            self.at,
                            text!(
                                "Only a component declares an action or a computed value. Write fn"
                            ),
                        ));
                    }
                    if open {
                        // An open method set: the compiler lifts each method
                        // to a module function. The library sees only the name.
                        let id = self.fixed_hook(&contract, "member", 2)?;
                        if !scope_hook(block, self.cx.functions[id - 1].1) {
                            return Err(err(
                                "KS_SIGNATURE",
                                self.at,
                                "member must return the block type",
                            ));
                        }
                        let (start, end) = (child.start, child.start + child.name.len());
                        let name = Arg {
                            label: None,
                            start,
                            end,
                            value: Expr {
                                start,
                                end,
                                kind: E::Str(child.name.clone()),
                            },
                        };
                        self.bind_call(owner, id, &[name], Some((&contract.state, alias)))?;
                    } else {
                        callbacks.push(self.block_method(&contract, method)?);
                    }
                }
            } else {
                self.block_child(&mut contract, child)?;
            }
        }
        self.at = at;
        self.told_rules(&contract)?;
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
            if !callbacks.is_empty() {
                return Err(err(
                    "KS_SIGNATURE",
                    span(alias),
                    text!("Selection blocks cannot store methods"),
                ));
            }
            #[cfg(feature = "host")]
            if s.send.is_some() {
                self.emit(Op::Store(s.slot));
                self.emit(Op::Load(s.slot));
            }
            self.emit(Op::Call(s.miss as u32, s.one as u32));
            for i in std::mem::take(&mut contract.exits) {
                self.patch(i)
            }
            #[cfg(feature = "host")]
            if let Some(send) = s.send {
                self.run_after(&contract, &afters)?;
                let answer = self.slot()?;
                self.emit(Op::Store(answer));
                self.emit(Op::Load(s.slot));
                self.emit(Op::Load(answer));
                self.emit(Op::Call(send as u32, s.two as u32));
            }
            self.live = self.live.max(contract.top);
            self.clear_from(s.slot);
            self.live = s.slot;
            #[cfg(feature = "host")]
            let last = s.send.unwrap_or(s.miss);
            #[cfg(not(feature = "host"))]
            let last = s.miss;
            return Ok(self.cx.resolve(
                owner,
                self.cx.functions[last - 1].1.result.as_deref().unwrap(),
            ));
        }
        for callback in callbacks {
            self.emit(callback);
        }
        Ok(contract.state)
    }

    /// A library that changes some fields of a stored record cannot check the
    /// rules between fields through the record type. One that exports `rules`
    /// gets them as the postfix terms `refinement` evaluates.
    #[inline(never)]
    fn told_rules(&mut self, contract: &Contract) -> Result<()> {
        let record = contract.record.as_deref();
        let Some(record) = record.and_then(|name| self.cx.lookup(self.module, name)) else {
            return Ok(());
        };
        let terms = &self.cx.program.rules[record].checks;
        if terms.is_empty() || !self.exported(contract.owner, "rules") {
            return Ok(());
        }
        let (start, end) = self.at;
        let expr = |kind| Expr { start, end, kind };
        // A library evaluates these, and a message is nothing to evaluate.
        let terms = terms.iter().filter(|term| !term.starts_with('$'));
        let terms = terms.map(|term| expr(E::Str(term.clone())));
        let terms = Arg {
            label: None,
            start,
            end,
            value: expr(E::List(terms.collect())),
        };
        let id = self.fixed_hook(contract, "rules", 2)?;
        if !scope_hook(contract.block, self.cx.functions[id - 1].1) {
            let text = text!("rules must return the block type");
            return Err(err("KS_SIGNATURE", self.at, text));
        }
        let state = Some((contract.state.as_str(), contract.alias));
        self.bind_call(contract.owner, id, &[terms], state)?;
        Ok(())
    }

    /// The fields of the interfaces a model names with `with [..]` are
    /// columns too: each reaches the library's typed `field` hook.
    #[inline(never)]
    fn trait_fields(
        &mut self,
        contract: &Contract,
        args: &[Arg],
        child: &Child,
        own: &[&str],
    ) -> Result<()> {
        let (alias, owner, block) = (contract.alias, contract.owner, contract.block);
        let record = args.first().and_then(Arg::implicit_name);
        let id = record
            .and_then(|name| self.cx.lookup(self.module, name))
            .ok_or_else(|| err("KS_TYPE", self.at, text!("Expected a model type")))?;
        // What a record of this model takes for a field it leaves out.
        let defaults = self.left_out(id, &HashSet::new(), true, false);
        let mut told = HashSet::new();
        for t in self.cx.traits(id, self.at)? {
            let (module, decl) = (self.cx.owner_of(t), self.cx.declarations[t]);
            for (key, kind) in decl.members.iter().filter(|(key, _)| key != "#class") {
                // Structs that share a field agree on its type.
                if own.contains(&key.as_str()) || !told.insert(key) {
                    continue;
                }
                let hook = self.fixed_hook(contract, "field", 3)?;
                if !scope_hook(block, self.cx.functions[hook - 1].1) {
                    return Err(err(
                        "KS_SIGNATURE",
                        self.at,
                        text!("field must return the block type"),
                    ));
                }
                if !self.cx.functions[hook - 1].1.typed_field() {
                    return Err(err(
                        "KS_SIGNATURE",
                        self.at,
                        text!("Composed fields need a typed field hook"),
                    ));
                }
                let kind = self.cx.checked_type(module, kind, self.at)?;
                let mut kind = self.cx.inline_rule(module, &decl.name, key, kind);
                if decl.optional.contains(key) && !kind.ends_with('?') {
                    kind.push('?');
                }
                let at = (child.start, child.end);
                // The options name fields of the other model's own relation.
                if exposure::field_child(&self.cx.modules[module], &decl.name, key)
                    .is_some_and(|c| c.modifiers.iter().any(|m| m.option()))
                {
                    return Err(err(
                        "KS_RELATION",
                        at,
                        text!("Write a relation that has options in this model"),
                    ));
                }
                let default = defaults.iter().find(|(name, ..)| *name == key);
                let default = default.map(|&(_, from, d)| self.composed_default(from, &kind, d));
                let default = default.transpose()?;
                let spelled = Child::new(key.clone(), at.0, at.1);
                let ty = self.field_type(owner, &kind, at.0, &spelled, default, record)?;
                let text = Arg {
                    label: None,
                    start: at.0,
                    end: at.1,
                    value: Expr {
                        start: at.0,
                        end: at.1,
                        kind: E::Str(key.clone()),
                    },
                };
                let fields = [
                    text,
                    Arg {
                        label: None,
                        start: at.0,
                        end: at.1,
                        value: ty,
                    },
                ];
                self.bind_call(owner, hook, &fields, Some((&contract.state, alias)))?;
            }
        }
        Ok(())
    }

    /// The value of a default another file may have written, which that file
    /// checked.
    fn composed_default(&self, from: usize, kind: &str, default: &Expr) -> Result<Expr> {
        if computed(default).is_some() {
            let text = text!("A field of a model or a component keeps a constant default");
            return Err(err("KS_DEFAULT", self.at, text));
        }
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let mut value = default.clone();
        value.kind = match self.cx.default_value(from, default, kind) {
            Ok(Ok(Val::Int(n))) => E::Int(n),
            Ok(Ok(Val::Float(n))) => E::Float(n),
            Ok(Ok(Val::Bool(b))) => E::Bool(b),
            Ok(Ok(Val::Str(text))) => E::Str(text.to_string()),
            _ => value.kind,
        };
        Ok(value)
    }

    /// Describe a typed block field as data: `{name, nullable, refinement,
    /// default}`. The default must be a literal of the field type. A composed
    /// field's `default` was checked where it is written.
    fn field_type(
        &self,
        owner: usize,
        kind: &str,
        start: usize,
        child: &Child,
        composed: Option<Expr>,
        record: Option<&str>,
    ) -> Result<Expr> {
        let default = child.args.first();
        let defaulted = default.is_some() || composed.is_some();
        let at = (start, start + kind.len());
        // `Post.Id | Video.Id` was declared as the union `Comment.target`.
        let union = record.map(|record| format!("{record}.{}", child.name));
        let union = union.filter(|name| {
            let id = self.cx.lookup(self.module, name);
            kind.contains('|') && id.is_some_and(|id| self.cx.id_union(id))
        });
        let resolved = self
            .cx
            .checked_type(self.module, union.as_deref().unwrap_or(kind), at)?;
        let nullable = kind.ends_with('?');
        let spelled = kind.trim_end_matches('?');
        let plain = spelled.strip_prefix("hidden ").unwrap_or(spelled);
        let covered = resolved.starts_with("hidden ");
        let resolved = resolved
            .strip_prefix("hidden ")
            .unwrap_or(&resolved)
            .to_owned();
        let expr = |kind| Expr {
            start,
            end: at.1,
            kind,
        };
        let value = match default {
            Some(arg) if nullable && matches!(arg.value.kind, E::Null) => arg.value.clone(),
            // `tags: list<string> = []`: the component's own function fills it in
            // and checks it there.
            #[cfg(feature = "host")]
            Some(arg)
                if matches!(arg.value.kind, E::List(_) | E::Map(..))
                    && crate::modules::draws_live(&self.cx.modules[owner].stmts) =>
            {
                expr(E::Null)
            }
            // A component keeps a list or a map. A column of a model does not.
            Some(arg) if self.exported(owner, "member") && empties::empty(&arg.value).is_some() => {
                self.cx.check_default(self.module, &arg.value, &resolved)?;
                arg.value.clone()
            }
            // Its block already held every default to its type.
            #[cfg(feature = "host")]
            Some(_) if self.cx.modules[owner].settings_library() => expr(E::Null),
            // A column cannot start with one, which is said below.
            Some(arg) if empties::empty(&arg.value).is_some() => arg.value.clone(),
            // A bare word is a member of the enum that the field has, as in a
            // struct.
            Some(arg)
                if matches!(&arg.value.kind, E::Name(word) if rule_id(&resolved)
                    .is_some_and(|id| self.cx.program.rules[id].variants.binary_search(word).is_ok())
                    && !self.bound_word(word)) =>
            {
                let E::Name(word) = &arg.value.kind else {
                    unreachable!("a bare word");
                };
                Expr {
                    kind: E::Str(word.clone()),
                    ..arg.value.clone()
                }
            }
            Some(arg) => {
                self.cx
                    .check_constant(self.module, Some(plain), &arg.value)?;
                arg.value.clone()
            }
            None => composed.unwrap_or_else(|| expr(E::Null)),
        };
        if empties::empty(&value).is_some() && !self.exported(owner, "member") {
            let text = format!(
                "A column cannot start with an empty list or map: {}. Make it optional, or a relation",
                child.name
            );
            return Err(err("KS_CONST", self.at, &text));
        }
        let refinement = match rule_id(&resolved) {
            // An inline field rule is named `Struct.field`, never its rule ID.
            Some(id) if self.cx.declarations[id].name.contains('#') => {
                E::Str(self.cx.declarations[id].name.replace('#', "."))
            }
            Some(_) => E::Str(plain.into()),
            None => E::Null,
        };
        let union = rule_id(resolved.trim_end_matches('?').trim_end_matches("[]"));
        let union = union.filter(|&id| self.cx.id_union(id));
        if union.is_some() && resolved.ends_with(['?', ']']) {
            let text = text!("A field that names one of several models is neither null nor a list");
            return Err(err("KS_RELATION", at, text));
        }
        let targets = union.map(|id| self.targets(owner, id, at)).transpose()?;
        // The library stores such a field by the type its IDs have.
        let id = union.and_then(|id| {
            let member = self.cx.program.rules[id].fields.values().next()?;
            Some(format!("#{}", self.cx.held_id(member)?))
        });
        let base = self
            .cx
            .underlying(id.as_deref().unwrap_or(&resolved))
            .trim_end_matches('?')
            .to_owned();
        let mut fields = vec![
            ("name".into(), expr(E::Str(base))),
            ("nullable".into(), expr(E::Bool(nullable))),
            ("refinement".into(), expr(refinement)),
            ("default".into(), value),
        ];
        if let Some(targets) = targets {
            fields[2].1 = expr(E::Null);
            let names = targets.into_iter().map(|name| expr(E::Str(name)));
            fields.push(("targets".into(), expr(E::List(names.collect()))));
        }
        // A flag is an optional `bool` member the library's FieldType declares.
        let declared = self
            .cx
            .lookup(owner, FIELD_TYPE)
            .map(|id| self.cx.declarations[id]);
        let asks = |name: &str| declared.is_some_and(|d| d.optional.iter().any(|n| n == name));
        if asks(REFERENCES)
            && let Some(references) = self.references(owner, &resolved)
        {
            fields.push((REFERENCES.into(), expr(references)));
        }
        if asks(FILLED)
            && let Some(record) = record.and_then(|name| self.cx.lookup(self.module, name))
            && self.cx.filled(record).contains(&child.name)
        {
            fields.push((FILLED.into(), expr(E::Bool(true))));
        }
        // `hidden` belongs to the language. A library sees it only if it asks.
        if covered && asks("hidden") {
            fields.push(("hidden".into(), expr(E::Bool(true))));
        }
        // So does `private set`.
        if child.set_privately && asks(SET_PRIVATELY) {
            fields.push((SET_PRIVATELY.into(), expr(E::Bool(true))));
        }
        // Only the compiler knows what a list of records or enums holds, or
        // what a rule takes, so a library that asks gets the check itself.
        let takes =
            declared.is_some_and(|d| d.members.iter().any(|(n, t)| n == FITS && t == FITS_TYPE));
        if takes
            && union.is_none()
            && resolved.contains('#')
            && let Some(check) = self.fit_check(&resolved, (start, start + kind.len()))
        {
            fields.push((FITS.into(), check));
        }
        // `= null` is a default too, which `default` alone cannot say.
        if declared.is_some_and(|d| d.members.iter().any(|(n, _)| n == HAS_DEFAULT)) {
            fields.push((HAS_DEFAULT.into(), expr(E::Bool(defaulted))));
        }
        let options: Vec<_> = child.modifiers.iter().filter(|m| m.option()).collect();
        if let Some(relation) = self.relation(owner, &resolved, record, &options, at)? {
            fields.push(("relation".into(), relation));
        } else if let Some(option) = options.first() {
            let at = (option.start, option.end);
            return Err(err(
                "KS_ARGUMENT",
                at,
                text!("Only a relation takes this option"),
            ));
        }
        // Value rules as data, for a library that can enforce them in storage.
        if let (Some(id), true) = (rule_id(&resolved).filter(|_| union.is_none()), asks("rule")) {
            let r = &self.cx.program.rules[id];
            let int = |n: Option<i64>| expr(n.map_or(E::Null, E::Int));
            // [min, max, oneOf, fold, pattern, ...values]
            let mut rule = vec![
                int(r.min),
                int(r.max),
                expr(E::Bool(r.one_of || !r.variants.is_empty())),
                int(Some(r.fold.into())),
                // With flags as `/pattern/flags`, so none is lost.
                expr(
                    r.pattern
                        .as_ref()
                        .map_or(E::Null, |p| match p.flags.as_str() {
                            "" => E::Str(p.pattern.clone()),
                            _ => E::Str(p.text()),
                        }),
                ),
            ];
            rule.extend(r.numbers.iter().map(|&n| int(Some(n))));
            rule.extend(
                r.text
                    .iter()
                    .chain(&r.variants)
                    .map(|t| expr(E::Str(t.clone()))),
            );
            fields.push(("rule".into(), expr(E::List(rule))));
        }
        for flag in child.modifiers.iter().filter(|m| !m.option()) {
            let at = (flag.start, flag.end);
            let known = flag.name != "hidden"
                && !matches!(
                    flag.name.as_str(),
                    HAS_DEFAULT | REFERENCES | FILLED | SET_PRIVATELY
                )
                && declared.is_some_and(|d| {
                    d.optional.contains(&flag.name)
                        && d.members
                            .iter()
                            .any(|(n, t)| *n == flag.name && t == "bool")
                });
            if !known {
                return Err(err("KS_ARGUMENT", at, text!("Unknown field flag")));
            }
            if fields.iter().any(|(name, _)| *name == flag.name) {
                return Err(err("KS_DUPLICATE", at, text!("Duplicate field flag")));
            }
            fields.push((flag.name.clone(), expr(E::Bool(true))));
        }
        Ok(expr(E::Map(fields, vec![])))
    }

    /// `fn(value) => ..` that says whether `value` is one that a field of the
    /// type `resolved` takes. None where the type cannot be decoded.
    fn fit_check(&self, resolved: &str, at: (usize, usize)) -> Option<Expr> {
        let ty = resolved.trim_end_matches('?').to_owned();
        self.cx.decodable(&ty, at).ok()?;
        // Of no width, so that no editor takes this for something written.
        let expr = |kind| Expr {
            start: at.0,
            end: at.0,
            kind,
        };
        let arg = |kind| Arg {
            label: None,
            value: expr(kind),
            start: at.0,
            end: at.0,
        };
        let call = expr(E::Call(
            Box::new(expr(E::Name(FITS_CALL.into()))),
            vec![arg(E::Name("value".into())), arg(E::Str(ty))],
        ));
        Some(expr(E::Fn(Box::new(Function {
            builder: None,
            generic: None,
            name: String::new(),
            export: false,
            params: vec![Param {
                name: "value".into(),
                ty: "any".into(),
                optional: false,
                default: None,
                group: None,
                written: false,
                start: at.0,
                end: at.0,
            }],
            result: Some("bool".into()),
            body: vec![Stmt {
                start: at.0,
                end: at.0,
                kind: S::Return(Some(call)),
            }],
        }))))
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

    pub(super) fn deferred_signature(
        &self,
        state: &str,
        member: &str,
    ) -> Result<Option<(usize, usize, bool)>> {
        if !member.starts_with(|c: char| c.is_ascii_lowercase()) {
            return Ok(None);
        }
        let mut matched = None;
        let modules = std::iter::once(self.module)
            .chain(self.cx.modules[self.module].imports.values().copied());
        for owner in modules {
            let Some(&init) = self.cx.names[owner].get("block") else {
                continue;
            };
            let block = self.cx.functions[init - 1].1;
            if block
                .result
                .as_ref()
                .is_none_or(|t| self.cx.resolve(owner, t) != state.trim_end_matches('?'))
            {
                continue;
            }
            for prefix in ["required", "optional"] {
                let name = hook_name(prefix, member, self.at)?;
                if let Some(&id) = self.cx.names[owner].get(name.as_str())
                    && receiver_hook(block, self.cx.functions[id - 1].1)
                {
                    let signature = (owner, id, prefix == "required");
                    if matched.is_some_and(|previous| previous != signature) {
                        return Err(err(
                            "KS_METHOD_AMBIGUOUS",
                            self.at,
                            text!("Ambiguous block method"),
                        ));
                    }
                    matched = Some(signature);
                }
            }
        }
        Ok(matched)
    }

    fn block_method(&mut self, c: &Contract, method: &Function) -> Result<Op> {
        let required = hook_name("required", &method.name, self.at)?;
        let optional = hook_name("optional", &method.name, self.at)?;
        let hook = if self.exported(c.owner, &required) {
            if self.exported(c.owner, &optional) {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    text!("Ambiguous block method"),
                ));
            }
            required
        } else {
            optional
        };
        let id = self.scoped_export(c.owner, &hook, self.at)?;
        let f = self.cx.functions[id - 1].1;
        if !receiver_hook(c.block, f)
            || f.params.len() != method.params.len() + 1
            || f.params
                .iter()
                .chain(&method.params)
                .any(|p| p.optional || p.group.is_some() || p.default.is_some())
        {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                text!("Expected the block method parameters"),
            ));
        }
        let value = f.result.as_ref().map(|t| self.cx.resolve(c.owner, t));
        if let Some(result) = &method.result
            && value.as_ref() != Some(&self.cx.checked_type(self.module, result, self.at)?)
        {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                text!("Incorrect method result type"),
            ));
        }

        let count = self.scopes.iter().map(HashMap::len).sum::<usize>();
        self.lambda_work += count * 64;
        if self.lambda_depth >= 12 || self.lambda_work > 1_048_576 {
            return Err(err(
                "KS_LIMIT",
                self.at,
                text!("Block method capture limit"),
            ));
        }
        #[cfg(feature = "debug")]
        let mut debug = self.debug.as_ref().map(|_| DebugInfo {
            module: self.module,
            name: method.name.clone(),
            ..Default::default()
        });
        let mut child = Compiler {
            #[cfg(feature = "debug")]
            debug: debug.as_mut(),
            #[cfg(feature = "lsp")]
            expression_types: self.expression_types.as_deref_mut(),
            copied: self.copied,
            // The captures and the body each get a scope.
            scopes: vec![HashMap::new(), HashMap::new()],
            lambda_work: self.lambda_work,
            lambda_depth: self.lambda_depth + 1,
            at: self.at,
            ..Compiler::blank(self.cx, self.module, None)
        };
        child.declare("self", c.state.clone(), false)?;
        let mut checked = vec![];
        for (param, expected) in method.params.iter().zip(&f.params[1..]) {
            let at = (param.start, param.end);
            let kind = child.cx.checked_type(self.module, &param.ty, at)?;
            // `Self` in a hook stands for the record the block declares.
            let want = match (expected.ty.as_str(), &c.record) {
                ("Self", Some(record)) => {
                    // Only a declared record, never a builtin type of the same name.
                    let resolved = child.cx.resolve(self.module, record);
                    if rule_id(&resolved).is_none() {
                        return Err(err(
                            "KS_SIGNATURE",
                            at,
                            text!("Incorrect method parameter type"),
                        ));
                    }
                    resolved
                }
                _ => child.cx.resolve(c.owner, &expected.ty),
            };
            if kind != want {
                return Err(err(
                    "KS_SIGNATURE",
                    at,
                    text!("Incorrect method parameter type"),
                ));
            }
            child.at = at;
            let slot = child.declare(&param.name, kind.clone(), false)?;
            // A library hands the method plain data. Check the record at the
            // method's entry: a failure is a catchable `Type` failure that
            // names the declared field, never the input.
            if cfg!(feature = "host") && expected.ty == "Self" {
                checked.push((slot, kind));
            }
        }
        // Assign stable frame slots in lexical order. Only values read by
        // generated code are retained beyond construction.
        let captures = child.capture_scope(self.scopes.iter().flatten().collect(), false)?;
        // Captures are copied now, so what is proved now stays true of them.
        for (source, dest) in &captures {
            for (slot, path) in &self.facts {
                if *slot == source.slot {
                    child.facts.insert((*dest, path.clone()));
                }
            }
        }
        child.at = self.at;
        for (slot, kind) in checked {
            child.cx.decodable(&kind, self.at)?;
            let kind = match rule_id(&kind) {
                Some(id) => format!("#{}", child.cx.returned(id)),
                None => kind,
            };
            let key = child.key(&kind);
            child.emit(Op::Load(slot));
            child.emit(Op::Boundary(key));
            child.emit(Op::Store(slot));
        }
        let void = value.is_none();
        child.handler_body(&method.body, value.unwrap_or_default())?;
        if void {
            child.emit(Op::Null);
        }
        child.emit(Op::Return);
        let used = child.read_slots();
        let layout = child.layout(
            captures
                .into_iter()
                .filter(|(_, slot)| used.contains(slot))
                .flat_map(|(source, dest)| [source.slot, dest])
                .collect(),
        );
        child.pop_scope();
        child.scopes[0].retain(|_, b| used.contains(&b.slot));
        child.pop_scope();
        self.lambda_work = child.lambda_work;
        Ok(Op::Attach(id as u32, child.defer() as u32, layout as u32))
    }

    fn block_child(&mut self, c: &mut Contract, child: &Child) -> Result<()> {
        // F17: an app routes file's children resolve names in its module.
        #[cfg(feature = "host")]
        if child.name == crate::syntax::APP_MODULE
            && let Some(E::Int(module)) = child.args.first().map(|a| &a.value.kind)
        {
            let module = *module as usize;
            let saved = std::mem::replace(&mut self.module, module);
            let mut nested = child.children.iter().flatten();
            let done = nested.try_for_each(|nested| self.block_child(c, nested));
            self.module = saved;
            // What is wrong is in the routes file, not in the listing.
            return done.map_err(|e| match e["file"].is_null() {
                true => super::in_module(&self.cx.modules[module], e),
                false => e,
            });
        }
        self.at = (child.start, child.end);
        let member = (child.start, child.start + child.name.len());
        if let Some(mut expanded) = self.expand_children(c, child, member)? {
            #[cfg(feature = "host")]
            let budgets = c.budgets.len();
            // One budget for the actions that ask, as for a group.
            #[cfg(feature = "host")]
            if let Some((budget, _)) = self.named_budget(c, child)? {
                c.budgets.push(budget);
                for each in &mut expanded {
                    each.modifiers.retain(|m| !self.is_budget(c, &m.name));
                }
            }
            for each in &mut expanded {
                self.block_child(c, each)?;
            }
            #[cfg(feature = "host")]
            c.budgets.truncate(budgets);
            return Ok(());
        }
        let id = self.scoped_export(c.owner, &child.name, member)?;
        if !scope_child(c.block, self.cx.functions[id - 1].1) {
            return Err(err(
                "KS_SIGNATURE",
                member,
                text!("Expected an exported child taking and returning the block type"),
            ));
        }
        let leave = hook_name("leave", &child.name, member)?;
        let group = self.exported(c.owner, &leave);
        let selection = self.exported(c.owner, "matches");
        let listed = if selection && !group {
            self.guard_list(c, child, id)?
        } else {
            None
        };
        let child = listed.as_ref().unwrap_or(child);
        let outer = c.typed.len();
        let literal = if selection {
            self.route_literal(c, child, id)?
        } else {
            None
        };
        let child = literal.as_ref().unwrap_or(child);
        // A group label naming a guard hook, such as `use:`, is a lazy guard
        // for every leaf inside. A later label naming one of that hook's
        // options, such as `failure:`, belongs to it. The group never sees them.
        let mut lazy: Vec<(usize, Arg, Vec<Arg>)> = vec![];
        #[cfg(feature = "host")]
        let budgets = c.budgets.len();
        // What an `after` of this child covers starts here.
        #[cfg(feature = "host")]
        let mut afters = if group || !selection {
            vec![]
        } else {
            self.leaf_after(c, child)?
        };
        let filtered: Vec<Arg>;
        let mut args = child.args.as_slice();
        if group {
            let params = &self.cx.functions[id - 1].1.params;
            let mut kept = vec![];
            // Never let a group parameter silently take a guard or its option.
            let guards: Vec<_> = self.cx.names[c.owner]
                .iter()
                .filter(|(name, id)| {
                    scope_member(name, "guard").is_some() && self.cx.functions[*id - 1].1.export
                })
                .map(|(_, &id)| self.cx.functions[id - 1].1)
                .collect();
            for arg in args {
                let Some(label) = &arg.label else {
                    kept.push(arg.clone());
                    continue;
                };
                if params.iter().any(|p| &p.name == label) {
                    if guards.iter().any(|g| {
                        scope_member(&g.name, "guard").as_ref() == Some(label)
                            || g.params.iter().skip(2).any(|p| &p.name == label)
                    }) {
                        return Err(err(
                            "KS_SIGNATURE",
                            (arg.start, arg.end),
                            text!("A group parameter shadows a guard label"),
                        ));
                    }
                    kept.push(arg.clone());
                    continue;
                }
                if lazy.iter().any(|(_, a, _)| a.label.as_ref() == Some(label)) {
                    return Err(err(
                        "KS_DUPLICATE",
                        (arg.start, arg.end),
                        text!("Combine the guards into one function"),
                    ));
                }
                #[cfg(feature = "host")]
                if self.is_after(c.owner, label) {
                    if !afters.is_empty() {
                        let at = (arg.start, arg.end);
                        return Err(err("KS_DUPLICATE", at, "List the functions: after: [a, b]"));
                    }
                    afters.push(self.after(&arg.value));
                    continue;
                }
                #[cfg(feature = "host")]
                if self.is_budget(c, label) {
                    if c.budgets.len() > budgets {
                        let at = (arg.start, arg.end);
                        return Err(err("KS_DUPLICATE", at, "A group has one budget"));
                    }
                    c.budgets.push(self.budget(&arg.value)?);
                    continue;
                }
                let hook = hook_name("guard", label, (arg.start, arg.end))
                    .ok()
                    .filter(|name| self.exported(c.owner, name));
                if let Some(name) = hook {
                    self.at = (arg.start, arg.end);
                    lazy.push((self.guard_hook(c, &name)?, arg.clone(), vec![]));
                } else if let Some((hook, _, rest)) = lazy.last_mut()
                    && self.cx.functions[*hook - 1].1.params[2..]
                        .iter()
                        .any(|p| &p.name == label)
                {
                    rest.push(arg.clone());
                } else {
                    kept.push(arg.clone());
                }
            }
            filtered = kept;
            args = &filtered;
        }
        #[cfg(feature = "host")]
        let covered = if afters.is_empty() {
            None
        } else {
            self.selection_hooks(c, member)?;
            Some((c.exits.len(), self.before_covered(c)?))
        };
        let mut reference = None;
        if selection
            && !group
            && child.body.is_none()
            && let Some((last, rest)) = args.split_last()
            && (last.label.is_none() || last.label.as_deref() == Some("handler"))
            && matches!(last.value.kind, E::Name(_) | E::Property(_, _, false, _))
        {
            args = rest;
            reference = Some(&last.value);
        }
        // The route says how much its handler takes before it is chosen. A
        // form of that size is read once nobody can refuse the request any more.
        #[cfg(feature = "host")]
        let files = match reference {
            Some(target) => self.expected_files(c, target)?,
            None => None,
        };
        // A path that does not fit its typed segments is not this route's, so
        // the next one is asked, as if this one were not written.
        let skips = match selection && !group {
            true => self.typed_fit(c, args, member)?,
            false => vec![],
        };
        #[cfg(feature = "host")]
        if let Some((expect, _, bytes)) = files {
            self.emit(Op::Int(bytes));
            let layout = self.layout(vec![0, 1]);
            self.emit(Op::Call(expect as u32, layout as u32));
        }
        self.bind_call(c.owner, id, args, Some((&c.state, c.alias)))?;
        if let Some((scope, skips)) = skips.split_first() {
            let chosen = self.emit(Op::Jump(0));
            for &skip in skips {
                self.patch(skip);
            }
            self.emit(Op::Load(*scope));
            self.patch(chosen);
        }
        // `:name*` takes the rest of the path, so only a leaf may end in one.
        #[cfg(feature = "host")]
        if let Some(path) = literal_path(args)
            && path.starts_with('/')
            && path
                .rsplit('/')
                .enumerate()
                .any(|(i, s)| (i > 0 || group) && s.starts_with(':') && s.ends_with('*'))
        {
            return Err(err(
                "KS_ROUTE_PARAM",
                member,
                "A :name* segment must end a route",
            ));
        }
        if group {
            if !child.modifiers.is_empty() {
                return Err(err(
                    "KS_SIGNATURE",
                    member,
                    text!("Modifiers require a leaf child"),
                ));
            }
            let end = self.fixed_hook(c, &leave, 1)?;
            let depth = c.guards.len();
            c.guard_modules
                .extend(std::iter::repeat_n(self.module, lazy.len()));
            c.guards.extend(lazy);
            c.paths.push(literal_path(args));
            if !scope_hook(c.block, self.cx.functions[end - 1].1) {
                return Err(err(
                    "KS_SIGNATURE",
                    member,
                    text!("Group exit must return the block type"),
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
                            text!("Expected a child call"),
                        )
                    })?;
                    self.block_child(c, &nested)?;
                }
            } else {
                return Err(err(
                    "KS_SIGNATURE",
                    member,
                    text!("Group requires children"),
                ));
            }
            c.guards.truncate(depth);
            c.guard_modules.truncate(depth);
            #[cfg(feature = "host")]
            c.budgets.truncate(budgets);
            c.paths.pop();
            c.typed.truncate(outer);
            self.at = member;
            self.bind_call(c.owner, end, &[], Some((&c.state, c.alias)))?;
            #[cfg(feature = "host")]
            if let Some((mark, past)) = covered {
                self.after_covered(c, mark, past, &afters)?;
            }
            return Ok(());
        }
        #[cfg(feature = "host")]
        let named = self.abilities(c, child)?;
        #[cfg(feature = "host")]
        let child = named.as_ref().unwrap_or(child);
        if (!c.guards.is_empty() || child.modifiers.iter().any(|m| self.is_guard(c, &m.name)))
            && !selection
        {
            return Err(err(
                "KS_SIGNATURE",
                member,
                text!("Lazy guards require a selection block"),
            ));
        }
        if selection {
            self.selection_hooks(c, member)?;
        }
        #[cfg(feature = "host")]
        {
            c.handler = reference.and_then(|target| self.declared_function(target));
        }
        // F16: one shared slot per model the guards bind, null until bound.
        let base = self.live;
        let mut checks: Vec<Expr> = c.guards.iter().map(|(_, a, _)| a.value.clone()).collect();
        // The module each check resolves in (F17: group guards in the entry).
        let mut modules = c.guard_modules.clone();
        for m in &child.modifiers {
            self.at = (m.start, m.start + m.name.len());
            if self.is_guard(c, &m.name)
                && let Some(check) = m.args.first()
            {
                checks.push(check.value.clone());
                modules.push(self.module);
            }
        }
        let lead = self.ctx_skip(c);
        let keyed = checks.iter().zip(&modules).any(|(check, m)| {
            self.declared_in(*m, check)
                .is_some_and(|(_, id)| self.cx.functions[id - 1].1.params.len() > lead)
        });
        c.leaf = c
            .paths
            .iter()
            .cloned()
            .chain([literal_path(args)])
            .collect::<Option<Vec<_>>>()
            .map(|p| p.concat());
        c.keyed = keyed.then(|| {
            let mut parts = c.paths.clone();
            parts.push(literal_path(args));
            parts
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .map(|p| p.concat())
        });
        #[cfg_attr(not(feature = "host"), allow(unused_mut))]
        let mut binding = (checks.clone(), modules.clone());
        #[cfg(feature = "host")]
        {
            c.reads = None;
            c.timeout = None;
        }
        #[cfg(feature = "host")]
        if selection {
            c.page = self.refused_page(c, child, reference)?;
            if let Some(page) = &mut c.page {
                binding.0.push(self.reserve_page(page)?);
                binding.1.push(self.module);
            }
            c.budget = self.leaf_budget(c, child, reference)?;
            c.reads = self.body_mapping(c, child, reference)?;
            if let Some((check, module)) = &c.budget {
                binding.0.push(check.clone());
                binding.1.push(*module);
            }
        }
        for (name, record) in self.guard_models(&binding.0, &binding.1, lead) {
            let slot = self.slot()?;
            c.shared.push((name, record, slot));
        }
        c.top = c.top.max(self.live);
        self.clear_from(base);
        for ((hook, arg, rest), m) in c.guards.clone().into_iter().zip(c.guard_modules.clone()) {
            let saved = std::mem::replace(&mut self.module, m);
            let done = self.lazy_guard(c, hook, &arg.value, &rest);
            self.module = saved;
            done?;
        }
        c.unchecked = c.typed.clone();
        for (check, m) in checks.iter().zip(&modules) {
            if let Some((owner, id)) = self.declared_in(*m, check) {
                let f = self.cx.functions[id - 1].1;
                self.match_segments(c, owner, f.params.get(lead..).unwrap_or_default())?;
            }
        }
        for m in &child.modifiers {
            self.at = (m.start, m.start + m.name.len());
            if self.is_guard(c, &m.name) {
                let hook = self.guard_hook(c, &hook_name("guard", &m.name, self.at)?)?;
                let Some((check, rest)) = m.args.split_first() else {
                    return Err(err(
                        "KS_MISSING",
                        self.at,
                        text!("Expected a guard function"),
                    ));
                };
                if check.label.is_some() {
                    return Err(err(
                        "KS_LABEL",
                        (check.start, check.end),
                        text!("Pass the guard function first"),
                    ));
                }
                self.lazy_guard(c, hook, &check.value, rest)?;
                continue;
            }
            #[cfg(feature = "host")]
            if c.page.is_some() && self.shows_again(c, m)
                || self.is_budget(c, &m.name)
                || self.is_after(c.owner, &m.name)
                || c.reads.is_some() && self.is_reads(c, &m.name)
            {
                continue;
            }
            #[cfg(feature = "host")]
            if selection && self.is_timeout(c, &m.name) {
                c.timeout = Some(self.timeout(c, m)?);
                continue;
            }
            let id =
                self.scoped_export(c.owner, &hook_name("modify", &m.name, self.at)?, self.at)?;
            if !scope_hook(c.block, self.cx.functions[id - 1].1) {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    text!("Expected a modifier taking and returning the block type"),
                ));
            }
            self.bind_call(c.owner, id, &m.args, Some((&c.state, c.alias)))?;
        }
        // After the guards compile, so a type error wins: a required guard parameter the literal path cannot fill would
        // reject every request.
        if let Some(Some(path)) = &c.keyed {
            for (check, m) in checks.iter().zip(&modules) {
                let Some((_, id)) = self.declared_in(*m, check) else {
                    continue;
                };
                let params = &self.cx.functions[id - 1].1.params;
                let owner = self.declared_in(*m, check).map_or(*m, |(o, _)| o);
                if let Some(p) = params.iter().skip(lead).find(|p| {
                    !p.optional
                        && p.default.is_none()
                        && !segments(path).contains(&p.name.as_str())
                        && !self.injected(c, owner, p)
                }) {
                    return Err(err(
                        "KS_ROUTE_PARAM",
                        span(check),
                        &format!("A guarded route has no :{} path segment", p.name),
                    ));
                }
            }
        }
        self.at = member;
        if child.children.is_some() || (!selection && child.body.is_some()) {
            return Err(err("KS_SIGNATURE", member, text!("Unexpected child body")));
        }
        if !selection {
            return Ok(());
        }
        if child.body.is_none() && reference.is_none() {
            return Err(err(
                "KS_SIGNATURE",
                member,
                text!("This block requires a handler body"),
            ));
        }
        let s = c.selection.unwrap();
        #[cfg(feature = "host")]
        {
            c.take = files.map(|(_, take, _)| take);
            c.requests.clear();
        }
        self.emit(Op::Store(s.slot));
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(s.test as u32, s.one as u32));
        let next = self.emit(Op::BranchFalse(0));
        // The route is chosen and its guards have passed.
        #[cfg(feature = "host")]
        if let Some(time) = c.timeout.take() {
            self.emit(Op::Int(time));
            let key = self.key("hostExtend");
            self.emit(Op::Host(key));
            self.emit(Op::Pop);
        }
        self.emit(Op::Load(s.slot));
        let value = self
            .cx
            .resolve(c.owner, &self.cx.functions[s.hit - 1].1.params[1].ty);
        let first = self.live;
        let guard = s.fail.map(|_| self.emit(Op::Guard(0, false)));
        let open = s.text.is_some();
        #[cfg(feature = "host")]
        let begin = self.body.ops.len();
        let hook = if let Some(target) = reference {
            self.handler_reference(c, target, &value, s)?
        } else {
            let target = Expr {
                kind: E::Null,
                start: member.0,
                end: member.1,
            };
            let site = Site {
                hook: "pathParam",
                slot: s.slot,
                loaded: true,
                guarded: s.fail.is_some(),
                one: s.one,
                two: s.two,
                hit: s.hit,
            };
            self.scopes.push(HashMap::new());
            self.check_segments(c, &target, site, first)?;
            self.pop_scope();
            self.clear_from(first);
            self.live = first;
            // As for a named handler, a result of a hook's own type picks it.
            #[cfg(feature = "host")]
            let named = self.result_hooks(c)?.0;
            #[cfg(not(feature = "host"))]
            let named = vec![];
            let body = child.body.as_ref().unwrap();
            self.handler_hook(body, value, open, Some(named), false, false)?
        };
        self.at = member;
        // A page that changed something while it was drawn is drawn once more,
        // with fresh data: the library's `redraws(self): bool` says so.
        #[cfg(feature = "host")]
        let page = match hook {
            Hook::Named(id) => self.cx.names[c.owner].get("handleHtml") == Some(&id),
            // `routes.html(…)->withHeader(…)` may hold a page as well.
            Hook::Value => true,
            _ => false,
        };
        #[cfg(feature = "host")]
        if page && self.exported(c.owner, "redraws") {
            let again = self.fixed_hook(c, "redraws", 1)?;
            if self.cx.functions[again - 1].1.result.as_deref() != Some("bool") {
                return Err(err("KS_SIGNATURE", member, "Expected redraws(self): bool"));
            }
            self.emit(Op::Load(s.slot));
            self.emit(Op::Call(again as u32, s.one as u32));
            let drawn = self.emit(Op::BranchFalse(0));
            self.emit(Op::Pop);
            self.emit(Op::Jump(begin));
            self.patch(drawn);
        }
        if guard.is_some() {
            self.emit(Op::Unguard);
        }
        let id = match (hook, s.text) {
            (Hook::Text, Some(text)) => text,
            (Hook::Named(id), _) => id,
            _ => s.hit,
        };
        self.emit(Op::Call(id as u32, s.two as u32));
        c.exits.push(self.emit(Op::Jump(0)));
        // The guard restores the stack to [self] and pushes the failure.
        // Fatal codes never reach it, as for catch.
        if let (Some(guard), Some(fail)) = (guard, s.fail) {
            self.patch(guard);
            if first < self.body.slots {
                self.emit(Op::Clear(first as u32, self.body.slots as u32));
            }
            #[cfg(feature = "host")]
            self.thrown_validation(c, s);
            self.say_answer();
            self.emit(Op::Call(fail as u32, s.two as u32));
            c.exits.push(self.emit(Op::Jump(0)));
        }
        #[cfg(feature = "host")]
        self.page_tail(c, s)?;
        self.patch(next);
        #[cfg(feature = "host")]
        for refused in std::mem::take(&mut c.refused) {
            self.patch(refused);
        }
        self.clear_from(base);
        self.live = base;
        c.shared.clear();
        c.typed.truncate(outer);
        c.unchecked.clear();
        c.keyed = None;
        c.leaf = None;
        self.emit(Op::Load(s.slot));
        // What this route takes says nothing about the next one.
        #[cfg(feature = "host")]
        if let Some(take) = c.take.take() {
            self.emit(Op::Call(take as u32, s.one as u32));
        }
        #[cfg(feature = "host")]
        if let Some((mark, past)) = covered {
            self.after_covered(c, mark, past, &afters)?;
        }
        Ok(())
    }

    /// Check the selection hooks once per block and reserve its state slot,
    /// before any guard so the guards' shared slots sit above it.
    fn selection_hooks(&mut self, c: &mut Contract, member: (usize, usize)) -> Result<()> {
        self.at = member;
        if c.selection.is_none() {
            let test = self.fixed_hook(c, "matches", 1)?;
            let hit = self.fixed_hook(c, "handle", 2)?;
            let miss = self.fixed_hook(c, "finish", 1)?;
            let text = if self.exported(c.owner, "handleText") {
                Some(self.fixed_hook(c, "handleText", 2)?)
            } else {
                None
            };
            let result = &self.cx.functions[hit - 1].1.result;
            let text_ok = text.is_none_or(|id| {
                let f = self.cx.functions[id - 1].1;
                f.result == *result && self.cx.resolve(c.owner, &f.params[1].ty) == "string"
            });
            if self.cx.functions[test - 1].1.result.as_deref() != Some("bool")
                || *result != self.cx.functions[miss - 1].1.result
                || !text_ok
            {
                return Err(err(
                    "KS_SIGNATURE",
                    member,
                    text!(
                        "Expected matches(self): bool, handle(self, value), an optional handleText(self, value: string) and finish(self) with matching results"
                    ),
                ));
            }
            // F9: an optional fail(self, err: map) turns a catchable failure
            // from a handler into a result of the same type as handle.
            let fail = if self.exported(c.owner, "fail") {
                let id = self.fixed_hook(c, "fail", 2)?;
                let f = self.cx.functions[id - 1].1;
                if f.params[1].ty != "map" || f.result != self.cx.functions[hit - 1].1.result {
                    return Err(err(
                        "KS_SIGNATURE",
                        member,
                        text!("Expected fail(self, err: map) with the result of handle"),
                    ));
                }
                Some(id)
            } else {
                None
            };
            c.selection = Some(Selection {
                #[cfg(feature = "host")]
                send: self.send_hook(c, miss)?,
                test,
                hit,
                text,
                miss,
                fail,
                slot: self.slot()?,
                one: self.layout(vec![0]),
                two: self.layout(vec![0, 1]),
            });
        }
        Ok(())
    }

    /// The model parameters of the declared guard functions, by name. A name
    /// bound to two different models is never shared.
    fn guard_models(
        &self,
        checks: &[Expr],
        modules: &[usize],
        lead: usize,
    ) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        let mut clash = vec![];
        for (check, module) in checks.iter().zip(modules) {
            let Some((owner, id)) = self.declared_in(*module, check) else {
                continue;
            };
            for p in self.cx.functions[id - 1].1.params.iter().skip(lead) {
                let ty = self.cx.resolve(owner, &p.ty);
                let base = ty.trim_end_matches('?');
                if rule_id(base).and_then(|id| self.record_model(id)).is_none()
                    && !self.provided(base)
                {
                    continue;
                }
                match out.iter().find(|(n, _)| n == &p.name) {
                    Some((_, r)) if r != base => clash.push(p.name.clone()),
                    Some(_) => {}
                    None => out.push((p.name.clone(), base.to_string())),
                }
            }
        }
        out.retain(|(n, _)| !clash.contains(n));
        out
    }

    /// A child such as `resource("/books", books, key: "book")` that the
    /// library declares as data: `export const resourceChildren: string`
    /// lists comma-separated `action child suffix` entries such as
    /// `show get /:key`. Each
    /// action the module exports becomes that child with the joined path and
    /// `books.show` as its handler. Nothing in the library runs.
    fn expand_children(
        &self,
        c: &Contract,
        child: &Child,
        member: (usize, usize),
    ) -> Result<Option<Vec<Child>>> {
        if self.cx.names[c.owner].contains_key(child.name.as_str()) {
            return Ok(None);
        }
        let table = format!("{}Children", child.name);
        let Some(entries) =
            self.cx.modules[c.owner]
                .stmts
                .iter()
                .find_map(|stmt| match &stmt.kind {
                    S::Constant { name, value, .. } if *name == table => match &value.kind {
                        E::Str(text) => Some(text.clone()),
                        _ => None,
                    },
                    _ => None,
                })
        else {
            return Ok(None);
        };
        let invalid = |at, message| Err(err("KS_SIGNATURE", at, message));
        let Some(table) = crate::modules::index::table(&entries) else {
            return invalid(member, text!("Invalid resource table in the library"));
        };
        if child.body.is_some() || child.children.is_some() {
            return invalid(
                member,
                text!("Expected resource(path, module) without a body"),
            );
        }
        let name = child.modifiers.iter().position(|m| m.name == "name");
        let mut named = None;
        if let Some(m) = name.map(|i| &child.modifiers[i]) {
            match &m.args[..] {
                [
                    Arg {
                        label: None,
                        value:
                            Expr {
                                kind: E::Name(word),
                                ..
                            },
                        ..
                    },
                ] => {
                    named = Some(word.clone());
                }
                _ => return invalid((m.start, m.end), text!("Write ->name(books)")),
            }
        }
        let mut key: Option<String> = None;
        let mut positional = vec![];
        for arg in &child.args {
            match (arg.label.as_deref(), &arg.value.kind) {
                (None, _) => positional.push(arg),
                (Some("key"), E::Str(k))
                    if k.len() <= 64
                        && k.starts_with(|ch: char| ch.is_ascii_alphabetic())
                        && k.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') =>
                {
                    if key.replace(k.clone()).is_some() {
                        return Err(err(
                            "KS_DUPLICATE",
                            (arg.start, arg.end),
                            text!("Duplicate key: label"),
                        ));
                    }
                }
                (Some("only" | "except"), _) => {}
                _ => {
                    return invalid(
                        (arg.start, arg.end),
                        text!("Expected key:, only: or except:"),
                    );
                }
            }
        }
        let [path, module] = positional[..] else {
            return invalid(member, text!("Expected resource(path, module)"));
        };
        // A typed segment here would have no type check, so it is refused.
        let prefix = match &path.value.kind {
            E::Str(prefix) => prefix,
            E::Route(prefix, typed) if typed.is_empty() => prefix,
            _ => return invalid((path.start, path.end), text!("Expected a literal path")),
        };
        let local = |n: &str| self.scopes.iter().any(|scope| scope.contains_key(n));
        let target = match &module.value.kind {
            E::Name(alias) if !local(alias) => self.cx.modules[self.module].imports.get(alias),
            _ => None,
        };
        let (Some(&target), E::Name(alias)) = (target, &module.value.kind) else {
            return invalid(
                (module.start, module.end),
                text!("Expected an imported module"),
            );
        };
        let node = |kind| Expr {
            kind,
            start: module.start,
            end: module.end,
        };
        // A keyed action's handler must name the key, so a guard and the
        // handler read the same path segment. Without `key:`, the first
        // keyed handler's first parameter after its context names it.
        let lead = self.ctx_skip(c);
        let keyed = |suffix: &str| suffix.split('/').any(|s| s == ":key");
        let params = |action: &str| -> Vec<String> {
            self.cx.names[target]
                .get(action)
                .map(|&id| {
                    self.cx.functions[id - 1]
                        .1
                        .params
                        .iter()
                        .skip(lead)
                        .map(|p| p.name.clone())
                        .collect()
                })
                .unwrap_or_default()
        };
        let exported =
            match crate::modules::index::chosen(child, table, |a| self.exported(target, a)) {
                Ok(exported) => exported,
                Err((start, end, why)) => return invalid((start, end), why),
            };
        let key = key.unwrap_or_else(|| {
            exported
                .iter()
                .filter(|(_, _, s)| keyed(s))
                .find_map(|(a, _, _)| params(a).into_iter().next())
                .unwrap_or_else(|| "id".into())
        });
        for (action, _, suffix) in &exported {
            let names = params(action);
            if keyed(suffix) && !names.is_empty() && !names.contains(&key) {
                return invalid(
                    (module.start, module.end),
                    text!("Every keyed resource action must declare the key parameter"),
                );
            }
        }
        let mut out = vec![];
        for (action, verb, suffix) in exported {
            let route = crate::modules::index::action_path(prefix, suffix, &key);
            let mut modifiers = child.modifiers.clone();
            if let (Some(i), Some(word)) = (name, &named) {
                modifiers[i].args[0].value.kind =
                    E::Name(crate::modules::index::action_name(word, action));
            }
            let arg = |value| Arg {
                label: None,
                start: path.start,
                end: path.end,
                value,
            };
            out.push(Child {
                name: verb.to_string(),
                args: vec![
                    arg(Expr {
                        kind: E::Str(route),
                        start: path.start,
                        end: path.end,
                    }),
                    Arg {
                        label: None,
                        start: module.start,
                        end: module.end,
                        value: node(E::Property(
                            Box::new(node(E::Name(alias.clone()))),
                            action.to_string(),
                            false,
                            module.start,
                        )),
                    },
                ],
                modifiers,
                ..child.clone()
            });
        }
        if out.is_empty() {
            return invalid(
                (module.start, module.end),
                text!("The module exports no resource action"),
            );
        }
        Ok(Some(out))
    }

    /// F16 B: a guard written as a bare ability name, `Model.name` or
    /// `alias.Model.name` resolves in the policy of a model the handler binds,
    /// so `->can(update)` finds `policy Book { fn update … }`. The name becomes
    /// the lifted function. `policy Book(strict: true)` fails closed: a route
    /// that binds `Book` needs one of its abilities.
    #[cfg(feature = "host")]
    fn abilities(&mut self, c: &Contract, child: &Child) -> Result<Option<Child>> {
        let mut out: Option<Child> = None;
        // The resolved model types the route's abilities cover.
        let mut covered: Vec<String> = vec![];
        let handler = child.args.get(1).map(|a| &a.value);
        for (i, m) in child.modifiers.iter().enumerate() {
            let Some(check) = m.args.first() else {
                continue;
            };
            if !self.is_guard(c, &m.name) {
                continue;
            }
            if let Some((found, types)) = self.ability(handler, &check.value, self.ctx_skip(c))? {
                out.get_or_insert_with(|| child.clone()).modifiers[i].args[0].value = found;
                covered.extend(types);
            }
        }
        let Some((owner, id)) = handler.and_then(|h| self.declared_function(h)) else {
            return Ok(out);
        };
        let lead = self.ctx_skip(c);
        for p in self.cx.functions[id - 1].1.params.iter().skip(lead) {
            let wanted = self.cx.resolve(owner, &p.ty);
            if self.strict(&wanted, lead) && !covered.contains(&wanted) {
                return Err(err(
                    "KS_POLICY",
                    (child.start, child.start + child.name.len()),
                    "This model's policy is strict: guard the route with one of its abilities",
                ));
            }
        }
        Ok(out)
    }

    /// Whether this is the signed-in user of `kscript/auth`, as the module
    /// `owner` names it.
    #[cfg(feature = "host")]
    fn acting(&self, owner: usize, ty: &str) -> bool {
        ty.trim_end_matches('?')
            .strip_suffix(".User")
            .and_then(|alias| self.cx.modules[owner].imports.get(alias))
            .is_some_and(|&m| self.cx.modules[m].package() == Some("kscript/auth"))
    }

    /// Whether any module declares a strict policy whose abilities take `wanted`.
    /// Keyed by the resolved model type, across the whole program.
    #[cfg(feature = "host")]
    fn strict(&self, wanted: &str, lead: usize) -> bool {
        self.cx.names.iter().enumerate().any(|(m, names)| {
            names
                .keys()
                .filter_map(|k| k.strip_suffix(".@strict"))
                .any(|model| {
                    let prefix = format!("{model}.");
                    names.iter().any(|(key, &ability)| {
                        key.starts_with(&prefix)
                            && self.cx.functions[ability - 1]
                                .1
                                .params
                                .iter()
                                .skip(lead)
                                .enumerate()
                                // Who acts is not what is acted on.
                                .filter(|(i, a)| {
                                    *i > 0 || model == "User" || !self.acting(m, &a.ty)
                                })
                                .any(|(_, a)| self.cx.resolve(m, &a.ty) == wanted)
                    })
                })
        })
    }

    #[cfg(feature = "host")]
    fn ability(
        &self,
        handler: Option<&Expr>,
        check: &Expr,
        lead: usize,
    ) -> Result<Option<(Expr, Vec<String>)>> {
        let local = |n: &str| self.scopes.iter().rev().any(|scope| scope.contains_key(n));
        let imports = &self.cx.modules[self.module].imports;
        // Where to look. Unqualified and `Model.name` forms search this module
        // and the listed `policies(...)` files only: a direct import never
        // gains a guard's name. `alias.Model.name` names its module outright.
        let listed = || {
            std::iter::once(self.module).chain(
                imports
                    .iter()
                    .filter(|(a, _)| a.starts_with("#use"))
                    .map(|(_, &m)| m),
            )
        };
        let (scope, qualifier, name): (Vec<usize>, Option<&str>, &String) = match &check.kind {
            E::Name(n) if !local(n) => (listed().collect(), None, n),
            E::Property(m, n, false, _) => match &m.kind {
                // A script-level `model Book` is a local binding here, so the
                // name alone does not rule out the policy.
                E::Name(model) => (listed().collect(), Some(model.as_str()), n),
                E::Property(a, model, false, _) => match &a.kind {
                    E::Name(alias) if !local(alias) => match imports.get(alias) {
                        Some(&module) => (vec![module], Some(model.as_str()), n),
                        None => return Ok(None),
                    },
                    _ => return Ok(None),
                },
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        let declared = handler.and_then(|h| self.declared_function(h));
        let mut found: Vec<(usize, String, Vec<String>)> = vec![];
        let params = declared.map_or(&[][..], |(_, id)| &self.cx.functions[id - 1].1.params[..]);
        let owner = declared.map_or(self.module, |(owner, _)| owner);
        for p in params.iter().skip(lead) {
            let model = p.ty.trim_end_matches('?').rsplit('.').next().unwrap_or("");
            if qualifier.is_some_and(|q| q != model) {
                continue;
            }
            let key = format!("{model}.{name}");
            let wanted = self.cx.resolve(owner, &p.ty);
            for &m in &scope {
                let Some(&ability) = self.cx.names[m].get(key.as_str()) else {
                    continue;
                };
                let f = self.cx.functions[ability - 1].1;
                let types: Vec<String> = f
                    .params
                    .iter()
                    .skip(lead)
                    .map(|a| self.cx.resolve(m, &a.ty))
                    .collect();
                if f.export
                    && types.contains(&wanted)
                    && !found.iter().any(|(fm, fk, _)| *fm == m && *fk == key)
                {
                    found.push((m, key.clone(), types));
                }
            }
        }
        // `Model.name` also names an ability when the handler binds no model
        // (a hand-written path): the policy's own parameters decide the binding.
        if found.is_empty()
            && let Some(model) = qualifier
            && !params
                .iter()
                .skip(lead)
                .any(|p| p.ty.trim_end_matches('?').rsplit('.').next() == Some(model))
        {
            let key = format!("{model}.{name}");
            for &m in &scope {
                if let Some(&ability) = self.cx.names[m].get(key.as_str()) {
                    let f = self.cx.functions[ability - 1].1;
                    if f.export && !found.iter().any(|(fm, _, _)| *fm == m) {
                        // Only the policy's own model counts as covered.
                        let types = f
                            .params
                            .iter()
                            .skip(lead)
                            .filter(|a| {
                                a.ty.trim_end_matches('?').rsplit('.').next() == Some(model)
                            })
                            .map(|a| self.cx.resolve(m, &a.ty))
                            .collect();
                        found.push((m, key.clone(), types));
                    }
                }
            }
        }
        let expr = |kind| Expr {
            start: check.start,
            end: check.end,
            kind,
        };
        match found.as_slice() {
            // `Book.updat`: the model has abilities, only not this one.
            [] if let Some(model) = qualifier => {
                let prefix = format!("{model}.");
                let mut known: Vec<&str> = scope
                    .iter()
                    .flat_map(|&m| {
                        let names = self.cx.names[m].iter();
                        names.filter(|&(_, &id)| self.cx.functions[id - 1].1.export)
                    })
                    .filter_map(|(key, _)| key.strip_prefix(&prefix))
                    .filter(|known| !known.contains(['.', '#', '@']))
                    .collect();
                if known.is_empty() || known.contains(&name.as_str()) {
                    return Ok(None);
                }
                crate::maps::sort(&mut known);
                known.dedup();
                let text = format!(
                    "{model} has no ability {name}. It has: {}",
                    known.join(", ")
                );
                Err(err("KS_ARGUMENT", span(check), &text))
            }
            [] => Ok(None),
            [(m, key, types)] if *m == self.module => {
                Ok(Some((expr(E::Name(key.clone())), types.clone())))
            }
            [(m, key, types)] => {
                let alias = imports
                    .iter()
                    .find(|(_, to)| *to == m)
                    .map(|(a, _)| a.clone());
                Ok(alias.map(|a| {
                    (
                        expr(E::Property(
                            Box::new(expr(E::Name(a))),
                            key.clone(),
                            false,
                            check.start,
                        )),
                        types.clone(),
                    )
                }))
            }
            _ => Err(err(
                "KS_ARGUMENT",
                span(check),
                "Qualify the ability with its model",
            )),
        }
    }

    fn is_guard(&self, c: &Contract, name: &str) -> bool {
        #[cfg(feature = "host")]
        if self.is_budget(c, name) {
            return false;
        }
        hook_name("guard", name, self.at).is_ok_and(|hook| self.exported(c.owner, &hook))
    }

    // A guard hook takes the scope, the guard's `bool` decision and any
    // eager options such as a failure status.
    fn guard_hook(&self, c: &Contract, name: &str) -> Result<usize> {
        let id = self.scoped_export(c.owner, name, self.at)?;
        let f = self.cx.functions[id - 1].1;
        let modify = format!("modify{}", &name["guard".len()..]);
        if !scope_hook(c.block, f)
            || f.params.get(1).is_none_or(|p| {
                p.ty != "bool" || p.optional || p.group.is_some() || p.default.is_some()
            })
            || self.exported(c.owner, &modify)
        {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                &format!("Invalid guard hook {name}"),
            ));
        }
        Ok(id)
    }

    // Call the guard in the application, only once `matches` holds. The
    // library receives the decision, never the function, so it needs no
    // delegation that the guard uses. An earlier rejection skips later guards.
    fn lazy_guard(
        &mut self,
        c: &mut Contract,
        hook: usize,
        check: &Expr,
        rest: &[Arg],
    ) -> Result<()> {
        self.cx.guard_hooks.insert(hook);
        let test = self.fixed_hook(c, "matches", 1)?;
        if self.cx.functions[test - 1].1.result.as_deref() != Some("bool") {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                text!("Expected matches(self): bool"),
            ));
        }
        let one = self.layout(vec![0]);
        let first = self.live;
        self.scopes.push(HashMap::new());
        let state = self.declare("#scope", c.state.clone(), true)?;
        self.emit(Op::Store(state));
        self.emit(Op::Load(state));
        self.emit(Op::Call(test as u32, one as u32));
        let skip = self.emit(Op::BranchFalse(0));
        // Whoever sends or changes the answer finds the state here.
        #[cfg(feature = "host")]
        if let Some(s) = c.selection.filter(|s| s.send.is_some()) {
            self.emit(Op::Load(state));
            self.emit(Op::Store(s.slot));
        }
        // A guard that throws is answered like a handler that throws. The
        // handler and the guards after it never run.
        let fail = c.selection.and_then(|s| s.fail);
        let site = Site {
            hook: "pathParam",
            slot: state,
            loaded: false,
            guarded: fail.is_some(),
            one,
            two: self.layout(vec![0, 1]),
            hit: self.fixed_hook(c, "handle", 2)?,
        };
        let guard = fail.map(|_| self.emit(Op::Guard(0, false)));
        self.decision(c, check, site, first)?;
        if let (Some(guard), Some(fail)) = (guard, fail) {
            self.emit(Op::Unguard);
            let decided = self.emit(Op::Jump(0));
            self.patch(guard);
            let failure = self.slot()?;
            self.emit(Op::Store(failure));
            self.emit(Op::Load(state));
            self.emit(Op::Load(failure));
            self.emit(Op::Clear(first as u32, self.body.slots as u32));
            self.say_answer();
            self.emit(Op::Call(fail as u32, site.two as u32));
            c.exits.push(self.emit(Op::Jump(0)));
            self.patch(decided);
        }
        let at = span(check);
        let allowed = self.declare("#allowed", "bool".into(), false)?;
        self.emit(Op::Store(allowed));
        self.emit(Op::Load(state));
        let mut args = vec![Arg {
            label: None,
            start: at.0,
            end: at.1,
            value: Expr {
                kind: E::Name("#allowed".into()),
                start: at.0,
                end: at.1,
            },
        }];
        #[cfg(feature = "host")]
        args.extend(self.send_to(c, hook, check, rest)?);
        #[cfg(not(feature = "host"))]
        args.extend(rest.iter().cloned());
        self.bind_call(c.owner, hook, &args, Some((&c.state, c.alias)))?;
        self.emit(Op::Store(state));
        self.patch(skip);
        self.emit(Op::Load(state));
        self.pop_scope();
        self.clear_from(first);
        self.live = first;
        Ok(())
    }

    /// Call a guard of the application and leave its `bool`.
    fn decision(&mut self, c: &mut Contract, check: &Expr, s: Site, first: usize) -> Result<()> {
        // F22: a library without `context` hands a guard only its own
        // parameters, which the compiler supplies by kind.
        let lead = self.ctx_skip(c);
        let context = if lead == 1 {
            Some(self.fixed_hook(c, "context", 1)?)
        } else {
            None
        };
        let at = span(check);
        self.at = at;
        // F16: a declared guard can take typed parameters after the context,
        // filled like a handler's. Missing or invalid input rejects before
        // the guard runs, so `->can(canEdit)` sees a bound `book: Book`.
        let mut args = vec![];
        if let Some(context) = context {
            self.emit(Op::Load(s.slot));
            self.emit(Op::Call(context as u32, s.one as u32));
            let ty = self.cx.resolve(
                c.owner,
                self.cx.functions[context - 1].1.result.as_deref().unwrap(),
            );
            let ctx = self.declare("#context", ty, false)?;
            self.emit(Op::Store(ctx));
            args.push(Arg {
                label: None,
                start: at.0,
                end: at.1,
                value: Expr {
                    kind: E::Name("#context".into()),
                    start: at.0,
                    end: at.1,
                },
            });
        }
        // A guard reads path segments only, through `pathParam`. A query
        // value could otherwise authorise a record the handler never touches.
        if let Some((owner, id)) = self.declared_function(check)
            && self.cx.functions[id - 1].1.params.len() > lead
            && self.exported(c.owner, "param")
        {
            if !self.exported(c.owner, "pathParam") {
                return Err(err(
                    "KS_SIGNATURE",
                    at,
                    text!("Guard parameters need a pathParam(self, name: string): string? hook"),
                ));
            }
            let guard = self.cx.functions[id - 1].1;
            let params = &guard.params[lead..];
            self.handler_params(c, check, owner, params, &mut args, s, first)?;
            self.at = at;
        }
        let actual = self.call(check, &args).map_err(|e| {
            if e["code"] == "KS_CALL" {
                err(
                    "KS_ARGUMENT",
                    at,
                    text!("Expected a guard function such as fn(ctx) => …"),
                )
            } else {
                e
            }
        })?;
        self.cast(&actual, "bool", None)
    }

    /// `->can(policy)`: call the declared policy with the guarded function's
    /// parameters of the same names, and raise `Forbidden` unless it answers
    /// `true`. Nothing the caller passes can choose the policy.
    /// Every `->can` on a function compiles to this. One on a route goes
    /// through `lazy_guard`.
    pub(super) fn policy_guard(&mut self, policy: &Expr, params: &[String]) -> Result<()> {
        let at = span(policy);
        self.at = at;
        let root = match &policy.kind {
            E::Property(alias, ..) => &alias.kind,
            kind => kind,
        };
        if let E::Name(name) = root
            && self.find(name).is_ok()
        {
            return Err(err(
                "KS_NAME",
                at,
                text!("A parameter or local hides the policy"),
            ));
        }
        let Some((owner, id)) = self.declared_function(policy) else {
            return Err(err(
                "KS_CALL",
                at,
                text!("Expected a declared policy function"),
            ));
        };
        self.check_access(owner, id, at)?;
        let f = self.cx.functions[id - 1].1;
        // `Block.apply` fills an action's parameters from the client's input,
        // so the policy of an action reads none of them.
        if !f.params.is_empty() && self.function.is_some_and(|f| f.name.contains(".@action:")) {
            return Err(err(
                "KS_SIGNATURE",
                at,
                text!("An action's policy cannot read the action input"),
            ));
        }
        if f.result
            .as_deref()
            .is_none_or(|r| self.cx.resolve(owner, r) != "bool")
        {
            return Err(err("KS_SIGNATURE", at, text!("A policy returns bool")));
        }
        let node = |kind| Expr {
            kind,
            start: at.0,
            end: at.1,
        };
        let mut args = vec![];
        for p in &f.params {
            if !params.contains(&p.name) {
                return Err(err(
                    "KS_SIGNATURE",
                    at,
                    &format!(
                        "The policy parameter {} is not a parameter of the guarded function",
                        p.name
                    ),
                ));
            }
            args.push(Arg {
                label: Some(p.name.clone()),
                start: at.0,
                end: at.1,
                value: node(E::Name(p.name.clone())),
            });
        }
        self.bind_call(owner, id, &args, None)?;
        self.at = at;
        let refuse = self.emit(Op::BranchFalse(0));
        let allowed = self.emit(Op::Jump(0));
        self.patch(refuse);
        // Constant text: a refusal carries no value of the call.
        let text = |s: &str| node(E::Str(s.into()));
        self.expr(&node(E::Map(
            vec![
                ("type".into(), text("Forbidden")),
                ("message".into(), text(REFUSED)),
            ],
            vec![],
        )))?;
        self.emit(Op::Raise);
        self.patch(allowed);
        Ok(())
    }

    /// The names of the parameters the `->can` policies of a function read.
    /// Resolved in the function's module: a local at the route site that
    /// shares a policy's name must not hide what the policy reads.
    fn policy_params(&self, owner: usize, f: &Function) -> Vec<String> {
        f.body
            .iter()
            .filter_map(|s| {
                let S::Guard(policy, _) = &s.kind else {
                    return None;
                };
                let (module, name) = match &policy.kind {
                    E::Name(name) => (owner, name),
                    E::Property(alias, name, ..) => {
                        let E::Name(alias) = &alias.kind else {
                            return None;
                        };
                        (*self.cx.modules[owner].imports.get(alias)?, name)
                    }
                    _ => return None,
                };
                self.cx.names[module].get(name.as_str()).copied()
            })
            .flat_map(|id| self.cx.functions[id - 1].1.params.iter())
            .map(|p| p.name.clone())
            .collect()
    }

    fn handler_reference(
        &mut self,
        c: &mut Contract,
        target: &Expr,
        value: &str,
        s: Selection,
    ) -> Result<Hook> {
        self.at = span(target);
        let first = self.live;
        let mut args = vec![];
        self.scopes.push(HashMap::new());
        // The handler's own module and parameters, when the compiler can
        // see a declared function. A local function value never takes
        // typed parameters. Unknown names fail later at the call.
        let mut parameterless = false;
        let signature = match &target.kind {
            E::Name(name) => {
                if let Some(b) = self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
                    if b.kind != "#lambda" {
                        return Err(err(
                            "KS_CALL",
                            self.at,
                            text!("Expected a handler function"),
                        ));
                    }
                    let slot = b.slot;
                    parameterless = self.local_lambda(slot)?.function.params.is_empty();
                    None
                } else {
                    self.declared_function(target)
                }
            }
            _ => self.declared_function(target),
        };
        let signature_owner = signature.map_or(self.module, |(owner, _)| owner);
        // A handler with `->can` on itself is guarded like a route with one:
        // a query value must not choose what its policy sees.
        let guarded = signature
            .is_some_and(|(_, id)| crate::syntax::guard_count(self.cx.functions[id - 1].1) > 0);
        let policy_params = signature.map_or_else(Vec::new, |(owner, id)| {
            self.policy_params(owner, self.cx.functions[id - 1].1)
        });
        let guards: Vec<(Expr, Vec<String>)> = signature.map_or_else(Vec::new, |(_, id)| {
            self.cx.functions[id - 1]
                .1
                .body
                .iter()
                .filter_map(|s| match &s.kind {
                    S::Guard(policy, names) => Some((policy.clone(), names.clone())),
                    _ => None,
                })
                .collect()
        });
        let mut context = None;
        let signature = signature.map(|(owner, id)| (owner, &self.cx.functions[id - 1].1.params));
        parameterless |= signature.is_some_and(|(_, p)| p.is_empty());
        if !parameterless && self.exported(c.owner, "context") {
            let id = self.fixed_hook(c, "context", 1)?;
            self.emit(Op::Load(s.slot));
            self.emit(Op::Call(id as u32, s.one as u32));
            let ty = self.cx.resolve(
                c.owner,
                self.cx.functions[id - 1].1.result.as_deref().unwrap(),
            );
            let slot = self.declare("#context", ty, false)?;
            self.emit(Op::Store(slot));
            context = signature.and_then(|(_, p)| p.first().map(|p| p.name.clone()));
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
        let site = Site {
            hook: "pathParam",
            slot: s.slot,
            loaded: true,
            guarded: s.fail.is_some(),
            one: s.one,
            two: s.two,
            hit: s.hit,
        };
        let mut deferred = (!guards.is_empty()).then_some(Deferred {
            owner: signature_owner,
            guards,
            context,
        });
        if let Some((owner, params)) = signature
            && params.len() > args.len()
            && self.exported(c.owner, "param")
        {
            let rest = &params[args.len()..];
            self.match_segments(c, owner, rest)?;
            // Behind a keyed guard every handler parameter is a path segment.
            // A query value could otherwise name a record the guard never saw.
            // The request body is the client's, so it never supplies a value
            // a policy reads, as for a route's own guard.
            if let Some(p) = rest
                .iter()
                .find(|p| policy_params.contains(&p.name) && self.bodied(c, owner, p))
            {
                return Err(err(
                    "KS_ROUTE_PARAM",
                    self.at,
                    &format!("A policy cannot read the request body parameter {}", p.name),
                ));
            }
            let keyed = c.keyed.clone().or_else(|| {
                let route = c.leaf.as_ref().map_or_else(
                    || self.exported(c.owner, "pathParam"),
                    |p| p.starts_with('/'),
                );
                (guarded && route).then(|| c.leaf.clone())
            });
            // On any other block `param` answers from the client, so a
            // policy reads only what the compiler supplies by its type.
            if guarded
                && keyed.is_none()
                && let Some(p) = rest
                    .iter()
                    .find(|p| policy_params.contains(&p.name) && !self.injected(c, owner, p))
            {
                return Err(err(
                    "KS_ROUTE_PARAM",
                    self.at,
                    &format!("A policy cannot read the client's {}", p.name),
                ));
            }
            let hook = match &keyed {
                None => {
                    // F22: a required parameter the literal path does not
                    // name has no source, so it is an error, not a 422 at
                    // run time. A default or nullable one reads the query.
                    // Only a route path (`/…`) names segments: another block's
                    // first string, like `on("rename", …)`, is not one.
                    if let Some(path) = c.leaf.as_ref().filter(|p| p.starts_with('/'))
                        && let Some(p) = rest.iter().find(|p| {
                            !p.optional
                                && p.default.is_none()
                                && !self.cx.resolve(owner, &p.ty).ends_with('?')
                                && !segments(path).contains(&p.name.as_str())
                                && !self.injected(c, owner, p)
                        })
                    {
                        let text = match item_rule(&self.cx.resolve(owner, &p.ty)) {
                            Some(id) if self.cx.program.rules[id].base == "map" => text!(
                                "A JSON list is read with a mapping of its struct: ->reads([Name])"
                            )
                            .to_owned(),
                            _ => format!("The route has no :{} path segment", p.name),
                        };
                        return Err(err("KS_ROUTE_PARAM", self.at, &text));
                    }
                    "param"
                }
                Some(path) => {
                    if !self.exported(c.owner, "pathParam") {
                        return Err(err(
                            "KS_SIGNATURE",
                            self.at,
                            text!(
                                "Guard parameters need a pathParam(self, name: string): string? hook"
                            ),
                        ));
                    }
                    if let Some(path) = path
                        && let Some(p) = rest.iter().find(|p| {
                            !segments(path).contains(&p.name.as_str())
                                && !self.injected(c, signature_owner, p)
                        })
                    {
                        return Err(err(
                            "KS_ROUTE_PARAM",
                            self.at,
                            &format!("A guarded route has no :{} path segment", p.name),
                        ));
                    }
                    "pathParam"
                }
            };
            #[cfg(feature = "host")]
            let rest = &self.ask_last(c, owner, rest, hook == "pathParam")?[..];
            let filling = Site { hook, ..site };
            // What a policy reads, and who is asking, come first. Every later
            // rejection asks the policy before it answers.
            #[cfg_attr(not(feature = "host"), allow(unused_mut))]
            let mut rest = rest.to_vec();
            // Nor does a form come before the parameters that can refuse it.
            #[cfg(feature = "host")]
            if c.take.is_some() {
                rest.sort_by_key(|p| self.bodied(c, owner, p));
            }
            let (early, late): (Vec<_>, Vec<_>) = rest.into_iter().partition(|p| {
                deferred.is_none()
                    || policy_params.contains(&p.name)
                    || self.injected(c, owner, p) && !self.bodied(c, owner, p)
            });
            if !early.is_empty() {
                self.handler_params(c, target, owner, &early, &mut args, filling, first)?;
            }
            c.deferred = deferred.take();
            if !late.is_empty() {
                self.handler_params(c, target, owner, &late, &mut args, filling, first)?;
            }
        }
        // A handler that reads no parameter still asks its policies first.
        c.deferred = c.deferred.take().or(deferred);
        self.check_segments(c, target, site, first)?;
        c.deferred = None;
        let actual = self.call(target, &args)?;
        let text = s.text.is_some() && self.is_text(&actual);
        // A result that a view library renders (F24) is rendered here and sent
        // to the block's `handleHtml(self, value: string)` hook. Nothing
        // changes unless the program holds such a library.
        let rendered = self.view_render(&actual);
        if rendered.is_none() {
            self.returnable(&actual, value, self.at)?;
        } else {
            self.renderable(&actual, self.at)?;
        }
        if rendered.is_some() && (!self.exported(c.owner, "handleHtml") || actual.ends_with('?')) {
            // A view never falls through to `handleJson` or a plain value
            // hook: its values hold component state the markup may not show.
            return Err(err(
                "KS_TYPE",
                self.at,
                text!("A view result needs the block's handleHtml and cannot be nullable"),
            ));
        }
        let named = if let Some(render) = rendered {
            let hook = self.fixed_hook(c, "handleHtml", 2)?;
            if self
                .cx
                .resolve(c.owner, &self.cx.functions[hook - 1].1.params[1].ty)
                != "string"
            {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    text!("handleHtml takes the rendered string"),
                ));
            }
            let hit = self.cx.names[c.owner].get("handle").copied();
            if hit.is_some_and(|h| {
                self.cx.functions[h - 1].1.result != self.cx.functions[hook - 1].1.result
            }) {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    text!("A result hook must return the type of handle"),
                ));
            }
            if let Some(render) = render {
                self.emit(Op::Call(render as u32, s.one as u32));
            }
            Some(hook)
        } else {
            // Typed result hooks exist only in `host` builds.
            #[cfg(feature = "host")]
            let named = self.named_result(c, &actual, value, text)?;
            #[cfg(not(feature = "host"))]
            let named: Option<usize> = None;
            named
        };
        let hook = if let Some(id) = named {
            Hook::Named(id)
        } else if text {
            Hook::Text
        } else {
            self.cast(&actual, value, None)?;
            Hook::Value
        };
        self.pop_scope();
        self.clear_from(first);
        self.live = first;
        Ok(hook)
    }

    /// `get(path, [guard, handler])`: each item before the last is a `->use`
    /// guard, asked before the child's own modifiers.
    fn guard_list(&self, c: &Contract, child: &Child, id: usize) -> Result<Option<Child>> {
        let Some((last, rest)) = child.args.split_last() else {
            return Ok(None);
        };
        let E::List(items) = &last.value.kind else {
            return Ok(None);
        };
        if !matches!(last.label.as_deref(), None | Some("handler"))
            || child.args.len() < self.cx.functions[id - 1].1.params.len()
            || !self.is_guard(c, "use")
        {
            return Ok(None);
        }
        let handler = items
            .last()
            .filter(|h| matches!(h.kind, E::Name(_) | E::Property(_, _, false, _)));
        let Some(handler) = handler.filter(|_| child.body.is_none()) else {
            return Err(err(
                "KS_SIGNATURE",
                (last.start, last.end),
                text!("A [guards, handler] list ends with a handler function and takes no body"),
            ));
        };
        let arg = |label, value: &Expr| Arg {
            label,
            start: value.start,
            end: value.end,
            value: value.clone(),
        };
        let mut new = child.clone();
        new.args = rest.to_vec();
        new.args.push(arg(last.label.clone(), handler));
        new.modifiers = items[..items.len() - 1]
            .iter()
            .map(|guard| crate::syntax::Modifier {
                name: "use".into(),
                args: vec![arg(None, guard)],
                start: guard.start,
                end: guard.end,
            })
            .chain(child.modifiers.iter().cloned())
            .collect();
        Ok(Some(new))
    }

    /// Replace a route literal with its pattern and remember its segment
    /// types. Only a `string` path parameter of a selection child takes one.
    fn route_literal(
        &mut self,
        c: &mut Contract,
        child: &Child,
        id: usize,
    ) -> Result<Option<Child>> {
        let Some(Arg {
            label: None, value, ..
        }) = child.args.first()
        else {
            return Ok(None);
        };
        let E::Route(pattern, segments) = &value.kind else {
            return Ok(None);
        };
        if self.cx.functions[id - 1]
            .1
            .params
            .get(1)
            .is_none_or(|p| self.cx.resolve(c.owner, &p.ty) != "string")
        {
            return Ok(None);
        }
        if !(segments.is_empty()
            || self.exported(c.owner, "param") && self.exported(c.owner, "pathParam"))
        {
            return Err(err(
                "KS_SIGNATURE",
                (value.start, value.end),
                text!("Typed segments need param and pathParam(self, name: string): string? hooks"),
            ));
        }
        for segment in segments {
            let at = (segment.start, segment.end);
            let ty = self.cx.checked_type(self.module, &segment.ty, at)?;
            let id = rule_id(&ty);
            let kind = id.map_or(ty.as_str(), |id| self.cx.program.rules[id].base);
            if !matches!(kind, "int" | "float" | "bool" | "string")
                && !super::text_native(kind)
                && id.and_then(|id| self.record_model(id)).is_none()
            {
                return Err(err(
                    "KS_TYPE",
                    at,
                    text!("A segment type is a text type or a model"),
                ));
            }
            // A provided value comes from `provide(request)`, so the path
            // text would never be checked against the type.
            if self.provided(&ty) {
                return Err(err(
                    "KS_ROUTE_PARAM",
                    at,
                    "A segment cannot have a type that a provider supplies",
                ));
            }
            if c.typed.iter().any(|t| t.name == segment.name) {
                return Err(err(
                    "KS_ROUTE_PARAM",
                    at,
                    text!("The route repeats a segment name"),
                ));
            }
            c.typed.push(Typed {
                name: segment.name.clone(),
                ty,
                module: self.module,
                start: segment.start,
                end: segment.end,
            });
        }
        let mut new = child.clone();
        new.args[0].value.kind = E::Str(pattern.clone());
        Ok(Some(new))
    }

    /// Before a route is chosen: with the scope on the stack, jumps away when
    /// the path fits the pattern but a typed segment does not fit its type.
    /// Gives the slot of the scope and then each jump, or nothing when the
    /// library has no `fits(self, path)` hook or there is nothing to check.
    fn typed_fit(
        &mut self,
        c: &mut Contract,
        args: &[Arg],
        member: (usize, usize),
    ) -> Result<Vec<usize>> {
        let checked: Vec<(String, String)> = c
            .typed
            .iter()
            .filter(|t| rule_id(&t.ty).is_none_or(|id| self.record_model(id).is_none()))
            .map(|t| (t.name.clone(), t.ty.clone()))
            .collect();
        let Some(path) = literal_path(args).filter(|_| !checked.is_empty()) else {
            return Ok(vec![]);
        };
        if !self.exported(c.owner, "fits") {
            return Ok(vec![]);
        }
        self.at = member;
        let hook = self.fixed_hook(c, "fits", 2)?;
        let [scope, found] = [self.slot()?, self.slot()?];
        let mut jumps = vec![scope];
        self.emit(Op::Store(scope));
        self.emit(Op::Load(scope));
        let key = self.key(&path);
        self.emit(Op::String(key));
        let layout = self.layout(vec![0, 1]);
        self.emit(Op::Call(hook as u32, layout as u32));
        let fitted = self.emit(Op::KeepValue(0));
        let other = self.emit(Op::Jump(0));
        self.patch(fitted);
        self.emit(Op::Store(found));
        let get = self.key("get");
        for (name, ty) in checked {
            self.emit(Op::Load(found));
            let key = self.key(&name);
            self.emit(Op::String(key));
            self.emit(Op::Null);
            self.emit(Op::Method(get as u32, 2));
            let key = self.key(&ty);
            self.emit(Op::Parse(key));
            let valid = self.emit(Op::KeepValue(0));
            jumps.push(self.emit(Op::Jump(0)));
            self.patch(valid);
            self.emit(Op::Pop);
        }
        self.patch(other);
        self.emit(Op::Load(scope));
        Ok(jumps)
    }

    /// `->timeout(30s)` is the compiler's own on the application's
    /// `kscript/routes`. Another block library's `modifyTimeout` is a modifier
    /// like any other: it gives no request more time.
    #[cfg(feature = "host")]
    fn is_timeout(&self, c: &Contract, name: &str) -> bool {
        name == "timeout"
            && self.cx.modules[c.owner].trusted_routes()
            && self.exported(c.owner, "modifyTimeout")
    }

    /// The time a route asks for. It is written out, as the service needs to
    /// know at its start that a route takes longer.
    #[cfg(feature = "host")]
    fn timeout(&mut self, c: &Contract, m: &crate::syntax::Modifier) -> Result<i64> {
        if !self.cx.modules[self.module].is_local() {
            return Err(err(
                "KS_SIGNATURE",
                (m.start, m.end),
                "Only the application's own files set ->timeout",
            ));
        }
        let id = self.scoped_export(c.owner, "modifyTimeout", self.at)?;
        let f = self.cx.functions[id - 1].1;
        let declared = f.params.get(1).map(|p| self.cx.resolve(c.owner, &p.ty));
        if !scope_hook(c.block, f) || declared.as_deref() != Some("duration") {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                "Expected modifyTimeout taking the block type and a duration",
            ));
        }
        let written = match &m.args[..] {
            [arg] if arg.label.is_none() => match &arg.value.kind {
                E::Duration(text) => match Val::literal(text) {
                    Ok(Val::Duration(time)) => Some(time),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let Some(time) = written.filter(|time| (1..=crate::system::LONGEST).contains(time)) else {
            return Err(err(
                "KS_SIGNATURE",
                (m.start, m.end),
                "Write the time itself, from 1ms to 15m, as in ->timeout(30s)",
            ));
        };
        if c.timeout.is_some() {
            return Err(err("KS_DUPLICATE", self.at, "Set ->timeout once"));
        }
        self.cx.program.ahead.1 |= crate::system::LONG;
        Ok(time)
    }

    /// A parameter named like a typed segment has the segment's type, and
    /// reading it is that segment's check.
    fn match_segments(
        &self,
        c: &mut Contract,
        owner: usize,
        params: &[crate::syntax::Param],
    ) -> Result<()> {
        for p in params {
            let Some(t) = c.typed.iter().find(|t| t.name == p.name) else {
                continue;
            };
            if self.cx.resolve(owner, &p.ty).trim_end_matches('?') != t.ty {
                let at = if t.module == self.module {
                    (t.start, t.end)
                } else {
                    self.at
                };
                return Err(err(
                    "KS_ROUTE_PARAM",
                    at,
                    &format!("The type of segment :{} differs from its parameter", p.name),
                ));
            }
            c.unchecked.retain(|t| t.name != p.name);
        }
        Ok(())
    }

    /// Check each typed segment that no parameter reads, so bad input never
    /// reaches the handler.
    fn check_segments(
        &mut self,
        c: &mut Contract,
        target: &Expr,
        s: Site,
        first: usize,
    ) -> Result<()> {
        for t in c.unchecked.clone() {
            if rule_id(&t.ty).is_some_and(|id| self.record_model(id).is_some()) {
                return Err(err(
                    "KS_ROUTE_PARAM",
                    self.at,
                    &format!("No parameter binds the model segment :{}", t.name),
                ));
            }
            let param = crate::syntax::Param {
                name: t.name,
                ty: t.ty,
                optional: false,
                default: None,
                group: None,
                written: false,
                start: t.start,
                end: t.end,
            };
            self.handler_params(c, target, t.module, &[param], &mut vec![], s, first)?;
        }
        Ok(())
    }

    /// Ask the handler's `->can` policies, with the parameters read so far,
    /// before a rejection. A refusal raises `Forbidden` while the block's
    /// `fail` guard is still active. A valid request asks only once, inside
    /// the function.
    fn deferred_policy(&mut self, c: &Contract, at: (usize, usize)) -> Result<()> {
        let Some(d) = &c.deferred else {
            return Ok(());
        };
        // The policy resolves in the handler's module, over its parameters
        // only: a local at the route site must not choose it.
        let mut scope = HashMap::new();
        for name in d.guards.iter().flat_map(|(_, names)| names) {
            let hidden = if d.context.as_ref() == Some(name) {
                "#context".into()
            } else {
                format!("#{name}")
            };
            if let Ok(binding) = self.find(&hidden) {
                scope.insert(name.clone(), binding);
            }
        }
        let scopes = std::mem::replace(&mut self.scopes, vec![scope]);
        let module = std::mem::replace(&mut self.module, d.owner);
        let outer = self.at;
        let done = d.guards.iter().try_for_each(|(policy, names)| {
            let mut policy = policy.clone();
            (policy.start, policy.end) = at;
            self.policy_guard(&policy, names)
        });
        self.at = outer;
        self.module = module;
        self.scopes = scopes;
        done
    }

    /// The module and id of a declared function named by `target`, either
    /// `show` in this module or `books.show` through a direct import. A local
    /// binding of the same name hides the declaration.
    fn declared_function(&self, target: &Expr) -> Option<(usize, usize)> {
        self.declared_in(self.module, target)
    }

    fn declared_in(&self, module: usize, target: &Expr) -> Option<(usize, usize)> {
        let local = |n: &str| self.scopes.iter().rev().any(|scope| scope.contains_key(n));
        match &target.kind {
            E::Name(name) if !local(name) => self.cx.names[module]
                .get(name.as_str())
                .map(|&id| (module, id)),
            E::Property(alias, name, false, _) => match &alias.kind {
                E::Name(n) if !local(n) => {
                    let owner = *self.cx.modules[module].imports.get(n)?;
                    let id = *self.cx.names[owner].get(name.as_str())?;
                    self.cx.functions[id - 1].1.export.then_some((owner, id))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The `render(self: T): string` of the view library whose `declare`
    /// returns exactly `actual` (never text, `any` or `map`), when there is one.
    fn view_render(&self, actual: &str) -> Option<Option<usize>> {
        let actual = actual.trim_end_matches('?');
        if matches!(actual, "string" | "any" | "map" | "list") {
            return None;
        }
        // The program's view library's sealed `Html` is already markup. It is
        // the module application code imports as `view`, so no other sealed
        // `Html` is served unescaped.
        if let Some(id) = super::rule_id(actual)
            && self.cx.sealed(id)
            && self.cx.declarations[id].name == "Html"
        {
            let owner = self.cx.owner_of(id);
            if self.cx.names[owner].contains_key("escapeValue")
                && self.cx.modules.iter().any(|m| {
                    m.is_local()
                        && crate::modules::word(&m.imports, "view")
                            .is_some_and(|(_, id)| id == owner)
                })
            {
                return Some(None);
            }
        }
        self.cx
            .names
            .iter()
            .enumerate()
            .find_map(|(module, names)| {
                if names.contains_key("block") {
                    return None;
                }
                let function = |name: &str| {
                    let id = *names.get(name)?;
                    let f = self.cx.functions[id - 1].1;
                    f.export.then_some((id, f))
                };
                let (_, declare) = function("declare")?;
                let (render, f) = function("render")?;
                (declare.params.len() == 3
                    && declare
                        .result
                        .as_ref()
                        .is_some_and(|t| self.cx.resolve(module, t) == actual)
                    && f.params.len() == 1
                    && f.result.as_deref() == Some("string")
                    && self.cx.resolve(module, &f.params[0].ty) == actual)
                    .then_some(Some(render))
            })
    }

    /// Whether a static result type is text, by the same rule `cast` uses for
    /// a `string` parameter: `string`, a refinement of it or a native text
    /// type such as `email`. A nullable or union type is not, so it never
    /// reaches `handleText`.
    #[cfg(not(feature = "host"))]
    fn injected(&self, _: &Contract, _: usize, _: &crate::syntax::Param) -> bool {
        false
    }

    #[cfg(not(feature = "host"))]
    fn provided(&self, _: &str) -> bool {
        false
    }

    #[cfg(not(feature = "host"))]
    fn bodied(&self, _: &Contract, _: usize, _: &crate::syntax::Param) -> bool {
        false
    }

    fn is_text(&self, actual: &str) -> bool {
        let base = self.cx.underlying(actual);
        !actual.ends_with('?') && (base == "string" || super::text_native(&base))
    }

    // Fill each handler parameter after the context from the param hook.
    // Text converts to the declared type. An absent required value or a
    // failed conversion jumps to the reject hook and the handler never runs.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn handler_params(
        &mut self,
        c: &mut Contract,
        target: &Expr,
        owner: usize,
        rest: &[crate::syntax::Param],
        args: &mut Vec<Arg>,
        s: Site,
        first: usize,
    ) -> Result<()> {
        let hook = self.fixed_hook(c, s.hook, 2)?;
        let reject = self.fixed_hook(c, "reject", 2)?;
        let [param, reject_fn] = [hook, reject].map(|id| self.cx.functions[id - 1].1);
        let text = |f: &Function| self.cx.resolve(c.owner, &f.params[1].ty) == "string";
        if !text(param)
            || !text(reject_fn)
            || self.cx.resolve(c.owner, param.result.as_deref().unwrap()) != "string?"
            || reject_fn.result != self.cx.functions[s.hit - 1].1.result
        {
            return Err(err("KS_SIGNATURE", self.at, text!("Invalid block hook")));
        }
        for p in rest {
            #[cfg(feature = "host")]
            if self.inject(c, owner, p, args, s, first)? {
                continue;
            }
            let ty = self.cx.resolve(owner, &p.ty);
            let base = ty.trim_end_matches('?');
            // F15: a block-declared model such as `book: Book` binds through
            // the model library's `bind(self, key: string): Self?` hook.
            let model = rule_id(base).and_then(|id| self.record_model(id));
            let kind = rule_id(base).map_or(base, |id| self.cx.program.rules[id].base);
            if p.group.is_some()
                || model.is_none()
                    && !(matches!(kind, "int" | "float" | "bool" | "string") || text_native(kind))
            {
                return Err(err("KS_TYPE", self.at, text!("Expected a text type")));
            }
            let model = match model {
                Some((module, _)) => Some(self.model_binder(module, owner, base, target)?),
                None => None,
            };
            // A record an earlier guard bound for this leaf answers again,
            // so guards and handler act on one record and bind runs once.
            let shared = model.as_ref().and_then(|_| {
                c.shared
                    .iter()
                    .find(|(n, r, _)| n == &p.name && r == base)
                    .map(|s| s.2)
            });
            let reuse = shared.map(|sh| {
                self.emit(Op::Load(sh));
                self.emit(Op::KeepValue(0))
            });
            let nullable = p.optional && p.default.is_none() || ty.ends_with('?');
            let hidden = format!("#{}", p.name);
            let slot = self.declare(
                &hidden,
                if nullable {
                    format!("{base}?")
                } else {
                    ty.clone()
                },
                false,
            )?;
            self.emit(Op::Load(s.slot));
            let key = self.key(&p.name);
            self.emit(Op::String(key));
            self.emit(Op::Call(hook as u32, s.two as u32));
            let present = self.emit(Op::KeepValue(0));
            let mut absent = None;
            if let Some(d) = &p.default {
                self.default_argument(owner, &p.ty, d)?;
            } else if nullable {
                self.emit(Op::Null);
            } else {
                absent = Some(self.emit(Op::Jump(0)));
            }
            let stored = self.emit(Op::Jump(0));
            self.patch(present);
            if let Some(binder) = &model {
                self.bind_model(binder, &p.name, base, target)?;
            } else {
                let key = self.key(base);
                self.emit(Op::Parse(key));
            }
            let valid = self.emit(Op::KeepValue(0));
            // An absent required value and invalid text answer through
            // reject, outside the failure guard. The handler never runs.
            if let Some(absent) = absent {
                self.patch(absent);
            }
            self.deferred_policy(c, (target.start, target.end))?;
            if s.guarded {
                self.emit(Op::Unguard);
            }
            // A guard's state lives in a local that the clear below resets.
            if !s.loaded {
                self.emit(Op::Load(s.slot));
            }
            self.clear_from(first);
            let key = self.key(&p.name);
            self.emit(Op::String(key));
            self.emit(Op::Call(reject as u32, s.two as u32));
            c.exits.push(self.emit(Op::Jump(0)));
            self.patch(valid);
            self.patch(stored);
            if let Some(reuse) = reuse {
                self.patch(reuse);
            }
            self.emit(Op::Store(slot));
            if let Some(sh) = shared {
                self.emit(Op::Load(slot));
                self.emit(Op::Store(sh));
            }
            args.push(Arg {
                label: Some(p.name.clone()),
                start: target.start,
                end: target.end,
                value: Expr {
                    kind: E::Name(hidden),
                    start: target.start,
                    end: target.end,
                },
            });
        }
        Ok(())
    }

    /// The expression that names a model's value where a handler is bound, and
    /// the module that reads it: `Book` in the declaring module or
    /// `models.Book()` through an import of it. That is the file of the block,
    /// the file of the handler, `owner`, or the application's file that
    /// declares the model. It must import the model's library, with
    /// `bind(self, key: string): Self?`.
    fn model_binder(
        &self,
        module: usize,
        owner: usize,
        record: &str,
        target: &Expr,
    ) -> Result<(usize, Expr)> {
        let name = &self.cx.declarations[rule_id(record).unwrap()].name;
        let at = (target.start, target.end);
        let node = |kind| Expr {
            kind,
            start: at.0,
            end: at.1,
        };
        let binds = |from: usize| {
            self.cx.modules[from].imports.values().any(|&o| {
                self.cx.names[o].get("bind").is_some_and(|&f| {
                    let f = self.cx.functions[f - 1].1;
                    f.export && f.params.first().is_some_and(|p| p.name == "self")
                })
            })
        };
        let named = |from: usize| {
            if module == from {
                return Some(node(E::Name(name.clone())));
            }
            let mut imports = self.cx.modules[from].imports.iter();
            let (alias, _) = imports.find(|(_, o)| **o == module)?;
            let &f = self.cx.names[module].get(name.as_str())?;
            let alias = Box::new(node(E::Name(alias.clone())));
            let factory = Box::new(node(E::Property(alias, name.clone(), false, at.0)));
            self.cx.functions[f - 1]
                .1
                .export
                .then(|| node(E::Call(factory, vec![])))
        };
        // A file of the application that declares a model imports its library,
        // and all of them share one set of rights.
        let declaring = self.cx.modules[module].is_local().then_some(module);
        let files = [self.module, owner].into_iter().chain(declaring);
        let from = files.filter(|&f| named(f).is_some());
        let from = from.into_iter().find(|&f| binds(f)).unwrap_or(owner);
        let text = match named(from) {
            Some(model) if binds(from) => return Ok((from, model)),
            None if binds(from) => text!("Import the module that exports this model"),
            _ => text!(
                "Import the model's library, which must export bind(self, key: string): Self?"
            ),
        };
        Err(err("KS_TYPE", at, text))
    }

    /// With the key text on the stack, leave `Model->bind(key)`: the record,
    /// or `null` when nothing matches, which rejects like invalid text.
    fn bind_model(
        &mut self,
        (from, model): &(usize, Expr),
        param: &str,
        record: &str,
        target: &Expr,
    ) -> Result<()> {
        let at = (target.start, target.end);
        let hidden = format!("#{param}:key");
        let slot = self.declare(&hidden, "string".into(), false)?;
        self.emit(Op::Store(slot));
        let node = |kind| Expr {
            kind,
            start: at.0,
            end: at.1,
        };
        let key = Arg {
            label: None,
            start: at.0,
            end: at.1,
            value: node(E::Name(hidden.clone())),
        };
        let call = node(E::Method(
            Box::new(model.clone()),
            "bind".into(),
            vec![key],
            at.0,
        ));
        let actual = if *from == self.module {
            self.expr(&call)?
        } else {
            // The handler's file reads it, so a local of the block's file
            // never stands in for the model.
            let scope = HashMap::from([(hidden.clone(), self.find(&hidden)?)]);
            let scopes = std::mem::replace(&mut self.scopes, vec![scope]);
            let module = std::mem::replace(&mut self.module, *from);
            let actual = self.expr(&call);
            self.module = module;
            self.scopes = scopes;
            actual?
        };
        self.at = at;
        if actual != format!("{record}?") {
            return Err(err(
                "KS_SIGNATURE",
                at,
                text!("Expected bind(self, key: string): Self? on the model library"),
            ));
        }
        // Inside the library `Self` is plain data. Check the record at this
        // boundary. A record that fails its declaration reads as null, so the
        // reject hook answers like any other unusable input and the block
        // keeps running. That replaces the fatal check a script's own call gets.
        if matches!(self.body.ops.last(), Some(Op::Refine(..))) {
            self.body.ops.pop();
            self.spans.pop();
            self.self_checks.pop();
        }
        self.cx.decodable(record, at)?;
        // The row is the library's own, so a hidden field is no reason to
        // refuse it.
        let opened = rule_id(record).map(|id| format!("#{}", self.cx.opened(id)));
        let key = self.key(opened.as_deref().unwrap_or(record));
        let pc = self.emit(Op::Parse(key));
        self.spans[pc] = at;
        Ok(())
    }

    /// As `handler_body`, for a function with no written result: it may end,
    /// or `return` alone, and then gives `null`.
    pub(super) fn open_body(&mut self, stmts: &[Stmt], result: String) -> Result<()> {
        self.handler_hook(stmts, result, false, None, false, true)
            .map(|_| ())
    }

    pub(super) fn handler_body(&mut self, stmts: &[Stmt], result: String) -> Result<()> {
        // A block method answers its library, not a client.
        self.handler_hook(stmts, result, false, None, false, false)
            .map(|_| ())
    }

    /// As `handler_body`, for a function value: whoever calls it can catch a
    /// result that is not of its type.
    pub(super) fn raising_body(&mut self, stmts: &[Stmt], result: String) -> Result<()> {
        self.handler_hook(stmts, result, false, None, true, false)
            .map(|_| ())
    }

    /// Compile a handler body and report which hook its returns feed. `named`
    /// holds the typed result hooks of a route handler.
    fn handler_hook(
        &mut self,
        stmts: &[Stmt],
        result: String,
        text: bool,
        named: Option<Vec<(String, usize)>>,
        raises: bool,
        open: bool,
    ) -> Result<Hook> {
        let ends = !result.is_empty() && !returns(stmts);
        if ends && !open {
            return Err(err(
                "KS_RETURN",
                self.at,
                text!("A block handler must return a value on every path"),
            ));
        }
        let outer = self.handler.replace(Box::new(Handler {
            result,
            hook: if named.is_some() {
                Hook::Open
            } else {
                Hook::Value
            },
            first_local: self.live,
            exits: vec![],
            data: named.is_some(),
            text,
            named: named.unwrap_or_default(),
            raises,
            late: None,
            open,
        }));
        let loops = std::mem::take(&mut self.loops);
        let regions = std::mem::take(&mut self.regions);
        self.block(stmts)?;
        self.regions = regions;
        self.loops = loops;
        let handler = std::mem::replace(&mut self.handler, outer).unwrap();
        if handler.result.is_empty() || ends {
            self.emit(Op::Null);
        }
        for i in handler.exits {
            self.patch(i)
        }
        if let Some((check, at)) = handler.late {
            let pc = self.emit(check);
            self.spans[pc] = at;
        }
        if handler.result.is_empty() {
            self.emit(Op::Pop);
        }
        Ok(handler.hook)
    }

    pub(super) fn handler_return(&mut self, value: Option<&Expr>) -> Result<()> {
        if self.handler.as_ref().unwrap().result.is_empty() {
            if value.is_some() {
                return Err(err("KS_RETURN", self.at, text!("Unexpected method result")));
            }
            self.emit(Op::Null);
            return self.finish_exit(Exit::Return);
        }
        if value.is_none() && self.handler.as_ref().unwrap().open {
            self.emit(Op::Null);
            return self.finish_exit(Exit::Return);
        }
        let value =
            value.ok_or_else(|| err("KS_RETURN", self.at, text!("Expected a handler result")))?;
        let expected = self.handler.as_ref().unwrap().result.clone();
        let raises = self.handler.as_ref().unwrap().raises;
        let actual = match &value.kind {
            // Checked as one value, so a field fails at that check too.
            E::Map(..) | E::List(_) if raises && self.checked_whole(value, &expected) => {
                self.plain_fields(value, &expected)?;
                self.literal(value, &expected, false)?;
                self.with_ids(value, &expected)?
            }
            _ => self.expr_for(value, &expected)?,
        };
        if self.handler.as_ref().unwrap().data {
            self.returnable(&actual, &expected, span(value))?;
        }
        let handler = self.handler.as_ref().unwrap();
        let text = handler.text && self.is_text(&actual);
        let named = handler.named.iter().find(|(ty, _)| *ty == actual);
        let named = named.map(|&(_, id)| Hook::Named(id));
        let hook = &mut self.handler.as_mut().unwrap().hook;
        if let Some(named) = named {
            if *hook != Hook::Open && *hook != named {
                return Err(err(
                    "KS_TYPE",
                    span(value),
                    text!("Return one kind of result from every path"),
                ));
            }
            *hook = named;
            return self.finish_exit(Exit::Return);
        }
        match (*hook, text) {
            (Hook::Value, _) => {
                let before = self.body.ops.len();
                self.cast(&actual, &expected, Some(value))?;
                if raises && self.body.ops.len() == before + 1 {
                    self.catchable(before, &expected);
                    if self.in_try() && matches!(self.body.ops[before], Op::Boundary(_)) {
                        let check = self.body.ops.pop().zip(self.spans.pop());
                        self.handler.as_mut().unwrap().late = check;
                    }
                }
            }
            (Hook::Open | Hook::Text, true) => *hook = Hook::Text,
            (Hook::Open | Hook::Typed, false) => {
                *hook = Hook::Typed;
                self.cast(&actual, &expected, Some(value))?;
            }
            _ => {
                return Err(err(
                    "KS_TYPE",
                    span(value),
                    text!("Return one kind of result from every path"),
                ));
            }
        }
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
// A binding such as `let g = double` names a declared function instead.
pub(super) struct Lambda {
    pub(super) function: Function,
    pub(super) bindings: HashMap<String, Binding>,
    // The names the body assigns, found once.
    pub(super) writes: std::cell::OnceCell<HashSet<(String, bool)>>,
    pub(super) size: usize,
    pub(super) declared: Option<(usize, usize)>,
    // Its result type stands in the source, not only in the slot it fills.
    pub(super) typed: bool,
    /// The name it calls itself by. Such a function is not expanded where it
    /// is called, which would never end, but made into a value there.
    pub(super) own: Option<String>,
    /// The outer `var`s that such a function may change, by name. Each call
    /// gives back those that its body does change, and it is then called by its
    /// name and is no value to pass on.
    pub(super) outer: Vec<String>,
}

impl Lambda {
    pub(super) fn declared(owner: usize, id: usize) -> Self {
        Self {
            function: Function {
                builder: None,
                generic: None,
                name: String::new(),
                export: false,
                params: vec![],
                result: None,
                body: vec![],
            },
            bindings: HashMap::new(),
            writes: Default::default(),
            size: 0,
            declared: Some((owner, id)),
            typed: false,
            own: None,
            outer: vec![],
        }
    }
}

impl Compiler<'_, '_> {
    pub(super) fn local_function(&mut self, f: &Function, size: usize) -> Result<Lambda> {
        if f.params
            .iter()
            .any(|p| p.default.is_some() || p.group.is_some() || p.optional)
        {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                text!("Expected required local parameters"),
            ));
        }
        let count = self.scopes.iter().map(HashMap::len).sum::<usize>();
        self.lambda_work += size + count * 64;
        if self.lambda_work > 1_048_576 {
            return Err(err(
                "KS_LIMIT",
                self.at,
                text!("Local function expansion limit"),
            ));
        }
        // A `var` that the body assigns or updates has no model from here on.
        for (name, _) in nullability::written(&f.body, &self.cx.take_names) {
            self.give_model(&name, None)?;
        }
        let bindings = self
            .scopes
            .iter()
            .flat_map(|s| s.iter().map(|(k, v)| (k.clone(), v.clone())))
            .collect();
        // Only what the body names: its text is read for names, and a word in a
        // string counts too, as one there may be read.
        let start = f.body.iter().map(|stmt| stmt.start).min();
        let end = f.body.iter().map(|stmt| stmt.end).max();
        let text = self.cx.modules[self.module]
            .source
            .get(start.unwrap_or(0)..end.unwrap_or(0));
        let named: Option<HashSet<&str>> = text.filter(|text| !text.is_empty()).map(|text| {
            text.split(|c: char| !c.is_alphanumeric() && c != '_')
                .collect()
        });
        let modelled = self.scopes.iter().flat_map(HashMap::iter);
        self.held.extend(
            modelled
                // Without the text every one is held.
                .filter(|(name, b)| {
                    b.model.is_some()
                        && named
                            .as_ref()
                            .is_none_or(|named| named.contains(name.as_str()))
                })
                .map(|(_, b)| b.slot),
        );
        Ok(Lambda {
            function: f.clone(),
            bindings,
            writes: Default::default(),
            size,
            declared: None,
            typed: f.result.is_some(),
            own: None,
            outer: vec![],
        })
    }

    pub(super) fn lambda(&mut self, name: &str, f: &Function, size: usize) -> Result<()> {
        let mut lambda = self.local_function(f, size)?;
        if calls_itself(name, f) {
            if f.result.is_none() {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    text!("A local function that calls itself needs a written result type"),
                ));
            }
            lambda.own = Some(name.to_owned());
            lambda.outer = self.changed_outside(f);
        }
        self.bind_function(name, std::rc::Rc::new(lambda))
    }

    /// The `var`s around `f` that its body changes, by name.
    fn changed_outside(&self, f: &Function) -> Vec<String> {
        let written = nullability::written(&f.body, &self.cx.take_names);
        let mut names: Vec<String> = written.into_iter().map(|(name, _)| name).collect();
        crate::naming::visit(&f.body, &mut |item| {
            if let crate::naming::Item::Stmt(stmt) = item
                && let S::Assign { name, .. } = &stmt.kind
            {
                names.push(name.clone());
            }
        });
        names.retain(|name| {
            !f.params.iter().any(|p| &p.name == name) && self.find(name).is_ok_and(|b| b.mutable)
        });
        crate::maps::sort(&mut names);
        names.dedup();
        names
    }

    pub(super) fn bind_function(&mut self, name: &str, lambda: std::rc::Rc<Lambda>) -> Result<()> {
        let slot = self.declare(name, "#lambda".into(), false)?;
        self.lambdas.insert(slot, lambda);
        Ok(())
    }

    // A local function needs the enclosing frame for inline expansion.
    // Preserve its name so a module function cannot silently replace it.
    pub(super) fn local_lambda(&self, slot: usize) -> Result<&std::rc::Rc<Lambda>> {
        self.lambdas.get(&slot).ok_or_else(|| {
            err(
                "KS_CALL",
                self.at,
                text!("A deferred method cannot capture a local function"),
            )
        })
    }

    pub(super) fn lambda_call(&mut self, slot: usize, args: &[Arg]) -> Result<String> {
        let lambda = self.local_lambda(slot)?.clone();
        if let Some((owner, id)) = lambda.declared {
            self.check_access(owner, id, self.at)?;
            return self.bind_call(owner, id, args, None);
        }
        if lambda.own.is_some() && args.iter().all(|a| a.label.is_none()) {
            let called = self.at;
            self.by_name = true;
            let kind = self.own_value(&lambda)?;
            let result = self.apply_typed(&kind, args, called, called)?;
            if !lambda.outer.is_empty() {
                self.forget_assigned(&lambda.function.body);
            }
            return Ok(result);
        }
        let f = &lambda.function;
        if args.len() != f.params.len() || args.iter().any(|a| a.label.is_some()) {
            return Err(err(
                "KS_ARGUMENT",
                self.at,
                text!("Expected positional local arguments"),
            ));
        }
        let first = self.live;
        let mut kinds = vec![];
        for (arg, param) in args.iter().zip(&f.params) {
            let expected = self.cx.checked_type(self.module, &param.ty, self.at)?;
            let actual = self.expr_for(&arg.value, &expected)?;
            self.cast(&actual, &expected, Some(&arg.value))?;
            kinds.push(if expected == "any" { actual } else { expected });
        }
        let back = updates::Back::of(f, |f| updates::gives_value(&f.body));
        let kind = self.expand(&lambda, first, kinds)?;
        self.returned = (self.body.ops.len(), back);
        Ok(kind)
    }

    // Apply a callback to the value on top of the stack.
    pub(super) fn apply(&mut self, lambda: &std::rc::Rc<Lambda>, kind: &str) -> Result<String> {
        if let Some((owner, id)) = lambda.declared {
            self.check_access(owner, id, self.at)?;
            let f = self.cx.functions[id - 1].1;
            let [param] = f.params.as_slice() else {
                return Err(err(
                    "KS_ARGUMENT",
                    self.at,
                    text!("A callback takes one value"),
                ));
            };
            let expected = self.cx.resolve(owner, &param.ty);
            self.cast(kind, &expected, None)?;
            let layout = self.layout(vec![0]);
            self.emit(Op::Call(id as u32, layout as u32));
            return Ok(self.cx.resolve(owner, f.result.as_deref().unwrap_or("any")));
        }
        let [param] = lambda.function.params.as_slice() else {
            return Err(err(
                "KS_ARGUMENT",
                self.at,
                text!("A callback takes one value"),
            ));
        };
        let expected = self.cx.checked_type(self.module, &param.ty, self.at)?;
        self.cast(kind, &expected, None)?;
        let kind = if expected == "any" {
            kind.to_owned()
        } else {
            expected
        };
        let first = self.live;
        if lambda.own.is_some() {
            // The function goes under the value that is on the stack.
            let held = self.slot()?;
            self.emit(Op::Store(held));
            let value = self.own_value(lambda)?;
            self.emit(Op::Load(held));
            self.emit(Op::Apply(1));
            self.clear_from(first);
            self.live = first;
            let result = rule_id(&value).map(|id| self.cx.signature_parts(id).1);
            return Ok(result.expect("a signature"));
        }
        self.expand(lambda, first, vec![kind])
    }

    // Arguments are on the stack, last on top. Bind them, then inline the body.
    fn expand(&mut self, lambda: &Lambda, first: usize, kinds: Vec<String>) -> Result<String> {
        let f = &lambda.function;
        self.lambda_work += lambda.size + lambda.bindings.len() * 64;
        if self.lambda_depth >= 12 || self.lambda_work > 1_048_576 {
            return Err(err(
                "KS_LIMIT",
                self.at,
                text!("Local function expansion limit"),
            ));
        }
        // Checks inside the body, which may not run or may return early,
        // prove nothing to the caller.
        let entry = self.facts.clone();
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
        self.expanding += 1;
        let caught = std::mem::take(&mut self.caught);
        // Another call may give the same literals other types.
        let checked = std::mem::take(&mut self.checked);
        match f.result {
            // Whoever called, or called the list method, catches a result that
            // breaks the written type.
            Some(_) => self.raising_body(&f.body, ty.clone())?,
            None => self.open_body(&f.body, ty.clone())?,
        }
        self.checked = checked;
        self.expanding -= 1;
        self.caught = caught;
        self.lambda_depth -= 1;
        self.pop_scope();
        self.scopes = saved;
        self.clear_from(first);
        self.live = first;
        self.facts.retain(|fact| entry.contains(fact));
        self.forget_assigned(&f.body);
        Ok(ty)
    }
}

// The signature key shared by every function value. Function IDs start at 1.
#[cfg(feature = "host")]
pub(super) const FUNCTIONS: usize = usize::MAX;

#[cfg(feature = "host")]
impl Context<'_> {
    /// The application: the entry and every file of its own package that
    /// relative imports or `bootstrap` listings reach. Package files are
    /// never among them, so libraries are still checked against grants.
    pub(super) fn application(&self, module: usize) -> bool {
        module == 0 || self.modules[module].is_local()
    }

    pub(super) fn check_grants(&self, caller: usize, owner: usize, at: Span) -> Result<()> {
        if !self.application(caller) && owner != caller {
            let target = &self.modules[owner];
            let caller = &self.modules[caller];
            #[cfg(feature = "host")]
            if target.settings_library() && !(caller.grants.settings() && target.grants.settings())
            {
                return Err(super::settings::belongs(at));
            }
            if !caller.grants.covers(&target.grants)
                || (target.service_access && !caller.service_access)
                || (target.listen_access && !caller.listen_access)
                || (target.host_adapter() && !caller.allows_adapter(target))
            {
                let refusal = err(
                    "KS_GRANT",
                    at,
                    "A library must have every host delegation required by the called package",
                );
                return Err(caller.lacks(target, refusal));
            }
        }
        Ok(())
    }

    /// A test trusts what it runs and what its client answers. Only the
    /// application says either, and reads what was sent.
    #[cfg(feature = "host")]
    pub(super) fn application_only(&self, owner: usize, name: &str) -> bool {
        self.modules[owner].tests()
            && matches!(
                name,
                "run" | "check" | "within" | "output" | "build" | "exec" | "cli"
            )
            || self.modules[owner].calls_web() && matches!(name, "fake" | "sent")
    }

    /// The bodies that are one of those functions, or lead to one.
    #[cfg(feature = "host")]
    fn leads_to_application_only(&self, bodies: &[(usize, &Body, &Vec<Span>)]) -> HashSet<usize> {
        let functions = self.functions.iter().enumerate();
        let mut found: HashSet<usize> = functions
            .filter(|(_, (owner, f))| self.application_only(*owner, &f.name))
            .map(|(i, _)| i + 1)
            .collect();
        loop {
            let known = found.len();
            for (id, (_, body, _)) in bodies.iter().enumerate() {
                let next = self.next.get(&id).map(|next| next.id);
                let mut leads = body.ops.iter().filter_map(reached).chain(next);
                if leads.any(|id| found.contains(&id)) {
                    found.insert(id);
                }
            }
            if found.len() == known {
                return found;
            }
        }
    }

    /// Whether this is `kscript/test` as the application chose it, in a test.
    #[cfg(feature = "host")]
    fn calls_for_a_test(&self, module: usize) -> bool {
        self.modules[module].tests() && crate::modules::is_test_source(&self.modules[0].path)
    }

    /// Every body, with its module and spans, in the order of its number.
    pub(super) fn bodies<'a>(
        &'a self,
        sources: &'a [(String, Vec<Span>)],
    ) -> Vec<(usize, &'a Body, &'a Vec<Span>)> {
        self.program
            .bodies
            .iter()
            .enumerate()
            .map(|(i, body)| {
                let owner = if i == 0 { 0 } else { self.functions[i - 1].0 };
                (owner, body, &sources[i].1)
            })
            .chain(self.deferred.iter().map(|d| (d.module, &d.body, &d.spans)))
            .collect()
    }

    /// The bodies that the application can run: its own, and all they lead to.
    fn live(&self, bodies: &[(usize, &Body, &Vec<Span>)]) -> HashSet<usize> {
        let own = |id: &usize| self.application(bodies[*id].0);
        let mut live: HashSet<usize> = (0..bodies.len()).filter(own).collect();
        let mut pending: Vec<usize> = live.iter().copied().collect();
        while let Some(id) = pending.pop() {
            let calls = bodies[id].1.ops.iter().filter_map(reached);
            for next in calls.chain(self.next.get(&id).map(|next| next.id)) {
                if next < bodies.len() && live.insert(next) {
                    pending.push(next);
                }
            }
        }
        live
    }

    /// For each right in `RIGHTS`, the bodies that need it. Any package may use
    /// a reviewed adapter it was given, except for these calls of it. What a
    /// package has and this application never runs asks for nothing.
    pub(super) fn check_rights(&self, sources: &[(String, Vec<Span>)]) -> Result<Needed> {
        let mut needed = Needed::default();
        let bodies = self.bodies(sources);
        let mut live = None;
        self.check_test_values(&bodies)?;
        for (right, needing) in RIGHTS.iter().zip(&mut needed) {
            let calls = |name: &str| right.calls.contains(&name);
            if !self.program.strings.iter().any(|name| calls(name)) {
                continue;
            }
            let itself = |op: &Op| matches!(*op, Op::Host(k) if calls(&self.program.strings[k]));
            loop {
                let known = needing.len();
                for (id, &(_, body, _)) in bodies.iter().enumerate() {
                    if body
                        .ops
                        .iter()
                        .any(|op| itself(op) || reached(op).is_some_and(|id| needing.contains(&id)))
                    {
                        needing.insert(id);
                    }
                }
                if needing.len() == known {
                    break;
                }
            }
            for (id, &(module, body, spans)) in bodies.iter().enumerate() {
                let caller = &self.modules[module];
                // No adapter is let off the test runner, and what the
                // application never runs is refused too, as a named call is.
                let tests = matches!(right.name, APP_TESTS | APP_FAKES);
                if self.application(module)
                    || (right.held)(caller)
                    || !tests && caller.host_adapter()
                {
                    continue;
                }
                if !tests && !live.get_or_insert_with(|| self.live(&bodies)).contains(&id) {
                    continue;
                }
                for (op, &at) in body.ops.iter().zip(spans) {
                    // The body that makes the call itself, as one that leads to it.
                    if itself(op) || reached(op).is_some_and(|id| needing.contains(&id)) {
                        return Err(in_module(caller, right.refused(caller, at)));
                    }
                }
            }
        }
        Ok(needed)
    }

    /// Refuses `log.entries()` outside a test, whatever
    /// leads to them.
    fn check_test_values(&self, bodies: &[(usize, &Body, &Vec<Span>)]) -> Result<()> {
        let fixes =
            |op: &Op| matches!(*op, Op::Host(k) if &*self.program.strings[k] == "hostLogged");
        let fixing: HashSet<usize> = (0..bodies.len())
            .filter(|&id| bodies[id].1.ops.iter().any(fixes))
            .collect();
        for &(module, body, spans) in bodies {
            let caller = &self.modules[module];
            if fixing.is_empty() || crate::modules::is_test_source(&caller.path) {
                continue;
            }
            for (op, &at) in body.ops.iter().zip(spans) {
                if reached(op).is_some_and(|id| fixing.contains(&id)) {
                    let message = "Only a test may read the log";
                    return Err(in_module(caller, err("KS_TEST_ONLY", at, message)));
                }
            }
        }
        Ok(())
    }

    /// The body of `autoFiles` in `kscript/routes`, when a path that no route
    /// has may be answered with the file of the `--public` folder. That would
    /// pass by the check of a program that sends such a file itself, so nothing
    /// outside this library and the reviewed adapter may lead to sending one,
    /// used or not. The finished program says so: names and exports do not.
    pub(super) fn auto_files(&self, sources: &[(String, Vec<Span>)]) -> Option<usize> {
        let mut routes = (0..self.modules.len()).filter(|&m| self.modules[m].chosen_routes());
        let routes = routes.next().filter(|_| routes.next().is_none())?;
        let named = |name: &str| self.names[routes].get(name).copied();
        let answer = named("autoFiles")?;
        // Only the placeholder is ever replaced.
        if !matches!(self.program.bodies[answer].ops[..], [Op::Bool(false), ..]) {
            return None;
        }
        let bodies = self.bodies(sources);
        let own = crate::modules::index::FILES.into_iter().filter_map(named);
        let mut sending: HashSet<usize> = own.collect();
        let sends = |op: &Op| {
            matches!(*op, Op::Host(k)
                if matches!(&*self.program.strings[k], "hostSendFile" | "hostSendPublic"))
        };
        loop {
            let known = sending.len();
            for (id, (module, body, _)) in bodies.iter().enumerate() {
                let next = self.next.get(&id).map(|next| next.id);
                let mut leads = body.ops.iter().filter_map(reached).chain(next);
                if *module == routes
                    || !(body.ops.iter().any(sends) || leads.any(|id| sending.contains(&id)))
                {
                    continue;
                }
                if !self.modules[*module].http_adapter() {
                    return None;
                }
                sending.insert(id);
            }
            if sending.len() == known {
                break;
            }
        }
        (!crate::modules::index::names_files(self.modules, routes)).then_some(answer)
    }

    /// The bodies of packages that a call of the host can come from, whatever
    /// function a value in them holds. The application's are not among them: a
    /// package that runs one answers for it.
    fn uses_host(
        &self,
        bodies: &[(usize, &Body, &Vec<Span>)],
        implementations: &HashMap<usize, Vec<usize>>,
    ) -> HashSet<usize> {
        let mut found = HashSet::new();
        loop {
            let known = found.len();
            for (id, &(module, body, _)) in bodies.iter().enumerate() {
                if self.application(module) || found.contains(&id) {
                    continue;
                }
                let any = |signature| {
                    let ids = implementations.get(&signature).into_iter().flatten();
                    ids.into_iter().any(|id| found.contains(id))
                };
                let uses = |op: &Op| match *op {
                    Op::Host(_) => true,
                    Op::Apply(_) => any(FUNCTIONS),
                    Op::Invoke(signature, _, _) => any(signature as usize),
                    _ => false,
                };
                let calls = body.ops.iter().filter_map(reached);
                let next = self.next.get(&id).map(|next| next.id);
                if body.ops.iter().any(uses) || calls.chain(next).any(|id| found.contains(&id)) {
                    found.insert(id);
                }
            }
            if found.len() == known {
                return found;
            }
        }
    }

    /// The bodies of `kscript/terminal` that call a function they were given,
    /// as a question for a type of the script's own does. It is reviewed and
    /// calls no other function, so whoever calls it answers for that one.
    fn passed_functions(&self, bodies: &[(usize, &Body, &Vec<Span>)]) -> HashSet<usize> {
        let mut passed = HashSet::new();
        let reviewed =
            |module: &Module| module.package() == Some("kscript/terminal") && module.host_adapter();
        let reviewed: Vec<bool> = self.modules.iter().map(reviewed).collect();
        loop {
            let known = passed.len();
            for (id, (module, body, _)) in bodies.iter().enumerate() {
                let calls = |op: &Op| match op {
                    Op::Apply(_) => true,
                    Op::Call(id, _) => passed.contains(&(*id as usize)),
                    _ => false,
                };
                if reviewed[*module] && body.ops.iter().any(calls) {
                    passed.insert(id);
                }
            }
            if passed.len() == known {
                return passed;
            }
        }
    }

    // A library can invoke any implementation of a signature that flows
    // through a value. Check every possible edge, including indirect calls
    // through private application helpers. Never rely on a runtime branch.
    pub(super) fn check_deferred_grants(
        &self,
        sources: &[(String, Vec<Span>)],
        needed: &Needed,
    ) -> Result<()> {
        if self.deferred.is_empty() {
            return Ok(());
        }
        let bodies = self.bodies(sources);
        // Only library code that this application can run borrows a right. An
        // application that queues a job never runs the part that handles one.
        let live = self.live(&bodies);
        let passed = self.passed_functions(&bodies);
        let applies = |op: &Op| match op {
            Op::Apply(_) => true,
            Op::Call(id, _) => passed.contains(&(*id as usize)),
            _ => false,
        };
        let mut implementations: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut invocations = maps::BTreeMap::new();
        for (id, &(module, body, spans)) in bodies.iter().enumerate() {
            let live = live.contains(&id);
            let own = self.application(module) || passed.contains(&id);
            for (&op, &at) in body.ops.iter().zip(spans) {
                if live && applies(&op) && !own {
                    invocations.entry((module, FUNCTIONS)).or_insert(at);
                }
                match op {
                    Op::Attach(signature, id, _) => implementations
                        .entry(signature as usize)
                        .or_default()
                        .push(id as usize),
                    // Any function value can reach any `Apply`.
                    Op::Closure(id, _, _) => implementations
                        .entry(FUNCTIONS)
                        .or_default()
                        .push(id as usize),
                    Op::Invoke(signature, _, _) if live && !self.application(module) => {
                        invocations
                            .entry((module, signature as usize))
                            .or_insert(at);
                    }
                    // `hostGuard` calls the function that it is given.
                    Op::Host(k)
                        if &*self.program.strings[k] == "hostGuard"
                            && !self.application(module) =>
                    {
                        invocations.entry((module, FUNCTIONS)).or_insert(at);
                    }
                    _ => {}
                }
            }
        }
        let mut kept = self.leads_to_application_only(&bodies);
        for (right, needing) in RIGHTS.iter().zip(needed) {
            if matches!(right.name, APP_ANSWERS | APP_TESTS | APP_FAKES) {
                kept.extend(needing.iter().copied());
            }
        }
        // Only a package that runs handlers looks closer than whole packages.
        let mut uses = None;
        let mut visited = HashSet::new();
        // A recursive invocation can reach the entire implementation set.
        // Queue that set once per caller, even when the graph contains cycles.
        let mut expanded = HashSet::new();
        for ((caller, signature), at) in invocations {
            if !expanded.insert((caller, signature)) {
                continue;
            }
            // Each with whether a function of the application leads to it.
            let given = |ids: Option<&Vec<usize>>, by| {
                let ids = ids.into_iter().flatten();
                ids.map(|&id| (id, by)).collect::<Vec<_>>()
            };
            let mut pending = given(implementations.get(&signature), false);
            while let Some((id, by)) = pending.pop() {
                if !visited.insert((caller, id)) {
                    continue;
                }
                // An add-on's own grants say nothing about the function it
                // wraps, so the invoker answers for that one too.
                pending.extend(self.next.get(&id).map(|next| (next.id, by)));
                let (owner, body, _) = bodies[id];
                let by = by || self.application(owner);
                let invoker = &self.modules[caller];
                // `test.within` and `test.output` call what a test gives them.
                // No other package gets to those functions through a value,
                // whatever else it may call.
                let tests = self.calls_for_a_test(caller);
                let own = tests || invoker.declared_as("kscript/test-app");
                if !own && kept.contains(&id) {
                    let message =
                        "A package cannot call a test function that is for the application";
                    return Err(in_module(invoker, err("KS_GRANT", at, message)));
                }
                let handles = invoker.runs_handlers() || tests;
                // Such as a button's handler: the application wrote it and gave
                // it to the library to call, so it can do what the application
                // can. A function of another package never can.
                // Nor is any other function a way to a right it does not use.
                if handles
                    && (self.application(owner)
                        || !uses
                            .get_or_insert_with(|| self.uses_host(&bodies, &implementations))
                            .contains(&id))
                {
                    continue;
                }
                let refuse = |refusal| {
                    // To let it call the application is less than the right.
                    let refusal = if by {
                        invoker.lacks_handlers(at)
                    } else {
                        refusal
                    };
                    in_module(invoker, refusal)
                };
                self.check_grants(caller, owner, at).map_err(refuse)?;
                for (right, needing) in RIGHTS.iter().zip(needed) {
                    // A function of the package that shows the window does with
                    // that window what the package decided, whoever calls it.
                    if right.name == "ask" && self.modules[owner].program().is_some() {
                        continue;
                    }
                    if needing.contains(&id) && !(right.held)(invoker) {
                        return Err(refuse(right.refused(invoker, at)));
                    }
                }
                // Non-root libraries have already checked their callees
                // against their own grants. The application has no such
                // restriction, so inspect its calls on the invoker's behalf.
                if self.application(owner) {
                    for op in &body.ops {
                        if applies(op) && expanded.insert((caller, FUNCTIONS)) {
                            pending.extend(given(implementations.get(&FUNCTIONS), by));
                        }
                        match *op {
                            Op::Call(target, _) => pending.push((target as usize, by)),
                            Op::Invoke(target, _, _) => {
                                pending.push((target as usize, by));
                                if expanded.insert((caller, target as usize)) {
                                    pending
                                        .extend(given(implementations.get(&(target as usize)), by));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// No manifest can give this one.
#[cfg(feature = "host")]
const APP_DATA: &str = "app-data";
/// Nor this one: asking the app of a test is for the application alone.
#[cfg(feature = "host")]
const APP_ANSWERS: &str = "app-answers";
/// Nor anything that asks the test runner, whatever its function is called.
#[cfg(feature = "host")]
const APP_TESTS: &str = "app-tests";
/// The two of those that the client of web services has for a test.
#[cfg(feature = "host")]
const APP_FAKES: &str = "app-fakes";

/// Calls of a reviewed adapter that need a right of their own.
#[cfg(feature = "host")]
pub(super) struct Right {
    name: &'static str,
    pub(super) calls: &'static [&'static str],
    held: fn(&Module) -> bool,
    refused: &'static str,
}

#[cfg(feature = "host")]
pub(super) const RIGHTS: [Right; 8] = [
    // A question in somebody else's name could be for a password.
    Right {
        name: "ask",
        // So could a window, which is also a question.
        calls: &[
            "hostAsk",
            "hostAskHidden",
            "hostAskKey",
            "hostOwn",
            "hostOwnWait",
        ],
        // The owner of the program shows the window.
        held: |module| module.grants.asks() || module.program().is_some(),
        refused: "Only the application may ask the person who runs it, or open a window. Its manifest can allow a package to",
    },
    // Whoever may answer requests could send a visitor any file that the
    // program reads, so choosing one is not part of that.
    Right {
        name: "read",
        calls: &["hostStat", "hostCreated"],
        held: |module| module.grants.reads(),
        refused: "Only the application may choose a file. Its manifest can allow a package to read",
    },
    // Nor is keeping what a visitor or another server sent.
    Right {
        name: "write",
        calls: &["hostBodySave", "hostServiceSave"],
        held: |module| module.may_write(),
        refused: "Only the application may save a file. Its manifest can allow a package to write",
    },
    Right {
        name: "edit",
        calls: &["hostServiceReplace"],
        held: |module| module.may_edit(),
        refused: "Only the application may replace a file. Its manifest can allow a package to edit",
    },
    // Its settings and records are nothing for a package.
    Right {
        name: APP_DATA,
        calls: &["hostApp"],
        held: |_| false,
        refused: "Only the application may use its own folders",
    },
    // The answer can hold whatever the program reads.
    Right {
        name: APP_ANSWERS,
        calls: &["hostTestRequest"],
        held: |module| module.declared_as("kscript/test-app"),
        refused: "Only the application may ask the app of a test",
    },
    // A test trusts what it runs and what answers it.
    Right {
        name: APP_TESTS,
        calls: &[
            "hostTestBudget",
            "hostTestBuild",
            "hostTestCalls",
            "hostTestCheck",
            "hostTestCli",
            "hostTestExec",
            "hostTestHeard",
            "hostTestListen",
            "hostTestMark",
            "hostTestPrinted",
            "hostTestRelease",
            "hostTestReplace",
            "hostTestRun",
            "hostTestServer",
            "hostTestSocket",
            "hostTestSteps",
        ],
        held: |module| module.tests(),
        refused: "A package cannot call a test function that is for the application",
    },
    Right {
        name: APP_FAKES,
        calls: &["hostTestFake", "hostTestSent"],
        held: |module| module.calls_web(),
        refused: "A package cannot call a test function that is for the application",
    },
];

/// The bodies that need each of `RIGHTS`.
#[cfg(feature = "host")]
pub(super) type Needed = [HashSet<usize>; RIGHTS.len()];

#[cfg(feature = "host")]
impl Right {
    fn refused(&self, caller: &Module, at: Span) -> Value {
        let mut refusal = err("KS_GRANT", at, self.refused);
        match self.name {
            // The declaration has a field for these, which gives nothing else.
            "write" | "edit" => caller.wants(&mut refusal, vec![], &[(self.name, true)]),
            APP_DATA | APP_ANSWERS | APP_TESTS | APP_FAKES => {}
            name => caller.wants(&mut refusal, vec![name.into()], &[]),
        }
        refusal
    }
}

#[cfg(all(test, feature = "host"))]
#[test]
fn a_refused_right_says_what_to_add_to_the_manifest() {
    let module = crate::modules::memory_source("", false).unwrap();
    for right in &RIGHTS {
        let refusal = right.refused(&module, Span::default());
        if matches!(right.name, APP_DATA | APP_ANSWERS | APP_TESTS | APP_FAKES) {
            assert!(refusal["needs"].is_null() && refusal["allow"].is_null());
            continue;
        }
        assert_eq!(refusal["needs"], json!([right.name]));
        // Saving through an adapter must not suggest the raw file operations.
        let allow = match right.name {
            "write" => json!({"write": true}),
            "edit" => json!({"edit": true}),
            name => json!({"host": [name]}),
        };
        assert_eq!(refusal["allow"], allow);
    }
}

/// A new operation of the test runner is for the application too.
#[cfg(all(test, feature = "host"))]
#[test]
fn every_operation_of_the_test_runner_has_a_right() {
    let compiler = include_str!("../compiler.rs").split('"');
    let accepted: std::collections::BTreeSet<&str> = compiler
        .filter(|word| {
            word.starts_with("hostTest") && word.bytes().all(|b| b.is_ascii_alphabetic())
        })
        .collect();
    let held: std::collections::BTreeSet<&str> = RIGHTS
        .iter()
        .filter(|right| matches!(right.name, APP_TESTS | APP_FAKES))
        .flat_map(|right| right.calls.iter().copied())
        .collect();
    assert_eq!(accepted, held);
}

/// The function that this operation can run.
pub(super) fn reached(op: &Op) -> Option<usize> {
    match *op {
        Op::Call(id, _) | Op::Closure(id, _, _) | Op::Attach(_, id, _) | Op::Invoke(id, _, _) => {
            Some(id as usize)
        }
        _ => None,
    }
}

/// The first argument when it is an unlabelled literal path, `Some("")` for
/// a child without arguments and `None` when the path is computed or
/// labelled, which leaves the segment check to run time.
fn literal_path(args: &[Arg]) -> Option<String> {
    let flag = |a: &Arg| matches!(a.value.kind, E::Bool(_));
    if args.iter().any(|a| a.label.is_some() && !flag(a)) {
        return None;
    }
    match args.first() {
        None => Some(String::new()),
        Some(a) => a.value.path().map(str::to_owned),
    }
}

/// The `:name` segments of a route path.
fn segments(path: &str) -> Vec<&str> {
    path.split('/')
        .filter_map(|s| s.strip_prefix(':'))
        .map(|s| {
            s.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or("")
        })
        .collect()
}

/// Whether the body of the local function `name` calls that name.
fn calls_itself(name: &str, f: &Function) -> bool {
    let mut found = false;
    if !f.params.iter().any(|p| p.name == name) {
        crate::naming::visit(&f.body, &mut |item| {
            if let crate::naming::Item::Expr(e) = item
                && let E::Call(callee, _) = &e.kind
                && matches!(&callee.kind, E::Name(called) if called == name)
            {
                found = true;
            }
        });
    }
    found
}
