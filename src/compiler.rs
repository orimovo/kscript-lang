// Resolve modules, calls and lexical slots once. VM instructions never search package names.
use crate::json::json;
use crate::maps::{self, HashMap, HashSet, ordered};
use crate::{
    modules::Module,
    refinement::{Rule, entry, innermost, rule_id, within},
    syntax::{Arg, E, Expr, Function, Refinement, S, Stmt, UNION},
    values::{TYPES, Val, distinct, fields},
    vm::{Body, Fault, Op, Program},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, Value>;
type Span = (usize, usize);
use crate::modules::defaults::computed;

mod add_ons;
mod answers;
mod arguments;
mod arms;
mod asks;
mod bounds;
mod defaults;
mod derived;
mod dicts;
mod empties;
#[cfg(feature = "docs")]
pub(crate) use add_ons::describe as describe_add_on;
pub(crate) use add_ons::{Fits, list as list_add_ons};
pub(crate) use arguments::{method_flags, method_words};
pub(crate) use derived::link_marks;
mod builders;
mod checks;
mod closures;
mod constants;
mod contracts;
mod crossfield;
mod entry;
mod every;
mod sure;
#[cfg(feature = "ide")]
pub(crate) use builders::compile_builder;
pub use entry::hide_places;
pub(crate) mod error_names;
mod exceptions;
mod families;
pub(crate) mod moments;
mod own_methods;
use own_methods::PICKED_CALL;
#[cfg(feature = "host")]
mod settings;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use settings::settings_plan;
#[cfg(feature = "host")]
pub(crate) use settings::{is_settings, settings_report};
mod exposure;
mod filters;
pub(crate) use exposure::library as model_library;
mod generic_blocks;
mod index;
#[cfg(feature = "debug")]
pub(crate) mod inspect;
mod instances;
mod iteration;
mod literals;
mod mappings;
mod schema;
mod written;
use literals::CIRCLE;
pub(crate) use literals::near_miss;
mod markup;
mod nullability;
mod parallel;
mod patterns;
mod queries;
mod records;
mod relations;
mod scoped;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) mod shell;
mod suggest;
mod tables;
mod takes;
#[cfg(feature = "lsp")]
pub(crate) use tables::declared_table;
mod unions;
mod updates;
use exceptions::Exit;
use nullability::{Facts, accepts_null, exits, merge, non_null, nullable, present};
pub(crate) use relations::{PLAIN, column as snake_case};
pub(crate) use scoped::{
    PAGE_MODIFIER, READS_MODIFIER, form_receiver, page_hook, receiver_hook, scope_child,
    scope_fields, scope_hook, scope_member,
};
fn err(code: &str, span: Span, message: &str) -> Value {
    crate::syntax::diagnostic_at(code, message, span.0, span.1)
}
/// Whether `e` is `name()`.
#[cfg(feature = "host")]
fn bare_call(e: &Expr, name: &str) -> bool {
    matches!(&e.kind, E::Call(f, args)
        if args.is_empty() && matches!(&f.kind, E::Name(found) if found == name))
}
fn describe_messages(rule: &mut Value, written: &[(String, String)]) {
    for (name, message) in written {
        rule["messages"][name] = json!(message);
    }
}
// How `Rule::checks` of a type with no fields holds its own messages.
fn messages(written: &[(String, String)]) -> Vec<crate::Name> {
    let term = |(rule, message): &(String, String)| format!("${rule}:{message}");
    let mut terms: Vec<crate::Name> = written.iter().map(term).collect();
    if !terms.is_empty() {
        terms.push(";".into());
    }
    terms
}
// A written value that breaks a rule is told the rule's own message.
#[cold]
fn refused(rule: &Rule, value: &Val, code: &str, span: Span, text: &str) -> Value {
    let own = rule.broke(value).filter(|_| code == "KS_REFINEMENT");
    let own = own.map(|(_, message)| message).filter(|m| !m.is_empty());
    err(code, span, own.unwrap_or(text))
}
fn dotted(e: &Expr) -> Option<String> {
    match &e.kind {
        E::Name(name) => Some(name.clone()),
        E::Property(target, member, false, _) => Some(format!("{}.{member}", dotted(target)?)),
        _ => None,
    }
}
fn span(e: &Expr) -> Span {
    (e.start, e.end)
}
fn known(t: &str) -> bool {
    let t = t.strip_prefix("hidden ").unwrap_or(t);
    t.len() <= 256
        && t.split('|').all(|part| {
            let base = innermost(part);
            base == "any" || TYPES.contains(&base)
        })
}
/// `unknown_type` at the name of that type.
#[cold]
#[inline(never)]
fn no_type(at: Span, t: &str) -> Value {
    let part = t
        .split('|')
        .map(innermost)
        .find(|&base| base != "any" && !TYPES.contains(&base))
        .unwrap_or(t);
    let mut error = err("KS_TYPE", at, &unknown_type(t));
    // A misused `Self` is about the whole signature, and it is not unknown.
    if !part.starts_with("Self") {
        error["named"] = json!(part.trim_end_matches('?'));
    }
    error
}
// Name the core type that replaces a removed alias.
fn unknown_type(t: &str) -> String {
    if t.split('.')
        .next()
        .unwrap_or(t)
        .trim_end_matches(['?', '[', ']'])
        == "Self"
    {
        return text!("Self stands for the model of a self function. Only its parameters and its result, as in Paged<Self>, take it").into();
    }
    let alias = t.split('|').find_map(|part| match innermost(part) {
        "text" => Some(text!("text with string")),
        "number" => Some(text!("number with float or int")),
        _ => None,
    });
    match alias {
        Some(fix) => format!("Unknown type. Replace {fix}"),
        None => text!("Unknown or private type").into(),
    }
}
// Native values with checked text input and a canonical string representation.
pub(crate) fn text_native(ty: &str) -> bool {
    crate::domain::TYPES.contains(&ty)
        || matches!(
            ty,
            "handle" | "email" | "money" | "duration" | "filePath" | "uuid"
        )
}
pub(crate) fn receiver(t: &str) -> &str {
    let base = t.trim_end_matches('?');
    if is_hidden(base) {
        "hidden"
    } else if base.contains('|') {
        "any"
    } else if base.ends_with("[]") {
        "list"
    } else if entry(base).is_some() {
        "map"
    } else {
        base
    }
}
/// The first name of `a.b.c`.
fn root(e: &Expr) -> Option<&str> {
    match &e.kind {
        E::Name(name) => Some(name),
        E::Property(owner, _, false, _) => root(owner),
        _ => None,
    }
}
/// `t` with `part`, a slice of it, written as `with`.
pub(crate) fn replaced(t: &str, part: &str, with: &str) -> String {
    let at = part.as_ptr() as usize - t.as_ptr() as usize;
    format!("{}{with}{}", &t[..at], &t[at + part.len()..])
}
/// `models.Book.New` as the text of a type.
pub(crate) fn spelled(e: &Expr) -> Option<String> {
    match &e.kind {
        E::Name(name) => Some(name.clone()),
        E::Property(owner, name, false, _) => Some(format!("{}.{name}", spelled(owner)?)),
        _ => None,
    }
}
/// `bytes` never becomes text implicitly, so the checker refuses it where a
/// value is written as text.
fn is_bytes(t: &str) -> bool {
    innermost(t) == "bytes"
}
fn bytes_error(at: Span) -> Value {
    err(
        "KS_TYPE",
        at,
        text!("bytes is not text. Use ->utf8Text() or ->toBase64()"),
    )
}
/// Whether a type spelling is `hidden T`.
pub(crate) fn is_hidden(t: &str) -> bool {
    t.starts_with("hidden ")
}
/// The `.name` in `[.name]`, which parses as the shorthand callback.
fn field_reference(e: &Expr) -> Option<&str> {
    let E::Fn(f) = &e.kind else { return None };
    let ([param], [stmt]) = (&f.params[..], &f.body[..]) else {
        return None;
    };
    let S::Return(Some(body)) = &stmt.kind else {
        return None;
    };
    match &body.kind {
        E::Property(base, name, false, _) if matches!(&base.kind, E::Name(n) if *n == param.name) => {
            Some(name)
        }
        _ => None,
    }
}
fn hidden_error(at: Span) -> Value {
    err(
        "KS_HIDDEN",
        at,
        text!("A hidden value is read only through ->reveal()"),
    )
}
// Typed lists also expose the generic list operations.
pub(crate) fn accepts_receiver(declared: &str, actual: &str) -> bool {
    declared == receiver(actual) || declared == actual.trim_end_matches('?')
}

// The compiler supplies just the requested name from each direct import's
// index. Completion supplies the visible declarations for the same selection.
pub(crate) enum Extension<'a> {
    Export(&'a str, usize, &'a Function),
    Conflict(&'a str, &'a str),
}
pub(crate) fn extensions<'a>(
    graph: &[Module],
    kind: &str,
    actual: Option<&Refinement>,
    candidates: impl Iterator<Item = (&'a str, usize, &'a Function)>,
) -> maps::BTreeMap<&'a str, Extension<'a>> {
    let mut methods = maps::BTreeMap::new();
    for (alias, owner, f) in candidates {
        let Some(p) = f.params.first() else { continue };
        // The file that declares a function needs no export of it, and its
        // alias is empty.
        if !(f.export || alias.is_empty())
            || p.name != "self"
            || p.optional
            || p.default.is_some()
            || p.group.is_some()
            || p.ty == "any"
            || p.ty.contains(['?', '|'])
        {
            continue;
        }
        // A named receiver keeps its base operations. An extension on a
        // declared type must resolve to that same declaration in this graph.
        let matches = if known(&p.ty) {
            // `list<T>` with a type variable is `any[]`: any list.
            accepts_receiver(&p.ty, kind)
                || p.ty == "any[]" && receiver(kind) == "list"
                || p.ty == "any{}" && receiver(kind) == "map"
        } else {
            actual.is_some_and(|rule| match declaration(graph, owner, &p.ty) {
                Some(declared) => std::ptr::eq(declared, rule),
                // `Book.Query` is declared nowhere. The call holds it to the
                // rows of `Book`.
                None => p.ty.ends_with(".Query") && rule.name == "Model",
            })
        };
        if !matches {
            continue;
        }
        let name = f.name.as_str();
        methods
            .entry(name)
            .and_modify(|entry| {
                // One library may be here twice, also as the member of a bundle.
                if let Extension::Export(first, known, _) = entry
                    && *known != owner
                {
                    *entry = Extension::Conflict(first, alias)
                }
            })
            .or_insert_with(|| {
                if crate::domain::methods()
                    .any(|(recv, n, _, _)| n == name && accepts_receiver(recv, kind))
                {
                    Extension::Conflict("core", alias)
                } else {
                    Extension::Export(alias, owner, f)
                }
            });
    }
    methods
}

/// Whether the language itself answers `name` on a value of `base`.
fn built_in(base: &str, name: &str) -> bool {
    matches!(name, "reveal" | "hide" | "isHidden")
        || matches!(name, "map" | "filter" | "count" | "sortBy")
            && matches!(receiver(base), "list" | "any")
        || crate::domain::methods().any(|(recv, n, ..)| n == name && accepts_receiver(recv, base))
}

// Only direct imports can turn labels into calls. The same lookup determines
// whether a fence can be a literal default, refinement exclusion or constant.
type Blocks<'a> = HashMap<&'a str, usize>;

fn docblock(module: &Module) -> Option<&Function> {
    module.stmts.iter().find_map(|s| match &s.kind {
        S::Fn(f) if f.name == "docblock" => Some(f),
        _ => None,
    })
}

fn block_result(f: &Function) -> Option<&str> {
    let [p] = f.params.as_slice() else {
        return None;
    };
    if !f.export || p.optional || p.default.is_some() || p.group.is_some() || p.ty != "string" {
        return None;
    }
    f.result.as_deref()
}

/// Whether every function that this expression can give is written in it.
#[cfg(feature = "host")]
fn written_here(value: &Expr) -> bool {
    match &value.kind {
        E::Fn(_) => true,
        E::List(items) => items.iter().all(written_here),
        E::Map(entries, _) => entries.iter().all(|(_, value)| written_here(value)),
        _ => false,
    }
}

pub(crate) fn docblock_result<'a>(
    graph: &'a [Module],
    owner: usize,
    label: &str,
) -> Option<&'a str> {
    match graph[owner]
        .imports
        .get(label)
        .and_then(|&id| docblock(&graph[id]))
    {
        Some(f) => block_result(f),
        None => Some("string"),
    }
}

/// In a program with a handler, a value of the run that does not fit its type
/// or rule raises a failure that the handler can take, as a typed boundary
/// does. A value that is written in the program was already refused by `check`.
/// Without a handler the instructions stay as they were.
fn catch_refusals(program: &mut Program) {
    let handles = |b: &Body| b.ops.iter().any(|op| matches!(op, Op::Guard(..)));
    if !program.bodies.iter().any(handles) {
        return;
    }
    let Program {
        bodies, strings, ..
    } = program;
    for body in bodies {
        // The check of a list or a record that a method has just changed in
        // place stays as it is: it may be the only holder of the value. What
        // the method adds is checked before it (`runtime::refused_addition`).
        for at in 0..body.ops.len() {
            let after = crate::vm::follows_update(&body.ops, at, strings);
            let op = &mut body.ops[at];
            let Some(ty) = checked(*op, strings).filter(|_| !after) else {
                continue;
            };
            let found = strings.iter().position(|held| **held == *ty);
            *op = Op::Boundary(found.unwrap_or_else(|| {
                strings.push(ty.into());
                strings.len() - 1
            }));
        }
    }
}

/// The key of the boundary that checks as `op` does, if it is a check.
fn checked(op: Op, strings: &[std::rc::Rc<str>]) -> Option<String> {
    match op {
        Op::Refine(id, nullable, false) => {
            Some(format!("*#{id}{}", if nullable { "?" } else { "" }))
        }
        Op::Cast(k) => Some(format!("${}", strings[k])),
        _ => None,
    }
}

/// The currencies of two written amounts that differ. One side may be written
/// as text, which is read as money beside an amount.
fn two_currencies(a: &Expr, b: &Expr) -> Option<(String, String)> {
    if !matches!(a.kind, E::Money(_)) && !matches!(b.kind, E::Money(_)) {
        return None;
    }
    let currency = |e: &Expr| match &e.kind {
        E::Money(s) | E::Str(s) => match Val::literal(s) {
            Ok(Val::Money(currency, _)) => Some((*currency).to_owned()),
            _ => None,
        },
        _ => None,
    };
    currency(a).zip(currency(b)).filter(|(a, b)| a != b)
}

fn literal(e: &Expr, blocks: &Blocks<'_>) -> Option<std::result::Result<Val, String>> {
    Some(match &e.kind {
        E::Int(i) => Ok(Val::Int(*i)),
        E::Bool(b) => Ok(Val::Bool(*b)),
        E::Float(n) => Ok(Val::Float(*n)),
        E::Null => Ok(Val::Null),
        E::Str(s) => Ok(Val::Str(s.as_str().into())),
        E::Fence {
            label,
            body,
            indent,
            shape: None,
            ..
        } if !blocks.contains_key(label.as_str()) => Ok(Val::Str(
            crate::syntax::block_text(body, indent).as_ref().into(),
        )),
        E::Money(s) | E::Duration(s) | E::Handle(s) => Val::literal(s),
        _ => Val::literal(patterns::pattern_text(e)?),
    })
}

pub struct Compiled {
    pub program: Program,
    pub symbols: Value,
    pub types: Value,
    /// Warnings, of which the production command tells `KS_SKIPPED` only.
    pub notes: Vec<Value>,
    sources: Vec<(String, Vec<Span>)>,
    // Whether each body belongs to the application rather than a package.
    own: Vec<bool>,
    // The body that stands for a declared function used as a value, and the
    // body of that function. `test.replace` is given the first.
    #[cfg(feature = "testing")]
    wraps: Vec<(usize, usize)>,
    // Bodies of a package that a test may replace all the same.
    #[cfg(all(feature = "testing", feature = "host"))]
    hooks: Vec<usize>,
    // The function that starts a script.
    entry: Option<usize>,
}
impl Compiled {
    #[cfg(feature = "testing")]
    pub(crate) fn wraps(&self) -> &[(usize, usize)] {
        &self.wraps
    }
    /// What `test.replace` may be given: the application's own functions, and
    /// the hook of a package that asks a test for an answer.
    #[cfg(feature = "testing")]
    pub(crate) fn replaceable(&self) -> Vec<bool> {
        #[allow(unused_mut)]
        let mut bodies = self.own.clone();
        #[cfg(feature = "host")]
        for &hook in &self.hooks {
            bodies[hook] = true;
        }
        bodies
    }
    pub fn disassemble(&self) -> Value {
        let bodies:Vec<_>=self.program.bodies.iter().enumerate().map(|(id,body)|{
            let (file,spans)=&self.sources[id];
            let instructions:Vec<_>=body.ops.iter().zip(spans).enumerate()
                .map(|(pc,(op,(start,end)))|json!({"pc":pc,"op":format!("{op:?}"),"start":start,"end":end}))
                .collect();
            json!({"id":id,"file":file,"locals":body.slots,"instructions":instructions})
        }).collect();
        let strings: Vec<_> = self.program.strings.iter().map(|s| &**s).collect();
        json!({"bodies":bodies,"functions":self.symbols,"types":self.types,"strings":strings,"layouts":self.program.slots})
    }
    pub fn diagnostic(&self, f: Fault) -> Value {
        let (path, spans) = &self.sources[f.body];
        let mut diag = err(&f.code, spans[f.pc], text!("Execution failed"));
        diag["file"] = json!(path);
        #[cfg(feature = "host")]
        if f.code == "KS_SETTING" || f.code == "KS_THROW" && self.reads_settings(&f) {
            settings::describe(&mut diag);
        }
        if let Some(sides) = crate::checked::sides()
            && f.code == "KS_ASSERT"
        {
            diag["left"] = json!(sides.left);
            diag["right"] = json!(sides.right);
            diag["operator"] = json!(sides.operator);
        }
        // The receiver was untyped, so only running found the missing method.
        // Where the warning of that call says more, so does the failure.
        if f.code == "KS_METHOD"
            && let Some(&Op::Method(name, _)) = self
                .program
                .bodies
                .get(f.body)
                .and_then(|b| b.ops.get(f.pc))
        {
            diag["method"] = json!(updates::short(&self.program.strings[name as usize]));
            if let Some(note) = self.notes.iter().find(|note| {
                note["code"] == TYPE_LOST
                    && note["start"] == diag["start"]
                    && note["file"] == diag["file"]
            }) {
                diag["message"] = note["message"].clone();
            }
        }
        // Faults inside a package name the application's own call into it.
        if !self.own[f.body]
            && let Some(&(body, pc)) = f.callers.iter().rev().find(|(b, _)| self.own[*b])
            && let Some(&(start, end)) = self.sources[body].1.get(pc)
        {
            diag["callSite"] = json!({"file":self.sources[body].0,"start":start,"end":end});
        }
        diag
    }
}

/// The warning of a method that only a value with a written type finds.
const TYPE_LOST: &str = "KS_TYPE_LOST";

const REBUILD: &str = "Assign into a plain list or map, or rebuild the value";

/// The kind of a binding that only hides an outer `any`.
const SKIPPED: &str = "#skipped";

#[derive(Clone)]
struct Binding {
    slot: usize,
    kind: String,
    mutable: bool,
    // A block-declared model carried by this value (F8).
    model: Option<queries::Model>,
    // A `let` or `const` of texts that are written in the program.
    written: bool,
    // The type of a `let` of a written list, for finding a method.
    listed: Option<String>,
    // `spawn` gave it, so only `await` reads it.
    task: bool,
    #[cfg(feature = "debug")]
    start_pc: usize,
}

// Only a debugger launch asks for this side table. Keep statement boundaries
// separate from the finer expression spans used for diagnostics.
#[cfg(feature = "debug")]
#[derive(Default)]
pub(crate) struct DebugInfo {
    pub module: usize,
    // Deferred block methods have no entry in the symbol table.
    pub name: String,
    pub statements: Vec<(usize, usize)>, // (pc, source byte)
    // Inner scopes end first, so the first that is visible is the one meant.
    pub locals: Vec<Local>,
    pub handlers: Vec<exceptions::Handler>,
}
#[cfg(feature = "debug")]
pub(crate) struct Local {
    pub name: String,
    pub slot: usize,
    pub kind: String,
    pub range: std::ops::Range<usize>,
    /// Declared directly in the body, in no loop, branch or other block.
    pub outer: bool,
}
#[cfg(feature = "debug")]
impl Local {
    /// A local function has no value of its own to show, and `#` names are
    /// the compiler's.
    pub fn shown(&self) -> bool {
        self.kind != "#lambda" && !self.name.starts_with('#')
    }
}

/// What a debugger learns while its program is compiled.
#[cfg(feature = "debug")]
#[derive(Default)]
pub(crate) struct Debugging<'q> {
    pub bodies: Vec<DebugInfo>,
    /// The constants of each file. Code holds their values, no local does.
    pub constants: Vec<Vec<(String, Val)>>,
    question: Option<inspect::Question<'q>>,
}
#[derive(Default)]
struct Loop {
    first_local: usize,
    /// How long `leaned` was when the loop began.
    mark: usize,
    breaks: Vec<usize>,
    continues: Vec<usize>,
}
struct Constant {
    value: Val,
    kind: String,
    op: Option<Op>,
    /// The text of a duration, money or handle literal, which its code reads.
    written: Option<String>,
}

struct DeferredBody {
    module: usize,
    body: Body,
    spans: Vec<Span>,
    #[cfg(feature = "debug")]
    debug: Option<DebugInfo>,
}

/// The defaults being filled in, each inside the one before it.
#[derive(Default)]
struct Filling {
    /// Each one's place, and whether it has filled another.
    within: Vec<((usize, Span), bool)>,
    /// How many of those under the outermost one have filled another.
    filled: usize,
    /// How deep the building was at the outermost one.
    base: usize,
}

struct Context<'a> {
    /// The program is the plan of one builder (`compile_builder`).
    plans: bool,
    modules: &'a [Module],
    entry: Option<usize>,
    blocks: Vec<Blocks<'a>>,
    functions: Vec<(usize, &'a Function)>,
    // `(constructor, parameter)` to the module that declared its default.
    default_owners: HashMap<(usize, usize), usize>,
    filling: Filling,
    /// How many expressions and maps are being built one inside another.
    nesting: usize,
    /// A model and the rule for one its library gives back.
    returned: Vec<(usize, usize)>,
    // Each rule with the copy that takes a library's or code's own values.
    opened: Vec<(usize, usize)>,
    /// Copies of a model's rule that check what its library is given.
    views: Vec<(usize, records::View, usize)>,
    /// The record each such copy checks.
    copies: HashMap<usize, usize>,
    /// The types whose methods a call picks between when it runs.
    picked: HashSet<usize>,
    /// How often the code being compiled now is compiled, for the picks around
    /// it. See `own_methods.rs`.
    pick_copies: usize,
    /// Rules that a declaring file checks its own values with, and the rule
    /// each was made from.
    twins: Vec<(usize, usize)>,
    // Trait methods compiled once per composing type, by (type id, method).
    stamped: HashMap<(usize, String), (usize, usize)>,
    // Methods of a composed interface that read fields only a composing type
    // has. They are callable on the composing types, not on the interface.
    self_only: Vec<usize>,
    /// The methods that change `this`, and their names. `wrote_this` is set
    /// while one is probed.
    takes: HashSet<usize>,
    take_names: HashSet<String>,
    wrote_this: bool,
    names: Vec<HashMap<&'a str, usize>>,
    type_ids: Vec<HashMap<&'a str, usize>>,
    declarations: Vec<&'a Refinement>,
    constants: Vec<HashMap<&'a str, usize>>,
    // Scalar top-level `const` bindings that declared functions may read.
    // A repeated name maps to None and stays an ordinary duplicate binding.
    local_constants: Vec<HashMap<&'a str, Option<usize>>>,
    /// The constants that a hidden function makes: its number and type.
    hoisted: HashMap<(usize, &'a str), (usize, String)>,
    /// The list type of each constant that is a written list, by function.
    listed_constants: Vec<(usize, String)>,
    /// The value of each of those that is written with no type, by function.
    written_values: Vec<(usize, Val)>,
    /// The operations that surely run, by module and span.
    sure: sure::Sure,
    /// Those of them that an importing file may read.
    exported_values: std::collections::HashSet<(usize, &'a str)>,
    /// The constants of imported files that they do not export.
    private_constants: std::collections::HashSet<(usize, &'a str)>,
    /// Whether every result of a function is written: see `written.rs`.
    written: std::cell::RefCell<HashMap<usize, bool>>,
    /// The further databases that the application lists for this program.
    databases: Vec<String>,
    constant_values: Vec<Constant>,
    program: Program,
    deferred: Vec<DeferredBody>,
    closures: Vec<closures::Compiled>,
    parallel: Vec<parallel::Entry>,
    /// Each set of groups that a pattern of the program has.
    shapes: Vec<patterns::Shape>,
    /// The rule of each `parallel` result, by field names and kinds.
    record_ids: HashMap<BTreeMap<String, String>, usize>,
    strings: HashMap<std::rc::Rc<str>, usize>,
    /// The rule of each written `fn(..)` type, by module and spelling.
    signatures: HashMap<(usize, String), usize>,
    /// Each signature rule by its kinds, so equal ones share an ID.
    signature_ids: HashMap<BTreeMap<String, String>, usize>,
    /// Generic record instances by declaration and resolved argument kinds.
    instances: HashMap<(usize, Vec<String>), usize>,
    /// Each instance's declaration and arguments, for matching and spelling.
    instance_of: HashMap<usize, (usize, Vec<String>)>,
    instance_count: HashMap<usize, usize>,
    instance_sites: HashMap<usize, Span>,
    /// Instances whose rules wait for the signature rules' IDs.
    pending: Vec<usize>,
    /// Whether any type is a union, so other programs skip looking for one.
    unions: bool,
    /// The union each type holds, by rule and what was asked.
    held: std::cell::RefCell<HashMap<(usize, bool, bool), Option<usize>>>,
    /// Whether each type asked about holds a sealed one.
    sealed_in: std::cell::RefCell<HashMap<usize, bool>>,
    constructing: bool,
    /// Warnings found while compiling, such as a skipped model field.
    notes: Vec<Value>,
    /// The program's link tables, read when the first relation needs them.
    links: std::cell::OnceCell<relations::Links>,
    tables: std::cell::RefCell<tables::Tables>,
    /// The outermost add-on of each function that has one, or why it cannot
    /// run, by the function's address.
    wrapped: HashMap<*const Function, Result<usize>>,
    /// What each compiled add-on wraps, by its body.
    next: HashMap<usize, add_ons::Next>,
    /// Arguments copied for add-ons so far.
    forwarded: usize,
    /// Each use of an add-on that reads `call.key` or `slot`.
    keyed: Vec<add_ons::Keyed>,
    /// Library hooks that receive a guard's decision, as `->can` on a route.
    guard_hooks: HashSet<usize>,
    /// A digest of every source, made once one is needed.
    identity: Option<String>,
    /// The mistakes after the first, when all of them are wanted.
    further: Option<Vec<Value>>,
    /// The settings the application declares.
    #[cfg(feature = "host")]
    settings: settings::Settings,
}

fn rule_literal(e: &Expr, blocks: &Blocks<'_>) -> Option<std::result::Result<Val, String>> {
    if let E::Unary(op, x) = &e.kind
        && op == "-"
        && let E::Int(value) = x.kind
    {
        return Some(
            value
                .checked_neg()
                .map(Val::Int)
                .ok_or_else(|| "KS_OVERFLOW".into()),
        );
    }
    literal(e, blocks)
}

/// The text of a number written where a decimal goes, so that it is exact and
/// never a binary fraction first, and how many instructions the number built.
fn written_decimal(e: &Expr) -> Option<(Expr, usize)> {
    let number = |e: &Expr| match &e.kind {
        E::Int(n) => Some(n.to_string()),
        E::Float(n) if n.is_finite() => Some(format!("{n}")),
        _ => None,
    };
    let (text, built) = match &e.kind {
        E::Unary(sign, of) if sign == "-" => (format!("-{}", number(of)?), 2),
        _ => (number(e)?, 1),
    };
    let written = Expr {
        kind: E::Str(text),
        start: e.start,
        end: e.end,
    };
    Some((written, built))
}

/// Whether a list of values of this type has it as its item type.
fn item_type(kind: &str) -> bool {
    matches!(kind, "int" | "float" | "string" | "bool" | "duration")
        || kind.strip_suffix("[]").is_some_and(item_type)
}

// The declared type a `#id[]` list holds.
pub(crate) fn item_rule(t: &str) -> Option<usize> {
    rule_id(t.trim_end_matches('?').strip_suffix("[]")?)
}

pub(crate) const REFINEMENT_BASES: &[&str] = &["int", "handle", "string"];
// Made only by a setting where a type is used, as `uuid(version: 4)`.
const SET_BASES: &[&str] = &["email", "uuid"];

// Add the fields of the interfaces `decl` composes with `with [..]`.
#[inline(never)]
fn compose(
    cx: &Context<'_>,
    owner: usize,
    decl: &Refinement,
    at: Span,
    rule: &mut Rule,
) -> Result<()> {
    if decl.with.is_empty() {
        return Ok(());
    }
    let traits = cx.traits(cx.type_ids[owner][decl.name.as_str()], at)?;
    // A method two interfaces both provide needs an own definition.
    let id = cx.type_ids[owner][decl.name.as_str()];
    for (at_trait, &first) in traits.iter().enumerate() {
        for name in cx.method_names(first) {
            if traits[at_trait + 1..]
                .iter()
                .any(|&other| cx.method_names(other).any(|n| n == name))
                && !cx.method_names(id).any(|own| own == name)
            {
                return Err(err(
                    "KS_DUPLICATE",
                    at,
                    text!("Composed interfaces share a method"),
                ));
            }
        }
    }
    cx.check_variant(owner, decl, &traits, at)?;
    cx.check_marks(id, &traits, at)?;
    for &id in &traits {
        let (module, trait_decl) = (cx.owner_of(id), cx.declarations[id]);
        for (key, kind) in trait_decl.members.iter().filter(|(key, _)| key != "#class") {
            let field = cx.checked_type(module, kind, at)?;
            let mut field = cx.inline_rule(module, &trait_decl.name, key, field);
            if trait_decl.optional.contains(key) && !field.ends_with('?') {
                field.push('?');
            }
            match rule.fields.get(key) {
                Some(existing) if *existing != field => {
                    return Err(err(
                        "KS_DUPLICATE",
                        at,
                        text!("Composed field types differ"),
                    ));
                }
                Some(_) => {}
                None => {
                    if trait_decl.optional.contains(key) {
                        rule.optional.insert(key.clone());
                    }
                    rule.fields.insert(key.clone(), field);
                }
            }
        }
    }
    Ok(())
}

// Signature rules have no source declaration. This stands in wherever a
// rule ID is looked up as one.
static SIGNATURE: Refinement = Refinement {
    export: false,
    sealed: false,
    members: Vec::new(),
    optional: Vec::new(),
    name: String::new(),
    base: String::new(),
    min: None,
    max: None,
    written: [None, None],
    one_of: false,
    fold: 0,
    with: Vec::new(),
    pattern: None,
    choices: Vec::new(),
    spans: Vec::new(),
    error: false,
    hidden: false,
    private: Vec::new(),
    mapping: None,
    rules: vec![],
    asked: None,
    messages: vec![],
    tidy: None,
    check: None,
    requires: Vec::new(),
    params: Vec::new(),
    contract: Vec::new(),
    defaults: Vec::new(),
};

/// A match arm's variant, its payload record and the names it binds.
type VariantPattern = (String, usize, Vec<(String, String)>);

fn sealed_error(at: Span) -> Value {
    err(
        "KS_SEALED",
        at,
        text!("Only the declaring module can create this sealed type"),
    )
}
fn private_error(at: Span) -> Value {
    err(
        "KS_PRIVATE",
        at,
        text!("This field is private to the file that declares it"),
    )
}
fn make_rule(cx: &Context<'_>, owner: usize, decl: &Refinement, at: Span) -> Result<Rule> {
    let decl = &*crate::modules::named_rules::named_values(cx.modules, owner, decl, at)
        .map_err(|refused| err(refused.code, refused.at, refused.message))?;
    let blocks = &cx.blocks[owner];
    // A tagged enum's members name the record holding each variant's payload.
    let tagged = decl.base == "enum" && decl.members.iter().any(|(_, kind)| kind.contains('#'));
    let mut made = bounds::Made {
        base: "",
        of: None,
        item: None,
        hidden: decl.hidden,
    };
    // A `json` mapping's rule is filled once every struct has its own.
    let base = match decl.base.as_str() {
        "json" => "map",
        "enum" if tagged => "tagged",
        UNION => UNION,
        "enum" if !decl.members.is_empty() => "string",
        // Only a component has no field at all.
        "interface" => "map",
        "set" if decl.name.contains('#') => "set",
        _ => {
            made = cx.made_on(owner, decl, at)?;
            made.base
        }
    };
    let ([min, max], currency) = bounds::bounds(decl, base, at)?;
    if decl.fold != 0 && base != "string" {
        return Err(err(
            "KS_REFINEMENT",
            at,
            text!("Mapping flags need a string base"),
        ));
    }
    let pattern = match decl.pattern.as_deref() {
        Some((text, flags, start, end)) if base == "string" || SET_BASES.contains(&base) => {
            // A quoted pattern with an escape has no place in the source for
            // each of its characters.
            let plain = end - start == text.len() + 2 + flags.len();
            let made = crate::regex::Regex::new(text, flags);
            let at = (*start, *end);
            Some(std::sync::Arc::new(made.map_err(|fault| {
                patterns::wrong(text, flags, &fault, at, plain)
            })?))
        }
        Some((.., start, end)) => {
            return Err(err(
                "KS_REFINEMENT",
                (*start, *end),
                text!("Patterns need a string base"),
            ));
        }
        None => None,
    };
    // A sealed type compiles to a rule that no runtime value satisfies (an
    // empty `oneOf`), so dynamic data can never become one in either backend.
    if decl.sealed
        && (base != "string"
            || decl.min.or(decl.max).is_some()
            || decl.fold != 0
            || pattern.is_some()
            || decl.one_of
            || decl.tidy.is_some()
            || decl.check.is_some()
            || !decl.choices.is_empty())
    {
        return Err(err(
            "KS_REFINEMENT",
            at,
            text!("A sealed type wraps a string and takes no rules"),
        ));
    }
    let mut rule = Rule {
        shape: 0,
        base,
        min,
        max,
        one_of: decl.one_of || decl.sealed,
        fold: decl.fold,
        pattern,
        text: vec![],
        numbers: vec![],
        variants: vec![],
        // A type with fields replaces these with the rules between them.
        checks: messages(&decl.messages),
        // Their bodies are known once the functions are numbered.
        hooks: [(&decl.tidy, true), (&decl.check, false)]
            .into_iter()
            .filter(|(named, _)| named.is_some())
            .map(|(_, tidy)| crate::refinement::Hook {
                tidy,
                body: usize::MAX,
                run: None,
            })
            .collect(),
        fields: BTreeMap::new(),
        optional: distinct(decl.optional.iter().cloned()),
        // An inline field rule is reported as its base type, never its
        // internal `Name#field` spelling.
        name: match decl.name.contains('#') && base != "map" {
            true => base.to_owned(),
            false => decl.name.clone(),
        },
        hidden: made.hidden,
    };
    let of = made.of.map(|id| ("#of", format!("#{id}")));
    let item = made.item.map(|item| ("#item", item));
    let currency = currency.map(|code| ("#currency", code));
    for (key, value) in [of, item, currency].into_iter().flatten() {
        rule.fields.insert(key.into(), value);
    }
    for (i, (key, kind)) in decl.members.iter().enumerate() {
        if tagged {
            let id = cx.type_ids[owner]
                .get(kind.as_str())
                .ok_or_else(|| err("KS_TYPE", at, text!("Unknown payload record")))?;
            rule.fields.insert(key.clone(), format!("#{id}"));
        } else if decl.base == "enum" {
            rule.variants.push(key.clone());
        } else {
            let at = match decl.spans.get(i) {
                Some(&at) => at,
                None if base == UNION => unions::written_at(&cx.modules[owner], at, i),
                None => at,
            };
            cx.check_derived(owner, decl, key, kind, at)?;
            let mut field =
                cx.inline_rule(owner, &decl.name, key, cx.checked_type(owner, kind, at)?);
            // An optional field reads as `null` when absent, so its type is nullable.
            if rule.optional.contains(key) && !field.ends_with('?') {
                field.push('?');
            }
            rule.fields.insert(key.clone(), field);
        }
    }
    compose(cx, owner, decl, at, &mut rule)?;
    if let Some(item) = rule.fields.get("#item").filter(|_| base == "set") {
        rule.name = format!("set<{item}>");
    }
    maps::sort(&mut rule.variants);
    // An error has its status there, see `answers`.
    for item in decl.choices.iter().filter(|_| !decl.error) {
        let value = rule_literal(item, blocks)
            .ok_or_else(|| {
                err(
                    "KS_REFINEMENT",
                    span(item),
                    text!("Expected a literal rule value"),
                )
            })?
            .and_then(|v| v.coerce(base))
            .map_err(|code| err(&code, span(item), text!("Invalid rule value")))?;
        match value {
            Val::Int(n) => rule.numbers.push(n),
            Val::Handle(s) => rule.text.push(s.to_string()),
            Val::Str(s) => {
                // A literal the mapping would change could never match.
                if decl.fold != 0 && crate::refinement::fold(decl.fold, &s) != *s {
                    return Err(err(
                        "KS_REFINEMENT",
                        span(item),
                        text!("Rule value is not normalised"),
                    ));
                }
                rule.text.push(s.to_string())
            }
            _ => return Err(err("KS_TYPE", span(item), text!("Invalid rule value"))),
        }
    }
    maps::sort(&mut rule.text);
    rule.text.dedup();
    maps::sort(&mut rule.numbers);
    rule.numbers.dedup();
    Ok(rule)
}

// Qualified names follow one direct import. Only exported declarations
// cross that boundary. The editor can use the same lookup on a partial AST.
fn type_owner<'a>(graph: &[Module], owner: usize, kind: &'a str) -> Option<(usize, &'a str)> {
    // `Page<Issue>` names the declaration `Page` for the editor's lookups.
    let name = kind.trim_end_matches('?');
    let name = name.split_once('<').map_or(name, |(head, _)| head);
    let module = &graph[owner];
    if let Some(found) = module.qualified(name) {
        return Some(found);
    }
    // A listed name, or the `Book` of a listed `Book.Field`.
    let first = name.split_once('.').map_or(name, |(first, _)| first);
    match module.named.get(first) {
        Some(alias) => Some((*module.imports.get(alias)?, name)),
        // A block-declared `Book.Field` is a local dotted name.
        None => Some((owner, name)),
    }
}

pub(crate) fn declaration<'a>(
    graph: &'a [Module],
    owner: usize,
    kind: &str,
) -> Option<&'a Refinement> {
    let (module, name) = type_owner(graph, owner, kind)?;
    graph[module]
        .stmts
        .iter()
        .find_map(|stmt| match &stmt.kind {
            S::Type(decl) if decl.name == name && (owner == module || decl.export) => Some(decl),
            _ => None,
        })
}

impl<'a> Context<'a> {
    /// The rule that checks a list item by item, made once.
    fn list_rule(&mut self, item: usize) -> usize {
        let name = match self.declarations[item].name.as_str() {
            "" => format!("{}[]", self.program.rules[item].name),
            name => format!("{name}[]"),
        };
        self.item_rules("list", &format!("#{item}"), &name)
    }

    fn new(modules: &'a [Module], first: usize, every: bool) -> Result<Self> {
        let mut cx = Self {
            plans: false,
            modules,
            entry: None,
            functions: vec![],
            stamped: HashMap::new(),
            default_owners: HashMap::new(),
            filling: Default::default(),
            nesting: 0,
            returned: vec![],
            opened: vec![],
            views: vec![],
            copies: HashMap::new(),
            picked: Default::default(),
            pick_copies: 0,
            twins: vec![],
            self_only: vec![],
            takes: HashSet::new(),
            take_names: HashSet::new(),
            wrote_this: false,
            blocks: vec![],
            names: vec![],
            type_ids: vec![HashMap::new(); modules.len()],
            declarations: vec![],
            constants: vec![HashMap::new(); modules.len()],
            local_constants: vec![HashMap::new(); modules.len()],
            private_constants: Default::default(),
            hoisted: Default::default(),
            listed_constants: vec![],
            written_values: Default::default(),
            sure: Default::default(),
            exported_values: Default::default(),
            written: Default::default(),
            databases: modules
                .iter()
                .flat_map(Module::databases)
                .map(str::to_owned)
                .collect(),
            constant_values: vec![],
            program: Program::default(),
            strings: HashMap::new(),
            signatures: HashMap::new(),
            signature_ids: HashMap::new(),
            instances: HashMap::new(),
            instance_of: HashMap::new(),
            instance_count: HashMap::new(),
            instance_sites: HashMap::new(),
            pending: vec![],
            unions: false,
            held: Default::default(),
            sealed_in: Default::default(),
            constructing: true,
            notes: vec![],
            links: Default::default(),
            tables: Default::default(),
            deferred: vec![],
            closures: vec![],
            parallel: vec![],
            shapes: vec![],
            record_ids: HashMap::new(),
            wrapped: HashMap::new(),
            next: HashMap::new(),
            forwarded: 0,
            keyed: vec![],
            guard_hooks: HashSet::new(),
            identity: None,
            further: every.then(Vec::new),
            #[cfg(feature = "host")]
            settings: Default::default(),
        };
        for (owner, module) in modules.iter().enumerate() {
            sure::operations(owner, &module.stmts, &mut cx.sure);
        }
        // Assign stable IDs before binding fields, defaults or signatures.
        // A record can mention a later declaration or an imported enum.
        let mut rules = Vec::new();
        for (owner, module) in modules.iter().enumerate() {
            cx.blocks.push(
                module
                    .imports
                    .iter()
                    .filter_map(|(alias, &m)| docblock(&modules[m]).map(|_| (alias.as_str(), m)))
                    .collect(),
            );
            if owner < first {
                continue;
            }
            let mut local = HashMap::new();
            for (index, stmt) in module.stmts.iter().enumerate() {
                let S::Type(decl) = &stmt.kind else { continue };
                let name = decl.name.as_str();
                let at = (stmt.start, stmt.end);
                if crate::syntax::money_literal(name) {
                    return Err(in_declaration(
                        module,
                        index,
                        err("KS_DUPLICATE", at, text!("Reserved for a money literal")),
                    ));
                }
                if known(name)
                    || name == "Self"
                    || module.imports.contains_key(name)
                    || local.insert(name, (decl, at, index)).is_some()
                {
                    return Err(in_declaration(
                        module,
                        index,
                        err("KS_DUPLICATE", at, text!("Duplicate or reserved type")),
                    ));
                }
            }
            for (name, (decl, at, index)) in ordered(local) {
                cx.type_ids[owner].insert(name, rules.len());
                cx.declarations.push(decl);
                rules.push((owner, decl, at, index));
            }
        }
        // Written instances take the IDs after the declarations, ahead of
        // the signature rules that may name them.
        for (owner, module) in modules.iter().enumerate().skip(first) {
            let mut written = vec![];
            instances::written_instances(&module.stmts, &mut written);
            for (spelled, at) in written {
                cx.intern_spelled(owner, &spelled, at)
                    .map_err(|e| in_module(module, e))?;
            }
        }
        let signatures = cx.intern_signatures(first)?;
        for (owner, decl, at, index) in rules {
            let id = cx.program.rules.len();
            let rule = if decl.params.is_empty() {
                make_rule(&cx, owner, decl, at).and_then(|mut rule| {
                    cx.mark_private(id, at, &mut rule)?;
                    let library = exposure::library(&modules[owner], &decl.name);
                    if library.is_some_and(|library| modules[library].keeps_records()) {
                        // Refused here, before a program can keep one.
                        let marked = rule.fields.iter().find(|f| rule.private(f.0).is_some());
                        if let Some((name, _)) = marked {
                            return Err(private_column(at, name));
                        }
                        // A private field has a lock of its own.
                        let hidden = rule
                            .fields
                            .iter()
                            .filter(|(name, kind)| is_hidden(kind) && rule.private(name).is_none());
                        let marks: Vec<_> = hidden.map(|(n, _)| format!("sealed {n}")).collect();
                        if !marks.is_empty() {
                            // A checked value of the record keeps this shape,
                            // also through a write, and data has none.
                            rule.shape = crate::values::CLOSED | (id as u32 + 1);
                            rule.text.extend(marks);
                        }
                    }
                    Ok(rule)
                })
            } else {
                cx.erased_rule(id, at)
            }
            .map_err(|e| in_declaration(&modules[owner], index, e))
            .or_else(|e| cx.keep(Err(e)).map(|()| Rule::default()))?;
            // Each declared error is one of its own, whatever another is
            // called, so what a check makes of it says which.
            let mut rule = rule;
            if decl.error {
                rule.shape = id as u32 + 1;
            }
            cx.program.rules.push(rule);
        }
        cx.close_field_enums();
        cx.typed_hooks(first)?;
        cx.kept()?;
        cx.finish_instances()?;
        cx.finish_checks(first)?;
        cx.finish_asks(first)?;
        cx.finish_mappings(first)?;
        for rule in signatures {
            cx.declarations.push(&SIGNATURE);
            cx.program.rules.push(rule);
        }
        // A member's field may name a signature.
        cx.finish_unions(first)?;
        for (owner, module) in modules.iter().enumerate().skip(first) {
            for (index, stmt) in module.stmts.iter().enumerate() {
                let (name, ty, value, private) = match &stmt.kind {
                    S::Constant { name, ty, value } => (name, ty, value, false),
                    // A `const` of an imported file is held to the same
                    // literals, and stays its own.
                    S::Bind {
                        mode,
                        name,
                        ty,
                        value,
                    } if owner != 0 && mode == "const" => (name, ty, value, true),
                    _ => continue,
                };
                let key = name.as_str();
                if private {
                    cx.private_constants.insert((owner, key));
                }
                if module.imports.contains_key(key)
                    || cx.type_ids[owner].contains_key(key)
                    || cx.constants[owner].contains_key(key)
                    || key == "assert"
                    || crate::syntax::money_literal(key)
                {
                    return Err(in_declaration(
                        module,
                        index,
                        err(
                            "KS_DUPLICATE",
                            (stmt.start, stmt.end),
                            text!("Duplicate or reserved constant"),
                        ),
                    ));
                }
                let checked = match cx.check_constant(owner, ty.as_deref(), value) {
                    Ok(checked) => checked,
                    // It may be made of constants: see `constants.rs`.
                    Err(_)
                        if matches!(
                            value.kind,
                            E::List(_) | E::Map(..) | E::Call(..) | E::Name(_) | E::Property(..)
                        ) =>
                    {
                        continue;
                    }
                    Err(e) => return Err(in_declaration(module, index, e)),
                };
                cx.constants[owner].insert(key, cx.constant_values.len());
                cx.constant_values.push(checked);
            }
        }
        for (owner, module) in modules.iter().enumerate().skip(first) {
            for stmt in &module.stmts {
                let S::Bind {
                    mode,
                    name,
                    ty,
                    value,
                } = &stmt.kind
                else {
                    continue;
                };
                let key = name.as_str();
                // An enum member keeps its local binding and declared enum type.
                if mode != "const"
                    || matches!(value.kind, E::Property(..))
                    || module.imports.contains_key(key)
                    || cx.constants[owner].contains_key(key)
                    || crate::syntax::money_literal(key)
                {
                    continue;
                }
                // Other constant expressions stay ordinary script bindings.
                let Ok(checked) = cx.check_constant(owner, ty.as_deref(), value) else {
                    continue;
                };
                let index = cx.constant_values.len();
                cx.constant_values.push(checked);
                cx.local_constants[owner]
                    .entry(key)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(index));
            }
        }
        cx.finish_answers(first)?;
        Ok(cx)
    }

    // Imported declarations are data. Never invoke functions, evaluate
    // interpolation or construct collections when importing a package.
    fn check_constant(&self, owner: usize, declared: Option<&str>, e: &Expr) -> Result<Constant> {
        let at = span(e);
        let written = match &e.kind {
            E::Handle(s) | E::Duration(s) | E::Money(s) => Some(s.clone()),
            _ => None,
        };
        let value = match &e.kind {
            E::Int(_)
            | E::Float(_)
            | E::Bool(_)
            | E::Str(_)
            | E::Unary(..)
            | E::Handle(_)
            | E::Duration(_)
            | E::Money(_)
            | E::Fence { .. } => rule_literal(e, &self.blocks[owner])
                .transpose()
                .map_err(|code| err(&code, at, text!("Invalid constant literal")))?,
            E::Property(_, member, false, _) if self.enum_member(owner, e)?.is_some() => {
                Some(Val::Str(member.as_str().into()))
            }
            _ => match patterns::pattern_text(e) {
                Some(text) => Some(Val::literal(text).map_err(|_| {
                    let fault = patterns::compiled(text, e.start).err();
                    fault.unwrap_or_else(|| err("KS_REGEX", at, "Invalid pattern"))
                })?),
                None => None,
            },
        }
        .ok_or_else(|| {
            err(
                "KS_CONST",
                at,
                text!("A constant of a module is written out: a value, or a list, map or struct of constants"),
            )
        })?;
        let kind = match declared {
            Some(t) => self.checked_type(owner, t, at)?,
            None => value.ty().into(),
        };
        if text_native(&kind) {
            // Keep the scalar for bytecode and validate the same conversion
            // as a typed local, even when the import is unused.
            value
                .clone()
                .coerce(&kind)
                .map_err(|code| err(&code, at, text!("Invalid native constant")))?;
        } else if self.underlying(&kind) != value.ty() {
            return Err(err(
                "KS_TYPE",
                at,
                text!("Constant literal does not match its declared type"),
            ));
        }
        if let Some(id) = rule_id(&kind) {
            if self.runs_code(id) {
                return Err(err("KS_CHECK", at, checks::CONSTANT));
            }
            let rule = &self.program.rules[id];
            rule.check(value.clone(), false, false, &self.program.rules)
                .map_err(|code| {
                    let text = text!("Invalid constant for the declared type");
                    refused(rule, &value, &code, at, text)
                })?;
        }
        Ok(Constant {
            value,
            kind,
            op: None,
            written,
        })
    }

    fn exported_constant(&self, owner: usize, e: &Expr) -> Option<usize> {
        match &e.kind {
            E::Name(name) => self.constants[owner].get(name.as_str()).copied(),
            E::Property(base, name, false, _) => {
                let E::Name(alias) = &base.kind else {
                    return None;
                };
                let id = *self.modules[owner].imports.get(alias)?;
                if self.private_constants.contains(&(id, name.as_str())) {
                    return None;
                }
                self.constants[id].get(name.as_str()).copied()
            }
            _ => None,
        }
    }
    // What a parameter default means in the module that wrote it, before it
    // is held to the parameter's type.
    fn default_value(
        &self,
        owner: usize,
        default: &Expr,
        expected: &str,
    ) -> Result<std::result::Result<Val, String>> {
        Ok(if let Some(value) = empties::empty(default) {
            self.empty_default(value, expected)
        } else if computed(default).is_some() {
            // Known only when it runs. Its own function checks its type.
            Err("KS_DEFAULT".into())
        } else if let Some(index) = self.exported_constant(owner, default) {
            let constant = &self.constant_values[index];
            let value = constant.value.clone();
            if text_native(&constant.kind) {
                value.coerce(&constant.kind)
            } else {
                Ok(value)
            }
        } else if let E::Name(member) = &default.kind
            && rule_id(expected).is_some_and(|id| {
                self.program.rules[id]
                    .variants
                    .binary_search(member)
                    .is_ok()
            })
        {
            Ok(Val::Str(member.as_str().into()))
        } else if let E::Property(_, member, _, _) = &default.kind
            && self.enum_member(owner, default)?.is_some()
        {
            Ok(Val::Str(member.as_str().into()))
        } else {
            rule_literal(default, &self.blocks[owner]).ok_or_else(|| {
                // Neither a constant nor a member of the enum.
                let mut root = default;
                while let E::Property(base, ..) = &root.kind {
                    root = base;
                }
                let text = match &root.kind {
                    E::Name(name) => crate::modules::defaults::reads(name),
                    _ => text!("Expected a value that is known here").into(),
                };
                err("KS_DEFAULT", span(default), &text)
            })?
        })
    }
    fn check_default(&self, owner: usize, default: &Expr, expected: &str) -> Result<()> {
        if computed(default).is_some() {
            return Ok(());
        }
        let at = span(default);
        let failed = |code: String| err(&code, at, "Invalid default");
        let value = self
            .default_value(owner, default, expected)?
            .map_err(failed)?;
        match rule_id(expected) {
            Some(id) => {
                let nullable = expected.ends_with('?');
                self.check_written(id, &value, nullable, false)
                    .map_err(|code| {
                        let rule = &self.program.rules[id];
                        refused(rule, &value, &code, at, "Invalid default")
                    })?;
            }
            None => drop(value.coerce(expected).map_err(failed)?),
        }
        Ok(())
    }
    /// Holds a written value to its type while building. `tidy:` and `check:`
    /// run when the program does: only the other rules of a type with a check
    /// are tried, none of a type that tidies, and there is then no converted
    /// value to keep.
    fn check_written(
        &self,
        id: usize,
        value: &Val,
        nullable: bool,
        choice: bool,
    ) -> std::result::Result<Option<Val>, String> {
        let rules = &self.program.rules;
        if !self.runs_code(id) {
            return rules[id]
                .check(value.clone(), nullable, choice, rules)
                .map(Some);
        }
        let rule = &rules[id];
        if rule.hooks.iter().any(|hook| hook.tidy) {
            // The rules look at what `tidy:` gives, so only the base is known.
            if !(nullable && *value == Val::Null || choice && *value == Val::Bool(false)) {
                value.clone().coerce(rule.base)?;
            }
        } else if !rule.hooks.is_empty() {
            let bare = Rule {
                hooks: vec![],
                ..rule.clone()
            };
            bare.check(value.clone(), nullable, choice, rules)?;
        }
        Ok(None)
    }
    // Composed interfaces may give one field several defaults. One that
    // composes another overrides it. The rest must agree.
    fn check_composed_defaults(&self, traits: &[usize], own: &[&str], at: Span) -> Result<()> {
        let mut found: Vec<(&str, usize, Val)> = vec![];
        for &t in traits {
            let owner = self.owner_of(t);
            let name = self.declarations[t].name.as_str();
            let params = self.modules[owner]
                .stmts
                .iter()
                .find_map(|s| match &s.kind {
                    S::Fn(f) if f.name == name => Some(&f.params),
                    _ => None,
                });
            for p in params.into_iter().flatten() {
                let Some(default) = &p.default else { continue };
                if own.contains(&p.name.as_str()) {
                    continue;
                }
                let expected = self.resolve(owner, &p.ty);
                // Nothing shows that two that have to run agree.
                if let Some(name) = computed(default) {
                    found.push((&p.name, t, Val::Str(format!("{owner} {name}").into())));
                    continue;
                }
                // An invalid default already failed its declaration.
                if let Ok(value) = self.default_value(owner, default, &expected)? {
                    let value = match rule_id(&expected) {
                        Some(_) => value,
                        None => value.clone().coerce(&expected).unwrap_or(value),
                    };
                    found.push((&p.name, t, value));
                }
            }
        }
        let mut kept: HashMap<&str, &Val> = HashMap::new();
        for (field, t, value) in &found {
            let overridden = found.iter().any(|(other, s, _)| {
                other == field && s != t && self.traits(*s, at).is_ok_and(|all| all.contains(t))
            });
            if !overridden && kept.insert(field, value).is_some_and(|v| v != value) {
                return Err(err(
                    "KS_DUPLICATE",
                    at,
                    &format!("Composed defaults differ for {field}"),
                ));
            }
        }
        Ok(())
    }
    // Every `requires name: T` of the composed interfaces must be a field of
    // the final receiver with exactly that type. The error is at the
    // composing declaration and names the requirement's declaration.
    fn check_requirements(&self, id: usize, traits: &[usize]) -> Result<()> {
        let decl = &self.declarations[id];
        let module = self.owner_of(id);
        let at = self.modules[module]
            .stmts
            .iter()
            .find(|s| matches!(&s.kind, S::Fn(f) if f.name == decl.name))
            .map_or((0, 0), |s| (s.start, s.end));
        for &t in std::iter::once(&id).chain(traits) {
            let contributor = &self.declarations[t];
            let owner = self.owner_of(t);
            for (name, ty, start, end) in &contributor.requires {
                let want = self.resolve(owner, ty);
                let have = std::iter::once((id, module))
                    .chain(traits.iter().map(|&c| (c, self.owner_of(c))))
                    .find_map(|(c, m)| {
                        self.declarations[c]
                            .members
                            .iter()
                            .find(|(field, _)| field == name)
                            .map(|(_, ty)| self.resolve(m, ty))
                    });
                if have.as_deref() == Some(want.as_str()) {
                    continue;
                }
                let how = if have.is_some() {
                    text!("has another type")
                } else {
                    "is missing"
                };
                let mut diag = err(
                    "KS_FIELD",
                    at,
                    &format!(
                        "{} requires {name}: {ty}, which {how} on {}",
                        contributor.name, decl.name
                    ),
                );
                diag["related"] = json!({"start": start, "end": end});
                diag["relatedFile"] = json!(self.modules[owner].path.to_string_lossy());
                diag["requirement"] = json!(name);
                return Err(diag);
            }
        }
        Ok(())
    }
    fn lookup(&self, owner: usize, t: &str) -> Option<usize> {
        if let Some((head, args)) = instances::split_instance(t.trim_end_matches('?')) {
            return self.instance_lookup(owner, head, &args);
        }
        let (module, name) = type_owner(self.modules, owner, t)?;
        let id = *self.type_ids[module].get(name)?;
        (owner == module || self.declarations[id].export).then_some(id)
    }
    // Rules made for lists have no declaration and are never sealed.
    fn sealed(&self, id: usize) -> bool {
        self.declarations.get(id).is_some_and(|d| d.sealed)
    }
    // `Book.Id` when `id` is a model's own ID type. Only a lowered block
    // declares a dotted name with a scalar base.
    fn model_id(&self, id: usize) -> Option<&'a str> {
        self.declarations
            .get(id)
            .map(|d| d.name.as_str())
            .filter(|name| name.ends_with(".Id"))
    }
    // The module that declares type `id`.
    fn owner_of(&self, id: usize) -> usize {
        let id = self.base_of(id);
        let name = self.declarations[id].name.as_str();
        (0..self.type_ids.len())
            .find(|&m| self.type_ids[m].get(name) == Some(&id))
            .unwrap_or_default()
    }
    // Interfaces composed with `with [..]`: the named ones first, then theirs.
    // Each must be a visible interface. A cycle or a long chain is an error.
    fn traits(&self, id: usize, at: Span) -> Result<Vec<usize>> {
        let mut found = vec![];
        let mut queue = vec![id];
        let mut next = 0;
        while let Some(&current) = queue.get(next) {
            next += 1;
            let owner = self.owner_of(current);
            for name in &self.declarations[current].with {
                let error = self.declarations[current].error;
                let trait_id = self
                    .lookup(owner, name)
                    .filter(|&t| self.declarations[t].base == "interface")
                    .filter(|&t| !error || self.declarations[t].error);
                // An error may extend a name that nothing declares.
                if error && trait_id.is_none() {
                    let short = name.rsplit('.').next();
                    let known = families::PARENTS.iter().any(|p| short == Some(p.0));
                    if known && !name.contains('.') {
                        continue;
                    }
                    let text = text!("An error extends a declared error or a known name");
                    return Err(err("KS_TYPE", at, text));
                }
                let trait_id = trait_id.ok_or_else(|| {
                    let mut error = err(
                        "KS_TYPE",
                        at,
                        text!("Expected a visible interface to compose"),
                    );
                    error["named"] = json!(name);
                    error
                })?;
                if trait_id == id {
                    let text = if error {
                        text!("An error cannot extend itself")
                    } else {
                        text!("An interface cannot compose itself")
                    };
                    return Err(err("KS_TYPE", at, text));
                }
                if !found.contains(&trait_id) {
                    found.push(trait_id);
                    queue.push(trait_id);
                }
                if found.len() > 32 {
                    return Err(err("KS_LIMIT", at, text!("Too many composed interfaces")));
                }
            }
        }
        Ok(found)
    }
    // The method names an interface declares.
    fn method_names(&self, id: usize) -> impl Iterator<Item = &str> {
        let prefix = format!("#{}.", self.declarations[id].name);
        self.modules[self.owner_of(id)]
            .stmts
            .iter()
            .filter_map(move |stmt| match &stmt.kind {
                S::Fn(f) => f.name.strip_prefix(prefix.as_str()),
                _ => None,
            })
    }
    // A method of the type itself, else of an interface it composes. The
    // latter is a copy compiled for this type, so `this` has the composing
    // type, while its names resolve in the interface's own module.
    fn method_of(&self, caller: usize, id: usize, name: &str) -> Option<(usize, usize)> {
        let stamp = self.stamped.get(&(id, name.to_owned())).copied();
        // A composed method calling a sibling on `this` stays in its module.
        if let Some((owner, _)) = stamp.filter(|&(owner, _)| owner == caller) {
            return stamp.filter(|_| owner == caller);
        }
        let module = self.owner_of(id);
        // Only the caller's own module and its direct imports.
        if module != caller && !self.modules[caller].imports.values().any(|&m| m == module) {
            return None;
        }
        let key = format!("#{}.{name}", self.declarations[id].name);
        match self.names[module].get(key.as_str()) {
            Some(method) if self.self_only.contains(method) => None,
            Some(&method) => Some((module, method)),
            // A type made on a type has its methods, wherever it goes itself.
            None => stamp.or_else(|| {
                let made_on = rule_id(self.program.rules[id].fields.get("#of")?)?;
                self.method_of(module, made_on, name)
            }),
        }
    }
    /// A `Book.Field` value is any visible field. A hidden one is only named
    /// as a word at a call, so data read into the type cannot choose it.
    fn close_field_enums(&mut self) {
        for id in 0..self.program.rules.len() {
            let rule = &self.program.rules[id];
            let closed = |text: &str| text.strip_prefix("sealed ").map(str::to_owned);
            let hidden: Vec<String> = rule.text.iter().filter_map(|t| closed(t)).collect();
            if hidden.is_empty() {
                continue;
            }
            let owner = self.owner_of(id);
            let name = format!("{}.Field", self.declarations[id].name);
            if let Some(&fields) = self.type_ids[owner].get(name.as_str()) {
                let variants = &mut self.program.rules[fields].variants;
                variants.retain(|v| !hidden.iter().any(|h| h.as_str() == v.as_str()));
            }
        }
    }
    /// A hook gets its row from the library as a plain map, which is no
    /// model with a hidden field, so such a signature is refused here.
    fn typed_hooks(&self, first: usize) -> Result<()> {
        const HOOKS: [&str; 6] = [
            "creating", "saving", "created", "saved", "deleting", "deleted",
        ];
        for (owner, module) in self.modules.iter().enumerate().skip(first) {
            for (name, &id) in &self.type_ids[owner] {
                if id >= self.program.rules.len() || !self.closed(id) {
                    continue;
                }
                let Some((_, header, _)) = exposure::declared(module, name) else {
                    continue;
                };
                for arg in header {
                    let hook = arg.label.as_deref().is_some_and(|l| HOOKS.contains(&l));
                    let E::Name(function) = &arg.value.kind else {
                        continue;
                    };
                    // The function table is not made yet, so read the file.
                    let typed = hook
                        && module.stmts.iter().any(|stmt| {
                            let S::Fn(f) = &stmt.kind else {
                                return false;
                            };
                            f.name == *function
                                && f.params.iter().any(|p| p.ty.trim_end_matches('?') == *name)
                        });
                    if typed {
                        let text = format!(
                            "{name} has a hidden field, so a hook takes its row as a map: fn {function}(row: map)"
                        );
                        let at = (arg.value.start, arg.value.end);
                        return Err(in_module(module, err("KS_HIDDEN", at, &text)));
                    }
                }
            }
        }
        Ok(())
    }
    /// What `Book.Query` names: the model `Book` and the type `Model` of the
    /// library that declared it.
    fn query_of(&self, owner: usize, t: &str) -> Option<(queries::Model, usize)> {
        let name = t.trim_end_matches('?').strip_suffix(".Query")?;
        if self.lookup(owner, t.trim_end_matches('?')).is_some() {
            return None;
        }
        let record = self.lookup(owner, name)?;
        let decl = self
            .declarations
            .get(record)
            .filter(|d| !d.spans.is_empty())?;
        let module = self.owner_of(record);
        let fields = *self.type_ids[module].get(format!("{}.Field", decl.name).as_str())?;
        // A signature is read before the rules of the file are made.
        let library = exposure::library(&self.modules[module], &decl.name)?;
        Some(((record, fields), self.lookup(library, "Model")?))
    }
    fn resolve(&self, owner: usize, t: &str) -> String {
        if let Some(spec) = t.strip_prefix(derived::FROM) {
            // A source that fails is reported where the field is declared.
            return self
                .derived(owner, spec, (0, 0))
                .map_or_else(|_| t.to_owned(), |d| d.kind);
        }
        if let Some(inner) = t.strip_prefix("hidden ") {
            let inner = self.resolve(owner, inner);
            return match is_hidden(&inner) {
                true => inner,
                false => format!("hidden {inner}"),
            };
        }
        if t.starts_with("fn(") {
            return match self.signatures.get(&(owner, t.to_owned())) {
                Some(id) => format!("#{id}"),
                None => t.to_owned(),
            };
        }
        // A map names a hidden value type by its rule alone, as a list does,
        // also where a type argument filled it in.
        if t.contains("map<hidden ") {
            return self.resolve(owner, &t.replace("map<hidden ", "map<"));
        }
        // `Book[]` is a list of the declared type.
        let plain = t.trim_end_matches('?');
        // `Book.Query` is the model library's `Model`, of the rows of `Book`.
        if let Some((_, id)) = self.query_of(owner, t) {
            return format!("#{id}{}", &t[plain.len()..]);
        }
        if let Some(item) = plain.strip_suffix("[]")
            && !item.ends_with("[]")
            && let Some(id) = self.lookup(owner, item)
        {
            return format!("#{id}[]{}", &t[plain.len()..]);
        }
        // `map<Book>`, `map<list<Book>>`, `list<map<Book>>`.
        let held = innermost(plain);
        if plain.contains("map<")
            && let Some(id) = self.lookup(owner, held)
        {
            return replaced(t, held, &format!("#{id}"));
        }
        if let Some(id) = self.lookup(owner, t) {
            let mark = match self.covered(id) {
                true => "hidden ",
                false => "",
            };
            return format!("{mark}#{id}{}", if t.ends_with('?') { "?" } else { "" });
        }
        t.to_owned()
    }
    // The declaration itself and the interfaces it composes, each of which
    // may mark fields `private`.
    fn contributors(&self, gid: usize, at: Span) -> Result<Vec<usize>> {
        let mut all = vec![gid];
        if !self.declarations[gid].with.is_empty() {
            all.extend(self.traits(gid, at)?);
        }
        Ok(all)
    }
    /// Tie a struct with private fields to its own type: `numbers` holds the
    /// ID and `text` the private fields (see `Rule::private`).
    pub(crate) fn mark_private(&self, gid: usize, at: Span, rule: &mut Rule) -> Result<()> {
        if rule.base != "map" {
            return Ok(());
        }
        // A struct's mark does not say which type arguments checked it, so a
        // covered value's type cannot depend on one.
        let decl = self.declarations[gid];
        for (name, kind) in &decl.members {
            let generic = kind
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| decl.params.iter().any(|p| p == word));
            if generic && decl.access(name) == Some(true) {
                return Err(err(
                    "KS_TYPE",
                    at,
                    text!("A private field cannot have a type parameter type yet"),
                ));
            }
        }
        for id in self.contributors(gid, at)? {
            for (name, set) in &self.declarations[id].private {
                let set = if *set { "set " } else { "" };
                rule.text.push(format!("{set}{name}"));
            }
        }
        if !rule.text.is_empty() {
            maps::sort(&mut rule.text);
            rule.text.dedup();
            rule.numbers = vec![gid as i64];
            // A value of a type that this one composes becomes this one: the
            // file that sets those fields made it. Only when that file sets
            // them all, and none is covered.
            let set = |id: usize| {
                let mut names: Vec<_> = self.declarations[id].private.iter().collect();
                maps::sort(&mut names);
                names.dedup();
                names.iter().all(|(_, set)| *set) && names.len() == rule.text.len()
            };
            for id in self.contributors(gid, at)? {
                if id != gid && self.declarations[gid].params.is_empty() && set(id) {
                    rule.numbers.push(id as i64 + 2);
                }
            }
        }
        Ok(())
    }
    /// The module that declared `name` of this record `private` or `private
    /// set`, and whether it is the latter.
    fn private_field(&self, id: usize, name: &str) -> Option<(usize, bool)> {
        let gid = self.base_of(id);
        let rule = self.program.rules.get(id)?;
        let set = !rule.private(name)?;
        self.contributors(gid, (0, 0))
            .ok()?
            .into_iter()
            .find(|&t| self.declarations[t].private.iter().any(|(n, _)| n == name))
            .map(|t| (self.owner_of(t), set))
    }
    /// The same, for the record a static kind names.
    fn private_of(&self, kind: &str, name: &str) -> Option<(usize, bool)> {
        self.private_field(rule_id(kind.strip_prefix("hidden ").unwrap_or(kind))?, name)
    }

    /// A struct field written `T with { .. }` checks its own rule in place
    /// of `T`, keeping the `hidden` mark and `?`.
    fn inline_rule(&self, owner: usize, record: &str, field: &str, kind: String) -> String {
        let name = format!("{record}#{field}");
        // A variant's payload record is also `Name#field`, and is no rule.
        let Some(&id) = self.type_ids[owner]
            .get(name.as_str())
            .filter(|&&id| REFINEMENT_BASES.contains(&self.declarations[id].base.as_str()))
        else {
            return kind;
        };
        let mark = if is_hidden(&kind) { "hidden " } else { "" };
        let nullable = if kind.ends_with('?') { "?" } else { "" };
        format!("{mark}#{id}{nullable}")
    }
    /// The record a function constructs, when it is one's constructor.
    fn constructs(&self, owner: usize, id: usize) -> Option<usize> {
        let f = self.functions[id - 1].1;
        self.type_ids[owner].get(f.name.as_str()).copied()
    }

    /// The kind of a record's field that has an inline rule, its own or a
    /// composed one. A function sharing a record's name is its constructor.
    fn ruled_field(&self, owner: usize, record: &str, field: &str) -> Option<String> {
        let &id = self.type_ids[owner].get(record)?;
        let kind = self.program.rules.get(id)?.fields.get(field)?;
        let plain = kind.strip_prefix("hidden ").unwrap_or(kind);
        let decl = self.declarations[rule_id(plain)?];
        (decl.name.contains('#') && REFINEMENT_BASES.contains(&decl.base.as_str()))
            .then(|| kind.clone())
    }
    fn checked_type(&self, owner: usize, t: &str, at: Span) -> Result<String> {
        if let Some(spec) = t.strip_prefix(derived::FROM) {
            return Ok(self.derived(owner, spec, at)?.kind);
        }
        let resolved = self.resolve(owner, t);
        if self.names_mapping(&resolved) {
            return Err(err("KS_TYPE", at, text!("A JSON mapping is not a type")));
        }
        // A generic type inside a map needs its arguments too.
        let (written, named) = match resolved.contains("map<") {
            true => (innermost(t), innermost(&resolved)),
            false => (t, resolved.as_str()),
        };
        if !written.contains('<')
            && let Some(id) = rule_id(named)
            && self.generic_declaration(id)
        {
            return Err(err(
                "KS_TYPE",
                at,
                text!("A generic type needs its type arguments, as in Page<Issue>"),
            ));
        }
        let plain = resolved.strip_prefix("hidden ").unwrap_or(&resolved);
        if !known(plain)
            && rule_id(plain).is_none()
            && item_rule(plain).is_none()
            && self.held_rule(plain).is_none()
        {
            return Err(no_type(at, t));
        }
        Ok(resolved)
    }
    // Every declared add-on names visible types, used or not.
    fn check_add_ons(&self, module: usize) -> Result<()> {
        let stmts = &self.modules[module].stmts;
        for (index, stmt) in stmts.iter().enumerate() {
            let S::AddOn(add_on) = &stmt.kind else {
                continue;
            };
            let at = (stmt.start, stmt.end);
            if stmts.iter().enumerate().any(|(i, other)| {
                i != index
                    && match &other.kind {
                        S::AddOn(a) => a.name == add_on.name,
                        S::Fn(f) => f.name == add_on.name,
                        S::Type(t) => t.name == add_on.name,
                        S::Constant { name, .. } => *name == add_on.name,
                        _ => false,
                    }
            }) {
                return Err(err(
                    "KS_DUPLICATE",
                    at,
                    text!("The name is already declared"),
                ));
            }
            for ty in add_on.params.iter().flatten().chain(&add_on.result) {
                if !add_on.vars.contains(ty) {
                    self.checked_type(module, ty, at)?;
                }
            }
            self.check_inputs(module, add_on)?;
            add_ons::check_body(&self.modules[module], add_on, at)?;
        }
        Ok(())
    }
    fn names_mapping(&self, kind: &str) -> bool {
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        rule_id(innermost(kind))
            .and_then(|id| self.declarations.get(id))
            .is_some_and(|d| d.base == "json")
    }
    /// The struct, or union of structs, that `T` or `models.T` names.
    fn form_type(&self, owner: usize, target: &Expr) -> Result<Option<usize>> {
        let Some(name) = spelled(target) else {
            return Ok(None);
        };
        let structs = |id: usize| {
            let decl = self.declarations[id];
            matches!(decl.base.as_str(), "interface" | UNION)
                && !decl.error
                && !self.generic_declaration(id)
        };
        let id = type_owner(self.modules, owner, &name)
            .and_then(|(module, name)| self.type_ids[module].get(name).copied());
        let Some(id) = id.filter(|&id| structs(id)) else {
            return Ok(None);
        };
        if self.lookup(owner, &name).is_none() {
            return Err(err(
                "KS_PRIVATE",
                span(target),
                text!("Type is private to its module"),
            ));
        }
        Ok(Some(id))
    }
    /// The tagged enum a variant expression names, if it names one.
    fn tagged_type(&self, owner: usize, target: &Expr) -> Result<Option<usize>> {
        let id = match &target.kind {
            E::Name(name) => self.lookup(owner, name),
            E::Property(alias, name, false, _) => {
                let E::Name(alias) = &alias.kind else {
                    return Ok(None);
                };
                let Some(&module) = self.modules[owner].imports.get(alias) else {
                    return Ok(None);
                };
                let id = self.type_ids[module].get(name.as_str()).copied();
                if id.is_some_and(|id| !self.declarations[id].export) {
                    return Err(err(
                        "KS_PRIVATE",
                        span(target),
                        text!("Type is private to its module"),
                    ));
                }
                id
            }
            _ => None,
        };
        Ok(id.filter(|&id| self.program.rules[id].base == "tagged"))
    }
    /// The record holding one variant's payload.
    fn variant_record(&self, id: usize, member: &str, at: Span) -> Result<usize> {
        self.program.rules[id]
            .fields
            .get(member)
            .and_then(|kind| rule_id(kind))
            .ok_or_else(|| err("KS_ENUM", at, text!("Unknown enum member")))
    }
    /// A variant's payload fields in declaration order, with written types.
    fn payload(&self, record: usize) -> &[(String, String)] {
        &self.declarations[record].members[1..]
    }
    fn enum_member(&self, owner: usize, e: &Expr) -> Result<Option<usize>> {
        let E::Property(target, member, false, at) = &e.kind else {
            return Ok(None);
        };
        let id = self.named_type(owner, target)?;
        self.declared_member(id, member, *at)
    }
    /// The type of the file or of an import that `target` names.
    fn named_type(&self, owner: usize, target: &Expr) -> Result<Option<usize>> {
        Ok(match &target.kind {
            E::Name(name) => self.lookup(owner, name),
            E::Property(outer, name, false, _) => {
                let (alias, name) = match &outer.kind {
                    E::Name(alias) => (alias, std::borrow::Cow::Borrowed(name)),
                    // `books.Book.Field.title`, declared by an imported block.
                    E::Property(alias, block, false, _) => match &alias.kind {
                        E::Name(alias) if self.modules[owner].imports.contains_key(alias) => {
                            (alias, std::borrow::Cow::Owned(format!("{block}.{name}")))
                        }
                        _ => return Ok(None),
                    },
                    _ => return Ok(None),
                };
                let Some(&module) = self.modules[owner].imports.get(alias) else {
                    // `Book.Field.title` names a block-declared enum member.
                    return Ok(self.lookup(owner, &format!("{alias}.{name}")));
                };
                let id = self.type_ids[module].get(name.as_str()).copied();
                if id.is_some_and(|id| !self.declarations[id].export) {
                    return Err(err(
                        "KS_PRIVATE",
                        span(target),
                        text!("Type is private to its module"),
                    ));
                }
                id
            }
            _ => None,
        })
    }
    /// The members of the enum that `target` names, in the order written.
    fn enum_members(&self, owner: usize, target: &Expr) -> Result<Option<(usize, Vec<String>)>> {
        let Some(id) = self.named_type(owner, target)? else {
            return Ok(None);
        };
        let rule = &self.program.rules[id];
        if rule.variants.is_empty() {
            return Ok(None);
        }
        let mut members: Vec<String> = self.declarations[id]
            .members
            .iter()
            .map(|(member, _)| member.clone())
            .filter(|member| rule.variants.binary_search(member).is_ok())
            .collect();
        // Members a block gathered have no written order.
        for member in &rule.variants {
            if !members.contains(member) {
                members.push(member.clone());
            }
        }
        Ok(Some((id, members)))
    }
    fn declared_member(
        &self,
        id: Option<usize>,
        member: &String,
        at: usize,
    ) -> Result<Option<usize>> {
        let Some(id) = id else { return Ok(None) };
        let rule = &self.program.rules[id];
        if rule.variants.is_empty() {
            return Ok(None);
        }
        if rule.variants.binary_search(member).is_err() {
            return Err(Compiler::not_among(
                "KS_ENUM",
                text!("Unknown enum member"),
                (member, (at, at + member.len())),
                rule.variants.iter().map(String::as_str),
            ));
        }
        Ok(Some(id))
    }
    /// What the items of the set type `id` are.
    /// Whether values of `kind` have the order that a set keeps them in.
    fn ordered_items(&self, kind: &str, depth: usize) -> bool {
        let plain = kind.strip_prefix("hidden ").unwrap_or(kind);
        let plain = plain.trim_end_matches('?');
        if depth >= 8 || plain != kind.trim_end_matches('?') {
            return false;
        }
        if let Some(item) = plain.strip_suffix("[]") {
            return depth > 0 && self.ordered_items(item, depth + 1);
        }
        let Some(rule) = rule_id(plain).map(|id| &self.program.rules[id]) else {
            return matches!(
                plain,
                "string" | "int" | "bool" | "email" | "uuid" | "filePath" | "handle"
            ) || depth > 0 && matches!(plain, "float" | "money" | "duration");
        };
        match rule.base {
            "string" | "int" | "email" | "uuid" | "handle" => true,
            "float" | "money" | "duration" => depth > 0,
            "enum" => true,
            "list" | "set" => {
                let item = rule.fields.get("#item");
                depth > 0 && item.is_some_and(|item| self.ordered_items(item, depth + 1))
            }
            "map" => {
                let mut fields = rule
                    .fields
                    .iter()
                    .filter(|(name, _)| !name.starts_with('#'));
                !rule.fields.is_empty()
                    && fields.all(|(_, kind)| self.ordered_items(kind, depth + 1))
            }
            _ => false,
        }
    }
    fn set_item(&self, id: usize) -> Option<&str> {
        let rule = &self.program.rules[id];
        let item = rule.fields.get("#item").filter(|_| rule.base == "set");
        item.map(String::as_str)
    }

    fn underlying<'s>(&self, t: &'s str) -> std::borrow::Cow<'s, str> {
        if let Some(id) = rule_id(t) {
            let listed = || {
                let rule = &self.program.rules[id];
                let declared = self.declarations.get(id);
                let named = declared.is_some_and(|d| !d.name.is_empty());
                let item = rule.fields.get("#item").filter(|_| rule.base == "list");
                item.filter(|_| named).map(|item| &**item)
            };
            if let Some(item) = self.set_item(id).or_else(listed) {
                let optional = if t.ends_with('?') { "?" } else { "" };
                return format!("{item}[]{optional}").into();
            }
            let base = self.program.rules[id].base;
            return if t.ends_with('?') {
                format!("{base}?").into()
            } else {
                base.into()
            };
        }
        t.into()
    }
}

// Validate the dependencies even while a local editor buffer is incomplete.
pub(crate) fn signatures(graph: &[Module]) -> Result<()> {
    let mut cx = Context::new(graph, 1, false)?;
    for owner in 1..graph.len() {
        cx.signatures(owner)?;
    }
    Ok(())
}

impl<'a> Context<'a> {
    fn signatures(&mut self, owner: usize) -> Result<HashMap<&'a str, usize>> {
        let module: &'a Module = &self.modules[owner];
        let first_id = self.functions.len() + 1;
        let mut names = HashMap::new();
        for stmt in &module.stmts {
            let S::Fn(function) = &stmt.kind else {
                continue;
            };
            let at = (stmt.start, stmt.end);
            let name = function.name.as_str();
            if names.insert(name, first_id + names.len()).is_some()
                || module.imports.contains_key(name)
                || self.constants[owner].contains_key(name)
                || name == "assert"
                || crate::syntax::money_literal(name)
            {
                let error = taken_name(module, function, stmt);
                return Err(in_module(module, error));
            }
            let checked = self.check_header(owner, name, function, at);
            self.keep(checked.map_err(|e| in_module(module, e)))?;
        }
        self.kept()?;
        Ok(names)
    }

    fn check_header(&self, owner: usize, name: &str, function: &Function, at: Span) -> Result<()> {
        let module = &self.modules[owner];
        let receiver = function.params.first().is_some_and(|p| p.name == "self");
        let self_type = |t: &str, at: Span| {
            if receiver && queries::header_form(t) {
                Ok(if t.ends_with('?') {
                    "string?"
                } else {
                    "string"
                }
                .into())
            } else if receiver && queries::self_form(t) {
                Ok(String::new())
            } else {
                self.checked_type(owner, t, at)
            }
        };
        if let Some(t) = &function.result {
            if queries::written_form(t) {
                let text = format!("Only a parameter is {}", t.trim_end_matches('?'));
                return Err(err("KS_TYPE", at, &text));
            }
            if !receiver || queries::holding(t, "map").is_none() {
                self_type(t, at)?;
            }
        }
        let mut parameters = HashSet::new();
        for p in &function.params {
            let at = (p.start, p.end);
            if !parameters.insert(&p.name) || module.imports.contains_key(&p.name) {
                return Err(err("KS_DUPLICATE", at, text!("Duplicate binding")));
            }
            // Every field cannot be left out as a whole, and a choice
            // is one argument.
            let whole = queries::whole(p.ty.trim_end_matches('?'));
            if receiver && p.ty.trim_end_matches('?') == queries::NEW {
                self.names_filled(owner, at)?;
            }
            if receiver
                && (whole && (p.optional || p.ty.ends_with('?'))
                    || p.group.is_some() && (whole || p.ty == queries::PARTIAL))
            {
                let text = text!("A Self parameter is required. Use Self.Partial for some fields");
                return Err(err("KS_TYPE", at, text));
            }
            let expected = self_type(&p.ty, at)?;
            let expected = self.inline_rule(owner, name, &p.name, expected);
            if let Some(default) = &p.default {
                if expected.is_empty() {
                    return Err(err(
                        "KS_DEFAULT",
                        at,
                        text!("A Self parameter cannot have a default"),
                    ));
                }
                if p.group.is_some() {
                    return Err(err(
                        "KS_DEFAULT",
                        at,
                        text!("A choice cannot have a default"),
                    ));
                }
                // The literal is checked as the value under the cover.
                let expected = expected.strip_prefix("hidden ").unwrap_or(&expected);
                let expected = expected.to_owned();
                self.check_default(owner, default, &expected)?;
            }
        }
        Ok(())
    }
}

/// A function's name that is taken, with the line of the function that has it.
#[cold]
#[inline(never)]
fn taken_name(module: &Module, function: &Function, stmt: &Stmt) -> Value {
    let name = function.name.as_str();
    let mut text = text!("Duplicate or reserved function").to_owned();
    let first = module
        .stmts
        .iter()
        .find(|s| matches!(&s.kind, S::Fn(f) if f.name == name));
    if let Some(first) = first.filter(|first| first.start < stmt.start) {
        let line = crate::syntax::line_of(&module.source, first.start).to_string();
        text = [&text, ": ", name, " is first declared at line ", &line].concat();
    }
    let mut error = err("KS_DUPLICATE", (stmt.start, stmt.end), &text);
    error["named"] = json!(name);
    error
}

#[cold]
#[inline(never)]
fn private_column(at: Span, name: &str) -> Value {
    let text = [
        "A model cannot take the private or private set field ",
        name,
        " from a struct. Write the field on the model without a mark",
    ];
    err("KS_PRIVATE", at, &text.concat())
}

fn in_declaration(module: &Module, index: usize, mut diagnostic: Value) -> Value {
    let file = module.statement_file(index);
    // The offsets of a statement of another part are into that file.
    let own = *file == *module.path;
    let source: &str = if own { &module.source } else { "" };
    narrow(source, &mut diagnostic);
    diagnostic["file"] = json!(file.to_string_lossy());
    diagnostic
}

fn in_own_module(module: &Module, mistake: Value) -> Value {
    match mistake.get("file") {
        Some(_) => mistake,
        None => in_module(module, mistake),
    }
}

fn in_module(module: &Module, mut diagnostic: Value) -> Value {
    narrow(&module.source, &mut diagnostic);
    diagnostic["file"] = json!(module.path.to_string_lossy());
    diagnostic
}

/// A message about one name of a statement points at that name.
#[cold]
#[inline(never)]
fn narrow(source: &str, diagnostic: &mut Value) {
    let named = diagnostic
        .as_object_mut()
        .and_then(|fields| fields.remove("named"));
    if let Some(name) = named.as_ref().and_then(Value::as_str) {
        let at = |key: &str| diagnostic[key].as_u64().unwrap_or_default() as usize;
        let found = crate::syntax::word_in(source, at("start"), at("end"), name);
        if let Some((start, end)) = found {
            diagnostic["start"] = json!(start);
            diagnostic["end"] = json!(end);
        }
    }
}

// Collect the same expression types used for code generation. Keep the
// successful prefix available when a later expression is still being edited.
#[cfg(feature = "lsp")]
#[derive(Default)]
pub(crate) struct ExpressionTypes {
    pub values: HashMap<Span, String>,
    /// The value of each list, map or struct constant of this file: functions
    /// see these names.
    pub constants: std::collections::HashSet<Span>,
    pub deferred: HashMap<Span, (String, String)>,
    /// Each relation a written path names, with its model when this file
    /// declares it and the field as text.
    pub paths: HashMap<Span, (Option<String>, String)>,
    /// Where each binding that a bare `names->push(x)` updates is named.
    pub updates: HashSet<usize>,
}

#[cfg(feature = "lsp")]
impl ExpressionTypes {
    /// Adds what a later reading found. The first one was of the whole text.
    pub fn fill(&mut self, more: Self) {
        for (span, ty) in more.values {
            self.values.entry(span).or_insert(ty);
        }
        for (span, ty) in more.deferred {
            self.deferred.entry(span).or_insert(ty);
        }
        for (span, path) in more.paths {
            self.paths.entry(span).or_insert(path);
        }
        self.updates.extend(more.updates);
        self.constants.extend(more.constants);
    }
}

#[cfg(feature = "lsp")]
pub(crate) fn check_editor(
    modules: &[Module],
    types: &mut ExpressionTypes,
    every: bool,
) -> Result<Vec<Value>> {
    compile_with_root(
        modules,
        #[cfg(feature = "debug")]
        None,
        Some(types),
        every,
        |c| c.script(&modules[0]),
    )
    .map(|compiled| compiled.notes)
    .map_err(|e| crate::modules::explained(modules, e))
}

pub fn compile(modules: &[Module]) -> Result<Compiled> {
    compiled(modules, false)
}

/// `compile`, for all the mistakes that one reading can tell.
pub(crate) fn mistakes(modules: &[Module]) -> Result<()> {
    compiled(modules, true).map(drop)
}

fn compiled(modules: &[Module], every: bool) -> Result<Compiled> {
    compile_with_root(
        modules,
        #[cfg(feature = "debug")]
        None,
        #[cfg(feature = "lsp")]
        None,
        every,
        |c| c.script(&modules[0]),
    )
    .map_err(|e| crate::modules::explained(modules, e))
}

#[cfg(feature = "debug")]
pub(crate) fn compile_debug(modules: &[Module], debugging: &mut Debugging<'_>) -> Result<Compiled> {
    compile_with_root(modules, Some(debugging), None, false, |c| {
        c.script(&modules[0])
    })
    .map_err(|e| crate::modules::explained(modules, e))
}

/// Compile an entry frame for a host call. Its locals are positional arguments
/// supplied as data. Use the same dynamic casts and layout as a script caller.
#[cfg(any(feature = "mcp", feature = "lsp"))]
pub(crate) fn compile_export(modules: &[Module], name: &str) -> Result<Program> {
    let entry = |c: &mut Compiler<'_, '_>| {
        let id = *c.cx.names[0]
            .get(name)
            .ok_or_else(|| err("KS_CALL", c.at, text!("Unknown function")))?;
        let f = c.cx.functions[id - 1].1;
        if !f.export {
            return Err(err(
                "KS_PRIVATE",
                c.at,
                text!("Function is private to its module"),
            ));
        }
        if f.result.is_none()
            || f.params
                .iter()
                .any(|p| p.optional || p.default.is_some() || p.group.is_some())
        {
            return Err(err(
                "KS_SIGNATURE",
                c.at,
                "Expected required parameters and an explicit result type",
            ));
        }
        for param in &f.params {
            c.at = (param.start, param.end);
            let slot = c.slot()?;
            c.emit(Op::Load(slot));
            c.cast("any", &c.cx.resolve(0, &param.ty), None)?;
        }
        let layout = c.layout((0..f.params.len()).collect());
        c.emit(Op::Call(id as u32, layout as u32));
        c.emit(Op::Halt);
        Ok(())
    };
    let compiled = compile_with_root(
        modules,
        #[cfg(feature = "debug")]
        None,
        #[cfg(feature = "lsp")]
        None,
        false,
        entry,
    )?;
    Ok(compiled.program)
}

#[cfg(feature = "ide")]
impl<'a> Compiler<'a, '_> {
    fn command_export(
        &self,
        module: usize,
        name: &str,
        arity: usize,
    ) -> Result<(usize, &'a Function)> {
        let id = *self.cx.names[module].get(name).ok_or_else(|| {
            err(
                "KS_CALL",
                self.at,
                &format!("Missing command export {name}"),
            )
        })?;
        let f = self.cx.functions[id - 1].1;
        if !f.export
            || f.result.is_none()
            || f.params.len() != arity
            || f.params[0].ty != "string"
            || f.params
                .iter()
                .any(|p| p.default.is_some() || p.optional || p.group.is_some())
        {
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                "Expected a public typed command export with a string selector",
            ));
        }
        Ok((id, f))
    }
}

#[cfg(feature = "ide")]
fn command_input(module: &Module, allow_blocks: bool) -> Result<()> {
    if module.stmts.iter().any(|s| {
        if allow_blocks && matches!(s.kind, S::Expr(_)) {
            // The registry verified every top-level expression is a direct
            // provider block. Only the selected one is compiled below.
            return false;
        }
        !matches!(
            s.kind,
            S::Import { .. }
                | S::Reexport { .. }
                | S::Fn(_)
                | S::Type(_)
                | S::AddOn(_)
                | S::Constant { .. }
        )
    }) {
        return Err(err(
            "KS_MODULE_BODY",
            (0, 0),
            "A command input may contain only imports, types and functions",
        ));
    }
    Ok(())
}

/// Call handler(selector, project_export(selector)) in one checked graph.
/// The option value travels through a VM slot, never through source text.
#[cfg(feature = "ide")]
pub(crate) fn compile_command(
    modules: &[Module],
    owner: usize,
    export: &str,
    handler: &str,
    block: Option<&Expr>,
) -> Result<Program> {
    command_input(&modules[0], block.is_some())?;
    let compiled = compile_with_root(
        modules,
        #[cfg(feature = "debug")]
        None,
        #[cfg(feature = "lsp")]
        None,
        false,
        |c| {
            let config = block
                .is_none()
                .then(|| c.command_export(0, export, 1))
                .transpose()?;
            let (command, g) = c.command_export(owner, handler, 2)?;
            let expected = c.cx.resolve(owner, &g.params[1].ty);
            let slot = c.slot()?;
            let guard = c.emit(Op::Guard(0, false));
            c.emit(Op::Load(slot));
            let actual = if let Some(expr) = block {
                c.expr(expr)?
            } else {
                let (id, f) = config.unwrap();
                c.emit(Op::Load(slot));
                let layout = c.layout(vec![0]);
                c.emit(Op::Call(id as u32, layout as u32));
                c.cx.resolve(0, f.result.as_ref().unwrap())
            };
            c.cast(&actual, &expected, None)?;
            let layout = c.layout(vec![0, 1]);
            c.emit(Op::Call(command as u32, layout as u32));
            c.end_plan(guard);
            Ok(())
        },
    )?;
    command_program(compiled)
}

#[cfg(feature = "ide")]
fn command_program(compiled: Compiled) -> Result<Program> {
    for op in compiled.program.bodies.iter().flat_map(|body| &body.ops) {
        match op {
            Op::Echo => {
                return Err(err(
                    "KS_OUTPUT",
                    (0, 0),
                    "A command plan cannot print output",
                ));
            }
            #[cfg(feature = "host")]
            Op::Host(_) => {
                return Err(err(
                    "KS_GRANT",
                    (0, 0),
                    "A command plan cannot perform host operations",
                ));
            }
            _ => {}
        }
    }
    Ok(compiled.program)
}

// Copies of composed methods for each composing type, and the constructor of
// a composed type. A stamp is `(module compiled in, function, composing type,
// composed parameters with a default and the module that declared it)`.
type Stamp = (usize, Function, Option<usize>, Vec<(usize, usize, usize)>);
#[inline(never)]
fn stamp_all(cx: &Context<'_>) -> Result<Vec<Stamp>> {
    let mut stamps: Vec<Stamp> = vec![];
    for (id, decl) in cx.declarations.iter().enumerate() {
        if decl.with.is_empty() || decl.base != "interface" {
            continue;
        }
        let (module, traits) = (cx.owner_of(id), cx.traits(id, (0, 0))?);
        cx.check_requirements(id, &traits)
            .map_err(|e| in_module(&cx.modules[module], e))?;
        let mut shared = vec![];
        let own: Vec<&str> = cx.method_names(id).collect();
        for &t in &traits {
            let owner = cx.owner_of(t);
            let prefix = format!("#{}.", cx.declarations[t].name);
            for stmt in &cx.modules[owner].stmts {
                let S::Fn(f) = &stmt.kind else { continue };
                let Some(method) = f.name.strip_prefix(prefix.as_str()) else {
                    continue;
                };
                if shared.contains(&method) || own.contains(&method) {
                    continue;
                }
                shared.push(method);
                if stamps.len() >= 2048 {
                    return Err(err("KS_LIMIT", (0, 0), text!("Too many composed methods")));
                }
                let mut copy = f.clone();
                copy.name = format!("#{}.{method}", decl.name);
                copy.params[0].ty = format!("#{id}");
                stamps.push((owner, copy, Some(id), vec![]));
            }
        }
        let ctor = |m: usize, name: &str| {
            cx.modules[m]
                .stmts
                .iter()
                .find_map(|stmt| match &stmt.kind {
                    S::Fn(f) if f.name == name => Some(f),
                    _ => None,
                })
        };
        let Some(own) = ctor(module, &decl.name) else {
            continue;
        };
        let mut copy = own.clone();
        copy.result = Some(decl.name.clone());
        for p in &mut copy.params {
            p.ty = cx.resolve(module, &p.ty);
        }
        let (start, end) = (copy.body[0].start, copy.body[0].end);
        let S::Return(Some(Expr {
            kind: E::Map(values, _),
            ..
        })) = &mut copy.body[0].kind
        else {
            continue;
        };
        let fields: Vec<&str> = copy.params.iter().map(|p| p.name.as_str()).collect();
        let stmt = cx.modules[module]
            .stmts
            .iter()
            .find(|s| matches!(&s.kind, S::Fn(f) if f.name == decl.name));
        let at = stmt.map_or((0, 0), |s| (s.start, s.end));
        cx.check_composed_defaults(&traits, &fields, at)
            .map_err(|e| in_module(&cx.modules[module], e))?;
        // (parameter, declaring module, interface that gave the default)
        let mut defaults: Vec<(usize, usize, usize)> = vec![];
        let mut sources: Vec<(usize, usize)> = vec![];
        for &t in &traits {
            let owner = cx.owner_of(t);
            // A struct with `requires` has no constructor. A function may have
            // its name.
            let trait_decl = cx.declarations[t];
            for p in ctor(owner, &trait_decl.name)
                .filter(|_| trait_decl.requires.is_empty())
                .iter()
                .flat_map(|f| &f.params)
            {
                if let Some(i) = copy.params.iter().position(|q| q.name == p.name) {
                    // The type's own field wins. Between interfaces, the one
                    // that composes the other wins; unrelated ones leave the
                    // field required unless all of them give a default, in
                    // any order.
                    let Some(source) = sources.iter_mut().find(|s| s.0 == i) else {
                        continue;
                    };
                    let composes =
                        |a: usize, b: usize| cx.traits(a, (0, 0)).is_ok_and(|all| all.contains(&b));
                    if composes(t, source.1) {
                        source.1 = t;
                        defaults.retain(|d| d.0 != i);
                        if p.default.is_some() {
                            defaults.push((i, owner, t));
                        }
                        copy.params[i].default.clone_from(&p.default);
                    } else if !composes(source.1, t) && p.default.is_none() {
                        defaults.retain(|d| d.0 != i);
                        copy.params[i].default = None;
                    }
                    continue;
                }
                let mut p = p.clone();
                p.ty = cx.resolve(owner, &p.ty);
                sources.push((copy.params.len(), t));
                if p.default.is_some() {
                    defaults.push((copy.params.len(), owner, t));
                }
                values.push((
                    p.name.clone(),
                    Expr {
                        start,
                        end,
                        kind: E::Name(p.name.clone()),
                    },
                ));
                copy.params.push(p);
            }
        }
        stamps.push((module, copy, None, defaults));
    }
    Ok(stamps)
}

// The interface-level copies of methods that composing types reuse.
#[inline(never)]
fn trait_methods(cx: &Context<'_>) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let mut seen: Vec<usize> = vec![];
    for id in 0..cx.declarations.len() {
        for &t in &cx.traits(id, (0, 0)).unwrap_or_default() {
            if seen.contains(&t) {
                continue;
            }
            seen.push(t);
            let module = cx.owner_of(t);
            let prefix = format!("#{}.", cx.declarations[t].name);
            for (key, &fid) in &cx.names[module] {
                if key.starts_with(prefix.as_str()) && !found.contains(&(module, fid)) {
                    found.push((module, fid));
                }
            }
        }
    }
    found
}

fn compile_with_root(
    modules: &[Module],
    #[cfg(feature = "debug")] mut debug: Option<&mut Debugging<'_>>,
    #[cfg(feature = "lsp")] mut expression_types: Option<&mut ExpressionTypes>,
    every: bool,
    root: impl Fn(&mut Compiler<'_, '_>) -> Result<()>,
) -> Result<Compiled> {
    let arena = std::cell::OnceCell::new();
    let hoisting = std::cell::OnceCell::new();
    let (wrapping, declared) = (std::cell::OnceCell::new(), std::cell::OnceCell::new());
    let checking = std::cell::OnceCell::new();
    #[cfg(feature = "host")]
    let reading = std::cell::OnceCell::new();
    let mut cx = Context::new(modules, 0, every)?;
    let mut symbols = vec![];
    let mut types = vec![Value::Null; cx.program.rules.len()];
    for (m, module) in modules.iter().enumerate() {
        let names = cx.signatures(m).map_err(|e| in_module(module, e))?;
        for (&name, &id) in &cx.type_ids[m] {
            // A tagged enum's payload records are listed under its `variants`.
            if name.contains('#') {
                continue;
            }
            let rule = &cx.program.rules[id];
            let decl = cx.declarations[id];
            let mut descriptor =
                json!({"id":id,"module":m,"name":name,"exported":decl.export,"base":rule.base});
            match decl.base.as_str() {
                "json" => {
                    descriptor["kind"] = json!("json");
                    cx.describe_mapping(rule, &mut descriptor);
                }
                "enum" => {
                    descriptor["kind"] = json!("enum");
                    descriptor["members"] =
                        json!(decl.members.iter().map(|(k, _)| k).collect::<Vec<_>>());
                    if rule.base == "tagged" {
                        // The one way wire data becomes a variant.
                        descriptor["decode"] = json!({"value":"any","result":name});
                        let variants = decl.members.iter().filter_map(|(k, record)| {
                            let id = *cx.type_ids[m].get(record.as_str())?;
                            let fields = cx.payload(id).iter().map(|(field, ty)| {
                                let ty = cx.written_kind(&cx.resolve(m, ty));
                                (field.clone(), ty)
                            });
                            Some((k.clone(), json!(ordered(fields))))
                        });
                        descriptor["variants"] = json!(ordered(variants));
                    }
                }
                UNION => {
                    descriptor["kind"] = json!(UNION);
                    descriptor["members"] =
                        json!(decl.members.iter().map(|(_, ty)| ty).collect::<Vec<_>>());
                    // The field that says which member untyped data is.
                    if let Some(literal) = rule.text.first() {
                        descriptor["literal"] = json!(literal);
                    }
                }
                "interface" => {
                    descriptor["kind"] = json!(if decl.error { "error" } else { "interface" });
                    if let Some(status) = rule.min {
                        descriptor["status"] = json!(status);
                        descriptor["exposed"] = json!(rule.one_of);
                    }
                    // A `private` field is not part of what others see.
                    for (key, set_only) in &decl.private {
                        if *set_only {
                            descriptor["access"][key] = json!("privateSet");
                        }
                    }
                    let seen = decl
                        .members
                        .iter()
                        .filter(|(k, _)| decl.access(k) != Some(true));
                    descriptor["fields"] = json!(ordered(seen.map(|(k, v)| {
                        if v.starts_with(derived::FROM) {
                            return (k.clone(), cx.derived_kind(m, v));
                        }
                        let covered = !is_hidden(v) && is_hidden(&cx.resolve(m, v));
                        let mark = if covered { "hidden " } else { "" };
                        (k.clone(), format!("{mark}{v}"))
                    })));
                    // Inline field rules, composed ones included. A hidden
                    // field is spelled `hidden #id`, so it has no rule ID here.
                    for (key, kind) in &rule.fields {
                        let Some(id) = rule_id(kind) else {
                            continue;
                        };
                        let inline = &cx.declarations[id];
                        if !inline.name.contains('#')
                            || !REFINEMENT_BASES.contains(&inline.base.as_str())
                        {
                            continue;
                        }
                        let rule = &cx.program.rules[id];
                        descriptor["rules"][key]["min"] = bounds::described(rule, rule.min);
                        descriptor["rules"][key]["max"] = bounds::described(rule, rule.max);
                        if !rule.text.is_empty() || !rule.numbers.is_empty() {
                            let list = if rule.base == "int" {
                                json!(rule.numbers)
                            } else {
                                json!(rule.text)
                            };
                            let kind = if rule.one_of { "oneOf" } else { "not" };
                            descriptor["rules"][key][kind] = list;
                        }
                        describe_messages(&mut descriptor["rules"][key], &inline.messages);
                        if let Some(named) = &inline.tidy {
                            descriptor["rules"][key]["tidy"] = json!(checks::written(named));
                        }
                        if let Some(named) = &inline.check {
                            descriptor["rules"][key]["check"] = json!(checks::written(named));
                        }
                    }
                    let cross = cx.cross_field_rules(id);
                    if !cross.is_empty() {
                        descriptor["crossFieldRules"] = json!(cross);
                    }
                    let asks = cx.described_asks(id);
                    if !asks.is_empty() {
                        descriptor["asks"] = json!(asks);
                    }
                    if !decl.error && decl.params.is_empty() {
                        // The struct read from the text of a form.
                        descriptor["fromForm"] = json!({"fields":"map?","result":name});
                    }
                    let optional: Vec<_> = decl
                        .optional
                        .iter()
                        .filter(|k| decl.access(k) != Some(true))
                        .collect();
                    if !optional.is_empty() {
                        descriptor["optional"] = json!(optional);
                    }
                    if !decl.params.is_empty() {
                        descriptor["parameters"] = json!(decl.params);
                    }
                }
                _ => {
                    descriptor["kind"] = json!("type");
                    // One made on a hidden type covers its values too, and
                    // then no list of them is told.
                    if cx.covered(id) {
                        descriptor["hidden"] = json!(true);
                    }
                    descriptor["min"] = bounds::described(rule, rule.min);
                    descriptor["max"] = bounds::described(rule, rule.max);
                    describe_messages(&mut descriptor, &decl.messages);
                    if let Some(named) = &decl.tidy {
                        descriptor["tidy"] = json!(checks::written(named));
                    }
                    if let Some(named) = &decl.check {
                        descriptor["check"] = json!(checks::written(named));
                    }
                    if decl.sealed {
                        descriptor["sealed"] = json!(true);
                    }
                    descriptor[if rule.one_of { "oneOf" } else { "not" }] = if rule.base == "int" {
                        json!(rule.numbers)
                    } else {
                        json!(rule.text)
                    };
                }
            }
            types[id] = descriptor;
        }
        cx.check_add_ons(m).map_err(|e| in_module(module, e))?;
        for s in &module.stmts {
            if let S::Fn(function) = &s.kind {
                let name = function.name.as_str();
                let id = names[name];
                cx.functions.push((m, function));
                // A struct constructor's `private` fields are not part of
                // what others see.
                let record = module.stmts.iter().find_map(|s| match &s.kind {
                    S::Type(t) if t.name == name => Some(t),
                    _ => None,
                });
                let params:Vec<_>=function.params.iter().filter(|p|record.is_none_or(|t|t.access(&p.name)!=Some(true))).map(|p|json!({"name":p.name,"type":cx.param_kind(m, &p.ty),"optional":p.optional,"group":p.group,"default":p.default.is_some()})).collect();
                let mut symbol = json!({"id":id,"module":m,"name":name,"exported":function.export,"parameters":params,"result":function.result,"start":s.start,"end":s.end});
                let guards = crate::syntax::guard_names(function);
                if !guards.is_empty() {
                    symbol["guards"] = json!(guards);
                }
                symbols.push(symbol);
            }
        }
        cx.names.push(names)
    }
    let built = stamp_all(&cx)?;
    for (m, f, composer, defaults) in arena.get_or_init(|| built) {
        let id = cx.functions.len() + 1;
        cx.functions.push((*m, f));
        match composer {
            Some(c) => {
                let method = f.name.rsplit_once('.').map_or("", |(_, m)| m);
                cx.stamped.insert((*c, method.to_owned()), (*m, id));
            }
            None => {
                cx.names[*m].insert(&f.name, id);
                cx.default_owners
                    .extend(defaults.iter().map(|&(p, owner, _)| ((id, p), owner)));
            }
        }
    }
    let built = cx.constant_functions()?;
    let hoisted = hoisting.get_or_init(|| built);
    cx.add_constants(hoisted);
    #[cfg(feature = "lsp")]
    if let Some(types) = expression_types.as_deref_mut() {
        cx.note_constants(hoisted, &mut types.constants);
    }
    let built = cx.wrap_functions();
    for (m, f) in wrapping.get_or_init(|| built) {
        cx.functions.push((*m, f));
    }
    let built = cx.add_on_bodies();
    for (m, f) in declared.get_or_init(|| built) {
        cx.check_add_on(
            *m,
            f,
            #[cfg(feature = "lsp")]
            expression_types.as_deref_mut(),
        )
        .map_err(|e| in_module(&modules[*m], e))?;
    }
    cx.forget_opaque();
    #[cfg(feature = "host")]
    {
        let built = cx.settings_functions()?;
        for (at, (m, f)) in reading.get_or_init(|| built).iter().enumerate() {
            cx.functions.push((*m, f));
            cx.settings.blocks[at].reads = cx.functions.len();
        }
    }
    // The function that runs each `tidy:` and `check:` of a type.
    let built = cx.check_functions();
    for (id, tidy, m, f) in checking.get_or_init(|| built) {
        cx.functions.push((*m, f));
        let body = cx.functions.len();
        let mut hooks = cx.program.rules[*id].hooks.iter_mut();
        if let Some(hook) = hooks.find(|hook| hook.tidy == *tidy) {
            hook.body = body;
        }
    }
    // A composed method that reads a field of a composing type fails on the
    // interface alone. Find those before any call is compiled.
    for (module, fid) in trait_methods(&cx) {
        let (m, f) = cx.functions[fid - 1];
        let (deferred, closures) = (cx.deferred.len(), cx.closures.len());
        let parallel = cx.parallel.len();
        let failed = Compiler::blank(&mut cx, module, Some(f))
            .build_function(f)
            .is_err_and(|e| e["code"] == "KS_FIELD");
        cx.deferred.truncate(deferred);
        cx.closures.truncate(closures);
        cx.parallel.truncate(parallel);
        if failed && m == module {
            cx.self_only.push(fid);
        }
    }
    cx.find_takers();
    let mut sources = vec![];
    let mut own = vec![];
    for id in 0..=cx.functions.len() {
        let (m, function) = if id == 0 {
            (0, None)
        } else {
            let (m, f) = cx.functions[id - 1];
            (m, Some(f))
        };
        let copied = cx.stamped.values().any(|&(_, stamp)| stamp == id);
        let mut c = Compiler::blank(&mut cx, m, function);
        c.copied = copied;
        c.takes_this = c.cx.takes.contains(&id);
        c.next = c.cx.next.get(&id).cloned();
        #[cfg(feature = "lsp")]
        {
            // Byte offsets are local to a single document.
            c.expression_types = expression_types.as_deref_mut().filter(|_| m == 0);
        }
        #[cfg(feature = "debug")]
        {
            c.debug = debug.as_mut().map(|debugging| {
                debugging.bodies.push(DebugInfo {
                    module: m,
                    ..Default::default()
                });
                debugging.bodies.last_mut().unwrap()
            });
        }
        c.kept = (every && !copied && id <= symbols.len()).then(Vec::new);
        #[cfg(feature = "host")]
        let reads = c.cx.settings.blocks.iter().position(|b| b.reads == id);
        #[cfg(feature = "host")]
        let reads = reads.filter(|_| function.is_some());
        #[cfg(not(feature = "host"))]
        let reads = None::<usize>;
        let checked = if let Some(at) = reads {
            c.read_settings(at)
        } else if function.is_some() && c.cx.self_only.contains(&id) {
            Ok(())
        } else if let Some(f) = function {
            c.build_function(f)
        } else {
            root(&mut c)
        }
        // A mistake in a model may be found from the file that uses it.
        .map_err(|e| in_own_module(&modules[m], e));
        if let Err(mistake) = checked {
            let others = c.kept.take().unwrap_or_default();
            cx.keep(Err(mistake))?;
            for other in others {
                cx.keep(Err(in_own_module(&modules[m], other)))?;
            }
            continue;
        }
        #[cfg(feature = "debug")]
        c.pop_scope();
        sources.push((modules[m].path.display().to_string(), c.spans));
        own.push(modules[m].is_local());
        c.cx.program.bodies.push(c.body);
    }
    cx.kept()?;
    // Before the rights: no right would allow what a check may not do.
    cx.check_checks()?;
    cx.check_parallel()?;
    cx.check_keyed_calls()?;
    cx.resolve_picks(&sources);
    #[cfg(feature = "host")]
    let needed = cx.check_rights(&sources)?;
    cx.check_defaults()?;
    #[cfg(feature = "host")]
    cx.check_deferred_grants(&sources, &needed)?;
    #[cfg(feature = "host")]
    {
        // Routes noted their own need while they compiled.
        let long = cx.program.ahead.1 & crate::system::LONG;
        cx.program.ahead.1 = crate::modules::live_policy(modules) | long;
        if let Some(answer) = cx.auto_files(&sources) {
            cx.program.bodies[answer].ops[0] = Op::Bool(true);
            cx.program.ahead.1 |= crate::system::FILES;
        }
    }
    #[cfg(feature = "host")]
    cx.check_computed(&sources)?;
    cx.mark_shapes();
    // Instances may be interned while function bodies compile.
    types.resize(cx.program.rules.len(), Value::Null);
    for (&id, (gid, args)) in &cx.instance_of {
        let rule = &cx.program.rules[id];
        types[id] = json!({
            "id": id,
            "module": cx.owner_of(*gid),
            "name": rule.name,
            "exported": cx.declarations[*gid].export,
            "base": rule.base,
            "kind": "interface",
            "generic": cx.declarations[*gid].name,
            "arguments": args.iter().map(|a| cx.written_kind(a)).collect::<Vec<_>>(),
            "fields": ordered(
                rule.fields
                    .iter()
                    .filter(|(k, _)| rule.private(k) != Some(true))
                    .map(|(k, v)| (k.clone(), cx.written_kind(v))),
            ),
        });
    }
    #[cfg(feature = "debug")]
    if let Some(debugging) = &mut debug {
        debugging.constants = (0..modules.len()).map(|m| cx.constants_of(m)).collect();
        if let Some(question) = &mut debugging.question {
            question.compile(&mut cx, &debugging.bodies)?;
        }
    }
    // The function that answers the questions of `ai.fake`. It is given what
    // was asked, and what it returns reaches the fake of the provider only.
    #[cfg(all(feature = "testing", feature = "host"))]
    let hooks = cx
        .functions
        .iter()
        .enumerate()
        .filter(|(_, (owner, f))| modules[*owner].declared_as("kscript/ai") && f.name == "answers")
        .map(|(at, _)| at + 1)
        .collect();
    // Deferred bodies follow all named functions, so earlier references
    // to a function retain their signature table index.
    for deferred in cx.deferred {
        #[cfg(feature = "debug")]
        if let (Some(debugging), Some(details)) = (&mut debug, deferred.debug) {
            debugging.bodies.push(details);
        }
        sources.push((
            modules[deferred.module].path.display().to_string(),
            deferred.spans,
        ));
        own.push(modules[deferred.module].is_local());
        cx.program.bodies.push(deferred.body);
    }
    // The guard of a deployment plan is no handler of the program's own.
    if !cx.plans {
        catch_refusals(&mut cx.program);
    }
    cx.program.link_checks();
    let compiled = Compiled {
        entry: cx.entry,
        program: cx.program,
        notes: cx.notes,
        sources,
        own,
        #[cfg(feature = "testing")]
        wraps: cx
            .closures
            .iter()
            .filter_map(closures::Compiled::wraps)
            .collect(),
        #[cfg(all(feature = "testing", feature = "host"))]
        hooks,
        symbols: json!(symbols),
        // Inline rules and payload records have no descriptor of their own.
        types: json!(
            types
                .into_iter()
                .filter(|t| !t.is_null())
                .collect::<Vec<_>>()
        ),
    };
    Ok(compiled.traced(&modules[0]))
}
struct Compiler<'a, 'b> {
    #[cfg(feature = "lsp")]
    expression_types: Option<&'b mut ExpressionTypes>,
    #[cfg(feature = "debug")]
    debug: Option<&'b mut DebugInfo>,
    cx: &'b mut Context<'a>,
    module: usize,
    function: Option<&'a Function>,
    /// A composed method copy reads `this` with types the composing module
    /// chose, so it never creates a sealed value.
    copied: bool,
    scopes: Vec<HashMap<String, Binding>>,
    // The model of the last expression, the receiver of the next `Self`
    // call and the model a method result keeps (F8).
    model: Option<queries::Model>,
    receiver_model: Option<queries::Model>,
    /// The call that last wrote a field of a struct, and that struct.
    written: Option<(usize, String)>,
    /// The writes of `x = x->set(..)`, which keeps what it gives as `x`,
    /// each with the type of `x`.
    assigned_back: Vec<(usize, String)>,
    // Where library `Self` results are checked, so a boundary around those
    // calls can make the checks catchable.
    self_checks: Vec<usize>,
    /// Whether a `catch` that takes `Type` follows the expression, so a
    /// record that fails its check goes to it.
    catching: bool,
    result_model: Option<queries::Model>,
    /// The model of a call whose function returns `Book.Query`, with where the
    /// call stands. Only that call takes it.
    query_result: Option<((usize, usize), queries::Model)>,
    /// The slots of bindings that were read as the rows of a model, in order.
    leaned: Vec<usize>,
    /// The slots whose model a function made here may rely on.
    held: HashSet<usize>,
    // Nested scopes use the live prefix of a frame. The locals budget
    // limits this peak, so slots of ended blocks are reused.
    live: usize,
    body: Body,
    lambdas: HashMap<usize, std::rc::Rc<scoped::Lambda>>,
    lambda_work: usize,
    lambda_depth: usize,
    regions: Vec<exceptions::Region>,
    caught: Vec<usize>,
    loops: Vec<Loop>,
    // What null checks currently prove, the slots assigned so far and the
    // depth of inline local functions.
    facts: Facts,
    /// This body is a method that changes `this`, or is probed for that.
    takes_this: bool,
    /// The check of the result that a `return` inside a `try` left for where
    /// the function ends.
    late_result: Option<(Op, Span)>,
    /// The next call is written as a method call, so it may take `this` back.
    direct: bool,
    /// The type of the list literal that was compiled last.
    listed: Option<String>,
    /// The `var` that the method being compiled is called on.
    on_var: Option<String>,
    assigned: Vec<usize>,
    // Record literals already held to their type: module, span and rule, in
    // order. A literal compiled for a second type keeps the last one.
    checked: std::cell::RefCell<Vec<(usize, Span, usize)>>,
    expanding: usize,
    /// The function an add-on's `next()` runs.
    next: Option<add_ons::Next>,
    // Slots of each required named alternative. One of them holds a value.
    required: Vec<Vec<usize>>,
    handler: Option<Box<scoped::Handler>>,
    /// The slot that `let own = hostOrigin()` of kscript/http left null: see
    /// `never`.
    no_address: Option<usize>,
    at: Span,
    spans: Vec<Span>,
    /// The slot kind a plain call is compiled for, read once by its binding
    /// so a generic record constructor can take its instance from it.
    wanted: Option<String>,
    /// The declared type that a call is compiled for, and where the call is.
    /// Only `T catch fallback` reads it.
    reads: Option<((usize, Span), String)>,
    /// The same for the call at this place, for a result such as `T?` whose
    /// `T` no argument fixes.
    placed: Option<(Span, String)>,
    /// Calls in the current statement whose value nothing reads.
    dropped: updates::Drops,
    /// The match that the current statement runs, with nothing else on the
    /// stack, and whether it is the whole statement.
    place: Option<(usize, bool)>,
    /// The loops around the outermost arm that may not leave, while one is
    /// compiled with values on the stack.
    stacked: Option<usize>,
    /// The slot a method call is updating.
    updating: Option<usize>,
    /// The call that is compiled as the built-in, one branch of a call that
    /// picks when it runs.
    plain_call: Option<usize>,
    /// The next call to bind is the one that a pick makes. See
    /// `own_methods.rs`.
    picked_call: bool,
    /// The pick just emitted, for the check of what it gives.
    own_result: Option<own_methods::OwnResult>,
    /// Where the last call to a declared function ended, and what it gives.
    returned: (usize, updates::Back),
    /// The other mistakes of this body, when all of them are wanted.
    /// Set in the body of a function that calls itself and changes outer `var`s.
    recur: Option<closures::Recur>,
    /// What the next call of a function value gives back.
    pending: Option<closures::Back>,
    /// The next function value is made to be called where it is named.
    by_name: bool,
    kept: Option<Vec<Value>>,
}

impl<'a, 'b> Compiler<'a, 'b> {
    fn blank(cx: &'b mut Context<'a>, module: usize, function: Option<&'a Function>) -> Self {
        Compiler {
            #[cfg(feature = "lsp")]
            expression_types: None,
            #[cfg(feature = "debug")]
            debug: None,
            cx,
            module,
            scopes: vec![HashMap::new()],
            model: None,
            receiver_model: None,
            written: None,
            assigned_back: Vec::new(),
            self_checks: vec![],
            catching: false,
            result_model: None,
            query_result: None,
            leaned: vec![],
            held: Default::default(),
            live: 0,
            body: Body {
                slots: 0,
                ops: vec![],
                #[cfg(any(feature = "host", feature = "parallel-exec"))]
                joins: Default::default(),
            },
            lambdas: HashMap::new(),
            lambda_work: 0,
            lambda_depth: 0,
            regions: vec![],
            caught: vec![],
            loops: vec![],
            facts: Facts::new(),
            takes_this: false,
            late_result: None,
            direct: false,
            listed: None,
            on_var: None,
            assigned: vec![],
            expanding: 0,
            next: None,
            checked: Default::default(),
            required: vec![],
            handler: None,
            no_address: None,
            at: (0, 0),
            spans: vec![],
            wanted: None,
            reads: None,
            placed: None,
            dropped: Default::default(),
            place: None,
            stacked: None,
            updating: None,
            plain_call: None,
            picked_call: false,
            own_result: None,
            returned: (usize::MAX, updates::Back::Other),
            kept: None,
            recur: None,
            pending: None,
            by_name: false,
            function,
            copied: false,
        }
    }
}

impl Compiler<'_, '_> {
    fn blocks(&self) -> &Blocks<'_> {
        &self.cx.blocks[self.module]
    }

    // Only a script root gets an implicit call. Embedded exports and command
    // handlers supply their own root frames, and test files run selected cases.
    /// End a command plan. A plan is a map. A list holds the error that a
    /// provider threw instead, so that the CLI can say what it said.
    #[cfg(feature = "ide")]
    fn end_plan(&mut self, guard: usize) {
        self.emit(Op::Unguard);
        self.emit(Op::Halt);
        self.patch(guard);
        self.emit(Op::List(1));
        self.emit(Op::Halt);
    }

    /// Settings need the host, so no block ever has a function to read it.
    #[cfg(not(feature = "host"))]
    fn read_settings(&mut self, _: usize) -> Result<()> {
        Ok(())
    }

    fn script(&mut self, root: &Module) -> Result<()> {
        if let Some(&id) = self.cx.names[0].get("main")
            && !crate::modules::is_test_source(&root.path)
        {
            self.arguments(self.cx.functions[id - 1].1)?;
            self.cx.entry = Some(id);
        }
        #[cfg(feature = "host")]
        self.check_settings()?;
        #[cfg(feature = "host")]
        self.log_prologue(root)?;
        self.whole_body(&root.stmts)?;
        if let Some(id) = self.cx.entry {
            let stmt = root
                .stmts
                .iter()
                .find(|s| matches!(&s.kind, S::Fn(f) if f.name == "main"))
                .unwrap();
            self.at = (stmt.start, stmt.end);
            // A suspended main() needs a caller location even when the script
            // has no other executable statements.
            #[cfg(feature = "debug")]
            if let Some(info) = &mut self.debug {
                info.statements.push((self.body.ops.len(), stmt.start));
            }
            self.call_main(id)?;
        }
        self.emit(Op::Halt);
        Ok(())
    }

    /// Where `log.send` names a function of the entry file: on the thread that
    /// gives it a line, the program calls it with that line and does no more.
    /// So a run, a server and a built program need nothing else to have one.
    #[cfg(feature = "host")]
    fn log_prologue(&mut self, root: &Module) -> Result<()> {
        let chosen = crate::modules::environment::chosen();
        let chosen = chosen.as_ref().map(|(name, _)| name.as_str());
        let Some(name) = root.log_send(chosen) else {
            return Ok(());
        };
        let Some(&id) = self.cx.names[0].get(name) else {
            // Another script of the project need not have it.
            return Ok(());
        };
        let f = self.cx.functions[id - 1].1;
        let one = matches!(f.params.as_slice(), [p] if p.ty == "string" && !p.optional && p.default.is_none() && p.group.is_none());
        if !f.export || f.result.is_none() || !one {
            self.at = (0, 0);
            return Err(err(
                "KS_SIGNATURE",
                self.at,
                "log.send in kscript.json names an exported function such as export fn report(line: string): bool",
            ));
        }
        let asked = self.key("hostSinkLine");
        self.emit(Op::Host(asked));
        let line = self.slot()?;
        self.emit(Op::Store(line));
        self.emit(Op::Load(line));
        self.emit(Op::Null);
        let other = self.key("!=");
        self.emit(Op::Binary(other));
        let none = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(line));
        let layout = self.layout(vec![0]);
        self.emit(Op::Call(id as u32, layout as u32));
        self.emit(Op::Halt);
        self.patch(none);
        Ok(())
    }

    fn build_function(&mut self, f: &Function) -> Result<()> {
        if let Some(builder) = &f.builder {
            self.builder_block(f, &builder.alias)?;
        }
        let mut groups = maps::BTreeMap::new();
        for (i, p) in f.params.iter().enumerate() {
            self.at = (p.start, p.end);
            if let Some(g) = p.group {
                let entry = groups.entry(g).or_insert((vec![], true));
                entry.0.push(i);
                entry.1 &= !p.optional;
            }
            let mut kind = self.own_type(&p.ty);
            if (p.group.is_some() || p.optional && p.default.is_none()) && !kind.ends_with('?') {
                kind.push('?')
            }
            // A class constructor reads its fields through generated names,
            // which never pass through the literal syntax.
            if f.result.as_deref() == Some(f.name.as_str()) {
                self.bind(&p.name, kind, false)?;
            } else {
                let mutable = i == 0 && self.takes_this && p.name == "this";
                self.declare(&p.name, kind, mutable)?;
            }
            if let Some((model, _)) = self.cx.query_of(self.module, &p.ty)
                && let Some(b) = self
                    .scopes
                    .last_mut()
                    .and_then(|s| s.get_mut(p.name.as_str()))
            {
                b.model = Some(model);
            }
        }
        for (_, (members, required)) in groups {
            if required {
                // Parameters take the first slots in order.
                self.required.push(members.clone());
            }
            let i = self.layout(members);
            self.emit(Op::Group(i, required));
        }
        self.whole_body(&f.body)?;
        if let Some(t) = &f.result
            && t != "any"
            && t != "null"
            && !t.ends_with('?')
            && !returns(&f.body)
        {
            let end = f.body.last().map_or(self.at.1, |last| last.end);
            return Err(self.no_value(&f.name, end));
        }
        self.emit(Op::Null);
        self.emit_return()?;
        Ok(())
    }
    /// A path ends without a value: at the name of the function, with the
    /// line where that path ends.
    #[cold]
    #[inline(never)]
    fn no_value(&self, name: &str, end: usize) -> Value {
        let source = &self.cx.modules[self.module].source;
        let text = text!("Function must return a value on every path");
        // A method is named `#Struct.name`, and written `fn name`.
        let bytes = name.as_bytes();
        let own = bytes.iter().rposition(|&b| b == b'.');
        let name = &name[own.map_or(0, |at| at + 1)..];
        let head = ["fn ", name].concat();
        let before = source.as_bytes().get(..self.at.0).unwrap_or_default();
        let found = (0..before.len())
            .rev()
            .find(|&at| before[at..].starts_with(head.as_bytes()))
            .filter(|_| !name.is_empty());
        let Some(found) = found else {
            return err("KS_RETURN", self.at, text);
        };
        let path = source
            .get(..end)
            .map_or(end, |before| before.trim_end().len());
        let line = crate::syntax::line_of(source, path).to_string();
        let text = [text, ": one ends without it at line ", &line].concat();
        err("KS_RETURN", (found + 3, found + head.len()), &text)
    }
    fn layout(&mut self, slots: Vec<usize>) -> usize {
        let i = self.cx.program.slots.len();
        self.cx.program.slots.push(slots);
        i
    }
    /// Make the checks from `from` on say which field they refuse.
    fn name_field(&mut self, from: usize, field: &str) {
        for at in from..self.body.ops.len() {
            if let Some(ty) = checked(self.body.ops[at], &self.cx.program.strings) {
                let key = self.key(&format!("{ty}@{field}"));
                self.body.ops[at] = Op::Boundary(key);
            }
        }
    }
    fn key(&mut self, text: &str) -> usize {
        if let Some(i) = self.cx.strings.get(text) {
            return *i;
        }
        let i = self.cx.program.strings.len();
        let shared: std::rc::Rc<str> = text.into();
        self.cx.program.strings.push(shared.clone());
        self.cx.strings.insert(shared, i);
        i
    }
    fn emit(&mut self, op: Op) -> usize {
        self.spans.push(self.at);
        self.body.ops.push(op);
        self.body.ops.len() - 1
    }
    fn patch(&mut self, i: usize) {
        let dest = self.body.ops.len();
        match &mut self.body.ops[i] {
            Op::Guard(d, _)
            | Op::Jump(d)
            | Op::BranchFalse(d)
            | Op::KeepTrue(d)
            | Op::KeepFalse(d)
            | Op::KeepValue(d) => *d = dest,
            Op::RangeEnd(_, _, d) | Op::Advance(_, _, d) | Op::Cached(_, d) => *d = dest as u32,
            _ => unreachable!(),
        }
    }
    fn slot(&mut self) -> Result<usize> {
        // Count simultaneously live slots. A block's slots are reused after it ends.
        if self.live >= 4096 {
            return Err(err("KS_LIMIT", self.at, text!("Too many live locals")));
        }
        let i = self.live;
        self.live += 1;
        self.body.slots = self.body.slots.max(self.live);
        Ok(i)
    }
    fn declare(&mut self, name: &str, kind: String, mutable: bool) -> Result<usize> {
        if crate::syntax::money_literal(name) {
            // An expression would read the literal, never this binding.
            return Err(err(
                "KS_DUPLICATE",
                self.at,
                text!("Reserved for a money literal"),
            ));
        }
        self.bind(name, kind, mutable)
    }
    fn bind(&mut self, name: &str, kind: String, mutable: bool) -> Result<usize> {
        let slot = self.slot()?;
        self.forget(slot);
        self.held.remove(&slot);
        self.no_address.take_if(|held| *held == slot);
        if self.cx.modules[self.module].imports.contains_key(name)
            || (self.function.is_none()
                && self.scopes.len() == 1
                && (self.cx.constants[self.module].contains_key(name)
                    || self.cx.local_constants[self.module].contains_key(name)))
            || self
                .scopes
                .last_mut()
                .unwrap()
                .insert(
                    name.into(),
                    Binding {
                        listed: None,
                        written: false,
                        task: false,
                        slot,
                        kind,
                        mutable,
                        model: None,
                        #[cfg(feature = "debug")]
                        start_pc: self.body.ops.len(),
                    },
                )
                .is_some()
        {
            return Err(err("KS_DUPLICATE", self.at, text!("Duplicate binding")));
        }
        Ok(slot)
    }
    // A script-level `model Book` is unreachable from a function, so its
    // lowering adds a private zero-argument factory beside the declared type.
    fn model_factory(&self, name: &str) -> bool {
        self.cx.names[self.module]
            .get(name)
            .is_some_and(|&id| self.cx.functions[id - 1].1.params.is_empty())
            && self.cx.type_ids[self.module]
                .get(name)
                .is_some_and(|&t| !self.cx.declarations[t].spans.is_empty())
    }
    /// Whether `e` is `alias.Name` for a model that another file declares.
    fn imported_model(&self, e: &Expr) -> bool {
        let E::Property(target, member, false, _) = &e.kind else {
            return false;
        };
        let E::Name(alias) = &target.kind else {
            return false;
        };
        let modules = self.cx.modules;
        self.imported_block(e)
            && modules[self.module]
                .imports
                .get(alias)
                .is_some_and(|&owner| {
                    // A component says to call it, as before.
                    exposure::library(&modules[owner], member)
                        .is_some_and(|library| modules[library].keeps_records())
                })
    }
    /// Whether `e` is `alias.Name` for an exported block of an imported module.
    fn imported_block(&self, e: &Expr) -> bool {
        let E::Property(target, member, false, _) = &e.kind else {
            return false;
        };
        let E::Name(alias) = &target.kind else {
            return false;
        };
        if self.find(alias).is_ok() {
            return false;
        }
        let Some(&owner) = self.cx.modules[self.module].imports.get(alias) else {
            return false;
        };
        let Some(&id) = self.cx.names[owner].get(member.as_str()) else {
            return false;
        };
        let f = self.cx.functions[id - 1].1;
        f.params.is_empty()
            && matches!(f.body.as_slice(), [Stmt { kind: S::Return(Some(value)), .. }]
                if matches!(&value.kind, E::Scope(_, args, _)
                    if args.first().and_then(crate::syntax::Arg::implicit_name) == Some(&f.name)))
    }
    /// A name nothing can read, for a payload field skipped with `any`.
    fn skip_any(&mut self) -> Result<()> {
        let slot = self.slot()?;
        self.scopes.last_mut().unwrap().insert(
            "any".into(),
            Binding {
                listed: None,
                written: false,
                task: false,
                slot,
                kind: SKIPPED.into(),
                mutable: false,
                model: None,
                #[cfg(feature = "debug")]
                start_pc: self.body.ops.len(),
            },
        );
        Ok(())
    }
    fn skipped(&self, name: &str) -> bool {
        let found = self.scopes.iter().rev().find_map(|scope| scope.get(name));
        found.is_some_and(|b| b.kind == SKIPPED)
    }
    fn find(&self, name: &str) -> Result<Binding> {
        if self.skipped(name) {
            return Err(err(
                "KS_NAME",
                self.at,
                text!("This arm skips a field with any. Name the field to read it"),
            ));
        }
        match self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
            Some(binding) if binding.task => Err(err(
                "KS_PARALLEL",
                self.at,
                text!("spawn gave this: read it with await"),
            )),
            Some(binding) => Ok(binding.clone()),
            None => Err(self.unknown_name(name)),
        }
    }
    fn cast(&mut self, actual: &str, expected: &str, value: Option<&Expr>) -> Result<()> {
        // A number written where a decimal goes is read from its digits, so
        // the binary fraction that was just built is taken back.
        if expected.trim_end_matches('?') == "decimal"
            && matches!(actual, "int" | "float")
            && let Some((written, built)) = value.and_then(written_decimal)
        {
            let kept = self.body.ops.len().saturating_sub(built);
            self.body.ops.truncate(kept);
            self.spans.truncate(kept);
            let actual = self.expr(&written)?;
            return self.cast(&actual, expected, Some(&written));
        }
        let start = self.body.ops.len();
        self.cast_argument(actual, expected, value, false)?;
        if let Some(value) = value {
            self.name_picked(start, value);
        }
        Ok(())
    }
    // The only way into a sealed type: the declaring module retyping a string
    // it already holds. Everything dynamic is refused while compiling.
    fn seal(
        &mut self,
        actual: &str,
        expected: &str,
        id: usize,
        choice: bool,
        at: Span,
    ) -> Result<()> {
        let nullable = expected.ends_with('?');
        if nullable && actual == "null" {
            return Ok(());
        }
        // `T?` into `T` needs only the null check.
        if !choice && actual.strip_suffix('?') == Some(expected) {
            let ty = self.key("string");
            let pc = self.emit(Op::Cast(ty));
            self.spans[pc] = at;
            return Ok(());
        }
        let mine = !self.copied && self.cx.owner_of(id) == self.module;
        let base = self.cx.underlying(actual);
        if !choice && mine && (base == "string" || nullable && base == "string?") {
            return Ok(());
        }
        Err(sealed_error(at))
    }
    // Two models' IDs are never interchangeable, though both are the same
    // scalar when run.
    fn same_model_id(&self, wanted: usize, given: Option<usize>, at: Span) -> Result<()> {
        if let Some(given) = given.filter(|&id| id != wanted)
            && let Some(wanted) = self.cx.model_id(wanted)
            && let Some(given) = self.cx.model_id(given)
        {
            let text = format!("Expected {wanted}, got {given}");
            return Err(err("KS_TYPE", at, &text));
        }
        Ok(())
    }
    fn cast_argument(
        &mut self,
        actual: &str,
        expected: &str,
        value: Option<&Expr>,
        choice: bool,
    ) -> Result<()> {
        if let Some(value) = value {
            self.other_shape(actual, expected, span(value))?;
        }
        let where_ = value.map_or(self.at, span);
        if let Some(value) = value {
            self.strict_literal(value, expected)?;
            self.one_or_list(value, actual, expected)?;
        }
        if let Some(inner) = expected.strip_prefix("hidden ") {
            if actual == expected || Some(actual) == expected.strip_suffix('?') {
                return Ok(());
            }
            // Check the types as for `inner`, then let one cast cover the
            // value. The inner cast would refuse a value already hidden.
            let from = actual.strip_prefix("hidden ").unwrap_or(actual);
            let start = self.body.ops.len();
            self.cast_argument(from, inner, value, choice)?;
            self.body.ops.truncate(start);
            self.spans.truncate(start);
            let k = self.key(expected);
            let pc = self.emit(Op::Cast(k));
            self.spans[pc] = where_;
            return Ok(());
        }
        if is_hidden(actual) && expected != "any" {
            return Err(hidden_error(where_));
        }
        self.cx.check_opaque(actual, expected, where_)?;
        // A null literal keeps the clearer literal diagnostic.
        if actual != "null" && !accepts_null(expected) {
            present(actual, where_)?;
        }
        // Instances are invariant. The erased form `Page<any>` takes any
        // instance, and an erased value is checked against the instance.
        if let Some((declared, wanted)) = self.cx.instance_view(expected)
            && let Some((made, given)) = self.cx.instance_view(actual)
            && declared == made
            && wanted != given
        {
            if wanted.iter().all(|a| a == "any") {
                return Ok(());
            }
            if self.generic_block(value, declared, &wanted, expected, where_)? {
                return Ok(());
            }
            if !given.iter().all(|a| a == "any") {
                return Err(err(
                    "KS_TYPE",
                    where_,
                    &format!(
                        "{} is not {}. Type arguments must match exactly",
                        self.cx.written_kind(actual),
                        self.cx.written_kind(expected)
                    ),
                ));
            }
        }
        if let Some(id) = rule_id(expected)
            && self.cx.program.rules[id].base == closures::FUNCTION
        {
            return self.cast_function(actual, expected, id, choice, where_);
        }
        if let Some(contract) = self.cx.contract(expected) {
            return self.cast_contract(actual, expected, contract, where_, value.is_none());
        }
        if let Some(item) = self.cx.held_rule(expected)
            && self.cx.contract(&format!("#{item}")).is_some()
            && actual != expected
            && Some(actual) != expected.strip_suffix('?')
        {
            let message = match receiver(expected) {
                "map" => {
                    "A map of a contract is written as a map: {a: b}. Another map cannot turn into one"
                }
                _ => {
                    text!(
                        "A list of a contract is written as a list: [a, b]. Another list cannot turn into one"
                    )
                }
            };
            return Err(err("KS_CONTRACT", where_, message));
        }
        if let Some(item) = self.cx.held_rule(expected) {
            // A list or map of a declared type is checked element by element
            // through a rule of its own.
            if actual == expected || Some(actual) == expected.strip_suffix('?') {
                return Ok(());
            }
            // A list cannot be converted element by element without minting.
            if self.cx.sealed(item) {
                return Err(sealed_error(where_));
            }
            self.same_model_id(item, self.cx.held_rule(actual), where_)?;
            let actual_base = self.cx.underlying(actual);
            let base = actual_base.trim_end_matches('?');
            let shape = receiver(expected.trim_end_matches('?'));
            let listed = receiver(base) == shape
                && within(base).is_some_and(|e| {
                    matches!(e.trim_end_matches('?'), "any" | "map")
                        || rule_id(innermost(e)).is_some()
                });
            // A struct is no map of values.
            let record = shape == "map" && rule_id(actual).is_some();
            if record
                || !(matches!(base, "any" | "null")
                    || base == shape
                    || listed
                    || base.contains('|'))
            {
                let message = match shape {
                    "map" => text!("Incompatible map type"),
                    _ => text!("Incompatible list type"),
                };
                return Err(err("KS_TYPE", where_, message));
            }
            if value.is_some() {
                self.cx.check_decode(actual, expected, where_)?;
            }
            let id = self.cx.container_rule(expected).expect("a declared item");
            let pc = self.emit(Op::Refine(id, expected.ends_with('?'), false));
            self.spans[pc] = where_;
            return Ok(());
        }
        if let Some(id) = rule_id(expected) {
            if actual == expected || Some(actual) == expected.strip_suffix('?') {
                return Ok(());
            }
            if self.cx.sealed(id) {
                return self.seal(actual, expected, id, choice, where_);
            }
            if self.cx.program.rules[id].base == UNION {
                return self.cast_union(actual, expected, id, value, choice);
            }
            self.same_model_id(id, rule_id(actual), where_)?;
            let nullable = expected.ends_with('?');
            let rule = &self.cx.program.rules[id];
            // A set is made by the check below, whatever builds its list.
            let set = self.cx.set_item(id).map(str::to_owned);
            // Its items are put in order, which only these have.
            if let Some(item) = &set
                && !self.cx.ordered_items(item, 0)
            {
                let message = text!("A set holds text, numbers, or structs made of them");
                return Err(err("KS_TYPE", where_, message));
            }
            if let Some(item) = &set
                && let Some(Expr {
                    kind: E::List(items),
                    ..
                }) = value
            {
                for e in items {
                    if let Some(lit) = literal(e, self.blocks()) {
                        lit.and_then(|v| v.coerce(item))
                            .map_err(|code| err(&code, span(e), text!("Invalid set item")))?;
                    }
                }
            }
            let literal = if set.is_some() {
                None
            } else if let Some(e) = value
                && let E::Property(_, member, _, _) = &e.kind
                && self.enum_member(e)?.is_some()
            {
                Some(Ok(Val::Str(member.as_str().into())))
            } else {
                value.and_then(|e| rule_literal(e, self.blocks()))
            };
            if let Some(lit) = literal {
                let text = "Value does not satisfy the declared type";
                let lit = lit.map_err(|code| err(&code, where_, text))?;
                let checked = self
                    .cx
                    .check_written(id, &lit, nullable, choice)
                    .map_err(|code| refused(rule, &lit, &code, where_, text))?;
                // Store the validated representation, including conversions
                // where the source literal has a different base type.
                // An email or uuid has no constant of its own, so the check
                // below converts the text when it runs.
                // Written text whose value is not text, such as money or a
                // duration, is converted by the check when it runs.
                let text_to_value = matches!(lit, Val::Str(_))
                    && checked
                        .as_ref()
                        .is_some_and(|c| !matches!(c, Val::Str(_) | Val::Handle(_)));
                if let Some(checked) =
                    checked.filter(|c| !text_to_value && !matches!(c, Val::Email(_) | Val::Uuid(_)))
                {
                    let op = match checked {
                        Val::Handle(s) => Op::Handle(self.key(&s)),
                        Val::Str(s) => Op::String(self.key(&s)),
                        Val::Float(n) => Op::Float(n),
                        _ => return Ok(()),
                    };
                    *self.body.ops.last_mut().unwrap() = op;
                    return Ok(());
                }
            }
            let actual_base = self.cx.underlying(actual);
            let base = actual_base.trim_end_matches('?');
            let compatible = base == rule.base
                || rule.base == "map" && entry(base).is_some()
                || (set.is_some() || rule.base == "list") && receiver(base) == "list"
                || base == "int" && rule.base == "float"
                || matches!(base, "any" | "null")
                || base.contains('|')
                || (choice && base == "bool")
                // As the type it is made on, which reads text.
                || (base == "string"
                    && matches!(rule.base, "handle" | "email" | "uuid" | "money" | "duration"))
                || (text_native(base) && rule.base == "string");
            if !compatible {
                // An exported block of another file is a function that builds it.
                let message = match base {
                    "function" => text!("This is a function, not what it gives: call it with ()"),
                    _ => text!("Incompatible refinement base"),
                };
                return Err(err("KS_TYPE", where_, message));
            }
            if value.is_some() {
                self.cx.check_decode(actual, expected, where_)?;
            }
            let pc = self.emit(Op::Refine(id, nullable, choice));
            self.spans[pc] = where_;
            return Ok(());
        }
        let given = actual;
        let actual_base = self.cx.underlying(actual);
        let actual = actual_base.as_ref();
        let base_of_expected = expected.trim_end_matches('?');
        if !known(expected) {
            return Err(no_type(where_, expected));
        }
        // A struct is no map of values.
        if entry(base_of_expected).is_some() && rule_id(given).is_some() && actual == "map" {
            return Err(err("KS_TYPE", where_, text!("Incompatible map type")));
        }
        if matches!(expected, "any" | "any?")
            || actual == expected
            || Some(actual) == expected.strip_suffix('?')
        {
            return Ok(());
        }
        let base = expected.trim_end_matches('?');
        if let Some(inner) = base.strip_suffix("[]")
            && !base.contains('|')
            && let Some(Expr {
                kind: E::List(items),
                ..
            }) = value
        {
            for item in items {
                if let Some(lit) = literal(item, self.blocks()) {
                    lit.and_then(|v| v.coerce(inner))
                        .map_err(|code| err(&code, span(item), text!("Invalid list element")))?;
                }
            }
        }
        if let Some(v) = value.and_then(|e| literal(e, self.blocks())) {
            v.and_then(|v| v.coerce(expected)).map_err(|code| {
                let fault = value.filter(|_| code == "KS_REGEX");
                fault.and_then(patterns::text_fault).unwrap_or_else(|| {
                    err(&code, where_, "Value does not satisfy the declared type")
                })
            })?;
        } else if !(actual == "any"
            || actual.contains('|')
            || base.contains('|')
            || (receiver(actual) == "list" && receiver(base) == "list")
            || (receiver(actual) == "map" && receiver(base) == "map")
            || actual.ends_with('?')
            || (actual == "null" && expected.ends_with('?'))
            || matches!((actual, base), ("int", "float" | "port") | ("port", "int"))
            || (actual == "string" && text_native(base))
            || (text_native(actual) && base == "string"))
        {
            // A map may hold a declared type, which its ID does not name.
            let written = |kind: &str| match kind.contains("map<") {
                true => self.cx.written_kind(kind),
                false => kind.to_owned(),
            };
            return Err(err(
                "KS_TYPE",
                where_,
                &format!("Expected {}, got {}", written(expected), written(actual)),
            ));
        }
        let k = self.key(expected);
        self.emit(Op::Cast(k));
        Ok(())
    }
    // `withHidden()` writes every hidden value, `withHidden([.a, .b])` only
    // those declared fields of the value or of each listed value.
    fn with_hidden(&mut self, target: &Expr, args: &[Arg]) -> Result<String> {
        let t = self.expr(target)?;
        self.model = None;
        let fields = match args {
            [] => None,
            [arg] if arg.label.is_none() => match &arg.value.kind {
                E::List(items) if !items.is_empty() => Some(items),
                _ => return Err(err("KS_ARGUMENT", self.at, text!("Expected [.field, ...]"))),
            },
            _ => return Err(err("KS_ARGUMENT", self.at, text!("Expected [.field, ...]"))),
        };
        if let Some(items) = fields {
            let base = t.trim_end_matches('?');
            let rule = rule_id(base)
                .filter(|_| !base.ends_with("[]"))
                .or_else(|| item_rule(base))
                .map(|id| &self.cx.program.rules[id])
                .filter(|rule| rule.base == "map")
                .ok_or_else(|| {
                    err(
                        "KS_TYPE",
                        span(target),
                        text!("Naming fields needs a value of a declared interface"),
                    )
                })?;
            let mut names: Vec<&str> = vec![];
            for item in items {
                let name = field_reference(item)
                    .filter(|name| rule.fields.contains_key(*name))
                    .ok_or_else(|| err("KS_FIELD", span(item), text!("Unknown interface field")))?;
                // A private field is never written, even by its own file.
                if rule.private(name) == Some(true) {
                    return Err(private_error(span(item)));
                }
                if names.contains(&name) {
                    return Err(err("KS_DUPLICATE", span(item), "Duplicate field"));
                }
                names.push(name);
            }
            for name in &names {
                let k = self.key(name);
                self.emit(Op::String(k));
            }
            self.emit(Op::List(names.len()));
        }
        let k = self.key("#toJsonShown");
        self.emit(Op::Method(k as u32, (usize::from(fields.is_some())) as u32));
        Ok("string".into())
    }
    // `reveal`, `hide` and `isHidden` work on any value. A hidden value has no
    // other method.
    fn hidden_method(&mut self, base: &str, name: &str, args: &[Arg]) -> Result<Option<String>> {
        if name == "withHidden" {
            return Err(err(
                "KS_HIDDEN",
                self.at,
                text!("Use ->withHidden() only before ->toJson()"),
            ));
        }
        let core = matches!(name, "reveal" | "hide" | "isHidden");
        if !core && !is_hidden(base) {
            return Ok(None);
        }
        if !core && name != "type" {
            return Err(hidden_error(self.at));
        }
        if !args.is_empty() {
            return Err(err("KS_ARGUMENT", self.at, text!("Expected no arguments")));
        }
        let optional = base.ends_with('?');
        let plain = base.strip_prefix("hidden ").unwrap_or(base);
        let kind = match name {
            "isHidden" => "bool".to_owned(),
            "type" => "string".to_owned(),
            "reveal" => plain.to_owned(),
            _ if plain == "any" || plain == "null" => "any".to_owned(),
            _ => {
                let mut kind = format!("hidden {}", plain.trim_end_matches('?'));
                if optional {
                    kind.push('?');
                }
                kind
            }
        };
        let k = self.key(name);
        self.emit(Op::Method(k as u32, 0));
        Ok(Some(kind))
    }
    fn condition(&mut self, e: &Expr) -> Result<()> {
        let t = self.expr(e)?;
        self.boolean(&t, e)
    }
    // A test needs a bool. Name both types, as a literal would otherwise
    // report a generic conversion failure.
    fn boolean(&mut self, actual: &str, e: &Expr) -> Result<()> {
        let underlying = self.cx.underlying(actual);
        let base = underlying.trim_end_matches('?');
        if !matches!(base, "bool" | "any" | "null") && !base.contains('|') {
            let mut error = err("KS_TYPE", span(e), &format!("Expected bool, got {base}"));
            error["expected"] = json!("bool");
            error["actual"] = json!(base);
            return Err(error);
        }
        self.cast(actual, "bool", Some(e))
    }
    fn block(&mut self, body: &[Stmt]) -> Result<()> {
        self.scopes.push(HashMap::new());
        self.scoped_statements(body)?;
        self.pop_scope();
        Ok(())
    }
    fn pop_scope(&mut self) {
        #[cfg(feature = "debug")]
        if let Some(info) = &mut self.debug {
            let scope = self.scopes.pop().unwrap();
            let end = self.body.ops.len();
            let outer = self.scopes.is_empty();
            info.locals.extend(
                scope
                    .into_iter()
                    .filter(|(_, binding)| binding.kind != SKIPPED)
                    .map(|(name, binding)| Local {
                        name,
                        slot: binding.slot,
                        kind: binding.kind,
                        range: binding.start_pc..end,
                        outer,
                    }),
            );
            return;
        }
        self.scopes.pop();
    }
    fn clear_from(&mut self, start: usize) {
        if start < self.live {
            self.emit(Op::Clear(start as u32, self.live as u32));
        }
    }
    fn scoped_statements(&mut self, body: &[Stmt]) -> Result<()> {
        let start = self.live;
        self.statements(body)?;
        // Loop jumps clean up before branching. Return drops the whole frame.
        if !matches!(
            body.last().map(|s| &s.kind),
            Some(S::Break | S::Continue | S::Return(_))
        ) {
            self.clear_from(start);
        }
        self.live = start;
        Ok(())
    }
    fn begin_loop_body(&mut self) {
        self.loops.push(Loop {
            first_local: self.live,
            mark: self.leaned.len(),
            ..Loop::default()
        });
    }
    /// The type of what `depth` keys under a binding hold, if they may be
    /// assigned.
    fn path_kind(&self, b: &Binding, depth: usize) -> Option<String> {
        if b.model.is_some() || b.kind.contains('|') {
            return None;
        }
        let mut kind = b.kind.trim_end_matches('?');
        for _ in 0..depth {
            kind = match within(kind) {
                Some(item) => item,
                None if matches!(kind, "any" | "list" | "map") => "any",
                None => return None,
            };
        }
        Some(self.item_kind(kind))
    }
    /// A list names a hidden element type by its rule alone; keep the mark.
    fn item_kind(&self, kind: &str) -> String {
        match rule_id(kind) {
            Some(id) if self.cx.program.rules[id].hidden => format!("hidden {kind}"),
            _ => kind.to_owned(),
        }
    }
    /// The struct that a write under a binding of this type rebuilds: one with
    /// fields, and no model, as a row is not changed in memory.
    fn rebuilt(&self, kind: &str) -> Option<usize> {
        let id = rule_id(kind)?;
        let rule = &self.cx.program.rules[id];
        (rule.base == "map" && !rule.fields.is_empty() && self.cx.model_id(id).is_none())
            .then_some(id)
    }
    /// The type of the field or item that `path` leads to from a struct. Every
    /// step is a declared field, or an item of a list or a map.
    fn field_path_kind(&self, root: &str, path: &[Expr]) -> Result<String> {
        let mut kind = root.to_owned();
        for key in path {
            present(&kind, self.at)?;
            // What `any` holds has rules that no check here knows.
            if kind.trim_end_matches('?') == "any" {
                return Err(err(
                    "KS_TYPE",
                    self.at,
                    "This write goes through a value of type any. Take it out, change it and write it back",
                ));
            }
            if let Some(id) = rule_id(&kind)
                && self.cx.program.rules[id].base == "map"
            {
                let E::Str(name) = &key.kind else {
                    return Err(err(
                        "KS_TYPE",
                        span(key),
                        "A struct's field is written by its name",
                    ));
                };
                self.private_key(&kind, name, true, span(key))?;
                let rule = &self.cx.program.rules[id];
                let Some(field) = rule.fields.get(name.as_str()) else {
                    return Err(err("KS_FIELD", span(key), &format!("Unknown field {name}")));
                };
                kind = field.to_string();
                if rule.optional.contains(name.as_str()) && !kind.ends_with('?') {
                    kind.push('?');
                }
            } else {
                kind = match within(&kind) {
                    Some(item) => item.to_owned(),
                    None if matches!(kind.as_str(), "any" | "list" | "map") => "any".to_owned(),
                    None => return Err(err("KS_TYPE", self.at, REBUILD)),
                };
            }
        }
        Ok(self.item_kind(&kind))
    }
    /// `xs[i] = v`, `m.k += v`: keys, then the value, then one `SetPath`. Into
    /// a struct it is `SetPath` on a copy, which is checked as a new value of
    /// the struct and only then stored, so that a refused write changes nothing.
    fn assign_path(
        &mut self,
        b: &Binding,
        name: &str,
        path: &[Expr],
        op: &str,
        value: &Expr,
    ) -> Result<()> {
        // Declared shapes keep their invariants by being rebuilt, never patched.
        let kind = self.narrowed(Some((b.slot, String::new())), b.kind.clone());
        present(&kind, self.at)?;
        // A union names no single item type: `int | list<string>` is not a list
        // of `int | list`, so no index write can be checked against it.
        let rebuilt = b.model.is_none().then(|| self.rebuilt(&kind)).flatten();
        if let Some(first) = path.first()
            && let E::Str(name) = &first.kind
        {
            self.private_key(&kind, name, true, span(first))?;
        }
        let kind = match rebuilt {
            Some(_) => self.field_path_kind(&kind, path)?,
            None => self
                .path_kind(b, path.len())
                .ok_or_else(|| err("KS_TYPE", self.at, REBUILD))?,
        };
        let mut temps = vec![];
        for key in path {
            self.operand(key, true)?;
            if op != "=" || rebuilt.is_some() {
                // Evaluate each key once, for the read, the write and the marks.
                let slot = self.slot()?;
                self.emit(Op::Store(slot));
                temps.push(slot);
            }
        }
        for &slot in &temps {
            self.emit(Op::Load(slot));
        }
        if op == "=" {
            self.note_assigned_back(name, path, value, &kind);
        }
        let actual = if op == "=" {
            if kind == "any" {
                self.expr(value)?
            } else {
                self.expr_for(value, &kind)?
            }
        } else {
            self.emit(Op::Load(b.slot));
            for &slot in &temps {
                self.emit(Op::Load(slot));
                self.emit(Op::Index);
            }
            let op = op.trim_end_matches('=');
            // The held value is on the stack, so only the other is written.
            let held = Expr {
                kind: E::Null,
                start: value.start,
                end: value.end,
            };
            match self.struct_operator(&kind, op, &held, value)? {
                Some(kind) => kind,
                None => {
                    let rhs = self.expr(value)?;
                    self.binary(&kind, op, &rhs)?
                }
            }
        };
        if kind != "any" {
            self.cast(&actual, &kind, (op == "=").then_some(value))?;
        }
        // A key that stands in the source leaves a model what it was.
        let written = path.last().is_some_and(|key| {
            matches!(key.kind, E::Str(_)) || self.inline_constant(key).is_some()
        });
        let mark = if written { crate::values::WRITTEN } else { 0 };
        let Some(id) = rebuilt else {
            self.emit(Op::SetPath(b.slot as u32, path.len() as u32 | mark));
            return Ok(());
        };
        // Copied after the right side, which may itself have changed the value.
        let copy = self.slot()?;
        self.emit(Op::Load(b.slot));
        self.emit(Op::Store(copy));
        self.emit(Op::SetPath(copy as u32, path.len() as u32 | mark));
        // The checks of the struct know its own value by its mark, which the
        // write took away.
        self.emit(Op::Load(b.slot));
        self.emit(Op::Load(copy));
        for &slot in &temps {
            self.emit(Op::Load(slot));
        }
        self.emit(Op::Reproof(id as u32, temps.len() as u32));
        self.emit(Op::Refine(id, false, false));
        self.emit(Op::Store(b.slot));
        self.emit(Op::Clear(copy as u32, copy as u32 + 1));
        // What was known of its fields is not.
        self.facts
            .retain(|(slot, path)| *slot != b.slot || path.is_empty());
        Ok(())
    }
    /// Whether a test in the reviewed kscript/http can only be false in the
    /// program that is being compiled: nobody develops a built one, and it may
    /// have no address. The code behind the test is checked and then dropped,
    /// so that no program carries what only a developer can run.
    #[cfg(feature = "host")]
    fn never(&self, test: &Expr) -> bool {
        match &test.kind {
            _ if !self.cx.modules[self.module].http_adapter() => false,
            E::Binary(a, op, b) if matches!(op.as_str(), "and" | "&&") => {
                self.never(a) || self.never(b)
            }
            E::Binary(a, op, b) if op == "!=" && matches!(b.kind, E::Null) => {
                matches!(&a.kind, E::Name(name)
                    if self.find(name).is_ok_and(|b| Some(b.slot) == self.no_address))
            }
            _ => bare_call(test, "hostLocal") && !crate::modules::site::local(),
        }
    }
    #[cfg(not(feature = "host"))]
    fn never(&self, _: &Expr) -> bool {
        false
    }
    fn statements(&mut self, body: &[Stmt]) -> Result<()> {
        // A function written inside the expression answers for itself.
        let catching = std::mem::take(&mut self.catching);
        self.each_statement(body)?;
        self.catching = catching;
        Ok(())
    }
    fn each_statement(&mut self, body: &[Stmt]) -> Result<()> {
        let mut rest = body;
        while let Some((stmt, after)) = rest.split_first() {
            let here = rest;
            rest = after;
            self.at = (stmt.start, stmt.end);
            #[cfg(feature = "debug")]
            if let Some(info) = &mut self.debug
                && !matches!(
                    stmt.kind,
                    S::Import { .. }
                        | S::Reexport { .. }
                        | S::Fn(_)
                        | S::Type(_)
                        | S::AddOn(_)
                        | S::Constant { .. }
                )
            {
                info.statements.push((self.body.ops.len(), stmt.start));
            }
            match &stmt.kind {
                S::Import { .. }
                | S::Reexport { .. }
                | S::Fn(_)
                | S::Type(_)
                | S::AddOn(_)
                | S::Constant { .. } => {
                    if self.function.is_some() || self.scopes.len() != 1 {
                        return Err(err(
                            "KS_SCOPE",
                            self.at,
                            text!("Imports and functions belong at top level"),
                        ));
                    }
                }
                S::Lambda(name, f) => self.lambda(name, f, stmt.end - stmt.start)?,
                S::Guard(policy, params) => self.policy_guard(policy, params)?,
                // The rest of the body is compiled apart, for `next()`.
                S::Apply(..) => return self.run_add_ons(),
                // A scalar top-level constant is shared with declared functions.
                S::Bind { mode, name, .. }
                    if mode == "const"
                        && self.function.is_none()
                        && self.scopes.len() == 1
                        && matches!(
                            self.cx.local_constants[self.module].get(name.as_str()),
                            Some(Some(_))
                        ) => {}
                S::Bind {
                    mode,
                    name,
                    ty: declared,
                    value,
                } => {
                    if mode == "let" && matches!(value.kind, E::Spawn(_)) {
                        rest = &here[self.spawn(here)?..];
                        continue;
                    }
                    // `let g = fn(x) => ...`, `let g = double` or `let g = lib.double`
                    // name a function. Calls expand or call it, as for a local function.
                    if mode == "let"
                        && declared.is_none()
                        && matches!(value.kind, E::Fn(_) | E::Name(_) | E::Property(..))
                        && !self.imported_model(value)
                        && let Some(lambda) = self.function_value(value)?
                    {
                        self.bind_function(name, lambda)?;
                        continue;
                    }
                    let hoisted = (mode == "const")
                        .then(|| self.declares(name, value))
                        .flatten();
                    if mode == "const" && hoisted.is_none() && !self.constant(value) {
                        if let Some(error) = self.named_below(value) {
                            return Err(error);
                        }
                        return Err(err(
                            "KS_CONST",
                            span(value),
                            text!("Constant requires a pure constant expression"),
                        ));
                    }
                    self.place = Some((updates::node(value), false));
                    let kind = match (declared, &value.kind) {
                        _ if hoisted.is_some() => {
                            self.read_constant(hoisted.expect("a hoisted constant"))
                        }
                        (Some(declared), E::Catch(input, filter, fallback)) => {
                            let expected = self.cx.checked_type(self.module, declared, self.at)?;
                            // The boundary is catchable only when the handler
                            // admits `Type`. Otherwise it stays fatal.
                            let typed = filter
                                .as_deref()
                                .is_none_or(|k| k.split('|').any(|k| k == "Type"));
                            let actual = self.recover(
                                input,
                                filter.as_deref(),
                                fallback,
                                Some(&expected),
                                typed,
                                true,
                            )?;
                            if !typed {
                                self.cast(&actual, &expected, Some(value))?;
                            }
                            expected
                        }
                        (Some(declared), _) => {
                            let expected = self.cx.checked_type(self.module, declared, self.at)?;
                            let actual = self.expr_for(value, &expected)?;
                            self.cast(&actual, &expected, Some(value))?;
                            expected
                        }
                        (None, E::Catch(input, filter, fallback)) => {
                            self.recover(input, filter.as_deref(), fallback, None, false, true)?
                        }
                        (None, _) => self.expr(value)?,
                    };
                    // Another pattern can follow in a `var`.
                    let kind = match mode.as_str() {
                        "var" => self.cx.any_pattern(kind),
                        _ => kind,
                    };
                    let model = self.declared_model(name, value).or(self.model.take());
                    // A `var` can be given another list, so it says its type.
                    let listed = self.listed.take().filter(|_| {
                        mode != "var"
                            && declared.is_none()
                            && matches!(value.kind, E::List(_) | E::Name(_))
                    });
                    // Read before the name is declared, which may hide one.
                    let written = mode != "var" && self.holds_sql() && self.is_written(value);
                    self.note_kept_old(name, value, &kind);
                    let slot = self.declare(name, kind, mode == "var")?;
                    if let Some(b) = self.scopes.last_mut().unwrap().get_mut(name.as_str()) {
                        b.model = model;
                        b.written = written;
                        b.listed = listed;
                    }
                    self.emit(Op::Store(slot));
                    #[cfg(feature = "host")]
                    if mode == "let"
                        && bare_call(value, "hostOrigin")
                        && matches!(self.body.ops[..], [.., Op::Null, Op::Store(_)])
                    {
                        self.no_address = Some(slot);
                    }
                }
                S::Assign {
                    name,
                    path,
                    op,
                    value,
                } => {
                    let b = self.find(name)?;
                    if !b.mutable {
                        return Err(err(
                            "KS_IMMUTABLE",
                            self.at,
                            text!("Use var for a mutable binding"),
                        ));
                    }
                    self.note_write(name);
                    if op == "=" && path.is_empty() {
                        self.note_assigned_back(name, path, value, &b.kind);
                    }
                    if !path.is_empty() {
                        self.assign_path(&b, name, path, op, value)?;
                        continue;
                    }
                    let actual = if op == "=" {
                        self.place = Some((updates::node(value), false));
                        // Only what this value gives says which rows it holds.
                        self.model = None;
                        self.expr_for(value, &b.kind)?
                    } else {
                        self.model = None;
                        self.emit(Op::Load(b.slot));
                        let kind = self.narrowed(Some((b.slot, String::new())), b.kind.clone());
                        let op = op.trim_end_matches('=');
                        let held = Expr {
                            kind: E::Name(name.clone()),
                            start: value.start,
                            end: value.end,
                        };
                        match self.struct_operator(&kind, op, &held, value)? {
                            Some(kind) => kind,
                            None => {
                                let rhs = self.expr(value)?;
                                self.binary(&kind, op, &rhs)?
                            }
                        }
                    };
                    // Where the whole value is a `+`, nothing jumps to the
                    // `Store` after it. A `?:`, `??` or `catch` does.
                    let sum =
                        op == "+=" || matches!(&value.kind, E::Binary(_, plus, _) if plus == "+");
                    let value = (op == "=").then_some(value);
                    let model = if op == "=" { self.model.take() } else { None };
                    self.assign_binding(name, &b, &actual, value, model)?;
                    if sum {
                        self.append_in_place(&b);
                    }
                }
                S::Return(v) => {
                    self.place = v.as_ref().map(|v| (updates::node(v), false));
                    self.return_value(v.as_ref())?
                }
                S::Echo(e) => {
                    self.place = Some((updates::node(e), false));
                    let t = self.expr(e)?;
                    if is_bytes(&self.cx.underlying(&t)) {
                        return Err(bytes_error(span(e)));
                    }
                    self.emit(Op::Echo);
                }
                S::Expr(e) => {
                    if updates::idle(e) {
                        let message = text!("This line is only a value and does nothing");
                        return Err(err("KS_NO_EFFECT", span(e), message));
                    }
                    let mark = self.assigned.len();
                    self.expression_statement(e)?;
                    // Only an `assert` statement always runs.
                    if let E::Call(callee, args) = &e.kind
                        && matches!(&callee.kind, E::Name(n) if n == "assert")
                        && let [condition] = args.as_slice()
                    {
                        self.learn(self.proves(&condition.value, true, mark));
                    }
                }
                S::If(branches, no) => {
                    // An `else if` chain compiles in one pass, without nesting.
                    let mut ends = Vec::with_capacity(branches.len());
                    let mut after = None;
                    for (test, yes) in branches {
                        let mark = self.assigned.len();
                        self.condition(test)?;
                        let jump = self.emit(Op::BranchFalse(0));
                        let entry = self.facts.clone();
                        let otherwise = self.proves(test, false, mark);
                        self.learn(self.proves(test, true, mark));
                        let dropped = self.never(test).then(|| self.mark());
                        self.block(yes)?;
                        if !exits(yes) {
                            merge(&mut after, &self.facts);
                        }
                        match &dropped {
                            Some(mark) => self.rewind(mark),
                            None => ends.push(self.emit(Op::Jump(0))),
                        }
                        self.patch(jump);
                        self.facts = entry;
                        self.learn(otherwise);
                    }
                    self.block(no)?;
                    if !exits(no) {
                        merge(&mut after, &self.facts);
                    }
                    if let Some(after) = after {
                        self.facts = after;
                    }
                    for end in ends {
                        self.patch(end);
                    }
                }
                S::While(e, stmts) => {
                    let begin = self.body.ops.len();
                    self.forget_assigned(stmts);
                    let mark = self.assigned.len();
                    let read = self.leaned.len();
                    self.condition(e)?;
                    let end = self.emit(Op::BranchFalse(0));
                    let entry = self.facts.clone();
                    self.learn(self.proves(e, true, mark));
                    self.begin_loop_body();
                    // The condition is read again for each turn.
                    if let Some(l) = self.loops.last_mut() {
                        l.mark = read;
                    }
                    self.block(stmts)?;
                    self.loop_end(begin, Some(end), None)?;
                    self.facts = entry;
                }
                S::For(l) => self.for_loop(l)?,
                S::Break => self.finish_exit(Exit::Break)?,
                S::Continue => self.finish_exit(Exit::Continue)?,
                S::Try(body, catches, cleanup) => self.protected(body, catches, cleanup)?,
            }
        }
        Ok(())
    }
    /// A `var` of text that is given what it holds and more, as by `s += x`,
    /// grows where it stands. Only for a value that is a `+` as a whole. `Append` does the same as the two ops it takes
    /// the place of, whatever the left side of the `+` was.
    fn append_in_place(&mut self, b: &Binding) {
        let ops = &self.body.ops;
        let [.., Op::Binary(key), Op::Store(slot)] = ops[..] else {
            return;
        };
        if b.kind == "string" && slot == b.slot && &*self.cx.program.strings[key] == "+" {
            let at = ops.len() - 2;
            self.body.ops.truncate(at + 1);
            self.spans.truncate(at + 1);
            self.body.ops[at] = Op::Append(slot);
        }
    }
    fn loop_end(
        &mut self,
        begin: usize,
        end: Option<usize>,
        inc: Option<(usize, usize)>,
    ) -> Result<()> {
        let l = self.loops.pop().unwrap();
        for i in l.continues {
            self.patch(i)
        }
        let advance =
            inc.map(|(counter, bound)| self.emit(Op::Advance(counter as u32, bound as u32, 0)));
        self.emit(Op::Jump(begin));
        if let Some(i) = advance {
            self.patch(i)
        }
        if let Some(end) = end {
            self.patch(end);
        }
        for i in l.breaks {
            self.patch(i)
        }
        Ok(())
    }
    /// `a + b` of a struct with a method `plus`, and `-` and `*` with `minus`
    /// and `times`. `a` is on the stack already, as for `a->plus(b)`.
    fn struct_operator(
        &mut self,
        left: &str,
        op: &str,
        a: &Expr,
        b: &Expr,
    ) -> Result<Option<String>> {
        let name = match op {
            "+" => "plus",
            "-" => "minus",
            "*" => "times",
            _ => return Ok(None),
        };
        let found = rule_id(left)
            .filter(|_| !left.ends_with('?'))
            .and_then(|id| self.cx.method_of(self.module, id, name));
        let Some((owner, method)) = found else {
            return Ok(None);
        };
        #[cfg(feature = "host")]
        if owner != self.module {
            self.cx.check_grants(self.module, owner, self.at)?;
        }
        let other = Arg {
            label: None,
            value: b.clone(),
            start: b.start,
            end: b.end,
        };
        self.bind_call(owner, method, &[other], Some((left, a)))
            .map(Some)
    }

    /// `let top = stack->pop()` where `pop` gives an answer and the changed
    /// stack in a struct. The lint tells it when that field is never read.
    fn note_kept_old(&mut self, name: &str, value: &Expr, kind: &str) {
        let E::Method(receiver, method, ..) = &value.kind else {
            return;
        };
        let E::Name(local) = &receiver.kind else {
            return;
        };
        let Some(held) = self.find(local).ok().filter(|b| b.mutable) else {
            return;
        };
        let Some((id, answer)) = rule_id(&held.kind).zip(rule_id(kind)) else {
            return;
        };
        // The method is the struct's own, and its answer is another struct.
        if id == answer || self.cx.method_of(self.module, id, method).is_none() {
            return;
        }
        let fields = &self.cx.program.rules[answer].fields;
        let Some((field, _)) = fields.iter().find(|(_, kind)| rule_id(kind) == Some(id)) else {
            return;
        };
        let message = format!(
            "{method} gives the changed {local} back in {name}.{field}. Store it: {local} = {name}.{field}"
        );
        let mut note = err("KS_KEPT_OLD", span(value), &message);
        note["severity"] = "warning".into();
        note["file"] = json!(self.cx.modules[self.module].path.to_string_lossy());
        note["binding"] = json!(name);
        note["field"] = json!(field);
        if !self.cx.notes.contains(&note) {
            self.cx.notes.push(note);
        }
    }

    /// A set and a list are compared as two sets: the list, which is on the
    /// stack under or over the set, is made one. Two lists stay in order.
    fn as_sets(&mut self, left: String, right: String, at: Span) -> Result<(String, String)> {
        let set = |cx: &Context, kind: &str| {
            let id = rule_id(kind.trim_end_matches('?'))?;
            cx.set_item(id).map(|item| (id, item.to_owned()))
        };
        let (on_left, on_right) = (set(self.cx, &left), set(self.cx, &right));
        let ((id, item), list, under) = match (on_left, on_right) {
            (Some(found), None) => (found, right.clone(), false),
            (None, Some(found)) => (found, left.clone(), true),
            _ => return Ok((left, right)),
        };
        let listed = self.cx.underlying(&list);
        let listed = listed.trim_end_matches('?');
        if receiver(listed) != "list" {
            return Ok((left, right));
        }
        if let Some(given) = listed.strip_suffix("[]")
            && arms::never_equal(given, &item)
        {
            let message = format!("A set of {item} is never equal to a list of {given}");
            return Err(err("KS_TYPE", at, &message));
        }
        let held = match under {
            true => {
                let slot = self.declare("#set", right.clone(), false)?;
                self.emit(Op::Store(slot));
                Some(slot)
            }
            false => None,
        };
        // `>` leaves a list whose items the set does not take as it is.
        let key = self.key(&format!(">#{id}"));
        let pc = self.emit(Op::Boundary(key));
        self.spans[pc] = at;
        if let Some(slot) = held {
            self.emit(Op::Load(slot));
        }
        Ok((left, right))
    }
    fn binary(&mut self, left: &str, op: &str, right: &str) -> Result<String> {
        // A set joins by `->union`, so that nothing says which repeats go.
        let set = |kind: &str| {
            let id = rule_id(kind.trim_end_matches('?'));
            id.is_some_and(|id| self.cx.set_item(id).is_some())
        };
        let other = |kind: &str| matches!(kind, "string" | "any");
        if op == "+" && (set(left) || set(right)) && !other(left) && !other(right) {
            return Err(err("KS_OPERATOR", self.at, "A set takes ->union(items)"));
        }
        let l = self.cx.underlying(left);
        let r = self.cx.underlying(right);
        let (left, right) = (l.as_ref(), r.as_ref());
        // Only a test for `null` reads a hidden operand.
        let null_test =
            matches!(op, "==" | "!=" | "===" | "!==") && (left == "null" || right == "null");
        if (is_hidden(left) || is_hidden(right)) && !null_test {
            return Err(hidden_error(self.at));
        }
        // Equality and the needle of `in` can compare against null.
        if !matches!(op, "==" | "!=" | "===" | "!==") {
            present(right, self.at)?;
            if op != "in" {
                present(left, self.at)?;
            }
        }
        if matches!(op, "==" | "!=" | "===" | "!==") && arms::never_equal(left, right) {
            let message = format!("A {left} is never equal to a {right}. Convert one of them");
            return Err(err("KS_TYPE", self.at, &message));
        }
        if matches!(op, "<" | ">" | "<=" | ">=") && (left == "regex" || right == "regex") {
            return Err(err("KS_COMPARE", self.at, text!("A pattern has no order")));
        }
        let instruction = match (left, op, right) {
            ("int", "+", "int") => Op::AddInt,
            ("int", "-", "int") => Op::SubInt,
            ("int", "*", "int") => Op::MulInt,
            _ => Op::Binary(self.key(op)),
        };
        self.emit(instruction);
        let t = match (left, op, right) {
            (_, "==" | "!=" | "===" | "!==" | "<" | ">" | "<=" | ">=" | "in", _) => "bool",
            ("any", _, _) | (_, _, "any") => "any",
            ("int", ".." | "..=", "int") => "list",
            ("string", "+", "int" | "float") | ("int" | "float", "+", "string") => {
                return Err(err(
                    "KS_OPERATOR",
                    self.at,
                    "Text does not convert a number. Use interpolation such as \"{a}{b}\"",
                ));
            }
            ("string", "+", other) | (other, "+", "string") if is_bytes(other) => {
                return Err(bytes_error(self.at));
            }
            // A union that may hold money or a duration reads the text.
            (_, "+", "string")
                if left.contains('|')
                    && left
                        .split('|')
                        .any(|part| matches!(part.trim(), "money" | "duration")) =>
            {
                "any"
            }
            ("money", "+", "string") => "money",
            ("duration", "+", "string") => "duration",
            ("string", "+", _) | (_, "+", "string") => "string",
            (a, "+", b) if receiver(a) == "list" && receiver(b) == "list" => {
                return self.joined(a, b);
            }
            (a, "+", b) if receiver(a) == "list" || receiver(b) == "list" => {
                let item = if receiver(a) == "list" { b } else { a };
                let message =
                    format!("Unsupported list + {item}. Use ->push(item) or ->prepend(item)");
                return Err(err("KS_OPERATOR", self.at, &message));
            }
            ("int", "+" | "-" | "*" | "%", "int") => "int",
            ("int", "**", "int") => "any",
            ("float" | "int", "+" | "-" | "*" | "/" | "%" | "**", "float" | "int") => "float",
            ("ip", "+" | "-", "int") | ("int", "+", "ip") => "ip",
            ("ip", "-", "ip") => "int",
            ("money", "+" | "-", "money") => "money",
            ("duration", "+" | "-" | "%", "duration") => "duration",
            ("date" | "datetime", "+" | "-", "duration") => left,
            ("duration", "+", "date" | "datetime") => right,
            ("date", "-", "date") | ("datetime", "-", "datetime") => "duration",
            ("money", "/", "money") | ("duration", "/", "duration") => "float",
            ("duration" | "money", "*" | "/", "int" | "float") => left,
            ("int" | "float", "*", "duration" | "money") => right,
            ("decimal", "+" | "-" | "*" | "/" | "%", "decimal" | "int")
            | ("int", "+" | "-" | "*" | "/" | "%", "decimal") => "decimal",
            _ if left.contains('|') || right.contains('|') => "any",
            _ => {
                return Err(err(
                    "KS_OPERATOR",
                    self.at,
                    &format!("Unsupported {left} {op} {right}"),
                ));
            }
        };
        Ok(t.into())
    }
    /// What `left + right` of two lists holds. It keeps an item type only when
    /// both have the very same one, whose checks both have passed. Otherwise
    /// it is any list, which a typed place checks again.
    fn joined(&self, left: &str, right: &str) -> Result<String> {
        let (left, right) = (left.trim_end_matches('?'), right.trim_end_matches('?'));
        let family = |kind: &str| {
            let item = self.cx.underlying(kind.strip_suffix("[]")?).into_owned();
            (item != "any").then_some(item)
        };
        match (family(left), family(right)) {
            (Some(a), Some(b)) if a != b => {
                let message = format!("A list of {a} does not take a list of {b}");
                Err(err("KS_TYPE", self.at, &message))
            }
            _ if left == right && left.ends_with("[]") => Ok(left.to_owned()),
            _ => Ok("list".into()),
        }
    }
    // Check map literals in source order, while their field expressions
    // still have types and spans. Only nonliteral maps need a whole-map check.
    fn expr_for(&mut self, e: &Expr, expected: &str) -> Result<String> {
        // The settings library's own functions take the block, not its values.
        #[cfg(feature = "host")]
        if self.takes_settings(e, expected) {
            if let E::Name(name) = &e.kind
                && let Ok(bound) = self.find(name)
            {
                self.emit(Op::Load(bound.slot));
                return Ok(bound.kind);
            }
            return self.expression(&Expr {
                kind: E::Call(Box::new(e.clone()), vec![]),
                start: e.start,
                end: e.end,
            });
        }
        self.refuse_listed_member(e, expected)?;
        let named = self.id_entry(e, expected)?;
        let expected = named.as_deref().unwrap_or(expected);
        if matches!(e.kind, E::Call(..) | E::Method(..)) {
            self.reads = Some(((self.module, span(e)), expected.to_owned()));
        }
        self.strict_literal(e, expected)?;
        if let Some(kind) = self.contextual(e, expected) {
            return Ok(kind);
        }
        if let Some(kind) = self.typed_function(e, expected)? {
            return Ok(kind);
        }
        if let E::Catch(input, kind, fallback) = &e.kind {
            let saved = self.at;
            self.at = span(e);
            let kind = self.recover(
                input,
                kind.as_deref(),
                fallback,
                Some(expected),
                false,
                false,
            )?;
            self.at = saved;
            self.model = None;
            return Ok(kind);
        }
        if let E::Map(items, _) = &e.kind
            && let Some(id) = rule_id(expected)
            && self.cx.program.rules[id].base == "map"
        {
            let saved = self.at;
            self.at = span(e);
            let E::Map(_, keys) = &e.kind else {
                unreachable!()
            };
            let trusted = self.own_literal(id, items, keys)?;
            self.map(items, keys, Some(id), None, None)?;
            // Each field is checked above. Cross-field rules need the value,
            // and a model with a hidden field marks what code writes.
            let sealed = self.cx.closed(id);
            if trusted || sealed || !self.cx.program.rules[id].checks.is_empty() {
                let mut checked = if trusted { self.own_rule(id) } else { id };
                if sealed {
                    checked = self.cx.opened(checked);
                }
                let pc = self.emit(Op::Refine(checked, false, false));
                self.spans[pc] = span(e);
            }
            self.at = saved;
            return Ok(format!("#{id}"));
        }
        if let Some(kind) = self.union_items(e, expected)? {
            return Ok(kind);
        }
        if let Some(kind) = self.map_items(e, expected)? {
            return Ok(kind);
        }
        // Once in a list, an ID no longer says which model it is of.
        if let E::List(items) = &e.kind
            && items.len() <= 10000
            && let Some(item) = item_rule(expected).filter(|&id| self.cx.model_id(id).is_some())
        {
            for value in items {
                let kind = self.expr(value)?;
                self.same_model_id(item, rule_id(&kind), span(value))?;
            }
            self.emit(Op::List(items.len()));
            return Ok("list".into());
        }
        // A plain call may be a generic record constructor, whose type
        // arguments the slot can fix.
        if matches!(&e.kind, E::Call(callee, _) if match &callee.kind {
            E::Name(_) => true,
            E::Property(alias, _, false, _) => matches!(alias.kind, E::Name(_)),
            _ => false,
        }) && self.cx.instance_view(expected).is_some()
        {
            self.wanted = Some(expected.trim_end_matches('?').to_owned());
            let kind = self.expr(e);
            self.wanted = None;
            return kind;
        }
        let first = match &e.kind {
            E::Binary(first, op, _) if op == "??" => first,
            _ => e,
        };
        if matches!(first.kind, E::Call(..)) && expected != "any" {
            self.placed = Some((span(first), expected.trim_end_matches('?').to_owned()));
        }
        self.expr(e)
    }
    // Whether this literal may set the record's private fields: its own
    // constructor, or a literal written in the declaring file. Parsed data,
    // maps and other typed values never may.
    fn own_literal(&self, id: usize, items: &[(String, Expr)], keys: &[Span]) -> Result<bool> {
        if self.cx.program.rules[id].numbers.is_empty() {
            return Ok(false);
        }
        let gid = self.cx.base_of(id);
        let home = self.cx.owner_of(gid) == self.module;
        // A constructor's literal is made by the compiler, with no key spans.
        if keys.len() != items.len() {
            let name = &self.cx.declarations[gid].name;
            return Ok(home && self.function.is_some_and(|f| f.name == *name));
        }
        for ((key, _), &at) in items.iter().zip(keys) {
            if let Some((module, _)) = self.cx.private_field(id, key)
                && module != self.module
            {
                return Err(private_error(at));
            }
        }
        Ok(home)
    }
    // The declaring file's twin of a record rule, which accepts its private
    // fields and marks the result as the record.
    fn own_rule(&mut self, id: usize) -> usize {
        let mut twin = self.cx.program.rules[id].clone();
        twin.numbers.push(1);
        let rules = &mut self.cx.program.rules;
        let found = rules
            .iter()
            .position(|r| r.base == "map" && r.numbers == twin.numbers && r.fields == twin.fields);
        found.unwrap_or_else(|| {
            rules.push(twin);
            self.cx.twins.push((rules.len() - 1, id));
            rules.len() - 1
        })
    }
    /// A map literal without a type of its own. `ids` is the record it is
    /// checked against later, once its fields no longer say whose IDs they are.
    fn untyped_map(
        &mut self,
        items: &[(String, Expr)],
        spans: &[Span],
        ids: Option<usize>,
        written: Span,
    ) -> Result<()> {
        // `#tag` is the compiler's own key for a tagged enum variant,
        // so source cannot forge one. Other `#` keys are ordinary.
        if let Some(at) = items
            .iter()
            .zip(spans)
            .find_map(|((key, _), at)| (key == "#tag").then_some(*at))
        {
            return Err(err("KS_SYNTAX", at, text!("Map key #tag is reserved")));
        }
        // Found by its own place: a default is lowered while `self.at` is still
        // the literal that left the field out, whose record it is not.
        let held = self.record_at((self.module, written));
        self.map(items, spans, None, ids, held)
    }
    fn map(
        &mut self,
        items: &[(String, Expr)],
        spans: &[Span],
        interface: Option<usize>,
        ids: Option<usize>,
        held: Option<usize>,
    ) -> Result<()> {
        // A typed literal is built from here, with no `expression` around it.
        self.cx.nesting += 1;
        let mut keys = HashSet::new();
        if items.len() > 10000 {
            return Err(err("KS_LIMIT", self.at, "Too many keys"));
        }
        let mut kept = 0;
        for (key, item) in items {
            if !keys.insert(key) {
                return Err(err("KS_DUPLICATE", span(item), text!("Duplicate map key")));
            }
            let kind = interface.and_then(|id| self.cx.program.rules[id].fields.get(key).cloned());
            // An extra key is evaluated as written, then left off the typed value.
            if interface.is_some() && kind.is_none() {
                self.expr(item)?;
                self.emit(Op::Pop);
                continue;
            }
            kept += 1;
            let k = self.key(key);
            self.emit(Op::String(k));
            if let Some(kind) = kind {
                let actual = self.expr_for(item, &kind)?;
                let from = self.body.ops.len();
                self.cast(&actual, &kind, Some(item))?;
                self.name_field(from, key);
            } else {
                let kind = ids.and_then(|id| self.cx.program.rules[id].fields.get(key).cloned());
                self.with_ids(item, kind.as_deref().unwrap_or("any"))?;
            }
        }
        // An untyped literal in a typed place is built whole, checked later.
        // One the compiler made has fields and no key spans, and stays as it is.
        let record = interface.or(held);
        if let Some(id) = record.filter(|_| items.len() == spans.len()) {
            for (key, from, default) in self.left_out(id, &keys, interface.is_some()) {
                let k = self.key(key);
                self.emit(Op::String(k));
                let kind = self.cx.program.rules[id].fields[key].clone();
                self.default_argument(from, &kind, default)?;
                keys.insert(key);
                kept += 1;
            }
        }
        if let Some(id) = interface {
            let rule = &self.cx.program.rules[id];
            if let Some(missing) = rule
                .fields
                .keys()
                .find(|k| !keys.contains(*k) && !rule.optional.contains(*k))
            {
                return Err(err(
                    "KS_FIELD",
                    self.at,
                    &format!("Missing required field {missing}"),
                ));
            }
        }
        // A struct or an error written out is checked here, so it is marked as one too.
        self.emit(match interface {
            Some(id) => Op::MapAs(kept, id as u32),
            None => Op::Map(kept as usize),
        });
        self.cx.nesting -= 1;
        Ok(())
    }
    /// `->set` and `->merge` on a model's row, and on a struct where the
    /// write is on its own line or assigned back: each name written in the call is a field,
    /// and each value is checked as the field's type before the method runs,
    /// so that a refused one changes nothing. With a computed name or a map
    /// from elsewhere, each name is checked when it runs. Elsewhere a struct
    /// that gains a field is a plain map.
    fn named_write(
        &mut self,
        call: &Expr,
        t: &str,
        base: &str,
        name: &str,
        args: &[Arg],
    ) -> Result<Option<String>> {
        let Some(id) = rule_id(t.trim_end_matches('?')).filter(|&id| {
            let rule = &self.cx.program.rules[id];
            rule.base == "map" && !rule.fields.is_empty()
        }) else {
            return Ok(None);
        };
        // A write on its own line, or assigned back, is kept as the struct,
        // which would drop a field that it does not have.
        let node = updates::node(call);
        let row = self.record_model(id);
        // A block of settings is read over by data that may hold more.
        #[cfg(feature = "host")]
        let row = row.filter(|&(module, _)| {
            let name = &self.cx.declarations[id].name;
            !settings::is_settings(self.cx.modules, module, name)
        });
        let row = row.is_some();
        let kept = row
            || self.dropped.contains_key(&node)
            || self.assigned_back.iter().any(|(at, _)| *at == node);
        if !kept || !matches!(name, "set" | "merge") || args.iter().any(|a| a.label.is_some()) {
            return Ok(None);
        }
        let entries = match (name, args) {
            ("set", [key, value]) => match &key.value.kind {
                E::Str(field) => Some(vec![(field.clone(), span(&key.value), &value.value)]),
                _ => None,
            },
            ("merge", [map]) => match &map.value.kind {
                E::Map(items, keys) if items.len() == keys.len() => Some(
                    items
                        .iter()
                        .zip(keys)
                        .map(|((field, value), &at)| (field.clone(), at, value))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            },
            _ => return Ok(None),
        };
        // A shape that the compiler made, as of `parallel`, has no name and
        // takes a new key: where the write is kept, it is not refused.
        let open = self.cx.program.rules[id].name.starts_with('{');
        let Some(entries) = entries else {
            let rule = &self.cx.program.rules[id];
            let fields: Vec<&str> = rule.fields.keys().map(|field| &**field).collect();
            let fields = fields.join("\n");
            let given = match args {
                [map] => self.expr(&map.value)?,
                [key, value] => {
                    let given = self.expr(&key.value)?;
                    if !open {
                        self.named_field(&fields);
                    }
                    self.expr(&value.value)?;
                    given
                }
                _ => return Ok(None),
            };
            if args.len() == 1 {
                self.cast(&given, base, Some(&args[0].value))?;
                if !open {
                    self.named_field(&fields);
                }
            }
            return self.struct_write(call, t, name, args.len(), open).map(Some);
        };
        let mut named = HashSet::new();
        for (field, at, value) in &entries {
            let rule = &self.cx.program.rules[id];
            let Some(mut kind) = rule.fields.get(field.as_str()).cloned() else {
                if open {
                    if !named.insert(field) {
                        return Err(err("KS_DUPLICATE", *at, "Duplicate map key"));
                    }
                    let key = self.key(field);
                    self.emit(Op::String(key));
                    self.expr(value)?;
                    continue;
                }
                let message = format!("{} has no field {field}", rule.name);
                return Err(err("KS_FIELD", *at, &message));
            };
            if rule.optional.contains(field.as_str()) && !kind.ends_with('?') {
                kind.push('?');
            }
            if !named.insert(field) {
                return Err(err("KS_DUPLICATE", *at, "Duplicate map key"));
            }
            self.private_key(t, field, true, *at)?;
            let key = self.key(field);
            self.emit(Op::String(key));
            let actual = self.expr_for(value, &kind)?;
            let before = self.body.ops.len();
            self.cast(&actual, &kind, Some(value))?;
            // A `try` or a `catch` around the write takes it, as it takes the
            // check of the whole value.
            if self.body.ops.len() > before {
                let at = self.body.ops.len() - 1;
                if self.catching || self.in_try() {
                    self.catchable(at, &kind);
                } else {
                    self.self_checks.push(at);
                }
            }
        }
        if name == "merge" {
            self.emit(Op::Map(entries.len()));
        }
        self.struct_write(call, t, name, args.len(), open).map(Some)
    }
    /// The write. It gives a map, as it did, and the next write in a row is
    /// checked against the same struct. A kept write of a shape is checked
    /// here, as a copy of the shape that drops no key, and gives the shape.
    fn struct_write(
        &mut self,
        call: &Expr,
        t: &str,
        name: &str,
        arity: usize,
        open: bool,
    ) -> Result<String> {
        let method = self.key(name);
        self.emit(Op::Method(method as u32, arity as u32));
        self.written = Some((updates::node(call), t.to_owned()));
        let t = t.trim_end_matches('?');
        let Some(shape) = rule_id(t).filter(|_| open) else {
            return Ok("map".into());
        };
        let keeping = self.cx.keeping(shape);
        self.cast("any", &format!("#{keeping}"), None)?;
        Ok(t.into())
    }
    /// Refuse a computed name that is no field, before the write, so that a
    /// `catch` takes it and the value stays as it was.
    fn named_field(&mut self, fields: &str) {
        let key = self.key(&format!("]{fields}"));
        self.emit(Op::Boundary(key));
    }
    /// Notes each write of `x = x->set(..)->merge(..)`, where `x` is the
    /// binding or a field or item under it.
    fn note_assigned_back(&mut self, name: &str, path: &[Expr], value: &Expr, kind: &str) {
        let mut at = value;
        let mut writes = Vec::new();
        while let E::Method(inner, method, ..) = &at.kind
            && matches!(method.as_str(), "set" | "merge")
        {
            writes.push(updates::node(at));
            at = inner;
        }
        if updates::reads(at, name, path) {
            let writes = writes.into_iter().map(|node| (node, kind.to_owned()));
            self.assigned_back.extend(writes);
        }
    }
    // Naming a private field by a literal key is naming it. A `private set`
    // field is read by anyone.
    fn private_key(&self, kind: &str, name: &str, write: bool, at: Span) -> Result<()> {
        match self.cx.private_of(kind, name) {
            Some((module, set)) if module != self.module && (write || !set) => {
                Err(private_error(at))
            }
            _ => Ok(()),
        }
    }
    /// `(enum, payload record)` when `target.member` names a tagged variant.
    fn tagged_variant(
        &self,
        target: &Expr,
        member: &str,
        at: Span,
    ) -> Result<Option<(usize, usize)>> {
        if let E::Name(local) = &target.kind
            && self.scopes.iter().any(|scope| scope.contains_key(local))
        {
            return Ok(None);
        }
        let Some(id) = self.cx.tagged_type(self.module, target)? else {
            return Ok(None);
        };
        Ok(Some((id, self.cx.variant_record(id, member, at)?)))
    }
    /// Build a variant as a map holding its tag and checked payload.
    fn construct_variant(
        &mut self,
        enum_id: usize,
        record: usize,
        member: &str,
        args: &[Arg],
        at: &Expr,
    ) -> Result<String> {
        let payload = self.cx.payload(record).to_vec();
        let word = |text: &str| Expr {
            kind: E::Str(text.into()),
            start: at.start,
            end: at.end,
        };
        let mut fields = vec![("#tag".to_owned(), word(member))];
        for (i, arg) in args.iter().enumerate() {
            let name = match &arg.label {
                Some(label) => label.clone(),
                None => payload.get(i).map(|(n, _)| n.clone()).ok_or_else(|| {
                    err(
                        "KS_ARGUMENT",
                        (arg.start, arg.end),
                        text!("Too many payload values"),
                    )
                })?,
            };
            if !payload.iter().any(|(n, _)| *n == name) {
                return Err(err(
                    "KS_ARGUMENT",
                    (arg.start, arg.end),
                    text!("Unknown payload field"),
                ));
            }
            if fields.iter().any(|(n, _)| *n == name) {
                return Err(err(
                    "KS_DUPLICATE",
                    (arg.start, arg.end),
                    text!("Duplicate argument"),
                ));
            }
            fields.push((name, arg.value.clone()));
        }
        if payload
            .iter()
            .any(|(n, _)| !fields.iter().any(|(f, _)| f == n))
        {
            return Err(err(
                "KS_ARGUMENT",
                span(at),
                text!("Give every payload field of this variant"),
            ));
        }
        let map = Expr {
            kind: E::Map(fields, vec![]),
            start: at.start,
            end: at.end,
        };
        self.expr_for(&map, &format!("#{record}"))?;
        // Construction is what makes a variant: this check marks its result.
        let pc = self.emit(Op::Refine(record, false, false));
        self.spans[pc] = span(at);
        Ok(format!("#{enum_id}"))
    }
    /// `Enum.decode(x)`: the one way untyped data becomes a variant. It reads
    /// the wire shape `toJson` writes, and a failure is a catchable `Type`.
    fn decode_variant(&mut self, id: usize, args: &[Arg], call: &Expr) -> Result<String> {
        let [arg] = args else {
            return Err(err(
                "KS_ARGUMENT",
                span(call),
                text!("decode takes the one value to read"),
            ));
        };
        if arg.label.is_some() {
            return Err(err(
                "KS_ARGUMENT",
                (arg.start, arg.end),
                text!("decode takes the value without a name"),
            ));
        }
        self.expr(&arg.value)?;
        self.cx.decodable(&format!("#{id}"), span(call))?;
        let key = self.key(&format!("%#{id}"));
        let pc = self.emit(Op::Boundary(key));
        self.spans[pc] = span(call);
        Ok(format!("#{id}"))
    }
    /// `T.fromForm(fields)`: a struct read from the text of a form, by the
    /// rules of a typed handler. A failure is a catchable `Type`.
    fn form_call(&mut self, id: usize, args: &[Arg], call: &Expr) -> Result<String> {
        let [arg] = args else {
            return Err(err(
                "KS_ARGUMENT",
                span(call),
                text!("fromForm takes the fields of a form"),
            ));
        };
        if arg.label.is_some() {
            return Err(err(
                "KS_ARGUMENT",
                (arg.start, arg.end),
                text!("fromForm takes the fields without a name"),
            ));
        }
        let kind = self.expr(&arg.value)?;
        if is_hidden(&kind) {
            return Err(err(
                "KS_HIDDEN",
                span(&arg.value),
                text!("A form's fields are not a hidden value"),
            ));
        }
        if !matches!(kind.trim_end_matches('?'), "map" | "any") {
            return Err(err(
                "KS_TYPE",
                span(&arg.value),
                text!("fromForm reads a map of the sent fields"),
            ));
        }
        let ty = format!("#{id}");
        self.cx.decodable(&ty, span(call))?;
        let key = self.key(&format!("&{ty}"));
        let pc = self.emit(Op::Boundary(key));
        self.spans[pc] = span(call);
        Ok(ty)
    }
    /// Read a match arm's variant and the names it binds, in payload order.
    fn variant_pattern(&self, pattern: &Expr, enum_id: usize) -> Result<VariantPattern> {
        let (callee, args) = match &pattern.kind {
            E::Call(callee, args) => (&**callee, args.as_slice()),
            _ => (pattern, &[][..]),
        };
        let E::Property(target, member, false, _) = &callee.kind else {
            return Err(err(
                "KS_ENUM",
                span(pattern),
                text!("Expected a variant of the matched enum"),
            ));
        };
        let Some((id, record)) = self.tagged_variant(target, member, span(callee))? else {
            return Err(err(
                "KS_ENUM",
                span(pattern),
                text!("Expected a variant of the matched enum"),
            ));
        };
        if id != enum_id {
            return Err(err(
                "KS_TYPE",
                span(pattern),
                text!("Variant of another enum"),
            ));
        }
        let payload = self.cx.payload(record);
        if args.len() != payload.len() {
            return Err(err(
                "KS_ARGUMENT",
                span(pattern),
                text!("Name each payload field of this variant"),
            ));
        }
        let mut names = vec![];
        for (arg, (field, _)) in args.iter().zip(payload) {
            let E::Name(name) = &arg.value.kind else {
                return Err(err(
                    "KS_ARGUMENT",
                    (arg.start, arg.end),
                    text!("Expected a name to bind"),
                ));
            };
            if arg.label.is_some() {
                return Err(err(
                    "KS_ARGUMENT",
                    (arg.start, arg.end),
                    text!("Bind payload fields by position"),
                ));
            }
            names.push((name.clone(), field.clone()));
        }
        Ok((member.clone(), record, names))
    }
    /// The member of enum `enum_id` an arm names, if it names one.
    fn arm_member(&self, pattern: &Expr, enum_id: usize) -> Option<String> {
        match &pattern.kind {
            E::Property(_, member, false, _)
                if self.enum_member(pattern).ok().flatten() == Some(enum_id) =>
            {
                Some(member.clone())
            }
            E::Name(word)
                if self.cx.program.rules[enum_id]
                    .variants
                    .binary_search(word)
                    .is_ok()
                    && !self.bound_word(word) =>
            {
                Some(word.clone())
            }
            _ => None,
        }
    }
    /// A `match` over a value that no arm can name needs a final `any`.
    fn missing_wildcard(&self, e: &Expr) -> Value {
        let mut error = err(
            "KS_SYNTAX",
            (e.end.saturating_sub(1), e.end),
            text!("Add an `any` arm"),
        );
        error["expected"] = json!("any");
        error
    }
    /// Arms over a closed enum: none repeats an earlier one, and either every
    /// variant is named or a final `any` stands for the rest, including null.
    fn match_coverage(
        &self,
        enum_id: usize,
        nullable: bool,
        members: &[(Option<String>, Span)],
        cases: &[(Expr, Expr)],
        fallback: &Option<(Span, Box<Expr>)>,
        e: &Expr,
    ) -> Result<()> {
        let rule = &self.cx.program.rules[enum_id];
        let mut seen = maps::BTreeSet::new();
        for (member, at) in members {
            if let Some(member) = member
                && !seen.insert(member.as_str())
            {
                return Err(err(
                    "KS_UNREACHABLE",
                    *at,
                    text!("Arm repeats an earlier one"),
                ));
            }
        }
        let names: Vec<&String> = if matches!(rule.base, "tagged" | UNION) {
            rule.fields.keys().collect()
        } else {
            rule.variants.iter().collect()
        };
        let missing: Vec<&String> = names
            .into_iter()
            .filter(|name| !seen.contains(name.as_str()))
            .collect();
        match fallback {
            Some((at, _)) if missing.is_empty() && !nullable => Err(err(
                "KS_UNREACHABLE",
                *at,
                text!("Every variant is already named, so this arm never runs"),
            )),
            // A bare word names a variant, so `any` could mean either one.
            Some((at, _)) if at.1 - at.0 == 3 && missing.iter().any(|name| *name == "any") => {
                Err(err(
                    "KS_ENUM",
                    *at,
                    &format!("Write {}.any for the variant named any", rule.name),
                ))
            }
            Some(_) => Ok(()),
            None if missing.is_empty() && !nullable => Ok(()),
            None => {
                // Write the arms as the existing ones qualify the enum.
                let qualifier = cases
                    .iter()
                    .flat_map(|(pattern, _)| arms::patterns(pattern))
                    .find_map(|pattern| {
                        let callee = match &pattern.kind {
                            E::Call(callee, _) => callee,
                            _ => pattern,
                        };
                        match &callee.kind {
                            E::Property(target, _, false, _) => dotted(target),
                            _ => None,
                        }
                    })
                    .unwrap_or_else(|| rule.name.clone());
                let mut arms: Vec<String> = missing
                    .iter()
                    .map(|name| {
                        if rule.base == UNION {
                            let kind = &rule.fields[*name];
                            // An arm of `Post.Id | Video.Id` names the ID.
                            let id = self.cx.id_union(enum_id).then(|| self.cx.held_id(kind));
                            return match id.flatten() {
                                Some(id) => self.spelled_member(&format!("#{id}")),
                                None => self.spelled_member(kind),
                            };
                        }
                        let fields: Vec<String> = self
                            .cx
                            .variant_record(enum_id, name, span(e))
                            .ok()
                            .map(|record| {
                                self.cx
                                    .payload(record)
                                    .iter()
                                    .map(|(n, _)| n.clone())
                                    .collect()
                            })
                            .unwrap_or_default();
                        if fields.is_empty() {
                            format!("{qualifier}.{name}")
                        } else {
                            format!("{qualifier}.{name}({})", fields.join(", "))
                        }
                    })
                    .collect();
                if nullable {
                    arms.push("any".into());
                }
                let mut error = err(
                    "KS_MATCH",
                    (e.end.saturating_sub(1), e.end),
                    text!("Name every variant or add an `any` arm"),
                );
                let shown = missing.iter().map(|name| name.trim_start_matches('#'));
                error["missing"] = json!(shown.collect::<Vec<_>>());
                error["arms"] = json!(arms);
                Err(error)
            }
        }
    }
    fn enum_member(&self, e: &Expr) -> Result<Option<usize>> {
        if let E::Property(receiver, _, _, _) = &e.kind
            && let E::Name(local) = &receiver.kind
            && self.scopes.iter().any(|scope| scope.contains_key(local))
        {
            return Ok(None);
        }
        self.cx.enum_member(self.module, e)
    }
    /// `alias.name` of a constant that the imported file does not export.
    fn private_constant(&self, e: &Expr) -> bool {
        let E::Property(base, name, false, _) = &e.kind else {
            return false;
        };
        let E::Name(alias) = &base.kind else {
            return false;
        };
        let owner = self.cx.modules[self.module].imports.get(alias);
        owner.is_some_and(|&id| self.cx.private_constants.contains(&(id, name.as_str())))
            && !self.scopes.iter().any(|s| s.contains_key(alias))
    }
    fn inline_constant(&self, e: &Expr) -> Option<usize> {
        let entry = self
            .cx
            .exported_constant(self.module, e)
            .or_else(|| match &e.kind {
                E::Name(n) => self.builder_constant(n).or_else(|| {
                    self.cx.local_constants[self.module]
                        .get(n.as_str())?
                        .as_ref()
                        .copied()
                }),
                _ => None,
            })?;
        if let E::Name(name) = &e.kind
            && self.scopes.iter().any(|s| s.contains_key(name))
        {
            return None;
        }
        Some(entry)
    }
    /// Whether a function `name` asks for a `self` of the list type `kind`,
    /// and none takes a plain list. One that does keeps the call, as it did
    /// before the literal had a type: a library that adds a method for
    /// `list<int>` must not take over a call of the program's own.
    fn asks_for(&self, name: &str, kind: &str) -> bool {
        let imports = self.cx.modules[self.module].imports.values().copied();
        let mut asked = false;
        for owner in std::iter::once(self.module).chain(imports) {
            let id = self.cx.names[owner].get(name);
            let Some(function) = id.map(|&id| self.cx.functions[id - 1].1) else {
                continue;
            };
            let reached = owner == self.module || function.export;
            let Some(first) = function.params.first() else {
                continue;
            };
            if !reached || first.name != "self" {
                continue;
            }
            if first.ty == "any[]" || accepts_receiver(&first.ty, "list") {
                return false;
            }
            asked |= first.ty == kind;
        }
        asked
    }

    /// The type of `value`, where it is a written list of one type of item or
    /// a `let` or `const` that holds one.
    fn typed_literal(&mut self, value: &Expr, kind: String) -> String {
        match self.listed.take() {
            Some(listed) if matches!(value.kind, E::List(_) | E::Name(_)) => listed,
            _ => kind,
        }
    }
    fn emit_constant(&mut self, index: usize) -> String {
        if let Val::Native(crate::domain::Domain::Regex(re)) = &self.cx.constant_values[index].value
        {
            // Never another pattern, so its groups are known.
            let re = re.clone();
            let text = self.key(&re.text());
            self.emit(Op::Literal(text));
            return format!("#{}", self.cx.pattern_rule(&re));
        }
        // Intern large strings only on first use. Unreferenced constants
        // do not contribute any strings or instructions to the program.
        let op = if let Some(op) = self.cx.constant_values[index].op {
            op
        } else {
            let op = match self.cx.constant_values[index].value.clone() {
                Val::Int(n) => Op::Int(n),
                Val::Float(n) => Op::Float(n),
                Val::Bool(b) => Op::Bool(b),
                Val::Str(s) => Op::String(self.key(&s)),
                // A duration, money or a handle is read from its own text.
                _ => {
                    let written = self.cx.constant_values[index].written.clone();
                    Op::Literal(self.key(&written.expect("checked scalar constant")))
                }
            };
            self.cx.constant_values[index].op = Some(op);
            op
        };
        self.emit(op);
        let kind = self.cx.constant_values[index].kind.clone();
        if text_native(&kind) {
            let index = self.key(&kind);
            self.emit(Op::Cast(index));
        }
        kind
    }
    fn constant(&self, e: &Expr) -> bool {
        if self.inline_constant(e).is_some() || self.hoisted(e).is_some() {
            return true;
        }
        match &e.kind {
            E::Unary(_, v) => self.constant(v),
            E::Binary(a, _, b) => self.constant(a) && self.constant(b),
            E::List(items) | E::Interpolate(items) => items.iter().all(|e| self.constant(e)),
            E::Map(items, _) => items.iter().all(|(_, v)| self.constant(v)),
            E::Property(..) => !matches!(self.enum_member(e), Ok(None)),
            _ => literal(e, self.blocks()).is_some(),
        }
    }
    // A declared record or class field named `length` is read as a key,
    // since `.length` on a map value is its entry count.
    /// Whether `name` is an optional field of the interface `kind`.
    fn optional_field(&self, kind: &str, name: &str) -> bool {
        rule_id(kind).is_some_and(|id| self.cx.program.rules[id].optional.contains(name))
    }

    fn declared_length(&self, name: &str, kind: &str) -> bool {
        name == "length"
            && rule_id(kind).is_some_and(|id| {
                let rule = &self.cx.program.rules[id];
                rule.base == "map" && rule.fields.contains_key("length")
                    || rule.base == UNION && self.cx.shared_field(id, "length").is_some()
            })
    }

    fn expr(&mut self, e: &Expr) -> Result<String> {
        let saved = self.at;
        self.at = span(e);
        self.model = None;
        // Nothing of an earlier call says what this one gives.
        self.result_model = None;
        self.query_result = None;
        let mut t = self.expression(e)?;
        if !self.facts.is_empty() && matches!(e.kind, E::Name(_) | E::Property(..)) {
            t = self.narrowed(self.path(e), t);
        }
        if !self.dropped.is_empty() {
            self.settle(e, &t)?;
        }
        let step = self.query_result.take();
        let step = step.filter(|(at, _)| *at == span(e)).map(|(_, m)| m);
        self.model = match &e.kind {
            E::Name(_) => self.model,
            E::Method(..) => step.or(self.result_model.take()),
            E::Call(callee, args) => {
                step.or_else(|| args.is_empty().then(|| self.call_model(callee)).flatten())
            }
            _ => None,
        };
        #[cfg(feature = "lsp")]
        if let Some(types) = &mut self.expression_types
            && types.values.len() < 8192
        {
            // A list of a declared type is shown by the type's name too.
            let item = t.trim_end_matches("[]");
            let lists = &t[item.len()..];
            let name = match rule_id(item) {
                Some(id) => match self.cx.declarations[id].name.as_str() {
                    "" => self.cx.program.rules[id].name.as_str(),
                    name => name,
                },
                None => item,
            };
            if name.len() <= 256 {
                let name = format!("{name}{lists}");
                let nullable = t.ends_with('?') && !name.ends_with('?');
                types.values.insert(
                    span(e),
                    format!("{name}{}", if nullable { "?" } else { "" }),
                );
            }
        }
        self.at = saved;
        Ok(t)
    }
    fn expression(&mut self, e: &Expr) -> Result<String> {
        self.cx.nesting += 1;
        let built = self.build(e);
        self.cx.nesting -= 1;
        built
    }
    fn build(&mut self, e: &Expr) -> Result<String> {
        if let Some(constant) = self.hoisted(e) {
            return Ok(self.read_constant(constant));
        }
        if let Some(entry) = self.inline_constant(e) {
            return Ok(self.emit_constant(entry));
        }
        if self.private_constant(e) {
            return Err(err(
                "KS_PRIVATE",
                span(e),
                text!("Constant is private to its module"),
            ));
        }
        #[cfg(feature = "host")]
        if let Some(at) = self.settings_block(e) {
            return Ok(self.settings_values(at));
        }
        if let Some(text) = patterns::pattern_text(e) {
            return self.pattern(text);
        }
        if let E::Route(path, _) = &e.kind {
            // `(t, /,/)` reads as the route `/` and more.
            let message = match path.as_str() {
                "/" => {
                    text!("Write \\, for the comma in this pattern, or name the pattern with let")
                }
                _ => text!("A /path literal is only the path of a route"),
            };
            return Err(err("KS_SYNTAX", span(e), message));
        }
        if let E::Fence {
            label,
            start,
            from,
            body,
            indent,
            shape,
        } = &e.kind
        {
            if let Some(shape) = shape {
                return self.typed_block(e, (body, *from), shape);
            }
            let key = self.key(&crate::syntax::block_text(body, indent));
            self.emit(Op::String(key));
            let Some(&owner) = self.blocks().get(label.as_str()) else {
                return Ok("string".into());
            };
            let at = (*start, *start + label.len());
            let id = self.cx.names[owner]["docblock"];
            self.check_access(owner, id, at)?;
            let result = block_result(self.cx.functions[id - 1].1).ok_or_else(|| {
                err(
                    "KS_SIGNATURE",
                    at,
                    text!(
                        "Expected export fn docblock(source: string) with an explicit result type"
                    ),
                )
            })?;
            let layout = self.layout(vec![0]);
            self.emit(Op::Call(id as u32, layout as u32));
            return Ok(self.cx.resolve(owner, result));
        }
        if let Some(lit) = literal(e, self.blocks()) {
            let val = lit.map_err(|code| err(&code, self.at, "Invalid literal"))?;
            let op = match &e.kind {
                E::Null => Op::Null,
                E::Bool(b) => Op::Bool(*b),
                E::Int(n) => Op::Int(*n),
                E::Float(n) => Op::Float(*n),
                E::Str(s) => Op::String(self.key(s)),
                E::Handle(s) | E::Duration(s) | E::Money(s) => Op::Literal(self.key(s)),
                _ => unreachable!(),
            };
            self.emit(op);
            return Ok(val.ty().into());
        }
        let kind = match &e.kind {
            E::Match(input, cases, fallback) => {
                let here = updates::node(e);
                let placed = self.place.take().filter(|p| p.0 == here).map(|p| p.1);
                let mut after = None;
                let mut subject = self.expr(input)?;
                // An untyped subject matched against variants is checked as
                // that enum once, before any arm reads its payload.
                if subject == "any"
                    && let Some((pattern, _)) = cases.first()
                    && let Some(pattern) = arms::patterns(pattern).first()
                {
                    let callee = match &pattern.kind {
                        E::Call(callee, _) => callee,
                        _ => pattern,
                    };
                    if let E::Property(target, member, false, _) = &callee.kind
                        && let Some((id, _)) = self.tagged_variant(target, member, span(callee))?
                    {
                        self.emit(Op::Refine(id, false, false));
                        subject = format!("#{id}");
                    }
                }
                let slot = self.slot()?;
                self.emit(Op::Store(slot));
                if let Some(id) =
                    rule_id(&subject).filter(|&id| self.cx.program.rules[id].base == UNION)
                {
                    return self.union_match(id, &subject, slot, e, placed);
                }
                let equal = self.key("==");
                if let Some(enum_id) =
                    rule_id(&subject).filter(|&id| self.cx.program.rules[id].base == "tagged")
                {
                    let tag = self.key("#tag");
                    let (mut done, mut kinds) = (vec![], vec![]);
                    let nullable = subject.ends_with('?');
                    let unequal = self.key("!=");
                    let mut members = vec![];
                    for (pattern, _) in cases {
                        for one in arms::patterns(pattern) {
                            let (member, _, names) = self.variant_pattern(one, enum_id)?;
                            if matches!(pattern.kind, E::Either(_))
                                && names.iter().any(|(name, _)| name != "_")
                            {
                                return Err(err(
                                    "KS_ARGUMENT",
                                    span(one),
                                    text!("An arm with several patterns binds no payload. Write _"),
                                ));
                            }
                            members.push((Some(member), span(one)));
                        }
                    }
                    self.match_coverage(enum_id, nullable, &members, cases, fallback, e)?;
                    for (i, (pattern, expr)) in cases.iter().enumerate() {
                        let one = arms::patterns(pattern);
                        let (_, record, names) = self.variant_pattern(&one[0], enum_id)?;
                        // Covered variants leave the last arm nothing to test.
                        let last = fallback.is_none() && i + 1 == cases.len();
                        // A null subject selects no variant.
                        let absent = (nullable && !last).then(|| {
                            self.emit(Op::Load(slot));
                            self.emit(Op::Null);
                            self.emit(Op::Binary(unequal));
                            self.emit(Op::BranchFalse(0))
                        });
                        let mut next = None;
                        if !last {
                            let mut matched = vec![];
                            for (i, one) in one.iter().enumerate() {
                                if i > 0 {
                                    matched.push(self.emit(Op::KeepTrue(0)));
                                }
                                let (member, ..) = self.variant_pattern(one, enum_id)?;
                                self.emit(Op::Load(slot));
                                self.emit(Op::String(tag));
                                self.emit(Op::Index);
                                let member = self.key(&member);
                                self.emit(Op::String(member));
                                self.emit(Op::Binary(equal));
                            }
                            for jump in matched {
                                self.patch(jump);
                            }
                            next = Some(self.emit(Op::BranchFalse(0)));
                        }
                        let start = self.live;
                        self.scopes.push(HashMap::new());
                        for (name, field) in names {
                            if name == "_" {
                                continue;
                            }
                            // Hide an outer `any`, which this arm would
                            // otherwise read in place of the skipped field.
                            if name == "any" {
                                self.skip_any()?;
                                continue;
                            }
                            self.emit(Op::Load(slot));
                            let key = self.key(&field);
                            self.emit(Op::String(key));
                            self.emit(Op::Index);
                            let kind = self.cx.program.rules[record].fields[&field].clone();
                            let local = self.declare(&name, kind, false)?;
                            self.emit(Op::Store(local));
                        }
                        kinds.extend(self.arm_value(expr, placed, &mut after)?);
                        self.pop_scope();
                        self.clear_from(start);
                        self.live = start;
                        if let Some(next) = next {
                            done.push(self.emit(Op::Jump(0)));
                            self.patch(next);
                        }
                        if let Some(absent) = absent {
                            self.patch(absent);
                        }
                    }
                    if let Some((_, fallback)) = fallback {
                        kinds.extend(self.arm_value(fallback, placed, &mut after)?);
                    }
                    for i in done {
                        self.patch(i)
                    }
                    self.clear_from(slot);
                    self.live = slot;
                    self.facts = after.unwrap_or_default();
                    return Ok(arms::joined(kinds));
                }
                let mut done = vec![];
                let mut last_open = false;
                match rule_id(&subject).filter(|&id| !self.cx.program.rules[id].variants.is_empty())
                {
                    Some(enum_id) => {
                        let members: Vec<_> = cases
                            .iter()
                            .flat_map(|(pattern, _)| arms::patterns(pattern))
                            .map(|pattern| (self.arm_member(pattern, enum_id), span(pattern)))
                            .collect();
                        self.match_coverage(
                            enum_id,
                            subject.ends_with('?'),
                            &members,
                            cases,
                            fallback,
                            e,
                        )?;
                        last_open = fallback.is_none();
                    }
                    None => {
                        if fallback.is_none() {
                            return Err(self.missing_wildcard(e));
                        }
                        self.refuse_struct_arms(cases)?;
                        self.overlapping_arms(cases)?;
                    }
                }
                for (i, (pattern, expr)) in cases.iter().enumerate() {
                    if last_open && i + 1 == cases.len() {
                        self.arm_value(expr, placed, &mut after)?;
                        continue;
                    }
                    self.arm_test(pattern, slot, &subject)?;
                    let next = self.emit(Op::BranchFalse(0));
                    self.arm_value(expr, placed, &mut after)?;
                    done.push(self.emit(Op::Jump(0)));
                    self.patch(next);
                }
                if let Some((_, fallback)) = fallback {
                    self.arm_value(fallback, placed, &mut after)?;
                }
                for i in done {
                    self.patch(i)
                }
                self.clear_from(slot);
                self.live = slot;
                self.facts = after.unwrap_or_default();
                "any"
            }
            E::Throw(value) => {
                if let Some(value) = value {
                    if !self.throw_declared(value)? {
                        self.expr(value)?;
                    }
                } else {
                    let slot = *self.caught.last().ok_or_else(|| {
                        err("KS_THROW", self.at, text!("Bare throw requires a catch"))
                    })?;
                    self.emit(Op::Load(slot));
                }
                self.emit(Op::Raise);
                "any"
            }
            E::Catch(input, kind, fallback) => {
                return self.recover(input, kind.as_deref(), fallback, None, false, false);
            }
            E::Name(name) => {
                let b = match self.find(name) {
                    Ok(b) => b,
                    Err(skipped) if self.skipped(name) => return Err(skipped),
                    // A declared function's name is a function value.
                    Err(unknown) => {
                        // A script-level model is unreachable from a function.
                        // Call its private factory, which builds the same value.
                        if self.model_factory(name) {
                            return self.expr(&Expr {
                                kind: E::Call(Box::new(e.clone()), vec![]),
                                start: e.start,
                                end: e.end,
                            });
                        }
                        return self.function_expression(e)?.ok_or(unknown);
                    }
                };
                if b.kind == "#lambda" {
                    let lambda = self.local_lambda(b.slot)?.clone();
                    return self.closure(&lambda);
                }
                self.emit(Op::Load(b.slot));
                self.listed = b.listed;
                self.model = b.model;
                if b.model.is_some() {
                    self.leaned.push(b.slot);
                }
                return Ok(b.kind);
            }
            E::List(items) | E::Interpolate(items) => {
                if items.len() > 10000 {
                    return Err(err("KS_LIMIT", self.at, "Too many items"));
                }
                // A nonempty list of money is money[], so ->total() applies.
                let mut money = !items.is_empty();
                // The type of every item, when a list has one.
                let mut one: Option<String> = None;
                let mut mixed = false;
                for item in items {
                    let t = self.expr(item)?;
                    if matches!(e.kind, E::Interpolate(_)) && is_hidden(&t) {
                        return Err(hidden_error(span(item)));
                    }
                    if matches!(e.kind, E::Interpolate(_)) && is_bytes(&self.cx.underlying(&t)) {
                        return Err(bytes_error(span(item)));
                    }
                    money &= self.cx.underlying(&t) == "money";
                    let t = self.typed_literal(item, t);
                    mixed |= one.as_ref().is_some_and(|one| *one != t);
                    one = Some(t);
                }
                if matches!(e.kind, E::List(_)) {
                    self.emit(Op::List(items.len()));
                    if money {
                        "money[]"
                    } else {
                        // Noted beside the type, which stays `list` so that the
                        // value goes wherever it did. Only the search for a
                        // method of your own reads it.
                        let one = one.filter(|one| !mixed && item_type(one));
                        self.listed = one.map(|one| format!("{one}[]"));
                        "list"
                    }
                } else {
                    self.emit(Op::Join(items.len()));
                    "string"
                }
            }
            E::Parallel(entries) => return self.parallel(entries),
            E::Spawn(_) => {
                let message = text!("spawn starts the value of a let, as in let t = spawn work()");
                return Err(err("KS_PARALLEL", span(e), message));
            }
            E::Await(name) => return self.awaited(name),
            E::Map(items, spans) => {
                self.untyped_map(items, spans, None, span(e))?;
                "map"
            }
            E::Unary(op, _) if op == "return" => {
                return Err(err(
                    "KS_RETURN",
                    span(e),
                    text!("Return in a recovery must end a let or var binding"),
                ));
            }
            E::Unary(op, a) => {
                let t = self.expr(a)?;
                if matches!(op.as_str(), "not" | "!") {
                    self.boolean(&t, a)?
                } else {
                    present(&t, span(a))?;
                }
                let k = self.key(op);
                self.emit(Op::Unary(k));
                return Ok(if matches!(op.as_str(), "not" | "!") {
                    "bool".into()
                } else {
                    self.cx.underlying(&t).into_owned()
                });
            }
            E::Binary(a, op, b) if matches!(op.as_str(), "and" | "or" | "&&" | "||" | "??") => {
                let mark = self.assigned.len();
                let l = self.expr(a)?;
                if op != "??" {
                    self.boolean(&l, a)?
                }
                let jump = self.emit(match op.as_str() {
                    "and" | "&&" => Op::KeepFalse(0),
                    "??" => Op::KeepValue(0),
                    _ => Op::KeepTrue(0),
                });
                let facts = match op.as_str() {
                    "??" => Facts::new(),
                    "and" | "&&" => self.proves(a, true, mark),
                    _ => self.proves(a, false, mark),
                };
                // A literal default for a record must be a whole record.
                let record = (op == "??" && matches!(b.kind, E::Map(..))).then(|| non_null(&l));
                let r = self.assume(facts, |c| match record {
                    Some(record) => c.expr_for(b, &record),
                    None => c.expr(b),
                });
                let r = r?;
                if op != "??" {
                    self.boolean(&r, b)?;
                    self.emit(Op::AssertBool);
                }
                self.patch(jump);
                if op == "??" {
                    // A `throw` fallback leaves only the left value.
                    let never = matches!(b.kind, E::Throw(_));
                    return Ok(if l == "null" {
                        r
                    } else if never {
                        non_null(&l)
                    } else if r == "null" {
                        l
                    } else if non_null(&l) == non_null(&r) {
                        if self.covers_required(e) {
                            non_null(&r)
                        } else {
                            r
                        }
                    } else {
                        "any".into()
                    });
                }
                "bool"
            }
            E::Binary(a, op, b) => {
                if matches!(op.as_str(), "+" | "-" | "/")
                    && let Some((first, second)) = two_currencies(a, b)
                {
                    let done = match op.as_str() {
                        "-" => "subtracted",
                        "/" => "divided",
                        _ => "added",
                    };
                    let message =
                        format!("`{first}` and `{second}` cannot be {done}; convert one first");
                    return Err(err("KS_CURRENCY", span(e), &message));
                }
                let l = self.expr(a)?;
                if let Some(kind) = self.struct_operator(&l, op, a, b)? {
                    return Ok(kind);
                }
                if matches!(op.as_str(), "==" | "!=" | "===" | "!==") {
                    self.refuse_listed_member(b, &l)?;
                }
                let r = if l == "decimal" && written_decimal(b).is_some() {
                    let written = self.expr(b)?;
                    self.cast(&written, "decimal", Some(b))?;
                    "decimal".into()
                } else if matches!(op.as_str(), "==" | "!=" | "===" | "!==")
                    && let Some(t) = self.contextual(b, &l)
                {
                    t
                } else {
                    self.expr(b)?
                };
                self.always_fails(e)?;
                let (l, r) = match matches!(op.as_str(), "==" | "!=" | "===" | "!==") {
                    true => self.as_sets(l, r, span(e))?,
                    false => (l, r),
                };
                return self.binary(&l, op, &r);
            }
            E::Ternary(cond, a, b) => {
                let mark = self.assigned.len();
                self.condition(cond)?;
                let no = self.emit(Op::BranchFalse(0));
                let otherwise = self.proves(cond, false, mark);
                let l = self.assume(self.proves(cond, true, mark), |c| c.expr(a))?;
                let end = self.emit(Op::Jump(0));
                self.patch(no);
                let r = self.assume(otherwise, |c| c.expr(b))?;
                self.patch(end);
                if l == r {
                    return Ok(l);
                }
                let (l, r) = (self.cx.any_pattern(l), self.cx.any_pattern(r));
                return Ok(if l == r { l } else { "any".into() });
            }
            E::Index(v, key) => {
                let t = self.operand(v, true)?;
                if rule_id(&t).is_some_and(|id| self.cx.program.rules[id].base == UNION) {
                    return Err(err(
                        "KS_TYPE",
                        span(v),
                        text!("Read a shared field with a dot, or match the union first"),
                    ));
                }
                if let E::Str(name) = &key.kind {
                    self.private_key(&t, name, false, span(key))?;
                }
                self.operand(key, true)?;
                self.always_fails(e)?;
                self.emit(Op::Index);
                // `split` gives text, so an item is text too. An item of a list
                // of a contract keeps it, so its methods can be called.
                if let Some(kind) = self.cx.contract_list(&t) {
                    return Ok(kind);
                }
                let held = self.cx.underlying(&t);
                if let Some(item) = entry(&held) {
                    return Ok(self.item_kind(item));
                }
                // A map in a list keeps what it holds, as a contract does.
                if let Some(item) = held.strip_suffix("[]").filter(|item| entry(item).is_some()) {
                    return Ok(item.into());
                }
                if t == "string[]" { "string" } else { "any" }
            }
            E::Property(..) if self.call_key(e)? => "string",
            // `alias.Block` is the block's value, as `Block` is in its own file.
            E::Property(..) if self.imported_model(e) => {
                return self.expr(&Expr {
                    kind: E::Call(Box::new(e.clone()), vec![]),
                    start: e.start,
                    end: e.end,
                });
            }
            E::Property(v, name, optional, at) => {
                #[cfg(feature = "host")]
                if !*optional && let Some(op) = self.computer_fact(v, name, span(e))? {
                    let key = self.key(op);
                    self.emit(Op::Host(key));
                    return Ok("string".into());
                }
                let key = self.key(name);
                if !*optional && let Some((id, record)) = self.tagged_variant(v, name, span(e))? {
                    return self.construct_variant(id, record, name, &[], e);
                }
                if name == "schema"
                    && !*optional
                    && let Some(written) = self.schema(v, e)
                {
                    self.expr(&written)?;
                    return Ok("map".into());
                }
                if name == "groups"
                    && !*optional
                    && let Some(parts) = self.pattern_groups(v, e)
                {
                    let kind = self.expr(&parts)?;
                    return Ok(kind.trim_end_matches('?').to_owned());
                }
                if name == "values"
                    && !*optional
                    && !matches!(&v.kind, E::Name(local) if self.find(local).is_ok())
                    && let Some((id, members)) = self.cx.enum_members(self.module, v)?
                {
                    for member in &members {
                        let member = self.key(member);
                        self.emit(Op::String(member));
                    }
                    self.emit(Op::List(members.len()));
                    return Ok(format!("#{id}[]"));
                }
                if let Some(id) = self.enum_member(e)? {
                    self.emit(Op::String(key));
                    return Ok(format!("#{id}"));
                }
                // `lib.double` names an exported function, and `Card.ui` or
                // `lib.Card.ui` one that a block lifted.
                let named = match &v.kind {
                    E::Name(alias) => self.find(alias).is_err(),
                    _ => self.imported_variant(v, name).is_some(),
                };
                if named && let Some(kind) = self.function_expression(e)? {
                    return Ok(kind);
                }
                #[cfg(feature = "host")]
                let block = self.settings_block(v).is_some();
                #[cfg(not(feature = "host"))]
                let block = false;
                let t = if let E::Name(local) = &v.kind
                    && !block
                    && self.inline_constant(v).is_none()
                    && self.hoisted(v).is_none()
                    && (self.find(local).is_ok() || !self.model_factory(local))
                {
                    let field = self.at;
                    self.at = span(v);
                    let mut binding = self.find(local)?;
                    self.at = field;
                    binding.kind = self.narrowed(Some((binding.slot, String::new())), binding.kind);
                    if !*optional && self.declared_length(name, &binding.kind) {
                        self.emit(Op::Load(binding.slot));
                        self.emit(Op::String(key));
                        self.emit(Op::Index);
                    } else if self.optional_field(&binding.kind, name) {
                        self.emit(Op::Load(binding.slot));
                        self.emit(Op::OptionalField(key));
                    } else {
                        self.emit(Op::LocalField(binding.slot as u32, key as u32, *optional));
                    }
                    binding.kind
                } else {
                    let t = self.expr(v)?;
                    if !*optional && self.declared_length(name, &t) {
                        self.emit(Op::String(key));
                        self.emit(Op::Index);
                    } else if self.optional_field(&t, name) {
                        self.emit(Op::OptionalField(key));
                    } else {
                        self.emit(Op::Field(key, *optional));
                    }
                    t
                };
                if t.ends_with('?') && !optional {
                    return Err(err(
                        "KS_NULLABLE",
                        self.at,
                        text!("Use ?. when reading a nullable value"),
                    ));
                }
                if let Some(id) = rule_id(&t)
                    && self.cx.program.rules[id].base == UNION
                {
                    let mut kind = self.cx.shared_field(id, name).ok_or_else(|| {
                        err(
                            "KS_FIELD",
                            (*at, at + name.len()),
                            text!("Not every struct in this union has this field with one type. Match the union to read it"),
                        )
                    })?;
                    if *optional && t.ends_with('?') && !kind.ends_with('?') {
                        kind.push('?');
                    }
                    return Ok(kind);
                }
                if let Some(id) = rule_id(&t)
                    && self.cx.program.rules[id].base == "map"
                {
                    let rule = &self.cx.program.rules[id];
                    let mut kind = rule.fields.get(name).cloned().ok_or_else(|| {
                        if let Some(text) = self.cx.no_group(id, name) {
                            return err("KS_FIELD", (*at, at + name.len()), &text);
                        }
                        let own = |field: &&String| rule.private(field) != Some(true);
                        let fields = rule.fields.keys().filter(own);
                        literals::unknown_field((*at, at + name.len()), name, fields)
                    })?;
                    if *optional && t.ends_with('?') && !kind.ends_with('?') {
                        kind.push('?');
                    }
                    if let Some((module, false)) = self.cx.private_field(id, name) {
                        if module != self.module {
                            return Err(private_error((*at, at + name.len())));
                        }
                        let own = self.key("#own");
                        self.emit(Op::Method(own as u32, 0));
                    }
                    return Ok(kind);
                }
                let underlying = self.cx.underlying(&t);
                if name != "length"
                    && let Some(item) = entry(underlying.trim_end_matches('?'))
                {
                    let mut kind = self.item_kind(item);
                    if *optional && t.ends_with('?') && !kind.ends_with('?') {
                        kind.push('?');
                    }
                    return Ok(kind);
                }
                let base = receiver(&underlying);
                if base == "hidden" {
                    return Err(hidden_error(self.at));
                }
                if matches!(base, "any" | "map") || base == "null" && *optional {
                    "any"
                } else {
                    let (_, _, kind) = fields()
                        .find(|(recv, n, _)| *recv == base && n == name)
                        .ok_or_else(|| {
                            err(
                                "KS_FIELD",
                                (*at, at + name.len()),
                                text!("Unknown property"),
                            )
                        })?;
                    if *optional && t.ends_with('?') {
                        return Ok(format!("{kind}?"));
                    }
                    kind
                }
            }
            E::Safe(receiver, call) => return self.safe_call(receiver, call),
            E::Method(v, name, args, _) => {
                // `alias.Block->method()` acts on the exported block itself.
                let built = self.imported_block(v).then(|| Expr {
                    kind: E::Call(Box::new((**v).clone()), vec![]),
                    start: v.start,
                    end: v.end,
                });
                let v = built.as_ref().unwrap_or(v);
                if matches!(name.as_str(), "parseJson" | "toJson")
                    && let [arg] = args.as_slice()
                    && arg.label.is_none()
                    && let Some(mapping) = self.json_mapping(&arg.value)?
                {
                    return self.mapped_json(v, name, mapping, &arg.value, e);
                }
                if name == "toJson"
                    && let [flag] = args.as_slice()
                    && flag.label.as_deref() == Some("pretty")
                {
                    let t = self.expr(v)?;
                    present(&t, span(v))?;
                    let given = self.expr(&flag.value)?;
                    self.cast(&given, "bool", Some(&flag.value))?;
                    let k = self.key(name);
                    self.emit(Op::Method(k as u32, 1));
                    return Ok("string".into());
                }
                if name == "toJson"
                    && let [shape] | [shape, _] = args.as_slice()
                    && shape.label.is_none()
                    && let Some(target) = self.named_struct(&shape.value)
                {
                    return self.derived_json(v, target, args, e);
                }
                // `x->withHidden()->toJson()` is the one way to ask for hidden
                // values in JSON, for that output only.
                if name == "toJson"
                    && args.is_empty()
                    && let E::Method(inner, with, fields, _) = &v.kind
                    && with == "withHidden"
                {
                    return self.with_hidden(inner, fields);
                }
                if let Some(kind) = self.held_call(e)? {
                    return Ok(kind);
                }
                if name == "where"
                    && let Some(kind) = self.origin_of(v, args)
                {
                    return Ok(kind);
                }
                let mark = self.call_mark(e, name);
                let mut t = self.expr(v)?;
                // A method of your own that asks for the type of the items is
                // found by it. Every other method takes the list as before.
                if t == "list" && !built_in("list", name) {
                    let listed = self.typed_literal(v, t.clone());
                    if self.asks_for(name, &listed) {
                        t = listed;
                    }
                }
                self.on_var = match &v.kind {
                    E::Name(name) if self.find(name).is_ok_and(|b| b.mutable) => Some(name.clone()),
                    _ => None,
                };
                // These three pass null through, and keep `?` in their result.
                if !matches!(name.as_str(), "reveal" | "hide" | "isHidden") {
                    present(&t, span(v))?;
                }
                self.call_receiver(e, &t);
                let model = self.model.take();
                if let Some(contract) = self.cx.contract(&t) {
                    return self.contract_call(contract, name, args);
                }
                let t = self.written_item(v, &t, name).unwrap_or(t);
                let mut base = self.cx.underlying(&t);
                // A tagged value is a map to write out and nothing else.
                if base == "tagged" && matches!(name.as_str(), "toJson") {
                    base = "map".into();
                }
                // So is a union, unless a member writes itself differently.
                if let Some(id) = rule_id(&t)
                    && name == "toJson"
                    && self.cx.program.rules[id].base == UNION
                {
                    self.cx.plain_json(id, self.at)?;
                    base = "map".into();
                }
                if let Some(kind) = self.set_method(e, &t, &base, name, args)? {
                    return Ok(kind);
                }
                if let Some(id) = rule_id(&t) {
                    if let Some((owner, signature, required)) = self.deferred_signature(&t, name)? {
                        self.check_access(owner, signature, self.at)?;
                        // `Resize->handle(item)` by the application that declares it.
                        #[cfg(feature = "host")]
                        if self.cx.application(self.module) {
                            self.receiver_model = model;
                        }
                        let result = self.bind_call(owner, signature, args, Some((&t, v)))?;
                        let call = self.body.ops.last_mut().unwrap();
                        let Op::Call(_, layout) = *call else {
                            unreachable!()
                        };
                        *call = Op::Invoke(signature as u32, layout, required);
                        // Keep the resolved owner for navigation even if two imports
                        // use the same interface and method spellings.
                        #[cfg(feature = "lsp")]
                        if let Some(types) = &mut self.expression_types
                            && types.deferred.len() < 8192
                        {
                            let alias = self.cx.modules[self.module]
                                .imports
                                .iter()
                                .find_map(|(alias, &id)| (id == owner).then_some(alias.as_str()))
                                .unwrap_or("");
                            let export = &self.cx.functions[signature - 1].1.name;
                            if alias.len() + export.len() <= 512 {
                                types
                                    .deferred
                                    .insert(span(e), (alias.into(), export.clone()));
                            }
                        }
                        return Ok(result);
                    }
                    // A type's own method wins over a built-in and over an
                    // imported function of the same name.
                    if let Some((owner, method)) = self.cx.method_of(self.module, id, name) {
                        // An imported method follows the visibility of its
                        // type, and still needs the callee's host delegations.
                        #[cfg(feature = "host")]
                        if owner != self.module {
                            self.cx.check_grants(self.module, owner, self.at)?;
                        }
                        // The editor goes from the call to the method.
                        #[cfg(feature = "lsp")]
                        if let Some(types) = &mut self.expression_types
                            && types.deferred.len() < 8192
                        {
                            let alias = self.cx.modules[self.module]
                                .imports
                                .iter()
                                .find_map(|(alias, &id)| (id == owner).then_some(alias.as_str()));
                            let export = &self.cx.functions[method - 1].1.name;
                            let alias = match alias {
                                _ if owner == self.module => Some(""),
                                found => found,
                            };
                            if let Some(alias) = alias.filter(|a| a.len() + export.len() <= 512) {
                                types
                                    .deferred
                                    .insert(span(e), (alias.into(), export.clone()));
                            }
                        }
                        self.direct = true;
                        return self.bind_call(owner, method, args, Some((&t, v)));
                    }
                }
                if self.plain_call != Some(updates::node(e)) {
                    let types = self.picks(v, &t, &base, name);
                    if !types.is_empty() {
                        return self.pick(e, &t, &types);
                    }
                }
                let module = &self.cx.modules[self.module];
                let candidates = module.imports.iter().filter_map(|(alias, &owner)| {
                    if !module.exposes(alias, name) {
                        return None;
                    }
                    let id = *self.cx.names[owner].get(name.as_str())?;
                    Some((alias.as_str(), owner, self.cx.functions[id - 1].1))
                });
                let rule = rule_id(&t)
                    .map(|id| self.cx.declarations[id])
                    .filter(|decl| !decl.name.is_empty());
                let mut found = extensions(self.cx.modules, &base, rule, candidates);
                // A function of this file is a method too, but comes last: a
                // type's own method, an import or a built-in keeps the name.
                if !found.contains_key(name.as_str())
                    && !built_in(&base, name)
                    && let Some(&id) = self.cx.names[self.module].get(name.as_str())
                {
                    let own = ("", self.module, self.cx.functions[id - 1].1);
                    found = extensions(self.cx.modules, &base, rule, [own].into_iter());
                }
                match found.get(name.as_str()) {
                    Some(Extension::Conflict(first, second)) => {
                        // A list-only import has no alias to show.
                        let shown = |alias: &str| {
                            if crate::syntax::is_hidden_alias(alias) {
                                format!("the list that names {name}")
                            } else {
                                alias.to_owned()
                            }
                        };
                        let (first, second) = (shown(first), shown(second));
                        return Err(err(
                            "KS_METHOD_AMBIGUOUS",
                            self.at,
                            &format!(
                                "Method {name} conflicts between {first} and {second}. Call one by its qualified or listed name"
                            ),
                        ));
                    }
                    Some(Extension::Export(_alias, owner, _)) => {
                        let owner = *owner;
                        let id = self.cx.names[owner][name.as_str()];
                        self.check_access(owner, id, self.at)?;
                        // The editor follows `->verb` to the library export,
                        // for navigation and query SQL on hover (F11).
                        #[cfg(feature = "lsp")]
                        if let Some(types) = &mut self.expression_types
                            && types.deferred.len() < 8192
                            && _alias.len() + name.len() <= 512
                        {
                            types
                                .deferred
                                .insert(span(e), ((*_alias).into(), name.clone()));
                        }
                        self.receiver_model = model;
                        let labelled = self.index_values(owner, id, args)?;
                        let args = labelled.as_deref().unwrap_or(args);
                        let result = self.bind_call(owner, id, args, Some((&t, v)))?;
                        self.result_model = model.filter(|_| self.keeps_model(owner, &result));
                        return Ok(result);
                    }
                    None => {}
                }
                // Written out, so it is a mistake in the source. From data
                // it fails when it runs: `Math` below 0, and `KS_ARGUMENT`
                // for what is no int.
                if name == "round"
                    && receiver(&base) == "float"
                    && let [places] = args.as_slice()
                    && let E::Unary(op, of) = &places.value.kind
                    && op == "-"
                    && matches!(of.kind, E::Int(n) if n != 0)
                {
                    return Err(err(
                        "KS_ARGUMENT",
                        self.at,
                        text!("A number has 0 decimal places or more"),
                    ));
                }
                if name == "round"
                    && receiver(&base) == "float"
                    && let [places] = args.as_slice()
                    && matches!(
                        places.value.kind,
                        E::Str(_) | E::Float(_) | E::Bool(_) | E::Null
                    )
                {
                    return Err(err(
                        "KS_ARGUMENT",
                        self.at,
                        text!("The places to round to are an int"),
                    ));
                }
                // Before the built-ins, which answer for a name they have.
                if receiver(&base) == "any" {
                    self.note_type_lost(name);
                }
                if let Some(mark) = mark
                    && let Some(kind) = self.builtin_update(e, &t, &mark)?
                {
                    return Ok(kind);
                }
                if name == "sum"
                    && args.is_empty()
                    && let Some(item) = self.summed(&base)
                {
                    return self.struct_sum(&t, &item, e);
                }
                if matches!(name.as_str(), "map" | "filter" | "count" | "sortBy")
                    && matches!(receiver(&base), "list" | "any")
                {
                    return self.callback_method(&t, name, args);
                }
                // A number has a `min` and a `max` of its own, which take a
                // number, so an unknown receiver is a list only with no key or
                // with a function.
                if matches!(name.as_str(), "max" | "min")
                    && matches!(receiver(&base), "list" | "any")
                {
                    if args.is_empty() {
                        return self.extreme(&t, name);
                    }
                    if receiver(&base) == "list" || self.is_check(&args[0].value)? {
                        return self.callback_method(&t, name, args);
                    }
                }
                if matches!(name.as_str(), "countOf" | "indexOf" | "split")
                    && matches!(receiver(&base), "list" | "any")
                    && let Some(kind) = self.checked_search(&t, name, args)?
                {
                    return Ok(kind);
                }
                if let Some(kind) = self.hidden_method(&base, name, args)? {
                    return Ok(kind);
                }
                if matches!(name.as_str(), "set" | "merge" | "remove") {
                    self.chosen_fields(&t, name, args)?;
                }
                let of = match self.written.take() {
                    Some((node, of)) if node == updates::node(v) => of,
                    // A write that is stored back into a declared item goes to
                    // that type, though the item itself reads as `any`.
                    _ if rule_id(t.trim_end_matches('?')).is_none() => self
                        .assigned_back
                        .iter()
                        .find(|(node, _)| *node == updates::node(e))
                        .map_or_else(|| t.clone(), |(_, kind)| kind.clone()),
                    _ => t.clone(),
                };
                if let Some(kind) = self.named_write(e, &of, &base, name, args)? {
                    return Ok(kind);
                }
                if matches!(name.as_str(), "get" | "set")
                    && let Some(key) = args.first()
                    && let E::Str(field) = &key.value.kind
                {
                    self.private_key(&t, field, name == "set", span(&key.value))?;
                }
                // `list->join()` writes text, which bytes never is.
                if name == "join" && base.ends_with("[]") && is_bytes(&base) {
                    return Err(bytes_error(span(v)));
                }
                // On its own line this stores a list of the same items.
                if matches!(name.as_str(), "push" | "prepend" | "insert" | "replaceAt")
                    && let Some(item) = item_rule(&base)
                    && self.dropped.contains_key(&updates::node(e))
                {
                    for a in args {
                        self.literal(&a.value, &format!("#{item}"), false)?;
                    }
                }
                if let Some(kind) = self.contract_item(&base, name, args)? {
                    return Ok(kind);
                }
                if let Some(kind) = self.map_method(&base, name, args)? {
                    return Ok(kind);
                }
                if self.beside_now(&base, name, args)? {
                    return Ok("bool".into());
                }
                self.unimported_method(&t, &base, name)?;
                // A call whose result is dropped is refused for that, which
                // for a security verb says more.
                if !self.dropped.contains_key(&updates::node(e)) {
                    self.untyped_library_method(&base, name)?;
                }
                let given = self.builtin_args(&base, name, args)?;
                let arity = given.count;
                if let Some(kind) = given.kind {
                    if !given.done {
                        let k = self.key(name);
                        self.emit(Op::Method(k as u32, arity as u32));
                    }
                    return Ok(kind);
                }
                let kind = if receiver(&base) == "any" {
                    "any"
                } else {
                    crate::domain::methods()
                        .find(|(recv, n, count, _)| {
                            accepts_receiver(recv, &base) && n == name && *count == arity
                        })
                        .ok_or_else(|| self.unknown_method(e, &t, &base))?
                        .3
                };
                let k = self.key(name);
                self.emit(Op::Method(k as u32, arity as u32));
                kind
            }
            E::Call(target, args) => {
                if let E::Property(v, member, false, _) = &target.kind
                    && member == "decode"
                    && !matches!(&v.kind, E::Name(local) if self.scopes.iter().any(|scope| scope.contains_key(local)))
                    && let Some(id) = self.cx.tagged_type(self.module, v)?
                {
                    return self.decode_variant(id, args, e);
                }
                if let E::Property(v, member, false, _) = &target.kind
                    && member == "fromForm"
                    && !root(v).is_some_and(|name| self.scopes.iter().any(|s| s.contains_key(name)))
                    && let Some(id) = self.cx.form_type(self.module, v)?
                    && self.record_model(id).is_none()
                {
                    return self.form_call(id, args, e);
                }
                if let Some(kind) = self.moment_call(target, args)? {
                    return Ok(kind);
                }
                return self.call(target, args);
            }
            E::Scope(alias, args, children) => return self.scoped_call(alias, args, children),
            E::Fn(_) => return Ok(self.function_expression(e)?.unwrap_or_default()),
            E::Markup(kind, alias, value) => return self.markup(kind, alias, value),
            _ => unreachable!(),
        };
        Ok(kind.into())
    }
    /// The methods that give a set back. The others are those of its list,
    /// and none of those that add to a list can change a set.
    fn set_method(
        &mut self,
        call: &Expr,
        t: &str,
        base: &str,
        name: &str,
        args: &[Arg],
    ) -> Result<Option<String>> {
        let Some(id) = rule_id(t.trim_end_matches('?')) else {
            return Ok(None);
        };
        let Some(item) = self.cx.set_item(id).map(str::to_owned) else {
            return Ok(None);
        };
        if matches!(name, "push" | "prepend" | "insert" | "replaceAt") {
            let message = text!("A set takes ->add(item)");
            return Err(err("KS_METHOD", self.at, message));
        }
        let (method, wanted) = match name {
            "add" => ("push", item.as_str()),
            "union" | "intersect" | "difference" => (name, base),
            _ => return Ok(None),
        };
        let [arg] = args else {
            return Err(err("KS_ARGUMENT", self.at, text!("Expected one argument")));
        };
        let given = self.expr(&arg.value)?;
        self.cast(&given, wanted, Some(&arg.value))?;
        let k = self.key(method);
        self.emit(Op::Method(k as u32, 1));
        let pc = self.emit(Op::Refine(id, false, false));
        self.spans[pc] = span(call);
        Ok(Some(format!("#{id}")))
    }
    fn check_access(&self, owner: usize, id: usize, at: Span) -> Result<()> {
        #[cfg(feature = "host")]
        self.check_steering(owner, id, at)?;
        self.reachable(owner, id, at)
    }
    /// The page functions of the component library belong to the code that the
    /// compiler writes, also when a package declares the component.
    #[cfg(feature = "host")]
    fn check_steering(&self, owner: usize, id: usize, at: Span) -> Result<()> {
        let modules = &self.cx.modules;
        let name = self.cx.functions[id - 1].1.name.as_str();
        if !modules[owner].opens(name, &modules[self.module]) {
            let message = "Only kscript/routes sends a live page and its script. Return the page from a route";
            return Err(err("KS_GRANT", at, message));
        }
        let open = ["block", "field", "member"];
        if !modules[owner].draws() || modules[self.module].steers() || open.contains(&name) {
            return Ok(());
        }
        let message = "Only the application and the pages that it draws may call this";
        Err(err("KS_GRANT", at, message))
    }
    fn reachable(&self, owner: usize, id: usize, at: Span) -> Result<()> {
        if self.cx.entry == Some(id) {
            return Err(err(
                "KS_ENTRY_CALL",
                at,
                text!("Remove this call. main() runs automatically."),
            ));
        }
        let f = self.cx.functions[id - 1].1;
        #[cfg(feature = "host")]
        self.cx.check_grants(self.module, owner, at)?;
        if owner != self.module && !f.export {
            return Err(err(
                "KS_PRIVATE",
                at,
                text!("Function is private to its module"),
            ));
        }
        #[cfg(feature = "host")]
        if owner != self.module
            && !self.cx.modules[self.module].is_local()
            && self.cx.application_only(owner, &f.name)
        {
            let message = "Only application code may call this";
            return Err(err("KS_GRANT", at, message));
        }
        // Unescaped markup is for application code. A package gets `Html`
        // from views and the library's escaping helpers only.
        if owner != self.module
            && f.name == "unsafeRaw"
            && !self.cx.modules[self.module].is_local()
            && self.cx.type_ids[owner]
                .get("Html")
                .is_some_and(|&t| self.cx.declarations[t].sealed)
        {
            return Err(err(
                "KS_GRANT",
                at,
                text!("Only application code may call unsafeRaw"),
            ));
        }
        Ok(())
    }
    fn call(&mut self, target: &Expr, args: &[Arg]) -> Result<String> {
        if let Some(kind) = self.next_call(target, args)? {
            return Ok(kind);
        }
        if let E::Property(v, member, false, _) = &target.kind
            && let Some((id, record)) = self.tagged_variant(v, member, span(target))?
        {
            return self.construct_variant(id, record, member, args, target);
        }
        if let E::Name(n) = &target.kind
            && let Some(b) = self.scopes.iter().rev().find_map(|scope| scope.get(n))
        {
            if b.kind == "#lambda" {
                return self.lambda_call(b.slot, args);
            }
            return self.value_call(target, args);
        }
        let lifted: String;
        // No source can write this alias.
        #[cfg(feature = "host")]
        let generated = matches!(&target.kind, E::Property(library, ..)
            if matches!(&library.kind, E::Name(alias) if alias.starts_with('@')));
        let (owner, name) = match &target.kind {
            // What it runs has the rights of the test and no listener, so the
            // package needs none.
            #[cfg(all(feature = "host", feature = "testing"))]
            E::Name(n)
                if n == crate::test_app::CALL
                    && self.module != 0
                    && self.cx.modules[self.module].asks_app() =>
            {
                if !crate::modules::is_test_source(&self.cx.modules[0].path) {
                    let message = "Only a test may ask the program of the project";
                    return Err(err("KS_TEST_ONLY", span(target), message));
                }
                let [request] = args else {
                    return Err(err("KS_ARGUMENT", span(target), "Invalid host operands"));
                };
                self.expr(&request.value)?;
                let key = self.key(n);
                self.emit(Op::Host(key));
                return Ok("map".into());
            }
            // Only the package that the program belongs to, by its name in the
            // manifest, and only when the application itself chose it. A copy
            // that a project points at gets the same, and no more: a window,
            // and functions that it was given.
            #[cfg(feature = "host")]
            E::Name(n)
                if matches!(n.as_str(), "hostOwn" | "hostOwnWait" | "hostGuard")
                    && self.cx.modules[self.module].program().is_some() =>
            {
                let program = self.cx.modules[self.module].program();
                let [arg] = args else {
                    return Err(err("KS_ARGUMENT", span(target), "Invalid host operands"));
                };
                if arg.label.is_some() {
                    return Err(err("KS_ARGUMENT", span(target), "Invalid host operands"));
                }
                if n == "hostGuard" {
                    let actual = self.expr_for(&arg.value, "function")?;
                    self.cast(&actual, "function", Some(&arg.value))?;
                } else {
                    let name = self.key(program.unwrap_or_default());
                    self.emit(Op::String(name));
                    self.expr(&arg.value)?;
                }
                let key = self.key(n);
                self.emit(Op::Host(key));
                return Ok("map".into());
            }
            #[cfg(feature = "host")]
            E::Name(n)
                if self.module != 0
                    && matches!(n.as_str(), "hostNote" | "hostSeal")
                    && self.cx.modules[self.module].draws() =>
            {
                let count = if n == "hostNote" { 2 } else { 3 };
                if args.len() != count || args.iter().any(|a| a.label.is_some()) {
                    return Err(err("KS_ARGUMENT", span(target), "Invalid host operands"));
                }
                for arg in args {
                    self.expr(&arg.value)?;
                }
                let key = self.key(n);
                self.emit(Op::Host(key));
                return Ok(if count == 2 { "any" } else { "string?" }.into());
            }
            #[cfg(feature = "host")]
            E::Name(n)
                if self.module != 0
                    && n.starts_with("host")
                    && (self.cx.modules[self.module].grants.any()
                        || self.cx.modules[self.module].host_adapter()
                        || self.cx.modules[self.module].free_host(n)) =>
            {
                // The root application's HTTP policy, fixed at compile time
                // so a standalone build carries what was reviewed. Only the
                // reviewed HTTP adapter can read it.
                if n == "hostPolicy"
                    && args.is_empty()
                    && self.cx.modules[self.module].http_adapter()
                {
                    let lines = crate::modules::policy_lines(&self.cx.modules[0])
                        .map_err(|why| err("KS_MANIFEST", span(target), why))?;
                    let key = self.key(&lines);
                    self.emit(Op::String(key));
                    return Ok("string".into());
                }
                if let Some(kind) = self.settings_host(n, args, target)? {
                    return Ok(kind);
                }
                // The address of the site is fixed at compile time too.
                if self.cx.modules[self.module].http_adapter() && args.is_empty() {
                    let local = crate::modules::site::local();
                    if n == "hostOrigin" {
                        let own = crate::modules::site::chosen(&self.cx.modules[0]);
                        let op = match own.or_else(|| local.then_some("")) {
                            Some(own) => Op::String(self.key(own)),
                            None => Op::Null,
                        };
                        self.emit(op);
                        return Ok("string?".into());
                    }
                    if n == "hostLocal" || n == "hostNear" && !local {
                        self.emit(Op::Bool(local));
                        return Ok("bool".into());
                    }
                }
                // The folders of the application itself are for the reviewed
                // kscript/io alone, which no package can call. The name of the
                // application is fixed here, so no script gives another one.
                if n == "hostApp"
                    && args.len() == 3
                    && args.iter().all(|a| a.label.is_none())
                    && self.cx.modules[self.module].files_adapter()
                {
                    let name = self.key(&crate::modules::app_name(&self.cx.modules[0]));
                    self.emit(Op::String(name));
                    for arg in args {
                        self.expr(&arg.value)?;
                    }
                    let key = self.key(n);
                    self.emit(Op::Host(key));
                    return Ok("any".into());
                }
                // Public files are for the reviewed HTTP adapter alone, so
                // there is no delegation name for them.
                let adapter = self.cx.modules[self.module].http_adapter();
                let (count, result) = match n.as_str() {
                    "hostFileInfo" if adapter => (1, "map?"),
                    "hostRoute" if adapter => (1, "bool"),
                    "hostDigest" if adapter => (1, "string"),
                    "hostSendFile" if adapter => (3, "bool"),
                    "hostSendRange" | "hostSendPublic" if adapter => (6, "bool"),
                    "hostNear" if adapter => (0, "bool"),
                    "hostReceiveRaw" if adapter => (1, "bytes?"),
                    "hostBodyAccept" if adapter => (2, "bool?"),
                    "hostBodyParts" if adapter => (1, "any"),
                    "hostBodyBytes" if adapter => (3, "bytes"),
                    "hostBodySave" if adapter => (2, "bool"),
                    // With the request as a map, who asks goes into it.
                    "hostPeer" if adapter => (1, if args.is_empty() { "map?" } else { "map" }),
                    "hostTell" | "hostCookie" if adapter => (2, "bool"),
                    "hostErrorPage" if adapter => (1, "bool"),
                    "hostCookies" if adapter => (0, "string"),
                    "hostRead" | "hostReceive" => (1, "string"),
                    "hostReadBytes" => (3, "bytes"),
                    "hostReceiveBytes" => (1, "string?"),
                    "hostByteLength" => (1, "int"),
                    "hostInRequest" => (0, "bool"),
                    "hostClock" => (0, "int"),
                    "hostSleep" => (1, "bool"),
                    "hostRunning" => (2, "bool"),
                    "hostRandom" => (1, "string"),
                    "hostSetClock" if self.cx.modules[self.module].sets_clock() => (1, "bool"),
                    "hostTestSteps" | "hostTestMark" if self.cx.modules[self.module].tests() => {
                        (0, "int")
                    }
                    "hostTestPrinted" if self.cx.modules[self.module].tests() => (1, "string"),
                    "hostTestBudget" if self.cx.modules[self.module].tests() => (1, "int"),
                    "hostTestRelease" if self.cx.modules[self.module].tests() => (1, "bool"),
                    "hostTestRun" if self.cx.modules[self.module].tests() => (3, "map"),
                    "hostTestReplace" if self.cx.modules[self.module].tests() => (2, "bool"),
                    "hostTestCalls" if self.cx.modules[self.module].tests() => (1, "any"),
                    "hostTestListen" if self.cx.modules[self.module].tests() => (2, "any"),
                    "hostTestHeard" if self.cx.modules[self.module].tests() => (0, "any"),
                    "hostTestServer" if self.cx.modules[self.module].tests() => (1, "any"),
                    "hostTestSocket" if self.cx.modules[self.module].tests() => (1, "any"),
                    "hostTestCheck" if self.cx.modules[self.module].tests() => (1, "any"),
                    "hostTestBuild" if self.cx.modules[self.module].tests() => (1, "map"),
                    "hostTestExec" | "hostTestCli" if self.cx.modules[self.module].tests() => {
                        (3, "map")
                    }
                    "hostTestFake" if self.cx.modules[self.module].calls_web() => (1, "bool"),
                    "hostTestSent" if self.cx.modules[self.module].calls_web() => (0, "any"),
                    "hostEnv" => (1, "string?"),
                    "hostExchange" => (2, "string"),
                    "hostRedisRead" => (1, "string"),
                    "hostService" | "hostServiceRead" => (1, "map"),
                    "hostServiceBytes" => (2, "map"),
                    "hostServiceSave" | "hostServiceReplace" => (3, "map"),
                    "hostProcess" => (3, "map"),
                    "hostWrite" => (2, "bool"),
                    "hostStat" => (1, "map?"),
                    "hostCreated" => (1, "int?"),
                    "hostList" => (2, "map"),
                    "hostReadOrNull" => (2, "any"),
                    "hostReadLines" => (4, "map?"),
                    "hostCreateFolder" => (1, "bool"),
                    "hostCopy" | "hostReplace" | "hostAppend" | "hostMove" | "hostDelete" => {
                        (2, "bool")
                    }
                    "hostAsk" | "hostAskKey" => (1, "string?"),
                    "hostAskHidden" => (1, "hidden string?"),
                    "hostTerminal" => (0, "map"),
                    "hostPrintError" => (1, "bool"),
                    "hostLog" => (4, "null"),
                    "hostLogs" => (1, "bool"),
                    // Only a test may call what calls it: see `check_test_values`.
                    "hostLogged" => (0, "list"),
                    "hostSend" => (2, "bool"),
                    "hostSocket" => (1, "map"),
                    _ => return Err(err("KS_CALL", span(target), "Unknown host interface")),
                };
                let grants = &self.cx.modules[self.module].grants;
                // A reviewed adapter has no record of its own delegations.
                // The environment always needs an explicit one.
                let explicit = n == "hostEnv";
                let free = self.cx.modules[self.module].free_host(n);
                // What it does with a file is for the caller: see `RIGHTS`.
                let files = adapter
                    && matches!(
                        n.as_str(),
                        "hostFileInfo"
                            | "hostSendFile"
                            | "hostSendRange"
                            | "hostSendPublic"
                            | "hostStat"
                            | "hostCreated"
                            | "hostNear"
                            | "hostReceiveRaw"
                            | "hostBodyAccept"
                            | "hostBodyParts"
                            | "hostBodyBytes"
                            | "hostBodySave"
                            | "hostPeer"
                            | "hostTell"
                            | "hostErrorPage"
                            | "hostRoute"
                            | "hostDigest"
                            | "hostCookie"
                            | "hostCookies"
                    );
                if !files && !free && (explicit || grants.any()) && !grants.allows(n) {
                    let mut refusal = err(
                        "KS_GRANT",
                        span(target),
                        "Application did not delegate this host operation",
                    );
                    let short = grants.short(n);
                    if !short.is_empty() {
                        let module = &self.cx.modules[self.module];
                        module.wants(&mut refusal, short, &[]);
                    }
                    return Err(refusal);
                }
                // A process may also take its time limit, as a duration, and
                // how it runs. A reply may take its body, which can be bytes.
                let optional = match n.as_str() {
                    "hostProcess" => 2,
                    "hostSend" | "hostPeer" => 1,
                    _ => 0,
                };
                // How it runs can hand on variables that the application has,
                // so only the reviewed adapter of the application says it.
                let how = n == "hostProcess" && args.len() == 3 && grants.any();
                if !(count - optional..=count).contains(&args.len())
                    || how
                    || args.iter().any(|a| a.label.is_some())
                {
                    return Err(err("KS_ARGUMENT", span(target), "Invalid host operands"));
                }
                if n == "hostEnv" {
                    // Only a literal name can be checked against the delegation.
                    let E::Str(name) = &args[0].value.kind else {
                        return Err(err(
                            "KS_ARGUMENT",
                            span(target),
                            "hostEnv takes a literal variable name",
                        ));
                    };
                    if !grants.reads_env(name) {
                        let mut refusal = err(
                            "KS_GRANT",
                            span(target),
                            "Application did not delegate this environment variable",
                        );
                        let module = &self.cx.modules[self.module];
                        module.wants(&mut refusal, vec![format!("env:{name}")], &[]);
                        return Err(refusal);
                    }
                }
                if n == "hostEnv"
                    && let E::Str(name) = &args[0].value.kind
                    && let Some(value) = self.set_variable(name)
                {
                    let key = self.key(&value);
                    self.emit(Op::String(key));
                    return Ok("string?".into());
                }
                for arg in args {
                    self.expr(&arg.value)?;
                }
                for missing in args.len()..count {
                    let default = match (n.as_str(), missing) {
                        ("hostSend", _) => Op::String(self.key("")),
                        ("hostPeer", _) => Op::Null,
                        (_, 1) => Op::Literal(self.key("5s")),
                        _ => Op::Null,
                    };
                    self.emit(default);
                }
                // The host opens no database that the program does not list.
                // Sent also without one, so that no earlier list stays.
                if n == "hostService" || n == "hostServiceRead" {
                    let names = self.cx.databases.join(",");
                    let names = self.key(&names);
                    self.emit(Op::String(names));
                    let told = self.key("hostNamed");
                    self.emit(Op::Host(told));
                    self.emit(Op::Pop);
                }
                let key = self.key(n);
                self.emit(Op::Host(key));
                return Ok(result.into());
            }
            E::Name(n) if n == crate::syntax::FITS_CALL => {
                let [
                    value,
                    Arg {
                        value:
                            Expr {
                                kind: E::Str(ty), ..
                            },
                        ..
                    },
                ] = args
                else {
                    return Err(err("KS_ARGUMENT", self.at, "Unknown call"));
                };
                self.expr(&value.value)?;
                let key = self.key(&format!("|{ty}"));
                self.emit(Op::Boundary(key));
                return Ok("bool".into());
            }
            // A name of the program's own stands before this one.
            E::Name(n)
                if n == "forget"
                    && !self.scopes.iter().any(|s| s.contains_key("forget"))
                    && !self.cx.names[self.module].contains_key("forget")
                    && !self.cx.modules[self.module].imports.contains_key("forget") =>
            {
                return self.forget_kept(args, span(target));
            }
            E::Name(n) if n == "assert" => {
                // Synthetic trees and editor overlays can bypass file parsing.
                if !crate::modules::is_test_source(&self.cx.modules[self.module].path) {
                    return Err(crate::syntax::assertion_error(self.at.0, self.at.1));
                }
                if args.len() != 1 || args[0].label.is_some() {
                    return Err(err(
                        "KS_ARGUMENT",
                        self.at,
                        text!("assert expects one condition"),
                    ));
                }
                self.condition(&args[0].value)?;
                if matches!(args[0].value.kind, E::Binary(..))
                    && let Some(op) = self.body.ops.last_mut()
                    && let Op::Binary(k) = *op
                    && matches!(
                        &*self.cx.program.strings[k],
                        "==" | "!=" | "===" | "!==" | "<" | "<=" | ">" | ">="
                    )
                {
                    *op = Op::Compare(k);
                }
                self.emit(Op::Assert);
                return Ok("null".into());
            }
            E::Name(n) => (self.module, n),
            E::Property(receiver, n, false, _) => {
                if let Some((m, variant)) = self.imported_variant(receiver, n) {
                    lifted = variant;
                    (m, &lifted)
                } else {
                    // A field that holds a function, such as `handlers.save(x)`.
                    let E::Name(alias) = &receiver.kind else {
                        return self.value_call(target, args);
                    };
                    if self.find(alias).is_ok() {
                        return self.value_call(target, args);
                    }
                    let alias = alias.trim_start_matches('@');
                    // `Book.update(ctx, book)` and `Counter.increment(state)` call
                    // the function a block lifted (F14 B, F16 B).
                    lifted = format!("{alias}.{n}");
                    if !self.cx.modules[self.module].imports.contains_key(alias)
                        && self.cx.names[self.module].contains_key(lifted.as_str())
                    {
                        (self.module, &lifted)
                    } else {
                        let m = self.cx.modules[self.module]
                            .imports
                            .get(alias)
                            .copied()
                            .ok_or_else(|| {
                                self.unknown_alias(receiver, (alias, n), span(target))
                            })?;
                        (m, n)
                    }
                }
            }
            _ => return self.value_call(target, args),
        };
        #[cfg(feature = "host")]
        if name == "wait" && owner == self.module && !self.cx.names[owner].contains_key("wait") {
            return self.wait(args);
        }
        let id = *self.cx.names[owner]
            .get(name.as_str())
            .ok_or_else(|| self.unknown_call(owner, target, name, args))?;
        #[cfg(feature = "host")]
        if !generated {
            self.check_steering(owner, id, span(target))?;
        }
        self.reachable(owner, id, span(target))?;
        #[cfg(feature = "host")]
        self.check_override(owner, name, args)?;
        if let Some(args) = self.index_values(owner, id, args)? {
            return self.bind_call(owner, id, &args, None);
        }
        if let Some(alias) = target.block_alias()
            && let Some(result) = self.declaration_block(owner, id, alias, target.end, args)
        {
            return result;
        }
        // With no policy the reviewed adapter has no values and no error
        // page. Bind first so the usual call checks still run.
        #[cfg(all(feature = "host", feature = "debug"))]
        let debugging = self.debug.is_some();
        #[cfg(all(feature = "host", not(feature = "debug")))]
        let debugging = false;
        #[cfg(feature = "host")]
        if owner == self.module
            && owner != 0
            && !debugging
            && matches!(&target.kind, E::Name(_))
            && ((name == "errorPage" && args.is_empty())
                || (name == "listed"
                    && matches!(args, [arg] if arg.label.is_none() && matches!(arg.value.kind, E::Str(_)))))
            && self.cx.modules[owner].empty_http_policy(&self.cx.modules[0])
        {
            let mark = self.mark();
            let kind = self.bind_call(owner, id, args, None)?;
            self.rewind(&mark);
            let value = if name == "listed" {
                Op::List(0)
            } else {
                Op::String(self.key(""))
            };
            self.emit(value);
            return Ok(kind);
        }
        self.bind_call(owner, id, args, None)
    }
    /// `os.name`, `script.dir` and the computer's own facts, where the file
    /// gives `os` or `script` no meaning of its own. The first two need no
    /// grant, the others `--read-computer` when they run.
    #[cfg(feature = "host")]
    fn computer_fact(&self, v: &Expr, name: &str, at: Span) -> Result<Option<&'static str>> {
        let E::Name(word) = &v.kind else {
            return Ok(None);
        };
        let op = match (word.as_str(), name) {
            ("os", "name") => "hostOs",
            ("os", "temp") => "hostTemp",
            ("os", "user") => "hostUser",
            ("os", "machine") => "hostMachine",
            ("script", "dir") => "hostScript",
            _ => return Ok(None),
        };
        let module = &self.cx.modules[self.module];
        if self.find(word).is_ok()
            || module.imports.contains_key(word)
            || self.cx.names[self.module].contains_key(word.as_str())
            || self.cx.constants[self.module].contains_key(word.as_str())
            || self.cx.local_constants[self.module].contains_key(word.as_str())
            || self.cx.type_ids[self.module].contains_key(word.as_str())
        {
            return Ok(None);
        }
        // Where the program is on this computer is not for a package to know.
        if op != "hostOs" && !module.own() {
            let message = match op {
                "hostScript" => {
                    "script.dir is for the application's own files. Pass it to the package"
                }
                _ => {
                    "os.temp, os.user and os.machine are for the application's own files. Pass the value to the package"
                }
            };
            return Err(err("KS_GRANT", at, message));
        }
        Ok(Some(op))
    }
    /// `wait(2s)`: the script does nothing for that long. It takes nothing
    /// from outside, so it needs no grant, and `--deadline` still ends it.
    #[cfg(feature = "host")]
    fn wait(&mut self, args: &[Arg]) -> Result<String> {
        let [time] = args else {
            let message = "wait takes one duration, as in wait(2s)";
            return Err(err("KS_ARGUMENT", self.at, message));
        };
        if time.label.is_some() {
            return Err(err("KS_ARGUMENT", self.at, "wait takes no names"));
        }
        let given = self.expr_for(&time.value, "duration")?;
        self.cast(&given, "duration", Some(&time.value))?;
        let key = self.key("hostSleep");
        self.emit(Op::Host(key));
        Ok("bool".into())
    }
    /// Every default that is filled in comes through here, whatever it holds:
    /// a literal anywhere in it can leave out a field, which fills another.
    pub(super) fn default_argument(&mut self, owner: usize, written: &str, d: &Expr) -> Result<()> {
        let at = (owner, span(d));
        let nesting = self.cx.nesting;
        // It may be another file's, whose place the mistake has to name.
        let wrote = &self.cx.modules[owner];
        let mistake = |code, text| Err(in_module(wrote, err(code, at.1, text)));
        let Filling {
            within,
            filled,
            base,
        } = &mut self.cx.filling;
        if within.iter().any(|(outer, _)| *outer == at) {
            return mistake("KS_DEFAULT", CIRCLE);
        }
        match within.last_mut() {
            None => (*filled, *base) = (0, nesting),
            Some((_, filled_one)) if !*filled_one => (*filled_one, *filled) = (true, *filled + 1),
            Some(_) => {}
        }
        // Each level takes stack, and a few fields each can be very many.
        let deep = nesting.saturating_sub(*base) > 2 * crate::syntax::LIMIT;
        if within.len() == 64 || deep || *filled > 10000 {
            return mistake(
                "KS_LIMIT",
                text!("Defaults fill defaults too deeply or too often"),
            );
        }
        within.push((at, false));
        let done = self.fill_default(owner, written, d);
        self.cx.filling.within.pop();
        done
    }
    fn fill_default(&mut self, owner: usize, written: &str, d: &Expr) -> Result<()> {
        if let Some(value) = empties::empty(d) {
            // Its place is in a literal of the caller, so nothing looks it up.
            let (op, kind) = match value {
                Val::List(_) => (Op::List(0), "any[]"),
                _ => (Op::Map(0), "map"),
            };
            self.emit(op);
            return self.cast(kind, &self.cx.resolve(owner, written), None);
        }
        if let Some(name) = computed(d) {
            return self.computed_default(owner, name, written);
        }
        // The declaration was checked in its own file. Instructions
        // inserted here belong to the caller's whole call expression.
        // Lower a checked enum member as text so a caller's local
        // with the same name cannot shadow the defining enum.
        if let Some(entry) = self.cx.exported_constant(owner, d) {
            let kind = self.emit_constant(entry);
            return self.cast(&kind, &self.cx.resolve(owner, written), None);
        }
        let member;
        let d = if let E::Property(_, name, _, _) | E::Name(name) = &d.kind {
            member = Expr {
                kind: E::Str(name.clone()),
                start: d.start,
                end: d.end,
            };
            &member
        } else {
            d
        };
        // A plain fence in the default cannot bind a caller's import.
        let caller = std::mem::replace(&mut self.module, owner);
        // A header-list default is `null`: the word type is a string inside.
        let ty = if queries::header_form(written) {
            "string?".to_owned()
        } else {
            self.cx.resolve(owner, written)
        };
        // Which record each literal in it is must be known before it is built,
        // or only a later use would fill what it leaves out.
        self.strict_literal(d, &ty)?;
        let t = self.expression(d)?;
        self.cast(&t, &ty, Some(d))?;
        self.module = caller;
        Ok(())
    }
    /// `alias.Outer.Name`, a nested variant of an imported struct.
    fn imported_variant(&self, receiver: &Expr, name: &str) -> Option<(usize, String)> {
        let E::Property(base, outer, false, _) = &receiver.kind else {
            return None;
        };
        let E::Name(alias) = &base.kind else {
            return None;
        };
        if self.find(alias).is_ok() {
            return None;
        }
        self.cx.imported_variant(self.module, alias, outer, name)
    }
    /// A parameter of the type `Book.Query` takes a query of `Book` only.
    pub(super) fn query_given(
        &self,
        owner: usize,
        ty: &str,
        given: Option<queries::Model>,
    ) -> Result<()> {
        let Some((model, _)) = self.cx.query_of(owner, ty) else {
            return Ok(());
        };
        if given == Some(model) {
            return Ok(());
        }
        let name = ty.trim_end_matches('?');
        let text = format!("This takes a {name}, the rows of that model");
        Err(err("KS_TYPE", self.at, &text))
    }

    fn bind_call(
        &mut self,
        owner: usize,
        id: usize,
        args: &[Arg],
        receiver: Option<(&str, &Expr)>,
    ) -> Result<String> {
        let direct = std::mem::take(&mut self.direct);
        let at = self.at;
        let written = receiver.filter(|_| direct);
        let kind = self.bind_parts(owner, id, args, receiver, written)?;
        // Set after the arguments, whose own calls set it too.
        let f = self.cx.functions[id - 1].1;
        let result = f.result.as_deref();
        self.query_result = result.and_then(|ty| Some((at, self.cx.query_of(owner, ty)?.0)));
        Ok(kind)
    }

    /// `sql.on("reports")`, `orm Sale(database: "reports")` and a migration
    /// header like it name a database that the application lists. A name that
    /// only the run can tell is for the host.
    fn listed_database(&self, owner: usize, called: &str, args: &[Arg]) -> Result<()> {
        let package = || self.cx.modules[owner].package();
        let (value, header) = match called {
            "on" if package() == Some(crate::modules::SQL) => (args.first(), false),
            "block" if matches!(package(), Some("kscript/orm" | "kscript/migration")) => {
                let named = args.iter().find(|a| a.label.as_deref() == Some("database"));
                (named, true)
            }
            _ => return Ok(()),
        };
        let Some(value) = value.map(|arg| &arg.value) else {
            return Ok(());
        };
        match &value.kind {
            E::Str(name) if !self.cx.databases.contains(name) => Err(err(
                "KS_GRANT",
                span(value),
                text!(
                    "The application does not list this database. Add its name under \"databases\" of \"kscript/sql\" in kscript.json"
                ),
            )),
            E::Str(_) => Ok(()),
            // Text that data built is refused as such, by the parameter. A
            // constant would hide the database from a model that refers to
            // this one.
            _ if header && self.is_written(value) => Err(err(
                "KS_CONST",
                span(value),
                text!("database: is written as text"),
            )),
            _ => Ok(()),
        }
    }

    /// Whether this is a package without handlers that calls one with them.
    #[cfg(feature = "host")]
    pub(super) fn hands_to_handlers(&self, owner: usize) -> bool {
        let caller = &self.cx.modules[self.module];
        owner != self.module
            && !self.cx.application(self.module)
            && !caller.tests()
            && !caller.runs_handlers()
            && self.cx.modules[owner].runs_handlers()
    }

    /// Refuses to hand on a function that was not written at this call. It may
    /// be the application's, which would run there with its rights and with
    /// arguments that this package chose.
    #[cfg(feature = "host")]
    fn handed(&self, value: &Expr, kinds: &[&str]) -> Result<()> {
        if written_here(value) || !kinds.iter().any(|kind| self.cx.holds_function(kind)) {
            return Ok(());
        }
        let mut refusal = err(
            "KS_GRANT",
            span(value),
            "A package without handlers cannot hand a function on to a package that has them. Write the function at this call",
        );
        self.cx.modules[self.module].wants(&mut refusal, vec![], &[("handlers", true)]);
        Err(refusal)
    }

    fn bind_parts(
        &mut self,
        owner: usize,
        id: usize,
        args: &[Arg],
        receiver: Option<(&str, &Expr)>,
        written: Option<(&str, &Expr)>,
    ) -> Result<String> {
        let f = self.cx.functions[id - 1].1;
        self.listed_database(owner, &f.name, args)?;
        let model = self.receiver_model.take();
        // A picked call may add no run-time check of its own.
        let picked = std::mem::take(&mut self.picked_call);
        let mut checks = false;
        let wanted = self.wanted.take();
        // A receiver or an argument is a call of its own, and leaves it alone.
        let here = (self.module, self.at);
        let reads = self.reads.take_if(|(at, _)| *at == here);
        let placed = self.placed.take().filter(|(at, _)| *at == self.at);
        let generic = f.generic.as_deref();
        let mut inferred: Vec<(String, String)> = vec![];
        // Where the arguments are kept that a default reads.
        let read = self.read_by_defaults(owner, f);
        let mut kept = HashMap::new();
        // Where the argument that `T catch fallback` names is kept.
        let mut fallback = None;
        if let (Some(g), Some(slot)) = (generic, &wanted)
            && let Some(result) = &g.result
            && result.contains('<')
        {
            // The slot fixes what it can. A mismatch shows at the arguments.
            self.cx.unify(owner, result, slot, &g.vars, &mut inferred);
        }
        let mut layout = vec![];
        let mut seen = HashSet::new();
        // `payload: Self` collects the named arguments that are model fields.
        let collector = model.and_then(|_| f.params.iter().position(|p| queries::collects(&p.ty)));
        let form = collector.map_or(records::View::Some, |c| records::View::of(&f.params[c].ty));
        let filter = model.and_then(|_| f.params.iter().position(|p| filters::takes(&p.ty)));
        let mut collected = 0..0;
        // A record whose check waits for the arguments after it.
        let mut late: Option<records::Late> = None;
        #[cfg(feature = "host")]
        let hands = self.hands_to_handlers(owner);
        // Method selection already evaluated the receiver. Bind its stack
        // value once, ahead of the explicit arguments in source order.
        if let Some((actual, value)) = receiver {
            #[cfg(feature = "host")]
            if hands {
                self.handed(value, &[actual])?;
            }
            self.query_given(owner, &f.params[0].ty, model)?;
            if f.params[0].written {
                self.written_argument(value)?;
            }
            let from = self.body.ops.len();
            self.cast(
                actual,
                &self.cx.resolve(owner, &f.params[0].ty),
                Some(value),
            )?;
            checks |= self.checks_since(from);
            if let Some(g) = generic
                && !g
                    .params
                    .first()
                    .is_none_or(|p| self.cx.unify(owner, p, actual, &g.vars, &mut inferred))
            {
                return Err(err("KS_TYPE", self.at, text!("Conflicting type argument")));
            }
            layout.push(0);
            seen.insert(0);
        }
        let offset = layout.len();
        let mut groups = HashSet::new();
        let mut definite = HashMap::new();
        let mut named = false;
        for (index, arg) in args.iter().enumerate() {
            if collected.contains(&index) {
                continue;
            }
            if let (Some(m), Some(c)) = (model, collector)
                && let Some((end, view)) =
                    self.field_run(f, form, m, args, index, seen.contains(&c))?
            {
                let place = records::Place {
                    param: c,
                    last: end == args.len(),
                };
                late = self.checked_fields(m.0, view, place, self.at)?;
                if late.is_none() {
                    layout.push(c);
                }
                seen.insert(c);
                named = true;
                collected = index..end;
                continue;
            }
            let position = index + offset;
            let flag = if arg.label.is_some() {
                None
            } else {
                match &arg.value.kind {
                    E::Name(n) => Some((n, true)),
                    E::Unary(op, v) if op == "not" => {
                        if let E::Name(n) = &v.kind {
                            Some((n, false))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
                .and_then(|(n, b)| {
                    f.params[offset..]
                        .iter()
                        .position(|p| p.name == *n && p.ty == "bool")
                        .map(|i| (i + offset, b))
                })
            };
            let range = (arg.start, arg.end);
            if arg.label.is_none() {
                self.refuse_listed(&arg.value, |word| {
                    f.params[offset..]
                        .iter()
                        .any(|p| p.name == word && p.ty == "bool")
                })?;
            }
            // Never turn a permission decision held in a local into a
            // constant flag. A positional expression reads the binding.
            let flag = if let Some((index, _)) = flag
                && (self.cx.constants[self.module].contains_key(f.params[index].name.as_str())
                    || self
                        .scopes
                        .iter()
                        .rev()
                        .any(|scope| scope.contains_key(&f.params[index].name)))
            {
                if named || index != position || f.params[index].group.is_some() {
                    return Err(err(
                        "KS_ARGUMENT",
                        range,
                        text!("A local shadows this flag. Pass an explicit labelled value"),
                    ));
                }
                None
            } else {
                flag
            };
            let i = if let Some(i) = filter
                && arg.label.is_none()
                && flag.is_none()
                && filters::condition(&arg.value, f.params.get(position))
            {
                // A condition is told by its shape, so it stands anywhere.
                named |= i != position;
                i
            } else if let Some(label) = &arg.label {
                named = true;
                f.params
                    .iter()
                    .position(|p| p.name == *label)
                    .ok_or_else(|| {
                        Self::not_among(
                            "KS_LABEL",
                            text!("Unknown argument label"),
                            (label, range),
                            f.params.iter().map(|p| p.name.as_str()),
                        )
                    })?
            } else if let Some((i, _)) = flag {
                named = true;
                i
            } else {
                if named || f.params.get(position).is_none_or(|p| p.group.is_some()) {
                    return Err(err(
                        "KS_ARGUMENT",
                        range,
                        text!("Expected a named argument"),
                    ));
                }
                position
            };
            let p = &f.params[i];
            // One argument in the place of a `Self` parameter is the record.
            let whole = model.filter(|_| queries::collects(p.ty.trim_end_matches('?')));
            if !seen.insert(i) {
                return Err(match whole {
                    Some(_) => err("KS_ARGUMENT", range, "Give one record"),
                    None => err("KS_DUPLICATE", range, text!("Duplicate argument")),
                });
            }
            if let Some((record, _)) = whole {
                let place = records::Place {
                    param: i,
                    last: index + 1 == args.len(),
                };
                late = self.whole_record(record, p, &arg.value, place)?;
                if late.is_none() {
                    layout.push(i);
                }
                continue;
            }
            let absent = matches!(arg.value.kind, E::Null | E::Bool(false))
                || matches!(flag, Some((_, false)));
            if let Some(g) = p.group
                && !absent
            {
                groups.insert(g);
            }
            if let Some(g) = p.group
                && !absent
                && (flag.is_some() || literal(&arg.value, self.blocks()).is_some())
                && let Some(first) = definite.insert(g, range)
            {
                let mut diag = err(
                    "KS_GROUP_CONFLICT",
                    range,
                    text!("Choose only one named alternative"),
                );
                diag["related"] = json!({"start":first.0,"end":first.1});
                return Err(diag);
            }
            if absent && p.group.is_some() {
                self.emit(Op::Null);
            } else if let Some((_, b)) = flag {
                self.emit(Op::Bool(b));
            } else {
                // The `?` goes on the resolved kind: in a written `fn(): T`
                // it would mark the result.
                let mut expected = self.bound_type(owner, model, &p.ty)?;
                // A constructor's private fields are set only by their file.
                if self.cx.constructs(owner, id).is_some_and(|record| {
                    self.cx
                        .private_field(record, &p.name)
                        .is_some_and(|(module, _)| module != self.module)
                }) {
                    return Err(private_error(range));
                }
                // A constructor checks a field's inline rule at the argument.
                if let Some(kind) = self.cx.ruled_field(owner, &f.name, &p.name) {
                    expected = kind;
                }
                if let Some(g) = generic
                    && let Some(written) = g.params.get(i)
                {
                    self.hold_contracts(owner, g, &mut inferred);
                    if let Some(callback) = self.specialise_callback(owner, g, written, &inferred) {
                        expected = callback;
                    } else if (g.record || written.contains('<'))
                        && !inferred.is_empty()
                        && g.vars.iter().any(|v| {
                            written
                                .split(|c: char| !c.is_alphanumeric())
                                .any(|w| w == v)
                        })
                    {
                        // `page: Page<T>` with `T` fixed so far: the argument's
                        // own slot is the instance, so a nested constructor
                        // takes its arguments from it.
                        let mut map = inferred.clone();
                        for v in &g.vars {
                            if !map.iter().any(|(n, _)| n == v) {
                                map.push((v.clone(), "any".to_owned()));
                            }
                        }
                        let filled = crate::syntax::substitute(written, &map);
                        let at = self.at;
                        self.cx.intern_all(owner, &filled, at)?;
                        expected = self.bound_type(owner, model, &filled)?;
                    }
                }
                if (p.optional && p.default.is_none() || p.group.is_some())
                    && !expected.ends_with('?')
                {
                    expected.push('?');
                }
                let word = if p.ty.starts_with("Self.Field[]") {
                    self.field_words(&arg.value, model)?
                } else if p.ty.starts_with("Self.Field") {
                    match model {
                        Some((record, _)) => self.column(&arg.value, &expected, record)?,
                        None => self.field_word(&arg.value, &expected)?,
                    }
                } else if p.ty.starts_with(queries::PATH) {
                    self.relation_paths(&arg.value, &p.ty, model)?
                } else if filter == Some(i) {
                    self.filter(&arg.value, model)?
                } else if queries::header_form(&p.ty) {
                    self.header_word(&arg.value, &expected)?
                } else {
                    None
                };
                if p.written {
                    self.written_argument(&arg.value)?;
                }
                let mut actual = match word {
                    Some(kind) => kind,
                    // A picked call writes an argument that runs code of its
                    // own as the built-in does, with no type from here. Any
                    // other is built as the parameter's type, and what that
                    // checks is the parameter's.
                    None if picked => {
                        let start = self.body.ops.len();
                        let (kind, built) = self.picked_argument(&arg.value, &expected)?;
                        checks |= built && self.checks_since(start);
                        kind
                    }
                    None => {
                        // A value written here has no model of an earlier one.
                        self.model = None;
                        let actual = self.expr_for(&arg.value, &expected)?;
                        self.query_given(owner, &f.params[i].ty, self.model)?;
                        actual
                    }
                };
                #[cfg(feature = "host")]
                if hands && !absent {
                    self.handed(&arg.value, &[&actual, &expected])?;
                }
                if let Some(g) = generic
                    && g.fallback.as_ref() == Some(&p.name)
                {
                    let known = inferred.iter().any(|(v, _)| Some(v) == g.result.as_ref());
                    let slot = reads.as_ref().map(|(_, slot)| slot.as_str());
                    if !known && let Some(kind) = self.fallback_kind(&actual, slot, &arg.value)? {
                        let var = g.result.clone().unwrap_or_default();
                        inferred.push((var, kind.clone()));
                        actual = kind;
                    }
                }
                if let Some(g) = generic
                    && !g.params.get(i).is_none_or(|p| {
                        // An empty list or a null says nothing about T.
                        (g.record && matches!(&arg.value.kind, E::List(items) if items.is_empty())
                            || matches!(arg.value.kind, E::Null))
                            || self.cx.unify(owner, p, &actual, &g.vars, &mut inferred)
                    })
                {
                    return Err(err("KS_TYPE", range, text!("Conflicting type argument")));
                }
                // A computed false is absent even when the choice expects a
                // non-boolean value. Keep literal type errors at compile time.
                let may_be_false = actual
                    .split('|')
                    .any(|part| matches!(part.trim_end_matches('?'), "any" | "bool"));
                let from = self.body.ops.len();
                if rule_id(&expected).is_some() {
                    self.cast_argument(&actual, &expected, Some(&arg.value), p.group.is_some())?;
                } else if p.group.is_some()
                    && may_be_false
                    && literal(&arg.value, self.blocks()).is_none()
                {
                    let ty = self.key(&expected);
                    self.emit(Op::CastChoice(ty));
                } else {
                    self.cast(&actual, &expected, Some(&arg.value))?;
                }
                if self.guards_frame(owner, p) {
                    self.guard_frame(&arg.value)?;
                }
                checks |= self.checks_since(from);
                // A refused argument of a constructor names its field.
                if self.cx.constructs(owner, id).is_some() {
                    self.name_field(from, &p.name);
                }
            }
            if read.contains(&p.name) {
                self.keep(&p.name, &mut kept)?;
            }
            if generic.is_some_and(|g| g.fallback.as_ref() == Some(&p.name)) {
                let slot = self.slot()?;
                self.emit(Op::Store(slot));
                self.emit(Op::Load(slot));
                fallback = Some(slot);
            }
            layout.push(i);
        }
        if let (Some(c), Some(t)) = (collector, filter) {
            filters::one_condition(seen.contains(&c), seen.contains(&t), self.at)?;
        }
        for (i, p) in f.params.iter().enumerate() {
            if !p.optional && p.group.is_some_and(|g| !groups.contains(&g)) {
                return Err(err(
                    "KS_MISSING",
                    self.at,
                    text!("Missing required alternative"),
                ));
            }
            if seen.contains(&i) {
                continue;
            }
            // No field was named. The record may still be complete.
            if let Some((record, _)) = model
                && collector == Some(i)
                && form != records::View::Some
            {
                let view = self.written_fields(record, form, &[], self.at)?;
                let place = records::Place {
                    param: i,
                    last: true,
                };
                let start = self.body.ops.len();
                self.checked_fields(record, view, place, self.at)?;
                checks |= self.checks_since(start);
                layout.push(i);
                continue;
            }
            if let Some(d) = &p.default {
                // A composed default means what it meant in the module that
                // declared it.
                let from = self.cx.default_owners.get(&(id, i));
                let from = from.copied().unwrap_or(owner);
                let start = self.body.ops.len();
                self.load_kept(from, d, &kept);
                self.default_argument(from, &p.ty, d)?;
                checks |= self.checks_since(start);
                if read.contains(&p.name) {
                    self.keep(&p.name, &mut kept)?;
                }
                layout.push(i);
            } else if !p.optional && p.group.is_none() {
                return Err(err(
                    "KS_MISSING",
                    self.at,
                    &format!("Missing {}", p.name.trim_start_matches('#')),
                ));
            }
        }
        if let Some(late) = late {
            let from = self.body.ops.len();
            self.late_check(&late)?;
            checks |= self.checks_since(from);
            layout.push(late.param);
        }
        let key = self.layout(layout);
        if picked {
            self.emit(Op::Unwritten(id as u32, PICKED_CALL));
        }
        self.emit(Op::Call(id as u32, key as u32));
        // A pick is refused when it runs, so nothing is taken back there.
        let back = if !picked && self.cx.takes.contains(&id) {
            self.take_back(owner, f, written.map(|(_, value)| value))?;
            updates::Back::Nothing
        } else {
            updates::Back::of(f, |f| self.cx.gives_value(owner, f))
        };
        let called = self.body.ops.len();
        if let Some(g) = generic {
            // A variable no argument fixed is `any`.
            self.hold_contracts(owner, g, &mut inferred);
            // `fn read<T>(key: string): T?` gives what its caller asks for,
            // and null for a value that is something else.
            let open = g
                .result
                .as_deref()
                .and_then(|result| result.strip_suffix('?'));
            if let (Some(open), Some((_, place))) = (open, placed)
                && !g.record
                && g.vars.iter().any(|v| v == open)
                && !inferred.iter().any(|(name, _)| name == open)
            {
                let found = format!("{place}?");
                self.fits_or_null(&found)?;
                self.returned = (self.body.ops.len(), back);
                return Ok(found);
            }
            let mut map = inferred;
            for v in &g.vars {
                if !map.iter().any(|(n, _)| n == v) {
                    if g.record {
                        return Err(err(
                            "KS_TYPE",
                            self.at,
                            text!(
                                "Nothing fixes this record's type arguments. Annotate the slot, as in let page: Page<Issue> = Page(items: [])"
                            ),
                        ));
                    }
                    map.push((v.clone(), "any".to_owned()));
                }
            }
            let erased = f.result.as_deref().unwrap_or("any");
            let result = crate::syntax::substitute(g.result.as_deref().unwrap_or("any"), &map);
            let result = self.bound_result(owner, model, &result)?;
            // The body only proved the erased result. Check the value against
            // what the caller will trust.
            if let Some(slot) = fallback {
                self.or_fallback(&result, slot)?;
            } else if result != erased && queries::holding(erased, "map").is_none() {
                let erased = self.bound_type(owner, model, erased)?;
                if result != erased {
                    self.cast(&erased, &result, None)?;
                }
            }
            self.check_self_result(model, f.result.as_deref().unwrap_or("any"), &result)?;
            self.fits_picked(picked, checks || self.checks_since(called))?;
            self.returned = (self.body.ops.len(), back);
            return Ok(result);
        }
        let declared = f.result.as_deref().unwrap_or("any");
        let result = self.bound_result(owner, model, declared)?;
        self.check_self_result(model, declared, &result)?;
        self.fits_picked(picked, checks || self.checks_since(called))?;
        self.returned = (self.body.ops.len(), back);
        Ok(result)
    }
    /// What `T catch fallback` reads when the caller declares a type, as in
    /// `let n: int? = read(text, null)`. The argument has to fit that type, so
    /// a value that does not is never seen. Null alone names no type.
    fn fallback_kind(
        &mut self,
        actual: &str,
        slot: Option<&str>,
        value: &Expr,
    ) -> Result<Option<String>> {
        let null = matches!(value.kind, E::Null);
        let Some(slot) = slot
            .filter(|slot| *slot != "any" && (null || self.cx.decodable(slot, self.at).is_ok()))
        else {
            if null && slot != Some("any") {
                return Err(err(
                    "KS_TYPE",
                    span(value),
                    text!(
                        "Null does not say what to read. Declare the result, as in let count: int? = read(text, null)"
                    ),
                ));
            }
            return Ok(None);
        };
        self.cast(actual, slot, Some(value))?;
        // A stored null does not take the place of a fallback that is a value.
        let nullable = null || actual == "any" || actual.ends_with('?');
        let kind = if nullable {
            slot
        } else {
            slot.trim_end_matches('?')
        };
        Ok(Some(kind.to_owned()))
    }
    /// Read the value on the stack as `kind`, by the rules of a request body.
    /// One that does not fit is replaced with what `fallback` holds.
    fn or_fallback(&mut self, kind: &str, fallback: usize) -> Result<()> {
        if kind == "any" {
            return Ok(());
        }
        self.cx.decodable(kind, self.at)?;
        // A list of a declared type is checked through a rule of its own.
        let checked = match self.cx.container_rule(kind) {
            Some(id) if kind.ends_with('?') => format!("%#{id}?"),
            Some(id) => format!("%#{id}"),
            None => format!("%{kind}"),
        };
        let given = self.slot()?;
        self.emit(Op::Store(given));
        let guard = self.emit(Op::Guard(0, false));
        self.emit(Op::Load(given));
        let key = self.key(&checked);
        self.emit(Op::Boundary(key));
        self.emit(Op::Unguard);
        let done = self.emit(Op::Jump(0));
        self.patch(guard);
        self.emit(Op::Pop);
        self.emit(Op::Load(fallback));
        self.patch(done);
        Ok(())
    }
    // The type a verb returns to its caller, `Paged<Book>` for `Paged<Self>`.
    fn bound_result(
        &mut self,
        owner: usize,
        model: Option<queries::Model>,
        ty: &str,
    ) -> Result<String> {
        let item = model.map_or("map".into(), |(record, _)| format!("#{record}"));
        let held = queries::holding(ty, &item);
        let at = self.at;
        self.cx
            .intern_all(owner, held.as_deref().unwrap_or(ty), at)?;
        self.bound_type(owner, model, ty)
    }
    // A library checks its `Self` result only as a plain map. Check it as the
    // caller's record, which also drops any field the record does not declare.
    fn check_self_result(
        &mut self,
        model: Option<queries::Model>,
        declared: &str,
        result: &str,
    ) -> Result<()> {
        let holds = queries::holding(declared, "map").is_some();
        if model.is_some() && (holds || matches!(declared.trim_end_matches('?'), "Self" | "Self[]"))
        {
            let checked = match (holds, declared.ends_with('?')) {
                (true, false) => "map".into(),
                (true, true) => "map?".into(),
                _ => self.own_type(declared),
            };
            self.cast(&checked, result, None)?;
            let at = self.body.ops.len() - 1;
            if let (Some((record, _)), Op::Refine(id, null, choice)) = (model, self.body.ops[at]) {
                let copy = self.cx.returned(record);
                if copy != record {
                    let id = match id == record {
                        true => copy,
                        false if holds => self.cx.returned_instance(id, record, copy),
                        false => self.cx.returned_list(id, copy),
                    };
                    self.body.ops[at] = Op::Refine(id, null, choice);
                }
            }
            // What the library returns is a value of the model.
            if let Op::Refine(id, null, choice) = self.body.ops[at] {
                self.body.ops[at] = Op::Refine(self.cx.opened(id), null, choice);
            }
            if self.catching {
                self.catchable(at, result);
            } else {
                self.self_checks.push(at);
            }
        }
        Ok(())
    }
}
fn returns(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        S::Return(_)
        | S::Expr(Expr {
            kind: E::Throw(_), ..
        }) => true,
        S::Try(body, catches, cleanup) => {
            returns(cleanup) || (returns(body) && catches.iter().all(|c| returns(&c.body)))
        }
        S::If(branches, no) => branches.iter().all(|(_, yes)| returns(yes)) && returns(no),
        _ => crate::naming::every_arm(s, returns),
    })
}
