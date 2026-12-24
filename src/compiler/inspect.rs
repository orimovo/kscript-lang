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
    answer: Option<(usize, usize, Vec<usize>)>,
}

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
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.dedup_by(|a, b| a.0 == b.0);
        all
    }
}

/// A program with one more body, which works out the expression.
pub(crate) struct Answer {
    pub program: Program,
    pub entry: usize,
    /// The first body that is the expression's own. All before are the
    /// program's functions, and none of them may run.
    pub first: usize,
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
                answer: None,
            }),
            ..Default::default()
        };
        let compiled = compile_debug(modules, &mut debugging)?;
        let answer = debugging.question.and_then(|q| q.answer);
        let (entry, first, slots) = answer.ok_or_else(|| err("KS_COMPILE", (0, 0), ""))?;
        Ok(Answer {
            program: compiled.program,
            entry,
            first,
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
                .ok_or_else(|| err("KS_COMPILE", (0, 0), "Unknown function"))?,
        };
        let module = info.module;
        let (mut scope, mut slots, mut functions) = (HashMap::new(), vec![], vec![]);
        for local in &info.locals {
            if !local.range.contains(&self.pc)
                || scope.contains_key(&local.name)
                || functions.contains(&local.name)
                || local.name.starts_with('#')
            {
                continue;
            }
            if local.kind == "#lambda" {
                functions.push(local.name.clone());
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
        self.answer = Some((entry, first, slots));
        pure(cx, first)
    }
}

fn not_called(at: Span, name: &str) -> Value {
    effect(
        at,
        &format!(
            "Functions are not called while paused. Step into {name}, or look at its arguments."
        ),
    )
}

/// Refuses what the bodies from `first` on could do besides reading.
fn pure(cx: &Context<'_>, first: usize) -> Result<()> {
    let own = &cx.deferred[first - 1 - cx.functions.len()..];
    for (op, at) in own.iter().flat_map(|d| d.body.ops.iter().zip(&d.spans)) {
        match *op {
            Op::Call(id, _) | Op::Invoke(id, _, _) if id < first => {
                let name = id.checked_sub(1).and_then(|i| cx.functions.get(i));
                let name = name.map_or("it", |(_, f)| f.name.rsplit('.').next().unwrap_or("it"));
                return Err(not_called(*at, name));
            }
            Op::Echo | Op::Raise | Op::Assert => {
                return Err(effect(*at, "Statements do not run while paused."));
            }
            #[cfg(feature = "host")]
            Op::Host(_) => return Err(effect(*at, "The host is not called while paused.")),
            #[cfg(feature = "parallel-exec")]
            Op::Fork(_) => return Err(effect(*at, "Nothing runs in parallel while paused.")),
            Op::Method(name, _) => match &*cx.program.strings[name] {
                name if name.starts_with("#slot") => {
                    return Err(effect(*at, "Kept values are not read while paused."));
                }
                "reveal" | "#toJsonShown" => {
                    return Err(err(HIDDEN, *at, "Hidden values stay hidden while paused."));
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(())
}
