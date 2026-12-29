//! Editor support inside typed route literals (`/users/:user<int>`). The
//! segments come from the parser. A segment name is a use of the parameter it
//! fills, in the handler, the guards and their `->can` policies.
use super::{
    Document, Server,
    analysis::{Analysis, Span, Symbol, comment},
};
use crate::json::json;
use crate::{
    compiler,
    syntax::{self, E, Expr, S},
    values::TYPES,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

// Bounds what one route inherits from its groups, so work stays linear.
const DEPTH: usize = 32;

/// A function a route or `->can` names, with its import alias.
type Reader = (Option<Rc<str>>, String);

/// A leaf route: its own and its groups' path arguments, and its functions.
struct Route {
    paths: Vec<Span>,
    readers: Vec<Reader>,
}

/// The `name` of one `:name<Type>`.
struct Segment {
    span: Span,
    name: String,
    readers: Vec<Reader>,
}

#[derive(Default)]
pub(super) struct Routing {
    routes: Vec<Route>,
    segments: Vec<Segment>,
    /// Models declared by a block, which a segment may name.
    pub models: HashSet<String>,
    /// What each type of this file is made on, for what a segment takes.
    pub bases: HashMap<String, String>,
    /// Each function's `->can` policies and the parameters they read.
    policies: HashMap<usize, Vec<(Reader, Vec<String>)>>,
    // The enclosing groups' paths, segments and guards.
    paths: Vec<Span>,
    open: Vec<usize>,
    guards: Vec<Reader>,
    // Union-find over parameters that must keep one spelling.
    parents: HashMap<usize, usize>,
    // Parameters also read by a function this file cannot edit.
    fixed: Vec<usize>,
    duplicate: bool,
}

impl Routing {
    fn root(&self, mut id: usize) -> usize {
        while let Some(&parent) = self.parents.get(&id) {
            id = parent;
        }
        id
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.parents.insert(a.max(b), a.min(b));
        }
    }

    pub fn group(&self, id: usize) -> HashSet<usize> {
        let root = self.root(id);
        let mut group: HashSet<usize> = self
            .parents
            .keys()
            .copied()
            .filter(|&other| self.root(other) == root)
            .collect();
        group.extend([id, root]);
        group
    }

    pub fn frozen(&self, id: usize) -> bool {
        let root = self.root(id);
        self.fixed.iter().any(|&other| self.root(other) == root)
    }

    pub fn same_links(&self, after: &Self, symbols: usize) -> bool {
        (self.duplicate || !after.duplicate)
            && (0..symbols).all(|id| self.root(id) == after.root(id))
    }
}

/// A literal child whose body holds only literal children is a route group.
pub(super) fn nests_routes(child: &syntax::Child) -> bool {
    let literal =
        |c: &syntax::Child| matches!(c.args.first().map(|a| &a.value.kind), Some(E::Route(..)));
    literal(child)
        && child.body.as_ref().is_some_and(|body| {
            body.iter()
                .all(|s| syntax::Child::from_statement(s).is_some_and(|c| literal(&c)))
        })
}

impl<'a> Analysis<'a> {
    pub(super) fn symbol_id(&self, symbol: &Symbol) -> Option<usize> {
        self.symbols.iter().position(|s| std::ptr::eq(s, symbol))
    }

    fn reader(&self, e: &Expr) -> Option<Reader> {
        match &e.kind {
            E::Name(name) if self.lookup(name).is_none() && !self.types.contains_key(name) => {
                Some((self.listed.get(name).cloned(), name.clone()))
            }
            E::Property(receiver, name, false, _) => match &receiver.kind {
                E::Name(alias) if self.lookup(alias).is_none() => {
                    Some((Some(alias.as_str().into()), name.clone()))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Note a child's path and read the types written on its segments.
    pub(super) fn enter_route(&mut self, child: &syntax::Child) -> (usize, usize, usize) {
        let depth = (
            self.routing.paths.len(),
            self.routing.open.len(),
            self.routing.guards.len(),
        );
        let Some(path) = child.args.first().filter(|a| a.label.is_none()) else {
            return depth;
        };
        if self.routing.paths.len() < DEPTH {
            self.routing.paths.push(path.value.start..path.value.end);
        }
        let E::Route(_, segments) = &path.value.kind else {
            return depth;
        };
        for segment in segments {
            let from = segment.start + 1;
            let Some(written) = self.source.get(from..segment.end.saturating_sub(1)) else {
                continue;
            };
            let Some(lt) = written.find('<') else {
                continue;
            };
            let mut at = from + lt + 1;
            let mut path = vec![];
            for word in written[lt + 1..].split('.') {
                path.push(at..at + word.len());
                at += word.len() + 1;
            }
            self.type_path(&path);
            if self.routing.open.len() >= DEPTH {
                continue;
            }
            self.routing.duplicate |= self
                .routing
                .open
                .iter()
                .any(|&i| self.routing.segments[i].name == segment.name);
            self.routing.open.push(self.routing.segments.len());
            self.routing.segments.push(Segment {
                span: from..from + segment.name.len(),
                name: segment.name.clone(),
                readers: vec![],
            });
        }
        depth
    }

    pub(super) fn leave_route(&mut self, (paths, open, guards): (usize, usize, usize)) {
        self.routing.paths.truncate(paths);
        self.routing.open.truncate(open);
        self.routing.guards.truncate(guards);
    }

    /// The guards a group gives every leaf, or a leaf's handler and guards.
    pub(super) fn route_readers(
        &mut self,
        child: &syntax::Child,
        group: bool,
        guard: impl Fn(&str) -> bool,
    ) {
        if group {
            let found: Vec<_> = child
                .args
                .iter()
                .filter(|a| a.label.as_deref().is_some_and(&guard))
                .filter_map(|a| self.reader(&a.value))
                .collect();
            let room = DEPTH.saturating_sub(self.routing.guards.len());
            self.routing.guards.extend(found.into_iter().take(room));
            return;
        }
        let mut handler = None;
        let mut guards = vec![];
        if let Some(last) = child
            .args
            .last()
            .filter(|_| child.args.len() > 1 && child.body.is_none())
            .filter(|a| matches!(a.label.as_deref(), None | Some("handler")))
        {
            if let E::List(items) = &last.value.kind {
                if let Some((last, rest)) = items.split_last() {
                    handler = self.reader(last);
                    guards.extend(rest.iter().filter_map(|e| self.reader(e)));
                }
            } else {
                handler = self.reader(&last.value);
            }
        }
        guards.extend(
            child
                .modifiers
                .iter()
                .filter(|m| guard(&m.name))
                .filter_map(|m| self.reader(&m.args.first()?.value)),
        );
        // The handler comes first: definition on a segment goes there.
        let mut readers: Vec<_> = handler.into_iter().chain(guards).collect();
        readers.truncate(DEPTH);
        readers.extend(self.routing.guards.iter().cloned());
        let routing = &mut self.routing;
        for &i in &routing.open {
            let found = &mut routing.segments[i].readers;
            for reader in &readers {
                if found.len() < 4 * DEPTH && !found.contains(reader) {
                    found.push(reader.clone());
                }
            }
        }
        routing.routes.push(Route {
            paths: routing.paths.clone(),
            readers,
        });
    }

    pub(super) fn route_policies(&mut self, id: usize, f: &syntax::Function) {
        let policies: Vec<_> = f
            .body
            .iter()
            .filter_map(|s| match &s.kind {
                S::Guard(policy, names) => Some((self.reader(policy)?, names.clone())),
                _ => None,
            })
            .collect();
        if !policies.is_empty() {
            self.routing.policies.insert(id, policies);
        }
    }

    fn local(&self, (alias, name): &Reader) -> Option<usize> {
        alias
            .is_none()
            .then(|| self.functions.get(name).copied())
            .flatten()
    }

    fn parameter(&self, function: usize, name: &str) -> Option<usize> {
        self.symbols[function]
            .parameters
            .iter()
            .copied()
            .find(|&p| self.symbols[p].name == name)
    }

    pub(super) fn link_segments(&mut self) {
        for i in 0..self.routing.segments.len() {
            let segment = &self.routing.segments[i];
            let (span, name) = (segment.span.clone(), segment.name.clone());
            let mut params = vec![];
            let mut open = false;
            for reader in &segment.readers {
                let Some(function) = self.local(reader) else {
                    open = true;
                    continue;
                };
                let Some(param) = self.parameter(function, &name) else {
                    continue;
                };
                params.push(param);
                for (policy, names) in self.routing.policies.get(&function).into_iter().flatten() {
                    if !names.contains(&name) {
                        continue;
                    }
                    // `names` lists the guarded function's parameters. A local
                    // policy takes only some of them.
                    match self.local(policy) {
                        Some(policy) => params.extend(self.parameter(policy, &name)),
                        None => open = true,
                    }
                }
            }
            let Some(&first) = params.first() else {
                continue;
            };
            self.record(span, first, false);
            for &param in &params {
                self.routing.join(first, param);
            }
            if open {
                self.routing.fixed.push(first);
            }
        }
    }

    /// The route literal token holding `at`. A `/` straight after `(` or `,`
    /// cannot divide, which is the lexer's own rule.
    fn route_token(&self, at: usize) -> Option<(usize, &'a str)> {
        let index = self
            .tokens
            .partition_point(|&(start, _)| start < at)
            .checked_sub(1)?;
        let (start, token) = self.tokens[index];
        let before = self.tokens[..index]
            .iter()
            .rev()
            .find(|(_, t)| !comment(t))?
            .1;
        (token.starts_with('/')
            && !comment(token)
            && matches!(before, "(" | ",")
            && at <= start + token.len())
        .then_some((start, token))
    }

    /// Segment names and types inside a route literal, finished or not.
    pub fn route_complete(&self, server: &Server, uri: &str, at: usize) -> Option<Value> {
        let (start, token) = self.route_token(at)?;
        let part = self.source[start..at].rsplit('/').next()?;
        let (prefix, naming) = match part.split_once('<') {
            Some((_, ty)) => (Some(ty).filter(|t| !t.contains('>')), false),
            None => (part.strip_prefix(':'), true),
        };
        let Some(prefix) = prefix else {
            return Some(json!({"items":[],"range":self.range(&(at..at)),"incomplete":false}));
        };
        let segment = part
            .strip_prefix(':')
            .and_then(|p| p.split(['<', '*']).next())
            .unwrap_or_default();
        // Parse with the literal as a string of the same length, so an
        // unfinished segment still has its route's handler and guards.
        let mut text = self.source.to_owned();
        let filler = format!("'{}'", " ".repeat(token.len().checked_sub(2)?));
        text.replace_range(start..start + token.len(), &filler);
        let patched = Document::new(self.doc.version, text, self.doc.test_source);
        let a = Analysis::analyze(&patched, Some((server, uri)));
        let span = start..start + token.len();
        let mut readers: Vec<&Reader> = vec![];
        for route in a.routing.routes.iter().filter(|r| r.paths.contains(&span)) {
            for reader in &route.readers {
                if readers.len() < DEPTH && !readers.contains(&reader) {
                    readers.push(reader);
                }
            }
        }
        // (name, type) of each parameter a segment could fill.
        let mut params: Vec<(String, String)> = vec![];
        for reader in readers {
            if let Some(function) = a.local(reader) {
                for &p in &a.symbols[function].parameters {
                    let s = &a.symbols[p];
                    let ty = s.ty.trim_end_matches('?');
                    if a.segment_type(ty) {
                        params.push((s.name.clone(), ty.into()));
                    }
                }
            } else if let Some(alias) = &reader.0
                && let Some(path) = a.unique_imports().get(alias.as_ref()).copied().flatten()
                && let Some(owner) = server.imported_uri(uri, path, alias)
                && let Some((_, other, function)) =
                    server.declaration(&owner, &reader.1, true, true)
            {
                for &p in &other.symbols[function].parameters {
                    let s = &other.symbols[p];
                    let ty = s.ty.trim_end_matches('?');
                    if other.segment_type(ty) {
                        let ty = if other.types.contains_key(ty) {
                            format!("{alias}.{ty}")
                        } else {
                            ty.into()
                        };
                        params.push((s.name.clone(), ty));
                    }
                }
            }
        }
        let mut items = vec![];
        let mut seen = HashSet::new();
        let mut offer = |label: String, name: &str, kind: &str, detail: &str| {
            if name.starts_with(prefix) && items.len() < 256 && seen.insert(name.to_owned()) {
                items.push(json!({
                    "label":label,"category":kind,"detail":detail,
                    "documentation":"","deprecated":false
                }));
            }
        };
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
        let end = at + self.source[at..].len() - self.source[at..].trim_start_matches(word).len();
        let next = self.source[end..].chars().next();
        if naming {
            let used: HashSet<&str> = token
                .split('/')
                .filter_map(|p| p.strip_prefix(':')?.split(['<', '*']).next())
                .filter(|&name| name != segment)
                .collect();
            for (name, ty) in &params {
                if used.contains(name.as_str()) {
                    continue;
                }
                let typed = format!("{name}<{ty}>");
                let detail = format!("{name}: {ty}");
                // Keep a type that is already written.
                let label = if matches!(next, Some('<' | '*')) {
                    name.clone()
                } else {
                    typed
                };
                offer(label, name, "parameter", &detail);
            }
        } else {
            let close = if next == Some('>') { "" } else { ">" };
            let mut ty = |name: &str, kind: &str| {
                offer(format!("{name}{close}"), name, kind, name);
            };
            for (_, found) in params.iter().filter(|(name, _)| name == segment) {
                ty(found, "type");
            }
            for name in ["int", "float", "bool", "string"] {
                ty(name, "type");
            }
            for &name in TYPES.iter().filter(|t| compiler::text_native(t)) {
                ty(name, "type");
            }
            let mut local: Vec<_> = a.types.keys().filter(|n| a.segment_type(n)).collect();
            local.sort_unstable();
            for name in local {
                ty(name, "type");
            }
            let mut imports: Vec<_> = a.unique_imports().into_iter().collect();
            imports.sort_unstable();
            for (alias, path) in imports {
                let Some(owner) = path.and_then(|p| server.imported_uri(uri, p, alias)) else {
                    continue;
                };
                let Some(document) = server.snapshot(&owner) else {
                    continue;
                };
                let other = Analysis::analyze(document, Some((server, &owner)));
                for s in &other.symbols {
                    if s.exported
                        && other.segment_type(&s.name)
                        && other.types.contains_key(&s.name)
                    {
                        ty(&format!("{alias}.{}", s.name), "type");
                    }
                }
            }
        }
        // `end` also covers the rest of the word under the caret.
        let from = at - prefix.len();
        Some(json!({"items":items,"range":self.range(&(from..end)),"incomplete":false}))
    }

    /// A scalar, a text type, a rule on one or a model, as the compiler allows.
    fn segment_type(&self, ty: &str) -> bool {
        let mut at = ty;
        // A circle of types never ends.
        for _ in 0..32 {
            if matches!(at, "int" | "float" | "bool" | "string")
                || compiler::text_native(at)
                || self.routing.models.contains(at)
            {
                return true;
            }
            let Some(base) = self.routing.bases.get(at) else {
                // A type made on one of another file, which is not read here.
                return at != ty && at.contains('.');
            };
            at = base;
        }
        false
    }
}

impl Server {
    /// A segment with no parameter in this file: definition and hover reach
    /// the imported function's parameter. It cannot be renamed from here.
    pub(super) fn segment(
        &self,
        uri: &str,
        a: &Analysis<'_>,
        at: usize,
        method: &str,
    ) -> Option<Value> {
        let segment = a
            .routing
            .segments
            .iter()
            .find(|s| s.span.start <= at && at <= s.span.end)?;
        for (alias, function) in &segment.readers {
            let Some(alias) = alias else { continue };
            let Some(path) = a.unique_imports().get(alias.as_ref()).copied().flatten() else {
                continue;
            };
            let Some(owner) = self.imported_uri(uri, path, alias) else {
                continue;
            };
            let Some((file, other, id)) = self.declaration(&owner, function, true, true) else {
                continue;
            };
            let Some(param) = other.parameter(id, &segment.name) else {
                continue;
            };
            let s = &other.symbols[param];
            match method {
                "textDocument/definition" => {
                    return Some(json!({"uri":file,"range":other.range(&s.selection)}));
                }
                "textDocument/hover" => {
                    return Some(json!({"range":a.range(&segment.span),"text":s.signature}));
                }
                _ => break,
            }
        }
        None
    }
}
