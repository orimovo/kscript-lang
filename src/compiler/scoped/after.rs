//! `after: stamp` and `->after(stamp)`: functions of the application see the
//! answer before it is sent and return the one to send. `to: signIn` beside
//! `use:` names a route by its function. The compiler calls and looks up, so
//! the library holds no function. Host builds only.
use super::*;
use crate::syntax::APP_MODULE;

pub(super) const AFTER: &str = "after";
const SEND: &str = "send";
const SETTLED: &str = "settled";
const SHAPE: &str = "Write fn stamp(request: http.Request, answer: web.Response): web.Response => answer->withHeader(\"X-Served-By\", \"books\")";

/// The functions of one `after`, in the order they run, and their module.
pub(super) type After = (Vec<Expr>, usize);

/// A route that `to:` looks for.
struct Wanted {
    function: (usize, usize),
    /// Where the guard stands that sends there, and in which module.
    guard: (usize, usize),
    /// Look for a `post` of this path instead: the page there holds a form.
    form: Option<String>,
}

/// Where that route is, and whether the same guard covers it.
struct Found {
    path: Option<String>,
    inside: bool,
}

impl Compiler<'_, '_> {
    /// Whether this label or modifier is the `after` of a library that sends
    /// answers in one place.
    pub(super) fn is_after(&self, owner: usize, name: &str) -> bool {
        name == AFTER && self.exported(owner, SEND)
    }

    pub(super) fn after(&self, value: &Expr) -> After {
        let all = match &value.kind {
            E::List(items) => items.clone(),
            _ => vec![value.clone()],
        };
        (all, self.module)
    }

    /// The `->after(..)` modifiers of a leaf, first to last.
    pub(super) fn leaf_after(&self, c: &Contract, child: &Child) -> Result<Vec<After>> {
        let mut found = vec![];
        for m in &child.modifiers {
            if !self.is_after(c.owner, &m.name) {
                continue;
            }
            let at = (m.start, m.start + m.name.len());
            match m.args.as_slice() {
                [] => return Err(err("KS_MISSING", at, "Expected a function")),
                [arg] if arg.label.is_none() => found.push(self.after(&arg.value)),
                [arg, ..] => {
                    let at = (arg.start, arg.end);
                    return Err(err("KS_LABEL", at, "after takes one function or a list"));
                }
            }
        }
        Ok(found)
    }

    /// The last hook: it sends whatever the answer became.
    pub(super) fn send_hook(&self, c: &Contract, answer: usize) -> Result<Option<usize>> {
        if !self.exported(c.owner, SEND) {
            return Ok(None);
        }
        let id = self.fixed_hook(c, SEND, 2)?;
        let made = &self.cx.functions[answer - 1].1.result;
        if made.as_ref() != Some(&self.cx.functions[id - 1].1.params[1].ty) {
            return Err(err("KS_SIGNATURE", self.at, "Invalid block hook send"));
        }
        self.fixed_hook(c, SETTLED, 1)?;
        self.fixed_hook(c, "request", 1)?;
        Ok(Some(id))
    }

    /// Before the routes that an `after` covers: a request that an earlier
    /// route owns passes them by, and its answer is not theirs.
    pub(super) fn before_covered(&mut self, c: &Contract) -> Result<usize> {
        let s = c.selection.unwrap();
        let settled = self.fixed_hook(c, SETTLED, 1)?;
        self.emit(Op::Store(s.slot));
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(settled, s.one));
        let own = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(s.slot));
        let past = self.emit(Op::Jump(0));
        self.patch(own);
        self.emit(Op::Load(s.slot));
        Ok(past)
    }

    /// After those routes: every answer since `mark` runs through the
    /// functions, also the one of a guard that refused.
    pub(super) fn after_covered(
        &mut self,
        c: &mut Contract,
        mark: usize,
        past: usize,
        all: &[After],
    ) -> Result<()> {
        let s = c.selection.unwrap();
        let settled = self.fixed_hook(c, SETTLED, 1)?;
        self.emit(Op::Store(s.slot));
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(settled, s.one));
        let open = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(s.slot));
        self.emit(Op::Call(s.miss, s.one));
        for exit in c.exits.split_off(mark) {
            self.patch(exit);
        }
        self.run_after(c, all)?;
        c.exits.push(self.emit(Op::Jump(0)));
        self.patch(open);
        self.emit(Op::Load(s.slot));
        self.patch(past);
        Ok(())
    }

    /// With an answer on the stack: what the functions make of it. One that
    /// throws ends the request without a body, as nobody checks what it began.
    pub(super) fn run_after(&mut self, c: &Contract, all: &[After]) -> Result<()> {
        let s = c.selection.unwrap();
        let hook = self.fixed_hook(c, "request", 1)?;
        let kind = |id: usize| {
            let kind = self.cx.functions[id - 1].1.result.as_deref();
            self.cx.resolve(c.owner, kind.unwrap_or_default())
        };
        let (asked, answered) = (kind(hook), kind(s.miss));
        let module = self.module;
        for (functions, owner) in all {
            self.module = *owner;
            for function in functions {
                let first = self.live;
                self.scopes.push(HashMap::new());
                let answer = self.declare("#answer", answered.clone(), false)?;
                self.emit(Op::Store(answer));
                let request = self.declare("#request", asked.clone(), false)?;
                self.emit(Op::Load(s.slot));
                self.emit(Op::Call(hook, s.one));
                self.emit(Op::Store(request));
                let at = span(function);
                self.at = at;
                let shape = || {
                    let message =
                        "An after function takes the request and the answer and returns the answer";
                    let mut error = err("KS_TYPE", at, message);
                    error["help"] = json!(SHAPE);
                    error
                };
                if let Some((owner, id)) = self.declared_function(function) {
                    let f = self.cx.functions[id - 1].1;
                    let takes = |i: usize, ty: &str| {
                        f.params.get(i).is_some_and(|p| {
                            let given = self.cx.resolve(owner, &p.ty);
                            matches!(given.trim_end_matches('?'), "any" | "map") || given == ty
                        })
                    };
                    let rest = f.params.iter().skip(2);
                    if !takes(0, &asked)
                        || !takes(1, &answered)
                        || rest.filter(|p| !p.optional && p.default.is_none()).count() > 0
                    {
                        return Err(shape());
                    }
                }
                let args = ["#request", "#answer"].map(|name| Arg {
                    label: None,
                    start: at.0,
                    end: at.1,
                    value: Expr {
                        kind: E::Name(name.into()),
                        start: at.0,
                        end: at.1,
                    },
                });
                let made = self.call(function, &args).map_err(|e| {
                    // A name that is not there says so itself.
                    let named = matches!(function.kind, E::Name(_) | E::Property(..));
                    let shapes = matches!(e["code"].as_str(), Some("KS_CALL" | "KS_ARGUMENT"));
                    if shapes && !named { shape() } else { e }
                })?;
                if made != answered {
                    return Err(shape());
                }
                self.pop_scope();
                self.clear_from(first);
                self.live = first;
            }
        }
        self.module = module;
        Ok(())
    }

    /// `to: signIn` of a guard becomes the path of that route. The other
    /// options stay as they are.
    pub(super) fn send_to(
        &self,
        c: &Contract,
        hook: usize,
        check: &Expr,
        rest: &[Arg],
    ) -> Result<Vec<Arg>> {
        let mut rest = rest.to_vec();
        let takes = |name: &str| {
            let mut params = self.cx.functions[hook - 1].1.params.iter().skip(2);
            params.any(|p| p.name == name)
        };
        let Some(to) = rest.iter_mut().find(|a| a.label.as_deref() == Some("to")) else {
            return Ok(rest);
        };
        if !takes("to") {
            return Ok(rest);
        }
        let at = span(&to.value);
        let function = self.declared_function(&to.value).ok_or_else(|| {
            let mut error = err("KS_ROUTE_PARAM", at, "to names the function of a route");
            error["help"] = json!("Write to: signIn, where get(\"/sign-in\", signIn) is a route");
            error
        })?;
        let wanted = Wanted {
            function,
            guard: (check.start, self.module),
            form: None,
        };
        let look = |wanted: &Wanted| {
            let mut found = None;
            self.find_route(
                c,
                c.tree,
                c.home,
                &Some(String::new()),
                false,
                wanted,
                &mut found,
            );
            found
        };
        let Some(found) = look(&wanted) else {
            return Err(err("KS_ROUTE_PARAM", at, "No get route has this function"));
        };
        if found.inside {
            let mut error = err(
                "KS_ROUTE_PARAM",
                at,
                "The same guard refuses this route too",
            );
            error["help"] = json!("Move the route out of the guarded group");
            return Err(error);
        }
        let path = found
            .path
            .filter(|p| !p.contains(':'))
            .ok_or_else(|| err("KS_LABEL", at, "to needs a route without path parameters"))?;
        let form = |path: &str| {
            let form = Some(path.to_owned());
            look(&Wanted { form, ..wanted }).is_some()
        };
        // A page that others are sent to is no place to come back to. An
        // account and a sign-in page send to each other: the one with the form
        // is the sign-in page.
        let own = c.handler.is_some_and(|own| {
            let mut all = vec![];
            self.sent_to(c, c.tree, c.home, &mut all);
            let itself = || {
                look(&Wanted {
                    function: own,
                    form: None,
                    ..wanted
                })?
                .path
            };
            all.contains(&own) && (!form(&path) || itself().is_some_and(|own| form(&own)))
        });
        to.value.kind = E::Str(if path.is_empty() { "/".into() } else { path });
        if own && takes("back") && rest.iter().all(|a| a.label.as_deref() != Some("back")) {
            rest.push(Arg {
                label: Some("back".into()),
                start: at.0,
                end: at.1,
                value: Expr {
                    kind: E::Bool(false),
                    start: at.0,
                    end: at.1,
                },
            });
        }
        Ok(rest)
    }

    /// The children of a group, however they are written.
    fn nested(child: &Child) -> Vec<Child> {
        match (&child.children, &child.body) {
            (Some(children), _) => children.clone(),
            (None, Some(body)) => body.iter().filter_map(Child::from_statement).collect(),
            _ => vec![],
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn find_route(
        &self,
        c: &Contract,
        children: &[Child],
        module: usize,
        prefix: &Option<String>,
        inside: bool,
        wanted: &Wanted,
        found: &mut Option<Found>,
    ) {
        for child in children {
            if found.is_some() {
                return;
            }
            if child.name == APP_MODULE {
                if let Some(E::Int(m)) = child.args.first().map(|a| &a.value.kind) {
                    let all = child.children.as_deref().unwrap_or_default();
                    self.find_route(c, all, *m as usize, prefix, inside, wanted, found);
                }
                continue;
            }
            let here = |a: &Arg| (a.value.start, module) == wanted.guard;
            let group = hook_name("leave", &child.name, (child.start, child.end))
                .is_ok_and(|hook| self.exported(c.owner, &hook));
            let path = || {
                let own = child.args.first()?.value.path()?;
                let own = if own == "/" { "" } else { own };
                Some(format!("{}{own}", prefix.as_ref()?))
            };
            if group {
                let inside = inside || child.args.iter().any(here);
                let all = Self::nested(child);
                self.find_route(c, &all, module, &path(), inside, wanted, found);
                continue;
            }
            if let Ok(Some(all)) = self.expand_children(c, child, (child.start, child.end)) {
                self.find_route(c, &all, module, prefix, inside, wanted, found);
                continue;
            }
            let handler = child.args.last().map(|a| match &a.value.kind {
                E::List(items) => items.last().unwrap_or(&a.value),
                _ => &a.value,
            });
            let here_is = match &wanted.form {
                Some(form) => child.name == "post" && path().as_ref() == Some(form),
                None => {
                    let function = handler.and_then(|h| self.declared_in(module, h));
                    child.name == "get" && function == Some(wanted.function)
                }
            };
            if here_is {
                let own = child.modifiers.iter().flat_map(|m| &m.args).any(here);
                *found = Some(Found {
                    path: path(),
                    inside: inside || own,
                });
            }
        }
    }

    /// Every function that a `to:` names.
    fn sent_to(
        &self,
        c: &Contract,
        children: &[Child],
        module: usize,
        all: &mut Vec<(usize, usize)>,
    ) {
        for child in children {
            let module = match child.args.first().map(|a| &a.value.kind) {
                Some(E::Int(m)) if child.name == APP_MODULE => *m as usize,
                _ => module,
            };
            let args = child.modifiers.iter().flat_map(|m| &m.args);
            for arg in args.chain(&child.args) {
                if arg.label.as_deref() == Some("to") {
                    all.extend(self.declared_in(module, &arg.value));
                }
            }
            self.sent_to(c, &Self::nested(child), module, all);
        }
    }
}
