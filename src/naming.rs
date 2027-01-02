//! Advisory naming checks for `kscript check`. They never change compilation.
//! Lower camelCase for bindings, functions, constants and enum members.
//! PascalCase for types, enums and components. A lowercase type name is a
//! syntax-level error instead, since a capitalised `catch` word filters by type.
//! External spellings keep their form: import aliases, map keys, record and
//! interface fields, named arguments and library block hooks.
use crate::json::json;
#[cfg(feature = "lsp")]
use crate::maps::BTreeSet;
use crate::maps::HashSet;
use crate::{
    modules::Module,
    syntax::{Arg, Child, E, Expr, Function, S, Stmt},
};
use serde_json::Value;

const NAMING: &str = "KS_NAMING";
const CATCH: &str = "KS_CATCH";
const PASCAL: &str = "Use PascalCase for this type name";

/// A handler named by a block with a `param` hook: its name, how many
/// leading parameters the block fills without the hook, and the `:name`
/// segments of its own and enclosing children's text arguments.
#[cfg(feature = "lsp")]
pub type HandlerUse = (String, usize, BTreeSet<String>, Vec<String>);

#[cfg(feature = "lsp")]
pub fn handler_uses(graph: &[Module]) -> Vec<HandlerUse> {
    let mut found = vec![];
    let Some(entry) = graph.first() else {
        return found;
    };
    visit(&entry.stmts, &mut |item| {
        if let Item::Expr(e) = item
            && let E::Scope(alias, args, items) = &e.kind
            && let E::Name(alias) = &alias.kind
            && let Some(&owner) = entry.imports.get(alias)
        {
            let exported = |name: &str| {
                graph[owner]
                    .stmts
                    .iter()
                    .any(|s| matches!(&s.kind, S::Fn(f) if f.export && f.name == name))
            };
            if exported("param") {
                let skip = usize::from(exported("context"));
                // F22: names the compiler also supplies by kind.
                let mut by_kind = vec![];
                if exported("request") {
                    by_kind.push("request".to_owned());
                }
                for &m in entry.imports.values() {
                    for s in &graph[m].stmts {
                        if let S::Fn(f) = &s.kind
                            && f.export
                            && f.name == "provide"
                            && let Some(t) = f.result.as_deref().and_then(|r| r.strip_suffix('?'))
                            && let Some(c) = t.rsplit('.').next().and_then(|n| {
                                let mut c = n.chars();
                                Some(c.next()?.to_lowercase().chain(c).collect::<String>())
                            })
                        {
                            by_kind.push(c);
                        }
                    }
                }
                handlers(items, skip, &segments(args), &by_kind, &mut found);
            }
        }
    });
    found
}

#[cfg(feature = "lsp")]
fn segments(args: &[crate::syntax::Arg]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for arg in args {
        if let Some(text) = arg.value.path() {
            for part in text.split(':').skip(1) {
                let name: String = part
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    names.insert(name);
                }
            }
        }
    }
    names
}

#[cfg(feature = "lsp")]
fn handlers(
    items: &[Child],
    skip: usize,
    outer: &BTreeSet<String>,
    by_kind: &[String],
    found: &mut Vec<HandlerUse>,
) {
    for child in items {
        let mut names = outer.clone();
        names.extend(segments(&child.args));
        let nested: Option<Vec<Child>> = match (&child.children, &child.body) {
            (Some(nested), _) => Some(nested.clone()),
            (_, Some(body)) => body.iter().map(Child::from_statement).collect(),
            _ => None,
        };
        if let Some(nested) = nested {
            handlers(&nested, skip, &names, by_kind, found);
        } else if let Some(Expr {
            kind: E::Name(handler),
            ..
        }) = child.args.last().and_then(|a| match &a.value.kind {
            E::List(items) => items.last(),
            _ => Some(&a.value),
        }) {
            found.push((handler.clone(), skip, names, by_kind.to_vec()));
        }
    }
}

// Only the developer build warns, and only it compiles what nothing else calls.
#[cfg_attr(not(feature = "lsp"), allow(dead_code))]
/// Warnings for the entry module. Imported packages keep their own spelling.
pub fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    let mut errors = HashSet::from(["Type".to_owned()]);
    let mut types = HashSet::new();
    for module in graph {
        for stmt in &module.stmts {
            if let S::Type(decl) = &stmt.kind {
                errors.insert(decl.name.clone());
                types.insert(decl.name.clone());
            }
        }
        visit(&module.stmts, &mut |item| {
            if let Item::Expr(e) = item
                && let E::Throw(Some(value)) = &e.kind
                && let E::Map(fields, _) = &value.kind
                && let Some((_, kind)) = fields.iter().find(|(key, _)| key == "type")
                && let E::Str(kind) = &kind.kind
            {
                errors.insert(kind.rsplit('.').next().unwrap_or(kind).to_owned());
            }
        });
    }
    let mut lint = Lint {
        source: &entry.source,
        file: entry.path.to_string_lossy().into_owned(),
        errors,
        types,
        found: vec![],
    };
    lint.statements(&entry.stmts);
    redundant_types(entry, &mut lint.found);
    let place = |w: &Value| (w["start"].as_u64(), w["end"].as_u64());
    crate::modules::sort_values(&mut lint.found, &mut |a, b| place(a).cmp(&place(b)));
    // Shared class handlers are copied into every method.
    lint.found.dedup();
    lint.found
}

/// A function that returns a fence needs no result type. Read the source,
/// since loading fills the type in.
fn redundant_types(module: &Module, found: &mut Vec<Value>) {
    // Most files hold no fence, and a second parse would cost `check` a fifth.
    if !module.source.contains("```") {
        return;
    }
    let Ok(tree) = crate::syntax::parse(&module.source) else {
        return;
    };
    for stmt in &tree {
        let S::Fn(f) = &stmt.kind else { continue };
        let Some((label, from, ..)) = crate::syntax::returned_fence(f) else {
            continue;
        };
        // With `let` lines the type is what makes it a view.
        if f.result.is_none()
            || f.body.len() > crate::syntax::prefix_count(f) + 1
            || module.imports.contains_key(label)
            || !["html", "css", "javascript"].contains(&label)
        {
            continue;
        }
        let kept = label == "html"
            && crate::modules::word(&module.imports, "view").is_some()
            && !f.result.as_deref().is_some_and(crate::syntax::view_html);
        let message = if kept {
            "A declared type keeps this html fence as plain text. Remove the type for a view"
        } else {
            "A function that returns a fence needs no result type"
        };
        found.push(json!({
            "code":"KS_RETURN_TYPE","severity":"warning","message":message,
            "file":module.path.to_string_lossy(),"start":stmt.start,"end":from
        }));
    }
}

pub(crate) enum Item<'a> {
    Stmt(&'a Stmt),
    Expr(&'a Expr),
    Function(&'a Function),
}

// Visit every statement and expression, including nested function bodies.
pub(crate) fn visit<'a>(stmts: &'a [Stmt], f: &mut dyn FnMut(Item<'a>)) {
    for stmt in stmts {
        f(Item::Stmt(stmt));
        match &stmt.kind {
            S::Lambda(_, function) => {
                f(Item::Function(function));
                visit(&function.body, f)
            }
            S::Fn(function) => function_parts(function, f),
            S::Try(body, catches, cleanup) => {
                visit(body, f);
                for c in catches {
                    if let Some(e) = &c.filter {
                        expr(e, f)
                    }
                    visit(&c.body, f);
                }
                visit(cleanup, f);
            }
            S::Assign { path, value, .. } => {
                for key in path {
                    expr(key, f)
                }
                expr(value, f)
            }
            S::Bind { value, .. } | S::Constant { value, .. } => expr(value, f),
            S::If(branches, no) => {
                for (test, yes) in branches {
                    expr(test, f);
                    visit(yes, f);
                }
                visit(no, f);
            }
            S::While(test, body) => {
                expr(test, f);
                visit(body, f);
            }
            S::For(each) => {
                expr(&each.items, f);
                if let Some(step) = &each.step {
                    expr(step, f)
                }
                visit(&each.body, f);
            }
            S::Return(Some(e)) | S::Echo(e) | S::Expr(e) | S::Guard(e, _) => expr(e, f),
            S::Apply(e, args) => {
                expr(e, f);
                for arg in args {
                    expr(&arg.value, f)
                }
            }
            S::Type(decl) => {
                for e in &decl.choices {
                    expr(e, f)
                }
            }
            S::AddOn(a) => {
                for e in a.inputs.iter().filter_map(|p| p.default.as_ref()) {
                    expr(e, f)
                }
                visit(a.body.as_deref().unwrap_or_default(), f)
            }
            S::Return(None) | S::Break | S::Continue | S::Import { .. } | S::Reexport { .. } => {}
        }
    }
}

fn function_parts<'a>(function: &'a Function, f: &mut dyn FnMut(Item<'a>)) {
    f(Item::Function(function));
    for p in &function.params {
        if let Some(e) = &p.default {
            expr(e, f)
        }
    }
    visit(&function.body, f)
}

fn children<'a>(items: &'a [Child], f: &mut dyn FnMut(Item<'a>)) {
    for child in items {
        for arg in child
            .args
            .iter()
            .chain(child.modifiers.iter().flat_map(|m| &m.args))
        {
            expr(&arg.value, f)
        }
        if let Some(method) = &child.method {
            function_parts(method, f)
        }
        if let Some(nested) = &child.children {
            children(nested, f)
        }
        if let Some(body) = &child.body {
            visit(body, f)
        }
    }
}

/// The statements of the arms of the `match` that `stmt` runs or takes its
/// value from. Only there can `return` leave from inside an expression.
pub(crate) fn arm_blocks(stmt: &Stmt) -> Vec<&[Stmt]> {
    let mut pending: Vec<_> = value_of(stmt).into_iter().collect();
    let mut found = vec![];
    while let Some(e) = pending.pop() {
        match &e.kind {
            E::Match(_, cases, fallback) => {
                pending.extend(cases.iter().map(|(_, value)| value));
                pending.extend(fallback.iter().map(|(_, value)| &**value));
            }
            E::Block(stmts) => found.push(&stmts[..]),
            _ => {}
        }
    }
    found
}

/// Whether `stmt` runs a `match` whose every arm leaves, as `leaves` tells.
pub(crate) fn every_arm(stmt: &Stmt, leaves: fn(&[Stmt]) -> bool) -> bool {
    fn arm(e: &Expr, leaves: fn(&[Stmt]) -> bool) -> bool {
        match &e.kind {
            E::Match(_, cases, fallback) => {
                cases.iter().all(|(_, value)| arm(value, leaves))
                    && fallback.iter().all(|(_, value)| arm(value, leaves))
            }
            E::Block(stmts) => leaves(stmts),
            E::Throw(_) => true,
            _ => false,
        }
    }
    value_of(stmt).is_some_and(|e| matches!(e.kind, E::Match(..)) && arm(e, leaves))
}

fn value_of(stmt: &Stmt) -> Option<&Expr> {
    match &stmt.kind {
        S::Expr(e) | S::Echo(e) | S::Return(Some(e)) => Some(e),
        S::Bind { value, .. } | S::Assign { value, .. } => Some(value),
        _ => None,
    }
}

pub(crate) fn expr<'a>(e: &'a Expr, f: &mut dyn FnMut(Item<'a>)) {
    f(Item::Expr(e));
    match &e.kind {
        E::Match(subject, arms, fallback) => {
            expr(subject, f);
            for (test, value) in arms {
                expr(test, f);
                expr(value, f);
            }
            if let Some((_, fallback)) = fallback {
                expr(fallback, f);
            }
        }
        E::Throw(Some(x)) | E::Unary(_, x) | E::Property(x, ..) => expr(x, f),
        E::Markup(_, _, x) | E::Parallel(x) | E::Spawn(x) | E::Await(x) => expr(x, f),
        E::Fn(function) => function_parts(function, f),
        E::Catch(x, _, y) | E::Binary(x, _, y) | E::Index(x, y) | E::Safe(x, y) => {
            expr(x, f);
            expr(y, f);
        }
        E::Ternary(x, y, z) => {
            expr(x, f);
            expr(y, f);
            expr(z, f);
        }
        E::Interpolate(items) | E::List(items) | E::Either(items) => {
            for item in items {
                expr(item, f)
            }
        }
        E::Block(stmts) => visit(stmts, f),
        E::Map(fields, _) => {
            for (_, value) in fields {
                expr(value, f)
            }
        }
        E::Method(x, _, args, _) | E::Call(x, args) => {
            expr(x, f);
            for arg in args {
                expr(&arg.value, f)
            }
        }
        E::Scope(x, args, items) => {
            expr(x, f);
            for arg in args {
                expr(&arg.value, f)
            }
            children(items, f);
        }
        E::Throw(None)
        | E::Null
        | E::Bool(_)
        | E::Int(_)
        | E::Float(_)
        | E::Str(_)
        | E::Route(..)
        | E::Fence { .. }
        | E::Handle(_)
        | E::Duration(_)
        | E::Money(_)
        | E::Regex(_)
        | E::Name(_) => {}
    }
}

fn identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Lower camelCase. `_` alone is a placeholder, and one before a name says
/// that nothing reads it.
fn camel(name: &str) -> bool {
    let name = name
        .strip_prefix('_')
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name);
    !identifier(name)
        || name == "_"
        || name.starts_with(|c: char| c.is_ascii_lowercase()) && !name.contains('_')
}

/// A protocol spelling in capitals and digits, such as `GET` or `HTTP2`.
fn protocol(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// PascalCase for declared types, enums and components.
fn pascal(name: &str) -> bool {
    !identifier(name) || name.starts_with(|c: char| c.is_ascii_uppercase()) && !name.contains('_')
}

struct Lint<'a> {
    source: &'a str,
    file: String,
    errors: HashSet<String>,
    types: HashSet<String>,
    found: Vec<Value>,
}

impl Lint<'_> {
    // The syntax tree keeps statement spans. Find the declared word itself.
    fn word(&self, name: &str, from: usize, to: usize, after: Option<&str>) -> (usize, usize) {
        let end = to.min(self.source.len());
        let mut at = from.min(end);
        while let Some(offset) = self.source.get(at..end).and_then(|s| s.find(name)) {
            let start = at + offset;
            let stop = start + name.len();
            let bytes = self.source.as_bytes();
            let edge =
                |i: Option<&u8>| i.is_none_or(|c| !(c.is_ascii_alphanumeric() || *c == b'_'));
            let prefix = self.source[from.min(start)..start].trim_end();
            if edge(start.checked_sub(1).and_then(|i| bytes.get(i)))
                && edge(bytes.get(stop))
                && after.is_none_or(|word| prefix.ends_with(word))
            {
                return (start, stop);
            }
            at = stop;
        }
        (from, to)
    }
    fn warn(&mut self, code: &str, span: (usize, usize), message: &str) {
        self.found.push(json!({
            "code":code,"severity":"warning","message":message,
            "start":span.0,"end":span.1,"file":self.file
        }));
    }
    // The name of a view, a model or a policy, which has to take a capital.
    fn declared(&mut self, name: &str, span: (usize, usize)) {
        if !pascal(name) && !camel(name) {
            self.warn(NAMING, span, PASCAL)
        }
    }
    fn binding(&mut self, name: &str, span: (usize, usize)) {
        if !camel(name) {
            self.warn(NAMING, span, "Use lower camelCase for this name")
        }
    }
    fn statements(&mut self, stmts: &[Stmt]) {
        let mut items = vec![];
        visit(stmts, &mut |item| items.push(item));
        for item in items {
            match item {
                Item::Stmt(stmt) => self.statement(stmt),
                Item::Function(_) => {}
                Item::Expr(e) => {
                    if let E::Catch(input, Some(kind), _) = &e.kind {
                        let at = self.word(kind, input.end, e.end, Some("catch"));
                        self.catch_name(kind, at);
                        self.thrown_by_nothing(kind, input.end, e.end)
                    }
                }
            }
        }
    }
    fn statement(&mut self, stmt: &Stmt) {
        let (start, end) = (stmt.start, stmt.end);
        match &stmt.kind {
            // `orm Book { … }` binds the block to the name it is given.
            S::Bind { name, value, .. }
                if matches!(&value.kind, E::Scope(_, args, _)
                    if args.first().and_then(Arg::implicit_name) == Some(name)) =>
            {
                self.declared(name, self.word(name, start, end, None))
            }
            S::Bind { name, .. } | S::Constant { name, .. } | S::Lambda(name, _) => {
                self.binding(name, self.word(name, start, end, None))
            }
            S::For(each) => {
                let at = self.word(&each.name, start, end, Some("for"));
                self.binding(&each.name, at);
                if let Some(value) = &each.value {
                    self.binding(value, self.word(value, at.1, end, None))
                }
            }
            S::Fn(f) => self.function(f, start, end),
            S::AddOn(a) => {
                self.binding(&a.name, self.word(&a.name, start, end, None));
                for p in &a.inputs {
                    self.binding(&p.name, (p.start, p.end))
                }
            }
            // A tagged enum's payload record has no spelling of its own. Nor
            // has an enum a block declares from its fields or labels.
            S::Type(decl)
                if decl.name.contains('#') || decl.base == "enum" && decl.name.contains('.') => {}
            // `Comment.target` is named after its field.
            S::Type(decl) if decl.base == crate::syntax::UNION && !decl.spans.is_empty() => {}
            S::Type(decl) => {
                // A nested variant is written by its own name alone.
                let name = decl.name.rsplit('.').next().unwrap_or(&decl.name);
                let at = self.word(name, start, end, None);
                if !pascal(name) {
                    self.warn(NAMING, at, PASCAL)
                }
                if decl.base == "enum" {
                    for (member, _) in &decl.members {
                        // A member in capitals keeps an external spelling,
                        // such as the HTTP method `GET`.
                        if protocol(member) {
                            continue;
                        }
                        let span = self.word(member, at.1, end, None);
                        self.binding(member, span)
                    }
                }
            }
            S::Try(_, catches, _) => {
                for c in catches {
                    if let Some(kind) = &c.kind {
                        self.thrown_by_nothing(kind, c.kind_at.0, c.kind_at.1)
                    }
                }
                for c in catches.iter().filter(|c| c.kind.is_none()) {
                    // A shared class handler follows the method it was copied into.
                    let at = self.word(&c.name, start, self.source.len(), Some("catch"));
                    self.catch_name(&c.name, at);
                    self.binding(&c.name, at);
                }
            }
            _ => {}
        }
    }
    fn function(&mut self, f: &Function, start: usize, end: usize) {
        if f.builder.is_some() || self.types.contains(&f.name) {
            return;
        }
        // A class method is lowered to `#Type.method`.
        let method = f.name.rsplit_once('.');
        let name = method.map_or(f.name.as_str(), |(_, m)| m);
        let mut at = self.word(name, start, end, Some("fn"));
        let bare = at == (start, end);
        if bare {
            at = self.word(name, start, end, None)
        }
        // A `view` or an exported block is a function with no `fn` before it.
        if bare && method.is_none() {
            self.declared(name, at)
        } else {
            self.binding(name, at)
        }
        for p in &f.params {
            if p.name != "this" {
                self.binding(&p.name, (p.start, p.end))
            }
        }
    }
    /// A `catch` of a name that no file declares or throws. A type made when the program
    /// runs is not seen, so the warning claims no more than that.
    fn thrown_by_nothing(&mut self, kind: &str, from: usize, to: usize) {
        for part in kind.split('|') {
            if !part.starts_with(char::is_uppercase)
                || part.contains('.')
                || self.errors.contains(part)
                || crate::compiler::error_names::given(part)
            {
                continue;
            }
            let at = self.word(part, from, to, None);
            let said = format!("No file here names an error {part}");
            self.warn("KS_CATCH_UNUSED", at, &said);
            // The code's own words say that the catch never runs, and to remove
            // it. A type made at run time is not seen, so it may be needed.
            if let Some(found) = self.found.last_mut() {
                found["title"] = json!("Catch of a name that no file has");
                found["why"] = json!("No file declares or throws an error of this name.");
                found["help"] = json!("Is the name right?");
            }
        }
    }
    // A lowercase word binds every failure. Flag one that names a known
    // error type apart from case, such as `catch custom` for `Custom`.
    fn catch_name(&mut self, name: &str, at: (usize, usize)) {
        if !name.starts_with(char::is_uppercase)
            && self
                .errors
                .iter()
                .any(|kind| kind != name && kind.eq_ignore_ascii_case(name))
        {
            self.warn(
                CATCH,
                at,
                "A lowercase catch word binds every failure. Capitalise it to filter by type",
            )
        }
    }
}

// The lexer reads money only for codes with a known precision.
#[test]
fn money_literal_codes_match_the_precision_table() {
    for a in b'A'..=b'Z' {
        for b in b'A'..=b'Z' {
            for c in b'A'..=b'Z' {
                let code = String::from_utf8(vec![a, b, c]).unwrap();
                assert_eq!(
                    crate::values::Val::literal(&format!("{code}1")).is_ok(),
                    crate::syntax::money_literal(&format!("{code}1")),
                    "{code}"
                );
            }
        }
    }
}
