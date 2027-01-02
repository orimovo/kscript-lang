//! An expression that a person asks about while a program is paused. It is
//! compiled where the program stands, with the types its names have there,
//! and is refused when it could change anything or show something hidden.
use super::*;
use crate::naming::{self, Item};

/// The longest text one question may have.
pub(crate) const TEXT: usize = 1024;
pub(crate) const EFFECT: &str = "KS_DEBUG_EFFECT";
pub(crate) const HIDDEN: &str = "KS_DEBUG_HIDDEN";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Wants {
    Value,
    /// A condition: a bool.
    Truth,
    /// Each of them, in one list.
    All,
}

/// What an optional type is taken for.
#[derive(Clone, Copy)]
pub(crate) enum Nulls<'q> {
    Declared,
    Ruled,
    /// The values of the frame. One that is there is not null.
    Seen(&'q [Val]),
}

pub(super) struct Question<'q> {
    body: usize,
    pc: usize,
    asked: &'q [Expr],
    wants: Wants,
    nulls: Nulls<'q>,
    /// A person typed it, so it may call function values and the functions
    /// written inside the paused one. A watch or a hover runs by itself.
    typed: bool,
    answer: Option<Found>,
}

/// Where the answer starts, its first body, its slots and what it calls.
type Found = (usize, usize, Vec<usize>, Vec<usize>);

impl Context<'_> {
    /// The constants a file declares, by name.
    pub(super) fn constants_of(&self, module: usize) -> Vec<(String, Val)> {
        let own = self.local_constants[module].iter();
        let shared = self.constants[module].iter().map(|(name, i)| (name, *i));
        let mut all: Vec<_> = own
            .filter_map(|(name, i)| Some((name, (*i)?)))
            .chain(shared)
            .map(|(name, i)| (name.to_string(), self.constant_values[i].value.clone()))
            .collect();
        maps::arrange(&mut all, &mut |a, b| a.0.cmp(&b.0));
        all.dedup_by(|a, b| a.0 == b.0);
        all
    }
}

/// A program with one more body, which works out the expression.
pub(crate) struct Answer {
    pub program: Program,
    pub entry: usize,
    /// The first body that is the expression's own.
    pub first: usize,
    /// The program's functions that it may run, in order. Reading is all that
    /// they do, in every function they call too.
    pub called: Vec<usize>,
    /// The slot of the paused frame behind each slot of `entry`.
    pub slots: Vec<usize>,
}

fn effect(at: Span, message: &str) -> Value {
    err(EFFECT, at, message)
}

const CHANGE: &str = "Values cannot be changed while paused.";

/// Compiles `texts` where `body` of file `module` stands at `pc`. A mistake
/// has places in the text it is in.
pub(crate) fn ask(
    modules: &mut [Module],
    module: usize,
    (body, pc): (usize, usize),
    texts: &[&str],
    wants: Wants,
    nulls: Nulls<'_>,
    typed: bool,
) -> Result<Answer> {
    // The checker reads the source around an expression, so it is part of it.
    let length = modules[module].source.len();
    let mut starts = vec![];
    let result = parse(&mut modules[module].source, texts, &mut starts).and_then(|asked| {
        let mut debugging = Debugging {
            question: Some(Question {
                body,
                pc,
                asked: &asked,
                wants,
                nulls,
                typed,
                answer: None,
            }),
            ..Default::default()
        };
        let compiled = compile_debug(modules, &mut debugging)?;
        let answer = debugging.question.and_then(|q| q.answer);
        let (entry, first, slots, called) = answer.ok_or_else(|| err("KS_COMPILE", (0, 0), ""))?;
        Ok(Answer {
            program: compiled.program,
            entry,
            first,
            called,
            slots,
        })
    });
    modules[module].source.truncate(length);
    result.map_err(|mut error| {
        for key in ["start", "end"] {
            if let Some(at) = error[key].as_u64() {
                let start = starts.iter().rfind(|start| **start as u64 <= at);
                error[key] = json!(at - start.map_or(at, |start| *start as u64));
            }
        }
        if let Some(fields) = error.as_object_mut() {
            fields.remove("file");
        }
        if error["code"] == "KS_HIDDEN" {
            error["code"] = json!(HIDDEN);
        }
        error
    })
}

fn parse(source: &mut String, texts: &[&str], starts: &mut Vec<usize>) -> Result<Vec<Expr>> {
    texts
        .iter()
        .map(|text| {
            source.push('\n');
            let start = source.len();
            starts.push(start);
            if text.len() > TEXT {
                return Err(err("KS_LIMIT", (start, start), "At most 1,024 bytes"));
            }
            source.push_str(text);
            let e = crate::syntax::fragment(source, start).map_err(|error| {
                // A statement is no mistake in the text, but it would act.
                match crate::syntax::parse_source(text, false).as_deref() {
                    Ok([Stmt { kind, .. }, ..]) if !matches!(kind, S::Expr(_)) => {
                        effect((start, source.len()), CHANGE)
                    }
                    _ => error,
                }
            })?;
            let mut refused = None;
            naming::expr(&e, &mut |item| {
                let Item::Expr(e) = item else { return };
                let message = match &e.kind {
                    E::Method(_, name, args, _)
                        if name == "pop" || crate::values::updates(name, args.len()) =>
                    {
                        CHANGE
                    }
                    E::Throw(_) => "Nothing is thrown while paused.",
                    E::Parallel(_) => "Nothing runs in parallel while paused.",
                    _ => return,
                };
                refused.get_or_insert_with(|| effect(span(e), message));
            });
            refused.map_or(Ok(e), Err)
        })
        .collect()
}

impl Question<'_> {
    pub(super) fn compile(&mut self, cx: &mut Context<'_>, bodies: &[DebugInfo]) -> Result<()> {
        let first = cx.functions.len() + 1 + cx.deferred.len();
        let info = match self.body.checked_sub(bodies.len()) {
            None => &bodies[self.body],
            Some(later) => cx
                .deferred
                .get(later)
                .and_then(|deferred| deferred.debug.as_ref())
                .ok_or_else(|| err("KS_COMPILE", (0, 0), text!("Unknown function")))?,
        };
        let module = info.module;
        // Where the program stands in its source.
        let at = info
            .statements
            .iter()
            .filter(|(pc, _)| *pc <= self.pc)
            .max_by_key(|(pc, _)| *pc)
            .map_or(usize::MAX, |(_, at)| *at);
        let (mut scope, mut slots, mut functions) = (HashMap::new(), vec![], vec![]);
        // Where each local function was declared, to keep their order.
        let mut inner: Vec<String> = vec![];
        for local in &info.locals {
            if !local.range.contains(&self.pc)
                || scope.contains_key(&local.name)
                || functions.contains(&local.name)
                || local.name.starts_with('#')
            {
                continue;
            }
            if local.kind == "#lambda" {
                match self.typed {
                    true => inner.push(local.name.clone()),
                    false => functions.push(local.name.clone()),
                }
                continue;
            }
            let there = match self.nulls {
                Nulls::Declared => false,
                Nulls::Ruled => true,
                Nulls::Seen(values) => values.get(local.slot).is_some_and(|v| *v != Val::Null),
            };
            let kind = match local.kind.strip_suffix('?') {
                Some(kind) if there => kind.to_owned(),
                _ => local.kind.clone(),
            };
            scope.insert(
                local.name.clone(),
                Binding {
                    listed: None,
                    task: false,
                    written: false,
                    slot: slots.len(),
                    kind,
                    mutable: false,
                    model: None,
                    start_pc: 0,
                },
            );
            slots.push(local.slot);
        }
        for e in self.asked {
            let mut called = None;
            naming::expr(e, &mut |item| {
                if let Item::Expr(e) = item
                    && let E::Name(name) = &e.kind
                    && functions.contains(name)
                {
                    called.get_or_insert_with(|| not_called(span(e), name));
                }
            });
            if let Some(refused) = called {
                return Err(refused);
            }
        }
        let function = self
            .body
            .checked_sub(1)
            .and_then(|i| cx.functions.get(i))
            .map(|(_, f)| *f);
        let mut c = Compiler::blank(cx, module, function);
        c.live = slots.len();
        c.body.slots = slots.len();
        // Below another scope: it is no top-level code.
        c.scopes = vec![scope, HashMap::new()];
        // The functions written inside the paused one, as it declares them.
        if !inner.is_empty() {
            let stmts = function.map_or(&c.cx.modules[module].stmts[..], |f| &f.body[..]);
            let mut found = vec![];
            naming::visit(stmts, &mut |item| {
                if let Item::Stmt(stmt) = item
                    && let S::Lambda(name, f) = &stmt.kind
                    && inner.contains(name)
                {
                    found.push((stmt.start, name, f, stmt.end - stmt.start));
                }
            });
            // Of two with one name, the one declared last before the pause is
            // the paused function's own, not that of a function above it.
            found.retain(|(start, ..)| *start <= at);
            for (_, name, f, size) in found.into_iter().rev() {
                if !c.scopes.iter().any(|scope| scope.contains_key(name)) {
                    c.lambda(name, f, size)?;
                }
            }
        }
        for e in self.asked {
            c.at = span(e);
            match self.wants {
                Wants::Truth => c.condition(e)?,
                _ => drop(c.expr(e)?),
            }
        }
        if self.wants == Wants::All {
            c.emit(Op::List(self.asked.len()));
        }
        c.emit(Op::Halt);
        let entry = c.defer();
        let called = pure(cx, first)?;
        self.answer = Some((entry, first, slots, called));
        Ok(())
    }
}

fn not_called(at: Span, name: &str) -> Value {
    effect(
        at,
        &format!(
            "{name} is a function inside another one. Those are not called while paused. Step into it, or look at its arguments."
        ),
    )
}

/// What an instruction does besides reading: the words for a question that has
/// it, those for a function that is called, and the code.
fn acts(cx: &Context<'_>, op: Op) -> Option<(&'static str, &'static str, &'static str)> {
    acting(op, |name| cx.program.strings[name as usize].to_string())
}

/// The same for a program that runs, whose words `named` gives.
pub(crate) fn acting(
    op: Op,
    named: impl Fn(u32) -> String,
) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match op {
        Op::Echo => ("Statements do not run while paused.", "prints", EFFECT),
        Op::Assert => ("Nothing is asserted while paused.", "asserts", EFFECT),
        #[cfg(feature = "host")]
        Op::Host(_) => (
            "The host is not called while paused.",
            "asks the host, as for a file, the time or the network",
            EFFECT,
        ),
        #[cfg(feature = "parallel-exec")]
        Op::Fork(_) => (
            "Nothing runs in parallel while paused.",
            "does things in parallel",
            EFFECT,
        ),
        Op::Method(name, _) => match named(name).as_str() {
            name if name.starts_with("#slot") => (
                "Kept values are not read while paused.",
                "keeps values between calls",
                EFFECT,
            ),
            "reveal" | "#toJsonShown" => (
                "Hidden values stay hidden while paused.",
                "reveals a hidden value",
                HIDDEN,
            ),
            _ => return None,
        },
        _ => return None,
    })
}

/// The function that an instruction calls, or makes a value of.
fn target(op: Op) -> Option<usize> {
    match op {
        Op::Call(id, _) | Op::Invoke(id, ..) | Op::Closure(id, ..) => Some(id as usize),
        Op::Attach(_, body, _) => Some(body as usize),
        _ => None,
    }
}

fn function_name<'c>(cx: &Context<'c>, id: usize) -> Option<&'c str> {
    let (_, f) = cx.functions.get(id.checked_sub(1)?)?;
    f.name.rsplit('.').next()
}

/// Refuses what the bodies from `first` on could do besides reading, and
/// answers with the program's functions that they reach. A function value of
/// the paused program is in no instruction. The VM refuses those.
fn pure(cx: &Context<'_>, first: usize) -> Result<Vec<usize>> {
    let named = cx.functions.len() + 1;
    let ops = |id: usize| match id.checked_sub(named) {
        None => &cx.program.bodies[id].ops,
        Some(later) => &cx.deferred[later].body.ops,
    };
    let mut known = vec![];
    for deferred in &cx.deferred[first - named..] {
        for (&op, &at) in deferred.body.ops.iter().zip(&deferred.spans) {
            if let Some((message, _, code)) = acts(cx, op) {
                return Err(err(code, at, message));
            }
            // What one is thrown for is not known in a question.
            if matches!(op, Op::Raise) {
                return Err(effect(at, "Nothing is thrown while paused."));
            }
            let asked = target(op).filter(|&id| id < first);
            let mut next: Vec<usize> = asked.into_iter().collect();
            while let Some(id) = next.pop() {
                if known.contains(&id) {
                    continue;
                }
                known.push(id);
                for &op in ops(id) {
                    if let Some((_, does, code)) = acts(cx, op) {
                        let name = |id| function_name(cx, id);
                        let what = match (asked.and_then(name), name(id)) {
                            (Some(outer), Some(inner)) if asked != Some(id) => {
                                format!("{outer} calls {inner}, which {does}")
                            }
                            (Some(outer), _) => format!("{outer} {does}"),
                            _ => format!("This {does}"),
                        };
                        let message = format!(
                            "{what}. Only functions that just read are called while paused."
                        );
                        return Err(err(code, at, &message));
                    }
                    next.extend(target(op).filter(|id| !known.contains(id)));
                }
            }
        }
    }
    maps::sort(&mut known);
    Ok(known)
}
