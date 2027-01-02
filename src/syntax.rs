//! KScript syntax. Spans use zero-based byte offsets and exclusive ends.
use crate::json::json;
use serde_json::Value;
use std::{borrow::Cow, fs::File, io::Read, path::Path};

#[path = "syntax/derive.rs"]
mod derive;
#[path = "syntax/errors.rs"]
mod errors;
#[path = "syntax/mapping.rs"]
mod mapping;
#[path = "syntax/rules.rs"]
pub(crate) mod rules;
#[path = "syntax/union.rs"]
mod union;
#[cfg(any(test, feature = "fmt", feature = "host"))]
#[path = "syntax/wrap.rs"]
mod wrap;
#[allow(unused_imports)] // The standalone formatter has no compiler.
pub(crate) use mapping::{AT, JsonMapping, STEP};
pub use rules::{Ask, StructRule};
#[allow(unused_imports)] // The standalone formatter has no compiler.
pub(crate) use union::{UNION, union_member};
#[cfg(any(test, feature = "fmt", feature = "host"))]
#[allow(unused_imports)]
pub use wrap::{Style, format_with};

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: S,
    pub start: usize,
    pub end: usize,
}

/// A thrown payload's fields with the span of each name.
type ErrorFields = (Vec<(String, Expr)>, Vec<(usize, usize)>);

#[derive(Clone, Debug, PartialEq)]
pub struct Catch {
    pub kind: Option<String>,
    /// Where the type was written, for a diagnostic on it.
    pub kind_at: (usize, usize),
    pub name: String,
    pub filter: Option<Expr>,
    pub body: Vec<Stmt>,
}

// A declaration of a type is the largest. A file has few, and a box would be in
// the way of everything that reads one.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum S {
    Lambda(String, Box<Function>),
    Try(Vec<Stmt>, Vec<Catch>, Vec<Stmt>),
    Bind {
        mode: String,
        name: String,
        ty: Option<String>,
        value: Expr,
    },
    Assign {
        name: String,
        /// Index and field keys under `name`, outermost first.
        path: Vec<Expr>,
        op: String,
        value: Expr,
    },
    /// Branches in source order, then the final `else` body. An `else if`
    /// chain stays flat so its length never adds parser or compiler depth.
    If(Vec<(Expr, Vec<Stmt>)>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    For(Box<ForLoop>),
    Break,
    Continue,
    Return(Option<Expr>),
    Echo(Expr),
    Expr(Expr),
    Fn(Function),
    /// `->can(policy)` on a function: the first statements of its body, so
    /// every way of running the body asks first. It holds the policy and the
    /// function's parameter names, the only values the policy can read.
    Guard(Expr, Vec<String>),
    /// `export modifier name<T> on fn(..): R`, a module declaration.
    AddOn(Box<AddOn>),
    /// `->name(..)` on a function: the add-on's name and its arguments,
    /// spanning `->` to `)`.
    Apply(Expr, Vec<Arg>),
    Type(Refinement),
    // A module declaration, never an executable binding or initializer.
    Constant {
        name: String,
        ty: Option<String>,
        value: Expr,
    },
    Import {
        path: String,
        alias: String,
        /// The listed names of `import "x" { a, b }`, with their spans.
        names: Vec<(String, usize, usize)>,
    },
    /// `export import "owner/name" as member` in the entry file of a library:
    /// the library's member, with the spans of the path and of the name.
    Reexport {
        path: String,
        member: String,
        path_at: (usize, usize),
        at: (usize, usize),
    },
}

/// The alias of an import that only lists names. No source name starts with
/// `#`, and a qualified type splits on its first `.`.
pub(crate) fn hidden_alias(spec: &str) -> String {
    format!("#import:{}", spec.replace('%', "%25").replace('.', "%2E"))
}

pub(crate) fn is_hidden_alias(alias: &str) -> bool {
    alias.starts_with("#import:")
}

/// `for name in items`, `for key, value in map` or a stepped range
/// `for i in a..b by step`.
#[derive(Clone, Debug, PartialEq)]
pub struct ForLoop {
    pub name: String,
    pub value: Option<String>,
    pub items: Expr,
    pub step: Option<Expr>,
    pub body: Vec<Stmt>,
}

/// A declared add-on and the functions it fits.
#[derive(Clone, Debug, PartialEq)]
pub struct AddOn {
    pub name: String,
    pub export: bool,
    pub vars: Vec<String>,
    /// What `->name(..)` takes: constants of built-in scalar types.
    pub inputs: Vec<Param>,
    /// `None` for `on fn(..)`, which fits any parameters.
    pub params: Option<Vec<String>>,
    pub result: Option<String>,
    /// What runs around the function. Without one the add-on only declares.
    pub body: Option<Vec<Stmt>>,
}

impl AddOn {
    /// The functions it fits, as written after `on`.
    pub fn target(&self) -> String {
        let params = self
            .params
            .as_ref()
            .map_or_else(|| "..".into(), |p| p.join(", "));
        let result = self
            .result
            .as_ref()
            .map_or(String::new(), |r| format!(": {r}"));
        format!("fn({params}){result}")
    }
}

/// A method in a `type` block and a function with `self` of that type would
/// answer one call, so a file declares one of them.
fn method_or_function(stmts: &[Stmt]) -> Result<()> {
    let mut methods = crate::maps::HashSet::default();
    for stmt in stmts {
        if let S::Fn(f) = &stmt.kind
            && let Some(name) = f.name.strip_prefix('#')
        {
            methods.insert(name);
        }
    }
    for stmt in stmts {
        if let S::Fn(f) = &stmt.kind
            && let Some(receiver) = f.params.first()
            && receiver.name == "self"
            && stmts.iter().any(
                |s| matches!(&s.kind, S::Type(t) if t.name == receiver.ty && t.base != "interface"),
            )
            && methods.contains(format!("{}.{}", receiver.ty, f.name).as_str())
        {
            let message = format!("{} already has a method {}", receiver.ty, f.name);
            return Err(diagnostic_at(
                "KS_DUPLICATE",
                &message,
                stmt.start,
                stmt.end,
            ));
        }
    }
    Ok(())
}
/// What a `type` block writes before its methods.
const RULE_KEYS: [&str; 11] = [
    "hidden", "min", "max", "pattern", "not", "oneOf", "tidy", "check", "trim", "lower", "upper",
];
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refinement {
    pub export: bool,
    /// `sealed type`: only the declaring module creates a value of it.
    pub sealed: bool,
    pub members: Vec<(String, String)>,
    /// Interface fields declared `name?: T`, which a literal may omit.
    pub optional: Vec<String>,
    pub name: String,
    pub base: String,
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// `min` and `max` as written, where one is no whole number: `0.5`, `1s`
    /// or `GBP1.00`. The bound beside it then says nothing.
    pub written: [Option<Box<str>>; 2],
    pub one_of: bool,
    /// Mapping flags run before the checks: 1 trim, 2 lower, 4 upper.
    pub fold: u8,
    /// Interfaces named by `with [A, B]`, as written (`alias.Name` allowed).
    pub with: Vec<String>,
    /// `requires name: T` members: receiver fields a composing type must
    /// have. They add no storage. `(name, type, start, end)`.
    pub requires: Vec<(String, String, usize, usize)>,
    /// Type parameters of a generic record, as in `struct Page<T>`. Members
    /// spell them as plain words. An instance substitutes each one.
    pub params: Vec<String>,
    /// Bodyless method signatures of a behaviour contract. The record has no
    /// fields, constructor or storage of its own.
    pub contract: Vec<ContractMethod>,
    /// `pattern: /…/i`, its flags and the literal's span.
    pub pattern: Option<Box<(String, String, usize, usize)>>,
    pub choices: Vec<Expr>,
    /// `min: 3 else "..."`: the rule's name and its own message.
    pub messages: Vec<(String, String)>,
    /// `check: money.isIban`: the function that decides about a value.
    pub check: Option<Box<Expr>>,
    /// `tidy:`, the function that gives the value to keep.
    pub tidy: Option<Box<Expr>>,
    /// Member spans for a declaration a block lowered. Empty when parsed.
    pub spans: Vec<(usize, usize)>,
    /// `error Name { … }`: a failure type whose payload a `catch` can read.
    /// `choices` then holds its `status:` and `one_of` says `exposed`.
    pub error: bool,
    /// `hidden: true`: every value of this type is covered.
    pub hidden: bool,
    /// Struct fields this declaration marks `private`, with `true` for
    /// `private set`.
    pub private: Vec<(String, bool)>,
    /// `json Name for Type { field: "key" }`: the type, then each renamed
    /// field, its wire key and the entry's span.
    pub mapping: Option<Box<JsonMapping>>,
    /// `rule` lines of a struct, checked after its fields.
    pub rules: Vec<StructRule>,
    /// See `asks()`. Boxed, because few declarations have any.
    pub asked: Option<Box<Asks>>,
    /// What a `throw` of an `error` may leave out: `message` and fields.
    pub defaults: Vec<(String, Expr)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asks(Vec<Ask>);

impl Refinement {
    /// `ask` lines of a struct, for the body of a typed handler.
    pub(crate) fn asks(&self) -> &[Ask] {
        self.asked.as_ref().map_or(&[], |asks| &asks.0)
    }

    /// Drops the `ask` lines that `keep` refuses, and answers whether any went.
    pub(crate) fn keep_asks(&mut self, keep: impl FnMut(&Ask) -> bool) -> bool {
        let Some(asks) = &mut self.asked else {
            return false;
        };
        let before = asks.0.len();
        asks.0.retain(keep);
        asks.0.len() < before
    }

    /// `Some(true)` for a `private` member, `Some(false)` for `private set`.
    pub(crate) fn access(&self, member: &str) -> Option<bool> {
        self.private
            .iter()
            .find(|(name, _)| name == member)
            .map(|(_, set)| !set)
    }
}

/// One `fn name(a: T): R` line of a behaviour contract.
#[derive(Clone, Debug, PartialEq)]
pub struct ContractMethod {
    pub name: String,
    /// Parameter names and written types, in order.
    pub params: Vec<(String, String)>,
    pub result: Option<String>,
    /// A struct may leave it out, and a call then answers null.
    pub optional: bool,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Builder {
    pub alias: String,
    pub name: String,
    pub default: bool,
    pub parent: Option<String>,
}

/// What a generic function declared before its type variables were erased.
#[derive(Clone, Debug, PartialEq)]
pub struct Generic {
    pub vars: Vec<String>,
    /// The written bound of each variable, in the order of `vars`.
    pub bounds: Vec<Option<String>>,
    pub params: Vec<String>,
    pub result: Option<String>,
    /// The function is a generic record's constructor. Every variable must
    /// be fixed by the slot or the arguments.
    pub record: bool,
    /// `fn value<T>(fallback: T): T catch fallback`: the parameter a caller
    /// gets when the result does not fit its type.
    pub fallback: Option<String>,
}

/// Replace whole type-variable words in a type spelling.
pub(crate) fn substitute(ty: &str, map: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if let Some((_, to)) = map.iter().find(|(from, _)| from == word) {
            out.push_str(to);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in ty.chars() {
        if c.is_alphanumeric() || c == '_' || c == '.' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            if !(c == '?' && out.ends_with('?')) {
                out.push(c);
            }
        }
    }
    flush(&mut word, &mut out);
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub builder: Option<Builder>,
    pub generic: Option<Box<Generic>>,
    pub name: String,
    pub export: bool,
    pub params: Vec<Param>,
    pub result: Option<String>,
    pub body: Vec<Stmt>,
}

impl Function {
    /// Only an ordinary first parameter called name opts into named blocks.
    pub(crate) fn block_name(&self) -> Option<&Param> {
        self.params
            .first()
            .filter(|p| p.name == "name" && p.ty == "string" && p.group.is_none() && !p.optional)
    }

    /// `field(self: S, name: string, type: FieldType)` makes a named block
    /// declare a record type from its fields.
    pub(crate) fn typed_field(&self) -> bool {
        self.export
            && self.name == "field"
            && self.params.get(2).is_some_and(|p| p.ty == FIELD_TYPE)
    }
}

const SIGNATURE_PARAMS: usize = 16;

/// The parameter and result types of a `fn(T, U): R` spelling. An omitted
/// result is `any`.
pub(crate) fn signature_types(ty: &str) -> Option<(Vec<&str>, &str)> {
    let rest = ty.strip_prefix("fn(")?;
    let (mut depth, mut from, mut params) = (0, 0, vec![]);
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ',' if depth == 0 => {
                params.push(rest[from..i].trim());
                from = i + 1;
            }
            ')' => {
                let last = rest[from..i].trim();
                if !last.is_empty() {
                    params.push(last);
                }
                let result = rest[i + 1..].strip_prefix(':').map_or("any", str::trim);
                return Some((params, result));
            }
            _ => {}
        }
    }
    None
}

/// The descriptor a typed `field` hook receives for each block field.
pub const FIELD_TYPE: &str = "FieldType";

/// The member that marks a behaviour contract's dispatch table. No source
/// name can spell it, so only the compiler builds a value of a contract.
pub const CONTRACT: &str = "#contract";

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: String,
    pub optional: bool,
    pub default: Option<Expr>,
    /// Members of a named choice share a zero-based group ID.
    pub group: Option<usize>,
    /// `text: written string`: only a text that is written in the program, or
    /// a list of such texts. See `compiler/written.rs`.
    pub written: bool,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: E,
    pub start: usize,
    pub end: usize,
}

impl Expr {
    /// A brace call points at its opening brace. An explicit `lib.block`
    /// property spans the receiver too. Keep that distinction in one place.
    pub fn block_alias(&self) -> Option<&Expr> {
        match &self.kind {
            E::Property(alias, name, false, _) if name == "block" && self.start >= alias.end => {
                Some(alias)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum E {
    /// The subject, the arms and the catch-all (`any`, or the older `_`) with
    /// the span of its word.
    Match(
        Box<Expr>,
        Vec<(Expr, Expr)>,
        Option<((usize, usize), Box<Expr>)>,
    ),
    /// The patterns of an arm that names several, `1, 2 =>`.
    Either(Vec<Expr>),
    /// `x?->upper()`: the receiver, and the call on `#it`, which names it
    /// once it holds a value.
    Safe(Box<Expr>, Box<Expr>),
    /// The body of an arm with statements, `{ .. }` or `=> echo x`. A last
    /// expression is the arm's value.
    Block(Vec<Stmt>),
    Throw(Option<Box<Expr>>),
    Catch(Box<Expr>, Option<String>, Box<Expr>),
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// `/users/:user<int>`: the pattern a library matches, `/users/:user`,
    /// and the type written on each segment.
    Route(String, Vec<Segment>),
    Fence {
        label: String,
        start: usize,
        /// Where `body` starts.
        from: usize,
        /// The lines as the file has them, so that positions in it are the
        /// file's. The value of the block is `block_text` of it.
        body: String,
        /// The whitespace before the closing fence.
        indent: Box<str>,
        /// The type written after `json` on the fence line, and where.
        shape: Option<Box<(String, usize, usize)>>,
    },
    Interpolate(Vec<Expr>),
    Handle(String),
    Duration(String),
    Money(String),
    /// A regular expression as written, with its slashes and flags.
    Regex(String),
    Name(String),
    List(Vec<Expr>),
    /// The second list holds where each key was written, and is empty for a
    /// map the compiler built.
    Map(Vec<(String, Expr)>, Vec<(usize, usize)>),
    /// `parallel { name: value }`. The operand is the `Map` of its entries.
    Parallel(Box<Expr>),
    /// `spawn work()`, the value of a `let`.
    Spawn(Box<Expr>),
    /// `await name`, of a name that `spawn` gave.
    Await(Box<Expr>),
    Unary(String, Box<Expr>),
    Binary(Box<Expr>, String, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Property(Box<Expr>, String, bool, usize), // optional access, byte offset of name
    Method(Box<Expr>, String, Vec<Arg>, usize), // byte offset of method name
    Call(Box<Expr>, Vec<Arg>),
    Scope(Box<Expr>, Vec<Arg>, Vec<Child>),
    Index(Box<Expr>, Box<Expr>),
    /// A function value: `fn(x) => x * 2` or the shorthand `.name`, whose
    /// single parameter is the implicit `#it`.
    Fn(Box<Function>),
    /// Built only by `view` lowering, never by the parser. The alias names the
    /// view library whose sealed `Html` and escapers it uses.
    Markup(Markup, String, Box<Expr>),
}

/// One `:name<Type>` of a route literal, spanning from `:` to `>`.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub name: String,
    pub ty: String,
    pub start: usize,
    pub end: usize,
}

impl Expr {
    /// The path text of a string or a route literal.
    pub(crate) fn path(&self) -> Option<&str> {
        match &self.kind {
            E::Str(path) | E::Route(path, _) => Some(path),
            _ => None,
        }
    }
}

/// Read a route literal token at byte `at`.
fn route(text: &str, at: usize) -> Result<E> {
    let ident = |s: &str| {
        s.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && s.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    let (mut pattern, mut segments, mut from) = (String::new(), vec![], at + 1);
    for part in text[1..].split('/') {
        let (start, end) = (from, from + part.len());
        from = end + 1;
        pattern.push('/');
        let Some(param) = part.strip_prefix(':') else {
            if part.contains([':', '*', '<', '>']) {
                return Err(diagnostic_at(
                    "KS_SYNTAX",
                    text!("A route segment is fixed text or a whole :name<Type>"),
                    start,
                    end,
                ));
            }
            pattern.push_str(part);
            continue;
        };
        let (name, ty) = param.split_once('<').unwrap_or((param, ""));
        let bare = name.strip_suffix('*').unwrap_or(name);
        if ty.is_empty() && ident(bare) && !param.contains('<') {
            return Err(diagnostic_at(
                "KS_ROUTE_PARAM",
                text!("Give the segment a type, such as :user<int>"),
                start,
                end,
            ));
        }
        let ty = ty.strip_suffix('>').filter(|t| t.split('.').all(ident));
        let Some(ty) = ty.filter(|_| ident(bare)) else {
            return Err(diagnostic_at(
                "KS_SYNTAX",
                text!("A route segment is fixed text or a whole :name<Type>"),
                start,
                end,
            ));
        };
        pattern.push(':');
        pattern.push_str(name);
        segments.push(Segment {
            name: bare.into(),
            ty: ty.into(),
            start,
            end,
        });
    }
    Ok(E::Route(pattern, segments))
}

/// What [`E::Markup`] does with its value.
#[derive(Clone, Debug, PartialEq)]
pub enum Markup {
    /// Retype a string built from fence literals and escaped slots as `Html`.
    Seal,
    /// Element text. `Html` passes unchanged, anything else is escaped.
    Text,
    /// A `title` or `textarea` slot, or a quoted or unquoted attribute.
    Attribute,
    /// The first slot of a URL, with the attribute, the literal after it and
    /// the source that opens the attribute, such as `href="`.
    Url(Box<(String, String, String)>),
    /// A later URL slot.
    Path,
    /// A number in an attribute.
    Number,
    /// One number, colour or word of a CSS value.
    Css,
    /// One name in a same-origin path that loads a script or a style.
    Asset,
    /// A value about to be written as JSON for the page. Checked like a route
    /// handler's result.
    Data,
    /// JSON text the compiler still has to escape.
    Json,
    /// A form's hidden fields, which only `Html` can hold.
    Fields,
    /// The value of a `k:page`, which is what the library's `page` takes.
    Page,
    /// The posted inputs of a component action. The node's name is the record
    /// that declares them, not a view library.
    #[cfg(feature = "host")]
    Input,
    /// How many bytes the files of the record of this name may hold, or 0.
    #[cfg(feature = "host")]
    Files(String),
    /// The kind of a control, for the input of this name in this record, whose
    /// type it has to fit.
    #[cfg(feature = "host")]
    Fits(Box<(String, String)>),
    /// What a page sends back as text: the value of an action's input, or what
    /// a control shows.
    Given,
    /// The value of the component field of this name as the JSON that the page
    /// keeps. `true` when an action or a control is known to change it, so that
    /// a type that cannot leave the server is an error here.
    #[cfg(feature = "host")]
    Keep(String, bool),
    /// A value that the page passed to a component, or what these properties of
    /// it lead to, such as `issue.id`. It is signed and never written.
    #[cfg(feature = "host")]
    Passed(String),
    /// What names the record that this field of a component holds or points to:
    /// the value of `id` or `orderId`, or the `id` of the record. Else null.
    #[cfg(feature = "host")]
    Names(String),
    /// A part that the compiler wrote for the component that the first item of
    /// the list names, called with the rest.
    #[cfg(feature = "host")]
    Part(&'static str),
    /// `on:done.Row.more`: the name of that component, once it has this action
    /// with these inputs, for the named action that listens. In a box, because
    /// every expression is as large as the largest kind.
    #[cfg(feature = "host")]
    Told(Box<Told>),
}

/// The action, its inputs, and the action that listens.
#[cfg(feature = "host")]
pub type Told = (String, Vec<(String, bool)>, String);

// Reading nested source takes stack for each level, and Windows gives the main
// thread 1 MiB. A larger part belongs in a box.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Markup>() <= 48);

/// The parameter of a shorthand callback such as `.active` or `->trim()`.
pub const IMPLICIT: &str = "#it";
/// The call inside the generated check of a stored value: a value and a type.
/// No source can write its name.
pub(crate) const FITS_CALL: &str = "#fits";

#[derive(Clone, Debug, PartialEq)]
pub struct Modifier {
    pub name: String,
    pub args: Vec<Arg>,
    pub start: usize,
    pub end: usize,
}

impl Modifier {
    /// `by: .author` on a field, as opposed to the flag `unique`.
    pub(crate) fn option(&self) -> bool {
        !self.args.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Child {
    pub modifiers: Vec<Modifier>,
    pub property: Option<(usize, String)>,
    pub method: Option<Box<Function>>,
    /// The method was written `action name(..)`: a page may call it.
    pub action: bool,
    /// The method was written `computed name(..): T`: a derived read.
    pub computed: bool,
    /// `look ui => ..`: how a component is drawn for the library imported
    /// under this name. The body is in `body`.
    pub look: bool,
    /// A `rule` line of the record the block declares.
    pub rule: Option<Box<StructRule>>,
    pub children: Option<Vec<Child>>,
    pub name: String,
    pub args: Vec<Arg>,
    pub body: Option<Vec<Stmt>>,
    pub start: usize,
    pub end: usize,
}

impl Child {
    pub(crate) fn new(name: String, start: usize, end: usize) -> Self {
        Self {
            name,
            start,
            end,
            args: vec![],
            modifiers: vec![],
            body: None,
            property: None,
            method: None,
            action: false,
            computed: false,
            look: false,
            rule: None,
            children: None,
        }
    }

    // A call in a handler remains an expression until a library contract
    // establishes that the surrounding body is a group of children.
    pub fn from_statement(stmt: &Stmt) -> Option<Self> {
        let S::Expr(expr) = &stmt.kind else {
            return None;
        };
        let mut expr = expr;
        let mut modifiers = vec![];
        while let E::Method(receiver, name, args, start) = &expr.kind {
            modifiers.push(Modifier {
                name: name.clone(),
                args: args.clone(),
                start: *start,
                end: expr.end,
            });
            expr = receiver;
        }
        modifiers.reverse();
        let (target, args, nested) = match &expr.kind {
            E::Call(target, args) => (target, args, None),
            E::Scope(target, args, children) => (target, args, Some(children.clone())),
            _ => return None,
        };
        let E::Name(name) = &target.kind else {
            return None;
        };
        // The word of a child is its own, also where a bundle has a member of
        // that name.
        let name = name.rsplit('.').next().unwrap_or(name);
        let mut child = Self::new(name.to_owned(), stmt.start, stmt.end);
        child.modifiers = modifiers;
        child.args = args.clone();
        child.children = nested;
        Some(child)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    pub label: Option<String>,
    // Bare flags stay Name or Unary("not", Name) until signature resolution.
    pub value: Expr,
    pub start: usize,
    pub end: usize,
}

impl Arg {
    /// A synthetic name spans a bare identifier. Literal strings include quotes.
    pub fn implicit_name(&self) -> Option<&str> {
        match &self.value.kind {
            E::Str(name) if self.label.is_none() && self.end - self.start == name.len() => {
                Some(name)
            }
            _ => None,
        }
    }
}

type Result<T> = std::result::Result<T, Value>;

pub(crate) const LIMIT: usize = 48;

/// The closed F19 attribute set. There are no user-defined attributes.
pub(crate) const ATTRIBUTES: [&str; 9] = [
    "example",
    "deprecated",
    "see",
    "category",
    "experimental",
    "internal",
    "throws",
    "only",
    "cases",
];

/// Whether a type is written as the `Html` of a view library: `view.Html`, or
/// `web.view.Html` through a bundle.
pub(crate) fn view_html(ty: &str) -> bool {
    ty.strip_suffix("view.Html")
        .is_some_and(|from| from.is_empty() || from.ends_with('.'))
}

/// Every line of a block that holds text is indented at least as the closing
/// fence is.
fn under_indented(body: &str, indent: &str, from: usize) -> Result<()> {
    let mut at = from;
    for line in body.split('\n') {
        let text = line.trim_end_matches('\r');
        if !text.trim_start_matches([' ', '\t']).is_empty() && !text.starts_with(indent) {
            let mut error = diagnostic_at(
                "KS_SYNTAX",
                text!("This line is indented less than the closing fence of its block"),
                at,
                at + text.len(),
            );
            error["help"] = json!(
                "Move the closing fence to the start of its line, which keeps the text as it was. A library written before this rule has a newer release: kscript update, then kscript lib update."
            );
            return Err(error);
        }
        at += line.len() + 1;
    }
    Ok(())
}

/// The value of a block: its lines without the indentation of the closing
/// fence, joined by LF. A line of only spaces and tabs that does not have that
/// indentation is empty.
pub(crate) fn block_text<'a>(body: &'a str, indent: &str) -> Cow<'a, str> {
    if indent.is_empty() && !body.contains('\r') {
        return Cow::Borrowed(body);
    }
    let mut text = String::with_capacity(body.len());
    for (number, line) in body.split('\n').enumerate() {
        if number > 0 {
            text.push('\n');
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        // Only a line of spaces and tabs is without the indentation here.
        text.push_str(line.strip_prefix(indent).unwrap_or_default());
    }
    text.into()
}

/// The label, body offset and body of a function whose whole body returns one
/// labelled fence, such as `fn page() => ```html …```. A function that says it
/// returns `view.Html` may have `let` lines first.
pub(crate) fn returned_fence(f: &Function) -> Option<(&str, usize, &str, &str)> {
    let (last, first) = f.body[prefix_count(f)..].split_last()?;
    let S::Return(Some(value)) = &last.kind else {
        return None;
    };
    if !first.is_empty()
        && (!f.result.as_deref().is_some_and(view_html) || first.iter().any(|s| local(s).is_none()))
    {
        return None;
    }
    match &value.kind {
        E::Fence {
            label,
            from,
            body,
            indent,
            ..
        } if f.builder.is_none() && f.generic.is_none() => Some((label, *from, body, indent)),
        _ => None,
    }
}

/// The name a `let` line declares.
pub(crate) fn local(s: &Stmt) -> Option<&str> {
    match &s.kind {
        S::Bind { mode, name, .. } if mode == "let" => Some(name),
        S::Lambda(name, _) => Some(name),
        _ => None,
    }
}

/// How many `->can` guards lead a function body.
pub(crate) fn guard_count(f: &Function) -> usize {
    f.body
        .iter()
        .take_while(|s| matches!(s.kind, S::Guard(..)))
        .count()
}

/// The policies of a function's `->can` guards, as written.
pub(crate) fn guard_names(f: &Function) -> Vec<String> {
    f.body
        .iter()
        .take(prefix_count(f))
        .filter_map(|s| match &s.kind {
            S::Guard(policy, _) => match &policy.kind {
                E::Name(name) => Some(name.clone()),
                E::Property(base, name, ..) => match &base.kind {
                    E::Name(alias) => Some(format!("{alias}.{name}")),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// How many `->can` guards and add-ons lead a function body.
pub(crate) fn prefix_count(f: &Function) -> usize {
    f.body
        .iter()
        .take_while(|s| matches!(s.kind, S::Guard(..) | S::Apply(..)))
        .count()
}

/// An exported named block. Imported files cannot execute top-level code, so
/// it constructs a fresh value per call. The loader links its result to the
/// block type.
fn factory(name: String, value: Expr) -> Function {
    Function {
        builder: None,
        generic: None,
        name,
        export: true,
        params: vec![],
        result: None,
        body: vec![Stmt {
            start: value.start,
            end: value.end,
            kind: S::Return(Some(value)),
        }],
    }
}

/// Whether `value` is the block that declares `name`, as `route name(…) {}` is.
fn declares(value: &Expr, name: &str) -> bool {
    matches!(&value.kind, E::Scope(_, args, _)
        if matches!(args.first().map(|a| &a.value.kind), Some(E::Str(s)) if s == name))
}

// Attributes and `///` docs describe declarations only.
fn documented(kind: &S) -> bool {
    match kind {
        S::Fn(_) | S::Lambda(..) | S::Type(_) | S::Constant { .. } => true,
        S::Bind { mode, value, .. } => mode == "const" || matches!(value.kind, E::Scope(..)),
        _ => false,
    }
}

/// F17: each child of a top-level `app { … }` block with its span, literal
/// path and hidden import alias. The loader checks the listing itself.
#[cfg(feature = "lsp")]
pub(crate) fn app_listing(stmt: &Stmt) -> Option<Vec<(std::ops::Range<usize>, String, String)>> {
    let S::Expr(e) = &stmt.kind else { return None };
    let E::Scope(target, _, children) = &e.kind else {
        return None;
    };
    if !matches!(&target.kind, E::Name(n) if n == "bootstrap") {
        return None;
    }
    Some(
        children
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let path = match c.args.first().map(|a| &a.value.kind) {
                    Some(E::Str(s)) => s.clone(),
                    _ => String::new(),
                };
                (c.start..c.end, path, app_alias(&c.name, i))
            })
            .collect(),
    )
}

#[cfg(feature = "host")]
/// The pseudo-child an `app` block lowers each routes file to (F17): its
/// children compile in the module named by its integer argument.
pub(crate) const APP_MODULE: &str = "#module";

#[cfg(feature = "host")]
/// A child whose children compile in module `module` (F17 `app` blocks).
pub(crate) fn module_child(
    module: usize,
    children: Vec<Child>,
    (start, end): (usize, usize),
) -> Child {
    let mut child = Child::new(APP_MODULE.into(), start, end);
    child.args = vec![Arg {
        label: None,
        start,
        end,
        value: Expr {
            kind: E::Int(module as i64),
            start,
            end,
        },
    }];
    child.children = Some(children);
    child
}

#[cfg(any(feature = "host", feature = "lsp"))]
/// The hidden import alias of the `i`th `app` child: routes files are the
/// application (`#app`), policies files are ordinary modules (`#use`).
pub(crate) fn app_alias(child: &str, i: usize) -> String {
    format!("#{}{i}", if child == "routes" { "app" } else { "use" })
}

/// One shared constructor for diagnostics with a source span keeps each
/// failure site to a call instead of an inlined JSON object.
#[cold]
#[inline(never)]
pub(crate) fn diagnostic_at(code: &str, message: &str, start: usize, end: usize) -> Value {
    json!({"code":code,"message":message,"start":start,"end":end})
}

#[derive(Clone, Copy, Debug, Default)]
struct Token<'a> {
    text: &'a str,
    start: usize,
    end: usize,
    newline: bool,
    // Set by the grammar so e.g. calls and grouped expressions format differently.
    left: bool,
    right: bool,
    block: bool,
    statement: bool,
    // A route literal such as `/users/:user<int>`, lexed whole.
    route: bool,
    // A regular expression with its flags, such as `/[a-z]+/i`.
    pattern: bool,
    // A value without quotes after a written type, such as `1.2.3`.
    bare: bool,
}

/// A type made where it is written: a base and perhaps a pattern or members.
fn hidden_type(
    name: String,
    base: String,
    pattern: Option<String>,
    at: (usize, usize),
) -> Refinement {
    Refinement {
        sealed: false,
        export: false,
        members: vec![],
        optional: vec![],
        name,
        base,
        min: None,
        max: None,
        written: [None, None],
        one_of: false,
        fold: 0,
        with: vec![],
        requires: vec![],
        params: vec![],
        contract: vec![],
        error: false,
        pattern: pattern.map(|p| Box::new((p, String::new(), at.0, at.1))),
        choices: vec![],
        hidden: false,
        private: vec![],
        mapping: None,
        rules: vec![],
        asked: None,
        messages: vec![],
        tidy: None,
        check: None,
        spans: vec![],
        defaults: Vec::new(),
    }
}

/// How long the value without quotes at the start of `rest` is, when the type
/// written for it has one of that shape. Its shape must be unmistakable, so
/// that a name or a sum is never read as text.
fn bare(kind: &str, rest: &str) -> Option<usize> {
    if !matches!(
        kind,
        "string" | "email" | "semver" | "uuid" | "ip" | "cidr" | "date" | "datetime"
    ) {
        return None;
    }
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ')' | '}'))
        .unwrap_or(rest.len());
    let run = &rest[..end];
    // Each `#` of a shape is a digit, and each `x` a hex digit.
    let starts = |text: &str, shape: &str| {
        text.len() >= shape.len()
            && text.bytes().zip(shape.bytes()).all(|(c, s)| match s {
                b'#' => c.is_ascii_digit(),
                b'x' => c.is_ascii_hexdigit(),
                _ => c == s,
            })
    };
    let numbers = |text: &str, count: usize| {
        text.split('.').count() == count
            && text
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()))
    };
    let fits = match kind {
        "string" => run.split_once("://").is_some_and(|(scheme, more)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"+.-".contains(&c))
                && !more.is_empty()
        }),
        "email" => run.split_once('@').is_some_and(|(local, domain)| {
            local.starts_with(char::is_alphanumeric)
                && !local.contains(['"', '\'', '('])
                && domain.contains('.')
                && !domain.contains(['@', '"', '\'', '('])
        }),
        "semver" => numbers(run.split(['-', '+']).next().unwrap_or(run), 3),
        "uuid" => run.len() == 36 && starts(run, "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"),
        "ip" => numbers(run, 4),
        "cidr" => run
            .split_once('/')
            .is_some_and(|(host, bits)| numbers(host, 4) && numbers(bits, 1)),
        "date" => run.len() == 10 && starts(run, "####-##-##"),
        _ => starts(run, "####-##-##T"),
    };
    fits.then_some(end)
}

/// What a `/` is, which the tokens before it decide.
#[derive(Clone, Copy, PartialEq)]
enum Slash {
    Divides,
    /// Opens a pattern, because a value starts here.
    Pattern,
    /// After `(` or `,`: a route if it can be one, else a pattern.
    Route,
}

/// How far `->name(` has been read. A `.` or `?.` also makes the next word a
/// name.
#[derive(Clone, Copy, PartialEq)]
enum Chain {
    No,
    Dot,
    Arrow,
    Method,
}

impl Token<'_> {
    #[inline(never)]
    fn error(self, message: &str) -> Value {
        diagnostic_at("KS_SYNTAX", message, self.start, self.end)
    }
    fn word(self) -> bool {
        self.text
            .starts_with(|c: char| c.is_alphabetic() || c == '_')
    }
    fn comment(self) -> bool {
        self.text.starts_with("//") || self.text.starts_with("/*")
    }
}

// A cursor always points at the beginning of a UTF-8 scalar.
struct Lexer<'a> {
    source: &'a str,
    pos: usize,
    /// How much of `view Name(…) {` has just been read. A view block that
    /// then opens with `<` or a slot holds markup, not tokens.
    view: u8,
    parens: u32,
    slash: Slash,
    chain: Chain,
    /// Inside a `k:` tag, whose `/>` is not a pattern.
    tag: bool,
    /// The last four tokens, the latest last: `: T =` or `: T? =` allows a
    /// value without quotes.
    recent: [&'a str; 4],
}

/// The words that a value follows.
const BEFORE_VALUE: [&str; 5] = ["return", "echo", "not", "if", "while"];
/// These can be names too. They are words only after a value.
const BETWEEN_VALUES: [&str; 3] = ["in", "and", "or"];
/// No pattern is this long, so a missing slash is not looked for any further.
const LONGEST_PATTERN: usize = 2048;

/// Where the pattern that opens at `start` ends, before its flags.
fn closing_slash(source: &str, start: usize) -> Result<usize> {
    let mut class = None;
    let mut chars = source[start + 1..].char_indices();
    while let Some((i, c)) = chars.next() {
        let at = start + 1 + i;
        match c {
            '\n' | '\r' => break,
            _ if i > LONGEST_PATTERN => break,
            '\\' if chars.as_str().starts_with(['\n', '\r']) => break,
            '\\' => {
                chars.next();
            }
            '[' if class.is_none() => class = Some(at),
            ']' => class = None,
            '/' if class.is_none() => return Ok(at),
            _ => {}
        }
    }
    if let Some(at) = class
        && source[at..].lines().next().is_some_and(|s| s.contains('/'))
    {
        return Err(diagnostic_at(
            "KS_REGEX",
            text!("Close this [ with ]"),
            at,
            at + 1,
        ));
    }
    Err(diagnostic_at(
        "KS_SYNTAX",
        text!("Close this pattern with /"),
        start,
        start + 1,
    ))
}

fn letter_or(c: char, signs: &str) -> bool {
    c.is_alphanumeric() || signs.contains(c)
}

/// Whether the text behind a comma ends a pattern: `, b/)` would divide by
/// nothing.
fn closes(more: &str) -> bool {
    more.split_once('/').is_some_and(|(body, rest)| {
        body.trim_end().ends_with(|c| letter_or(c, ")]}_"))
            && !body.contains(['"', '\'', '`', '\n'])
            && rest.starts_with([')', ','])
    })
}

/// A name, or names joined with dots.
fn path(e: &Expr) -> bool {
    match &e.kind {
        E::Name(_) => true,
        E::Property(base, _, false, _) => path(base),
        _ => false,
    }
}
/// The pattern and the flags of a literal such as `/[a-z]+/i`.
pub(crate) fn pattern_parts(text: &str) -> Option<(&str, &str)> {
    let close = closing_slash(text, 0).ok()?;
    Some((&text[1..close], &text[close + 1..]))
}

/// Whether a path such as `/cat/` or `/a/i` reads as a pattern too.
pub(crate) fn path_pattern(path: &str) -> bool {
    // A wrong flag from another language is worth its own message.
    pattern_parts(path).is_some_and(|(_, flags)| flags.bytes().all(|b| b"imsxguy".contains(&b)))
}

/// The `view` state in which the next text may be markup.
const MARKUP: u8 = 5;

/// How the message of letters after a number ends.
const NOT_A_UNIT: &str = "is not a unit. Units are ms, s, m, h, d and w";

/// Mistakes in one token, after which the next can still be read.
const UNREADABLE: [&str; 4] = [
    "Unexpected character",
    NOT_A_UNIT,
    "Expected duration unit",
    "Expected handle name",
];

/// Whether the token is the markup of an unfenced view. No other token that
/// starts with `<` or `{` is longer than two bytes.
pub(crate) fn is_markup(token: &str) -> bool {
    // It keeps the indentation of its first line.
    let text = token.trim_start_matches([' ', '\t']);
    text.len() > 2 && text.starts_with(['<', '{'])
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str, pos: usize) -> Self {
        Self {
            source,
            pos,
            view: 0,
            parens: 0,
            slash: Slash::Pattern,
            chain: Chain::No,
            tag: false,
            recent: [""; 4],
        }
    }
    /// The same place in a text that begins with this one.
    #[cfg(all(feature = "host", feature = "ide"))]
    fn on<'b>(&self, source: &'b str) -> Lexer<'b> {
        Lexer {
            source,
            pos: self.pos,
            view: self.view,
            parens: self.parens,
            slash: self.slash,
            chain: self.chain,
            tag: self.tag,
            // Each token stands at the same place in the longer text.
            recent: self.recent.map(|text| {
                let at = (text.as_ptr() as usize).wrapping_sub(self.source.as_ptr() as usize);
                source.get(at..at.saturating_add(text.len())).unwrap_or("")
            }),
        }
    }
    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }
    fn token(&self, start: usize) -> Token<'a> {
        Token {
            text: &self.source[start..self.pos],
            start,
            end: self.pos,
            ..Token::default()
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.rest().starts_with(s) {
            self.pos += s.len();
            true
        } else {
            false
        }
    }
    fn advance(&mut self) -> Option<char> {
        let c = self.rest().chars().next()?;
        self.pos += c.len_utf8();
        Some(c)
    }
    fn take(&mut self, test: impl Fn(char) -> bool) {
        while self.rest().starts_with(&test) {
            self.advance();
        }
    }
    fn digit(&self) -> bool {
        self.rest()
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_digit)
    }
    fn number(&mut self) {
        self.take(|x| x.is_ascii_digit());
        if self.rest().starts_with('.')
            && self
                .rest()
                .as_bytes()
                .get(1)
                .is_some_and(u8::is_ascii_digit)
        {
            self.pos += 1;
            self.take(|x| x.is_ascii_digit());
        }
    }
    // Skip the character after a backslash. A `\u{...}` escape keeps its
    // braces, which never open an interpolation.
    fn escape(&mut self) {
        if self.eat("u{") {
            self.take(|x| x.is_ascii_hexdigit());
            self.eat("}");
        } else {
            self.advance();
        }
    }
    // Return the matching brace, ignoring braces inside strings or comments.
    // A string that runs off the line usually means the closing quote was
    // read as part of the expression, so report the brace that opened it.
    fn interpolation(&mut self, level: usize) -> Result<usize> {
        let open = self.pos - 1;
        // Tokens inside a slot say nothing about an enclosing view header.
        let state = (std::mem::take(&mut self.view), self.parens, self.chain);
        self.slash = Slash::Pattern;
        self.chain = Chain::No;
        let unclosed = || {
            diagnostic_at(
                "KS_SYNTAX",
                "Unclosed interpolation. Write \\{ for a literal brace",
                open,
                open + 1,
            )
        };
        let mut braces = 0;
        loop {
            let token = match self.next(level) {
                Err(e) if e["message"] == "Unterminated string" => return Err(unclosed()),
                // Text such as "{/name".
                Err(e) if e["start"] == open + 1 && e["code"] == "KS_SYNTAX" => {
                    return Err(unclosed());
                }
                token => token?,
            };
            match token.text {
                "" => return Err(unclosed()),
                "{" => braces += 1,
                "}" if braces == 0 => {
                    (self.view, self.parens, self.chain) = state;
                    return Ok(token.start);
                }
                "}" => braces -= 1,
                _ => {}
            }
        }
    }
    /// The next `>` outside brackets, or `None` when the header has none.
    fn angle(&mut self, level: usize) -> Result<Option<usize>> {
        let mut depth = 0usize;
        loop {
            // `/>` ends the tag only outside brackets.
            self.tag = depth == 0;
            let token = self.next(level)?;
            depth = match token.text {
                "" => return Ok(None),
                "(" | "[" | "{" => depth + 1,
                ")" | "]" | "}" => match depth.checked_sub(1) {
                    Some(depth) => depth,
                    None => return Ok(None),
                },
                ">" if depth == 0 => return Ok(Some(token.start)),
                _ => depth,
            };
        }
    }

    fn next(&mut self, level: usize) -> Result<Token<'a>> {
        let from = self.pos;
        // Some Windows editors begin a file with a byte order mark.
        if from == 0 && self.rest().starts_with('\u{feff}') {
            self.pos = '\u{feff}'.len_utf8();
        }
        self.take(char::is_whitespace);
        let start = self.pos;
        if let Some(length) = self.written_type().and_then(|kind| bare(kind, self.rest())) {
            self.pos += length;
            let token = Token {
                newline: self.source[from..start].contains(['\r', '\n']),
                bare: true,
                ..self.token(start)
            };
            self.follow(token);
            self.track(token);
            self.recent = [""; 4];
            return Ok(token);
        }
        let Some(c) = self.advance() else {
            return Ok(self.token(start));
        };
        if level > LIMIT {
            return Err(self.token(start).error(text!("Nesting limit exceeded")));
        }
        if self.view == MARKUP {
            self.pos = start;
            if self.markup_ahead() {
                self.view = 0;
                return self.markup(from, level);
            }
            self.pos = start + c.len_utf8();
        }
        let ident = |x: char| x.is_alphanumeric() || x == '_';
        let (mut route, mut pattern) = (false, false);
        if c == '/' && self.eat("/") {
            self.take(|x| x != '\n' && x != '\r');
        } else if c == '/' && self.eat("*") {
            let Some(n) = self.rest().find("*/") else {
                return Err(self.token(start).error("Missing */"));
            };
            self.pos += n + 2;
        } else if c == '/'
            && self.slash != Slash::Divides
            && !(self.tag && self.rest().starts_with('>'))
            // `</p>` in a place that takes no markup.
            && !self.source[..start].ends_with('<')
        {
            let path = match self.slash {
                Slash::Route => self.path_end(start)?,
                _ => (0, false),
            };
            route = path.1;
            self.pos = match closing_slash(self.source, start) {
                _ if route => path.0,
                Ok(close) => {
                    pattern = true;
                    self.pos = close + 1;
                    self.take(ident);
                    self.pos
                }
                // Not a route in any place, but its message says more.
                Err(error) if path.0 > start + 1 && error["code"] != "KS_REGEX" => {
                    route = true;
                    path.0
                }
                Err(_) if self.tag => start + 1,
                Err(error) => return Err(error),
            };
        } else if c == '`' && self.eat("``") {
            // A longer fence holds a shorter one: it ends with as many marks.
            self.take(|x| x == '`');
            let fence = &self.source[start..self.pos];
            // Keep the optional label and raw data together, without interpolation.
            let label = self.pos;
            self.take(|x| x.is_ascii_alphanumeric() || matches!(x, '_' | '-' | '.'));
            // The parser reads the type that may follow `json`.
            if &self.source[label..self.pos] == "json" && self.eat(" ") {
                self.take(|x| !matches!(x, '\r' | '\n'));
            }
            if !(self.eat("\n") || self.eat("\r\n")) {
                return Err(self
                    .token(start)
                    .error(text!("Expected newline after opening fence")));
            }
            let Some(end) = self.rest().find(fence) else {
                return Err(self.token(start).error(text!("Unterminated text block")));
            };
            self.pos += end + fence.len();
        } else if c == '"' || c == '\'' {
            loop {
                match self.advance() {
                    Some(x) if x == c => break,
                    Some('\\') => self.escape(),
                    Some('{') if c == '"' => {
                        self.interpolation(level + 1)?;
                    }
                    end @ (Some('\n' | '\r') | None) => {
                        // The text ends with its line, not on the next one.
                        let end = self.pos - usize::from(end.is_some());
                        let text = text!("Unterminated string");
                        return Err(diagnostic_at("KS_SYNTAX", text, start, end));
                    }
                    _ => {}
                }
            }
        } else if c == '@' {
            self.take(ident);
            if self.pos == start + 1 {
                return Err(self.token(start).error(text!("Expected handle name")));
            }
        } else if c.is_ascii_digit() {
            self.number();
            if matches!(self.rest().as_bytes(), [b'.', next, ..] if next.is_ascii_digit())
                && self.token(start).text.as_bytes().contains(&b'.')
            {
                self.take(|c| c.is_ascii_digit() || c == '.');
                return Err(self.token(start).error("A number has one decimal point"));
            }
            if self.rest().starts_with(['e', 'E']) {
                let checkpoint = self.pos;
                self.pos += 1;
                if !self.eat("-") {
                    self.eat("+");
                }
                if self.digit() {
                    self.take(|x| x.is_ascii_digit())
                } else {
                    self.pos = checkpoint
                }
            }
            while self.rest().starts_with(|x: char| x.is_ascii_alphabetic()) {
                let suffix = self.pos;
                self.take(|x| x.is_ascii_alphabetic());
                if !matches!(self.token(suffix).text, "ms" | "s" | "m" | "h" | "d" | "w") {
                    let text = ["`", self.token(suffix).text, "` ", NOT_A_UNIT].concat();
                    return Err(self.token(start).error(&text));
                }
                if !self.digit() {
                    break;
                }
                self.number();
                if !self.rest().starts_with(|x: char| x.is_ascii_alphabetic()) {
                    return Err(self.token(start).error(text!("Expected duration unit")));
                }
            }
        } else if self.source[start..].get(..4).is_some_and(money_literal) {
            self.pos += 2;
            self.number();
        } else if c.is_alphabetic() || c == '_' {
            self.take(ident);
        } else if "(){}[]+-*/%=!<>.:,;?|&".contains(c) {
            for op in [
                "..=", "===", "!==", "->", "=>", "**", "..", "?.", "??", "&&", "||", "==", "!=",
                "<=", ">=", "+=", "-=", "*=", "/=", "%=",
            ] {
                if self.source[start..].starts_with(op) {
                    self.pos = start + op.len();
                    break;
                }
            }
        } else {
            return Err(self.token(start).error(text!("Unexpected character")));
        }
        let token = Token {
            newline: self.source[from..start].contains(['\r', '\n']),
            route,
            pattern,
            ..self.token(start)
        };
        if !token.comment() {
            self.follow(token);
            self.track(token);
            let [_, b, c, d] = self.recent;
            self.recent = [b, c, d, token.text];
        }
        Ok(token)
    }

    /// The type that the tokens just read write for the value that comes.
    fn written_type(&self) -> Option<&'a str> {
        match self.recent {
            [_, ":", kind, "="] | [":", kind, "?", "="] => Some(kind),
            _ => None,
        }
    }

    /// The end of the path that starts here, and whether nothing but the end
    /// of an argument or of the line comes after it.
    fn path_end(&mut self, start: usize) -> Result<(usize, bool)> {
        let comment = |text: &str| text.starts_with("//") || text.starts_with("/*");
        while !comment(self.rest()) && self.rest().starts_with(|c| letter_or(c, "_-.~/:*<>")) {
            self.advance();
        }
        let rest = self.rest();
        // `/,\s*/` would be the route `/` and then nonsense.
        if let Some(more) = rest.strip_prefix(',')
            && (self.pos == start + 1
                && (more.starts_with("/)")
                    || more.starts_with("/,")
                    || more.trim_start().starts_with(['\\', '+', '*', '?', '|']))
                || closes(more))
        {
            return Err(self.token(start).error(text!(
                "Write \\, for the comma in this pattern, or name the pattern with let"
            )));
        }
        let after = rest.trim_start_matches([' ', '\t']);
        let ends = after.is_empty() || after.starts_with([',', ')', '\r', '\n']);
        Ok((self.pos, ends || comment(after)))
    }

    /// Says what a `/` after this token is.
    fn follow(&mut self, token: Token<'a>) {
        let chain = self.chain;
        self.chain = match token.text {
            "->" => Chain::Arrow,
            "." | "?." => Chain::Dot,
            _ if token.word() && chain == Chain::Arrow => Chain::Method,
            _ => Chain::No,
        };
        self.slash = match token.text {
            "(" if chain == Chain::Method => Slash::Pattern,
            "(" | "," => Slash::Route,
            ")" | "]" | "}" => Slash::Divides,
            _ if token.route || token.pattern => Slash::Divides,
            text if token.word() => {
                let after = self.slash == Slash::Divides && BETWEEN_VALUES.contains(&text);
                if chain == Chain::No && (after || BEFORE_VALUE.contains(&text)) {
                    Slash::Pattern
                } else {
                    Slash::Divides
                }
            }
            text if text.starts_with(|c: char| c.is_ascii_digit() || "\"'`@".contains(c)) => {
                Slash::Divides
            }
            _ => Slash::Pattern,
        };
    }

    /// Follow `view Name(…) {` through the tokens.
    fn track(&mut self, token: Token<'a>) {
        if self.view == 3 {
            match token.text {
                "(" => self.parens += 1,
                ")" => {
                    self.parens -= 1;
                    if self.parens == 0 {
                        self.view = 4;
                    }
                }
                "" => self.view = 0,
                _ => {}
            }
            return;
        }
        self.view = match (self.view, token.text) {
            (1, _) if token.word() && !token.newline => 2,
            (2, "(") => {
                self.parens = 1;
                3
            }
            (2 | 4, "{") => MARKUP,
            (_, "view") => 1,
            _ => 0,
        };
    }

    fn markup_ahead(&self) -> bool {
        let rest = self.rest().as_bytes();
        match rest.first() {
            Some(b'<') => true,
            Some(b'{') => opens_slot(&self.source[self.pos..]),
            _ => false,
        }
    }

    /// The markup of an unfenced view, as one token, up to the block's `}`.
    /// This only finds the end of the text and refuses any brace that could
    /// be read two ways. The view checker reads the text as it reads a fence.
    fn markup(&mut self, from: usize, level: usize) -> Result<Token<'a>> {
        let source = self.source;
        let first = self.pos;
        // The first line keeps its indentation, as a fence does.
        let start = source[from..first]
            .rfind('\n')
            .map_or(first, |n| from + n + 1);
        let close = loop {
            let at = self.pos;
            let rest = self.rest();
            let Some(c) = rest.chars().next() else {
                return Err(diagnostic_at(
                    "KS_SYNTAX",
                    "Expected } to close this view, or a { in it is still open",
                    first,
                    first + 1,
                ));
            };
            match c {
                '}' => break at,
                '{' => self.markup_slot(level)?,
                '\\' if rest[1..].starts_with('{') => self.pos += 2,
                '<' => self.markup_tag(level)?,
                _ => self.pos += c.len_utf8(),
            }
        };
        let body = &source[start..close];
        let line = body.rfind('\n');
        let after = source[close + 1..]
            .split('\n')
            .next()
            .unwrap_or_default()
            .trim();
        let alone = source[from..close].contains('\n')
            && line.is_none_or(|n| !body[n + 1..].trim().is_empty())
            || !(after.is_empty() || ["}", ";", "//", "/*"].iter().any(|s| after.starts_with(s)))
            || source[close + 1..].trim_start().starts_with('<');
        if alone {
            return Err(diagnostic_at(
                "KS_VIEW",
                "Write &#125; for a } in view text. The } that closes a view ends its line",
                close,
                close + 1,
            ));
        }
        let text = body.trim_end_matches([' ', '\t']);
        let text = text
            .strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
            .unwrap_or(text);
        self.pos = start + text.len();
        Ok(Token {
            newline: source[from..first].contains(['\r', '\n']),
            ..self.token(start)
        })
    }

    /// The `{…}` of a slot in markup. Any other `{` is refused.
    fn markup_slot(&mut self, level: usize) -> Result<()> {
        let at = self.pos;
        if !opens_slot(self.rest()) {
            return Err(diagnostic_at(
                "KS_VIEW",
                "Write &#123; for a literal { in an unfenced view",
                at,
                at + 1,
            ));
        }
        self.pos += 1;
        // A slot may itself hold a view block, so nesting counts.
        self.interpolation(level + 1)?;
        Ok(())
    }

    /// A comment, `k:` tag or HTML tag at `<`, or a `<` that opens nothing.
    fn markup_tag(&mut self, level: usize) -> Result<()> {
        let start = self.pos;
        let rest = self.rest();
        let unclosed = |message| diagnostic_at("KS_VIEW", message, start, start + 1);
        if let Some(body) = rest.strip_prefix("<!--") {
            let end = if body.starts_with('>') {
                1
            } else if body.starts_with("->") {
                2
            } else {
                // One forward scan, so many comments stay linear.
                let bytes = body.as_bytes();
                (0..bytes.len())
                    .find_map(|n| {
                        let tail = &bytes[n..];
                        if tail.starts_with(b"-->") {
                            Some(n + 3)
                        } else {
                            tail.starts_with(b"--!>").then_some(n + 4)
                        }
                    })
                    .ok_or_else(|| unclosed(text!("A comment is not closed")))?
            };
            self.pos += 4 + end;
            return Ok(());
        }
        let closing = rest[1..].starts_with('/');
        let tail = &rest[1 + usize::from(closing)..];
        if !tail.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!' || c == '?') {
            self.pos += 1;
            return Ok(());
        }
        if tail.starts_with("k:") || tail.starts_with("K:") {
            let after = start + rest.len() - tail.len() + 2;
            let end = Lexer::new(self.source, after)
                .angle(level + 1)?
                .ok_or_else(|| unclosed(text!("Expected > to close this k: tag")))?;
            self.pos = end + 1;
            let raw = !closing && self.source[after..end].trim() == "raw";
            if raw {
                let len = self
                    .rest()
                    .find("</k:raw>")
                    .ok_or_else(|| unclosed(text!("k:raw is not closed")))?;
                self.pos += len;
            }
            return Ok(());
        }
        let name: String = tail
            .chars()
            .take_while(|c| !c.is_ascii_whitespace() && !matches!(c, '/' | '>'))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        self.pos += 1;
        let mut quote = None;
        loop {
            let rest = self.rest();
            let Some(c) = rest.chars().next() else {
                return Err(unclosed(text!("A tag is not closed")));
            };
            match c {
                '{' if opens_slot(rest) => {
                    self.markup_slot(level)?;
                    continue;
                }
                '\\' if rest[1..].starts_with('{') => self.pos += 1,
                '{' | '}' => {
                    let at = self.pos;
                    return Err(diagnostic_at(
                        "KS_VIEW",
                        text!("Write &#123; or &#125; for a brace inside a tag"),
                        at,
                        at + 1,
                    ));
                }
                '>' if quote.is_none() => break,
                '"' | '\'' if quote == Some(c) => quote = None,
                // A quote opens a value only after `=`.
                '"' | '\''
                    if quote.is_none()
                        && self.source[start..self.pos].trim_end().ends_with('=') =>
                {
                    quote = Some(c)
                }
                _ => {}
            }
            self.pos += self.rest().chars().next().map_or(0, char::len_utf8);
        }
        self.pos += 1;
        if closing || !["script", "style", "xmp", "iframe", "noembed", "noframes"].contains(&&*name)
        {
            return Ok(());
        }
        // A brace here is code, and could as well close the view.
        let body = self.rest().as_bytes();
        let end = format!("</{name}");
        let mut len = 0;
        while len < body.len()
            && !body[len..]
                .get(..end.len())
                .is_some_and(|w| w.eq_ignore_ascii_case(end.as_bytes()))
        {
            if matches!(body[len], b'{' | b'}') {
                let at = self.pos + len;
                return Err(diagnostic_at(
                    "KS_VIEW",
                    text!("Braces in <style> or <script> need the fenced ```html form"),
                    at,
                    at + 1,
                ));
            }
            len += 1;
        }
        self.pos += len;
        Ok(())
    }
}

/// Whether `text` opens a text block of HTML, with three or more marks.
fn html_fence(text: &str) -> bool {
    text.starts_with("```") && text.trim_start_matches('`').starts_with("html")
}

/// Whether `text` starts with `{` and a name, which opens a slot.
fn opens_slot(text: &str) -> bool {
    text.strip_prefix('{')
        // The same names as the view checker's.
        .is_some_and(|t| t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
}

/// The members of an enum: enough for every country, currency or time zone.
const MOST_MEMBERS: usize = 4096;

fn record_limit(token: &Token<'_>, members: usize, name: &str) -> Result<()> {
    if members > 256 || name.len() > 128 {
        let mut error = token.error(text!(
            "A record has at most 256 fields, each name at most 128 bytes"
        ));
        error["limit"] = json!(if members > 256 { 256 } else { 128 });
        return Err(error);
    }
    Ok(())
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token<'a>>,
    comments: Vec<Token<'a>>,
    at: usize,
    depth: usize,
    height: usize,
    clause: bool,
    condition: bool,
    // Where the condition of a `throw if` starts, while it is read.
    fields_follow: Option<usize>,
    // The next `match` is a line of its own.
    alone: bool,
    allow_assert: bool,
    // The formatter accepts retired spellings, such as `&&` and a split
    // function arrow, so that it can rewrite them.
    legacy: bool,
    // The next `fn` starts an anonymous function value.
    anonymous: bool,
    // The next atom is the implicit receiver of a shorthand callback.
    implicit: bool,
    // The names of the file's `export { … }` lists, with their spans.
    listed: Vec<(String, usize, usize)>,
    // Records whose constructor stays private when the record is listed.
    plain_records: Vec<String>,
    // A record body may write a method without a body, and the last
    // function parsed had none.
    bodyless_ok: bool,
    bodyless: bool,
    /// The method of a contract being read has `?` after its name.
    maybe: bool,
    // Payload records a tagged enum lowers to, appended after the enum.
    variants: Vec<Stmt>,
    // Token index just past the braced body of the latest statement or
    // function. An arrow body clears it, even when it ends in a brace.
    braced: usize,
    // Every mistake so far, when the parser goes on after one.
    faults: Option<Vec<Value>>,
    // A bracket or text is still open, so what follows says nothing.
    stopped: bool,
    // Text that is still open was cut off, or a mistake can have taken the end
    // of a block. A file that ends too early then follows from that.
    unclosed: bool,
}
impl<'a> Parser<'a> {
    fn new(source: &'a str, start: usize, depth: usize) -> Result<Self> {
        Self::read(source, start, depth, None)
    }
    fn read(
        source: &'a str,
        start: usize,
        depth: usize,
        mut faults: Option<Vec<Value>>,
    ) -> Result<Self> {
        let mut lexer = Lexer::new(source, start);
        let mut tokens = Vec::new();
        let mut comments = Vec::new();
        let mut newline = false;
        let mut unclosed = false;
        loop {
            let mut t = match (lexer.next(depth), &mut faults) {
                (Err(e), Some(faults)) => {
                    let from = e["start"].as_u64().unwrap_or_default() as usize;
                    // A bad character or number ends where the lexer stopped.
                    // Anything else is text that is still open.
                    let text = e["message"].as_str().unwrap_or_default();
                    let ends = UNREADABLE.iter().any(|m| text.ends_with(m));
                    faults.push(e);
                    if ends {
                        lexer.token(from)
                    } else {
                        let line = source[..from].rfind('\n').map_or(0, |n| n + 1);
                        unclosed = true;
                        tokens.retain(|t: &Token<'_>| t.start < line);
                        Token {
                            start: line,
                            end: line,
                            ..Token::default()
                        }
                    }
                }
                (t, _) => t?,
            };
            if tokens.len() + comments.len() >= 150_000 {
                return Err(t.error(text!("Token budget exceeded")));
            }
            if t.comment() {
                comments.push(t);
                newline |= t.newline || t.text.contains(['\r', '\n']);
            } else {
                t.newline |= newline;
                newline = false;
                tokens.push(t);
                if t.text.is_empty() {
                    break;
                }
            }
        }
        Ok(Self {
            source,
            tokens,
            comments,
            at: 0,
            depth,
            height: 0,
            clause: false,
            condition: false,
            fields_follow: None,
            alone: false,
            allow_assert: true,
            legacy: false,
            anonymous: false,
            implicit: false,
            listed: Vec::new(),
            plain_records: Vec::new(),
            bodyless_ok: false,
            bodyless: false,
            maybe: false,
            variants: Vec::new(),
            braced: usize::MAX,
            faults,
            stopped: false,
            unclosed,
        })
    }
    fn peek(&self) -> Token<'a> {
        self.tokens[self.at]
    }
    fn text(&self) -> &'a str {
        self.peek().text
    }
    fn ahead(&self, n: usize) -> &'a str {
        self.tokens.get(self.at + n).map_or("", |t| t.text)
    }
    fn end(&self) -> usize {
        self.tokens[self.at - 1].end
    }
    fn bump(&mut self) -> Token<'a> {
        let t = self.peek();
        if !t.text.is_empty() {
            self.at += 1
        }
        t
    }
    fn take(&mut self, s: &str) -> bool {
        if self.text() == s {
            self.bump();
            true
        } else {
            false
        }
    }
    fn need(&mut self, s: &str) -> Result<()> {
        if self.take(s) {
            Ok(())
        } else {
            Err(self.peek().error(&format!("Expected {s}")))
        }
    }
    fn name(&mut self) -> Result<String> {
        if !self.peek().word()
            || matches!(
                self.text(),
                "true"
                    | "false"
                    | "null"
                    | "not"
                    | "let"
                    | "var"
                    | "const"
                    | "if"
                    | "else"
                    | "while"
                    | "for"
                    | "fn"
                    | "break"
                    | "continue"
                    | "return"
                    | "echo"
                    | "export"
                    | "import"
                    | "catch"
                    | "finally"
            )
        {
            let word = self.text();
            let mut error = self.peek().error("Expected a name");
            if self.peek().word() {
                error = self.peek().error(&format!(
                    "`{word}` is a reserved word, so it names nothing here"
                ));
                error["reserved"] = json!(word);
            }
            Err(error)
        } else {
            Ok(self.bump().text.to_owned())
        }
    }
    // After `.` and in an enum's list every word is a name, so a member may be
    // called `not` or `for`.
    fn member_name(&mut self) -> Result<String> {
        match self.peek().word() {
            true => Ok(self.bump().text.to_owned()),
            false => self.name(),
        }
    }
    // A capitalised word in `catch` filters by type, so a type name must
    // start with a capital letter.
    fn type_name(&mut self) -> Result<String> {
        let token = self.peek();
        let name = self.name()?;
        if !name.starts_with(char::is_uppercase) {
            return Err(diagnostic_at(
                "KS_NAMING",
                text!("Start a type name with a capital letter"),
                token.start,
                token.end,
            ));
        }
        Ok(name)
    }
    fn enter(&mut self) -> Result<()> {
        if self.depth >= LIMIT {
            return Err(self.peek().error(text!("Nesting limit exceeded")));
        }
        self.depth += 1;
        Ok(())
    }
    fn statements(&mut self, top: bool) -> Result<Vec<Stmt>> {
        let mut result = vec![];
        while !self.text().is_empty() && (top || self.text() != "}") {
            let (from, depth, height) = (self.at, self.depth, self.height);
            let flags = (self.clause, self.condition, self.allow_assert);
            if let Err(e) = self.next_statement(top, &mut result) {
                if self.faults.is_none() {
                    return Err(e);
                }
                (self.depth, self.height) = (depth, height);
                (self.clause, self.condition, self.allow_assert) = flags;
                (self.anonymous, self.implicit, self.bodyless_ok) = (false, false, false);
                self.recover(from, top, e);
            }
        }
        if top && self.faults.as_ref().is_none_or(Vec::is_empty) {
            self.export_listed(&mut result)?;
            derive::finish(&mut result);
            method_or_function(&result)?;
        }
        Ok(result)
    }
    fn next_statement(&mut self, top: bool, result: &mut Vec<Stmt>) -> Result<()> {
        self.tokens[self.at].statement = true;
        let attributed = top && self.attributes()?;
        if top && self.text() == "export" && self.ahead(1) == "{" {
            if attributed {
                return Err(self.attribute_error(text!("Attributes must precede a declaration")));
            }
            self.export_list()?;
        } else if top && self.record_ahead() {
            self.class(result, None)?;
        } else {
            let stmt = self.statement(top)?;
            if attributed && !documented(&stmt.kind) {
                return Err(diagnostic_at(
                    "KS_ATTRIBUTE",
                    text!("Attributes must precede a declaration"),
                    stmt.start,
                    stmt.end,
                ));
            }
            result.push(stmt);
        }
        // Types made inside a statement belong to the file, also when it is a
        // record and the last one.
        if top {
            result.append(&mut self.variants);
        }
        if !self.take(";") && !self.peek().newline && !matches!(self.text(), "" | "}") {
            let message = match self.text() == "as" && self.ahead(1) == "set" {
                true => text!(
                    "There is no `as set`: give the value a set type, as in let ids: set<int> = list"
                ),
                false => text!("Expected a newline or ;"),
            };
            return Err(self.peek().error(message));
        }
        Ok(())
    }
    /// Keeps a mistake and moves to the next statement: the first line after
    /// it that starts no deeper than the statement that failed, outside any
    /// bracket the statement opened.
    #[cold]
    fn recover(&mut self, from: usize, top: bool, e: Value) {
        let failed = self.at;
        let source = self.source;
        let e = at_unfinished_line(e, &self.tokens, source);
        let column = |t: Token<'_>| t.start - source[..t.start].rfind('\n').map_or(0, |n| n + 1);
        let deepest = column(self.tokens[from]);
        let faults = self.faults.as_mut().expect("checked by the caller");
        // What a mistake left behind is not another one: the bracket that no
        // longer closes anything, or the end of a text that is still open.
        let left = match self.tokens[failed].text {
            "" => self.unclosed,
            ")" | "]" | "}" => !faults.is_empty() && failed == from,
            _ => false,
        } || faults.iter().any(|known| known["start"] == e["start"]);
        if !self.stopped && !left {
            faults.push(e);
        }
        self.unclosed |= !top;
        let mut depth = 0;
        self.at = from;
        loop {
            let t = self.peek();
            match t.text {
                "" => {
                    self.stopped |= depth > 0;
                    return;
                }
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" if depth > 0 => depth -= 1,
                "}" if !(top || t.newline && column(t) >= deepest) => return,
                "else" | "catch" | "finally" | "and" | "or" | "in" | "by" => {}
                _ if depth == 0
                    && self.at > from
                    && self.at >= failed
                    && t.newline
                    && column(t) <= deepest
                    && (t.word() || t.text.starts_with('@')) =>
                {
                    return;
                }
                _ => {}
            }
            self.at += 1;
        }
    }
    /// `export { a, b }`. The declarations it names are marked once the whole
    /// file is read, so the list may come before or after them.
    fn export_list(&mut self) -> Result<()> {
        self.bump();
        self.need("{")?;
        loop {
            let t = self.peek();
            let name = self.name()?;
            if self.listed.iter().any(|(n, ..)| *n == name) {
                return Err(diagnostic_at(
                    "KS_DUPLICATE",
                    text!("This name is already exported"),
                    t.start,
                    t.end,
                ));
            }
            self.listed.push((name, t.start, t.end));
            if !self.take(",") || self.text() == "}" {
                break;
            }
        }
        self.need("}")
    }
    /// Mark each listed declaration as exported. A list names declarations of
    /// its own file.
    fn export_listed(&mut self, stmts: &mut [Stmt]) -> Result<()> {
        for (name, start, end) in std::mem::take(&mut self.listed) {
            let (mut found, mut repeated, mut private) = (false, false, false);
            for stmt in stmts.iter_mut() {
                // A named block, view or constant that is not exported yet
                // takes the form its `export` spelling parses to.
                let replace = match &mut stmt.kind {
                    S::Fn(f) if f.name == name => {
                        repeated |= f.export;
                        f.export = !self.plain_records.contains(&name);
                        found = true;
                        None
                    }
                    S::AddOn(a) if a.name == name => {
                        repeated |= a.export;
                        a.export = true;
                        found = true;
                        None
                    }
                    S::Type(t) if t.name == name => {
                        repeated |= t.export;
                        t.export = true;
                        found = true;
                        None
                    }
                    // `export const` already made this one public.
                    S::Constant { name: n, .. } if *n == name => {
                        repeated = true;
                        None
                    }
                    S::Bind {
                        mode,
                        name: n,
                        ty,
                        value,
                    } if *n == name && mode == "const" => Some(S::Constant {
                        name: n.clone(),
                        ty: ty.take(),
                        value: value.clone(),
                    }),
                    S::Bind {
                        mode,
                        name: n,
                        value,
                        ..
                    } if *n == name && mode == "let" && declares(value, n) => {
                        Some(S::Fn(factory(n.clone(), value.clone())))
                    }
                    S::Bind { name: n, .. } | S::Lambda(n, _) if *n == name => {
                        private = true;
                        None
                    }
                    _ => None,
                };
                if let Some(kind) = replace {
                    stmt.kind = kind;
                    found = true;
                }
            }
            let (code, message) = if repeated {
                ("KS_DUPLICATE", text!("This name is already exported"))
            } else if found {
                continue;
            } else if private {
                (
                    "KS_SYNTAX",
                    text!("Export a fn, type, interface, enum, const or named declaration"),
                )
            } else {
                (
                    "KS_NAME",
                    text!("An export list names a declaration of this file"),
                )
            };
            return Err(diagnostic_at(code, message, start, end));
        }
        Ok(())
    }
    #[cold]
    fn attribute_error(&self, message: &str) -> Value {
        let t = self.peek();
        diagnostic_at("KS_ATTRIBUTE", message, t.start, t.end)
    }
    /// F19 attributes in front of a declaration. The set is closed. The
    /// parser checks their syntax and drops them, so nothing reaches the
    /// compiler or runtime. Developer tools re-read them from source.
    fn attributes(&mut self) -> Result<bool> {
        let mut any = false;
        let from = self.peek().start;
        while let Some(name) = self.text().strip_prefix('@') {
            if !ATTRIBUTES.contains(&name) {
                return Err(self.attribute_error(text!("Unknown attribute")));
            }
            any = true;
            self.tokens[self.at].statement = true;
            self.bump();
            if self.text() == "(" && !self.peek().newline {
                self.args(false)?;
            }
            if name == "example" {
                self.example()?;
            }
            self.tokens[self.at].statement = true;
        }
        if any && matches!(self.text(), "" | "}") {
            return Err(diagnostic_at(
                "KS_ATTRIBUTE",
                text!("Attributes must precede a declaration"),
                from,
                self.end(),
            ));
        }
        Ok(any)
    }
    // An example is ordinary top-level code, checked for syntax here and
    // compiled only by `kscript test` and the editor.
    fn example(&mut self) -> Result<()> {
        self.enter()?;
        // Examples run as tests, so they may assert.
        let assert = std::mem::replace(&mut self.allow_assert, true);
        self.tokens[self.at].block = true;
        self.need("{")?;
        while !matches!(self.text(), "}" | "") {
            self.tokens[self.at].statement = true;
            self.statement(true)?;
            if !self.take(";") && !self.peek().newline && self.text() != "}" {
                return Err(self.peek().error(text!("Expected a newline or ;")));
            }
        }
        self.allow_assert = assert;
        self.tokens[self.at].block = true;
        self.need("}")?;
        self.depth -= 1;
        Ok(())
    }
    // `[export] interface Name {`, or the retired `type`/`class` spelling.
    fn record_ahead(&self) -> bool {
        let at = usize::from(self.text() == "export");
        matches!(self.ahead(at), "class" | "type" | "interface" | "struct")
            && (at == 0 || matches!(self.ahead(at), "interface" | "struct"))
            && (self.ahead(at + 2) == "{"
                || matches!(self.ahead(at), "interface" | "struct")
                    && matches!(self.ahead(at + 2), "with" | "<"))
            && self.tokens.get(self.at + at + 1).is_some_and(|name| {
                name.word() && !name.newline && !matches!(name.text, "in" | "not" | "and" | "or")
            })
    }
    // Lower a record to a declaration, a typed constructor and private
    // `#Name.method` functions. Method-level handlers are inside the common
    // record handlers. A `parent` makes a nested variant: `Parent.Name`,
    // which composes the parent and so has every one of its fields.
    fn class(&mut self, output: &mut Vec<Stmt>, parent: Option<(&str, bool)>) -> Result<()> {
        let export = match parent {
            Some((_, export)) => export,
            None => self.take("export"),
        };
        let keyword = self.bump();
        if !matches!(keyword.text, "interface" | "struct") && !self.legacy {
            let mut error = keyword.error(text!("Use interface instead of type or class"));
            error["code"] = json!("KS_RENAMED");
            error["replacement"] = json!("interface");
            return Err(error);
        }
        let start = keyword.start;
        let mut name = self.type_name()?;
        if let Some((parent, _)) = parent {
            name = format!("{parent}.{name}");
            if matches!(self.text(), "<" | "with") {
                return Err(self.peek().error(text!("A nested struct only adds fields")));
            }
        }
        let mut type_params: Vec<String> = vec![];
        if self.text() == "<" && self.glued() {
            self.join();
            loop {
                let at = self.peek();
                let var = self.type_name()?;
                if type_params.contains(&var) || type_params.len() >= 8 {
                    return Err(at.error(text!("Duplicate or too many type parameters")));
                }
                type_params.push(var);
                if !self.take(",") {
                    break;
                }
            }
            self.tokens[self.at].left = true;
            self.need(">")?;
        }
        let self_type = if type_params.is_empty() {
            name.clone()
        } else {
            format!("{name}<{}>", type_params.join(", "))
        };
        let erased_self = if type_params.is_empty() {
            name.clone()
        } else {
            format!("{name}<{}>", vec!["any"; type_params.len()].join(", "))
        };
        let erase: Vec<(String, String)> = type_params
            .iter()
            .map(|v| (v.clone(), "any".to_owned()))
            .collect();
        let with = match parent {
            Some((parent, _)) => vec![parent.to_owned()],
            None => self.with_list()?,
        };
        let mut nested = vec![];
        if !type_params.is_empty() && !with.is_empty() {
            return Err(keyword.error(text!("A generic struct cannot compose other records yet")));
        }
        self.tokens[self.at].block = true;
        self.need("{")?;
        let mut fields = vec![];
        let mut optional = vec![];
        let mut params = vec![];
        let mut values = vec![];
        let mut methods = vec![];
        let mut seen: Vec<String> = vec![];
        let mut defaults = false;
        let mut private: Vec<(String, bool)> = vec![];
        let mut requires: Vec<(String, String, usize, usize)> = vec![];
        let mut rules: Vec<StructRule> = vec![];
        let mut asks: Vec<Ask> = vec![];
        let mut contract: Vec<ContractMethod> = vec![];
        // The rule of each `field: T with { .. }`, declared as `Name#field`.
        let mut inline: Vec<Stmt> = vec![];
        while !matches!(self.text(), "}" | "") {
            self.tokens[self.at].statement = true;
            if self.attributes()? {
                self.tokens[self.at].statement = true;
            }
            let token = self.peek();
            if derive::nested_ahead(self) {
                if keyword.text != "struct" || parent.is_some() || !type_params.is_empty() {
                    return Err(
                        token.error(text!("A nested struct sits directly in a plain struct"))
                    );
                }
                let short = self.ahead(1).to_owned();
                if seen.contains(&short) {
                    return Err(token.error(text!("Duplicate declaration member")));
                }
                seen.push(short);
                self.enter()?;
                self.class(&mut nested, Some((&name, export)))?;
                self.depth -= 1;
            } else if parent.is_some()
                && matches!(self.text(), "fn" | "requires")
                && self.ahead(1) != ":"
            {
                return Err(token.error(text!("A nested struct only adds fields")));
            } else if self.text() == "requires"
                && self
                    .tokens
                    .get(self.at + 1)
                    .is_some_and(|n| n.word() && !n.newline)
                && self.ahead(2) == ":"
            {
                self.bump();
                let field = self.peek();
                let key = self.name()?;
                if seen.contains(&key) {
                    return Err(field.error(text!("Duplicate declaration member")));
                }
                seen.push(key.clone());
                self.need(":")?;
                let ty = self.ty()?;
                requires.push((key, ty, token.start, self.end()));
            } else if self.text() == "rule" && !matches!(self.ahead(1), ":" | "?") {
                if keyword.text != "struct" || !type_params.is_empty() {
                    return Err(
                        token.error(text!("Only a struct without type parameters takes a rule"))
                    );
                }
                self.bump();
                if self.peek().newline || matches!(self.text(), "}" | "") {
                    return Err(self
                        .peek()
                        .error(text!("Expected a rule expression on the same line")));
                }
                if rules.len() >= 32 {
                    return Err(token.error(text!("A struct declares at most 32 rules")));
                }
                rules.push(rules::rule(self)?);
            } else if rules::ask_ahead(self) {
                if keyword.text != "struct" || !type_params.is_empty() {
                    return Err(
                        token.error(text!("Only a struct without type parameters takes an ask"))
                    );
                }
                asks.push(rules::ask(self)?);
            } else if self.text() == "fn" {
                self.bodyless_ok = keyword.text == "interface";
                self.bodyless = false;
                self.maybe = false;
                let method = self.function();
                self.bodyless_ok = false;
                let mut method = method?;
                if seen.contains(&method.name) {
                    return Err(self.twice(keyword, &method.name, token.start));
                }
                seen.push(method.name.clone());
                if std::mem::take(&mut self.bodyless) {
                    if method.generic.is_some()
                        || method
                            .params
                            .iter()
                            .any(|p| p.optional || p.default.is_some() || p.group.is_some())
                    {
                        return Err(token.error(
                            text!("A contract method takes required typed parameters and no type parameters"),
                        ));
                    }
                    let optional = std::mem::take(&mut self.maybe);
                    // Missing, it answers null.
                    if optional
                        && let Some(result) = &mut method.result
                        && !result.ends_with('?')
                    {
                        result.push('?');
                    }
                    contract.push(ContractMethod {
                        optional,
                        name: method.name.clone(),
                        params: method
                            .params
                            .iter()
                            .map(|p| (p.name.clone(), p.ty.clone()))
                            .collect(),
                        result: method.result.clone(),
                        start: token.start,
                        end: self.end(),
                    });
                    record_limit(&token, fields.len() + contract.len(), &name)?;
                    if !self.take(",")
                        && !self.take(";")
                        && !self.peek().newline
                        && self.text() != "}"
                    {
                        return Err(self.peek().error(text!("Expected member separator")));
                    }
                    continue;
                }
                method.name = format!("#{name}.{}", method.name);
                if type_params.is_empty() {
                    if let Some(g) = method.generic.as_mut() {
                        g.params.insert(0, name.clone());
                    }
                } else {
                    // A method of a generic struct is a generic function over
                    // the struct's variables. Its body compiles once with each
                    // one erased, and a call substitutes the receiver's.
                    let own = method.generic.take();
                    let written: Vec<String> = match &own {
                        Some(g) => g.params.clone(),
                        None => method.params.iter().map(|p| p.ty.clone()).collect(),
                    };
                    let written_result = match &own {
                        Some(g) => g.result.clone(),
                        None => method.result.clone(),
                    };
                    let mut vars = type_params.clone();
                    let mut bounds = vec![None; vars.len()];
                    if let Some(g) = &own {
                        if vars.iter().any(|v| g.vars.contains(v)) {
                            return Err(
                                token.error(text!("A method type parameter repeats the struct's"))
                            );
                        }
                        vars.extend(g.vars.clone());
                        bounds.extend(g.bounds.clone());
                    }
                    for p in &mut method.params {
                        p.ty = substitute(&p.ty, &erase);
                    }
                    method.result = method.result.take().map(|r| substitute(&r, &erase));
                    let mut params = vec![self_type.clone()];
                    params.extend(written);
                    let fallback = own.and_then(|g| g.fallback);
                    method.generic = Some(Box::new(Generic {
                        vars,
                        bounds,
                        params,
                        result: written_result,
                        record: false,
                        fallback,
                    }));
                }
                method.params.insert(
                    0,
                    Param {
                        name: "this".into(),
                        ty: erased_self.clone(),
                        optional: false,
                        default: None,
                        group: None,
                        written: false,
                        start: token.start,
                        end: token.end,
                    },
                );
                methods.push((token.start, self.end(), method));
            } else {
                let field = self.name()?;
                if seen.contains(&field) {
                    return Err(self.twice(keyword, &field, token.start));
                }
                seen.push(field.clone());
                let marked = self.take("?");
                if marked {
                    self.tokens[self.at - 1].left = true;
                    optional.push(field.clone());
                }
                if keyword.text == "struct" && derive::from_ahead(self) {
                    if !type_params.is_empty() {
                        return Err(self
                            .peek()
                            .error(text!("A generic struct cannot derive fields")));
                    }
                    let ty = derive::source(self, &field)?;
                    // Never the source's own default, only one written here.
                    let default = if self.take("=") {
                        defaults = true;
                        Some(self.expr(0)?)
                    } else {
                        None
                    };
                    params.push(Param {
                        name: field.clone(),
                        ty: ty.clone(),
                        optional: marked,
                        default,
                        group: None,
                        written: false,
                        start: token.start,
                        end: token.end,
                    });
                    fields.push((field.clone(), ty));
                    values.push((
                        field.clone(),
                        Expr {
                            start: token.start,
                            end: token.end,
                            kind: E::Name(field),
                        },
                    ));
                    record_limit(&token, fields.len() + methods.len(), &name)?;
                    self.member_end()?;
                    continue;
                }
                self.need(":")?;
                let access = self.access()?;
                let literal = if keyword.text == "struct" && self.text().starts_with(['\'', '"']) {
                    let id = format!("{name}#{field}");
                    let (rule, value) = derive::literal(self, id, marked || access.is_some())?;
                    inline.push(Stmt {
                        start: token.start,
                        end: self.end(),
                        kind: S::Type(Refinement { export, ..rule }),
                    });
                    defaults = true;
                    Some(value)
                } else {
                    None
                };
                let mut ty = match &literal {
                    Some(_) => "string".to_owned(),
                    None => self.ty()?,
                };
                if let Some(set) = access {
                    private.push((field.clone(), set));
                    if !set && !ty.starts_with("hidden ") {
                        ty = format!("hidden {ty}");
                    }
                }
                if keyword.text == "struct"
                    && literal.is_none()
                    && self.text() == "with"
                    && !self.peek().newline
                    && self.ahead(1) == "{"
                {
                    let with = self.bump();
                    let plain = ty.strip_prefix("hidden ").unwrap_or(&ty);
                    let base = plain.strip_suffix('?').unwrap_or(plain);
                    if !matches!(base, "int" | "handle" | "string") {
                        return Err(diagnostic_at(
                            "KS_TYPE",
                            text!("Field rules need an int, handle or string field"),
                            with.start,
                            with.end,
                        ));
                    }
                    if self.ahead(1) == "}" {
                        return Err(self.peek().error(text!("Expected a type rule")));
                    }
                    let rules =
                        self.type_rules(format!("{name}#{field}"), base.to_owned(), true)?;
                    inline.push(Stmt {
                        start: token.start,
                        end: self.end(),
                        kind: S::Type(Refinement { export, ..rules }),
                    });
                }
                let default = if literal.is_some() {
                    literal
                } else if self.take("=") {
                    defaults = true;
                    Some(self.expr(0)?)
                } else {
                    None
                };
                params.push(Param {
                    name: field.clone(),
                    ty: ty.clone(),
                    optional: marked,
                    default,
                    group: None,
                    written: false,
                    start: token.start,
                    end: token.end,
                });
                fields.push((field.clone(), ty));
                values.push((
                    field.clone(),
                    Expr {
                        start: token.start,
                        end: token.end,
                        kind: E::Name(field),
                    },
                ));
            }
            record_limit(&token, fields.len() + methods.len(), &name)?;
            self.member_end()?;
        }
        if fields.is_empty()
            && methods.is_empty()
            && with.is_empty()
            && requires.is_empty()
            && contract.is_empty()
        {
            return Err(self.peek().error(text!("Expected at least one member")));
        }
        if !contract.is_empty() && !type_params.is_empty() {
            return Err(keyword.error(text!("A contract takes no type parameters yet")));
        }
        if !contract.is_empty() {
            // A behaviour contract is only method signatures: it stores
            // nothing and cannot be built, composed or given behaviour.
            if !(fields.is_empty() && methods.is_empty() && with.is_empty() && requires.is_empty())
            {
                return Err(keyword.error(text!(
                    "A contract holds only method signatures. Declare data and bodies on a struct"
                )));
            }
            for sig in &contract {
                let types: Vec<&str> = sig.params.iter().map(|(_, t)| t.as_str()).collect();
                fields.push((
                    sig.name.clone(),
                    format!(
                        "fn({}){}",
                        types.join(", "),
                        sig.result
                            .as_ref()
                            .map_or(String::new(), |r| format!(": {r}"))
                    ),
                ));
            }
            fields.push((CONTRACT.into(), "string".into()));
        }
        self.tokens[self.at].block = true;
        self.need("}")?;
        let end = self.end();
        // A plain data shape exports only its type. A record with behaviour
        // also exports the constructor.
        let behaviour = defaults || !methods.is_empty();
        if !behaviour {
            self.plain_records.push(name.clone());
        }
        // A composed type may take every default from the interfaces it
        // names, which this parser cannot see, so it exports its constructor.
        let public = export && (behaviour || !with.is_empty());
        // A composed type has no constructor or marker: its fields come from
        // the interfaces it names.
        let plain = with.is_empty();
        if fields.is_empty() && plain {
            optional.push("#class".into());
            fields.push(("#class".into(), "string".into()));
            values.push((
                "#class".into(),
                Expr {
                    start,
                    end,
                    kind: E::Str(name.clone()),
                },
            ));
        }
        output.push(Stmt {
            start,
            end,
            kind: S::Type(Refinement {
                sealed: false,
                export,
                members: fields,
                optional,
                name: name.clone(),
                base: "interface".into(),
                min: None,
                max: None,
                written: [None, None],
                one_of: false,
                fold: 0,
                with,
                requires: requires.clone(),
                params: type_params.clone(),
                contract: contract.clone(),
                error: false,
                pattern: None,
                choices: vec![],
                hidden: false,
                private,
                mapping: None,
                rules,
                asked: (!asks.is_empty()).then(|| Box::new(Asks(asks))),
                messages: vec![],
                tidy: None,
                check: None,
                spans: vec![],
                defaults: Vec::new(),
            }),
        });
        output.append(&mut inline);
        let handlers = if self.text() == "catch" && parent.is_none() {
            let S::Try(_, catches, cleanup) = self.handlers(vec![], true)? else {
                unreachable!()
            };
            if (self.end() - end).saturating_mul(methods.len()) > 65536 {
                return Err(self.peek().error(text!("Shared catches exceed limit")));
            }
            Some((catches, cleanup))
        } else {
            None
        };
        // A record that requires fields has no constructor: it cannot be
        // built before a composing type supplies them.
        if requires.is_empty() && contract.is_empty() {
            let body = vec![Stmt {
                start,
                end,
                kind: S::Return(Some(Expr {
                    start,
                    end,
                    kind: E::Map(values, vec![]),
                })),
            }];
            let generic = (!type_params.is_empty()).then(|| {
                let written: Vec<String> = params.iter().map(|p| p.ty.clone()).collect();
                for p in &mut params {
                    p.ty = substitute(&p.ty, &erase);
                }
                Box::new(Generic {
                    vars: type_params.clone(),
                    bounds: vec![None; type_params.len()],
                    params: written,
                    result: Some(self_type.clone()),
                    record: true,
                    fallback: None,
                })
            });
            output.push(Stmt {
                start,
                end,
                kind: S::Fn(Function {
                    builder: None,
                    generic,
                    name: name.clone(),
                    export: public,
                    params,
                    // A composed type's constructor takes its result type
                    // from the compiler, which adds the composed fields.
                    result: plain.then_some(erased_self.clone()),
                    body,
                }),
            });
        }
        for (start, end, mut method) in methods {
            if let Some((catches, cleanup)) = &handlers {
                let guarded = guard_count(&method);
                let rest = method.body.split_off(guarded);
                method.body.push(Stmt {
                    start,
                    end,
                    kind: S::Try(rest, catches.clone(), cleanup.clone()),
                });
            }
            output.push(Stmt {
                start,
                end,
                kind: S::Fn(method),
            });
        }
        output.append(&mut nested);
        Ok(())
    }
    /// What ends one member of a record.
    fn member_end(&mut self) -> Result<()> {
        if !self.take(",") && !self.take(";") && !self.peek().newline && self.text() != "}" {
            return Err(self.peek().error(text!("Expected member separator")));
        }
        Ok(())
    }
    fn block(&mut self) -> Result<Vec<Stmt>> {
        self.tokens[self.at].block = true;
        self.need("{")?;
        let body = self.statements(false)?;
        self.tokens[self.at].block = true;
        self.need("}")?;
        Ok(body)
    }
    fn inline_arrow(&mut self) -> Result<bool> {
        if self.text() != "=>" {
            return Ok(false);
        }
        if self.peek().newline {
            return Err(self.peek().error(text!("Expected => on the same line")));
        }
        self.bump();
        if self.peek().newline {
            return Err(self
                .peek()
                .error(text!("Expected a body on the same line as =>")));
        }
        Ok(true)
    }
    fn returned_expression(&mut self) -> Result<Vec<Stmt>> {
        let expr = self.expr(0)?;
        Ok(vec![Stmt {
            start: expr.start,
            end: expr.end,
            kind: S::Return(Some(expr)),
        }])
    }
    fn control_body(&mut self) -> Result<Vec<Stmt>> {
        if self.inline_arrow()? {
            let body = vec![self.statement(false)?];
            self.braced = usize::MAX;
            Ok(body)
        } else {
            let body = self.block()?;
            self.braced = self.at;
            Ok(body)
        }
    }
    // A brace after a condition or iterable belongs to the statement,
    // even when its first statement is an ordinary function call.
    fn condition(&mut self) -> Result<Expr> {
        let outer = std::mem::replace(&mut self.condition, true);
        let result = self.expr(0);
        self.condition = outer;
        result
    }
    fn try_body(&mut self) -> Result<S> {
        let body = self.clause_body()?;
        self.handlers(body, false)
    }
    fn clause_body(&mut self) -> Result<Vec<Stmt>> {
        let arrow = self.text() == "=>";
        let previous = std::mem::replace(&mut self.clause, arrow);
        let body = self.control_body();
        self.clause = previous;
        body
    }
    // A clause that starts its own line after an inline body must stay
    // there. Joined to that line it would parse as part of the expression
    // before it. A clause after the brace closing its own body keeps its
    // compact form. A brace that only ends an expression does not count.
    fn own_line(&mut self) {
        let closed = self.braced == self.at;
        if self.peek().newline && !closed {
            self.tokens[self.at].statement = true;
        }
    }
    // On a function or type, `catch => value` returns the value like a
    // function's own `=>` body. In a try statement it is one statement.
    fn handlers(&mut self, body: Vec<Stmt>, function: bool) -> Result<S> {
        let mut catches = vec![];
        while self.text() == "catch" {
            self.own_line();
            self.bump();
            let mut kind = None;
            let mut name = "err".to_owned();
            let kind_start = self.peek().start;
            let mut kind_end = kind_start;
            if self.peek().word() && self.text() != "when" {
                let mut word = self.name()?;
                // `alias.Name` selects an error another module declared.
                if self.take(".") {
                    word.push('.');
                    word.push_str(&self.type_name()?);
                }
                while self.take("|") {
                    word.push('|');
                    word.push_str(&self.name()?);
                    if self.take(".") {
                        word.push('.');
                        word.push_str(&self.type_name()?);
                    }
                }
                kind_end = self.end();
                if self.take("as") {
                    kind = Some(word);
                    name = self.name()?;
                } else if word.starts_with(char::is_uppercase) || word.contains('.') {
                    kind = Some(word);
                } else {
                    name = word;
                }
            }
            let kind_at = (kind_start, kind_end);
            let filter = self.take("when").then(|| self.condition()).transpose()?;
            let arrow = self.text() == "=>";
            let mut body = self.clause_body()?;
            if function
                && arrow
                && let [stmt] = body.as_mut_slice()
                && let S::Expr(value) = &stmt.kind
                && !matches!(value.kind, E::Throw(_))
            {
                stmt.kind = S::Return(Some(value.clone()));
            }
            catches.push(Catch {
                kind,
                kind_at,
                name,
                filter,
                body,
            });
        }
        let cleanup = if self.text() == "finally" {
            self.own_line();
            self.bump();
            self.control_body()?
        } else if catches.is_empty() {
            return Err(self.peek().error(text!("Expected catch or finally")));
        } else {
            vec![]
        };
        Ok(S::Try(body, catches, cleanup))
    }
    // `alias.Name "message"` or `alias.Name(...)` after `throw`.
    fn qualified_throw(&self) -> bool {
        self.peek().word()
            && self.ahead(1) == "."
            && self.ahead(2).starts_with(char::is_uppercase)
            && (self.ahead(3) == "(" || self.ahead(3).starts_with(['"', '\'']))
    }
    // `{ name: value, ... }` after `throw` or after a thrown message.
    fn error_fields(&mut self) -> Result<ErrorFields> {
        let mut fields = vec![];
        let mut spans = vec![];
        let open = self.at;
        self.bump();
        let mut keys = vec![];
        let mut lines = false;
        while self.text() != "}" {
            keys.push(self.at);
            let at = self.peek();
            spans.push((at.start, at.end));
            let key = self.name()?;
            self.need(":")?;
            fields.push((key, self.expr(0)?));
            if self.take(",") {
                continue;
            }
            if !self.peek().newline {
                break;
            }
            lines |= self.text() != "}";
        }
        if lines {
            // Fields separated only by newlines keep one line each.
            self.tokens[open].block = true;
            self.tokens[self.at].block = true;
            for key in keys {
                self.tokens[key].statement = true;
            }
        }
        self.need("}")?;
        Ok((fields, spans))
    }
    fn thrown(&mut self) -> Result<E> {
        let start = self.bump().start;
        self.error_value(start)
    }
    fn error_value(&mut self, start: usize) -> Result<E> {
        if self.peek().newline && self.text() != "{"
            || matches!(
                self.text(),
                "" | "}" | ";" | ")" | "," | "else" | "finally" | "catch"
            )
        {
            return Ok(E::Throw(None));
        }
        let mut fields = vec![];
        // Where each field's name was written, for a diagnostic on it.
        let mut keys: Vec<(usize, usize)> = vec![];
        if self.text() == "{" {
            (fields, keys) = self.error_fields()?;
        } else if self.peek().word() && self.text().starts_with(char::is_uppercase)
            || self.qualified_throw()
        {
            let mut t = self.bump();
            let first = t.start;
            let mut name = t.text.to_owned();
            // `alias.Name` throws an error another module declared.
            if self.text() == "." {
                self.bump();
                t = self.bump();
                name = format!("{name}.{}", t.text);
            }
            fields.push((
                "type".into(),
                Expr {
                    start: first,
                    end: t.end,
                    kind: E::Str(name),
                },
            ));
            keys.push((first, t.end));
            if self.text() == "(" {
                for arg in self.args(false)? {
                    keys.push((arg.value.start, arg.value.end));
                    fields.push((
                        arg.label
                            .ok_or_else(|| t.error(text!("Expected named error fields")))?,
                        arg.value,
                    ));
                }
            } else {
                // A declared error may have its message: the compiler asks.
                let bare = self.peek().newline
                    || matches!(
                        self.text(),
                        "" | "{" | "}" | ";" | ")" | "," | "else" | "finally" | "catch"
                    );
                if !bare {
                    let message = self.expr(1)?;
                    keys.push((message.start, message.end));
                    fields.push(("message".into(), message));
                }
                // `throw Name "message" { field: value }` adds the payload.
                if self.text() == "{" && !self.peek().newline {
                    let (more, spans) = self.error_fields()?;
                    fields.extend(more);
                    keys.extend(spans);
                }
            }
        } else {
            return Ok(E::Throw(Some(Box::new(self.expr(1)?))));
        }
        for key in ["type", "message"] {
            let named = key == "message" && fields.iter().any(|(name, _)| name == "type");
            if !named && !fields.iter().any(|(name, _)| name == key) {
                return Err(self.peek().error(text!("Expected type and message")));
            }
        }
        Ok(E::Throw(Some(Box::new(Expr {
            start,
            end: self.end(),
            kind: E::Map(fields, keys),
        }))))
    }
    /// A member whose name the declaration at `keyword` already has, at the
    /// name that is written at or after `from`.
    #[cold]
    #[inline(never)]
    fn twice(&self, keyword: Token, name: &str, from: usize) -> Value {
        let begin = self.tokens.partition_point(|t| t.start < keyword.start);
        let mut depth = 0_i32;
        let (mut first, mut at) = (from, (from, from));
        for (i, token) in self.tokens.iter().enumerate().skip(begin) {
            match token.text {
                "{" | "(" | "[" => depth += 1,
                "}" | ")" | "]" => depth -= 1,
                _ => {}
            }
            // A member's name, and not the same word in a type or a value.
            let member = depth == 1
                && token.text == name
                && (token.newline || matches!(self.tokens[i - 1].text, "fn" | "{" | ","));
            if !member {
                continue;
            }
            if token.start >= from {
                at = (token.start, token.end);
                break;
            }
            first = first.min(token.start);
        }
        let line = line_of(self.source, first).to_string();
        let parts = [
            "Duplicate declaration member: ",
            name,
            " is first declared at line ",
            &line,
        ];
        diagnostic_at("KS_SYNTAX", &parts.concat(), at.0, at.1)
    }
    // What a statement adds is kept out of `statement`, whose frame every
    // level of nesting takes again.

    /// A statement word of another language, followed by what it would take.
    #[inline(never)]
    fn other_language(&mut self) -> Result<()> {
        if let word @ ("foreach" | "print" | "switch") = self.text()
            && let Some(next) = self.tokens.get(self.at + 1)
            && !next.newline
            // What would be printed, walked or matched: a name or a value,
            // and no operator on the word as a variable.
            && !matches!(next.text, "as" | "in" | "is")
            && (next.word() || matches!(next.text.as_bytes(), [b'"' | b'\'' | b'{' | b'0'..=b'9', ..]))
            && !self.aliased(word)
        {
            let (message, ours) = match word {
                "foreach" => ("Write for: for x in items { }", "for"),
                "print" => ("Write echo to print: echo value", "echo"),
                _ => (
                    "Write match: match x { 1 => 'one', any => 'other' }",
                    "match",
                ),
            };
            return Err(self.foreign(message, ours));
        }
        Ok(())
    }
    /// What follows `try`, where nothing is there to change.
    #[inline(never)]
    fn tried(&mut self, word: Token) -> Result<S> {
        self.try_body().map_err(|error| match &error["message"] {
            message if message == "Expected catch or finally" => moved(error, word),
            _ => error,
        })
    }
    fn statement(&mut self, top: bool) -> Result<Stmt> {
        self.enter()?;
        let start = self.peek().start;
        self.other_language()?;
        let word = self.peek();
        let kind = match self.text() {
            "let" if self.ahead(2) == "=" && self.ahead(3) == "fn" && self.ahead(4) == "(" => {
                self.bump();
                let name = self.name()?;
                self.need("=")?;
                S::Lambda(name, Box::new(self.function()?))
            }
            "let" | "var" | "const" => {
                let mode = self.bump().text.into();
                let name = self.name()?;
                let ty = self.result_type()?;
                self.need("=")?;
                S::Bind {
                    mode,
                    name,
                    ty,
                    value: self.expr(0)?,
                }
            }
            "try" => {
                self.bump();
                self.tried(word)?
            }
            "throw" if self.ahead(1) == "if" => {
                self.bump();
                self.bump();
                let outer = self.fields_follow.replace(self.at);
                let cond = self.condition();
                self.fields_follow = outer;
                let cond = cond?;
                if self.text() != "{" {
                    return Err(self.peek().error(text!("Expected error fields")));
                }
                let kind = self.error_value(start)?;
                let end = self.end();
                let value = Expr { kind, start, end };
                S::If(
                    vec![(
                        cond,
                        vec![Stmt {
                            kind: S::Expr(value),
                            start,
                            end,
                        }],
                    )],
                    vec![],
                )
            }
            "throw" => S::Expr(self.expr(0)?),
            word @ ("function" | "func" | "def")
                if self.ahead(2) == "("
                    && self
                        .ahead(1)
                        .starts_with(|c: char| c.is_alphabetic() || c == '_')
                    && !self.aliased(word) =>
            {
                return Err(self.foreign(text!("Write fn to declare a function"), "fn"));
            }
            "if" => {
                self.bump();
                let mut branches = vec![];
                let mut no = vec![];
                loop {
                    branches.push((self.condition()?, self.control_body()?));
                    if self.text() == "else" {
                        self.own_line();
                    }
                    if matches!(self.text(), "elif" | "elsif" | "elseif") {
                        return Err(self.foreign("Write else if", "else if"));
                    }
                    if !self.take("else") {
                        break;
                    }
                    // Collect `else if` iteratively. Each branch is a sibling,
                    // so a long chain never reaches the nesting limit.
                    if !self.take("if") {
                        no = self.control_body()?;
                        break;
                    }
                }
                S::If(branches, no)
            }
            "while" => {
                self.bump();
                S::While(self.condition()?, self.control_body()?)
            }
            "for" => {
                self.bump();
                let name = self.name()?;
                let value = if self.take(",") {
                    Some(self.name()?)
                } else {
                    None
                };
                self.need("in")?;
                let items = self.condition()?;
                let step = if self.text() == "by" && !self.peek().newline {
                    self.bump();
                    Some(self.condition()?)
                } else {
                    None
                };
                S::For(Box::new(ForLoop {
                    name,
                    value,
                    items,
                    step,
                    body: self.control_body()?,
                }))
            }
            "break" => {
                self.bump();
                S::Break
            }
            "continue" => {
                self.bump();
                S::Continue
            }
            "return" => {
                self.bump();
                S::Return(
                    if self.peek().newline
                        || matches!(
                            self.text(),
                            ";" | "}" | "" | "," | "else" | "catch" | "finally"
                        )
                    {
                        None
                    } else {
                        Some(self.expr(0)?)
                    },
                )
            }
            "echo" => {
                self.bump();
                S::Echo(self.expr(0)?)
            }
            "export" if top && self.ahead(1) == "const" => {
                self.bump();
                self.bump();
                let name = self.name()?;
                let ty = self.result_type()?;
                self.need("=")?;
                S::Constant {
                    name,
                    ty,
                    value: self.expr(0)?,
                }
            }
            "export"
                if top
                    && (matches!(self.ahead(1), "type" | "interface" | "enum")
                        || self.ahead(1) == "error"
                            && matches!(self.ahead(3), "{" | "(" | "extends")
                        || self.ahead(1) == "sealed" && self.ahead(2) == "type"
                        || self.ahead(1) == "json" && self.ahead(3) == "for") =>
            {
                self.bump();
                S::Type(self.refinement(true)?)
            }
            // `error` stays an ordinary name unless a name and a bracket or
            // `extends` follow.
            "error"
                if matches!(self.ahead(2), "{" | "(" | "extends")
                    && self.tokens.get(self.at + 1).is_some_and(|next| {
                        next.word()
                            && !next.newline
                            && !matches!(next.text, "in" | "not" | "and" | "or")
                    }) =>
            {
                if !top {
                    return Err(self.peek().error(text!("Only allowed at top level")));
                }
                S::Type(self.refinement(false)?)
            }
            // `json` stays an ordinary name unless `Name for Type` follows.
            "json"
                if self.ahead(2) == "for"
                    && [1, 3].iter().all(|&at| {
                        self.tokens
                            .get(self.at + at)
                            .is_some_and(|next| next.word() && !next.newline)
                    }) =>
            {
                if !top {
                    return Err(self.peek().error(text!("Only allowed at top level")));
                }
                S::Type(mapping::declaration(self, false)?)
            }
            // `modifier` stays an ordinary name unless a declaration follows.
            "modifier" if self.add_on_declared(1) => {
                if !top {
                    return Err(self.peek().error(text!("Only allowed at top level")));
                }
                S::AddOn(Box::new(self.add_on(false)?))
            }
            "export" if top && self.ahead(1) == "modifier" && self.add_on_declared(2) => {
                self.bump();
                S::AddOn(Box::new(self.add_on(true)?))
            }
            // `sealed` stays an ordinary name anywhere else.
            "sealed"
                if self.ahead(1) == "type"
                    && self.tokens.get(self.at + 2).is_some_and(|next| {
                        next.word()
                            && !next.newline
                            && !matches!(next.text, "in" | "not" | "and" | "or")
                    }) =>
            {
                if !top {
                    return Err(self.peek().error(text!("Only allowed at top level")));
                }
                S::Type(self.refinement(false)?)
            }
            // Preserve ordinary uses such as type(x), enum = {} and type in xs.
            "type" | "enum" | "interface"
                if self.tokens.get(self.at + 1).is_some_and(|next| {
                    next.word()
                        && !next.newline
                        && !matches!(next.text, "in" | "not" | "and" | "or")
                }) =>
            {
                if !top {
                    return Err(self.peek().error(text!("Only allowed at top level")));
                }
                S::Type(self.refinement(false)?)
            }
            // A nested declaration is sugar for `let name = fn(...)`. It
            // keeps the declared form's typed parameters.
            "fn" if !top && self.tokens.get(self.at + 1).is_some_and(|t| t.word()) => {
                let f = self.function()?;
                if let Some(s) = f.body.iter().find(|s| matches!(s.kind, S::Apply(..))) {
                    return Err(diagnostic_at(
                        "KS_ADDON_TARGET",
                        text!("Add-ons go on declared functions"),
                        s.start,
                        s.end,
                    ));
                }
                S::Lambda(f.name.clone(), Box::new(f))
            }
            "fn" | "export" | "import" if !top => {
                return Err(self.peek().error(text!("Only allowed at top level")));
            }
            "import" => {
                self.bump();
                let t = self.bump();
                let path = if t.text.starts_with(['\'', '"'])
                    && let E::Str(path) = self.string(t)?
                {
                    path
                } else {
                    return Err(t.error(text!("Expected a literal import path")));
                };
                let alias = if self.take("as") {
                    Some(self.name()?)
                } else {
                    None
                };
                let mut names = Vec::new();
                if self.text() == "{" && !(alias.is_some() && self.peek().newline) {
                    self.bump();
                    loop {
                        let t = self.peek();
                        names.push((self.name()?, t.start, t.end));
                        if !self.take(",") || self.text() == "}" {
                            break;
                        }
                    }
                    self.need("}")?;
                } else if alias.is_none() {
                    return Err(self.peek().error(text!("Expected as or names in braces")));
                }
                let alias = alias.unwrap_or_else(|| hidden_alias(&path));
                S::Import { path, alias, names }
            }
            "export" if self.ahead(1) == "import" => self.reexport()?,
            "export" if self.ahead(1) != "fn" => {
                self.bump();
                self.named_scope(true)?
            }
            "fn" | "export" => S::Fn(self.function()?),
            _ if self.peek().word()
                && matches!(self.ahead(1), "=" | "+=" | "-=" | "*=" | "/=" | "%=") =>
            {
                S::Assign {
                    name: self.name()?,
                    path: vec![],
                    op: self.bump().text.into(),
                    value: self.expr(0)?,
                }
            }
            _ if self.peek().word()
                && !matches!(self.text(), "match" | "not")
                && self.tokens.get(self.at + 1).is_some_and(|t| {
                    t.word() && !t.newline && !matches!(t.text, "in" | "not" | "and" | "or")
                })
                && (matches!(self.ahead(2), "(" | "{" | "extends")
                    || self.ahead(2) == "with" && self.ahead(3) == "[") =>
            {
                if !top || !self.has_build_callback() {
                    self.named_scope(false)?
                } else {
                    S::Fn(self.named_builder()?)
                }
            }
            _ => {
                self.alone = self.text() == "match";
                let target = self.expr(0);
                self.alone = false;
                let target = target?;
                if matches!(self.text(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
                    let (name, path) = self.path(target)?;
                    S::Assign {
                        name,
                        path,
                        op: self.bump().text.into(),
                        value: self.expr(0)?,
                    }
                } else {
                    S::Expr(target)
                }
            }
        };
        self.depth -= 1;
        Ok(Stmt {
            kind,
            start,
            end: self.end(),
        })
    }
    /// `export import "owner/name" as member`. A relative file is part of the
    /// library and is exported by its declarations.
    fn reexport(&mut self) -> Result<S> {
        self.at += 2;
        let t = self.bump();
        let refuse = |start, end| {
            let message = text!("Write export import \"owner/name\" as member");
            diagnostic_at("KS_REEXPORT", message, start, end)
        };
        let path = match t.text.starts_with(['\'', '"']).then(|| self.string(t)) {
            Some(Ok(E::Str(path))) if !path.starts_with('.') => path,
            _ => return Err(refuse(t.start, t.end)),
        };
        if !self.take("as") || !self.peek().word() {
            return Err(refuse(t.start, t.end));
        }
        let at = self.peek();
        let member = self.name()?;
        if self.text() == "{" && !self.peek().newline {
            return Err(refuse(at.start, self.peek().end));
        }
        Ok(S::Reexport {
            path,
            member,
            path_at: (t.start, t.end),
            at: (at.start, at.end),
        })
    }
    /// Splits `xs[i].name` into its binding and keys.
    fn path(&mut self, mut target: Expr) -> Result<(String, Vec<Expr>)> {
        let mut path = vec![];
        loop {
            target = match target.kind {
                E::Index(base, key) => {
                    path.push(*key);
                    *base
                }
                E::Property(base, name, false, _) => {
                    path.push(Expr {
                        kind: E::Str(name),
                        start: target.start,
                        end: target.end,
                    });
                    *base
                }
                E::Name(name) if !path.is_empty() => {
                    path.reverse();
                    return Ok((name, path));
                }
                _ => return Err(self.peek().error(text!("Cannot assign to this expression"))),
            };
        }
    }
    /// `error Name { field: Type }`: a record of `type`, `message`, an optional
    /// `cause` and the declared payload, which a `throw` of the name checks.
    fn error_declaration(&mut self, export: bool) -> Result<Refinement> {
        self.bump();
        let word = self.peek();
        let name = self.type_name()?;
        // The language and the host already throw these with their own shape.
        if matches!(name.as_str(), "Type" | "Validation") {
            return Err(diagnostic_at(
                "KS_DUPLICATE",
                text!("A failure the runtime throws cannot be declared"),
                word.start,
                word.end,
            ));
        }
        let (choices, one_of, mut defaults) = errors::answer(self)?;
        let mut with = vec![];
        if self.take("extends") {
            let word = self.peek();
            // `alias.Name` names an exported error of another file.
            let parent = if self.ahead(1) == "." {
                let alias = self.name()?;
                self.need(".")?;
                format!("{alias}.{}", self.type_name()?)
            } else {
                self.type_name()?
            };
            // An add-on passes on a refusal by its name alone.
            if parent.rsplit('.').next() == Some("Forbidden") {
                let text = text!("An error cannot extend Forbidden");
                return Err(diagnostic_at("KS_TYPE", text, word.start, self.end()));
            }
            with.push(parent);
        }
        // The braces may be left out when the brackets or a parent already make
        // it one.
        let fields =
            choices.is_empty() && defaults.is_empty() && with.is_empty() || self.text() == "{";
        if fields {
            self.tokens[self.at].block = true;
            self.need("{")?;
        }
        let mut members: Vec<(String, String)> = ["type", "message"]
            .map(|key| (key.to_owned(), "string".to_owned()))
            .into();
        members.push(("cause".into(), "any".into()));
        let mut spans = vec![(0, 0); members.len()];
        while fields && !matches!(self.text(), "}" | "") {
            self.tokens[self.at].statement = true;
            let field = self.peek();
            let label = self.name()?;
            if members.iter().any(|(key, _)| *key == label) {
                return Err(diagnostic_at(
                    "KS_DUPLICATE",
                    text!("Duplicate or reserved error field"),
                    field.start,
                    field.end,
                ));
            }
            if members.len() >= 19 {
                return Err(field.error(text!("Too many error fields")));
            }
            self.need(":")?;
            let kind = self.peek();
            members.push((label.clone(), self.ty()?));
            spans.push((kind.start, self.end()));
            if self.take("=") {
                defaults.push((label, errors::default(self)?));
            }
            if !self.take(",") && !self.take(";") && !self.peek().newline && self.text() != "}" {
                return Err(self
                    .peek()
                    .error(text!("Expected a separator between fields")));
            }
        }
        if fields {
            self.tokens[self.at].block = true;
            self.need("}")?;
        }
        Ok(Refinement {
            export,
            members,
            optional: vec!["cause".into()],
            name,
            base: "interface".into(),
            choices,
            one_of,
            error: true,
            spans,
            defaults,
            with,
            ..Refinement::default()
        })
    }
    fn key_separator(&mut self) -> Result<()> {
        if !self.take(",") && !self.take(";") && !self.peek().newline && self.text() != "}" {
            return Err(self
                .peek()
                .error(text!("Expected a separator between keys")));
        }
        Ok(())
    }
    fn refinement(&mut self, export: bool) -> Result<Refinement> {
        if self.text() == "json" {
            return mapping::declaration(self, export);
        }
        if self.text() == "error" {
            return self.error_declaration(export);
        }
        if self.text() == "enum" {
            let base = self.bump().text.to_owned();
            let name = self.type_name()?;
            self.tokens[self.at].block = true;
            self.need("{")?;
            let mut members: Vec<(String, Vec<(String, String)>)> = vec![];
            let mut tagged = false;
            let mut seen = crate::maps::HashSet::new();
            let mut decoded = None;
            let first = self.peek();
            while !matches!(self.text(), "}" | "") {
                self.tokens[self.at].statement = true;
                if self.attributes()? {
                    self.tokens[self.at].statement = true;
                }
                let member = self.peek();
                let key = self.member_name()?;
                if key == "values" {
                    let message = text!("`values` lists the members, so no member has this name");
                    return Err(member.error(message));
                }
                if !seen.insert(key.clone()) {
                    return Err(member.error(text!("Duplicate declaration member")));
                }
                if key == "decode" {
                    decoded = Some((member.start, member.end));
                }
                if members.len() >= MOST_MEMBERS {
                    let mut error = member.error(text!("An enum has at most 4096 members"));
                    error["limit"] = json!(MOST_MEMBERS);
                    return Err(error);
                }
                let mut payload = None;
                if self.text() == "(" && !self.peek().newline {
                    self.tokens[self.at].left = true;
                    self.bump();
                    let mut fields: Vec<(String, String)> = vec![];
                    while self.text() != ")" {
                        let field = self.peek();
                        let label = self.name()?;
                        if label.starts_with('#') || fields.iter().any(|(n, _)| *n == label) {
                            return Err(field.error(text!("Duplicate or reserved payload field")));
                        }
                        if fields.len() >= 16 {
                            return Err(field.error(text!("Too many payload fields")));
                        }
                        self.need(":")?;
                        fields.push((label, self.ty()?));
                        if !self.take(",") {
                            break;
                        }
                    }
                    if fields.is_empty() {
                        return Err(self.peek().error(text!("Expected a payload field")));
                    }
                    self.tokens[self.at].left = true;
                    self.need(")")?;
                    payload = Some(fields);
                }
                tagged |= payload.is_some();
                members.push((key, payload.unwrap_or_default()));
                if !self.take(",") && !self.take(";") && !self.peek().newline && self.text() != "}"
                {
                    return Err(self
                        .peek()
                        .error(text!("Expected a separator between members")));
                }
            }
            if members.is_empty() {
                return Err(self.peek().error(text!("Expected at least one member")));
            }
            // `Enum.decode(x)` reads wire data as a tagged enum.
            if let (true, Some((start, end))) = (tagged, decoded) {
                return Err(diagnostic_at(
                    "KS_DUPLICATE",
                    text!("decode is reserved on a tagged enum"),
                    start,
                    end,
                ));
            }
            self.tokens[self.at].block = true;
            self.need("}")?;
            // A tagged enum keeps each variant's payload in a record of its
            // own, named so that no source spelling can reach it.
            let members = members
                .into_iter()
                .map(|(key, fields)| {
                    if !tagged {
                        return (key, "string".to_owned());
                    }
                    let record = format!("{name}#{key}");
                    let mut shape = vec![("#tag".to_owned(), "string".to_owned())];
                    shape.extend(fields);
                    self.variants.push(Stmt {
                        start: first.start,
                        end: first.end,
                        kind: S::Type(Refinement {
                            sealed: false,
                            export,
                            members: shape,
                            optional: vec![],
                            name: record.clone(),
                            base: "interface".into(),
                            min: None,
                            max: None,
                            written: [None, None],
                            one_of: false,
                            fold: 0,
                            with: vec![],
                            requires: vec![],
                            params: vec![],
                            contract: vec![],
                            error: false,
                            pattern: None,
                            choices: vec![],
                            hidden: false,
                            private: vec![],
                            mapping: None,
                            rules: vec![],
                            asked: None,
                            messages: vec![],
                            tidy: None,
                            check: None,
                            spans: vec![],
                            defaults: Vec::new(),
                        }),
                    });
                    (key, record)
                })
                .collect();
            return Ok(Refinement {
                sealed: false,
                export,
                name,
                base,
                members,
                optional: vec![],
                min: None,
                max: None,
                written: [None, None],
                one_of: false,
                fold: 0,
                with: vec![],
                requires: vec![],
                params: vec![],
                contract: vec![],
                error: false,
                pattern: None,
                choices: vec![],
                hidden: false,
                private: vec![],
                mapping: None,
                rules: vec![],
                asked: None,
                messages: vec![],
                tidy: None,
                check: None,
                spans: vec![],
                defaults: Vec::new(),
            });
        }
        let sealed = self.take("sealed");
        self.need("type")?;
        let name = self.type_name()?;
        if !sealed && self.take("=") {
            return union::members(self, name, export);
        }
        self.need("with")?;
        self.need("[")?;
        let written = self.peek();
        // `list<T>` reads as `T[]`.
        let base = match self.text() == "list" {
            true => self.ty()?,
            false => {
                let mut base = self.name()?;
                while self.take(".") {
                    base = format!("{base}.{}", self.name()?);
                }
                base
            }
        };
        if base == "interface" {
            return Err(diagnostic_at(
                "KS_TYPE",
                text!("Rules need int, handle or string. Write struct for a record"),
                written.start,
                written.end,
            ));
        }
        self.need("]")?;
        let rules = self.type_rules(name, base, false)?;
        Ok(Refinement {
            sealed,
            export,
            ..rules
        })
    }
    /// `else "..."` after a rule: plain text, shown where the rule fails.
    pub(super) fn rule_message(&mut self) -> Result<Option<String>> {
        if self.peek().newline || !self.take("else") {
            return Ok(None);
        }
        let t = self.bump();
        if t.text.starts_with(['\'', '"'])
            && let E::Str(text) = self.string(t)?
            && !text.is_empty()
            && text.chars().count() <= 256
        {
            return Ok(Some(text));
        }
        Err(t.error(text!(
            "Write a message in quotes, of at most 256 characters"
        )))
    }
    // The `{ min: 1 }` block of a `type` or of a struct field (`inline`).
    fn type_rules(&mut self, name: String, base: String, inline: bool) -> Result<Refinement> {
        self.tokens[self.at].block = !inline;
        self.need("{")?;
        let (mut min, mut max, mut choices) = (None, None, None);
        let mut written = [None, None];
        let mut one_of = false;
        let mut fold = 0u8;
        let mut pattern = None;
        let mut hidden = false;
        let mut messages = vec![];
        let (mut tidy, mut check) = (None, None);
        let mut methods: Vec<String> = vec![];
        while !matches!(self.text(), "}" | "") {
            // The methods of the type follow its rules.
            if self.text() == "fn" && self.ahead(1) != ":" {
                if inline {
                    return Err(self.peek().error("A field's rules hold no methods"));
                }
                self.type_method(&name, &mut methods)?;
                continue;
            }
            if !methods.is_empty() {
                let message = "A type block holds its rules first and then its methods";
                return Err(self.peek().error(message));
            }
            // A field's inline rules stay on their line when formatted.
            self.tokens[self.at].statement = !inline;
            let rule = self.bump();
            match rule.text {
                // Saying it twice is allowed. `false` cannot uncover a type.
                "hidden" if inline => {
                    return Err(rule.error(text!("Write hidden before the field type")));
                }
                "hidden" => {
                    self.need(":")?;
                    let value = self.bump();
                    if value.text != "true" {
                        return Err(value.error("Expected true"));
                    }
                    hidden = true;
                }
                "min" if min.is_some() => return Err(rule.error(text!("Duplicate min rule"))),
                "max" if max.is_some() => return Err(rule.error(text!("Duplicate max rule"))),
                "pattern" if pattern.is_some() => {
                    return Err(rule.error(text!("Duplicate pattern rule")));
                }
                "pattern" => {
                    self.need(":")?;
                    let first = self.at;
                    let t = self.bump();
                    // A constant by name: `@` as its flags, read by the
                    // compiler where the constant is known.
                    let named =
                        !t.pattern && t.text.starts_with(|c: char| c.is_alphabetic() || c == '_');
                    let (text, flags, end) = if named {
                        self.at = first;
                        let (name, _, end) = self.constant_path()?;
                        (name, "@".to_owned(), end)
                    } else if t.pattern
                        && let Some((text, flags)) = pattern_parts(t.text)
                    {
                        (text.to_owned(), flags.to_owned(), t.end)
                    } else if t.text.starts_with(['\'', '"'])
                        && let E::Str(text) = self.string(t)?
                    {
                        (text, String::new(), t.end)
                    } else {
                        return Err(t.error(text!("Write a pattern: /[a-z]+/")));
                    };
                    pattern = Some(Box::new((text, flags, t.start, end)));
                }
                "trim" | "lower" | "upper" => {
                    let bit = match rule.text {
                        "trim" => 1,
                        "lower" => 2,
                        _ => 4,
                    };
                    if fold & bit != 0 {
                        return Err(rule.error(text!("Duplicate mapping flag")));
                    }
                    fold |= bit;
                    if fold & 6 == 6 {
                        return Err(rule.error(text!("Use lower or upper, not both")));
                    }
                }
                "not" | "oneOf" if choices.is_some() => {
                    return Err(rule.error(text!("Use a single not or oneOf rule")));
                }
                "min" | "max" => {
                    self.need(":")?;
                    // A count of the language is a whole number. Another base
                    // may be written as its own values are.
                    let whole =
                        matches!(&*base, "int" | "handle" | "string") || base.ends_with("[]");
                    let (bound, text) = self.bound(whole)?;
                    let side = usize::from(rule.text == "max");
                    written[side] = text;
                    if side == 0 {
                        min = Some(bound)
                    } else {
                        max = Some(bound)
                    }
                }
                "not" | "oneOf" => {
                    self.need(":")?;
                    one_of = rule.text == "oneOf";
                    let text = self.text();
                    let named = text.starts_with(|c: char| c.is_alphabetic() || c == '_');
                    let items = match named {
                        // A constant that holds the list.
                        true => vec![self.expr(0)?],
                        false => self.list_items()?,
                    };
                    if one_of && items.is_empty() {
                        return Err(rule.error(text!("oneOf requires at least one value")));
                    }
                    choices = Some(items);
                }
                "tidy" if tidy.is_some() => return Err(rule.error(text!("Duplicate tidy rule"))),
                "check" if check.is_some() => return Err(rule.error(text!("Duplicate check rule"))),
                "tidy" | "check" => {
                    self.need(":")?;
                    let at = self.peek();
                    let named = self.expr(0)?;
                    if !path(&named) {
                        return Err(
                            at.error(text!("Write the name of a function, such as money.isIban"))
                        );
                    }
                    let slot = if rule.text == "tidy" {
                        &mut tidy
                    } else {
                        &mut check
                    };
                    *slot = Some(Box::new(named));
                }
                _ => {
                    return Err(rule.error(text!(
                        "Expected a type rule: a type block holds rules and then methods"
                    )));
                }
            }
            if matches!(
                rule.text,
                "min" | "max" | "pattern" | "not" | "oneOf" | "tidy" | "check"
            ) && let Some(message) = self.rule_message()?
            {
                messages.push((rule.text.to_owned(), message));
            }
            if !self.take(",")
                && !self.take(";")
                && !self.peek().newline
                && !matches!(self.text(), "}" | "")
            {
                return Err(self
                    .peek()
                    .error(text!("Expected a separator between type rules")));
            }
        }
        self.tokens[self.at].block = !inline;
        self.need("}")?;
        Ok(Refinement {
            sealed: false,
            export: false,
            members: vec![],
            optional: vec![],
            name,
            base,
            min,
            max,
            written,
            one_of,
            fold,
            with: vec![],
            requires: vec![],
            params: vec![],
            contract: vec![],
            error: false,
            pattern,
            choices: choices.unwrap_or_default(),
            messages,
            tidy,
            check,
            hidden,
            private: vec![],
            mapping: None,
            rules: vec![],
            asked: None,
            spans: vec![],
            defaults: Vec::new(),
        })
    }
    /// `fn` in a `type` block: a method of the type, kept as the function
    /// `#Name.method` with the value as `this`, as a method of a struct is.
    fn type_method(&mut self, name: &str, methods: &mut Vec<String>) -> Result<()> {
        self.tokens[self.at].statement = true;
        let token = self.peek();
        // A signature with no body is read too, so that it is named for what it
        // is and not as a missing brace.
        self.bodyless_ok = true;
        self.bodyless = false;
        let method = self.function();
        self.bodyless_ok = false;
        let mut method = method?;
        if std::mem::take(&mut self.bodyless) {
            return Err(token.error(text!(
                "Expected a type rule: a type block holds rules and then methods"
            )));
        }
        if RULE_KEYS.contains(&method.name.as_str()) {
            let message = "A method does not take the name of a type rule";
            return Err(token.error(message));
        }
        if methods.contains(&method.name) {
            return Err(token.error("Duplicate declaration member"));
        }
        methods.push(method.name.clone());
        record_limit(&token, methods.len(), name)?;
        method.name = format!("#{name}.{}", method.name);
        if let Some(generic) = method.generic.as_mut() {
            generic.params.insert(0, name.to_owned());
        }
        method.params.insert(
            0,
            Param {
                name: "this".into(),
                ty: name.to_owned(),
                optional: false,
                default: None,
                group: None,
                written: false,
                start: token.start,
                end: token.end,
            },
        );
        self.variants.push(Stmt {
            start: token.start,
            end: self.end(),
            kind: S::Fn(method),
        });
        self.member_end()
    }
    /// The whole number that a top-level `const` above the current place
    /// gives `name`, when it is written as one number.
    fn constant_bound(&self, name: &str) -> Option<i64> {
        let mut depth = 0usize;
        let mut found = None;
        for at in 0..self.at {
            match self.tokens[at].text {
                "{" | "(" | "[" => depth += 1,
                "}" | ")" | "]" => depth = depth.saturating_sub(1),
                "const" if depth == 0 => {
                    let rest = &self.tokens[at + 1..self.at];
                    let [first, rest @ ..] = rest else { continue };
                    let rest = match rest {
                        [colon, ty, rest @ ..] if colon.text == ":" && ty.text == "int" => rest,
                        rest => rest,
                    };
                    let [equals, rest @ ..] = rest else { continue };
                    if first.text != name || equals.text != "=" {
                        continue;
                    }
                    let (sign, rest) = match rest {
                        [minus, rest @ ..] if minus.text == "-" => ("-", rest),
                        rest => ("", rest),
                    };
                    let [number, rest @ ..] = rest else { continue };
                    // `5 * 2` is worked out, not written.
                    let alone = rest.first().is_none_or(|next| {
                        next.text == ";" || self.source[number.end..next.start].contains('\n')
                    });
                    if alone {
                        found = format!("{sign}{}", number.text).parse().ok();
                    }
                }
                _ => {}
            }
        }
        found
    }

    /// The const that a rule names, `MAX` or `limits.longest`, and where
    /// it stands.
    fn constant_path(&mut self) -> Result<(String, usize, usize)> {
        let at = self.peek();
        let named = self.expr(0)?;
        let mut parts = vec![];
        let mut part = &named;
        while let E::Property(base, name, false, _) = &part.kind {
            parts.push(name.as_str());
            part = base;
        }
        let E::Name(root) = &part.kind else {
            return Err(at.error("Write the name of a const, such as limits.longest"));
        };
        parts.push(root.as_str());
        parts.reverse();
        Ok((parts.join("."), named.start, named.end))
    }

    fn bound(&mut self, whole: bool) -> Result<(i64, Option<Box<str>>)> {
        let sign = usize::from(self.text() == "-");
        let text = self.ahead(sign);
        // `1s`, `1.5` or `1e3`, and not the name of a constant.
        let marked = text.starts_with(|c: char| c.is_ascii_digit())
            && (text.ends_with(|c: char| c.is_ascii_alphabetic())
                || text.contains(['.', 'e', 'E']));
        // A constant that this file does not write as one number, such as
        // an imported one: the compiler reads it.
        if sign == 0
            && text.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && !money_literal(text)
            && (self.ahead(1) == "." || self.constant_bound(text).is_none())
        {
            let (name, ..) = self.constant_path()?;
            return Ok((0, Some(format!("@{name}").into())));
        }
        if whole || !(money_literal(text) || marked) {
            return Ok((self.integer_bound()?, None));
        }
        if sign == 1 {
            self.bump();
            self.tokens[self.at - 1].right = true;
        }
        let number = self.bump().text;
        let written = match sign {
            1 => format!("-{number}"),
            _ => number.to_owned(),
        };
        Ok((0, Some(written.into())))
    }

    fn integer_bound(&mut self) -> Result<i64> {
        if self
            .text()
            .starts_with(|c: char| c.is_alphabetic() || c == '_')
        {
            let name = self.bump();
            return self.constant_bound(name.text).ok_or_else(|| {
                name.error(text!(
                    "A named bound is a const above the type, written as one whole number"
                ))
            });
        }
        let negative = self.take("-");
        if negative {
            self.tokens[self.at - 1].right = true;
        }
        let number = self.bump();
        // Parse the sign with the magnitude so i64::MIN is representable.
        let parsed = if negative {
            format!("-{}", number.text).parse()
        } else {
            number.text.parse()
        };
        parsed.map_err(|_| number.error(text!("Expected a signed 64-bit integer bound")))
    }
    // `private T` or `private set T` before a field's type. `true` is
    // `private set`. `private` already covers the value, so it never takes
    // `hidden` as well.
    fn access(&mut self) -> Result<Option<bool>> {
        let at = self.peek();
        let both = |end| {
            diagnostic_at(
                "KS_SYNTAX",
                text!("A private field is already hidden. Write private alone"),
                at.start,
                end,
            )
        };
        if self.text() == "hidden" && self.ahead(1) == "private" {
            return Err(both(self.tokens[self.at + 1].end));
        }
        if self.text() != "private" || !self.word_follows() {
            return Ok(None);
        }
        self.bump();
        if self.text() == "set" && self.word_follows() {
            self.bump();
            return Ok(Some(true));
        }
        if self.text() == "hidden" {
            return Err(both(self.peek().end));
        }
        Ok(Some(false))
    }
    /// `T catch fallback` after a parameter list.
    fn result_fallback(
        &mut self,
        vars: &[(String, Option<String>)],
        params: &[Param],
        result: Option<&str>,
    ) -> Result<Option<String>> {
        if vars.is_empty() || self.text() != "catch" || self.peek().newline {
            return Ok(None);
        }
        self.bump();
        let token = self.peek();
        let name = self.name()?;
        let free = vars
            .iter()
            .any(|(v, bound)| Some(v.as_str()) == result && bound.is_none());
        if !free
            || !params.iter().any(|p| {
                p.name == name
                    && Some(p.ty.as_str()) == result
                    && !p.optional
                    && p.default.is_none()
            })
            || self.bodyless_ok && !matches!(self.text(), "{" | "=>")
        {
            return Err(token.error(text!(
                "Write fn value<T>(fallback: T): T catch fallback, then the body"
            )));
        }
        Ok(Some(name))
    }
    fn result_type(&mut self) -> Result<Option<String>> {
        if self.take(":") {
            Ok(Some(self.ty()?))
        } else {
            Ok(None)
        }
    }
    /// `email(domains: ["a.com"])` and `uuid(version: 4)`: a type with a
    /// setting where it is used. It is written out as a type of its own, with
    /// the setting as its pattern, and gives that type's hidden name.
    fn setting(&mut self, base: String) -> Result<String> {
        let start = self.peek().start;
        self.join();
        let wanted = if base == "email" {
            "domains"
        } else {
            "version"
        };
        let named = self.bump();
        if named.text != wanted {
            return Err(named.error(text!("email takes domains, and uuid takes version")));
        }
        self.need(":")?;
        let pattern = if base == "email" {
            self.need("[")?;
            let mut domains = String::new();
            loop {
                let t = self.bump();
                let E::Str(domain) = self.string(t)? else {
                    return Err(t.error(text!("Expected a domain in quotes")));
                };
                if domain.is_empty()
                    || !domain
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                {
                    return Err(t.error(text!("Expected a domain such as \"example.com\"")));
                }
                if !domains.is_empty() {
                    domains.push('|');
                }
                domains += &domain.to_ascii_lowercase().replace('.', "\\.");
                if !self.take(",") || self.text() == "]" {
                    break;
                }
            }
            self.need("]")?;
            format!("[^@]+@(?:{domains})")
        } else {
            let t = self.bump();
            match t.text.parse::<u8>() {
                Ok(version @ 1..=8) => format!(".{{14}}{version}.{{21}}"),
                _ => return Err(t.error(text!("A uuid has version 1 to 8"))),
            }
        };
        self.tokens[self.at].left = true;
        self.need(")")?;
        let end = self.end();
        let name = format!("{base}#{start}");
        let rules = hidden_type(name.clone(), base, Some(pattern), (start, end));
        self.variants.push(Stmt {
            start,
            end,
            kind: S::Type(rules),
        });
        Ok(name)
    }

    fn ty(&mut self) -> Result<String> {
        // `hidden T` marks the whole type. A repeat changes nothing.
        let mut hidden = false;
        while self.text() == "hidden" && self.word_follows() {
            self.bump();
            hidden = true;
        }
        let mut ty = String::new();
        if self.text() == "fn" && self.ahead(1) == "(" {
            ty = self.signature()?;
            return Ok(if hidden { format!("hidden {ty}") } else { ty });
        }
        loop {
            let first = self.peek();
            let from = ty.len();
            ty += &self.name()?;
            // `models.Book.Field` names a block-declared enum in an import,
            // and a bundle's member adds a part of its own.
            for _ in 0..8 {
                if self.text() != "." {
                    break;
                }
                self.join();
                ty.push('.');
                ty += &self.name()?;
            }
            // Only these two words, so an ORM column's `email(unique)` stays.
            if self.text() == "("
                && self.glued()
                && matches!(&ty[from..], "email" | "uuid")
                && matches!(self.ahead(1), "domains" | "version")
                && self.ahead(2) == ":"
            {
                let base = ty.split_off(from);
                ty += &self.setting(base)?;
                if self.text() != "|" && self.text() != "?" {
                    break;
                }
            }
            if self.text() == "<" && !self.peek().newline && &ty[from..] == "set" {
                let start = self.peek().start;
                self.join();
                let at = self.peek();
                self.enter()?;
                let item = self.ty();
                self.depth -= 1;
                let item = item?;
                if item.contains(['|', '?', '[', '(', ' ']) {
                    return Err(at.error(text!("Expected one plain element type")));
                }
                self.tokens[self.at].left = true;
                let end = self.peek().end;
                self.need(">")?;
                // A type of its own, over the list it holds.
                let name = format!("set#{start}");
                let mut made = hidden_type(name.clone(), "set".into(), None, (start, end));
                made.members = vec![("#item".into(), item)];
                self.variants.push(Stmt {
                    start,
                    end,
                    kind: S::Type(made),
                });
                ty.truncate(from);
                ty += &name;
            } else if self.text() == "<"
                && !self.peek().newline
                && matches!(&ty[from..], "list" | "map")
            {
                // `list<T>` is the canonical spelling; the checker keeps the
                // element-first form `T[]` internally. `map<V>` stays as
                // written, and its keys are text.
                let map = &ty[from..] == "map";
                self.join();
                let at = self.peek();
                self.enter()?;
                let item = self.ty();
                self.depth -= 1;
                let item = item?;
                if item.contains('|')
                    || item.contains('?')
                    || item.starts_with("hidden ")
                    || item.starts_with("fn(")
                {
                    return Err(at.error(text!("Expected one plain element type")));
                }
                if map && self.text() == "," {
                    let mut error = self.peek().error(text!("Keys are text. Write map<V>"));
                    error["code"] = json!("KS_TYPE");
                    return Err(error);
                }
                self.tokens[self.at].left = true;
                self.need(">")?;
                ty.truncate(from);
                ty += &match map {
                    true => format!("map<{item}>"),
                    false => format!("{item}[]"),
                };
            } else if self.text() == "<"
                && self.glued()
                && ty[from..]
                    .rsplit('.')
                    .next()
                    .is_some_and(|word| word.starts_with(char::is_uppercase))
            {
                // `Page<Issue>`: a generic record's instance. Arguments are
                // plain types, so no comparison can appear here.
                self.join();
                self.enter()?;
                let mut args: Vec<String> = vec![];
                loop {
                    let at = self.peek();
                    let arg = self.ty();
                    let arg = match arg {
                        Ok(arg) => arg,
                        Err(error) => {
                            self.depth -= 1;
                            return Err(error);
                        }
                    };
                    let last = self.tokens[self.at - 1].end;
                    if arg.contains('|')
                        || arg.ends_with('?')
                        || arg.starts_with("hidden ")
                        || arg.starts_with("fn(")
                        || args.len() >= 8
                    {
                        self.depth -= 1;
                        return Err(diagnostic_at(
                            "KS_TYPE",
                            text!("A type argument is one plain type, at most 8 of them"),
                            at.start,
                            last,
                        ));
                    }
                    args.push(arg);
                    if !self.take(",") {
                        break;
                    }
                }
                self.depth -= 1;
                self.tokens[self.at].left = true;
                self.need(">")?;
                ty += &format!("<{}>", args.join(", "));
            }
            let brackets = self.peek();
            let mut depth = 0;
            while self.text() == "[" {
                self.tokens[self.at].left = true;
                self.bump();
                self.need("]")?;
                depth += 1;
            }
            if depth > 0 && !self.legacy {
                // `list<T>` is the only spelling. Offer the replacement text
                // for the whole type so an editor can apply it.
                let mut error = brackets.error(text!("Use list<T> instead of T[]"));
                error["code"] = json!("KS_RENAMED");
                error["replacement"] = json!("list<T>");
                error["start"] = json!(first.start);
                error["end"] = json!(self.tokens[self.at - 1].end);
                let mut item = format!("{}{}", &ty[from..], "[]".repeat(depth));
                let mut wrap = 0;
                while let Some(rest) = item.strip_suffix("[]") {
                    item = rest.to_owned();
                    wrap += 1;
                }
                error["certain"] = json!(true);
                error["fix"] = json!(format!(
                    "{}{item}{}",
                    "list<".repeat(wrap),
                    ">".repeat(wrap)
                ));
                return Err(error);
            }
            ty += &"[]".repeat(depth);
            if self.take("?") {
                self.tokens[self.at - 1].left = true;
                ty.push('?')
            }
            if self.text() != "|" || self.ahead(2) == ":" {
                break;
            }
            self.join();
            ty.push('|');
        }
        Ok(if hidden { format!("hidden {ty}") } else { ty })
    }
    /// `fn(T, U): R`, spelled canonically. A `?` or `|` after it belongs to
    /// the result, so no suffix applies to the whole signature.
    fn signature(&mut self) -> Result<String> {
        self.bump();
        self.tokens[self.at].left = true;
        self.need("(")?;
        self.enter()?;
        let mut params = vec![];
        while self.text() != ")" {
            if params.len() == SIGNATURE_PARAMS {
                return Err(self
                    .peek()
                    .error(text!("Too many parameters in a function type")));
            }
            params.push(self.ty()?);
            if !self.take(",") {
                break;
            }
        }
        self.tokens[self.at].left = true;
        self.need(")")?;
        let mut ty = format!("fn({})", params.join(", "));
        if self.text() == ":" {
            self.tokens[self.at].left = true;
            self.bump();
            ty += ": ";
            ty += &self.ty()?;
        }
        self.depth -= 1;
        Ok(ty)
    }
    /// The next token touches the one before it, as in `Page<`.
    fn glued(&self) -> bool {
        self.at > 0
            && !self.peek().newline
            && self.tokens[self.at - 1].end == self.tokens[self.at].start
    }
    fn word_follows(&self) -> bool {
        self.tokens
            .get(self.at + 1)
            .is_some_and(|next| next.word() && !next.newline)
    }
    // Whether space follows the current token.
    fn spaced(&self) -> bool {
        let next = self.tokens.get(self.at + 1);
        next.is_some_and(|t| t.start > self.peek().end)
    }
    // `?->`: two tokens with nothing between them, as `int?->cache()` also
    // has after a result type.
    fn safe_arrow(&self) -> bool {
        let next = self.tokens.get(self.at + 1);
        self.text() == "?" && next.is_some_and(|t| t.text == "->" && t.start == self.peek().end)
    }
    fn join(&mut self) {
        self.tokens[self.at].left = true;
        self.tokens[self.at].right = true;
        self.bump();
    }
    // Return the token after the argument list, ignoring nested calls.
    fn after_args(&self, mut offset: usize) -> usize {
        if self.ahead(offset) == "(" {
            let mut depth = 0;
            loop {
                match self.ahead(offset) {
                    "(" => depth += 1,
                    ")" if depth == 1 => return offset + 1,
                    ")" => depth -= 1,
                    "" => break,
                    _ => {}
                }
                offset += 1;
            }
        }
        offset
    }

    fn has_build_callback(&self) -> bool {
        let i = self.after_args(2);
        self.ahead(i) == "extends"
            || (self.ahead(i + 1) == "fn"
                && self.ahead(i + 2) == "build"
                && self.ahead(i + 4) != ")")
    }

    // `with [A, alias.B]`: the interfaces a record or model composes.
    fn with_list(&mut self) -> Result<Vec<String>> {
        let mut with = vec![];
        if self.take("with") {
            self.need("[")?;
            while self.text() != "]" {
                let mut path = self.name()?;
                while self.text() == "." && path.len() < 512 {
                    self.join();
                    path.push('.');
                    path += &self.name()?;
                }
                with.push(path);
                if with.len() > 8 {
                    return Err(self.peek().error(text!("Too many composed interfaces")));
                }
                if !self.take(",") {
                    break;
                }
            }
            self.need("]")?;
        }
        Ok(with)
    }
    fn named_scope(&mut self, export: bool) -> Result<S> {
        let t = self.peek();
        let alias = Box::new(Expr {
            kind: E::Name(self.name()?),
            start: t.start,
            end: t.end,
        });
        let token = self.peek();
        let name = self.name()?;
        let mut header = vec![];
        let mut args = if self.text() != "(" {
            vec![]
        } else if matches!(&alias.kind, E::Name(n) if n == "view")
            && self.ahead(2) == ":"
            && self.fenced_body()
        {
            self.view_params(&mut header)?
        } else {
            self.args(false)?
        };
        args.insert(
            0,
            Arg {
                label: None,
                value: Expr {
                    kind: E::Str(name.clone()),
                    start: token.start,
                    end: token.end,
                },
                start: token.start,
                end: token.end,
            },
        );
        let with_at = self.peek().start;
        let with = self.with_list()?;
        let mut children = self.children(true)?;
        if !with.is_empty() {
            // `#with` cannot be spelled, so no library hook can take its name.
            let mut child = Child::new("#with".into(), with_at, with_at);
            child.args = with
                .into_iter()
                .map(|path| Arg {
                    label: None,
                    value: Expr {
                        kind: E::Str(path),
                        start: with_at,
                        end: with_at,
                    },
                    start: with_at,
                    end: with_at,
                })
                .collect();
            children.insert(0, child);
        }
        children.extend(header);
        let value = Expr {
            kind: E::Scope(alias, args, children),
            start: t.start,
            end: self.end(),
        };
        if export {
            return Ok(S::Fn(factory(name, value)));
        }
        Ok(S::Bind {
            mode: "let".into(),
            name,
            ty: None,
            value,
        })
    }

    // Whether the block after the argument list opens with an html fence, or
    // with the `let` lines before one.
    fn fenced_body(&self) -> bool {
        let end = self.after_args(0);
        let body = self.ahead(end + 1);
        self.ahead(end) == "{" && (html_fence(body) || body == "let" || is_markup(body))
    }

    // `view Name(title: string?, count: int = 0)`. Plain types stay the
    // expressions they were. `?` and defaults travel in the hidden
    // `#optional` and `#default` children, which no source can spell.
    fn view_params(&mut self, header: &mut Vec<Child>) -> Result<Vec<Arg>> {
        self.tokens[self.at].left = true;
        self.need("(")?;
        let mut args = vec![];
        let (mut optional, mut defaults) = (vec![], vec![]);
        while self.text() != ")" {
            let start = self.peek().start;
            let label = self.name()?;
            self.need(":")?;
            let from = self.peek().start;
            let first = self.at;
            let mut ty = self.ty()?;
            let end = self.end();
            if ty.ends_with('?') {
                ty.pop();
                optional.push(Arg {
                    label: Some(label.clone()),
                    value: Expr {
                        kind: E::Null,
                        start: from,
                        end,
                    },
                    start,
                    end,
                });
            }
            // A dotted name keeps a span per part for the editor.
            let mut value: Option<Expr> = None;
            for t in &self.tokens[first..self.at] {
                if !t.word() {
                    continue;
                }
                value = Some(match value {
                    None => Expr {
                        kind: E::Name(t.text.into()),
                        start: t.start,
                        end: t.end,
                    },
                    Some(base) => Expr {
                        start: base.start,
                        end: t.end,
                        kind: E::Property(Box::new(base), t.text.into(), false, t.start),
                    },
                });
            }
            let plain = ty
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
            let value = match value {
                Some(value) if plain => value,
                _ => Expr {
                    kind: E::Name(ty),
                    start: from,
                    end,
                },
            };
            if self.take("=") {
                let value = self.expr(0)?;
                defaults.push(Arg {
                    label: Some(label.clone()),
                    start,
                    end: value.end,
                    value,
                });
            }
            args.push(Arg {
                label: Some(label),
                value,
                start,
                end: self.end(),
            });
            if !self.take(",") {
                break;
            }
        }
        self.need(")")?;
        for (name, args) in [("#optional", optional), ("#default", defaults)] {
            if let Some(first) = args.first() {
                let mut child = Child::new(name.into(), first.start, first.start);
                child.args = args;
                header.push(child);
            }
        }
        Ok(args)
    }

    // A named block owns one private callback. Its internal name cannot
    // collide with a source identifier, even with several blocks per file.
    fn named_builder(&mut self) -> Result<Function> {
        let alias = self.name()?;
        let name = self.name()?;
        let mut default = false;
        let mut parent = None;
        if self.text() == "(" {
            self.tokens[self.at].left = true;
            self.bump();
            while self.text() != ")" {
                if !default && self.take("default") {
                    default = true;
                } else if parent.is_none() && self.take("extends") {
                    self.need(":")?;
                    parent = Some(self.name()?);
                } else {
                    return Err(self
                        .peek()
                        .error(text!("Expected default or extends: name once")));
                }
                if !self.take(",") {
                    break;
                }
            }
            self.need(")")?;
        }
        if parent.is_none() && self.take("extends") {
            parent = Some(self.name()?);
        }
        self.tokens[self.at].block = true;
        self.need("{")?;
        let start = self.peek();
        self.tokens[self.at].statement = true;
        let mut f = self.function()?;
        if f.export || f.name != "build" || f.params.len() != 1 {
            return Err(start.error(text!("Expected fn build(value: Type)")));
        }
        let param = &mut f.params[0];
        if param.optional || param.default.is_some() || param.group.is_some() {
            return Err(start.error(text!("A builder requires one typed parameter")));
        }
        fn qualify(alias: &str, ty: &str) -> String {
            if ty.contains('.') {
                ty.to_owned()
            } else {
                format!("{alias}.{ty}")
            }
        }
        param.ty = qualify(&alias, &param.ty);
        f.result = Some(
            f.result
                .as_deref()
                .map_or_else(|| param.ty.clone(), |t| qualify(&alias, t)),
        );
        self.take(";");
        self.tokens[self.at].block = true;
        self.need("}")?;
        f.name = format!("#{alias}:{name}");
        f.builder = Some(Builder {
            alias,
            name,
            default,
            parent,
        });
        Ok(f)
    }

    fn function(&mut self) -> Result<Function> {
        let export = self.take("export");
        self.need("fn")?;
        self.function_from(export)
    }

    /// A function after its `fn` or `action` word.
    fn function_from(&mut self, export: bool) -> Result<Function> {
        let lambda = std::mem::take(&mut self.anonymous)
            || self.text() == "(" && self.at >= 4 && self.tokens[self.at - 2].text == "=";
        let name = if lambda { String::new() } else { self.name()? };
        // `fn label?(): string` of a contract: a struct may leave it out.
        if self.bodyless_ok && self.text() == "?" {
            self.tokens[self.at].left = true;
            self.bump();
            self.maybe = true;
        }
        let mut vars: Vec<(String, Option<String>)> = vec![];
        if !lambda && self.text() == "<" {
            self.join();
            loop {
                let var = self.type_name()?;
                let bound = if self.take(":") {
                    Some(self.ty()?)
                } else {
                    None
                };
                if vars.iter().any(|(v, _)| *v == var) || vars.len() >= 8 {
                    return Err(self
                        .peek()
                        .error(text!("Duplicate or too many type parameters")));
                }
                vars.push((var, bound));
                if !self.take(",") {
                    break;
                }
            }
            self.tokens[self.at].left = true;
            self.need(">")?;
        }
        self.tokens[self.at].left = true;
        self.need("(")?;
        let mut params = vec![];
        let mut group = 0;
        while self.text() != ")" {
            let wrapped = self.take("(");
            let first = params.len();
            let mut optional = false;
            let mut mixed = false;
            loop {
                let mut names = vec![];
                loop {
                    let t = self.peek();
                    names.push((t, self.name()?));
                    if self.text() != "|" {
                        break;
                    }
                    self.join();
                }
                if self.take("?") {
                    self.tokens[self.at - 1].left = true;
                    optional = true
                }
                let mut written = false;
                let ty = if lambda && self.text() != ":" {
                    "any".into()
                } else {
                    self.need(":")?;
                    let mark = self.peek();
                    written = self.text() == "written" && self.word_follows();
                    if written {
                        self.bump();
                    }
                    let ty = self.ty()?;
                    if written && !matches!(ty.trim_end_matches('?'), "string" | "string[]") {
                        return Err(diagnostic_at(
                            "KS_TYPE",
                            text!("written stands before string or list<string>"),
                            mark.start,
                            mark.end,
                        ));
                    }
                    ty
                };
                if names.len().saturating_mul(ty.len()) > 1024 * 1024 {
                    return Err(self
                        .peek()
                        .error(text!("Expanded choice type exceeds 1 MiB")));
                }
                for (t, name) in names {
                    params.push(Param {
                        written,
                        name,
                        ty: ty.clone(),
                        optional: false,
                        group: None,
                        default: None,
                        start: t.start,
                        end: t.end,
                    });
                }
                if !self.take("|") {
                    break;
                }
                mixed = true;
            }
            if mixed && (optional || (!wrapped && (first > 0 || self.text() == ","))) {
                return Err(self.peek().error(text!("Parenthesise the choice group")));
            }
            if wrapped {
                self.need(")")?;
                if self.take("?") {
                    self.tokens[self.at - 1].left = true;
                    optional = true
                }
            }
            if params.len() - first > 1 {
                if self.text() == "=" {
                    return Err(self.peek().error(text!("Choices cannot have defaults")));
                }
                for param in &mut params[first..] {
                    param.group = Some(group);
                    param.optional = optional;
                }
                group += 1;
            } else {
                if wrapped {
                    return Err(self.peek().error(text!("Expected two or more choices")));
                }
                params[first].optional = optional;
                if self.take("=") {
                    params[first].default = Some(self.expr(0)?)
                }
            }
            if !self.take(",") {
                break;
            }
        }
        self.need(")")?;
        let result = if !self.guard_ahead() && !self.apply_ahead() && self.take("->") {
            Some(self.ty()?)
        } else {
            self.result_type()?
        };
        let fallback = self.result_fallback(&vars, &params, result.as_deref())?;
        let mut guards = vec![];
        while self.guard_ahead() {
            guards.push(self.guard()?);
        }
        let mut applied = vec![];
        while self.apply_ahead() {
            applied.push(self.apply()?);
        }
        // Guards are the authorisation boundary, so no add-on ever reads as
        // wrapping one.
        if !applied.is_empty() && self.guard_ahead() {
            return Err(self.peek().error(text!("Write ->can before add-ons")));
        }
        if !applied.is_empty() && lambda {
            return Err(self.peek().error(text!("Add-ons go on declared functions")));
        }
        if !applied.is_empty() && self.bodyless_ok && !matches!(self.text(), "{" | "=>") {
            return Err(self
                .peek()
                .error(text!("A contract method cannot take an add-on")));
        }
        if !guards.is_empty() && self.bodyless_ok && !lambda && !matches!(self.text(), "{" | "=>") {
            return Err(self
                .peek()
                .error(text!("A contract method cannot declare a guard")));
        }
        let generic = (!vars.is_empty()).then(|| {
            // The body and the callee's casts see each variable as its bound,
            // or `any`. Call sites read the original spellings to infer.
            let erased: Vec<_> = vars
                .iter()
                .map(|(v, b)| (v.clone(), b.clone().unwrap_or_else(|| "any".into())))
                .collect();
            let original = Generic {
                vars: vars.iter().map(|(v, _)| v.clone()).collect(),
                bounds: vars.iter().map(|(_, b)| b.clone()).collect(),
                params: params.iter().map(|p: &Param| p.ty.clone()).collect(),
                result: result.clone(),
                record: false,
                fallback,
            };
            for p in &mut params {
                p.ty = substitute(&p.ty, &erased);
            }
            Box::new(original)
        });
        let result = match (&generic, result) {
            (Some(g), Some(_)) => Some(substitute(
                g.result.as_deref().unwrap_or("any"),
                &vars
                    .iter()
                    .map(|(v, b)| (v.clone(), b.clone().unwrap_or_else(|| "any".into())))
                    .collect::<Vec<_>>(),
            )),
            (_, result) => result,
        };
        let body = self.function_body(lambda)?;
        // Outside any `catch` or `finally` of the function, so neither runs on
        // a refusal.
        let names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
        let body = guards
            .into_iter()
            .map(|(policy, start, end)| Stmt {
                kind: S::Guard(policy, names.clone()),
                start,
                end,
            })
            .chain(applied)
            .chain(body)
            .collect();
        Ok(Function {
            builder: None,
            generic,
            name,
            export,
            params,
            result,
            body,
        })
    }
    /// `{ .. }` or `=> value`, with any `catch` and `finally` after it.
    fn function_body(&mut self, lambda: bool) -> Result<Vec<Stmt>> {
        let body = if self.text() == "=>" {
            // The formatter joins a split arrow. Everything else keeps the
            // arrow and the start of the body on the header line, as loops do.
            if self.legacy {
                self.bump();
            } else {
                self.inline_arrow()?;
            }
            if matches!(
                self.text(),
                "echo" | "return" | "if" | "while" | "for" | "try"
            ) || (self.text() == "throw" && self.ahead(1) == "if")
            {
                vec![self.statement(false)?]
            } else {
                self.returned_expression()?
            }
        } else if std::mem::take(&mut self.bodyless_ok) && !lambda && self.text() != "{" {
            self.bodyless = true;
            vec![]
        } else {
            let body = self.block()?;
            self.braced = self.at;
            body
        };
        if matches!(self.text(), "catch" | "finally") && !self.bodyless {
            let start = body.first().map_or(self.end(), |s| s.start);
            return Ok(vec![Stmt {
                start,
                kind: self.handlers(body, true)?,
                end: self.end(),
            }]);
        }
        Ok(body)
    }
    // `name<`, `name(` or `name on` after `modifier`, at token offset `at`.
    fn add_on_declared(&self, at: usize) -> bool {
        self.tokens
            .get(self.at + at)
            .is_some_and(|name| name.word() && !name.newline)
            && matches!(self.ahead(at + 1), "<" | "(" | "on")
    }
    /// `modifier name<T>(a: int = 1) on fn(A, T): R`, with an optional body.
    fn add_on(&mut self, export: bool) -> Result<AddOn> {
        self.bump();
        let token = self.peek();
        let name = self.name()?;
        if name == "can" {
            return Err(token.error(text!("->can is the built-in guard")));
        }
        let mut vars = vec![];
        if self.text() == "<" {
            self.join();
            loop {
                let at = self.peek();
                let var = self.type_name()?;
                if vars.contains(&var) || vars.len() >= 8 {
                    return Err(at.error(text!("Duplicate or too many type parameters")));
                }
                vars.push(var);
                if !self.take(",") {
                    break;
                }
            }
            self.tokens[self.at].left = true;
            self.need(">")?;
        }
        let mut inputs = vec![];
        if self.text() == "(" {
            self.tokens[self.at].left = true;
            self.bump();
            while self.text() != ")" {
                let token = self.peek();
                let name = self.name()?;
                self.need(":")?;
                inputs.push(Param {
                    name,
                    ty: self.ty()?,
                    optional: false,
                    default: if self.take("=") {
                        Some(self.expr(0)?)
                    } else {
                        None
                    },
                    group: None,
                    written: false,
                    start: token.start,
                    end: token.end,
                });
                if !self.take(",") {
                    break;
                }
            }
            self.need(")")?;
        }
        self.need("on")?;
        self.need("fn")?;
        self.tokens[self.at].left = true;
        self.need("(")?;
        let params = if self.text() == ".." {
            self.tokens[self.at].left = true;
            self.tokens[self.at].right = true;
            self.bump();
            None
        } else {
            let mut params = vec![];
            while self.text() != ")" {
                params.push(self.ty()?);
                if !self.take(",") {
                    break;
                }
            }
            Some(params)
        };
        self.need(")")?;
        let result = self.result_type()?;
        let body = match self.text() {
            "{" | "=>" => Some(self.function_body(false)?),
            _ => None,
        };
        Ok(AddOn {
            name,
            export,
            vars,
            inputs,
            params,
            result,
            body,
        })
    }
    // `->name(`. `->fn(..)` is a function result type, and `_` is the
    // editor's placeholder for a member not yet typed.
    fn apply_ahead(&self) -> bool {
        self.text() == "->"
            && self.ahead(2) == "("
            && !matches!(self.ahead(1), "can" | "fn" | "_")
            && self.tokens.get(self.at + 1).is_some_and(|t| t.word())
    }
    fn apply(&mut self) -> Result<Stmt> {
        let start = self.peek().start;
        self.join();
        let at = self.peek().start;
        let name = self.name()?;
        let value = Expr {
            end: at + name.len(),
            kind: E::Name(name),
            start: at,
        };
        self.tokens[self.at].right = true;
        let args = self.args(false)?;
        Ok(Stmt {
            kind: S::Apply(value, args),
            start,
            end: self.end(),
        })
    }
    fn guard_ahead(&self) -> bool {
        self.text() == "->" && self.ahead(1) == "can" && self.ahead(2) == "("
    }
    /// `->can(name)` or `->can(alias.name)`, with the policy and its span.
    fn guard(&mut self) -> Result<(Expr, usize, usize)> {
        let start = self.peek().start;
        self.join();
        self.bump();
        self.tokens[self.at].left = true;
        self.tokens[self.at].right = true;
        self.need("(")?;
        let at = self.peek().start;
        let name = self.name()?;
        let mut end = at + name.len();
        let mut policy = Expr {
            kind: E::Name(name),
            start: at,
            end,
        };
        if self.text() == "." {
            self.join();
            let member_at = self.peek().start;
            let member = self.name()?;
            end = member_at + member.len();
            policy = Expr {
                kind: E::Property(Box::new(policy), member, false, member_at),
                start: at,
                end,
            };
        }
        if self.text() != ")" {
            return Err(self
                .peek()
                .error(text!("->can takes one declared policy function")));
        }
        let close = self.bump().end;
        Ok((policy, start, close))
    }
    fn string(&mut self, t: Token<'a>) -> Result<E> {
        let end = t.end - 1;
        let mut start = t.start + 1;
        if t.text.starts_with('\'') {
            let mut value = String::new();
            let mut chars = self.source[start..end].chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\\' && matches!(chars.peek(), Some('\'' | '\\')) {
                    value.push(chars.next().unwrap())
                } else {
                    value.push(c)
                }
            }
            return Ok(E::Str(value));
        }
        let decode = |a: usize, b: usize| {
            unescape(&self.source[a..b]).ok_or_else(|| t.error(text!("Invalid string escape")))
        };
        let mut parts = vec![];
        let mut cursor = Lexer::new(self.source, start);
        while cursor.pos < end {
            match cursor.advance() {
                Some('\\') => cursor.escape(),
                Some('{') => {
                    let mut stop = cursor.pos - 1;
                    if stop > start && self.source.as_bytes()[stop - 1] == b'$' {
                        stop -= 1
                    }
                    if stop > start {
                        parts.push(Expr {
                            start,
                            end: stop,
                            kind: E::Str(decode(start, stop)?),
                        })
                    }
                    let offset = cursor.pos;
                    let close = cursor.interpolation(self.depth + 1)?;
                    let mut p = Parser::new(&self.source[..close], offset, self.depth)?;
                    p.allow_assert = self.allow_assert;
                    p.legacy = self.legacy;
                    parts.push(p.expr(0)?);
                    self.height = self.height.max(p.height);
                    p.need("")?;
                    start = cursor.pos;
                }
                _ => {}
            }
        }
        if parts.is_empty() {
            return Ok(E::Str(decode(start, end)?));
        }
        if start < end {
            parts.push(Expr {
                start,
                end,
                kind: E::Str(decode(start, end)?),
            })
        }
        Ok(E::Interpolate(parts))
    }

    /// The type on the line of a ```` ```json ```` block, which starts at `from`.
    fn fence_type(&mut self, from: usize, written: &str) -> Result<Box<(String, usize, usize)>> {
        let end = from + written.trim_end().len();
        let mut p = Parser::new(&self.source[..end], from, self.depth)?;
        let start = p.peek().start;
        let ty = p.ty()?;
        p.need("")?;
        // `set<T>` declares a type, which JSON cannot hold.
        if !p.variants.is_empty() {
            return Err(diagnostic_at(
                "KS_TYPE",
                text!("JSON holds no set"),
                start,
                end,
            ));
        }
        Ok(Box::new((ty, start, end)))
    }

    // A retired symbol for a logical operator. The formatter rewrites it.
    fn retired(&self, t: Token<'a>, word: &str) -> Result<()> {
        if self.legacy {
            return Ok(());
        }
        let mut error = t.error(&format!("Use {word} instead of {}", t.text));
        error["replacement"] = json!(word);
        Err(error)
    }
    /// A word of another language at the cursor, with what KScript writes.
    #[cold]
    fn foreign(&self, message: &str, ours: &str) -> Value {
        let mut error = self.peek().error(message);
        error["fix"] = json!(ours);
        error
    }
    /// Whether an import of this file gave itself the word as its name.
    fn aliased(&self, word: &str) -> bool {
        let named = |pair: &[Token]| pair[0].text == "as" && pair[1].text == word;
        self.tokens.windows(2).any(named)
    }
    /// `x++` and `x--` at the end of a statement.
    fn counting(&self, op: &str) -> Result<()> {
        let second = self.tokens.get(self.at + 1);
        let next = self.tokens.get(self.at + 2);
        if matches!(op, "+" | "-")
            && let Some(second) = second
            && second.text == op
            && second.start == self.peek().end
            && next.is_none_or(|t| t.newline || matches!(t.text, "" | ";" | "}" | ")"))
        {
            let ours = if op == "+" { " += 1" } else { " -= 1" };
            let text = format!("Write x{ours} to change x by one");
            let mut error = diagnostic_at("KS_SYNTAX", &text, self.peek().start, second.end);
            error["fix"] = json!(ours);
            return Err(error);
        }
        Ok(())
    }
    // `{ value }` in an `if` expression.
    fn branch_value(&mut self) -> Result<Expr> {
        self.need("{")?;
        let value = self.expr(0)?;
        self.need("}")?;
        Ok(value)
    }
    fn if_expression(&mut self) -> Result<E> {
        self.enter()?;
        self.bump();
        let test = self.condition()?;
        let yes = self.branch_value()?;
        if self.text() != "else" {
            let mut error = self
                .peek()
                .error(text!("An if expression needs an else branch"));
            error["expected"] = json!("else");
            return Err(error);
        }
        self.bump();
        let no = if self.text() == "if" {
            let start = self.peek().start;
            let kind = self.if_expression()?;
            Expr {
                kind,
                start,
                end: self.end(),
            }
        } else {
            self.branch_value()?
        };
        self.depth -= 1;
        Ok(E::Ternary(Box::new(test), Box::new(yes), Box::new(no)))
    }
    /// `catch =>`, `catch Name =>`, `catch errors.Name | Other =>`.
    fn recovers(&self) -> bool {
        let mut at = 1;
        while matches!(self.ahead(at + 1), "." | "|") {
            at += 2;
        }
        self.ahead(1) == "=>" || self.ahead(at + 1) == "=>"
    }
    // The last arm of a `match`: `any =>`, or `_ =>` until libraries move.
    // `any` is a type name elsewhere and an ordinary word in a longer pattern.
    fn catch_all(&self) -> bool {
        self.text() == "_" || self.text() == "any" && self.ahead(1) == "=>"
    }
    // Kept out of `atom` and `expr`: those recurse once per nesting level, so
    // their stack frames stay small.
    fn match_expression(&mut self) -> Result<E> {
        let alone = std::mem::take(&mut self.alone);
        let word = self.bump();
        let input = self.condition()?;
        self.tokens[self.at].block = true;
        self.need("{")?;
        let mut cases = vec![];
        while self.text() != "}" && !self.catch_all() {
            if self.text().is_empty() {
                let mut error = self.peek().error(text!("Add an `any` arm"));
                error["expected"] = json!("any");
                return Err(error);
            }
            self.tokens[self.at].statement = true;
            let arm = self.peek();
            let pattern = self.arm_patterns()?;
            // The arm is what is wrong, and not the match around it.
            self.need("=>").map_err(|error| moved(error, arm))?;
            cases.push((pattern, self.arm_body(alone)?));
            self.take(",");
        }
        let mut fallback = None;
        if self.catch_all() {
            self.tokens[self.at].statement = true;
            let word = self.bump();
            self.need("=>")?;
            fallback = Some(((word.start, word.end), Box::new(self.arm_body(alone)?)));
            self.take(",");
        } else if cases.is_empty() {
            let mut error = word.error(text!("Add an `any` arm"));
            error["expected"] = json!("any");
            return Err(error);
        }
        self.tokens[self.at].block = true;
        self.need("}")?;
        Ok(E::Match(Box::new(input), cases, fallback))
    }
    fn arm_patterns(&mut self) -> Result<Expr> {
        let first = self.expr(0)?;
        if self.text() != "," {
            return Ok(first);
        }
        let start = first.start;
        let mut patterns = vec![first];
        while self.take(",") {
            if self.catch_all() {
                return Err(self
                    .peek()
                    .error(text!("`any` takes what is left, so it stands alone")));
            }
            patterns.push(self.expr(0)?);
        }
        let end = self.end();
        Ok(Expr {
            start,
            end,
            kind: E::Either(patterns),
        })
    }

    // `{` opens statements, unless it opens a map: `{}` or `{key: ..}`.
    fn statements_ahead(&self) -> bool {
        let first = self.ahead(1);
        let key = first.starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '"' | '\''))
            && self.ahead(2) == ":";
        self.text() == "{" && first != "}" && !key
    }

    /// `alone`: the match is a line of its own, so `if` in an arm is one too.
    fn arm_body(&mut self, alone: bool) -> Result<Expr> {
        let start = self.peek().start;
        let outer = std::mem::replace(&mut self.condition, false);
        let kind = if self.statements_ahead() {
            E::Block(self.block()?)
        } else if matches!(self.text(), "echo" | "return" | "break" | "continue")
            || alone && self.text() == "if"
        {
            E::Block(vec![self.statement(false)?])
        } else {
            let value = self.expr(0)?;
            if !matches!(self.text(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
                self.condition = outer;
                return Ok(value);
            }
            let (name, path) = match value.kind {
                E::Name(name) => (name, vec![]),
                _ => self.path(value)?,
            };
            let op = self.bump().text.into();
            let value = self.expr(0)?;
            E::Block(vec![Stmt {
                start,
                end: value.end,
                kind: S::Assign {
                    name,
                    path,
                    op,
                    value,
                },
            }])
        };
        self.condition = outer;
        Ok(Expr {
            start,
            end: self.end(),
            kind,
        })
    }

    // `a not in b` is `not (a in b)`.
    fn not_in(&mut self, left: Box<Expr>) -> Result<E> {
        self.bump();
        self.bump();
        let right = self.expr(7)?;
        self.height += 1;
        let inner = Expr {
            start: left.start,
            end: right.end,
            kind: E::Binary(left, "in".into(), Box::new(right)),
        };
        Ok(E::Unary("not".into(), Box::new(inner)))
    }
    fn atom(&mut self) -> Result<E> {
        if std::mem::take(&mut self.implicit) {
            return Ok(E::Name(IMPLICIT.into()));
        }
        let t = self.peek();
        if t.pattern {
            self.bump();
            return Ok(E::Regex(t.text.into()));
        }
        if t.route {
            self.bump();
            // `/a*/` is no path, so it can only be a pattern.
            return match route(t.text, t.start) {
                Err(_) if path_pattern(t.text) => Ok(E::Regex(t.text.into())),
                other => other,
            };
        }
        match t.text {
            "if" => self.if_expression(),
            "fn" if self.ahead(1) == "(" => {
                self.anonymous = true;
                Ok(E::Fn(Box::new(self.function()?)))
            }
            // A shorthand callback: a property or method chain on the
            // element, such as `.active`, `.user.name` or `->trim()`.
            "." | "->" if self.tokens.get(self.at + 1).is_some_and(|t| t.word()) => {
                self.implicit = true;
                let body = self.expr(13)?;
                Ok(E::Fn(Box::new(Function {
                    builder: None,
                    generic: None,
                    name: String::new(),
                    export: false,
                    params: vec![Param {
                        name: IMPLICIT.into(),
                        ty: "any".into(),
                        optional: false,
                        default: None,
                        group: None,
                        written: false,
                        start: t.start,
                        end: t.start,
                    }],
                    result: None,
                    body: vec![Stmt {
                        start: body.start,
                        end: body.end,
                        kind: S::Return(Some(body)),
                    }],
                })))
            }
            "match" if !matches!(self.ahead(1), "(" | "." | "->" | "=" | "") => {
                self.match_expression()
            }
            "parallel" if self.parallel_block() => self.parallel(),
            "spawn" if self.takes_name() => {
                self.bump();
                Ok(E::Spawn(Box::new(self.expr(0)?)))
            }
            "await" if self.takes_name() => {
                self.bump();
                let t = self.bump();
                Ok(E::Await(Box::new(Expr {
                    start: t.start,
                    end: t.end,
                    kind: E::Name(t.text.into()),
                })))
            }
            "throw" => self.thrown(),
            "null" => {
                self.bump();
                Ok(E::Null)
            }
            "true" | "false" => {
                self.bump();
                Ok(E::Bool(t.text == "true"))
            }
            "not" | "!" | "-" | "+" => {
                if t.text == "!" {
                    self.retired(t, "not")?;
                }
                // A space between a minus and a number that a member or method
                // follows means something, so the formatter keeps it.
                let next = self.tokens.get(self.at + 1);
                let apart = t.text == "-"
                    && next.is_some_and(|n| {
                        n.start > t.end && n.text.starts_with(|c: char| c.is_ascii_digit())
                    })
                    && self
                        .tokens
                        .get(self.at + 2)
                        .is_some_and(|next| matches!(next.text, "." | "?." | "->"));
                self.tokens[self.at].right = !matches!(t.text, "not" | "!") && !apart;
                self.bump();
                // A minus written directly before a number belongs to it when a
                // member or method follows: `-5->abs()` is 5, and `- 5->abs()`
                // is -(5->abs()).
                let onto = t.text == "-"
                    && !apart
                    && self.text().starts_with(|c: char| c.is_ascii_digit())
                    && self
                        .tokens
                        .get(self.at + 1)
                        .is_some_and(|next| matches!(next.text, "." | "?." | "->"));
                // The magnitude of the minimum integer has no positive
                // literal. A following postfix still binds first. A bracket
                // on the next line starts another statement.
                let postfix = match self.tokens.get(self.at + 1) {
                    Some(next) if matches!(next.text, "(" | "[") => !next.newline,
                    Some(next) => matches!(next.text, "." | "?." | "->"),
                    None => false,
                };
                if t.text == "-" && self.text() == "9223372036854775808" && !postfix {
                    self.bump();
                    return Ok(E::Int(i64::MIN));
                }
                if onto {
                    match self.atom()? {
                        E::Int(n) => return Ok(E::Int(-n)),
                        E::Float(n) => return Ok(E::Float(-n)),
                        // A duration keeps the minus as an operator.
                        _ => self.at -= 1,
                    }
                }
                // `**` binds tighter than a sign before it: `-2 ** 2` is -4.
                let binds = if matches!(t.text, "-" | "+") { 10 } else { 12 };
                Ok(E::Unary(t.text.into(), Box::new(self.expr(binds)?)))
            }
            "(" => {
                self.bump();
                let x = self.expr(0)?;
                self.need(")")?;
                Ok(x.kind)
            }
            "[" => Ok(E::List(self.list_items()?)),
            "{" => {
                self.bump();
                let mut items = vec![];
                let mut keys = vec![];
                while self.text() != "}" {
                    let key = self.bump();
                    keys.push((key.start, key.end));
                    let name = if key.word() {
                        key.text.into()
                    } else if key.text.starts_with(['\'', '"'])
                        && let E::Str(s) = self.string(key)?
                    {
                        s
                    } else {
                        return Err(key.error(text!("Expected a literal map key")));
                    };
                    self.need(":")?;
                    items.push((name, self.expr(0)?));
                    if !self.take(",") {
                        break;
                    }
                }
                self.need("}")?;
                Ok(E::Map(items, keys))
            }
            s if s.starts_with(['\'', '"']) => {
                self.bump();
                self.string(t)
            }
            s if s.starts_with("```") => {
                self.bump();
                let marks = s.bytes().take_while(|&byte| byte == b'`').count();
                let (label, raw) = s[marks..s.len() - marks]
                    .split_once('\n')
                    .ok_or_else(|| t.error(text!("Expected text block")))?;
                let body = raw.trim_end_matches([' ', '\t']);
                let body = body
                    .strip_suffix("\r\n")
                    .or_else(|| body.strip_suffix('\n'))
                    .unwrap_or(raw);
                let label = label.trim_end_matches('\r');
                // A closing fence that stands alone on its line sets the indent.
                let lines = raw.trim_end_matches([' ', '\t']);
                let indent = match lines.is_empty() || lines.ends_with('\n') {
                    true => &raw[lines.len()..],
                    false => "",
                };
                let from = t.start + marks + 1 + s[marks..].find('\n').unwrap_or_default();
                under_indented(body, indent, from)?;
                let (label, shape) = match label.strip_prefix("json ") {
                    Some(written) => ("json", Some(self.fence_type(t.start + marks + 5, written)?)),
                    None => (label, None),
                };
                Ok(if label.is_empty() {
                    E::Str(block_text(body, indent).into_owned())
                } else {
                    E::Fence {
                        label: label.into(),
                        start: t.start + marks,
                        from,
                        body: body.into(),
                        indent: indent.into(),
                        shape,
                    }
                })
            }
            s if t.bare => {
                self.bump();
                Ok(E::Str(s.into()))
            }
            s if s.starts_with('@') => {
                self.bump();
                Ok(E::Handle(s.into()))
            }
            s if s.starts_with(|c: char| c.is_ascii_digit()) => {
                self.bump();
                if s.ends_with(|c: char| c.is_ascii_alphabetic()) {
                    Ok(E::Duration(s.into()))
                } else if s.contains(['.', 'e', 'E']) {
                    s.parse::<f64>()
                        .ok()
                        .filter(|x| x.is_finite())
                        .map(E::Float)
                        .ok_or_else(|| t.error("Invalid float"))
                } else {
                    s.parse()
                        .map(E::Int)
                        .map_err(|_| t.error(text!("Integer overflow")))
                }
            }
            s if money_literal(s) => {
                self.bump();
                Ok(E::Money(s.into()))
            }
            _ => {
                let name = E::Name(self.name()?);
                if !self.import_body() {
                    return Ok(name);
                }
                self.import_block(
                    Box::new(Expr {
                        kind: name,
                        start: t.start,
                        end: t.end,
                    }),
                    vec![],
                )
            }
        }
    }

    // Contextual: `parallel` is a keyword only when a brace follows on its
    // line and no import took the name for a library block. In a condition
    // the brace opens the body unless an entry follows.
    fn parallel_block(&self) -> bool {
        self.ahead(1) == "{"
            && !self.tokens[self.at + 1].newline
            && (!self.condition || self.ahead(3) == ":")
            && !self
                .tokens
                .windows(2)
                .any(|pair| pair[0].text == "as" && pair[1].text == "parallel")
    }

    // Contextual, as `parallel` is: a name stands on the same line.
    fn takes_name(&self) -> bool {
        let next = self.ahead(1);
        self.word_follows()
            && !matches!(
                next,
                "and" | "or" | "in" | "is" | "as" | "if" | "else" | "catch" | "with" | "where"
            )
    }

    fn parallel(&mut self) -> Result<E> {
        self.bump();
        let start = self.peek().start;
        self.tokens[self.at].block = true;
        self.need("{")?;
        let mut entries = vec![];
        let mut keys = vec![];
        loop {
            self.tokens[self.at].statement = true;
            if !self.peek().word() {
                return Err(self.peek().error(text!("Expected a field name")));
            }
            let key = self.bump();
            keys.push((key.start, key.end));
            self.need(":")?;
            entries.push((key.text.into(), self.expr(0)?));
            if !self.take(",") || self.text() == "}" {
                break;
            }
        }
        self.tokens[self.at].block = true;
        self.need("}")?;
        Ok(E::Parallel(Box::new(Expr {
            start,
            end: self.end(),
            kind: E::Map(entries, keys),
        })))
    }

    fn import_body(&self) -> bool {
        self.text() == "{"
            && !self.peek().newline
            && (!self.condition || self.ahead(2) == ":")
            && !self.opens_fields()
    }

    // Whether this brace is the one of `throw if cond {`: the condition of
    // that form ends at the first brace outside its brackets.
    fn opens_fields(&self) -> bool {
        self.fields_follow.is_some_and(|from| {
            let depth = self.tokens[from..self.at].iter().map(|t| match t.text {
                "(" | "[" | "{" => 1,
                ")" | "]" | "}" => -1,
                _ => 0,
            });
            depth.sum::<i32>() == 0
        })
    }

    fn import_block(&mut self, alias: Box<Expr>, mut args: Vec<Arg>) -> Result<E> {
        self.height = self.height.max(2);
        if self.body_contains(|i| self.ahead(i) == "fn" && self.ahead(i + 1) != "(") {
            return Ok(E::Scope(alias, args, self.children(true)?));
        }
        if self.ahead(2) != "(" || self.ahead(1) == "}" {
            // Fields following a parameter list participate in the same call.
            let target = Box::new(Expr {
                // The synthetic block target marks the boundary between arguments and fields.
                start: self.peek().start,
                end: self.peek().end,
                kind: E::Property(alias, "block".into(), false, self.peek().start),
            });
            let fields = self.args(true)?;
            if args.is_empty() {
                args = fields;
            } else {
                args.extend(fields);
            }
            return Ok(E::Call(target, args));
        }
        Ok(E::Scope(alias, args, self.children(false)?))
    }

    // Inspect only direct members. A nested function or handler belongs
    // to its own block and must not affect the enclosing grammar.
    fn body_contains(&self, matches: impl Fn(usize) -> bool) -> bool {
        let mut depth = 0;
        for i in 1.. {
            match self.ahead(i) {
                "" => break,
                "}" | ")" | "]" if depth == 0 => break,
                _ if depth == 0 && matches(i) => return true,
                "{" | "(" | "[" => depth += 1,
                "}" | ")" | "]" => depth -= 1,
                _ => {}
            }
        }
        false
    }

    // A call followed by an inline handler cannot be a plain statement.
    // Leave ordinary call expressions intact for the library to resolve.
    fn child_handlers(&self) -> bool {
        self.body_contains(|i| {
            let member = self.tokens[self.at + i];
            if !member.word()
                || self.ahead(i + 1) != "("
                || (i > 1 && !member.newline && self.ahead(i - 1) != ";")
                || matches!(member.text, "if" | "while" | "return" | "echo" | "throw")
            {
                return false;
            }
            let mut next = self.after_args(i + 1);
            while self.ahead(next) == "->" {
                next = self.after_args(next + 2);
            }
            self.ahead(next) == "=>"
                || (self.ahead(next) == "{"
                    && !matches!(self.ahead(next + 2), ":" | "(")
                    && self.ahead(next + 1) != "}")
        })
    }

    /// `action close(` or `computed caption(` in a block. Each is a word only
    /// here, so a field or a child may still have that name.
    fn member_ahead(&self) -> bool {
        matches!(self.text(), "action" | "computed") && self.word_follows() && self.ahead(2) == "("
    }

    /// `look ui =>` or `look ui {`, a word only here as well.
    fn look_ahead(&self) -> bool {
        self.text() == "look" && self.word_follows() && matches!(self.ahead(2), "=>" | "{")
    }

    /// `rule a < b`. A hook of that name takes brackets: `rule(..)`.
    fn rule_ahead(&self) -> bool {
        let next = self.tokens.get(self.at + 1);
        self.text() == "rule"
            && next.is_some_and(|t| !t.newline)
            && !matches!(
                self.ahead(1),
                "(" | ":" | "?" | "->" | "=>" | "=" | "{" | "}" | ";" | "," | ""
            )
    }

    fn children(&mut self, typed: bool) -> Result<Vec<Child>> {
        self.enter()?;
        self.tokens[self.at].block = true;
        self.need("{")?;
        let mut children: Vec<Child> = vec![];
        let mut properties = 0;
        while self.text() != "}" {
            self.tokens[self.at].statement = true;
            let start = self.peek().start;
            if self.text().starts_with('@') {
                return Err(
                    self.attribute_error(text!("Block fields take /// docs, not attributes"))
                );
            }
            // The styles of a view. `kscript css --components` collects them
            // into one file, and the program holds nothing of them.
            if typed && self.text().starts_with("```css") {
                self.expr(0)?;
                continue;
            }
            let markup = is_markup(self.text());
            let mut child =
                if typed && children.is_empty() && self.text() == "let" && self.word_follows() {
                    // The locals of a view, before its fence. `#let` cannot be
                    // spelled either.
                    let mut locals = vec![];
                    loop {
                        self.tokens[self.at].statement = true;
                        locals.push(self.statement(false)?);
                        let next = usize::from(self.text() == ";");
                        if self.ahead(next) != "let" || next == 0 && !self.peek().newline {
                            break;
                        }
                        self.at += next;
                    }
                    let mut child = Child::new("#let".into(), start, self.end());
                    child.body = Some(locals);
                    child
                } else if typed && (markup || self.text().starts_with("```")) {
                    // A fenced view (F14 B): `html` text the compiler checks. The
                    // child keeps the text and the byte offset where it starts.
                    // Markup written directly in a view block is the same text.
                    let token = self.peek();
                    let (from, body, indent) = if markup {
                        self.bump();
                        (token.start, token.text.to_owned(), Box::default())
                    } else {
                        let value = self.expr(0)?;
                        let E::Fence {
                            label,
                            from,
                            body,
                            indent,
                            ..
                        } = value.kind
                        else {
                            return Err(token.error(text!("Expected an html view")));
                        };
                        if label != "html" {
                            return Err(token.error(text!("Expected an html view")));
                        }
                        (from, body, indent)
                    };
                    // `#html` cannot be spelled, so no library hook can take its name.
                    let mut child = Child::new("#html".into(), start, self.end());
                    let source = |kind, text: &str| Expr {
                        kind,
                        start: from,
                        end: from + text.len(),
                    };
                    child.args = vec![
                        Arg {
                            label: Some("offset".into()),
                            start: from,
                            end: from,
                            value: source(E::Int(from as i64), ""),
                        },
                        Arg {
                            label: Some("source".into()),
                            start: from,
                            end: from + body.len(),
                            value: source(E::Str(body.clone()), &body),
                        },
                        Arg {
                            label: Some("indent".into()),
                            start: from,
                            end: from,
                            value: source(E::Str(indent.into()), ""),
                        },
                    ];
                    child
                } else if typed && (self.text() == "fn" || self.member_ahead()) {
                    let (action, computed) = (self.text() == "action", self.text() == "computed");
                    let method_start = self.tokens[self.at + 1].start;
                    let method = if action || computed {
                        self.bump();
                        self.function_from(false)?
                    } else {
                        self.function()?
                    };
                    let mut child = Child::new(method.name.clone(), method_start, self.end());
                    child.method = Some(Box::new(method));
                    child.action = action;
                    child.computed = computed;
                    child
                } else if typed && self.rule_ahead() {
                    self.bump();
                    let rule = rules::rule(self)?;
                    // No library hook can take this name.
                    let mut child = Child::new("#rule".into(), start, self.end());
                    child.rule = Some(Box::new(rule));
                    if children.iter().filter(|c| c.rule.is_some()).count() >= 32 {
                        return Err(diagnostic_at(
                            "KS_SYNTAX",
                            text!("A block declares at most 32 rules"),
                            start,
                            self.end(),
                        ));
                    }
                    child
                } else if typed && self.look_ahead() {
                    self.bump();
                    let start = self.peek().start;
                    let mut child = Child::new(self.name()?, start, self.end());
                    child.look = true;
                    child.body = Some(if self.inline_arrow()? {
                        self.returned_expression()?
                    } else {
                        self.block()?
                    });
                    child
                } else {
                    let mut child = Child::new(self.name()?, start, self.end());
                    if typed && self.take(":") {
                        properties += 1;
                        if properties > 256 {
                            let mut error = self
                                .peek()
                                .error(text!("A block has at most 256 properties"));
                            error["limit"] = json!(256);
                            return Err(error);
                        }
                        let at = self.peek().start;
                        child.property = Some((at, self.ty()?));
                        // `Username(unique)`: flags a library's field type accepts.
                        // `orm.HasMany<Post>(by: .author)`: options of a relation.
                        if !self.peek().newline && self.text() == "(" {
                            self.tokens[self.at].left = true;
                            self.bump();
                            loop {
                                let start = self.peek().start;
                                let name = self.name()?;
                                if child.modifiers.len() >= 8 {
                                    return Err(self.peek().error(text!("Too many field flags")));
                                }
                                let mut args = vec![];
                                if self.take(":") {
                                    let first = self.at;
                                    let value = self.expr(0)?;
                                    self.tokens[first].left = false;
                                    args.push(Arg {
                                        label: None,
                                        start: value.start,
                                        end: value.end,
                                        value,
                                    });
                                }
                                child.modifiers.push(Modifier {
                                    name,
                                    args,
                                    start,
                                    end: self.end(),
                                });
                                if !self.take(",") {
                                    break;
                                }
                            }
                            self.need(")")?;
                        }
                        // A typed field contract receives the default as data.
                        if self.take("=") {
                            let value = self.expr(0)?;
                            child.args.push(Arg {
                                label: Some("default".into()),
                                start: value.start,
                                end: value.end,
                                value,
                            });
                        }
                    } else {
                        child.args = self.args(false)?;
                        while self.text() == "->" {
                            self.join();
                            let start = self.peek().start;
                            child.modifiers.push(Modifier {
                                name: self.name()?,
                                args: self.args(false)?,
                                start,
                                end: self.end(),
                            });
                        }
                        if self.inline_arrow()? {
                            child.body = Some(self.returned_expression()?);
                        } else if self.text() == "{" {
                            if self.child_handlers() {
                                child.children = Some(self.children(false)?);
                            } else {
                                child.body = Some(self.block()?);
                            }
                        }
                    }
                    child
                };
            child.end = self.end();
            children.push(child);
            let separated = (typed && self.take(",")) || self.take(";");
            if !separated && !self.peek().newline && self.text() != "}" {
                return Err(self
                    .peek()
                    .error(text!("Expected a newline or ; after a block member")));
            }
        }
        self.tokens[self.at].block = true;
        self.need("}")?;
        self.depth -= 1;
        Ok(children)
    }

    fn list_items(&mut self) -> Result<Vec<Expr>> {
        self.need("[")?;
        let mut items = vec![];
        while self.text() != "]" {
            items.push(self.expr(0)?);
            if !self.take(",") {
                break;
            }
        }
        self.need("]")?;
        Ok(items)
    }

    fn args(&mut self, block: bool) -> Result<Vec<Arg>> {
        let (open, close) = if block { ("{", "}") } else { ("(", ")") };
        self.tokens[self.at].left = !block;
        self.tokens[self.at].block = block;
        self.need(open)?;
        let mut args = vec![];
        while self.text() != close {
            self.tokens[self.at].statement = block;
            let start = self.peek().start;
            let label = if self.peek().word() && self.ahead(1) == ":" {
                let name = self.name()?;
                self.bump();
                Some(name)
            } else if block {
                return Err(self.peek().error(text!("Expected a named block field")));
            } else {
                None
            };
            let value = self.expr(0)?;
            args.push(Arg {
                start,
                end: value.end,
                label,
                value,
            });
            if !self.take(",") {
                break;
            }
        }
        self.tokens[self.at].block = block;
        self.need(close)?;
        Ok(args)
    }

    fn expr(&mut self, min: u8) -> Result<Expr> {
        self.enter()?;
        let start = self.peek().start;
        // Also track constructed tree height. An outer chain can extend an
        // already deep left operand even after its parser frame has returned.
        let sibling_height = std::mem::take(&mut self.height);
        let kind = self.atom()?;
        // The implicit receiver of a shorthand callback consumes no token.
        let end = if self.at == 0 {
            start
        } else {
            self.end().max(start)
        };
        let mut node = Expr { start, kind, end };
        self.height += 1;
        loop {
            let op = self.text();
            let prec = match op {
                "catch" if !self.clause && !self.peek().newline && self.recovers() => 0,
                "?" if self.safe_arrow() => 13,
                "?" => 1,
                "??" => 2,
                "or" | "||" => 3,
                "and" | "&&" => 4,
                "==" | "!=" | "===" | "!==" => 5,
                "<" | ">" | "<=" | ">=" | "in" => 6,
                "not" if self.ahead(1) == "in" => 6,
                ".." | "..=" => 7,
                // `- 2` goes on from the line before, `-2` is its own value.
                "+" | "-" if self.peek().newline && !self.spaced() => break,
                "+" | "-" => 8,
                "*" | "/" | "%" => 9,
                "**" => 10,
                "(" | "[" if self.peek().newline => break,
                "(" | "[" | "." | "?." | "->" => 13,
                _ => break,
            };
            if prec < min {
                break;
            }
            if self.height >= LIMIT {
                return Err(self
                    .peek()
                    .error(text!("Expression chain exceeds nesting limit")));
            }
            self.counting(op)?;
            match op {
                "&&" => self.retired(self.peek(), "and")?,
                "||" => self.retired(self.peek(), "or")?,
                _ => {}
            }
            if matches!(op, "<" | ">" | "<=" | ">=")
                && let E::Binary(first, was, _) = &node.kind
                && matches!(was.as_str(), "<" | ">" | "<=" | ">=")
                && first.start == node.start
            {
                // A comparison is a `bool`, which no ordering accepts, so a
                // chain never worked. Refusing it keeps `Page<Issue>(..)`
                // from reading as one.
                let mut head = first;
                while let E::Binary(inner, ..) = &head.kind {
                    head = inner;
                }
                let message = if matches!(&head.kind, E::Name(n) if n.starts_with(char::is_uppercase))
                {
                    text!(
                        "Type arguments are written in type positions, as in let page: Page<Issue> = Page(items: issues)"
                    )
                } else {
                    text!("Comparisons do not chain. Parenthesise one of them")
                };
                return Err(self.peek().error(message));
            }
            let left = Box::new(node);
            let kind = match op {
                "catch" => {
                    self.bump();
                    let ty = if self.text() == "=>" {
                        None
                    } else {
                        let mut word = self.name()?;
                        loop {
                            // `alias.Name` selects an error another module declared.
                            if self.take(".") {
                                word.push('.');
                                word.push_str(&self.type_name()?);
                            }
                            if !self.take("|") {
                                break;
                            }
                            word.push('|');
                            word.push_str(&self.name()?);
                        }
                        Some(word)
                    };
                    self.need("=>")?;
                    // `=> return value` ends the enclosing function. The
                    // compiler accepts it only as the recovery of a binding.
                    let fallback = if self.text() == "return" {
                        let start = self.bump().start;
                        let value = self.expr(0)?;
                        Expr {
                            start,
                            end: value.end,
                            kind: E::Unary("return".into(), Box::new(value)),
                        }
                    } else {
                        self.expr(0)?
                    };
                    E::Catch(left, ty, Box::new(fallback))
                }
                "(" => {
                    let args = self.args(false)?;
                    if matches!(left.kind, E::Name(_)) && self.import_body() {
                        self.import_block(left, args)?
                    } else {
                        // Local functions are expanded only on demand. Reject
                        // assertions even inside a never-called function.
                        if !self.allow_assert && matches!(&left.kind, E::Name(n) if n == "assert") {
                            return Err(assertion_error(start, self.end()));
                        }
                        E::Call(left, args)
                    }
                }
                "[" => {
                    self.tokens[self.at].left = true;
                    self.bump();
                    let index = self.expr(0)?;
                    self.need("]")?;
                    E::Index(left, Box::new(index))
                }
                "." | "?." => {
                    self.join();
                    let start = self.peek().start;
                    E::Property(left, self.member_name()?, op == "?.", start)
                }
                "->" => {
                    self.join();
                    let start = self.peek().start;
                    E::Method(left, self.name()?, self.args(false)?, start)
                }
                // `x?->upper()` is `null` for a `null` receiver.
                "?" if self.safe_arrow() => {
                    self.join();
                    self.join();
                    let start = self.peek().start;
                    let name = self.name()?;
                    let receiver = Expr {
                        kind: E::Name(IMPLICIT.into()),
                        start: left.start,
                        end: left.end,
                    };
                    let call = E::Method(Box::new(receiver), name, self.args(false)?, start);
                    let call = Expr {
                        kind: call,
                        start: left.start,
                        end: self.end(),
                    };
                    E::Safe(left, Box::new(call))
                }
                "?" => {
                    self.bump();
                    let yes = self.expr(0)?;
                    self.need(":")?;
                    E::Ternary(left, Box::new(yes), Box::new(self.expr(1)?))
                }
                "not" => self.not_in(left)?,
                _ => {
                    self.bump();
                    let right = self.expr(if matches!(op, "**" | "??") {
                        prec
                    } else {
                        prec + 1
                    })?;
                    E::Binary(left, op.into(), Box::new(right))
                }
            };
            self.height += 1;
            node = Expr {
                kind,
                start,
                end: self.end(),
            };
        }
        if self.height > LIMIT {
            return Err(self.peek().error(text!("Expression exceeds nesting limit")));
        }
        self.height = self.height.max(sibling_height);
        self.depth -= 1;
        Ok(node)
    }
}

/// Decode the text of a double-quoted literal. The escapes are JSON's
/// (`\"`, `\\`, `\/`, `\b`, `\f`, `\n`, `\r`, `\t` and `\uXXXX`, with
/// surrogate pairs), `\{` and `\}` for literal braces and `\u{X}` with one
/// to six hexadecimal digits. A raw control character other than tab is
/// rejected, as in JSON.
fn unescape(raw: &str) -> Option<String> {
    fn unit(text: &str) -> Option<u32> {
        let hex = text.get(..4)?;
        hex.bytes()
            .all(|b| b.is_ascii_hexdigit())
            .then(|| u32::from_str_radix(hex, 16).ok())?
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            if c < ' ' && c != '\t' {
                return None;
            }
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            c @ ('"' | '\\' | '/' | '{' | '}') => c,
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => {
                let rest = chars.as_str();
                if let Some(braced) = rest.strip_prefix('{') {
                    let close = braced.find('}')?;
                    let hex = &braced[..close];
                    if hex.is_empty()
                        || hex.len() > 6
                        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        return None;
                    }
                    chars = braced[close + 1..].chars();
                    char::from_u32(u32::from_str_radix(hex, 16).ok()?)?
                } else {
                    let high = unit(rest)?;
                    chars = rest[4..].chars();
                    if (0xD800..0xDC00).contains(&high) {
                        let rest = chars.as_str().strip_prefix("\\u")?;
                        let low = unit(rest)?;
                        if !(0xDC00..0xE000).contains(&low) {
                            return None;
                        }
                        chars = rest[4..].chars();
                        char::from_u32(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00))?
                    } else {
                        char::from_u32(high)?
                    }
                }
            }
            _ => return None,
        });
    }
    Some(out)
}

/// Read a single source for tooling without resolving the project's imports.
pub fn read(file: &Path) -> Result<String> {
    const MAX_BYTES: usize = 4 * 1024 * 1024;
    let mut text = String::new();
    File::open(file)
        .and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_string(&mut text))
        .map_err(|_| json!({"code":"KS_INPUT","message":text!("Cannot read UTF-8 source")}))?;
    if text.len() > MAX_BYTES {
        return Err(json!({"code":"KS_LIMIT"}));
    }
    Ok(text)
}

/// Expose spans for punctuation and names omitted from the AST. Keep
/// comments, strings and fences as whole tokens, even in incomplete buffers.
pub(crate) fn editor_tokens(source: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut lexer = Lexer::new(source, 0);
    std::iter::from_fn(move || {
        let token = lexer.next(0).ok()?;
        (!token.text.is_empty()).then_some((token.start, token.text))
    })
    .take(150_000)
}

/// A known currency code and a digit start a money literal such as GBP5.
/// An expression never reads a binding with such a name. Other words such as
/// MAX1, UTF8 or SHA1 are names.
pub(crate) fn money_literal(word: &str) -> bool {
    word.as_bytes().get(3).is_some_and(u8::is_ascii_digit)
        && word
            .get(..3)
            .is_some_and(|code| crate::currencies::decimals(code).is_some())
}

/// The `}` that closes a fence brace whose text starts at `from`, past any
/// strings, comments and nested braces.
pub(crate) fn closing_brace(source: &str, from: usize) -> Option<usize> {
    let mut lexer = Lexer::new(source, from);
    lexer.interpolation(0).ok()
}

/// The `>` closing the `k:` tag header that starts at `from`: the first bare
/// one outside brackets, strings and comments, so `->`, `=>` and `>=` pass.
pub(crate) fn closing_angle(source: &str, from: usize) -> Option<usize> {
    Lexer::new(source, from).angle(0).ok().flatten()
}

/// The dotted names a file's code starts with one of `heads`, such as
/// `web.html.render`: each part and where it is written. Text and comments
/// hold none, but the slots of a string or of a view do.
pub(crate) struct Names<'a> {
    heads: &'a [&'a str],
    pub found: Vec<Vec<(&'a str, usize)>>,
    /// The slots of views, whose blocks no statement of the file holds.
    pub slots: Vec<(usize, usize)>,
}

impl<'a> Names<'a> {
    pub(crate) fn read(source: &'a str, heads: &'a [&'a str]) -> Self {
        let mut names = Self {
            heads,
            found: vec![],
            slots: vec![],
        };
        names.code(source, 0, 0);
        names
    }

    fn code(&mut self, source: &'a str, from: usize, level: usize) {
        if level > LIMIT {
            return;
        }
        let mut lexer = Lexer::new(source, from);
        let mut chain: Vec<(&'a str, usize)> = vec![];
        let mut before = "";
        while let Ok(token) = lexer.next(0) {
            let text = token.text;
            if token.comment() {
                continue;
            }
            // A chain grows by `.name`. A name after any other access is a
            // field of its value.
            let field = matches!(before, "." | "?." | "->");
            if !(text == "." && !chain.is_empty()
                || token.word() && before == "." && !chain.is_empty())
            {
                self.keep(std::mem::take(&mut chain));
            }
            if text.is_empty() {
                break;
            }
            if token.word() && (!field || !chain.is_empty()) {
                chain.push((text, token.start));
            } else if token.route {
                self.route(text, token.start);
            } else if text.starts_with('"') {
                let mut cursor = Lexer::new(source, token.start + 1);
                while cursor.pos < token.end {
                    match cursor.advance() {
                        Some('\\') => cursor.escape(),
                        Some('{') => {
                            let from = cursor.pos;
                            let Ok(close) = cursor.interpolation(0) else {
                                break;
                            };
                            self.code(&source[..close], from, level + 1);
                        }
                        _ => {}
                    }
                }
            } else if html_fence(text) || is_markup(text) {
                self.markup(&source[..token.end], token.start, level + 1);
            }
            before = text;
        }
        self.keep(chain);
    }

    fn keep(&mut self, chain: Vec<(&'a str, usize)>) {
        if chain.len() > 1 && self.heads.contains(&chain[0].0) {
            self.found.push(chain);
        }
    }

    /// The types of `/users/:user<web.models.User>`.
    fn route(&mut self, text: &'a str, start: usize) {
        for (at, _) in text.match_indices('<') {
            let rest = &text[at + 1..];
            let mut from = start + at + 1;
            let ty = rest.split('>').next().unwrap_or(rest);
            let mut chain = vec![];
            for part in ty.split('.') {
                chain.push((part, from));
                from += part.len() + 1;
            }
            self.keep(chain);
        }
    }

    /// The `{…}` slots and `<k:…>` tags of a view, as the view checker finds
    /// them.
    fn markup(&mut self, source: &'a str, mut at: usize, level: usize) {
        while let Some(found) = source[at..].find(['{', '<', '\\']) {
            at += found;
            let rest = &source[at..];
            // An expression has at most 1 KiB, which also bounds this work.
            let bounded = |from: usize| {
                let mut to = source.len().min(from + 1026);
                while !source.is_char_boundary(to) {
                    to -= 1;
                }
                &source[..to]
            };
            let (from, close) = if rest.starts_with("\\{") {
                at += 2;
                continue;
            } else if let Some(comment) = rest.strip_prefix("<!--") {
                at += comment.find("-->").map_or(rest.len(), |n| n + 7);
                continue;
            } else if opens_slot(rest) {
                (at + 1, closing_brace(bounded(at + 1), at + 1))
            } else if rest.starts_with("<k:") {
                (at + 3, closing_angle(bounded(at + 3), at + 3))
            } else {
                at += 1;
                continue;
            };
            at = from;
            if let Some(close) = close {
                self.code(&source[..close], from, level);
                if rest.starts_with('{') {
                    self.slots.push((from, close));
                }
                at = close;
            }
        }
    }
}

/// One expression from `from` to the end of `source`, with `source`'s spans.
pub(crate) fn fragment(source: &str, from: usize) -> Result<Expr> {
    let mut p = Parser::new(source, from, 0)?;
    let value = p.expr(0)?;
    p.need("")?;
    Ok(value)
}

/// `for x in xs` or `for i, x in xs by 2`, without a body.
pub(crate) fn for_fragment(source: &str, from: usize) -> Result<ForLoop> {
    let mut p = Parser::new(source, from, 0)?;
    p.need("for")?;
    let name = p.name()?;
    let value = if p.take(",") { Some(p.name()?) } else { None };
    p.need("in")?;
    let items = p.expr(0)?;
    let step = if p.take("by") { Some(p.expr(0)?) } else { None };
    p.need("")?;
    Ok(ForLoop {
        name,
        value,
        items,
        step,
        body: vec![],
    })
}

/// `let name = value`.
pub(crate) fn let_fragment(source: &str, from: usize) -> Result<(String, Expr)> {
    let mut p = Parser::new(source, from, 0)?;
    p.need("let")?;
    let name = p.name()?;
    p.need("=")?;
    let value = p.expr(0)?;
    p.need("")?;
    Ok((name, value))
}

pub fn parse(source: &str) -> Result<Vec<Stmt>> {
    parse_source(source, true)
}

pub(crate) fn assertion_error(start: usize, end: usize) -> Value {
    diagnostic_at(
        "KS_TEST_ONLY",
        text!(
            "assert() is only available in .test.kscript files. Use a refined type or throw a descriptive error."
        ),
        start,
        end,
    )
}

pub(crate) fn parse_source(source: &str, allow_assert: bool) -> Result<Vec<Stmt>> {
    let mut parser = Parser::new(source, 0, 0)?;
    parser.allow_assert = allow_assert;
    parser
        .statements(true)
        .map_err(|error| at_unfinished_line(error, &parser.tokens, source))
}

/// Where `word` is first written as a whole word, from `start` to the end of
/// that line or of `end`, whichever is further.
#[cold]
#[inline(never)]
pub(crate) fn word_in(
    source: &str,
    start: usize,
    end: usize,
    word: &str,
) -> Option<(usize, usize)> {
    let (bytes, word) = (source.as_bytes(), word.as_bytes());
    let rest = bytes.get(start..)?;
    let line = rest.iter().position(|&b| b == b'\n');
    let stop = line.map_or(bytes.len(), |n| start + n);
    let stop = stop.max(end).min(bytes.len());
    let inside = |at: usize| {
        let byte = bytes.get(at).copied().unwrap_or(b' ');
        byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
    };
    let at = (start..stop).find(|&at| {
        bytes[at..stop].starts_with(word)
            && (at == 0 || !inside(at - 1))
            && !inside(at + word.len())
    })?;
    Some((at, at + word.len()))
}

/// The quoted path of the import at `start`, or all of it.
#[cold]
#[inline(never)]
pub(crate) fn written_path(source: &str, start: usize, end: usize) -> (usize, usize) {
    let text = source.as_bytes().get(start..end).unwrap_or_default();
    let from = text.iter().position(|&b| b == b'"' || b == b'\'');
    let found = from.and_then(|from| {
        let mark = text[from];
        let length = text[from + 1..].iter().position(|&b| b == mark)?;
        Some((start + from, start + from + length + 2))
    });
    found.unwrap_or((start, end))
}

/// The line of `at`, from 1.
#[cold]
#[inline(never)]
pub(crate) fn line_of(source: &str, at: usize) -> usize {
    let before = source.as_bytes().get(..at).unwrap_or_default();
    before.iter().filter(|&&b| b == b'\n').count() + 1
}

/// `error` at `token` instead.
#[cold]
#[inline(never)]
fn moved(mut error: Value, token: Token) -> Value {
    if error["code"] == "KS_SYNTAX" {
        error["start"] = json!(token.start);
        error["end"] = json!(token.end);
    }
    error
}

/// A line that stops after an operator or an open bracket is where the mistake
/// is, not the word that the next line happens to start with.
#[cold]
#[inline(never)]
fn at_unfinished_line(mut error: Value, tokens: &[Token], source: &str) -> Value {
    if error["code"] != "KS_SYNTAX" {
        return error;
    }
    let Some(start) = error["start"].as_u64().map(|at| at as usize) else {
        return error;
    };
    let before = tokens.partition_point(|token| token.end <= start);
    // `if {`, `for x in {` and `=> {` with statements under them read as a
    // map, which then lacks a `:`. The brace is what to change.
    if error["message"] == "Expected :"
        && let Some(brace) = tokens[..before].iter().rposition(|token| token.text == "{")
        && before - brace <= 3
        && tokens.get(brace + 1).is_some_and(|next| next.newline)
        && let Some(opener @ ("if" | "while" | "in" | "=>")) =
            brace.checked_sub(1).map(|i| tokens[i].text)
    {
        // After `=>`, the arrow is what asks for a value.
        return moved(error, tokens[brace - usize::from(opener == "=>")]);
    }
    let Some(last) = tokens[..before]
        .iter()
        .rfind(|token| !token.text.is_empty())
    else {
        return error;
    };
    let later = source
        .as_bytes()
        .get(last.end..start)
        .is_some_and(|gap| gap.contains(&b'\n'));
    // An open bracket is unfinished only where nothing follows it but its end.
    let open = matches!(last.text, "(" | "[" | "{");
    let closes = matches!(
        source.as_bytes().get(start),
        None | Some(b')' | b']' | b'}')
    );
    // Only a mistake at the next word, or at the end: one inside a text has
    // its own place.
    let word = tokens.get(before).is_some_and(|next| next.start == start);
    // At the end of the file, nothing else can be where something is missing.
    // A closing brace goes on a line of its own, so it stays where it was.
    let ended = error["message"] != "Expected }"
        && source
            .as_bytes()
            .get(start..)
            .is_some_and(|rest| rest.iter().all(u8::is_ascii_whitespace));
    let goes_on = matches!(
        last.text,
        "+" | "-"
            | "*"
            | "/"
            | "%"
            | "="
            | "=="
            | "!="
            | "<"
            | ">"
            | "<="
            | ">="
            | "&&"
            | "||"
            | "??"
            | "?"
            | ":"
            | ","
            | "."
            | "?."
            | "->"
            | "?->"
            | "=>"
            | ".."
            | "and"
            | "or"
            | "not"
            | "("
            | "["
            | "{"
    );
    if later && (ended || word && goes_on && (!open || closes)) {
        // On the last word of that line, where C# KScript reports it too.
        error["start"] = json!(last.start);
        error["end"] = json!(last.end);
        // Not what the next line starts with, which is not what is wrong.
        let next = error["message"].as_str().unwrap_or_default();
        if goes_on && next.ends_with("names nothing here") {
            let text = ["A value is missing after `", last.text, "`"];
            error["message"] = json!(text.concat());
        }
    }
    error
}

/// The statements from the byte `from` on, as if they stood after `earlier`.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn typed(source: &str, from: usize, earlier: &[Stmt]) -> Result<Vec<Stmt>> {
    let mut parser = Parser::new(source, from, 0)?;
    parser.allow_assert = false;
    let new = parser.statements(true)?;
    let mut all = earlier.to_vec();
    all.extend(new);
    derive::finish(&mut all);
    Ok(all.split_off(earlier.len()))
}

/// Reads what is typed line by line, each token once, and says whether it goes
/// on: a bracket, a text block or a comment is still open, or it ends with an
/// operator.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) struct Typing {
    /// Behind the last token, without the text.
    lexer: Lexer<'static>,
    depth: usize,
    operator: bool,
}

#[cfg(all(feature = "host", feature = "ide"))]
impl Default for Typing {
    fn default() -> Self {
        Self {
            lexer: Lexer::new("", 0),
            depth: 0,
            operator: false,
        }
    }
}

#[cfg(all(feature = "host", feature = "ide"))]
impl Typing {
    /// `source` is what the last call had, with more lines after it.
    pub(crate) fn goes_on(&mut self, source: &str) -> bool {
        const OPERATORS: [&str; 30] = [
            "=", "+", "-", "*", "/", "%", "**", "==", "!=", "===", "!==", "<=", ">=", "&&", "||",
            "and", "or", "??", "=>", "->", ",", ".", "+=", "-=", "*=", "/=", "%=", ":", "|", "?.",
        ];
        // These need what follows them, so no line can end with one.
        const OPEN: [&str; 5] = [
            "Missing */",
            "Unterminated text block",
            "Expected newline after opening fence",
            "Expected } to close this view, or a { in it is still open",
            "A tag is not closed",
        ];
        loop {
            let mut lexer = self.lexer.on(source);
            let token = match lexer.next(0) {
                Err(e) => return OPEN.iter().any(|message| e["message"] == *message),
                Ok(token) if token.text.is_empty() => return self.depth > 0 || self.operator,
                Ok(token) => token,
            };
            if !token.comment() {
                match token.text {
                    "(" | "[" | "{" => self.depth += 1,
                    ")" | "]" | "}" if self.depth == 0 => return false,
                    ")" | "]" | "}" => self.depth -= 1,
                    _ => {}
                }
                self.operator = OPERATORS.contains(&token.text);
            }
            self.lexer = lexer.on("");
        }
    }
}

/// Every syntax mistake of a file that has one, in the order they were met.
#[cold]
pub(crate) fn mistakes(source: &str, allow_assert: bool, legacy: bool) -> Vec<Value> {
    let Ok(mut parser) = Parser::read(source, 0, 0, Some(vec![])) else {
        return vec![];
    };
    parser.allow_assert = allow_assert;
    parser.legacy = legacy;
    let last = parser.statements(true).err();
    let mut found = parser.faults.unwrap_or_default();
    found.extend(last);
    found
}

/// What a word of a file can stand for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Word {
    Name,
    Member,
    Text,
}

/// The words of a file and where each starts. Comments have none.
#[cold]
pub(crate) fn words(source: &str) -> Vec<(usize, &str, Word)> {
    let mut lexer = Lexer::new(source, 0);
    let (mut found, mut member) = (vec![], false);
    while let Ok(token) = lexer.next(0) {
        let text = token.text;
        if text.is_empty() {
            break;
        }
        if token.comment() {
            continue;
        }
        let quoted = text.starts_with(['"', '\'']);
        let (mut from, mut slots) = (None, 0usize);
        for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
            if c.is_alphanumeric() || c == '_' {
                from.get_or_insert(at);
                continue;
            }
            if let Some(from) = from.take() {
                let kind = match (member, quoted && slots == 0) {
                    (true, _) => Word::Member,
                    (_, true) => Word::Text,
                    _ => Word::Name,
                };
                found.push((token.start + from, &text[from..at], kind));
            }
            match c {
                '{' => slots += 1,
                '}' => slots = slots.saturating_sub(1),
                _ => {}
            }
        }
        member = matches!(text, "." | "?." | "->");
    }
    found
}

/// An open bracket, or the file itself.
#[cfg(any(test, feature = "fmt", feature = "host"))]
struct Open {
    /// The indentation of what it holds. Its closing bracket has one less.
    indent: usize,
    /// The indentation of the line its current item started on.
    item: Option<usize>,
}

/// Keep literal spelling and comments. Block and operator spacing comes from
/// the parser, since '{', '-' and '(' have several grammatical roles. A line
/// break the author put inside brackets, before `->` or around an operator
/// stays, and so does one blank line wherever there were some.
#[cfg(any(test, feature = "fmt", feature = "host"))]
#[allow(dead_code)] // Only the formatter binary and parser tests call this.
pub fn format(source: &str) -> Result<String> {
    format_with(source, Style::default())
}

/// The layout without any wrapping, indented by `unit`.
#[cfg(any(test, feature = "fmt", feature = "host"))]
fn indented(source: &str, unit: &str) -> Result<String> {
    let mut parser = Parser::new(source, 0, 0)?;
    parser.legacy = true;
    parser
        .statements(true)
        .map_err(|error| at_unfinished_line(error, &parser.tokens, source))?;
    let mut tokens = parser.tokens;
    tokens.extend(parser.comments);
    tokens.retain(|t| !t.text.is_empty() && t.text != ";");
    tokens.sort_unstable_by_key(|t| t.start);
    // Whether the code after a comment is a new statement or a closing
    // bracket. Otherwise the comment is in the middle of an expression.
    let mut apart = vec![true; tokens.len()];
    for i in (1..tokens.len()).rev() {
        let t = tokens[i];
        apart[i - 1] = if t.comment() {
            apart[i]
        } else {
            t.statement || matches!(t.text, ")" | "]" | "}")
        };
    }
    let mut out = String::new();
    let mut prev = Token::default();
    let mut open = vec![Open {
        indent: 0,
        item: None,
    }];
    // The indentation of the line being written.
    let mut line = 0;
    // Whether the statement is a `type` declaration.
    let mut union = false;
    // `...field` of a mapping lexes as `..` and an adjoining `.`.
    let mut spread = false;
    for (t, apart) in tokens.into_iter().zip(apart) {
        let gap = &source[prev.end..t.start];
        let breaks = gap.matches('\n').count().max(gap.matches('\r').count());
        if t.statement || prev.text == "export" {
            union = t.text == "type"
        }
        // A header keeps its brace on one line, an arrow its body, a clause
        // the brace before it and a union its names.
        let kept = breaks > 0
            && !t.block
            && (!union || open.len() > 1)
            && !matches!(t.text, "," | "=>" | "else" | "catch" | "finally")
            && prev.text != "=>";
        let newline = t.statement
            || t.block && t.text == "}"
            || prev.text.starts_with("//")
            || t.comment() && (t.newline || prev.block && prev.text == "{")
            || kept;
        let closed = matches!(t.text, ")" | "]" | "}")
            .then(|| open.pop())
            .flatten();
        let at = open.last_mut().expect("the file is never closed");
        if t.statement {
            at.item = None
        }
        let dots = prev.text == ".." && t.text == "." && prev.end == t.start;
        if !out.is_empty() {
            if newline {
                // A blank line parts two things, so none is kept at the edge
                // of a block.
                let edge = prev.block && prev.text == "{" || t.block && t.text == "}";
                if breaks > 1 && !edge {
                    out.push('\n')
                }
                out.push('\n');
                line = match (&closed, at.item) {
                    (Some(bracket), _) => bracket.indent - 1,
                    (None, Some(item)) if !(t.comment() && apart) => item + 1,
                    _ => at.indent,
                };
                // The indentation of view markup is part of its text.
                for _ in 0..if is_markup(t.text) { 0 } else { line } {
                    out.push_str(unit)
                }
            } else if !t.left
                && !dots
                && !spread
                && !prev.right
                && !matches!(t.text, "," | ":" | ")" | "]")
                && !matches!(prev.text, "(" | "[")
            {
                out.push(' ');
            }
        }
        // Retired logical symbols become the words the parser accepts.
        out.push_str(match t.text {
            "&&" => "and",
            "||" => "or",
            "!" => "not",
            text => text,
        });
        if t.text == "," {
            at.item = None
        } else if !t.comment() {
            at.item.get_or_insert(line);
        }
        if matches!(t.text, "(" | "[" | "{") {
            // The body of a header split over lines lines up with its start.
            let from = at.item.filter(|_| t.block).unwrap_or(line);
            open.push(Open {
                indent: from + 1,
                item: None,
            })
        }
        spread = dots;
        prev = t;
    }
    if !out.is_empty() && source[prev.end..].contains(['\r', '\n']) {
        out.push('\n')
    }
    Ok(out)
}

/// Preserve complete declarations before an unfinished expression. A caret
/// inside a comment or an unterminated literal has no completion context.
pub fn cursor(prefix: &str) -> Option<(Vec<Stmt>, Vec<&str>)> {
    let mut parser = Parser::new(prefix, 0, 0).ok()?;
    if parser
        .comments
        .last()
        .is_some_and(|t| t.end == prefix.len() && t.text.starts_with("//"))
    {
        return None;
    }
    let mut declarations = vec![];
    while !parser.text().is_empty() {
        // The list marks nothing here: a half-typed file keeps its names.
        if parser.text() == "export" && parser.ahead(1) == "{" {
            if parser.export_list().is_err() {
                break;
            }
        } else if parser.record_ahead() {
            let mut lowered = vec![];
            if parser.class(&mut lowered, None).is_err() {
                break;
            }
            declarations.extend(lowered);
        } else {
            let Ok(stmt) = parser.statement(true) else {
                break;
            };
            declarations.push(stmt);
        }
        parser.take(";");
    }
    let mut tokens: Vec<&str> = vec![];
    for t in parser.tokens.iter().filter(|t| !t.text.is_empty()) {
        // Both arrows list the same members.
        if t.text == "->" && tokens.last() == Some(&"?") && prefix[..t.start].ends_with('?') {
            tokens.pop();
        }
        tokens.push(t.text);
    }
    Some((declarations, tokens))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_match_and_not_in_format_to_a_stable_layout() {
        let source =
            "struct R { a: int, b?: int\nrule match(a){where a not   in[1,2]=>[b], any=>refuse} }";
        let formatted = format(source).unwrap();
        for line in [
            "    rule match (a) {\n",
            "        where a not in [1, 2] => [b],\n",
            "        any => refuse\n",
        ] {
            assert!(formatted.contains(line), "{formatted}");
        }
        assert_eq!(format(&formatted).unwrap(), formatted);
    }

    #[test]
    fn a_route_literal_is_one_token_for_the_parser_and_formatter() {
        let source =
            "get(/users/:user<int>, [signedIn, show])\nget(/, home) // note\nlet x = a / b\n";
        let formatted = format(source).unwrap();
        for literal in ["/users/:user<int>", "(/,", "a / b", "// note"] {
            assert!(formatted.contains(literal), "{formatted}");
        }
        assert_eq!(format(&formatted).unwrap(), formatted);
        let S::Expr(call) = &parse(source).unwrap()[0].kind else {
            panic!()
        };
        let E::Call(_, args) = &call.kind else {
            panic!()
        };
        let E::Route(pattern, segments) = &args[0].value.kind else {
            panic!()
        };
        assert_eq!(pattern, "/users/:user");
        let [segment] = &segments[..] else { panic!() };
        assert_eq!(&source[segment.start..segment.end], ":user<int>");
    }

    #[test]
    fn a_rest_field_keeps_its_three_dots_when_formatted() {
        let source = "json A for B {\n  c: \"d\"\n     ...rest\n}\n";
        let formatted = format(source).unwrap();
        assert!(formatted.contains("\n    ...rest\n"), "{formatted}");
        assert_eq!(format(&formatted).unwrap(), formatted);
        assert!(parse(&formatted).is_ok(), "{formatted}");
    }

    #[test]
    fn typed_members_preserve_source_and_leave_field_calls_intact() {
        let source = "model User(with: SoftDelete) { username: handle, password: Password, fn onLazyLoad() { return 3 } }";
        let tree = parse(source).unwrap();
        let S::Bind { name, value, .. } = &tree[0].kind else {
            panic!()
        };
        assert_eq!(name, "User");
        let E::Scope(_, args, members) = &value.kind else {
            panic!()
        };
        assert_eq!(&source[args[0].start..args[0].end], "User");
        assert_eq!(args[0].implicit_name(), Some("User"));
        assert_eq!(args[1].label.as_deref(), Some("with"));
        assert_eq!(
            members[0].property.as_ref().map(|(_, ty)| ty.as_str()),
            Some("handle")
        );
        assert_eq!(
            &source[members[1].start..members[1].end],
            "password: Password"
        );
        let method = members[2].method.as_ref().unwrap();
        assert_eq!(method.name, "onLazyLoad");
        assert!(matches!(method.body[0].kind, S::Return(Some(_))));
        for source in [
            source,
            "model(readOnly) { username: handle, fn load() {} }",
            "model Config { field: list<lib.Type>? }",
            "model Config { fn build(s: Setup) { return s } }",
            "model Config { fn build() => 7 }",
            "model user { fn load() => 7 }",
            "fn newUser() { model user { fn load() => 7 }; return user }",
            "export policy SignedIn { fn allowed(verified: bool): bool => verified }",
        ] {
            let formatted = format(source).unwrap();
            assert_eq!(format(&formatted).unwrap(), formatted);
        }
        let tree = parse("tag(readOnly) { title: make(1) }").unwrap();
        assert!(
            matches!(&tree[0].kind, S::Expr(Expr { kind: E::Call(_, args), .. }) if args.len() == 2)
        );
        let bad = "model User { username: 42 }";
        assert_eq!(parse(bad).unwrap_err()["start"], bad.find("42").unwrap());
    }

    #[test]
    fn named_blocks_leave_expression_statements_and_builders_intact() {
        let source = "fn run() { not ready(); match item { _ => false }; model item {} }";
        let tree = parse(source).unwrap();
        let S::Fn(f) = &tree[0].kind else { panic!() };
        assert!(matches!(
            &f.body[0].kind,
            S::Expr(Expr {
                kind: E::Unary(_, _),
                ..
            })
        ));
        assert!(matches!(
            &f.body[1].kind,
            S::Expr(Expr {
                kind: E::Match(..),
                ..
            })
        ));
        assert!(matches!(&f.body[2].kind, S::Bind { name, .. } if name == "item"));
        let tree = parse("environment local(default) { fn build(s: Setup) => s }").unwrap();
        assert!(matches!(&tree[0].kind, S::Fn(f) if f.builder.is_some()));
    }

    #[test]
    fn incomplete_contracts_are_safe_for_editor_requests() {
        for example in [
            include_str!("../examples/blocks/main.kscript"),
            "export policy SignedIn { fn allowed(verified: bool): bool => verified }",
            "routes(middleware) { group('/🌍/:id', guard) { get('/x', handler)->use(owner) } }",
        ] {
            for (end, _) in example.char_indices() {
                let prefix = &example[..end];
                let _ = cursor(prefix);
                if let Err(error) = parse(prefix) {
                    let start = error["start"].as_u64().unwrap() as usize;
                    let end = error["end"].as_u64().unwrap() as usize;
                    assert!(prefix.get(start..end).is_some(), "{error} for {prefix}");
                }
            }
        }
        let nested = format!(
            "routes {{ {}get('/', reply){} }}",
            "group('/') {".repeat(LIMIT),
            "}".repeat(LIMIT)
        );
        assert_eq!(
            parse(&nested).unwrap_err()["message"],
            "Nesting limit exceeded"
        );
    }

    #[test]
    fn nested_calls_and_handler_modifiers_retain_spans() {
        let source =
            "routes(middleware) { group(prefix, guard) { get(path, handler)->use(guard)->log() } }";
        let tree = parse(source).unwrap();
        let S::Expr(Expr {
            kind: E::Scope(_, _, children),
            ..
        }) = &tree[0].kind
        else {
            panic!()
        };
        let call = Child::from_statement(&children[0].body.as_ref().unwrap()[0]).unwrap();
        assert_eq!(call.name, "get");
        assert_eq!(call.args.len(), 2);
        assert_eq!(call.modifiers[0].name, "use");
        let arg = &call.modifiers[0].args[0];
        assert_eq!(&source[arg.start..arg.end], "guard");
        assert_eq!(call.modifiers[1].name, "log");
        for source in [
            "routes { group() { get(path)->use(guard) { return 1 } } }",
            "routes { group() { get(path, handler); get(path) => 2 } }",
            "routes { group('/api') { get('/x', handle)\n put('/y')->use(guard) => 'ok'\n post('/z') { return 'text' } } }",
            "routes { group('/api') { post('/z') { return 'text' }\n put('/y')->use(guard) => 'ok'\n get('/x', handle) } }",
            "routes { get(path) { if (ok) { return 2 } } }",
            "routes { get(path) { log(); if ready() { return 2 } } }",
        ] {
            let formatted = format(source).unwrap();
            assert_eq!(format(&formatted).unwrap(), formatted);
        }
    }

    #[test]
    fn arrow_values_and_statements_keep_their_spans_and_boundaries() {
        let source = concat!(
            "fn twice(n: int) => n * 2\n",
            "routes {\n",
            "    get(\"/ping\") => \"pong\"\n",
            "    get(\"/other\") {\n",
            "        while true {\n",
            "            if n == 6 => break\n",
            "            n += 1\n",
            "        }\n",
            "        return \"other\"\n",
            "    }\n",
            "}\n",
            "for i in items => echo i\n",
            "while ready() => continue\n",
            "if ok => echo 1 else => echo 2"
        );
        let statements = parse(source).unwrap();
        assert_eq!(format(source).unwrap(), source);
        let S::Fn(f) = &statements[0].kind else {
            panic!()
        };
        assert!(matches!(f.body[0].kind, S::Return(Some(_))));
        let S::Expr(Expr {
            kind: E::Scope(_, _, children),
            ..
        }) = &statements[1].kind
        else {
            panic!()
        };
        let ping = &children[0].body.as_ref().unwrap()[0];
        assert!(matches!(ping.kind, S::Return(Some(_))));
        assert_eq!(&source[ping.start..ping.end], "\"pong\"");
        let S::While(_, body) = &children[1].body.as_ref().unwrap()[0].kind else {
            panic!()
        };
        assert_eq!(body.len(), 2);
        let S::If(branches, _) = &body[0].kind else {
            panic!()
        };
        let yes = &branches[0].1;
        assert!(matches!(yes[0].kind, S::Break));
        assert_eq!(&source[yes[0].start..yes[0].end], "break");
        assert_eq!(format("fn f()\n=>\n1").unwrap(), "fn f() => 1");
    }

    #[test]
    fn malformed_arrows_do_not_consume_the_next_statement() {
        for (source, token) in [
            ("routes { get() => }", "}"),
            ("routes { get() => // missing\nget() {} }", "=>"),
            ("routes { get()\n=> 1 }", "=>"),
            ("if ok =>", ""),
            ("if ok => /*\n*/ echo 1", "=>"),
            ("while true\n=> break", "=>"),
            ("for i in items => import 'a/b' as b", "import"),
            ("if ok => echo 1 echo 2", "echo"),
        ] {
            let err = parse(source).unwrap_err();
            assert_eq!(err["start"], source.rfind(token).unwrap(), "{source}");
            assert_eq!(format(source).unwrap_err(), err);
        }
    }

    #[test]
    fn guards_format_tight_and_keep_their_statements() {
        let source = "fn f(x: int) : int -> can( a )->can(lib . b) => x";
        let formatted = format(source).unwrap();
        assert_eq!(formatted, "fn f(x: int): int->can(a)->can(lib.b) => x");
        let guards = |text: &str| {
            let S::Fn(f) = &parse(text).unwrap()[0].kind else {
                panic!()
            };
            guard_count(f)
        };
        assert_eq!((guards(source), guards(&formatted)), (2, 2));
    }

    #[test]
    fn a_result_with_a_fallback_formats_and_keeps_its_meaning() {
        let source =
            "fn read<T>( text: string,  or: T ) : T   catch  or{ return text->parseJson() }";
        let formatted = format(source).unwrap();
        assert_eq!(format(&formatted).unwrap(), formatted);
        assert!(formatted.starts_with("fn read<T>(text: string, or: T): T catch or {"));
        for text in [source, &formatted] {
            let S::Fn(f) = &parse(text).unwrap()[0].kind else {
                panic!()
            };
            let fallback = f.generic.as_ref().and_then(|g| g.fallback.as_deref());
            assert_eq!(fallback, Some("or"), "{text}");
        }
    }

    #[test]
    fn relation_options_format_to_a_stable_layout() {
        let source = "orm Post {\n    a: string(unique),\n    b: orm.HasMany<Post>(by: .author),\n    c: orm.ManyToMany<Tag>(through: Link, by: .post)\n}";
        let loose = source
            .replace('(', " ( ")
            .replace(": .", ":.")
            .replace(": Link", ":Link");
        assert_eq!(format(&loose).unwrap(), source);
        assert_eq!(format(source).unwrap(), source);
    }

    #[test]
    fn formatting_keeps_line_breaks_the_grammar_depends_on() {
        // Joined to the previous line, each clause or field would parse
        // differently or stop parsing.
        for source in [
            "fn f() => risky()\ncatch => 1\necho f()",
            "fn f(): int => risky()\ncatch A => 1\ncatch B => 2\nfinally => echo 3",
            "fn f(x: bool) {\n    if x => return\n    else => echo 1\n}",
            "fn g() {\n    throw {\n        type: \"Bad\"\n        message: \"boom\"\n    }\n}",
            "throw {\n    type: \"Bad\",\n    message: \"boom\"\n}",
        ] {
            assert_eq!(format(source).unwrap(), source);
        }
        let S::Fn(f) = &parse("fn f() => risky()\ncatch => 1").unwrap()[0].kind else {
            panic!()
        };
        assert!(matches!(f.body[0].kind, S::Try(..)));
        // A brace that ends an expression body does not end the function.
        // Joined to it, the handler would become that expression's fallback.
        for source in [
            "fn h(x: int) => match x {\n    1 => throw Bad \"x\"\n    _ => 0\n}\ncatch => 7",
            "fn g() => throw {\n    type: \"Bad\"\n    message: \"boom\"\n}\ncatch => 1",
        ] {
            for text in [source.to_owned(), format(source).unwrap()] {
                let S::Fn(f) = &parse(&text).unwrap()[0].kind else {
                    panic!()
                };
                assert!(matches!(f.body[0].kind, S::Try(..)), "{text}");
            }
        }
        // Braced bodies keep their compact clause layout.
        for (source, expected) in [
            ("try {\n}\ncatch {\n}", "try {\n} catch {\n}"),
            ("if a {\n}\nelse {\n}", "if a {\n} else {\n}"),
        ] {
            assert_eq!(format(source).unwrap(), expected);
        }
        let S::If(branches, no) = &parse("if x => return else => echo 1").unwrap()[0].kind else {
            panic!()
        };
        assert!(matches!(branches[0].1[0].kind, S::Return(None)) && no.len() == 1);
    }

    #[test]
    fn formatting_keeps_the_line_breaks_and_blank_lines_of_the_author() {
        let source = "\n\n// Head.\n\n\n\nfn show(\n  id: int, // the id\n\n  name: string,\n): string\n  ->can(owner)\n     // why\n    ->cache(5m) {\n\n  let user = {\n        name: \"Joan\", tags: [\n     \"a\",\n   // last\n ] }\n  let x = user.name\n    ->upper()\n    ->map(fn(a) {\n         return a\n   })\n  let ok = a\n     and b or\n c\n  if ok\n  {\n  }\n  else\n  {\n  }\n  return foo(\n      fn(x) =>\n        x)\n}\n\n\n";
        let expected = "// Head.\n\nfn show(\n    id: int, // the id\n\n    name: string,\n): string\n    ->can(owner)\n    // why\n    ->cache(5m) {\n    let user = {\n        name: \"Joan\", tags: [\n            \"a\",\n            // last\n        ] }\n    let x = user.name\n        ->upper()\n        ->map(fn(a) {\n            return a\n        })\n    let ok = a\n        and b or\n        c\n    if ok {\n    } else {\n    }\n    return foo(\n        fn(x) => x)\n}\n";
        for source in [source, expected, &source.replace('\n', "\r\n")] {
            assert_eq!(format(source).unwrap(), expected);
        }
        // Nothing is added to a file that has no line after its last one.
        assert_eq!(format(expected.trim_end()).unwrap(), expected.trim_end());
        assert_eq!(format("\n\n").unwrap(), "");
    }

    #[test]
    fn one_blank_line_parts_two_things_and_none_opens_or_closes_a_block() {
        let source = "\n\nfn a() {\n\n\n    // why\n\n\n    let x = [\n        1,\n\n\n        2,\n    ]\n\n\n    if x == null {\n\n        echo 1\n\n    }\n    echo 2\n    echo 3\n\n\n}\nfn b() {\n\n}\n\n\n\nstruct P {\n\n    a: int\n\n\n    b: int\n\n}\nroutes {\n\n    get('/')=>'one'\n\n\n    get('/two') {\n\n        return 'two'\n\n    }\n\n}\nlet t = ```text\n\n\n  kept\n\n\n```\n\n\n";
        let expected = "fn a() {\n    // why\n\n    let x = [\n        1,\n\n        2,\n    ]\n\n    if x == null {\n        echo 1\n    }\n    echo 2\n    echo 3\n}\nfn b() {\n}\n\nstruct P {\n    a: int\n\n    b: int\n}\nroutes {\n    get('/') => 'one'\n\n    get('/two') {\n        return 'two'\n    }\n}\nlet t = ```text\n\n\n  kept\n\n\n```\n";
        for source in [source, expected, &source.replace('\n', "\r\n")] {
            assert_eq!(format(source).unwrap().replace("\r\n", "\n"), expected);
        }
    }

    #[test]
    fn a_set_type_is_the_same_program_wherever_it_stands() {
        let source = "fn f(a: set<int>) {\n}\n";
        let moved = format!("\n// why\n{source}");
        assert_eq!(super::wrap::program(source), super::wrap::program(&moved));
    }

    #[test]
    fn formatting_never_changes_a_program() {
        let mut folders = vec!["examples".into(), std::path::PathBuf::from("site")];
        let mut programs = 0;
        // Fixed steps, so a failure repeats.
        let mut at = 7;
        let mut step = |to: usize| {
            at = (at * 69_069 + 1) % 4_294_967_296_usize;
            at / 65_536 % to
        };
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "kscript") {
                    continue;
                }
                let mut text = std::fs::read_to_string(&path).unwrap();
                let Some(mut tree) = super::wrap::program(&text) else {
                    continue;
                };
                // The file as written, then with ever more line breaks and
                // comments between its words.
                for _ in 0..8 {
                    let once = format(&text).unwrap();
                    assert!(
                        super::wrap::program(&once).as_ref() == Some(&tree),
                        "{path:?}\n{text}\n---\n{once}"
                    );
                    assert_eq!(format(&once).unwrap(), once, "{path:?}");
                    programs += 1;
                    let words = Parser::new(&text, 0, 0).unwrap().tokens;
                    let end = words[step(words.len())].end;
                    let mut edited = text.clone();
                    edited.insert_str(end, ["\n", "\n\n\n", " // why\n"][step(3)]);
                    if let Some(new) = super::wrap::program(&edited) {
                        (text, tree) = (edited, new);
                    }
                }
            }
        }
        assert!(programs > 500, "{programs}");
    }

    #[test]
    fn imported_blocks_format_as_fields_without_consuming_statement_bodies() {
        let source = "let x=lib{item:other{count:1}, // keep\nshow:false,}\nif x.ok{}\nwhile x{}\nfor i in x{}\necho x\n{a:1}";
        let expected = "let x = lib {\n    item: other {\n        count: 1\n    }, // keep\n    show: false,\n}\nif x.ok {\n}\nwhile x {\n}\nfor i in x {\n}\necho x\n{ a: 1 }";
        assert_eq!(format(source).unwrap(), expected);
        assert_eq!(format(expected).unwrap(), expected);
        assert_eq!(parse(expected).unwrap().len(), 6);
    }

    #[test]
    fn raw_fences_preserve_data_and_suppress_editor_suggestions() {
        for eol in ["\n", "\r\n"] {
            let markup = r#"<p title="friend">{name} {assert(false)} 🦀</p>"#;
            let program = format!("echo ```html{eol}  {markup}{eol}  ```");
            let stmts = parse(&program).unwrap();
            assert!(matches!(&stmts[0].kind, S::Echo(Expr {
                    kind: E::Fence { label, start: 8, body, .. }, ..
                }) if label == "html" && body == &format!("  {markup}")));
            assert_eq!(format(&program).unwrap(), program);
            assert!(cursor(&program[..program.len() - 3]).is_none());
        }
        for bad in [
            "echo ```html",
            "echo ```html\nmissing close",
            "echo ```html x\n```",
        ] {
            let error = parse(bad).unwrap_err();
            assert_eq!(error["start"], 5);
            assert_eq!(error["code"], "KS_SYNTAX");
        }
    }

    #[test]
    fn canonical_layout() {
        let input = "fn go( a : int, flags? : bool ) : int{var x= -a;while x<0{x+=1};return x}\n// α\necho go(3,not flags)";
        let output = format(input).unwrap();
        assert_eq!(
            output,
            "fn go(a: int, flags?: bool): int {\n    var x = -a\n    while x < 0 {\n        x += 1\n    }\n    return x\n}\n// α\necho go(3, not flags)"
        );
        assert_eq!(format(&output).unwrap(), output);
    }

    #[test]
    fn refinement_rules_round_trip_with_literal_spans() {
        let source = concat!(
            "type CompanyId with[int]{min:1}\r\n",
            "type Username with [handle]{min : 3\r\nmax:20 // π\r\nnot:[@admin,@root]}"
        );
        let nodes = parse(source).unwrap();
        assert_eq!(
            nodes[0].kind,
            S::Type(Refinement {
                sealed: false,
                export: false,
                members: vec![],
                optional: vec![],
                name: "CompanyId".into(),
                base: "int".into(),
                min: Some(1),
                max: None,
                written: [None, None],
                one_of: false,
                fold: 0,
                with: vec![],
                requires: vec![],
                params: vec![],
                contract: vec![],
                pattern: None,
                choices: vec![],
                hidden: false,
                private: vec![],
                mapping: None,
                rules: vec![],
                asked: None,
                messages: vec![],
                tidy: None,
                check: None,
                error: false,
                defaults: Vec::new(),
                spans: vec![],
            })
        );
        let S::Type(user) = &nodes[1].kind else {
            panic!()
        };
        assert_eq!(user.name, "Username");
        assert_eq!(user.base, "handle");
        assert_eq!((user.min, user.max), (Some(3), Some(20)));
        assert_eq!(user.choices.len(), 2);
        for (item, raw) in user.choices.iter().zip(["@admin", "@root"]) {
            assert_eq!(item.kind, E::Handle(raw.into()));
            assert_eq!(&source[item.start..item.end], raw);
        }
        let formatted = format(source).unwrap();
        assert_eq!(
            formatted,
            concat!(
                "type CompanyId with [int] {\n    min: 1\n}\n",
                "type Username with [handle] {\n    min: 3\n    max: 20 // π\n    not: [@admin, @root]\n}"
            )
        );
        assert_eq!(format(&formatted).unwrap(), formatted);
    }

    #[test]
    fn public_types_and_qualified_names_round_trip() {
        let source = concat!(
            "export enum Method{GET,HEAD;POST}\n",
            "export interface Request {method: api.Method, trace: api.Trace?}\n",
            "export type Status with[int] {min:100}\n",
            "fn serve(req: api.Request): api.Status => req.status"
        );
        let output = format(source).unwrap();
        assert!(output.contains("method: api.Method,\n    trace: api.Trace?"));
        assert!(output.ends_with("fn serve(req: api.Request): api.Status => req.status"));
        assert_eq!(format(&output).unwrap(), output);
        let declarations = parse(&output).unwrap();
        let types = declarations.iter().filter_map(|stmt| match &stmt.kind {
            S::Type(t) => Some(t),
            _ => None,
        });
        assert_eq!(types.clone().count(), 3);
        assert!(types.into_iter().all(|t| t.export));
        assert!(parse("enum = {}\ninterface = {}").is_ok());
    }

    #[test]
    fn refinement_separators_signed_bounds_and_contextual_names() {
        let source = "type Level with [int] {min: -9223372036854775808, max: 9223372036854775807; not: [0],}";
        let formatted = format(source).unwrap();
        assert_eq!(format(&formatted).unwrap(), formatted);
        let S::Type(level) = &parse(&formatted).unwrap()[0].kind else {
            panic!()
        };
        assert_eq!((level.min, level.max), (Some(i64::MIN), Some(i64::MAX)));
        let identifiers = "fn type(with: int) => with\ntype(1)\ntype = with\ntype in values";
        assert_eq!(format(identifiers).unwrap(), identifiers);
    }

    #[test]
    fn malformed_refinements_point_at_the_offending_token() {
        for (source, token) in [
            ("if true { type X with [int] {} }", "type"),
            ("if true { enum X { A } }", "enum"),
            ("export enum X { A, A }", "A"),
            ("enum X { A B }", "B"),
            ("interface User { id: int, id: string }", "id"),
            ("interface User { id string }", "string"),
            ("export interface Empty {}", "}"),
            ("export enum Empty {}", "}"),
            ("type X with int {}", "int"),
            ("type X with [int, string] {}", ","),
            ("type X with [int] { min: 1 max: 2 }", "max"),
            ("type X with [int] { min: 1, min: 2 }", "min"),
            ("type X with [int] { max: 1.5 }", "1.5"),
            (
                "type X with [int] { min: 9223372036854775808 }",
                "9223372036854775808",
            ),
            ("type X with [handle] { not: @admin }", "@admin"),
            ("type X with [handle] { not: [], not: [@a] }", "not"),
            ("type X with [handle] { // π\nvalidate: f() }", "validate"),
            ("type X with [int] { min: 1", ""),
        ] {
            let err = parse(source).unwrap_err();
            let start = source.rfind(token).unwrap();
            assert_eq!(err["code"], "KS_SYNTAX", "{source}");
            assert_eq!(err["start"], start, "{source}");
            assert_eq!(err["end"], start + token.len(), "{source}");
            assert_eq!(format(source).unwrap_err(), err);
        }
    }

    #[test]
    fn choices_unions_flags_and_defaults() {
        let src = "fn send(to: int|uuid, (text: string | template: Template)?, now|later?: bool, copies: int = 2) {}";
        let S::Fn(f) = &parse(src).unwrap()[0].kind else {
            panic!()
        };
        assert_eq!(f.params[0].ty, "int|uuid");
        for (i, p) in f.params[1..5].iter().enumerate() {
            assert_eq!(p.group, Some(i / 2));
            assert!(p.optional);
            assert_eq!(src[p.start..p.end], p.name);
        }
        assert!(f.params[5].default.is_some());
        for src in ["fn f(a|b: int = 1) {}", "fn g(x: int, a: int | b: bool) {}"] {
            assert!(parse(src).is_err());
        }
    }

    #[test]
    fn static_imports_and_exports() {
        let src = r#"import "acme/math" as math; export fn twice(i: int) => math.double(i)"#;
        let nodes = parse(src).unwrap();
        assert!(
            matches!(&nodes[0].kind,S::Import{path,alias,..} if path=="acme/math" && alias=="math")
        );
        assert!(matches!(&nodes[1].kind,S::Fn(f) if f.export));
        for bad in [
            "if true { import 'a/b' as b }",
            "import expr as m",
            r#"import "{path}" as m"#,
        ] {
            assert!(parse(bad).is_err());
        }
    }

    #[test]
    fn expressions_and_precise_spans() {
        let src = r#"echo "π {1+2*3}""#;
        let S::Echo(Expr {
            kind: E::Interpolate(parts),
            ..
        }) = &parse(src).unwrap()[0].kind
        else {
            panic!()
        };
        let E::Binary(_, op, right) = &parts[1].kind else {
            panic!()
        };
        assert_eq!(op, "+");
        assert_eq!(&src[right.start..right.end], "2*3");
        let err = parse("echo 'π'; f(a: )").unwrap_err();
        assert_eq!(err["start"], 16);
        assert_eq!(err["end"], 17);
        for src in [
            "echo 1h30m; -1",
            "for i in 1..=10 { if i == 2 { break } else { continue } }",
            "echo { names: [@Kyle, GBP19.99, 2.5, 30m] }.names[0]",
            "let path: string? = null; echo path?.length ?? 0",
            "folder\n ->copy(to: destination, not recursive)",
            "echo 'literal {no}' // end",
        ] {
            let text = format(src).unwrap();
            assert_eq!(format(&text).unwrap(), text);
        }
    }

    #[test]
    fn else_if_chains_callbacks_and_escapes_parse_flat() {
        let mut chain = String::from("if a == 0 { echo 0 }");
        for i in 1..1000 {
            chain.push_str(&format!(" else if a == {i} {{ echo {i} }}"));
        }
        let S::If(branches, no) = &parse(&chain).unwrap()[0].kind else {
            panic!()
        };
        assert_eq!((branches.len(), no.len()), (1000, 0));
        let source = "echo xs->filter(.user.active)->map(->trim())";
        let S::Echo(Expr {
            kind: E::Method(receiver, _, args, _),
            ..
        }) = &parse(source).unwrap()[0].kind
        else {
            panic!()
        };
        let E::Fn(f) = &args[0].value.kind else {
            panic!()
        };
        assert_eq!(f.params[0].name, IMPLICIT);
        assert_eq!(&source[args[0].start..args[0].end], "->trim()");
        let E::Method(_, _, args, _) = &receiver.kind else {
            panic!()
        };
        assert_eq!(&source[args[0].start..args[0].end], ".user.active");
        for (raw, decoded) in [
            ("a\\{b\\}", Some("a{b}")),
            ("\\u{1F600}\\u00e9", Some("😀é")),
            ("\\ud83d\\ude00", Some("😀")),
            ("tab\tok", Some("tab\tok")),
            ("\\x41", None),
            ("\\u{}", None),
            ("\\u{D800}", None),
            ("\\udc00", None),
            ("line\nbreak", None),
        ] {
            assert_eq!(unescape(raw).as_deref(), decoded, "{raw}");
        }
        for source in [
            "let x = if a { 1 } else if b { 2 } else { 3 }",
            "for k, v in m {\n}",
            "for i in xs by -1 {\n}",
            "try => return catch => echo 1",
            "let xs: list<int> = []",
            "fn f(grid: list<list<int>>): list<string> {\n}",
        ] {
            assert_eq!(format(source).unwrap(), source);
            assert!(parse(source).is_ok(), "{source}");
        }
    }

    #[test]
    fn limit_recursion_and_iterative_chains() {
        let chain = ".x".repeat(30);
        assert!(parse(&format!("(x{chain}){chain}")).is_err());
        for fragment in ["(", "{", "!", "1 + ", "x.", "f(", "if true {", "x->f()."] {
            assert!(parse(&fragment.repeat(500)).is_err());
        }
    }

    #[test]
    fn attributes_parse_skip_and_format_canonically() {
        let source = "/// Doc\n@example(\"a\") {\nlet x=1\necho x\n}\n@deprecated(use:inc)\n@see(inc)\nexport fn inc(x:int):int=>x\nexport interface B {\n/// d\n@deprecated\nold?:string\nid:int }\n";
        let tree = parse(source).unwrap();
        assert_eq!(tree.len(), 3, "attributes add no statements");
        let once = format(source).unwrap();
        assert_eq!(format(&once).unwrap(), once, "formatting is stable");
        let lines: Vec<&str> = once.lines().collect();
        assert!(lines.iter().any(|l| l.starts_with("@deprecated(use:")));
        assert!(lines.iter().any(|l| l.starts_with("export fn inc")));
        assert!(lines.contains(&"    @deprecated"));
    }

    #[test]
    fn attributes_reject_unknown_names_and_missing_declarations() {
        assert!(parse("@wat\nfn f() => 1\n").is_err());
        assert!(parse("fn f() => 1\n@see(f)\n").is_err());
        assert!(parse("@internal\nlet x = 1\n").is_err());
        assert!(parse("/// docs are comments\nfn f() => 1\n").is_ok());
    }
}
