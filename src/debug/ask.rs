//! Works out what a person asks about a paused program: a watch, a hover, a
//! condition or a part of a log line. All of them read and none of them acts.
use super::Code;
use crate::json::json;
use crate::{
    codes,
    compiler::inspect::{self, Answer, EFFECT, HIDDEN, Nulls, Wants},
    modules::Module,
    runtime,
    syntax::{self, E, Expr},
    values::Val,
    vm::{Moment, Op},
};
use serde_json::Value;
use std::{
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

/// How many instructions one answer may take, for how long and with how much
/// memory. One instruction can work on a megabyte, so a count alone is no end.
const STEPS: usize = 100_000;
const TIME: Duration = Duration::from_secs(1);
const MEMORY: isize = 32 << 20;
/// What a single instruction may take before the next look.
const SPARE: isize = 8 << 20;
/// Compiled questions that are kept. Each holds a program.
const KEPT: usize = 32;

/// Where a frame stands, and the values it sees.
#[derive(Clone, Copy)]
pub(super) struct Place<'a> {
    pub body: usize,
    pub pc: usize,
    pub values: &'a [Val],
}

/// The place, the names that hold null, whether a bool is wanted and the text.
type Key = (usize, usize, Vec<usize>, u8, String);

pub(super) struct Asker {
    pub modules: Vec<Module>,
    known: HashMap<Key, Rc<Result<Answer, Value>>>,
}

pub(super) fn mistake(code: &str, message: &str) -> Value {
    json!({"code":code,"message":message})
}

/// A failure without words of its own has those of `kscript explain`.
pub(super) fn known(code: &str) -> Value {
    mistake(code, codes::lookup(code).map_or("", |entry| entry.title))
}

/// One line for a person: the code and what is wrong.
pub(super) fn said(mistake: &Value) -> String {
    let code = mistake["code"].as_str().unwrap_or_default();
    let text = mistake["message"].as_str().unwrap_or_default();
    format!("{code}  {text}").trim().into()
}

/// Whether a text only names a value, such as `a.b[0]`. Hovering over
/// anything else asks nothing.
pub(super) fn names(text: &str) -> bool {
    fn path(e: &Expr) -> bool {
        match &e.kind {
            E::Name(_) => true,
            E::Property(of, ..) => path(of),
            E::Index(of, key) => {
                path(of) && (matches!(key.kind, E::Int(_) | E::Str(_)) || path(key))
            }
            _ => false,
        }
    }
    text.len() <= inspect::TEXT && syntax::fragment(text, 0).is_ok_and(|e| path(&e))
}

impl Asker {
    pub fn new(modules: Vec<Module>) -> Self {
        Self {
            modules,
            known: HashMap::new(),
        }
    }

    /// Whether a question can be asked at this place at all.
    pub fn check(
        &mut self,
        code: &Code,
        (body, pc): (usize, usize),
        texts: &[&str],
        wants: Wants,
    ) -> Result<(), Value> {
        let module = code.bodies[body].module;
        let mut ask = |nulls| {
            inspect::ask(
                &mut self.modules,
                module,
                (body, pc),
                texts,
                wants,
                nulls,
                false,
            )
            .map(drop)
        };
        // An optional value may well be there once the program gets there.
        ask(Nulls::Declared).or_else(|_| ask(Nulls::Ruled))
    }

    pub fn ask(
        &mut self,
        code: &Code,
        at: Place<'_>,
        texts: &[&str],
        wants: Wants,
        typed: bool,
    ) -> Result<Val, Value> {
        let info = &code.bodies[at.body];
        let nulls = info
            .locals
            .iter()
            .filter(|local| local.range.contains(&at.pc))
            .map(|local| local.slot)
            .filter(|slot| at.values.get(*slot) == Some(&Val::Null))
            .collect();
        let asked = (wants as u8) | (u8::from(typed) << 4);
        let key = (at.body, at.pc, nulls, asked, texts.join("\0"));
        if self.known.len() >= KEPT && !self.known.contains_key(&key) {
            self.known.clear();
        }
        let modules = &mut self.modules;
        let answer = Rc::clone(self.known.entry(key).or_insert_with(|| {
            Rc::new(inspect::ask(
                modules,
                info.module,
                (at.body, at.pc),
                texts,
                wants,
                Nulls::Seen(at.values),
                typed,
            ))
        }));
        answer
            .as_ref()
            .as_ref()
            .map_err(Value::clone)
            .and_then(|answer| runtime::beside(|| run(answer, at.values, typed)))
    }
}

fn run(answer: &Answer, values: &[Val], typed: bool) -> Result<Val, Value> {
    let mut locals: Vec<Val> = answer
        .slots
        .iter()
        .map(|slot| values.get(*slot).cloned().unwrap_or(Val::Null))
        .collect();
    locals.resize(answer.program.bodies[answer.entry].slots, Val::Null);
    let mut steps = 0;
    let (mut refused, mut thrown) = (None, None);
    let start = Instant::now();
    // It has its own memory. Taking the program's would end the program.
    crate::meter::adopt(-MEMORY - SPARE);
    let before = crate::meter::unspent();
    let result = answer
        .program
        .evaluate(answer.entry, locals, typed, &mut |live| {
            let op = match live.moment {
                Moment::Step(op) => op,
                Moment::Thrown(value, guards) => {
                    thrown = guards.is_empty().then(|| uncaught(value));
                    return true;
                }
                Moment::Failed(_) => return true,
            };
            steps += 1;
            let body = live.frame.body;
            // A function value of the program is in no instruction of the
            // question. When a person asks, each thing it does is looked at.
            let unread = body < answer.first && answer.called.binary_search(&body).is_err();
            let acts = typed
                .then(|| inspect::acting(op, |name| answer.program.word(name)))
                .flatten();
            refused = if unread && !typed {
                Some(called())
            } else if unread && matches!(op, Op::Raise) {
                // As for a `throw` that the question itself has.
                Some(mistake(EFFECT, "Nothing is thrown while paused."))
            } else if let Some((_, does, code)) = acts.filter(|_| unread) {
                let message = format!("A function that {does} is not called while paused.");
                Some(mistake(code, &message))
            } else if steps > STEPS || steps % 64 == 0 && start.elapsed() > TIME {
                Some(known("KS_STEP_LIMIT"))
            } else if before - crate::meter::unspent() > MEMORY {
                Some(known("KS_MEMORY"))
            } else if tests(op) && live.stack.last().is_some_and(Val::holds_hidden) {
                Some(known(HIDDEN))
            } else {
                return true;
            };
            false
        });
    crate::meter::adopt(MEMORY + SPARE);
    match (refused, result) {
        (Some(refused), _) => Err(refused),
        (_, Ok(Some(value))) => Ok(value),
        (_, Ok(None)) => Ok(Val::Null),
        (_, Err(code)) if code == "KS_HIDDEN" => Err(known(HIDDEN)),
        // The VM runs no function value of another execution, and the paused
        // program is one.
        (_, Err(code)) if matches!(&*code, "KS_CALL" | "KS_BLOCK_METHOD") => Err(called()),
        (_, Err(code)) => Err(thrown.unwrap_or_else(|| known(&code))),
    }
}

/// What a function threw. No text holds a hidden value.
fn uncaught(value: &Val) -> Value {
    let field = |name: &str| match value {
        Val::Map(fields) => fields.get(name).map(Val::text),
        _ => None,
    };
    let text = format!(
        "{}: {}",
        field("type").unwrap_or_default(),
        field("message").unwrap_or_default()
    );
    let code = field("code").unwrap_or_else(|| "KS_THROW".into());
    mistake(&code, &text)
}

fn called() -> Value {
    mistake(
        EFFECT,
        "The running program made this function, so it is not called while paused. Look at the values it would get.",
    )
}

/// Whether what comes of this says something about the value it takes.
fn tests(op: Op) -> bool {
    matches!(
        op,
        Op::Cast(_)
            | Op::CastOwn(..)
            | Op::CastChoice(_)
            | Op::Refine(..)
            | Op::Boundary(_)
            | Op::Parse(_)
            | Op::BranchFalse(_)
            | Op::KeepTrue(_)
            | Op::KeepFalse(_)
            | Op::AssertBool
    )
}

/// A message with `{expressions}`: the text around them and what they ask.
pub(super) fn message(text: &str) -> Result<(Vec<&str>, Vec<&str>), Value> {
    let unclosed = || mistake("KS_SYNTAX", "Expected } after the expression");
    let (mut around, mut asked) = (vec![], vec![]);
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let (mut depth, mut quote) = (0, None);
        let mut chars = after.char_indices();
        let end = loop {
            let (at, c) = chars.next().ok_or_else(unclosed)?;
            match (quote, c) {
                (Some(_), '\\') => drop(chars.next()),
                (Some(open), c) if c == open => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '{') => depth += 1,
                (None, '}') if depth == 0 => break at,
                (None, '}') => depth -= 1,
                _ => {}
            }
        };
        around.push(before);
        asked.push(&after[..end]);
        rest = &after[end + 1..];
    }
    around.push(rest);
    Ok((around, asked))
}
