//! `post("/books", store)->refused(bookPage)`: a form that is refused is
//! shown again by a page of the application. The compiler calls the page, as
//! it calls a guard, so the library never holds the function. Host builds
//! only.
use super::*;

/// The page of one leaf.
pub(super) struct Page {
    target: Expr,
    /// The modifier that named it.
    at: Span,
    refusal: usize,
    handled: usize,
    /// The library's form type, which the page takes.
    form: String,
    /// The failure while the library decides: a slot of the leaf.
    failure: usize,
    /// The fields of the handler's body type that a page may show again.
    showable: Vec<String>,
    /// Where a refused form jumps to, with the form on the stack.
    shown: Vec<usize>,
}

impl Compiler<'_, '_> {
    /// `->refused(page)` of a leaf, before its guards compile. A library that
    /// has a modifier of that name keeps it.
    pub(super) fn refused_page(
        &mut self,
        c: &Contract,
        child: &Child,
        handler: Option<&Expr>,
    ) -> Result<Option<Page>> {
        let mut found = child.modifiers.iter().filter(|m| self.shows_again(c, m));
        let Some(modifier) = found.next() else {
            return Ok(None);
        };
        let name = |m: &crate::syntax::Modifier| (m.start, m.start + m.name.len());
        if let Some(second) = found.next() {
            return Err(err(
                "KS_DUPLICATE",
                name(second),
                "A route shows one page for a refused form",
            ));
        }
        let at = name(modifier);
        self.at = at;
        let target = match modifier.args.as_slice() {
            // The editor offers the name of the hook's parameter.
            [arg] if matches!(arg.label.as_deref(), None | Some("page")) => &arg.value,
            [arg] => {
                return Err(err(
                    "KS_LABEL",
                    (arg.start, arg.end),
                    "The page function is the one argument",
                ));
            }
            [] => return Err(err("KS_MISSING", at, "Expected a page function")),
            [_, second, ..] => {
                return Err(err(
                    "KS_ARGUMENT",
                    (second.start, second.end),
                    "refused takes one page function",
                ));
            }
        };
        for hook in ["refusal", PAGE_HOOK] {
            if !self.exported(c.owner, hook) {
                return Err(err(
                    "KS_SIGNATURE",
                    at,
                    &format!("This library shows no form again: it exports no {hook}"),
                ));
            }
        }
        let refusal = self.fixed_hook(c, "refusal", 2)?;
        let handled = self.fixed_hook(c, PAGE_HOOK, 3)?;
        let [asked, answered] = [refusal, handled].map(|id| self.cx.functions[id - 1].1);
        let form = self
            .cx
            .resolve(c.owner, asked.result.as_deref().unwrap_or_default());
        let base = form.trim_end_matches('?').to_owned();
        let hit = self.fixed_hook(c, "handle", 2)?;
        if asked.params[1].ty != "map?"
            || form != format!("{base}?")
            || rule_id(&base).is_none()
            || self.cx.resolve(c.owner, &answered.params[1].ty) != base
            || answered.result != self.cx.functions[hit - 1].1.result
        {
            return Err(err(
                "KS_SIGNATURE",
                at,
                "Expected refusal(self, err: map?): Form? and handleRefused(self, form: Form, page) with the result of handle",
            ));
        }
        // A refused body is what the page answers, so there must be one.
        let body = handler
            .and_then(|handler| self.declared_function(handler))
            .and_then(|(owner, id)| {
                let params = self.cx.functions[id - 1].1.params.iter();
                let mut bodies = params.filter(|p| self.bodied(c, owner, p));
                Some(self.cx.resolve(owner, &bodies.next()?.ty))
            });
        let Some(body) = body else {
            return Err(err(
                "KS_ROUTE_PARAM",
                at,
                "This route reads no body that could be refused",
            ));
        };
        Ok(Some(Page {
            target: target.clone(),
            at,
            refusal,
            handled,
            form: base,
            failure: 0,
            showable: crate::form::showable(&body, &self.cx.program.rules),
            shown: vec![],
        }))
    }

    /// Whether this modifier names the page of a refused form.
    pub(super) fn shows_again(&self, c: &Contract, m: &crate::syntax::Modifier) -> bool {
        m.name == PAGE_MODIFIER
            && !self.exported(c.owner, "modifyRefused")
            && !self.exported(c.owner, "guardRefused")
    }

    /// Reserve the page's slot beside the values that guards bind. The page
    /// reads those, and what the handler bound, instead of asking again.
    pub(super) fn reserve_page(&mut self, page: &mut Page) -> Result<Expr> {
        page.failure = self.slot()?;
        Ok(page.target.clone())
    }

    /// Write into the failure in `slot` what the declaration lets a page show,
    /// whoever made the failure.
    pub(super) fn mark_showable(&mut self, slot: usize, names: &[String]) {
        let key = self.key("showable");
        self.emit(Op::String(key));
        for name in names {
            let key = self.key(name);
            self.emit(Op::String(key));
        }
        self.emit(Op::List(names.len()));
        self.emit(Op::SetPath(slot as u32, 1));
    }

    /// With the block's state and a failure on the stack, ask the library for
    /// the form to show. Without one the caller's own answer follows, with
    /// both on the stack again. The failure is null for an unreadable body.
    pub(super) fn show_again(&mut self, c: &mut Contract, state: usize, two: usize) {
        let Some(page) = &mut c.page else {
            return;
        };
        self.emit(Op::Store(page.failure));
        self.emit(Op::Load(page.failure));
        self.emit(Op::Call(page.refusal as u32, two as u32));
        page.shown.push(self.emit(Op::KeepValue(0)));
        self.emit(Op::Load(state));
        self.emit(Op::Load(page.failure));
    }

    /// A handler that threw `Validation` with the fields it means is refused
    /// like a form that failed its checks. The state and the failure are on
    /// the stack, before and after.
    pub(super) fn thrown_validation(&mut self, c: &mut Contract, s: Selection) {
        let Some(page) = &c.page else {
            return;
        };
        let (slot, names) = (page.failure, page.showable.clone());
        self.emit(Op::Store(slot));
        let [kind, validation, equal, errors, within] =
            ["type", "Validation", "==", "errors", "in"].map(|text| self.key(text));
        self.emit(Op::LocalField(slot as u32, kind as u32, false));
        self.emit(Op::String(validation));
        self.emit(Op::Binary(equal));
        let other = self.emit(Op::BranchFalse(0));
        self.emit(Op::String(errors));
        self.emit(Op::Load(slot));
        self.emit(Op::Binary(within));
        let plain = self.emit(Op::BranchFalse(0));
        self.mark_showable(slot, &names);
        self.emit(Op::Load(slot));
        self.show_again(c, s.slot, s.two);
        self.emit(Op::Pop);
        self.patch(other);
        self.patch(plain);
        self.emit(Op::Load(slot));
    }

    /// Every refused form of the leaf ends here, with the form to show on the
    /// stack: call the page and hand the library its result.
    pub(super) fn page_tail(&mut self, c: &mut Contract, s: Selection) -> Result<()> {
        let Some(page) = c.page.take() else {
            return Ok(());
        };
        let at = span(&page.target);
        for &jump in &page.shown {
            self.patch(jump);
        }
        let outer = self.live;
        self.at = at;
        self.scopes.push(HashMap::new());
        let form = self.declare("#refused", page.form.clone(), false)?;
        self.emit(Op::Store(form));
        let shown = self.slot()?;
        let first = self.live;
        let guard = s.fail.map(|_| self.emit(Op::Guard(0, false)));
        let result = self.refused_call(c, &page, s, first)?;
        self.at = at;
        self.emit(Op::Store(shown));
        if guard.is_some() {
            self.emit(Op::Unguard);
        }
        self.emit(Op::Load(s.slot));
        // A library that answers with its own reply makes one of the markup.
        if let Some(hook) = result {
            self.emit(Op::Load(s.slot));
            self.emit(Op::Load(shown));
            self.emit(Op::Call(hook as u32, s.two as u32));
            self.emit(Op::Store(shown));
        }
        self.emit(Op::Load(form));
        self.emit(Op::Load(shown));
        let three = self.layout(vec![0, 1, 2]);
        self.emit(Op::Call(page.handled as u32, three as u32));
        self.clear_from(outer);
        c.exits.push(self.emit(Op::Jump(0)));
        // A page that fails answers like a handler that fails. It is never
        // called twice for one request.
        if let (Some(guard), Some(fail)) = (guard, s.fail) {
            self.patch(guard);
            self.emit(Op::Store(shown));
            self.emit(Op::Load(s.slot));
            self.emit(Op::Load(shown));
            self.emit(Op::Clear(outer as u32, self.body.slots as u32));
            self.say_answer();
            self.emit(Op::Call(fail as u32, s.two as u32));
            c.exits.push(self.emit(Op::Jump(0)));
        }
        self.pop_scope();
        self.live = outer;
        Ok(())
    }

    /// Call the page and leave what it made. The hook that turns markup into
    /// a reply comes back when the library wants a reply.
    fn refused_call(
        &mut self,
        c: &mut Contract,
        page: &Page,
        s: Selection,
        first: usize,
    ) -> Result<Option<usize>> {
        let at = span(&page.target);
        let Some((owner, id)) = self.declared_function(&page.target) else {
            return Err(err("KS_CALL", at, "Expected a declared page function"));
        };
        self.check_access(owner, id, at)?;
        let params = &self.cx.functions[id - 1].1.params;
        let form = |p: &crate::syntax::Param| self.cx.resolve(owner, &p.ty) == page.form;
        let (forms, rest): (Vec<_>, Vec<_>) = params.iter().cloned().partition(form);
        let [taken] = forms.as_slice() else {
            return Err(err(
                "KS_SIGNATURE",
                at,
                "The page takes the library's form once",
            ));
        };
        let missing = |p: &&crate::syntax::Param| {
            !p.optional
                && p.default.is_none()
                && !self.cx.resolve(owner, &p.ty).ends_with('?')
                && !self.injected(c, owner, p)
        };
        if rest.iter().any(|p| self.bodied(c, owner, p)) {
            return Err(err(
                "KS_ROUTE_PARAM",
                at,
                "The page of a refused form cannot read the request body",
            ));
        }
        if let Some(path) = &c.leaf
            && let Some(p) = rest
                .iter()
                .filter(missing)
                .find(|p| !segments(path).contains(&p.name.as_str()))
        {
            return Err(err(
                "KS_ROUTE_PARAM",
                at,
                &format!("The route has no :{} path segment", p.name),
            ));
        }
        let mut args = vec![Arg {
            label: Some(taken.name.clone()),
            start: at.0,
            end: at.1,
            value: Expr {
                kind: E::Name("#refused".into()),
                start: at.0,
                end: at.1,
            },
        }];
        self.match_segments(c, owner, &rest)?;
        let site = Site {
            hook: "pathParam",
            slot: s.slot,
            loaded: false,
            guarded: s.fail.is_some(),
            one: s.one,
            two: s.two,
            hit: s.hit,
        };
        if !rest.is_empty() {
            self.handler_params(c, &page.target, owner, &rest, &mut args, site, first)?;
        }
        self.at = at;
        let actual = self.call(&page.target, &args)?;
        let wanted = &self.cx.functions[page.handled - 1].1.params[2].ty;
        let wanted = self.cx.resolve(c.owner, wanted);
        let refused = || {
            err(
                "KS_SIGNATURE",
                at,
                "The page returns markup of a view, or what the library answers with",
            )
        };
        let Some(render) = self.view_render(&actual) else {
            // Plain text is never taken for markup.
            return match actual == wanted && wanted != "string" {
                true => Ok(None),
                false => Err(refused()),
            };
        };
        self.renderable(&actual, at)?;
        if actual.ends_with('?') {
            return Err(refused());
        }
        if let Some(render) = render {
            self.emit(Op::Call(render as u32, s.one as u32));
        }
        if wanted == "string" {
            return Ok(None);
        }
        if !self.exported(c.owner, "refusedHtml") {
            return Err(refused());
        }
        let hook = self.fixed_hook(c, "refusedHtml", 2)?;
        let reply = self.cx.functions[hook - 1].1;
        let made = reply.result.as_deref().unwrap_or_default();
        if self.cx.resolve(c.owner, &reply.params[1].ty) != "string"
            || self.cx.resolve(c.owner, made) != wanted
        {
            return Err(err("KS_SIGNATURE", page.at, text!("Invalid block hook")));
        }
        Ok(Some(hook))
    }
}
