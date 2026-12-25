//! Lowers a `view` declaration to statements. A typed view
//! ([`crate::views::typed`]) concatenates its literal text with escaped
//! values. A view kept as source ([`crate::views::check`]) hands the source,
//! its references and its parameters to the library's `declare`.
//!
//! Every node is built by a function that is never inlined: the AST types are
//! large, and building them in place made this the largest part of views in
//! the production binary.

use crate::maps::{BTreeMap, BTreeSet};
use crate::syntax::{self, Arg, E, Expr, Markup, S, Stmt};
#[cfg(feature = "host")]
use crate::views::Heard;
use crate::views::{
    Component, Directive, Field, Given, Piece, Range, Reference, Rejection, Site, check, typed,
};

/// A view's `{layout …}` call: the module alias, when qualified, and the name.
pub(crate) struct Layout {
    pub alias: Option<String>,
    pub name: String,
    pub span: Range,
}

/// A checked view as code.
pub(crate) struct Lowered {
    pub body: Vec<Stmt>,
    pub layout: Option<Layout>,
    /// What it calls with values, and the fields that its controls change.
    #[cfg(feature = "host")]
    pub calls: Calls,
    #[cfg(feature = "host")]
    pub bound: BTreeSet<String>,
}

/// The production command has no components, so it leaves their markup out.
pub(crate) const HOST: bool = cfg!(any(feature = "host", test));

/// The accumulator. No source name holds `#`, so no slot can reach it.
const OUT: &str = "#out";

/// The value of a `k:page` and the markup of its `<head>`.
const PAGE: &str = "#page";
const HEAD: &str = "#head";

/// What the library knows of a component while it draws it.
pub(crate) const LIVE: &str = "#live";

/// The actions a view calls with values, each with the inputs that it gives.
pub(crate) type Calls = BTreeMap<String, BTreeSet<String>>;

struct Lower<'a> {
    /// The fence at its file offset, so parsed spans are the file's.
    source: String,
    base: usize,
    alias: &'a str,
    pieces: std::vec::IntoIter<Piece>,
    temporaries: usize,
    component: Option<&'a Component<'a>>,
    calls: Calls,
    /// The fields that controls outside a form change.
    bound: BTreeSet<String>,
    /// The text of the call that the open form makes, in a local.
    form: Option<String>,
    /// Where its action is named.
    #[cfg_attr(not(feature = "host"), allow(dead_code))]
    action: Option<Range>,
    layout: Option<(Expr, Layout)>,
    /// The value of `k:page` was read, and where it is written.
    page: Option<Range>,
    /// The author wrote `<body>`.
    body: bool,
}

/// The piece that closes a branch.
enum Stop {
    ElseIf(Range),
    Case(Range),
    Else,
    End,
}

#[inline(never)]
fn node(kind: E, at: Range) -> Expr {
    Expr {
        kind,
        start: at.0,
        end: at.1,
    }
}

#[inline(never)]
fn string(text: &str, at: Range) -> Expr {
    node(E::Str(text.into()), at)
}

#[inline(never)]
fn name(text: &str, at: Range) -> Expr {
    node(E::Name(text.into()), at)
}

#[inline(never)]
fn binary(left: Expr, op: &str, right: Expr) -> Expr {
    let at = (left.start, left.end);
    node(E::Binary(Box::new(left), op.into(), Box::new(right)), at)
}

#[inline(never)]
fn member(base: Expr, field: &str, at: Range) -> Expr {
    node(E::Property(Box::new(base), field.into(), false, at.0), at)
}

#[inline(never)]
fn entry(entries: &mut Vec<(String, Expr)>, key: &str, value: Expr) {
    entries.push((key.into(), value));
}

#[inline(never)]
pub(crate) fn argument(value: Expr) -> Arg {
    Arg {
        label: None,
        start: value.start,
        end: value.end,
        value,
    }
}

#[inline(never)]
fn statement(kind: S, at: Range) -> Stmt {
    Stmt {
        kind,
        start: at.0,
        end: at.1,
    }
}

#[inline(never)]
fn push(body: &mut Vec<Stmt>, kind: S, at: Range) {
    body.push(statement(kind, at));
}

#[inline(never)]
fn bind(mode: &str, name: &str, value: Expr, at: Range) -> Stmt {
    statement(
        S::Bind {
            mode: mode.into(),
            name: name.into(),
            ty: None,
            value,
        },
        at,
    )
}

#[inline(never)]
fn when(test: Expr, body: Vec<Stmt>, at: Range) -> Stmt {
    statement(S::If(vec![(test, body)], vec![]), at)
}

/// A scope of its own for temporaries.
#[inline(never)]
fn scoped(first: Stmt, second: Stmt, at: Range) -> Stmt {
    when(node(E::Bool(true), at), vec![first, second], at)
}

/// Append the pending parts in one step.
#[inline(never)]
fn append(body: &mut Vec<Stmt>, parts: &mut Vec<Expr>, at: Range) {
    if parts.is_empty() {
        return;
    }
    let value = if parts.len() == 1 {
        parts.remove(0)
    } else {
        node(E::Interpolate(std::mem::take(parts)), at)
    };
    let kind = S::Assign {
        name: OUT.into(),
        path: Vec::new(),
        op: "+=".into(),
        value,
    };
    push(body, kind, at);
}

impl Lower<'_> {
    fn temporary(&mut self) -> String {
        self.temporaries += 1;
        format!("#v{}", self.temporaries)
    }

    fn file(&self, at: Range) -> Range {
        (self.base + at.0, self.base + at.1)
    }

    fn invalid(&self, at: Range) -> Rejection {
        Rejection {
            code: "KS_VIEW",
            message: "Expected a KScript expression".into(),
            span: at,
        }
    }

    fn parse<T>(
        &self,
        code: Range,
        with: impl Fn(&str, usize) -> Result<T, serde_json::Value>,
    ) -> Result<T, Rejection> {
        let code = self.file(code);
        with(&self.source[..code.1], code.0).map_err(|error| {
            let mut rejection = self.invalid(code);
            if let Some(message) = error["message"].as_str() {
                rejection.message = message.to_owned().into();
            }
            rejection
        })
    }

    fn expr(&self, code: Range) -> Result<Expr, Rejection> {
        self.parse(code, syntax::fragment)
    }

    fn markup(&self, kind: Markup, value: Expr) -> Expr {
        let at = (value.start, value.end);
        node(E::Markup(kind, self.alias.into(), Box::new(value)), at)
    }

    /// A value as the body of a JSON script: `let #v = value`, then
    /// `#v->toJson()` with every character that markup could start with written
    /// as a JSON escape. In JSON those characters only occur inside strings.
    #[inline(never)]
    fn json(&mut self, value: Expr, at: Range) -> Result<Stmt, Rejection> {
        let method = |value, name: &str, args| {
            let call = E::Method(Box::new(value), name.into(), args, at.0);
            node(call, at)
        };
        let value = match value.kind {
            E::Method(value, name, args, _) if name == "toJson" => {
                // A shape or a mapping could name fields of an unexposed model
                // after the check below.
                if !args.is_empty() {
                    let mut rejection = self.invalid(at);
                    rejection.message =
                        "Pass the value itself here. Build a struct to choose its fields".into();
                    return Err(rejection);
                }
                *value
            }
            _ => value,
        };
        let temporary = self.temporary();
        let local = name(&temporary, at);
        let checked = self.markup(Markup::Data, value);
        let mut text = self.markup(Markup::Json, method(local, "toJson", vec![]));
        for (from, to) in [("<", "\\u003c"), (">", "\\u003e"), ("&", "\\u0026")] {
            let args = vec![argument(string(from, at)), argument(string(to, at))];
            text = method(text, "replace", args);
        }
        let mut inner = vec![];
        append(&mut inner, &mut vec![text], at);
        let first = bind("let", &temporary, checked, at);
        Ok(scoped(first, inner.remove(0), at))
    }

    fn rejected(&self, code: &'static str, message: String, at: Range) -> Rejection {
        Rejection {
            code,
            message: message.into(),
            span: at,
        }
    }

    /// `library.name(#live, …)`.
    fn hook(&self, name_: &str, args: Vec<Expr>, at: Range) -> Expr {
        let library = self
            .component
            .and_then(|c| c.live)
            .map_or("", |live| live.0);
        // See `lower` in `modules/live.rs`.
        let library = &format!("@{library}");
        let mut given = vec![argument(name(LIVE, at))];
        given.extend(args.into_iter().map(argument));
        let hook = member(name(library, at), name_, at);
        node(E::Call(Box::new(hook), given), at)
    }

    /// Attributes that the component library names and the view library writes.
    fn attributes(&self, hook: &str, args: Vec<Expr>, at: Range) -> Expr {
        let given = vec![argument(self.hook(hook, args, at))];
        let write = member(name(self.alias, at), "attributes", at);
        node(E::Call(Box::new(write), given), at)
    }

    /// The record that declares the inputs of the action named at `code`.
    #[cfg(feature = "host")]
    fn inputs(&self, component: &Component<'_>, code: Range) -> String {
        let at = self.file(code);
        let action = self.source[at.0..at.1].split('(').next();
        let action = action.unwrap_or_default().trim();
        format!("{}.@in_{action}", component.name)
    }

    /// The kind of a control, once its input has a type that it can send.
    fn fitting(&self, kind: &str, _input: &str, at: Range) -> Expr {
        let kind = string(kind, at);
        #[cfg(feature = "host")]
        if let Some(component) = self.component {
            let record = match self.action {
                Some(code) if self.form.is_some() => self.inputs(component, code),
                _ => component.name.to_owned(),
            };
            return self.markup(Markup::Fits(record, _input.to_owned()), kind);
        }
        kind
    }

    /// The most bytes that a form with files may send.
    fn file_bytes(&self, code: Range) -> Expr {
        let none = node(E::Int(0), self.file(code));
        #[cfg(feature = "host")]
        if let Some(component) = self.component {
            let record = self.inputs(component, code);
            return self.markup(Markup::Files(record), none);
        }
        none
    }

    fn given(&self, given: Option<Given>, none: E, at: Range) -> Result<Expr, Rejection> {
        Ok(match given {
            None => node(none, at),
            Some(Given::Text(_)) if matches!(none, E::Bool(_)) => node(E::Bool(true), at),
            Some(Given::Text(text)) => string(&text, at),
            Some(Given::Code(code)) if matches!(none, E::Bool(_)) => self.expr(code)?,
            Some(Given::Code(code)) => self.markup(Markup::Given, self.expr(code)?),
        })
    }

    /// `{remove(item.id)}` as the text that the browser sends back. `bound`
    /// holds the inputs that the controls of its form send.
    ///
    /// Gives the inputs that it leaves open too. An `event` fills those of
    /// `bound` that the call itself does not give.
    fn call(
        &mut self,
        code: Range,
        bound: &[String],
        event: bool,
    ) -> Result<(Expr, Vec<String>), Rejection> {
        let at = self.file(code);
        let expr = self.expr(code)?;
        let (action, args) = match expr.kind {
            E::Name(name) => (name, vec![]),
            E::Call(target, args) => match target.kind {
                E::Name(name) => (name, args),
                _ => return Err(self.invalid(at)),
            },
            _ => return Err(self.invalid(at)),
        };
        let Some(component) = self.component else {
            return Err(self.invalid(at));
        };
        let inputs = component.action(&action).unwrap_or_default();
        let mut given: Vec<(String, Expr)> = vec![];
        for (index, arg) in args.into_iter().enumerate() {
            let label = arg.label.as_deref();
            let input = match label {
                Some(label) => inputs.iter().find(|(name, _)| *name == label),
                None => inputs.get(index),
            };
            let span = (arg.start, arg.end);
            let Some((input, _)) = input else {
                let names: Vec<_> = inputs.iter().map(|(name, _)| *name).collect();
                let message = format!("{action} takes ({})", names.join(", "));
                return Err(self.rejected("KS_ARGUMENT", message, span));
            };
            if given.iter().any(|(name, _)| name == input)
                || !event && bound.iter().any(|b| b == input)
            {
                let message = format!("{input} is given twice, here and by its input");
                return Err(self.rejected("KS_ARGUMENT", message, span));
            }
            given.push(((*input).to_owned(), arg.value));
        }
        let missing: Vec<_> = inputs
            .iter()
            .filter(|(name, needed)| {
                *needed && !given.iter().any(|(g, _)| g == name) && !bound.iter().any(|b| b == name)
            })
            .map(|(name, _)| *name)
            .collect();
        if let Some(first) = missing.first() {
            let names = missing.join(", ");
            let message = format!(
                "{action} needs {names}. Give it here, as in {{{action}({first}: value)}}, or bind={{{first}}} to an input of its form"
            );
            return Err(self.rejected("KS_ARGUMENT", message, at));
        }
        let open = inputs.iter().map(|(name, _)| *name);
        let open = open.filter(|name| !given.iter().any(|(g, _)| g == name));
        let open = open.map(str::to_owned).collect();
        if given.is_empty() {
            return Ok((string(&action, at), open));
        }
        let used = self.calls.entry(action.clone()).or_default();
        used.extend(given.iter().map(|(input, _)| input.clone()));
        let args = given.into_iter().map(|(input, value)| Arg {
            label: Some(input),
            start: value.start,
            end: value.end,
            value: self.markup(Markup::Given, value),
        });
        let target = name(&format!("{}.@call:{action}", component.name), at);
        Ok((node(E::Call(Box::new(target), args.collect()), at), open))
    }

    /// The attributes of an element that runs actions by itself.
    #[cfg(feature = "host")]
    fn events(&mut self, heard: Vec<Heard>) -> Result<Vec<Expr>, Rejection> {
        let (mut written, mut own) = (vec![], vec![]);
        let mut place = (0, 0);
        for heard in heard {
            let at = self.file(heard.call);
            place = at;
            let component = self.component.map_or("", |c| c.name);
            let Some((component_at, action_at)) = heard.done else {
                let (call, open) = self.call(heard.call, &heard.fills, true)?;
                let fills = heard.fills.iter().filter(|name| open.contains(name));
                let fills = fills.cloned().collect::<Vec<_>>().join(" ");
                let takes = matches!(heard.event.as_str(), "sort" | "drop");
                let kind = heard.kind.unwrap_or_else(|| match takes {
                    true => component.to_lowercase(),
                    false => "-".into(),
                });
                let event = string(&heard.event, at);
                own.push(node(
                    E::List(vec![event, call, string(&fills, at), string(&kind, at)]),
                    at,
                ));
                continue;
            };
            let (component_at, action_at) = (self.file(component_at), self.file(action_at));
            let action = self.source[action_at.0..action_at.1].to_owned();
            // Whatever the call leaves open is an input of the other action.
            let text = self.source[at.0..at.1].to_owned();
            let named = text.split('(').next().unwrap_or_default().trim().to_owned();
            let inputs = self
                .component
                .and_then(|c| c.action(&named))
                .unwrap_or_default();
            let all: Vec<String> = inputs.iter().map(|(name, _)| (*name).to_owned()).collect();
            let needed: Vec<String> = inputs
                .iter()
                .filter(|(_, needed)| *needed)
                .map(|(name, _)| (*name).to_owned())
                .collect();
            let (call, open) = self.call(heard.call, &all, true)?;
            let takes = open.join(" ");
            let needed = open
                .into_iter()
                .filter(|name| needed.contains(name))
                .collect();
            let named = self.source[component_at.0..component_at.1].to_owned();
            let named = match named.split_once('.') {
                Some((alias, component)) => {
                    member(name(alias, component_at), component, component_at)
                }
                None => name(&named, component_at),
            };
            let told = node(
                E::Markup(
                    Markup::Told(action.clone(), needed),
                    self.alias.into(),
                    Box::new(named),
                ),
                (component_at.0, action_at.1),
            );
            let args = vec![
                told,
                string(&action, at),
                call,
                string(&takes, at),
                node(E::Bool(heard.event == "done.page"), at),
            ];
            written.push(self.attributes("listen", args, at));
        }
        if !own.is_empty() {
            written.push(self.attributes("trigger", vec![node(E::List(own), place)], place));
        }
        Ok(written)
    }

    /// `Sales(year: 2026, later: "Loading sales")` stands for its text until
    /// the part is due. Its arguments wait too.
    #[cfg(feature = "host")]
    fn later(&self, value: Expr) -> Expr {
        let at = (value.start, value.end);
        let E::Call(callee, mut args) = value.kind else {
            return value;
        };
        let last = match &callee.kind {
            E::Name(name) => name,
            E::Property(_, name, false, _) => name,
            _ => return node(E::Call(callee, args), at),
        };
        let part = last.starts_with(|c: char| c.is_ascii_uppercase());
        let found = args
            .iter()
            .position(|arg| part && arg.label.as_deref() == Some("later"));
        let Some(found) = found else {
            return node(E::Call(callee, args), at);
        };
        let words = args.remove(found).value;
        let part = |part, mut args: Vec<Expr>| {
            args.insert(0, (*callee).clone());
            let list = Box::new(node(E::List(args), at));
            node(E::Markup(Markup::Part(part), self.alias.into(), list), at)
        };
        let whole = node(E::Call(callee.clone(), args), at);
        let kind = E::Ternary(
            Box::new(part("@due", vec![])),
            Box::new(part("@shown", vec![whole])),
            Box::new(part("@wait", vec![words])),
        );
        node(kind, at)
    }

    /// The call of the open form, or no text for a field of the component.
    fn within(&self, at: Range) -> Expr {
        match &self.form {
            Some(call) => name(call, at),
            None => string("", at),
        }
    }

    /// The value that an input starts with: the field of that name.
    fn started(&self, input: &str, at: Range) -> Expr {
        let has = self.component.is_some_and(|c| c.fields.contains(&input));
        if !has {
            return node(E::Null, at);
        }
        self.markup(Markup::Given, name(input, at))
    }

    fn field(&mut self, field: Field) -> Result<Expr, Rejection> {
        let at = self.file(field.input);
        if field.kind == "secret" && self.form.is_none() {
            let message = "A page keeps what this input holds, and a visitor can read it. Put a password in a <form on:submit={name}>";
            return Err(self.rejected("KS_VIEW", message.into(), at));
        }
        let input = self.source[at.0..at.1].to_owned();
        if self.form.is_none() {
            self.bound.insert(input.clone());
        }
        // A password and a file are never written back.
        let value = match field.kind {
            "secret" | "file" | "files" => node(E::Null, at),
            _ => self.started(&input, at),
        };
        let args = vec![
            self.within(at),
            string(&input, at),
            self.fitting(field.kind, &input, at),
            value,
            self.given(field.choice, E::Null, at)?,
            self.given(field.disabled, E::Bool(false), at)?,
            string(field.words.trim(), at),
        ];
        Ok(self.attributes("input", args, at))
    }

    /// The attributes that submit the action named at `code`.
    fn control(&self, code: Range) -> Expr {
        let action = string(&self.source[code.0..code.1], code);
        let hook = member(name(self.alias, code), "control", code);
        node(E::Call(Box::new(hook), vec![argument(action)]), code)
    }

    /// Statements up to the piece that closes this branch.
    fn branch(&mut self, at: Range) -> Result<(Vec<Stmt>, Stop), Rejection> {
        let (mut body, mut parts) = (vec![], vec![]);
        loop {
            // The checker closed every block, so only the fence itself ends
            // without a closing piece.
            let Some(piece) = self.pieces.next() else {
                append(&mut body, &mut parts, at);
                return Ok((body, Stop::End));
            };
            // The library writes the space before its own attributes.
            if HOST
                && matches!(
                    piece,
                    Piece::Press(..)
                        | Piece::Open(..)
                        | Piece::Field(_)
                        | Piece::On(_)
                        | Piece::Drag(..)
                )
                && let Some(Expr {
                    kind: E::Str(before),
                    ..
                }) = parts.last_mut()
            {
                before.truncate(before.trim_end().len());
            }
            match piece {
                Piece::Static(text) => {
                    if !text.is_empty() {
                        parts.push(node(E::Str(text), at));
                    }
                }
                Piece::Slot(code, Site::Json) => {
                    append(&mut body, &mut parts, at);
                    let value = self.expr(code)?;
                    body.push(self.json(value, self.file(code))?);
                }
                Piece::Slot(code, context) => {
                    let value = self.expr(code)?;
                    if let E::Name(name) = &value.kind
                        && self
                            .component
                            .is_some_and(|c| c.computed.contains(&name.as_str()))
                    {
                        let mut rejection = self.invalid(self.file(code));
                        rejection.message =
                            "Read a computed value with (), as in {caption()}".into();
                        return Err(rejection);
                    }
                    let kind = match context {
                        Site::Text => Markup::Text,
                        Site::Url(attribute, next) => Markup::Url(attribute, next),
                        Site::Path(_) => Markup::Path,
                        Site::Number => Markup::Number,
                        Site::Css => Markup::Css,
                        Site::Asset => Markup::Asset,
                        // `on=` belongs to views kept as source.
                        Site::Rcdata | Site::Attribute(_) | Site::Handler | Site::Json => {
                            Markup::Attribute
                        }
                    };
                    #[cfg(feature = "host")]
                    let value = match kind {
                        Markup::Text => self.later(value),
                        _ => value,
                    };
                    parts.push(self.markup(kind, value));
                }
                // The library writes the attributes that submit the action.
                Piece::Control(code) if HOST => {
                    let code = self.file(code);
                    parts.push(self.control(code));
                }
                Piece::Press(code, disabled, words) if HOST => {
                    let at = self.file(code);
                    let call = self.call(code, &[], false)?.0;
                    let disabled = self.given(disabled, E::Bool(false), at)?;
                    let args = vec![call, disabled, string(&words, at)];
                    parts.push(self.attributes("press", args, at));
                }
                #[cfg(feature = "host")]
                Piece::On(heard) => {
                    let written = self.events(heard)?;
                    parts.extend(written);
                }
                #[cfg(feature = "host")]
                Piece::Drag(kind, code) => {
                    let at = self.file(code);
                    let kind = kind
                        .unwrap_or_else(|| self.component.map_or("", |c| c.name).to_lowercase());
                    let value = self.markup(Markup::Given, self.expr(code)?);
                    parts.push(self.attributes("drag", vec![string(&kind, at), value], at));
                }
                Piece::Open(code, bound, files, saves) if HOST => {
                    append(&mut body, &mut parts, at);
                    let at = self.file(code);
                    let call = self.call(code, &bound, false)?.0;
                    let local = self.temporary();
                    body.push(bind("let", &local, call, at));
                    let files = match files {
                        true => self.file_bytes(code),
                        false => node(E::Int(0), at),
                    };
                    let args = vec![name(&local, at), files, string(&saves, at)];
                    self.form = Some(local);
                    self.action = Some(code);
                    parts.push(self.attributes("open", args, at));
                }
                Piece::Hidden if HOST => {
                    let hidden = self.hook("hidden", vec![self.within(at)], at);
                    parts.push(self.markup(Markup::Fields, hidden));
                }
                Piece::Close if HOST => {
                    self.form = None;
                    parts.push(self.attributes("close", vec![], at));
                }
                Piece::Field(field) if HOST => {
                    let written = self.field(*field)?;
                    parts.push(written);
                }
                Piece::Area(input) if HOST => {
                    let at = self.file(input);
                    let input = self.source[at.0..at.1].to_owned();
                    let args = vec![
                        self.within(at),
                        string(&input, at),
                        self.started(&input, at),
                    ];
                    let text = self.hook("content", args, at);
                    parts.push(self.markup(Markup::Attribute, text));
                }
                Piece::Problem(input) if HOST => {
                    let at = self.file(input);
                    let input = string(&self.source[at.0..at.1], at);
                    let shown = self.hook("problem", vec![self.within(at), input], at);
                    parts.push(self.markup(Markup::Fields, shown));
                }
                #[cfg(not(feature = "host"))]
                Piece::On(_) | Piece::Drag(..) => {}
                Piece::Control(_)
                | Piece::Press(..)
                | Piece::Open(..)
                | Piece::Hidden
                | Piece::Close
                | Piece::Field(_)
                | Piece::Area(_)
                | Piece::Problem(_) => {}
                Piece::Bool(flag, code) => {
                    let value = self.expr(code)?;
                    let at = (value.start, value.end);
                    let (on, off) = (string(&flag, at), string("", at));
                    let kind = E::Ternary(Box::new(value), Box::new(on), Box::new(off));
                    parts.push(node(kind, at));
                }
                Piece::Nullable(attribute, code) => {
                    append(&mut body, &mut parts, at);
                    let value = self.expr(code)?;
                    let at = (value.start, value.end);
                    let temporary = self.temporary();
                    let local = name(&temporary, at);
                    let mut filled = vec![
                        string(&format!("{attribute}=\""), at),
                        self.markup(Markup::Attribute, local.clone()),
                        string("\"", at),
                    ];
                    let mut inner = vec![];
                    append(&mut inner, &mut filled, at);
                    let present = binary(local, "!=", node(E::Null, at));
                    let first = bind("let", &temporary, value, at);
                    body.push(scoped(first, when(present, inner, at), at));
                }
                Piece::Block(directive, code, span) => {
                    let span = self.file(span);
                    match directive {
                        Directive::ElseIf => {
                            append(&mut body, &mut parts, at);
                            return Ok((body, Stop::ElseIf(code)));
                        }
                        Directive::Case => {
                            append(&mut body, &mut parts, at);
                            return Ok((body, Stop::Case(code)));
                        }
                        // Read before anything in the page, which cannot
                        // change it then.
                        Directive::Page => {
                            let value = self.expr(code)?;
                            let at = (value.start, value.end);
                            self.page = Some(at);
                            let value = self.markup(Markup::Page, value);
                            body.push(bind("let", PAGE, value, at));
                            body.push(bind("var", HEAD, string("", at), at));
                            body.extend(self.branch(span)?.0);
                            continue;
                        }
                        Directive::Layout => {
                            let mut call = self.expr(code)?;
                            let E::Call(callee, _) = &call.kind else {
                                return Err(self.invalid(span));
                            };
                            let (alias, name) = match &callee.kind {
                                E::Name(name) => (None, name.clone()),
                                E::Property(base, name, false, _) => {
                                    let E::Name(alias) = &base.kind else {
                                        return Err(self.invalid(span));
                                    };
                                    (Some(alias.clone()), name.clone())
                                }
                                _ => return Err(self.invalid(span)),
                            };
                            call.start = span.0;
                            call.end = span.1;
                            let layout = Layout { alias, name, span };
                            self.layout = Some((call, layout));
                            continue;
                        }
                        _ => append(&mut body, &mut parts, at),
                    }
                    body.push(self.block(directive, code, span)?);
                }
                Piece::Body => self.body = true,
                // Its own `#out`, in a scope of its own.
                Piece::Head => {
                    append(&mut body, &mut parts, at);
                    let mut inner = vec![bind("var", OUT, string("", at), at)];
                    inner.extend(self.branch(at)?.0);
                    let kind = S::Assign {
                        name: HEAD.into(),
                        path: Vec::new(),
                        op: "=".into(),
                        value: name(OUT, at),
                    };
                    push(&mut inner, kind, at);
                    body.push(when(node(E::Bool(true), at), inner, at));
                }
                Piece::Else => {
                    append(&mut body, &mut parts, at);
                    return Ok((body, Stop::Else));
                }
                Piece::End => {
                    append(&mut body, &mut parts, at);
                    return Ok((body, Stop::End));
                }
            }
        }
    }

    fn block(&mut self, directive: Directive, code: Range, at: Range) -> Result<Stmt, Rejection> {
        match directive {
            Directive::Let => {
                let (name, value) = self.parse(code, syntax::let_fragment)?;
                Ok(bind("let", &name, value, at))
            }
            Directive::For => {
                let mut loops = self.parse(code, syntax::for_fragment)?;
                loops.body = self.branch(at)?.0;
                Ok(statement(S::For(Box::new(loops)), at))
            }
            Directive::Match => {
                let subject = self.expr(code)?;
                let temporary = self.temporary();
                let (_, mut stop) = self.branch(at)?;
                let mut arms = vec![];
                let mut otherwise = vec![];
                while let Stop::Case(code) = stop {
                    let pattern = self.expr(code)?;
                    let span = (pattern.start, pattern.end);
                    let test = binary(name(&temporary, span), "==", pattern);
                    let (body, next) = self.branch(at)?;
                    arms.push((test, body));
                    stop = next;
                }
                if matches!(stop, Stop::Else) {
                    otherwise = self.branch(at)?.0;
                }
                let first = bind("let", &temporary, subject, at);
                Ok(scoped(first, statement(S::If(arms, otherwise), at), at))
            }
            // `if`, the only directive left.
            _ => {
                let mut test = self.expr(code)?;
                let mut arms = vec![];
                let mut otherwise = vec![];
                loop {
                    let (body, stop) = self.branch(at)?;
                    arms.push((test, body));
                    match stop {
                        Stop::ElseIf(code) => test = self.expr(code)?,
                        Stop::Else => {
                            otherwise = self.branch(at)?.0;
                            break;
                        }
                        _ => break,
                    }
                }
                Ok(statement(S::If(arms, otherwise), at))
            }
        }
    }
}

/// The body of a checked view: it builds the string from literals and escaped
/// slots and returns it as the library's `Html`, through the layout if any.
pub(crate) fn lower(
    source: &str,
    base: usize,
    params: &[&str],
    component: Option<&Component<'_>>,
    alias: &str,
    at: Range,
) -> Result<Lowered, Rejection> {
    let pieces = typed(source, base, params, component)?;
    let mut padded = " ".repeat(base);
    padded.push_str(source);
    let mut lower = Lower {
        source: padded,
        base,
        alias,
        pieces: pieces.into_iter(),
        temporaries: 0,
        component,
        calls: Calls::new(),
        bound: Default::default(),
        form: None,
        action: None,
        layout: None,
        page: None,
        body: false,
    };
    let mut body = vec![bind("var", OUT, string("", at), at)];
    body.extend(lower.branch(at)?.0);
    let mut out = name(OUT, at);
    if lower.page.is_some() && !lower.body {
        let parts = vec![string("<body>", at), out, string("</body>", at)];
        out = node(E::Interpolate(parts), at);
    }
    let mut result = lower.markup(Markup::Seal, out);
    if let Some(at) = lower.page {
        let head = lower.markup(Markup::Seal, name(HEAD, at));
        let args = vec![argument(name(PAGE, at)), argument(head), argument(result)];
        let hook = member(name(alias, at), "page", at);
        result = node(E::Call(Box::new(hook), args), at);
    }
    let mut layout = None;
    if let Some((mut call, target)) = lower.layout.take() {
        if let E::Call(_, args) = &mut call.kind {
            args.push(Arg {
                label: Some("content".into()),
                start: at.0,
                end: at.1,
                value: result,
            });
        }
        result = call;
        layout = Some(target);
    }
    push(&mut body, S::Return(Some(result)), at);
    Ok(Lowered {
        body,
        layout,
        #[cfg(feature = "host")]
        calls: lower.calls,
        #[cfg(feature = "host")]
        bound: lower.bound,
    })
}

/// The body of a view kept as source: `alias.declare(source, refs, values)`.
/// The checker sees the parameters as slots and no handlers, and every
/// `{book.title}` also becomes a field access with the reference's span, so the
/// compiler checks the path against the parameter's type. The value is unused
/// and has no effect.
pub(crate) fn declared(
    source: String,
    base: usize,
    params: &[&str],
    alias: &str,
    at: Range,
) -> Result<Vec<Stmt>, Rejection> {
    let refs = check(&source, base, params, None)?;
    let mut body = vec![];
    for r in refs.iter().filter(|r| !r.path.is_empty()) {
        let mut access = name(&r.name, r.span);
        for field in &r.path {
            access = member(access, field, r.span);
        }
        push(&mut body, S::Expr(access), r.span);
    }
    let mut entries = vec![];
    for r in &refs {
        entries.push(reference(r, &source, base, at));
    }
    let mut values = vec![];
    for param in params {
        entry(&mut values, param, name(param, at));
    }
    let args = vec![
        argument(node(E::Str(source), at)),
        argument(node(E::List(entries), at)),
        argument(node(E::Map(values, vec![]), at)),
    ];
    let declare = member(name(alias, at), "declare", at);
    let call = node(E::Call(Box::new(declare), args), at);
    push(&mut body, S::Return(Some(call)), at);
    Ok(body)
}

/// One reference as the data a library receives.
#[inline(never)]
pub(crate) fn reference(r: &Reference, source: &str, base: usize, at: Range) -> Expr {
    // Characters, like `slice` and `length`, not bytes.
    let chars = |to: usize| {
        let to = to - base;
        let count = source.get(..to).map_or(to, |head| head.chars().count());
        node(E::Int(count as i64), at)
    };
    let (kind, attribute) = match &r.site {
        Site::Text | Site::Rcdata => ("text", ""),
        Site::Attribute(name) => ("attribute", name.as_str()),
        Site::Url(name, _) => ("url", name.as_str()),
        Site::Path(name) => ("path", name.as_str()),
        Site::Handler => ("handler", ""),
        // Typed views only.
        Site::Asset | Site::Number | Site::Css | Site::Json => ("", ""),
    };
    let mut path = vec![];
    for field in &r.path {
        path.push(string(field, at));
    }
    let mut map = vec![];
    entry(&mut map, "name", string(&r.name, at));
    entry(&mut map, "path", node(E::List(path), at));
    entry(&mut map, "start", chars(r.span.0));
    entry(&mut map, "end", chars(r.span.1));
    entry(&mut map, "kind", string(kind, at));
    entry(&mut map, "attribute", string(attribute, at));
    node(E::Map(map, vec![]), at)
}
