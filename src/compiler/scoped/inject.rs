//! F22: the compiler supplies each handler or guard parameter by its kind.
//! The raw request, a provider type from an imported library and a validated
//! body come from block hooks and an application call, never from a function
//! value the library holds. Host builds only.
use super::{asks::Asked, reads::LIST_INPUT, *};
use crate::compiler::records::View;

/// How many files a field for several has room for.
const FILES: i64 = 16;

impl Context<'_> {
    /// The most bytes of a file that this type takes, when it is the upload of
    /// the HTTP library or composes it.
    pub(in crate::compiler) fn largest_file(&self, kind: &str) -> Option<i64> {
        let id = rule_id(kind)?;
        let gid = self.base_of(id);
        let upload = |t: &usize| {
            self.declarations[*t].name == "Upload" && self.modules[self.owner_of(*t)].http_adapter()
        };
        if self.program.rules[id].base != "map"
            || !self.contributors(gid, (0, 0)).ok()?.iter().any(upload)
        {
            return None;
        }
        let checks = &self.program.rules[id].checks;
        let lines = checks.split(|term| term == ";").filter_map(|line| {
            // A message of its own is no term of the test.
            let own = usize::from(line.first().is_some_and(|term| term.starts_with('$')));
            let [field, most, op] = &line[own..] else {
                return None;
            };
            let most: i64 = most.strip_prefix('#')?.parse().ok()?;
            match (field.as_str(), op.as_str()) {
                (".size", "<=") => Some(most),
                (".size", "<") => Some(most - 1),
                _ => None,
            }
        });
        Some(
            lines
                .min()
                .unwrap_or(crate::values::MAX_BYTES as i64)
                .max(0),
        )
    }
}
use crate::syntax::Param;

/// Result hooks by the exact type each one takes.
type TypedHooks = Vec<(String, usize)>;

impl Compiler<'_, '_> {
    /// The module that declares `ty` and exports `provide(request): ty?`.
    /// The type is matched by declaration, never by its spelling, so a local
    /// interface of the same name never reaches a library's provider.
    pub(super) fn provider(&self, ty: &str) -> Option<usize> {
        let id = rule_id(ty)?;
        let decl = self.cx.declarations.get(id)?;
        let module = (0..self.cx.type_ids.len())
            .find(|&m| self.cx.type_ids[m].get(decl.name.as_str()) == Some(&id))?;
        let f = self.cx.functions[*self.cx.names[module].get("provide")? - 1].1;
        (f.export
            && f.params.len() == 1
            && self.cx.resolve(module, f.result.as_deref()?) == format!("#{id}?"))
        .then_some(module)
    }

    pub(super) fn provided(&self, ty: &str) -> bool {
        self.provider(ty).is_some()
    }

    /// The hook that answers a handler by its declared result: an exact
    /// `handleX(self, value: T)`, else `handleJson` for data. Text and a
    /// result of `handle`'s own type keep their older hooks.
    pub(super) fn named_result(
        &self,
        c: &Contract,
        actual: &str,
        value: &str,
        text: bool,
    ) -> Result<Option<usize>> {
        let (named, json) = self.result_hooks(c)?;
        if let Some(&(_, id)) = named.iter().find(|(ty, _)| ty == actual) {
            return Ok(Some(id));
        }
        Ok(json.filter(|_| !text && actual != value))
    }

    /// Each `handleX(self, value: T)` with its type, and `handleJson`.
    pub(super) fn result_hooks(&self, c: &Contract) -> Result<(TypedHooks, Option<usize>)> {
        let hit = self.cx.names[c.owner].get("handle").copied();
        let mut names: Vec<&str> = self.cx.names[c.owner]
            .keys()
            .copied()
            .filter(|k| {
                k.strip_prefix("handle")
                    .is_some_and(|r| r.starts_with(|ch: char| ch.is_ascii_uppercase()))
                    && *k != "handleText"
                    && *k != "handleHtml"
            })
            .collect();
        maps::sort(&mut names);
        let (mut named, mut json) = (vec![], None);
        for name in names {
            let id = self.cx.names[c.owner][name];
            let f = self.cx.functions[id - 1].1;
            if !f.export || !receiver_hook(c.block, f) || f.params.len() != 2 {
                continue;
            }
            if hit.is_some_and(|h| self.cx.functions[h - 1].1.result != f.result) {
                return Err(err(
                    "KS_SIGNATURE",
                    self.at,
                    text!("A result hook must return the type of handle"),
                ));
            }
            if name == "handleJson" {
                json = Some(id);
            } else {
                named.push((self.cx.resolve(c.owner, &f.params[1].ty), id));
            }
        }
        Ok((named, json))
    }

    /// Whether a parameter is supplied by kind rather than named in the path.
    pub(super) fn injected(&self, c: &Contract, owner: usize, p: &Param) -> bool {
        let ty = self.cx.resolve(owner, &p.ty);
        let base = ty.trim_end_matches('?');
        let Some(id) = rule_id(base) else {
            return self.listed(c, &ty);
        };
        let rule = &self.cx.program.rules[id];
        self.cx.type_ids[c.owner].get("Context") == Some(&id)
            || self.provided(base)
            || self.exported(c.owner, "request")
                && self.cx.functions[self.cx.names[c.owner]["request"] - 1]
                    .1
                    .result
                    .as_deref()
                    .is_some_and(|r| self.cx.resolve(c.owner, r) == base)
            || matches!(rule.base, "map" | UNION)
                && !rule.fields.is_empty()
                && self.record_model(id).is_none()
                && self.exported(c.owner, "input")
    }

    /// Whether `inject` would fill the parameter from the request body.
    pub(super) fn bodied(&self, c: &Contract, owner: usize, p: &Param) -> bool {
        let ty = self.cx.resolve(owner, &p.ty);
        let base = ty.trim_end_matches('?');
        let Some(id) = rule_id(base) else {
            return self.listed(c, &ty);
        };
        let rule = &self.cx.program.rules[id];
        let request = self.cx.names[c.owner].get("request").is_some_and(|&f| {
            self.cx.functions[f - 1]
                .1
                .result
                .as_deref()
                .is_some_and(|r| self.cx.resolve(c.owner, r) == base)
        });
        !request
            && !self.provided(base)
            && self.cx.type_ids[c.owner].get("Context") != Some(&id)
            && matches!(rule.base, "map" | UNION)
            && !rule.fields.is_empty()
            && self.record_model(id).is_none()
            && self.exported(c.owner, "input")
    }

    /// The most bytes that the files of one posted value of this type hold.
    pub(in crate::compiler) fn files_of(&self, ty: &str) -> Option<i64> {
        let rules = &self.cx.program.rules;
        let of = |kind: &str| rule_id(kind).map(|id| &rules[id]);
        let body = of(ty)?;
        // A union takes one of its types, so the largest of them counts.
        let types: Vec<_> = match body.base {
            UNION => body.fields.values().filter_map(|kind| of(kind)).collect(),
            _ => vec![body],
        };
        let most = types.into_iter().filter_map(|ty| {
            let files = ty.fields.values().filter_map(|kind| {
                let kind = kind.trim_end_matches('?');
                let many = kind.strip_suffix("[]").map(|k| k.trim_end_matches('?'));
                let largest = self.cx.largest_file(many.unwrap_or(kind))?;
                Some(largest.saturating_mul(if many.is_some() { FILES } else { 1 }))
            });
            files.reduce(i64::saturating_add)
        });
        Some(most.max()?.min(crate::bodies::LARGEST as i64))
    }

    /// The hooks of a route whose handler takes files, before it is chosen and
    /// before its body is read, and the most bytes that those files may hold:
    /// the `rule size` lines of their types, or one value for a type without any.
    pub(super) fn expected_files(
        &self,
        c: &Contract,
        target: &Expr,
    ) -> Result<Option<(usize, usize, i64)>> {
        if !self.exported(c.owner, "expectFiles") || !self.exported(c.owner, "takeFiles") {
            return Ok(None);
        }
        let Some((owner, id)) = self.declared_function(target) else {
            return Ok(None);
        };
        let params = &self.cx.functions[id - 1].1.params;
        let Some(body) = params.iter().find(|p| self.bodied(c, owner, p)) else {
            return Ok(None);
        };
        let Some(most) = self.files_of(&self.cx.resolve(owner, &body.ty)) else {
            return Ok(None);
        };
        let expect = self.fixed_hook(c, "expectFiles", 2)?;
        let take = self.fixed_hook(c, "takeFiles", 1)?;
        let f = self.cx.functions[expect - 1].1;
        if !scope_hook(c.block, f)
            || !scope_hook(c.block, self.cx.functions[take - 1].1)
            || f.params[1].ty != "int"
        {
            return Err(err("KS_SIGNATURE", self.at, text!("Invalid block hook")));
        }
        Ok(Some((expect, take, most)))
    }

    fn reject_tail(
        &mut self,
        c: &mut Contract,
        s: Site,
        first: usize,
        hook: usize,
        name: &str,
        page: bool,
    ) -> Result<()> {
        self.deferred_policy(c, self.at)?;
        if s.guarded {
            self.emit(Op::Unguard);
        }
        if !s.loaded {
            self.emit(Op::Load(s.slot));
        }
        self.clear_from(first);
        if page && c.page.is_some() {
            self.emit(Op::Null);
            self.show_again(c, s.slot, s.two);
            self.emit(Op::Pop);
        }
        let key = self.key(name);
        self.emit(Op::String(key));
        self.emit(Op::Call(hook as u32, s.two as u32));
        c.exits.push(self.emit(Op::Jump(0)));
        Ok(())
    }

    fn hidden(&self, p: &Param) -> Arg {
        let at = self.at;
        Arg {
            label: Some(p.name.clone()),
            start: at.0,
            end: at.1,
            value: Expr {
                kind: E::Name(format!("#{}", p.name)),
                start: at.0,
                end: at.1,
            },
        }
    }

    /// Supply one parameter that is not text. `false` leaves it to the text
    /// and model rules.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(super) fn inject(
        &mut self,
        c: &mut Contract,
        owner: usize,
        p: &Param,
        args: &mut Vec<Arg>,
        s: Site,
        first: usize,
    ) -> Result<bool> {
        let ty = self.cx.resolve(owner, &p.ty);
        let base = ty.trim_end_matches('?');
        let Some(id) = rule_id(base) else {
            let listed = self.listed(c, &ty);
            if listed {
                self.body(c, p, &ty, args, s, first)?;
            }
            return Ok(listed);
        };
        // The older `ctx: routes.Context` shape.
        if self.cx.type_ids[c.owner].get("Context") == Some(&id) {
            // Cover `ctx: routes.Context` whole, so the fix replaces it.
            let end = self.cx.modules[owner]
                .source
                .get(p.end..)
                .and_then(|rest| Some(p.end + rest[..rest.find([',', ')'])?].trim_end().len()))
                .unwrap_or(p.end);
            let mut e = err(
                "KS_RENAMED",
                (p.start, end),
                "A handler no longer takes a context: ask for request: http.Request, or for the values themselves",
            );
            e["fix"] = "request: http.Request".into();
            return Err(e);
        }
        let hidden = format!("#{}", p.name);
        // The raw request.
        if self.exported(c.owner, "request") {
            let hook = self.fixed_hook(c, "request", 1)?;
            let request = self.cx.resolve(
                c.owner,
                self.cx.functions[hook - 1].1.result.as_deref().unwrap(),
            );
            if base == request {
                self.emit(Op::Load(s.slot));
                self.emit(Op::Call(hook as u32, s.one as u32));
                let slot = self.declare(&hidden, ty, false)?;
                self.emit(Op::Store(slot));
                c.requests.push(slot);
                args.push(self.hidden(p));
                return Ok(true);
            }
        }
        if let Some(module) = self.provider(base) {
            self.provide(c, owner, p, module, args, s, first)?;
            return Ok(true);
        }
        let rule = &self.cx.program.rules[id];
        if matches!(rule.base, "map" | UNION)
            && !rule.fields.is_empty()
            && self.record_model(id).is_none()
            && self.exported(c.owner, "input")
        {
            self.body(c, p, &ty, args, s, first)?;
            return Ok(true);
        }
        Ok(false)
    }

    #[allow(clippy::too_many_arguments)]
    fn provide(
        &mut self,
        c: &mut Contract,
        owner: usize,
        p: &Param,
        module: usize,
        args: &mut Vec<Arg>,
        s: Site,
        first: usize,
    ) -> Result<()> {
        let ty = self.cx.resolve(owner, &p.ty);
        let base = ty.trim_end_matches('?').to_owned();
        let at = self.at;
        let node = |kind| Expr {
            kind,
            start: at.0,
            end: at.1,
        };
        // The routes module must import the provider's library itself.
        let alias = self.cx.modules[self.module]
            .imports
            .iter()
            .find(|(_, o)| **o == module)
            .map(|(a, _)| a.clone())
            .ok_or_else(|| err("KS_TYPE", at, "Import the library that provides this type"))?;
        let request = self.fixed_hook(c, "request", 1)?;
        let unauthorized = if self.exported(c.owner, "unauthorized") {
            "unauthorized"
        } else {
            "reject"
        };
        let denied = self.fixed_hook(c, unauthorized, 2)?;
        if self.cx.functions[denied - 1].1.result != self.cx.functions[s.hit - 1].1.result {
            return Err(err("KS_SIGNATURE", at, text!("Invalid block hook")));
        }
        let shared = c
            .shared
            .iter()
            .find(|(n, r, _)| n == &p.name && r == &base)
            .map(|s| s.2);
        let reuse = shared.map(|sh| {
            self.emit(Op::Load(sh));
            self.emit(Op::KeepValue(0))
        });
        let nullable = ty.ends_with('?') || p.optional && p.default.is_none();
        let hidden = format!("#{}", p.name);
        let slot = self.declare(&hidden, ty.clone(), false)?;
        let source = format!("#{}:request", p.name);
        let rq = self.declare(
            &source,
            self.cx.resolve(
                c.owner,
                self.cx.functions[request - 1].1.result.as_deref().unwrap(),
            ),
            false,
        )?;
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(request as u32, s.one as u32));
        self.emit(Op::Store(rq));
        let call = node(E::Call(
            Box::new(node(E::Property(
                Box::new(node(E::Name(alias))),
                "provide".into(),
                false,
                at.0,
            ))),
            vec![Arg {
                label: None,
                start: at.0,
                end: at.1,
                value: node(E::Name(source)),
            }],
        ));
        self.expr(&call)?;
        self.at = at;
        let present = self.emit(Op::KeepValue(0));
        if nullable {
            self.emit(Op::Null);
        } else {
            self.reject_tail(c, s, first, denied, &p.name, false)?;
        }
        self.patch(present);
        if let Some(reuse) = reuse {
            self.patch(reuse);
        }
        self.emit(Op::Store(slot));
        if let Some(sh) = shared {
            self.emit(Op::Load(slot));
            self.emit(Op::Store(sh));
        }
        args.push(self.hidden(p));
        Ok(())
    }

    /// Reads a form with files. By now the guards of the route, the parameters
    /// that say who asks and the handler's own policies have let it in. One
    /// that is refused leaves the handler as if the route did not match.
    fn take_form(&mut self, c: &mut Contract, s: Site, first: usize) -> Result<()> {
        let (Some(take), Some(selection)) = (c.take, c.selection) else {
            return Ok(());
        };
        self.deferred_policy(c, self.at)?;
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(take as u32, s.one as u32));
        self.emit(Op::Store(s.slot));
        // The state that waits for the result is the one before the form.
        self.emit(Op::Pop);
        self.emit(Op::Load(s.slot));
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(selection.test as u32, s.one as u32));
        let refused = self.emit(Op::BranchFalse(0));
        let taken = self.emit(Op::Jump(0));
        self.patch(refused);
        if s.guarded {
            self.emit(Op::Unguard);
        }
        self.emit(Op::Pop);
        self.clear_from(first);
        c.refused.push(self.emit(Op::Jump(0)));
        self.patch(taken);
        // A handler that also takes the raw request sees the form in it.
        for slot in std::mem::take(&mut c.requests) {
            let request = self.fixed_hook(c, "request", 1)?;
            self.emit(Op::Load(s.slot));
            self.emit(Op::Call(request as u32, s.one as u32));
            self.emit(Op::Store(slot));
        }
        Ok(())
    }

    /// `form(self): map?`: the fields of a posted form, or null for another
    /// kind of body. A child of the block may have that name too, and so may a
    /// function of the library that takes more than the block.
    pub(super) fn form_hook(&self, c: &Contract) -> Result<Option<usize>> {
        let named = self.cx.names[c.owner].get("form").copied();
        let hook = named.filter(|&id| form_receiver(c.block, self.cx.functions[id - 1].1));
        let Some(id) = hook else {
            return Ok(None);
        };
        self.fixed_hook(c, "form", 1)?;
        match self.cx.functions[id - 1].1.result.as_deref() {
            Some("map?") => Ok(Some(id)),
            _ => Err(err("KS_SIGNATURE", self.at, "Expected form(self): map?")),
        }
    }

    /// A validated request body. Absent or undecodable input rejects. A value
    /// that fails the declared type reaches `invalid`, which reports the
    /// path and expected type only.
    fn body(
        &mut self,
        c: &mut Contract,
        p: &Param,
        ty: &str,
        args: &mut Vec<Arg>,
        s: Site,
        first: usize,
    ) -> Result<()> {
        let at = self.at;
        if !s.loaded {
            return Err(err(
                "KS_ROUTE_PARAM",
                at,
                "A guard cannot read the request body",
            ));
        }
        // A body interface that shares a name with an imported provider's
        // type is almost certainly a missing qualifier, and would let the
        // request choose the identity. Refuse it.
        let listed = self.listed(c, ty);
        if let Some(id) = rule_id(ty.trim_end_matches('?').trim_end_matches("[]"))
            && let Some(decl) = self.cx.declarations.get(id)
        {
            let shadows = self.cx.modules[self.module].imports.values().any(|&m| {
                self.cx.names[m].get("provide").is_some_and(|&f| {
                    let f = self.cx.functions[f - 1].1;
                    f.export
                        && f.result.as_deref().is_some_and(|r| {
                            rule_id(&self.cx.resolve(m, r))
                                .and_then(|pid| self.cx.declarations.get(pid))
                                .is_some_and(|d| d.name == decl.name)
                        })
                })
            });
            if shadows {
                return Err(err(
                    "KS_TYPE",
                    at,
                    "A request body type shares the name of an imported provider's type: qualify the provider type",
                ));
            }
        }
        if self
            .scopes
            .iter()
            .any(|scope| scope.keys().any(|k| k.starts_with("#body:")))
        {
            return Err(err(
                "KS_ROUTE_PARAM",
                at,
                "A handler binds at most one request body",
            ));
        }
        let (hook, sent, missing) = match listed {
            true => (LIST_INPUT, "list?", "body[]"),
            false => ("input", "map?", "body"),
        };
        let input = self.fixed_hook(c, hook, 1)?;
        let reject = self.fixed_hook(c, "reject", 2)?;
        let invalid = self.fixed_hook(c, "invalid", 2)?;
        let result = &self.cx.functions[s.hit - 1].1.result;
        if self.cx.resolve(
            c.owner,
            self.cx.functions[input - 1].1.result.as_deref().unwrap(),
        ) != sent
            || &self.cx.functions[reject - 1].1.result != result
            || &self.cx.functions[invalid - 1].1.result != result
            || self.cx.functions[invalid - 1].1.params[1].ty != "map"
        {
            return Err(err("KS_SIGNATURE", at, text!("Invalid block hook")));
        }
        // A library with this hook tells a form from JSON. A form is read by
        // the declared types, and JSON as strictly as any other data.
        let form = self.form_hook(c)?.filter(|_| !listed);
        let base = ty.trim_end_matches('?');
        let hidden = format!("#{}", p.name);
        let slot = self.declare(&hidden, base.to_owned(), false)?;
        let errslot = self.declare(&format!("#body:{}", p.name), "map".into(), false)?;
        self.cx.decodable(base, at)?;
        let questions = self.body_questions(c, base)?;
        let asked = match questions.is_empty() {
            true => None,
            false => Some(Asked {
                sent: self.slot()?,
                how: self.slot()?,
                failure: errslot,
            }),
        };
        self.take_form(c, s, first)?;
        let guard = self.emit(Op::Guard(0, false));
        let filled = form.map(|form| {
            self.emit(Op::Load(s.slot));
            self.emit(Op::Call(form as u32, s.one as u32));
            self.emit(Op::KeepValue(0))
        });
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(input as u32, s.one as u32));
        let have = self.emit(Op::KeepValue(0));
        self.emit(Op::Unguard);
        self.reject_tail(c, s, first, reject, missing, true)?;
        self.patch(have);
        // `&` reads a form and `%` is strict. `~` converts the text of either
        // for a library that cannot tell them apart.
        // A mapping's rule names the struct, and says how alone.
        let mapped = c.reads.as_ref().map(|id| format!("={id}"));
        let read = |this: &mut Self, how: char| {
            let mapped = mapped.as_deref().filter(|_| how == '%');
            if let Some(asked) = asked {
                let key = this.key(mapped.unwrap_or(&how.to_string()));
                this.emit(Op::Store(asked.sent));
                this.emit(Op::String(key));
                this.emit(Op::Store(asked.how));
                this.emit(Op::Load(asked.sent));
            }
            let key = this.key(mapped.unwrap_or(&format!("{how}{base}")));
            let boundary = this.emit(Op::Boundary(key));
            this.spans[boundary] = at;
        };
        match filled {
            None if listed => read(self, '%'),
            None => {
                self.fill_body(base, false)?;
                read(self, '~');
            }
            Some(filled) => {
                // A mapping names what was sent, which is not the fields.
                if c.reads.is_none() {
                    self.fill_body(base, false)?;
                }
                read(self, '%');
                let strict = self.emit(Op::Jump(0));
                self.patch(filled);
                self.fill_body(base, true)?;
                read(self, '&');
                self.patch(strict);
            }
        }
        self.emit(Op::Unguard);
        let mut ok = match asked {
            None => self.emit(Op::Jump(0)),
            Some(asked) => {
                self.emit(Op::Store(slot));
                self.emit(Op::Load(slot));
                self.emit(Op::Store(asked.sent));
                self.emit(Op::Null);
                self.emit(Op::Jump(0))
            }
        };
        self.patch(guard);
        if let Some(asked) = asked {
            self.patch(ok);
            self.emit(Op::Store(errslot));
            self.ask_body(c, base, &questions, asked, s, first)?;
            self.emit(Op::Load(errslot));
            let refused = self.emit(Op::KeepValue(0));
            ok = self.emit(Op::Jump(0));
            self.patch(refused);
        }
        self.emit(Op::Store(errslot));
        if form.is_some() || listed || c.page.is_some() {
            let names = crate::form::showable(base, &self.cx.program.rules);
            self.mark_showable(errslot, &names);
        }
        self.deferred_policy(c, at)?;
        if s.guarded {
            self.emit(Op::Unguard);
        }
        self.emit(Op::Load(errslot));
        self.clear_from(first);
        self.show_again(c, s.slot, s.two);
        self.emit(Op::Call(invalid as u32, s.two as u32));
        c.exits.push(self.emit(Op::Jump(0)));
        self.patch(ok);
        if asked.is_none() {
            self.emit(Op::Store(slot));
        }
        args.push(self.hidden(p));
        Ok(())
    }

    /// A field the client left out takes its default, as in a typed literal.
    /// A browser sends nothing for a box without a tick or a list without a
    /// choice, so in a `form` those keep their meaning. The map on the stack
    /// stays there.
    fn fill_body(&mut self, base: &str, form: bool) -> Result<()> {
        let Some(id) = rule_id(base) else {
            return Ok(());
        };
        // A partial record holds what was sent and nothing else.
        let partial = |&(_, view, copy): &(usize, View, usize)| {
            copy == id && matches!(view, View::Some | View::Named)
        };
        if self.cx.views.iter().any(partial) {
            return Ok(());
        }
        let filled = self.cx.filled(self.cx.base_of(id));
        let mut defaults = self.left_out(id, &HashSet::new(), false, false);
        let rules = &self.cx.program.rules;
        defaults.retain(|(name, ..)| {
            !(filled.contains(name)
                || form && crate::form::by_absence(&rules[id].fields[*name], rules))
        });
        if defaults.is_empty() {
            return Ok(());
        }
        let [has, set] = ["has", "set"].map(|name| self.key(name));
        let sent = self.slot()?;
        self.emit(Op::Store(sent));
        for (name, from, default) in defaults {
            let kind = self.cx.program.rules[id].fields[name].clone();
            let key = self.key(name);
            self.emit(Op::Load(sent));
            self.emit(Op::String(key));
            self.emit(Op::Method(has as u32, 1));
            let absent = self.emit(Op::BranchFalse(0));
            let given = self.emit(Op::Jump(0));
            self.patch(absent);
            self.emit(Op::Load(sent));
            self.emit(Op::String(key));
            self.default_argument(from, &kind, default)?;
            self.emit(Op::Method(set as u32, 2));
            self.emit(Op::Store(sent));
            self.patch(given);
        }
        self.emit(Op::Load(sent));
        Ok(())
    }
}
