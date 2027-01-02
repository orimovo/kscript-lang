//! `post("/users", signup)->asks(budget)`: the `ask` lines of a typed body.
//! They run after the body is read, for each field that passed its own rules,
//! as calls of the application on the model. The library that owns the route
//! learns only whether the budget allowed it. Host builds only.
use super::*;
use crate::{
    compiler::asks::{FREE, Question},
    syntax::Param,
};

/// `->asks(check)` on a leaf and `asks: check` on a group. A guard by its
/// hook, except that nothing calls it before a question is about to be asked.
pub(super) const MODIFIER: &str = "asks";
const HOOK: &str = "guardAsks";

/// A function of the application and the module that names it.
pub(super) type Budget = (Expr, usize);

/// A handler parameter that holds a record of a model.
pub(super) struct Edited {
    model: usize,
    param: String,
    nullable: bool,
}

/// The slots of one body while it is asked about.
#[derive(Clone, Copy)]
pub(super) struct Asked {
    /// What was sent or, once the whole body passed, what it became. And how
    /// it is read: `&`, `%`, `~` or `=` with a mapping.
    pub sent: usize,
    pub how: usize,
    /// The failure so far, or null.
    pub failure: usize,
}

impl Compiler<'_, '_> {
    /// Whether this name is the budget of a library that has one.
    pub(super) fn is_budget(&self, c: &Contract, name: &str) -> bool {
        name == MODIFIER && self.exported(c.owner, HOOK)
    }

    /// The function a budget names: a declared one, never a value.
    pub(super) fn budget(&self, check: &Expr) -> Result<Budget> {
        match self.declared_function(check) {
            Some(_) => Ok((check.clone(), self.module)),
            None => Err(err(
                "KS_ARGUMENT",
                span(check),
                "Name a declared function that returns bool",
            )),
        }
    }

    /// The `->asks(check)` of a child and where it is written.
    pub(super) fn named_budget(
        &self,
        c: &Contract,
        child: &Child,
    ) -> Result<Option<(Budget, Span)>> {
        let mut named = child
            .modifiers
            .iter()
            .filter(|m| self.is_budget(c, &m.name));
        let Some(modifier) = named.next() else {
            return Ok(None);
        };
        let at = |m: &crate::syntax::Modifier| (m.start, m.start + m.name.len());
        if let Some(second) = named.next() {
            return Err(err("KS_DUPLICATE", at(second), "A route has one budget"));
        }
        let check = match modifier.args.as_slice() {
            [] => {
                return Err(err(
                    "KS_MISSING",
                    at(modifier),
                    text!("Expected a function"),
                ));
            }
            [arg] if arg.label.is_none() => &arg.value,
            [arg] => {
                return Err(err(
                    "KS_LABEL",
                    (arg.start, arg.end),
                    "The function is the one argument",
                ));
            }
            [_, second, ..] => {
                return Err(err(
                    "KS_ARGUMENT",
                    (second.start, second.end),
                    "asks takes one function",
                ));
            }
        };
        Ok(Some((self.budget(check)?, at(modifier))))
    }

    /// The budget of a leaf: its own, else the one of the nearest group.
    pub(super) fn leaf_budget(
        &self,
        c: &Contract,
        child: &Child,
        handler: Option<&Expr>,
    ) -> Result<Option<Budget>> {
        let Some((budget, at)) = self.named_budget(c, child)? else {
            return Ok(c.budgets.last().cloned());
        };
        // A budget nothing spends says the route checks what it does not.
        let handler = handler.and_then(|handler| self.declared_function(handler));
        let asks = handler.is_some_and(|(owner, id)| {
            let params = &self.cx.functions[id - 1].1.params;
            params.iter().any(|p| self.asking(c, owner, p))
        });
        if !asks {
            return Err(err(
                "KS_ROUTE_PARAM",
                at,
                "The body of this route has no ask line",
            ));
        }
        Ok(Some(budget))
    }

    /// Whether this parameter is a body with ask lines, however deep.
    fn asking(&self, c: &Contract, owner: usize, p: &Param) -> bool {
        let ty = self.cx.resolve(owner, &p.ty);
        self.bodied(c, owner, p)
            && rule_id(&ty).is_some_and(|id| {
                self.cx.asks_inside(id) || self.cx.questions(id).is_ok_and(|all| !all.is_empty())
            })
    }

    /// What the body `ty` asks. The route must be able to ask it.
    pub(super) fn body_questions(&self, c: &Contract, ty: &str) -> Result<Vec<Question>> {
        let Some(id) = rule_id(ty) else {
            return Ok(vec![]);
        };
        if self.cx.asks_inside(id) {
            return Err(err(
                "KS_TYPE",
                self.at,
                "Only the body itself asks. Move the ask lines of the struct inside it to the body",
            ));
        }
        let questions = self.cx.questions(id)?;
        if questions.is_empty() {
            return Ok(questions);
        }
        if !self.exported(c.owner, HOOK) {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                "This library runs no ask line: it exports no guardAsks",
            ));
        }
        if c.budget.is_none() {
            let mut error = err(
                "KS_MISSING",
                self.at,
                "Guests can trigger the ask lines of this body. Name who may ask how often: ->asks(budget)",
            );
            error["expected"] = "->asks(budget)".into();
            return Err(error);
        }
        Ok(questions)
    }

    /// The parameters of a handler in the order they are read. A body that
    /// asks comes last, so the record being edited is known before it.
    pub(super) fn ask_last(
        &self,
        c: &mut Contract,
        owner: usize,
        params: &[Param],
        path_only: bool,
    ) -> Result<Vec<Param>> {
        c.edited.clear();
        let mut params = params.to_vec();
        let Some(body) = params.iter().position(|p| self.asking(c, owner, p)) else {
            return Ok(params);
        };
        let ty = self.cx.resolve(owner, &params[body].ty);
        let questions = self.body_questions(c, ty.trim_end_matches('?'))?;
        for p in &params {
            let ty = self.cx.resolve(owner, &p.ty);
            let base = ty.trim_end_matches('?');
            let Some(model) = rule_id(base)
                .filter(|&id| questions.iter().any(|q| q.model == id && q.word == FREE))
            else {
                continue;
            };
            if c.edited.iter().any(|e| e.model == model) {
                return Err(err(
                    "KS_ROUTE_PARAM",
                    self.at,
                    "Two parameters hold a record of this model. Which one is being edited?",
                ));
            }
            // The query is the client's, and must not say which record an ask
            // leaves out.
            let named = c
                .leaf
                .as_ref()
                .map_or(path_only, |path| segments(path).contains(&p.name.as_str()));
            if !named && !self.provided(base) {
                return Err(err(
                    "KS_ROUTE_PARAM",
                    self.at,
                    &format!("The route has no :{} path segment", p.name),
                ));
            }
            c.edited.push(Edited {
                model,
                param: p.name.clone(),
                nullable: ty.ends_with('?') || p.optional && p.default.is_none(),
            });
        }
        let body = params.remove(body);
        params.push(body);
        Ok(params)
    }

    /// With `[sent, how, failure]` in their slots, ask every question whose
    /// field passed and write the failure that everything together makes.
    pub(super) fn ask_body(
        &mut self,
        c: &mut Contract,
        ty: &str,
        questions: &[Question],
        asked: Asked,
        s: Site,
        first: usize,
    ) -> Result<()> {
        let at = self.at;
        // Whoever may not call the handler asks nothing.
        self.deferred_policy(c, at)?;
        c.deferred = None;
        self.scopes.push(HashMap::new());
        // A path that does not fit asks nothing, also when no parameter reads
        // the segment. The budget may read it, but is not always called.
        let nobody = Expr {
            kind: E::Null,
            start: at.0,
            end: at.1,
        };
        let site = Site {
            hook: "pathParam",
            ..s
        };
        self.check_segments(c, &nobody, site, first)?;
        c.unchecked.clear();
        let plan = self.declare("#asks", "list".into(), false)?;
        for slot in [asked.sent, asked.how, asked.failure] {
            self.emit(Op::Load(slot));
        }
        self.emit(Op::List(3));
        let fields: Vec<&str> = questions.iter().map(|q| q.field.as_str()).collect();
        self.ask_step(&format!("?{ty} {}", fields.join(" ")));
        self.emit(Op::Store(plan));
        self.emit(Op::Clear(asked.sent as u32, (asked.sent + 1) as u32));
        self.ask_item(plan, 0);
        self.emit(Op::Store(asked.failure));
        self.ask_item(plan, 1);
        let nothing = self.emit(Op::BranchFalse(0));

        self.spend(c, s, first)?;
        self.at = at;
        let over = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(asked.failure));
        for (i, question) in questions.iter().enumerate() {
            self.ask_item(plan, i + 2);
            let ask = self.emit(Op::KeepValue(0));
            self.emit(Op::Bool(true));
            let next = self.emit(Op::Jump(0));
            self.patch(ask);
            self.ask_model(c, question)?;
            self.at = at;
            self.patch(next);
        }
        self.emit(Op::Load(asked.how));
        self.emit(Op::List(questions.len() + 2));
        let words = questions.iter().map(|q| format!("{}:{}", q.field, q.word));
        let words: Vec<String> = words.collect();
        self.ask_step(&format!("!{ty} {}", words.join(" ")));
        self.emit(Op::Store(asked.failure));
        let told = self.emit(Op::Jump(0));

        // Over the budget nothing is asked. What is known to be wrong is
        // still said, and only a body that would have passed is held back.
        self.patch(over);
        self.emit(Op::Load(asked.failure));
        let known = self.emit(Op::KeepValue(0));
        let hook = self.guard_hook(c, HOOK)?;
        self.emit(Op::Pop);
        self.emit(Op::Load(s.slot));
        self.emit(Op::Bool(false));
        self.emit(Op::Call(hook as u32, s.two as u32));
        self.emit(Op::Store(s.slot));
        self.emit(Op::Load(s.slot));
        self.emit(Op::Null);
        self.ask_step("!");
        self.patch(known);
        self.emit(Op::Store(asked.failure));
        self.patch(told);
        self.patch(nothing);
        self.pop_scope();
        Ok(())
    }

    fn ask_step(&mut self, step: &str) {
        let key = self.key(step);
        let pc = self.emit(Op::Boundary(key));
        self.spans[pc] = self.at;
    }

    fn ask_item(&mut self, plan: usize, at: usize) {
        self.emit(Op::Load(plan));
        self.emit(Op::Int(at as i64));
        self.emit(Op::Index);
    }

    /// Call the budget and leave its answer. It takes what a guard takes.
    fn spend(&mut self, c: &mut Contract, s: Site, first: usize) -> Result<()> {
        let (check, module) = c.budget.clone().unwrap();
        let outer = std::mem::replace(&mut self.module, module);
        let at = span(&check);
        self.at = at;
        self.scopes.push(HashMap::new());
        if let Some((owner, id)) = self.declared_function(&check) {
            self.check_access(owner, id, at)?;
            let lead = self.ctx_skip(c);
            let params = &self.cx.functions[id - 1].1.params;
            let params = params.get(lead..).unwrap_or_default();
            if params.iter().any(|p| self.bodied(c, owner, p)) {
                return Err(err(
                    "KS_ROUTE_PARAM",
                    at,
                    "A budget cannot read the request body",
                ));
            }
            let missing = |p: &&Param| {
                !p.optional
                    && p.default.is_none()
                    && !self.cx.resolve(owner, &p.ty).ends_with('?')
                    && !self.injected(c, owner, p)
            };
            if let Some(path) = &c.leaf
                && let Some(p) = params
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
            self.match_segments(c, owner, params)?;
        }
        let site = Site {
            hook: "pathParam",
            ..s
        };
        self.decision(c, &check, site, first)?;
        self.pop_scope();
        self.module = outer;
        Ok(())
    }

    /// With the values to ask about on the stack, leave what the model's
    /// library answers. The line resolves where it was written, so a local of
    /// the route never stands in for the model.
    fn ask_model(&mut self, c: &Contract, question: &Question) -> Result<()> {
        let at = self.at;
        let node = |kind| Expr {
            kind,
            start: at.0,
            end: at.1,
        };
        let arg = |label: &str, value| Arg {
            label: Some(label.into()),
            start: at.0,
            end: at.1,
            value,
        };
        let edited = c
            .edited
            .iter()
            .find(|e| question.word == FREE && e.model == question.model);
        let mut scope = HashMap::new();
        let mut except = node(E::Null);
        let holder = self.cx.owner_of(question.model);
        let record = self.cx.declarations[question.model];
        if let Some(edited) = edited {
            let key = super::exposure::key_field(&self.cx.modules[holder], record);
            let key = key.ok_or_else(|| err("KS_TYPE", at, text!("This model has no key")))?;
            let hidden = format!("#{}", edited.param);
            scope.insert(hidden.clone(), self.find(&hidden)?);
            let of = Box::new(node(E::Name(hidden)));
            except = node(E::Property(of, key.into(), edited.nullable, at.0));
        }
        let scopes = std::mem::replace(&mut self.scopes, vec![scope]);
        let module = std::mem::replace(&mut self.module, question.module);
        let live = self.live;
        let values = self.declare("#values", "list".into(), false)?;
        self.emit(Op::Store(values));
        let name = record.name.clone();
        let model = match holder == question.module {
            true => node(E::Name(name)),
            false => {
                let mut imports = self.cx.modules[question.module].imports.iter();
                let alias = imports.find(|(_, module)| **module == holder);
                let (alias, _) =
                    alias.ok_or_else(|| err("KS_TYPE", at, "Import the file of this model"))?;
                let alias = Box::new(node(E::Name(alias.clone())));
                let factory = node(E::Property(alias, name, false, at.0));
                node(E::Call(Box::new(factory), vec![]))
            }
        };
        let kind = self.expr(&model)?;
        self.at = at;
        self.receiver_model = self.model.take();
        let hook = self.scoped_export(question.library, &question.hook, at)?;
        let column = match &question.column {
            Some(column) => node(E::Str(column.clone())),
            None => node(E::Null),
        };
        let args = [
            arg("column", column),
            arg("values", node(E::Name("#values".into()))),
            arg("except", except),
        ];
        self.bind_call(question.library, hook, &args, Some((&kind, &model)))?;
        self.module = module;
        self.scopes = scopes;
        self.clear_from(live);
        self.live = live;
        Ok(())
    }
}
