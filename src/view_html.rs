//! Lowers a `view` declaration to statements. A typed view
//! ([`crate::views::typed`]) concatenates its literal text with escaped
//! values. A view kept as source ([`crate::views::check`]) hands the source,
//! its references and its parameters to the library's `declare`.
//!
//! Every node is built by a function that is never inlined: the AST types are
//! large, and building them in place made this the largest part of views in
//! the production binary.

use crate::syntax::{self, Arg, E, Expr, Markup, S, Stmt};
use crate::views::{Component, Directive, Piece, Range, Reference, Rejection, Site, check, typed};

/// A view's `{layout …}` call: the module alias, when qualified, and the name.
pub(crate) struct Layout {
    pub alias: Option<String>,
    pub name: String,
    pub span: Range,
}

/// The accumulator. No source name holds `#`, so no slot can reach it.
const OUT: &str = "#out";

/// The value of a `k:page` and the markup of its `<head>`.
const PAGE: &str = "#page";
const HEAD: &str = "#head";

/// The key a component's view takes for its forms.
pub(crate) const KEY: &str = "#key";

struct Lower<'a> {
    /// The fence at its file offset, so parsed spans are the file's.
    source: String,
    base: usize,
    alias: &'a str,
    pieces: std::vec::IntoIter<Piece>,
    temporaries: usize,
    component: Option<&'a Component<'a>>,
    keyed: bool,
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
                    parts.push(self.markup(kind, value));
                }
                // The library writes the attributes that submit the action.
                Piece::Control(code) => {
                    let code = self.file(code);
                    parts.push(self.control(code));
                }
                // The same fields and name a hand-written form carries.
                Piece::Submit(code) => {
                    let code = self.file(code);
                    let Some(library) = self.component.and_then(|c| c.forms) else {
                        let mut rejection = self.invalid(code);
                        rejection.message =
                            "on:submit needs a component library that exports fields(key: Key)"
                                .into();
                        return Err(rejection);
                    };
                    self.keyed = true;
                    let hook = member(name(library, code), "fields", code);
                    let call = E::Call(Box::new(hook), vec![argument(name(KEY, code))]);
                    parts.push(self.markup(Markup::Fields, node(call, code)));
                    parts.push(string("<input type=\"hidden\" ", code));
                    parts.push(self.control(code));
                    parts.push(string(">", code));
                }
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
/// The last value is whether a form needs [`KEY`].
pub(crate) fn lower(
    source: &str,
    base: usize,
    params: &[&str],
    component: Option<&Component<'_>>,
    alias: &str,
    at: Range,
) -> Result<(Vec<Stmt>, Option<Layout>, bool), Rejection> {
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
        keyed: false,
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
    Ok((body, layout, lower.keyed))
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
