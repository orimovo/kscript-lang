//! What a `component` with a page look becomes when its library draws live
//! pages: one that exports `events`, the words it knows after `bind.`.
//!
//! `Counter(count: 5)` draws the component into a page. It restores what the
//! visitor changed, draws, and answers the press that this request brought.
//! The library decides all of that. Only what needs the declared types is here.
use super::*;
use crate::naming::{Item, visit};
use crate::syntax::{Arg, Catch, E, Expr, Function, Markup, Param, Refinement};
use crate::view_html::{Calls, LIVE};

/// The action that every component has: it changes nothing by itself, so the
/// fields that its controls bind are what the next page is drawn from.
const DRAW: &str = "draw";
const PATCH: &str = "#patch";

/// The words after `bind.` of a library that draws live pages, and the events
/// after `on:`.
pub(super) fn words(stmts: &[Stmt]) -> Option<(String, String)> {
    let constant = |wanted: &str| {
        stmts.iter().find_map(|s| match &s.kind {
            S::Constant { name, value, .. } if name == wanted => match &value.kind {
                E::Str(words) => Some(words.clone()),
                _ => None,
            },
            _ => None,
        })
    };
    Some((
        constant("events")?,
        constant("triggers").unwrap_or_default(),
    ))
}

/// What the view of a component changes and calls.
pub(super) struct Plan {
    /// The import that names the component library.
    pub library: String,
    /// The package and file that declare it, so that two components of one
    /// name do not take each other's state.
    pub place: String,
    pub calls: Calls,
    pub bound: BTreeSet<String>,
}

/// Builds code at one place in the source.
struct At(usize, usize);

impl At {
    fn expr(&self, kind: E) -> Expr {
        Expr {
            kind,
            start: self.0,
            end: self.1,
        }
    }
    fn stmt(&self, kind: S) -> Stmt {
        Stmt {
            kind,
            start: self.0,
            end: self.1,
        }
    }
    fn name(&self, text: &str) -> Expr {
        self.expr(E::Name(text.into()))
    }
    fn text(&self, text: &str) -> Expr {
        self.expr(E::Str(text.into()))
    }
    fn get(&self, base: &str, field: &str) -> Expr {
        self.expr(E::Property(
            Box::new(self.name(base)),
            field.into(),
            false,
            self.0,
        ))
    }
    fn call(&self, target: Expr, args: Vec<Expr>) -> Expr {
        let args = args.into_iter().map(|value| Arg {
            label: None,
            value,
            start: self.0,
            end: self.1,
        });
        self.expr(E::Call(Box::new(target), args.collect()))
    }
    fn map(&self, entries: Vec<(String, Expr)>) -> Expr {
        self.expr(E::Map(entries, vec![]))
    }
    fn either(&self, test: Expr, yes: Expr, no: Expr) -> Expr {
        self.expr(E::Ternary(Box::new(test), Box::new(yes), Box::new(no)))
    }
    fn holds(&self, map: &str, key: &str) -> Expr {
        self.expr(E::Binary(
            Box::new(self.text(key)),
            "in".into(),
            Box::new(self.name(map)),
        ))
    }
    fn bind(&self, name: &str, ty: Option<String>, value: Expr) -> Stmt {
        self.stmt(S::Bind {
            mode: "let".into(),
            name: name.into(),
            ty,
            value,
        })
    }
    fn give(&self, value: Expr) -> Stmt {
        self.stmt(S::Return(Some(value)))
    }
    fn param(&self, name: &str, ty: &str) -> Param {
        component_param(name, ty, self.0, self.1)
    }
    fn function(&self, name: String, params: Vec<Param>, result: &str, body: Vec<Stmt>) -> Stmt {
        self.stmt(S::Fn(Function {
            builder: None,
            generic: None,
            name,
            export: true,
            params,
            result: Some(result.into()),
            body,
        }))
    }
    /// `value catch Type => refused`.
    fn typed(&self, value: Expr, refused: Expr) -> Expr {
        self.expr(E::Catch(
            Box::new(value),
            Some("Type".into()),
            Box::new(refused),
        ))
    }
}

/// The keys of each map that a body of an action returns.
fn changes(body: &[Stmt], found: &mut BTreeSet<String>) {
    fn literal(e: &Expr, found: &mut BTreeSet<String>) {
        match &e.kind {
            E::Map(entries, _) => found.extend(entries.iter().map(|(key, _)| key.clone())),
            E::Ternary(_, a, b) => {
                literal(a, found);
                literal(b, found);
            }
            _ => {}
        }
    }
    for s in body {
        match &s.kind {
            S::Return(Some(e)) => literal(e, found),
            S::If(branches, other) => {
                for (_, body) in branches {
                    changes(body, found);
                }
                changes(other, found);
            }
            S::While(_, body) => changes(body, found),
            S::For(l) => changes(&l.body, found),
            S::Try(a, catches, c) => {
                changes(a, found);
                for k in catches {
                    changes(&k.body, found);
                }
                changes(c, found);
            }
            _ => {
                for body in crate::naming::arm_blocks(s) {
                    changes(body, found);
                }
            }
        }
    }
}

/// What the actions of a component read of its fields, as the properties that
/// lead there: `[]` is all of it.
type Reads<'a> = BTreeMap<&'a str, BTreeSet<Vec<&'a str>>>;

/// `item.issue.id` as the name and its properties.
fn chain(e: &Expr) -> Option<(&str, Vec<&str>)> {
    match &e.kind {
        E::Name(name) => Some((name, vec![])),
        E::Property(base, property, ..) => {
            let (name, mut path) = chain(base)?;
            path.push(property);
            Some((name, path))
        }
        _ => None,
    }
}

fn reads<'a>(
    fields: &[(&'a syntax::Child, &str)],
    action: &'a syntax::Child,
    found: &mut Reads<'a>,
) {
    let Some(f) = &action.method else { return };
    // Each part of a longer chain is visited too, and does not count.
    let mut uses: BTreeMap<(&str, Vec<&str>), isize> = BTreeMap::new();
    visit(&f.body, &mut |item| {
        let Item::Expr(e) = item else { return };
        let mut count = |e: &'a Expr, by: isize| {
            if let Some(path) = chain(e) {
                *uses.entry(path).or_default() += by;
            }
        };
        match &e.kind {
            E::Name(_) => count(e, 1),
            E::Property(base, ..) => {
                count(e, 1);
                count(base, -1);
            }
            // `item.price()` may read all of it.
            E::Call(target, _) => {
                if let E::Property(base, ..) = &target.kind {
                    count(target, -1);
                    count(base, 1);
                }
            }
            _ => {}
        }
    });
    let whole = uses.iter().any(|((name, _), n)| *name == "this" && *n > 0);
    for (field, _) in fields {
        let name = field.name.as_str();
        if f.params.iter().any(|p| p.name == name) {
            continue;
        }
        if whole {
            found.entry(name).or_default().insert(vec![]);
        }
        for ((_, path), _) in uses.iter().filter(|((n, _), by)| *n == name && **by > 0) {
            found.entry(name).or_default().insert(path.clone());
        }
    }
}

/// An action that returns nothing changes nothing.
pub(super) fn finish(body: &mut Vec<Stmt>, at: (usize, usize)) {
    let at = At(at.0, at.1);
    match body.last().map(|s| &s.kind) {
        Some(S::Return(Some(_))) => {}
        Some(S::Return(None)) => {
            body.pop();
            body.push(at.give(at.map(vec![])));
        }
        _ => body.push(at.give(at.map(vec![]))),
    }
}

/// `return` alone inside an action, which is an action that changes nothing.
pub(super) fn early(body: &mut [Stmt]) {
    for s in body {
        match &mut s.kind {
            S::Return(value @ None) => {
                let at = At(s.start, s.end);
                *value = Some(at.map(vec![]));
            }
            S::If(branches, other) => {
                branches.iter_mut().for_each(|(_, body)| early(body));
                early(other);
            }
            S::While(_, body) => early(body),
            S::For(l) => early(&mut l.body),
            S::Try(a, catches, c) => {
                early(a);
                catches.iter_mut().for_each(|k| early(&mut k.body));
                early(c);
            }
            S::Expr(e)
            | S::Echo(e)
            | S::Return(Some(e))
            | S::Bind { value: e, .. }
            | S::Assign { value: e, .. } => early_arms(e),
            _ => {}
        }
    }
}

// The same in the arms of a `match`, which hold statements of the action.
fn early_arms(e: &mut Expr) {
    match &mut e.kind {
        E::Match(_, cases, fallback) => {
            cases.iter_mut().for_each(|(_, value)| early_arms(value));
            fallback.iter_mut().for_each(|(_, value)| early_arms(value));
        }
        E::Block(stmts) => early(stmts),
        _ => {}
    }
}

/// The functions beside those of `lower_component`. `result` is the view
/// library's `Html`, and `body` is what draws the component from `this`.
pub(super) fn lower(
    name: &str,
    children: &[syntax::Child],
    actions: &[&syntax::Child],
    plan: Plan,
    result: &str,
    body: Vec<Stmt>,
    span: (usize, usize),
) -> Vec<Stmt> {
    let at = At(span.0, span.1);
    let own = |part: &str| format!("{name}.{part}");
    // `@` lets this call one of the library's own functions from a package.
    let library = format!("@{}", plan.library);
    let hook = |name: &str, args: Vec<Expr>| at.call(at.get(&library, name), args);
    let live = || at.name(LIVE);
    let fields: Vec<(&syntax::Child, &str)> = children
        .iter()
        .filter_map(|c| c.property.as_ref().map(|(_, ty)| (c, ty.as_str())))
        .collect();
    let mut declared = vec![];

    // Counter.view(this, #live?): without the last it is a picture for a test.
    let mut known = at.param(LIVE, &format!("{}.Live", plan.library));
    known.optional = true;
    declared.push(at.function(
        own("view"),
        vec![at.param("this", name), known],
        result,
        body,
    ));

    // Counter.@merge(this, #patch): the state with what a patch names.
    let merged = fields.iter().map(|(field, _)| {
        let field = &field.name;
        let (new, old) = (at.get(PATCH, field), at.get("this", field));
        (field.clone(), at.either(at.holds(PATCH, field), new, old))
    });
    let merged = at.map(merged.collect());
    let patch = own("Patch");
    declared.push(at.function(
        own("@merge"),
        vec![at.param("this", name), at.param(PATCH, &patch)],
        name,
        vec![at.give(merged)],
    ));

    // Counter.@keep(#patch): each changed field as JSON.
    let mut changed = plan.bound.clone();
    for action in actions {
        changes(
            action.method.as_ref().map_or(&[], |f| &f.body),
            &mut changed,
        );
    }
    let mut kept = vec![];
    let mut entries = vec![];
    for (index, (field, _)) in fields.iter().enumerate() {
        let (name, at) = (&field.name, At(field.start, field.end));
        let local = format!("#f{index}");
        kept.push(at.bind(&local, None, at.get(PATCH, name)));
        let kind = Markup::Keep(name.clone(), changed.contains(name));
        let json = E::Markup(kind, plan.library.clone(), Box::new(at.name(&local)));
        let json = at.either(at.holds(PATCH, name), at.expr(json), at.text(""));
        entries.push((name.clone(), json));
    }
    kept.push(at.give(at.map(entries)));
    declared.push(at.function(own("@keep"), vec![at.param(PATCH, &patch)], "map", kept));

    // Counter.@set(this, input): the fields that controls outside a form bind,
    // read by type. One that was not sent keeps its value.
    let bound: Vec<_> = fields
        .iter()
        .filter(|(field, _)| plan.bound.contains(&field.name))
        .collect();
    let set = if bound.is_empty() {
        vec![at.give(at.map(vec![]))]
    } else {
        let record = own("@bound");
        let members = bound
            .iter()
            .map(|(field, ty)| (field.name.clone(), (*ty).to_owned()))
            .collect();
        declared.push(at.stmt(S::Type(interface(record.clone(), members, vec![]))));
        let sent = bound.iter().map(|(field, _)| {
            let field = &field.name;
            let (new, old) = (at.get("input", field), at.get("this", field));
            (field.clone(), at.either(at.holds("input", field), new, old))
        });
        let sent = at.map(sent.collect());
        let read = E::Markup(Markup::Input, record.clone(), Box::new(sent));
        let errors = invalid_input(at.get("err", "errors"), span.0, span.1);
        let args = bound
            .iter()
            .map(|(field, _)| (field.name.clone(), at.get("args", &field.name)));
        vec![
            at.bind("#sent", None, at.expr(read)),
            at.bind("args", Some(record), at.typed(at.name("#sent"), errors)),
            at.give(at.map(args.collect())),
        ]
    };
    declared.push(at.function(
        own("@set"),
        vec![at.param("this", name), at.param("input", "map")],
        &patch,
        set,
    ));

    // Counter.@call:remove(id?): the text that the browser sends back.
    for (action, inputs) in &plan.calls {
        let declared_action = actions.iter().find(|a| a.name == *action);
        let params = declared_action.and_then(|a| a.method.as_ref());
        let params: Vec<Param> = params
            .into_iter()
            .flat_map(|f| &f.params)
            .filter(|p| inputs.contains(&p.name))
            .map(|p| Param {
                optional: true,
                default: None,
                group: None,
                ..p.clone()
            })
            .collect();
        let given = params.iter().map(|p| (p.name.clone(), at.name(&p.name)));
        let given = at.map(given.collect());
        let text = at.give(hook("called", vec![at.text(action), given]));
        declared.push(at.function(
            own(&format!("@call:{action}")),
            params,
            "string",
            vec![text],
        ));
    }

    // Counter.@press(this, #live): one press, which the page has offered.
    let run = |part: &str, args| at.call(at.name(&own(part)), args);
    let mut press = vec![
        at.bind(
            "#set",
            Some(patch.clone()),
            run("@set", vec![at.name("this"), hook("fields", vec![live()])]),
        ),
        at.bind(
            "#now",
            None,
            run("@merge", vec![at.name("this"), at.name("#set")]),
        ),
    ];
    let next = run(
        "@apply",
        vec![
            at.name("#now"),
            hook("action", vec![live()]),
            hook("inputs", vec![live()]),
            hook("runs", vec![live()]),
        ],
    );
    press.push(at.bind(PATCH, Some(patch.clone()), next));
    let kept = |of: &str| run("@keep", vec![at.name(of)]);
    let done = hook("done", vec![live(), kept("#set"), kept(PATCH)]);
    press.push(at.stmt(S::Expr(done)));
    let refused = |kind: &str| Catch {
        kind: Some(kind.into()),
        kind_at: span,
        name: "err".into(),
        filter: None,
        body: vec![at.stmt(S::Expr(hook("refused", vec![live(), at.name("err")])))],
    };
    let press = S::Try(
        press,
        vec![refused("Validation"), refused("Forbidden")],
        vec![],
    );
    declared.push(at.function(
        own("@press"),
        vec![
            at.param("this", name),
            at.param(LIVE, &format!("{}.Live", plan.library)),
        ],
        "null",
        vec![at.stmt(press), at.give(at.expr(E::Null))],
    ));

    // Counter.@mount(this): what stands in the page.
    let shape: String = fields
        .iter()
        .map(|(field, ty)| format!("{}:{ty};", field.name))
        .collect();
    let version = &crate::modules::digest(&format!("{};{name};{shape}", plan.place))[..12];
    // A press on what the page showed must not reach another record that has
    // taken its place, so what the actions read of it is signed.
    let mut read = Reads::new();
    for action in actions {
        reads(&fields, action, &mut read);
    }
    let mut passed = vec![];
    for (field, paths) in &read {
        for path in paths {
            // Another action reads more of it.
            if (0..path.len()).any(|end| paths.contains(&path[..end])) {
                continue;
            }
            let kind = Markup::Passed(path.join("."));
            let value = E::Markup(kind, plan.library.clone(), Box::new(at.get("this", field)));
            let key = [&[*field], &path[..]].concat().join(".");
            passed.push((key, at.expr(value)));
        }
    }
    // What names its records keeps it the same one wherever it is drawn.
    let named = fields.iter().map(|(field, _)| {
        let value = Box::new(at.get("this", &field.name));
        at.expr(E::Markup(
            Markup::Names(field.name.clone()),
            plan.library.clone(),
            value,
        ))
    });
    let records = named.collect();

    // Counter.@heard(): the one that `on:done.Counter.add` means.
    declared.push(at.function(
        own("@heard"),
        vec![],
        "string",
        vec![at.give(at.text(&format!("{name} {version}")))],
    ));
    // `Counter(later: "Loading")`: whether it is drawn now, and what stands there.
    let due = hook("due", vec![at.text(name), at.text(version)]);
    declared.push(at.function(own("@due"), vec![], "bool", vec![at.give(due)]));
    for (part, call, given, ty) in [
        ("@wait", "waiting", "words", "string"),
        ("@shown", "arrived", "content", result),
    ] {
        let body = vec![at.give(hook(call, vec![at.name(given)]))];
        declared.push(at.function(own(part), vec![at.param(given, ty)], result, body));
    }

    let kept = hook("kept", vec![live()]);
    let begin = at.bind(
        LIVE,
        None,
        hook(
            "begin",
            vec![
                at.text(name),
                at.text(version),
                at.map(passed),
                at.expr(E::List(records)),
            ],
        ),
    );
    let drawn = vec![
        at.bind(
            PATCH,
            Some(patch),
            at.typed(kept, hook("stale", vec![live()])),
        ),
        at.bind(
            "#state",
            None,
            run("@merge", vec![at.name("this"), at.name(PATCH)]),
        ),
        at.bind("#drawn", None, run("view", vec![at.name("#state"), live()])),
        at.stmt(S::If(
            vec![(
                hook("wanted", vec![live()]),
                vec![at.stmt(S::Expr(run("@press", vec![at.name("#state"), live()])))],
            )],
            vec![],
        )),
        at.give(hook("finish", vec![live(), at.name("#drawn")])),
    ];
    // A page may catch what fails in here and go on. What it draws next does
    // not stand inside this one.
    let ended = vec![at.stmt(S::Expr(hook("ended", vec![live()])))];
    let mount = vec![begin, at.stmt(S::Try(drawn, vec![], ended))];
    declared.push(at.function(own("@mount"), vec![at.param("this", name)], result, mount));

    // Counter(count: int = 0). A parameter takes only a literal as its default,
    // so a field such as `tags: list<string> = []` is filled in here.
    let built = |field: &syntax::Child| {
        let default = field.args.first().map(|default| default.value.clone());
        default.filter(|value| matches!(value.kind, E::List(_) | E::Map(..)))
    };
    let params = fields.iter().map(|(field, ty)| {
        let filled = built(field).is_some();
        Param {
            name: field.name.clone(),
            ty: match filled && !ty.ends_with('?') {
                true => format!("{ty}?"),
                false => (*ty).to_owned(),
            },
            optional: filled,
            default: field
                .args
                .first()
                .filter(|_| !filled)
                .map(|default| default.value.clone()),
            group: None,
            written: false,
            start: field.start,
            end: field.end,
        }
    });
    let given = fields.iter().map(|(field, _)| {
        let value = at.name(&field.name);
        let value = match built(field) {
            Some(default) => {
                let (left, none) = (Box::new(value.clone()), Box::new(at.expr(E::Null)));
                let absent = at.expr(E::Binary(left, "==".into(), none));
                at.either(absent, default, value)
            }
            None => value,
        };
        (field.name.clone(), value)
    });
    let state = at.bind("#state", Some(name.into()), at.map(given.collect()));
    declared.push(at.function(
        name.into(),
        params.collect(),
        result,
        vec![state, at.give(run("@mount", vec![at.name("#state")]))],
    ));
    declared
}

/// `Counter.@patch:add`: what the action changes, checked.
pub(super) fn patched(
    name: &str,
    action: &syntax::Child,
    inner: Expr,
    span: (usize, usize),
) -> Stmt {
    let at = At(span.0, span.1);
    let mut params = vec![at.param("this", name)];
    params.extend(action.method.iter().flat_map(|f| f.params.clone()));
    let refused = invalid_input(at.expr(E::List(vec![])), span.0, span.1);
    let patch = format!("{name}.Patch");
    let checked = at.bind(PATCH, Some(patch.clone()), at.typed(inner, refused));
    at.function(
        format!("{name}.@patch:{}", action.name),
        params,
        &patch,
        vec![checked, at.give(at.name(PATCH))],
    )
}

/// `Counter.apply(this, action, input)` over `Counter.@apply`, which a press
/// calls. The action `draw` belongs to every component.
pub(super) fn apply(
    name: &str,
    arms: Vec<(Expr, Vec<Stmt>)>,
    draws: bool,
    span: (usize, usize),
) -> Vec<Stmt> {
    let at = At(span.0, span.1);
    let mut branches = arms;
    let none = branches.is_empty();
    // A press without a name draws again as well.
    let mut known = vec![at.text("")];
    known.extend((!draws).then(|| at.text(DRAW)));
    let known = Box::new(at.expr(E::List(known)));
    let same = E::Binary(Box::new(at.name("action")), "in".into(), known);
    branches.insert(0, (at.expr(same), vec![at.give(at.map(vec![]))]));
    let refused = invalid_input(at.expr(E::List(vec![])), span.0, span.1);
    let inner = at.function(
        format!("{name}.@apply"),
        vec![
            at.param("this", name),
            at.param("action", "string"),
            at.param("input", "map"),
            at.param("#run", "bool"),
        ],
        &format!("{name}.Patch"),
        vec![at.stmt(S::If(branches, vec![])), at.stmt(S::Expr(refused))],
    );
    if none {
        return vec![inner];
    }
    let run = at.call(
        at.name(&format!("{name}.@apply")),
        vec![
            at.name("this"),
            at.name("action"),
            at.name("input"),
            at.expr(E::Bool(true)),
        ],
    );
    let merged = at.call(
        at.name(&format!("{name}.@merge")),
        vec![at.name("this"), run],
    );
    let outer = at.function(
        format!("{name}.apply"),
        vec![
            at.param("this", name),
            at.param("action", &format!("{name}.Action")),
            at.param("input", "map"),
        ],
        name,
        vec![at.give(merged)],
    );
    vec![inner, outer]
}

/// A record type of a component.
pub(super) fn interface(
    name: String,
    members: Vec<(String, String)>,
    optional: Vec<String>,
) -> Refinement {
    Refinement {
        structural: false,
        sealed: false,
        export: false,
        optional,
        members,
        name,
        base: "interface".into(),
        requires: vec![],
        params: vec![],
        contract: vec![],
        pattern: None,
        min: None,
        max: None,
        written: [None, None],
        one_of: false,
        fold: 0,
        with: vec![],
        choices: vec![],
        spans: vec![],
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
    }
}
