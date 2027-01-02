//! `import "x" { a, b }`. A listed name `a` means `alias.a` for the import's
//! alias, hidden when the statement has no `as`. Values are rewritten here;
//! types resolve through `Module::named`. The compiler and both backends
//! therefore see only qualified names.

use super::{
    Module,
    members::{Members, word},
    mistakes::Mask,
};
use crate::json::json;
use crate::maps::{BTreeMap, HashMap, ordered};
use crate::{
    Result,
    syntax::{Child, E, Expr, Function, S, Stmt},
};

pub(crate) fn bind(graph: &mut [Module]) -> Result<()> {
    for id in 0..graph.len() {
        let mut named = HashMap::new();
        let mut targets = BTreeMap::new();
        for (index, stmt) in graph[id].stmts.iter().enumerate() {
            let S::Import { alias, names, .. } = &stmt.kind else {
                continue;
            };
            for (name, start, end) in names {
                let fail =
                    |code, message| Err(at(&graph[id], index, code, message, (*start, *end)));
                let Some(&target) = graph[id].imports.get(alias) else {
                    continue;
                };
                let known = targets
                    .entry(target)
                    .or_insert_with(|| declarations(&graph[target].stmts));
                match known.get(name.as_str()) {
                    None => return fail("KS_IMPORT", text!("The module has no such name")),
                    Some(false) => return fail("KS_PRIVATE", text!("The name is not exported")),
                    Some(true) => {}
                }
                if graph[id].imports.contains_key(name)
                    || named.insert(name.clone(), alias.clone()).is_some()
                {
                    return fail("KS_DUPLICATE_IMPORT", text!("The name is already imported"));
                }
            }
        }
        let named = ordered(named);
        if !named.is_empty() {
            let mut stmts = std::mem::take(&mut graph[id].stmts);
            let mut walk = Walk {
                named: &named,
                members: None,
                clash: None,
                views: None,
                #[cfg(all(feature = "host", feature = "ide"))]
                jobs: None,
                mask: None,
            };
            let mut clash = None;
            for (index, stmt) in stmts.iter_mut().enumerate() {
                walk.stmt(stmt);
                if let Some(span) = walk.clash.take() {
                    clash = Some((index, span));
                    break;
                }
            }
            graph[id].stmts = stmts;
            if let Some((index, span)) = clash {
                let message = text!("An imported name is already in scope");
                return Err(at(&graph[id], index, "KS_DUPLICATE", message, span));
            }
        }
        graph[id].named = named;
        if let Some((index, span)) = super::members::rename(&mut graph[id]) {
            let message = text!("The name is the alias of an import");
            return Err(at(&graph[id], index, "KS_DUPLICATE", message, span));
        }
    }
    Ok(())
}

/// Each name the module declares, and whether it is exported. Generated names
/// hold `#` or `.` and can never be listed.
fn declarations(stmts: &[Stmt]) -> HashMap<&str, bool> {
    let mut found = HashMap::new();
    for (name, export) in stmts.iter().filter_map(declared) {
        *found.entry(name).or_insert(false) |= export;
    }
    found
}

pub(super) fn declared(stmt: &Stmt) -> Option<(&str, bool)> {
    match &stmt.kind {
        S::Fn(f) => Some((&f.name, f.export)),
        S::Type(t) => Some((&t.name, t.export)),
        S::AddOn(a) => Some((&a.name, a.export)),
        // Every top-level constant is exported.
        S::Constant { name, .. } => Some((name, true)),
        _ => None,
    }
}

fn at(
    module: &Module,
    index: usize,
    code: &str,
    message: &str,
    span: (usize, usize),
) -> serde_json::Value {
    let path = module
        .part_starts
        .iter()
        .rev()
        .find(|(start, _)| *start <= index)
        .map_or(&module.path, |(_, path)| path);
    let mut diagnostic = crate::diagnostic(code, message);
    diagnostic["file"] = json!(path.to_string_lossy());
    diagnostic["start"] = json!(span.0);
    diagnostic["end"] = json!(span.1);
    diagnostic
}

/// Listed names are reserved for the whole module, so no scope is tracked:
/// a declaration of one is a clash and every other use is the import.
///
/// The alias of a bundle is reserved in the same way. `web.view` becomes one
/// name, and so does the block word `view` when a bundle supplies it.
pub(super) struct Walk<'a, 'm> {
    pub(super) named: &'a BTreeMap<String, String>,
    pub(super) members: Option<&'a mut Members<'m>>,
    pub(super) clash: Option<(usize, usize)>,
    /// Lowers the functions that return a fence, on a walk of its own.
    pub(super) views: Option<super::Fences<'a>>,
    /// Calls the handler of a job where the job is dispatched.
    #[cfg(all(feature = "host", feature = "ide"))]
    pub(super) jobs: Option<&'a super::at_once::Jobs>,
    /// Takes the statements out that a mistake spoils, innermost first.
    pub(super) mask: Option<&'a mut Mask<'m>>,
}

impl Walk<'_, '_> {
    fn declare(&mut self, name: &str, start: usize, end: usize) {
        if self.named.contains_key(name)
            || self
                .members
                .as_ref()
                .is_some_and(|m| m.reserved.contains(&name))
        {
            self.clash.get_or_insert((start, end));
        }
        if let Some(views) = &mut self.views {
            views.scope.push(name.to_owned());
        }
    }

    /// A word that names a block: the alias of a library, or a member.
    fn head(&mut self, name: &mut String, start: usize, end: usize) {
        let Some(members) = &mut self.members else {
            return;
        };
        if name.contains('.') || members.imports.contains_key(name) || members.own.contains(name) {
            return;
        }
        match word(members.imports, name) {
            Some((alias, _)) => alias.clone_into(name),
            None => members.words.push((name.clone(), start, end)),
        }
    }

    /// The names a list of statements declares end with it.
    fn block(&mut self, stmts: &mut [Stmt]) {
        let outer = self.views.as_ref().map(|v| v.scope.len());
        for stmt in stmts {
            self.stmt(stmt);
        }
        self.leave(outer);
    }

    fn leave(&mut self, outer: Option<usize>) {
        if let (Some(views), Some(outer)) = (&mut self.views, outer) {
            views.scope.truncate(outer);
        }
    }

    fn function(&mut self, f: &mut Function, at: (usize, usize)) {
        let outer = self.views.as_ref().map(|v| v.scope.len());
        // `web Page { fn build(..) }` names its library in its types too.
        if let Some(builder) = &mut f.builder {
            let written = builder.alias.clone();
            let at = f.body.first().map_or(0, |s| s.start);
            self.head(&mut builder.alias, at, at);
            if builder.alias != written {
                f.name = format!("#{}:{}", builder.alias, builder.name);
                let types = f.params.iter_mut().map(|p| &mut p.ty).chain(&mut f.result);
                for ty in types {
                    if let Some(rest) = ty.strip_prefix(&format!("{written}.")) {
                        *ty = format!("{}.{rest}", builder.alias);
                    }
                }
            }
        }
        for p in &mut f.params {
            self.declare(&p.name, p.start, p.end);
            if let Some(e) = &mut p.default {
                self.expr(e);
            }
        }
        for stmt in &mut f.body {
            self.stmt(stmt);
        }
        if let Some(views) = &mut self.views {
            views.lower(f, at);
        }
        self.leave(outer);
    }

    pub(super) fn stmt(&mut self, stmt: &mut Stmt) {
        let (start, end) = (stmt.start, stmt.end);
        match &mut stmt.kind {
            S::Lambda(name, f) => {
                self.declare(name, start, end);
                self.function(f, (start, end));
            }
            S::Fn(f) => {
                self.declare(&f.name, start, end);
                self.function(f, (start, end));
            }
            S::Bind { name, value, .. } | S::Constant { name, value, .. } => {
                self.declare(name, start, end);
                self.expr(value);
            }
            S::Assign {
                name, path, value, ..
            } => {
                self.declare(name, start, end);
                for key in path {
                    self.expr(key);
                }
                self.expr(value);
            }
            S::Type(decl) => {
                self.declare(&decl.name, start, end);
                for e in &mut decl.choices {
                    self.expr(e);
                }
                for e in [&mut decl.tidy, &mut decl.check].into_iter().flatten() {
                    self.expr(e);
                }
            }
            S::AddOn(a) => {
                self.declare(&a.name, start, end);
                for p in &mut a.inputs {
                    self.declare(&p.name, p.start, p.end);
                    if let Some(e) = &mut p.default {
                        self.expr(e);
                    }
                }
                if let Some(body) = &mut a.body {
                    // `next()` is the wrapped function, never an import.
                    // Nor are these two, where the body names them.
                    self.declare("next", start, end);
                    let mut used = vec![];
                    crate::naming::visit(body, &mut |item| {
                        if let crate::naming::Item::Expr(e) = item
                            && let E::Name(name) = &e.kind
                            && matches!(name.as_str(), "call" | "slot")
                        {
                            used.push(name.clone());
                        }
                    });
                    for name in used {
                        self.declare(&name, start, end);
                    }
                    self.block(body);
                }
            }
            S::Try(body, catches, cleanup) => {
                self.block(body);
                for c in catches {
                    self.declare(&c.name, start, end);
                    if let Some(e) = &mut c.filter {
                        self.expr(e);
                    }
                    self.block(&mut c.body);
                }
                self.block(cleanup);
            }
            S::If(branches, no) => {
                for (test, yes) in branches {
                    self.expr(test);
                    self.block(yes);
                }
                self.block(no);
            }
            S::While(test, body) => {
                self.expr(test);
                self.block(body);
            }
            S::For(each) => {
                self.declare(&each.name, start, end);
                if let Some(value) = &each.value {
                    self.declare(value, start, end);
                }
                self.expr(&mut each.items);
                if let Some(step) = &mut each.step {
                    self.expr(step);
                }
                self.block(&mut each.body);
            }
            S::Return(Some(e)) | S::Echo(e) | S::Expr(e) | S::Guard(e, _) => self.expr(e),
            S::Apply(e, args) => {
                self.expr(e);
                for arg in args {
                    self.expr(&mut arg.value);
                }
            }
            S::Return(None) | S::Break | S::Continue | S::Import { .. } | S::Reexport { .. } => {}
        }
        if let Some(mask) = &mut self.mask {
            mask.stmt(stmt);
        }
    }

    fn children(&mut self, children: &mut Vec<Child>) {
        for child in children.iter_mut() {
            let modifiers = child.modifiers.iter_mut().flat_map(|m| &mut m.args);
            for arg in child.args.iter_mut().chain(modifiers) {
                self.expr(&mut arg.value);
            }
            // `look ui` keeps its name, which `Card.ui` is called by.
            if child.look
                && let Some(members) = &mut self.members
                && word(members.imports, &child.name).is_none()
            {
                let (start, end) = (child.start, child.start + child.name.len());
                members.words.push((child.name.clone(), start, end));
            }
            // A field is a local of the block's methods.
            if child.property.is_some() {
                self.declare(&child.name, child.start, child.end);
            }
            if let Some(method) = &mut child.method {
                self.function(method, (child.start, child.end));
            }
            if let Some(nested) = &mut child.children {
                self.children(nested);
            }
            if let Some(body) = &mut child.body {
                self.block(body);
            }
        }
        if let Some(mask) = &mut self.mask {
            children.retain_mut(|child| mask.child(child));
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            E::Name(name) => {
                if let Some(alias) = self.named.get(name.as_str()) {
                    let module = Expr {
                        kind: E::Name(alias.clone()),
                        start: e.start,
                        end: e.start,
                    };
                    let name = std::mem::take(name);
                    e.kind = E::Property(Box::new(module), name, false, e.start);
                }
            }
            E::Match(value, arms, other) => {
                self.expr(value);
                for (a, b) in arms {
                    self.expr(a);
                    self.expr(b);
                }
                if let Some((_, other)) = other {
                    self.expr(other);
                }
            }
            E::Throw(value) => {
                if let Some(value) = value {
                    self.expr(value);
                }
            }
            E::Catch(a, name, b) => {
                if let Some(name) = name {
                    self.declare(name, e.start, e.end);
                }
                self.expr(a);
                self.expr(b);
            }
            E::Interpolate(items) | E::List(items) | E::Either(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            E::Block(stmts) => self.block(stmts),
            E::Map(items, _) => {
                for (_, value) in items {
                    self.expr(value);
                }
            }
            E::Property(a, name, optional, _) => {
                if e.start >= a.end
                    && name == "block"
                    && let E::Name(alias) = &mut a.kind
                {
                    self.head(alias, a.start, a.end);
                }
                self.expr(a);
                if let Some(members) = &self.members
                    && !*optional
                    && let E::Name(alias) = &a.kind
                    && members.imports.contains_key(alias)
                    && let member = format!("{alias}.{name}")
                    && members.imports.contains_key(&member)
                {
                    e.kind = E::Name(member);
                }
            }
            E::Unary(_, a) | E::Markup(_, _, a) | E::Parallel(a) | E::Spawn(a) | E::Await(a) => {
                self.expr(a)
            }
            E::Binary(a, _, b) | E::Index(a, b) | E::Safe(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            E::Ternary(a, b, c) => {
                self.expr(a);
                self.expr(b);
                self.expr(c);
            }
            E::Method(receiver, _, args, _) | E::Call(receiver, args) => {
                self.expr(receiver);
                for arg in args {
                    self.expr(&mut arg.value);
                }
                #[cfg(all(feature = "host", feature = "ide"))]
                if let Some(jobs) = self.jobs {
                    super::at_once::call(e, jobs);
                }
            }
            E::Scope(target, args, children) => {
                if let E::Name(alias) = &mut target.kind {
                    self.head(alias, target.start, target.end);
                }
                self.expr(target);
                let view = matches!(&target.kind, E::Name(n) if n.ends_with("view"))
                    && children.iter().any(|c| c.name == "#html");
                for arg in args {
                    // The parameters of a view are still arguments here.
                    if view && let Some(label) = &arg.label {
                        self.declare(label, arg.start, arg.end);
                    }
                    self.expr(&mut arg.value);
                }
                self.children(children);
            }
            E::Fn(f) => self.function(f, (e.start, e.end)),
            // The compiler reads these three itself, unless they are an alias.
            E::Fence {
                label,
                start,
                shape: None,
                ..
            } => {
                if !matches!(label.as_str(), "html" | "css" | "javascript") {
                    let (from, to) = (*start, *start + label.len());
                    self.head(label, from, to);
                }
            }
            E::Null
            | E::Bool(_)
            | E::Int(_)
            | E::Float(_)
            | E::Str(_)
            | E::Route(..)
            | E::Fence { .. }
            | E::Handle(_)
            | E::Duration(_)
            | E::Money(_)
            | E::Regex(_) => {}
        }
    }
}
