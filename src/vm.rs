// Only compiler-created instructions reach this interpreter. No external bytecode loader.
use crate::runtime::{self, LIMIT, Output, boolean};
use crate::values::Val;
use crate::words::{self, ANYTHING};

// The `--steps` of a command without a host. 0 is none.
#[cfg(not(feature = "host"))]
static ASKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(not(feature = "host"))]
#[allow(dead_code)] // A built program has no such option.
pub(crate) fn limit(steps: &str) -> Option<()> {
    let count = steps
        .parse()
        .ok()
        .filter(|n: &usize| *n > 0 && n.to_string() == steps)?;
    ASKED.store(
        count.min(usize::MAX / 2),
        std::sync::atomic::Ordering::Relaxed,
    );
    Some(())
}

mod cycle;
mod integers;
mod nested;
#[cfg(feature = "parallel-exec")]
pub(crate) mod parallel;
pub(crate) mod periodic;
pub(crate) mod reduction;
mod text;

/// An instruction is 16 bytes, and a built program holds thousands of them for as
/// long as it runs: one with two or more numbers holds them as `u32`, as its image does.
#[derive(Clone, Copy, Debug)]
pub enum Op {
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    String(usize),
    Literal(usize),
    Load(usize),
    Store(usize),
    /// Assign under a local: the stack holds the keys, then the value.
    SetPath(u32, u32),
    /// Drop roots in the frame-relative, half-open interval [start, end).
    Clear(u32, u32),
    Pop,
    Echo,
    List(usize),
    Map(usize),
    Join(usize),
    Index,
    Field(usize, bool),
    LocalField(u32, u32, bool),
    #[cfg(feature = "host")]
    Host(usize),
    Method(u32, u32),
    Unary(usize),
    Binary(usize),
    /// The comparison directly inside an `assert`, which reports both sides.
    Compare(usize),
    AddInt,
    SubInt,
    MulInt,
    RangeEnd(u32, u32, u32),
    Cast(usize),
    CastChoice(usize),
    /// Convert handler parameter text, yielding null when invalid.
    Parse(usize),
    /// Read an optional interface field: an absent key reads as null.
    OptionalField(usize),
    Handle(usize),
    Refine(usize, bool, bool),
    /// Check a typed binding inside an attached `catch`. A value failure is
    /// raised as a catchable `Type` failure; limits stay fatal.
    Boundary(usize),
    Assert,
    AssertBool,
    Advance(u32, u32, u32),
    Jump(usize),
    BranchFalse(usize),
    KeepTrue(usize),
    KeepFalse(usize),
    KeepValue(usize),
    Call(u32, u32),
    Attach(u32, u32, u32),
    Invoke(u32, u32, bool),
    /// Create a function value: body, capture layout and parameter count.
    Closure(u32, u32, u32),
    /// Call the function value below the given number of arguments.
    Apply(usize),
    /// The next call gives these slots of its own back, however it ends, as
    /// pairs of its slot and the caller's.
    Back(usize),
    Group(usize, bool),
    /// Where a failure goes on, and whether that handler takes the mistakes
    /// that only their name catches.
    Guard(usize, bool),
    Unguard,
    Raise,
    /// Refuse an SQL operation in the frame on the stack: see
    /// `compiler/written.rs`.
    NotSql,
    /// Whether the value on top is a struct of the type of this rule.
    IsStruct(usize),
    /// `Binary("+")` of the text a local held and another, into that local.
    Append(usize),
    /// Below so many keys: a struct before and after a write along them. The
    /// second gets back the marks the first had on that path.
    Reproof(u32, u32),
    /// A call where no type is written, of a method that needs a right: the
    /// function and its name. See `compiler/own_methods.rs`.
    Unwritten(u32, u32),
    /// `Cast` of what a picked method gave. A failure says which one ran.
    CastOwn(u32, u32),
    /// Fail with the code in the string table.
    Fail(usize),
    /// `Map` for a struct of the type of this rule, which a call may pick by.
    MapAs(u32, u32),
    /// The type the value on top carries, as a number: 0 for none.
    Mark,
    /// Where the failure came from that this handler took just now.
    Where,
    /// Push the constant kept in this slot and go on at the destination, or
    /// do nothing while there is none: the code that makes it follows.
    Cached(u32, u32),
    /// Keep the value on top as the constant of this slot. It stays there.
    Keep(u32),
    Return,
    Halt,
    /// The first key of a `parallel` block, armed to join its entries.
    #[cfg(feature = "parallel-exec")]
    Fork(usize),
}
const _: () = assert!(size_of::<Op>() <= 16);
#[derive(Clone, Debug)]
pub struct Body {
    pub slots: usize,
    pub ops: Vec<Op>,
    #[cfg(any(feature = "host", feature = "parallel-exec"))]
    pub joins: Vec<Join>,
}
/// Where one `parallel` block's entries lie in its body.
#[cfg(any(feature = "host", feature = "parallel-exec"))]
#[derive(Clone, Debug)]
pub struct Join {
    /// The first entry's key in the string table.
    pub key: usize,
    /// Each entry's instructions, from start to end, excluding its key.
    pub entries: Vec<(usize, usize)>,
    /// The instruction that builds the record.
    pub end: usize,
}
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub bodies: Vec<Body>,
    pub strings: Vec<crate::Constant>,
    pub slots: crate::Layouts,
    pub rules: Vec<crate::refinement::Rule>,
    /// Where its instructions were written: see `words::written`.
    pub places: std::borrow::Cow<'static, str>,
    #[cfg(feature = "host")]
    pub ahead: Ahead,
}
/// What only the host needs of a program beside its instructions: how a helper
/// thread runs an entry of it, if a block has any, and what a service says when
/// it starts, as `system::FILES` and its neighbours.
#[cfg(feature = "host")]
#[derive(Clone, Default)]
pub struct Ahead(pub Option<std::sync::Arc<crate::ahead::Run>>, pub u8);
#[cfg(feature = "host")]
impl std::fmt::Debug for Ahead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ahead")
    }
}
impl Program {
    /// Whether a handler takes mistakes, as each one with a `finally` does.
    pub fn finishes(&self) -> bool {
        let mut ops = self.bodies.iter().flat_map(|body| &body.ops);
        ops.any(|op| matches!(op, Op::Guard(_, true)))
    }
}
#[derive(Debug)]
pub struct Fault {
    pub code: String,
    pub body: usize,
    pub pc: usize,
    /// Each caller's body and the instruction after its call, innermost last.
    pub callers: Vec<(usize, usize)>,
    /// What an exception nothing caught says. The rest is then where it was
    /// thrown, not where a handler passed it on.
    pub message: Option<String>,
    /// What a failure of a form or a document found wrong.
    pub problems: crate::problems::Listed,
}
#[derive(Default)]
pub(crate) struct Frame {
    pub body: usize,
    pub pc: usize,
    pub base: usize,
    /// One past the layout of what this call gives back, or 0 for nothing.
    pub back: usize,
}

/// What a debugger sees of a run, before anything of it changes.
#[cfg(feature = "debug")]
pub(crate) struct Live<'a> {
    pub frame: &'a Frame,
    pub callers: &'a [Frame],
    pub locals: &'a [Val],
    pub stack: &'a [Val],
    pub output: &'a mut Output,
    pub moment: Moment<'a>,
}
#[cfg(feature = "debug")]
pub(crate) enum Moment<'a> {
    /// Before this instruction, the one at `pc`.
    Step(Op),
    /// An exception and the handlers around it, the nearest last: how many
    /// callers each has, the height of its stack and where it starts, and
    /// whether it takes the mistakes that only their name catches. As in
    /// `Failed`, `pc` is the instruction after the one that did it.
    Thrown(&'a Val, &'a [((usize, usize, usize), bool)]),
    /// A failure that nothing can catch.
    Failed(&'a str),
}
// Returning false ends the run there, e.g. after disconnection.
#[cfg(feature = "debug")]
pub(crate) type Observer<'a> = dyn FnMut(Live<'_>) -> bool + 'a;

/// The locals of an observed run. They outlive a failure, so a debugger can
/// still show them.
#[cfg(feature = "debug")]
struct Kept {
    locals: Vec<Val>,
    keep: bool,
}
#[cfg(feature = "debug")]
thread_local! {
    static KEPT: std::cell::RefCell<Vec<Val>> = const { std::cell::RefCell::new(Vec::new()) };
}
#[cfg(feature = "debug")]
impl std::ops::Deref for Kept {
    type Target = Vec<Val>;
    fn deref(&self) -> &Vec<Val> {
        &self.locals
    }
}
#[cfg(feature = "debug")]
impl std::ops::DerefMut for Kept {
    fn deref_mut(&mut self) -> &mut Vec<Val> {
        &mut self.locals
    }
}
#[cfg(feature = "debug")]
impl Drop for Kept {
    fn drop(&mut self) {
        if self.keep {
            KEPT.set(std::mem::take(&mut self.locals));
        }
    }
}

// Cache the last successful plan and a separately declined loop. Repeated
// inner ranges then reuse their proof even when the outer loop has effects.
// Neither bytecode nor any sampled values escape the current execution.
#[derive(Default)]
struct Ranges {
    declined: Option<(usize, usize)>,
    cached: Option<((usize, usize), cycle::Plan)>,
    cycle: cycle::Cycle,
}

impl Ranges {
    fn visit(
        &mut self,
        program: &Program,
        site: (usize, usize),
        range: &[Op],
        locals: &mut [Val],
        remaining: &mut usize,
        scalar_limits: bool,
    ) {
        if self.declined == Some(site) {
            return;
        }
        #[cfg(feature = "host")]
        if crate::system::timed() {
            return;
        }
        if let Some((_, plan)) = self.cached.filter(|(key, _)| *key == site) {
            self.cycle.observe(plan, locals, remaining);
        } else if scalar_limits
            && (reduction::apply(program, range, locals, remaining).is_some()
                || integers::apply(program, range, locals, remaining).is_some()
                || nested::apply(program, range, locals, remaining).is_some())
        {
            // The expression has already advanced the counter to its bound.
        } else if let Some(plan) = periodic::analyze(program, range) {
            self.cached = Some((site, plan));
            self.cycle = Default::default();
            self.cycle.observe(plan, locals, remaining);
        } else if scalar_limits && text::apply(program, range, locals, remaining).is_some() {
            // Only per-index results are reused. The dependent input still
            // advances through every iteration.
        } else {
            self.declined = Some(site);
        }
    }
}

/// Each body that an instruction names. One left out here is a miscompile.
pub(crate) fn named(op: Op, mut found: impl FnMut(usize)) {
    match op {
        Op::Call(id, _) | Op::Invoke(id, _, _) | Op::Closure(id, _, _) => found(id as usize),
        // The first operand is the method's key, which is also its fallback
        // body.
        Op::Attach(key, body, _) => {
            found(key as usize);
            found(body as usize);
        }
        _ => {}
    }
}

/// The copy of a program that its checks run on, as data that every thread can
/// read. Each thread keeps the last one that it built.
struct Parts {
    bodies: Vec<Body>,
    slots: crate::Layouts,
    rules: Vec<crate::refinement::Rule>,
    strings: Vec<crate::Stored>,
}

impl Parts {
    fn program(parts: &std::sync::Arc<Self>) -> std::rc::Rc<Program> {
        use std::{cell::RefCell, rc::Rc, sync::Arc};
        thread_local! {
            static LAST: RefCell<Option<(Arc<Parts>, Rc<Program>)>> = const { RefCell::new(None) };
        }
        LAST.with_borrow_mut(|last| match last {
            Some((held, program)) if Arc::ptr_eq(held, parts) => program.clone(),
            _ => {
                // The image runtime has one type for a constant and a stored one.
                #[allow(clippy::needless_update, clippy::useless_conversion)]
                let program = Rc::new(Program {
                    bodies: parts.bodies.clone(),
                    slots: parts.slots.clone(),
                    rules: parts.rules.clone(),
                    strings: parts.strings.iter().map(|s| s.to_owned().into()).collect(),
                    ..Program::default()
                });
                *last = Some((parts.clone(), program.clone()));
                program
            }
        })
    }
}

/// Where a frame stands, and then each caller of it, the nearest first.
fn places<'a>(here: &'a Frame, frames: &'a [Frame]) -> impl Iterator<Item = (usize, usize)> + 'a {
    // The frame that a helper thread starts in has run nothing.
    let callers = frames.iter().rev();
    std::iter::once(here)
        .chain(callers)
        .map(|f| (f.body, f.pc.saturating_sub(1)))
}

/// The failure `code` that ended a run: where it happened and what whoever
/// started it is told.
fn fault(code: String, here: &Frame, frames: &[Frame]) -> Fault {
    let (message, places) = runtime::uncaught(&code, None);
    let problems = runtime::problems(&code);
    let mut fault = Fault {
        code,
        body: here.body,
        pc: here.pc.saturating_sub(1),
        callers: frames
            .iter()
            .map(|f| (f.body, f.pc.saturating_sub(1)))
            .collect(),
        message,
        problems,
    };
    if let [(body, pc), callers @ ..] = places.as_slice() {
        (fault.body, fault.pc) = (*body, *pc);
        fault.callers = callers.iter().rev().copied().collect();
    }
    #[cfg(feature = "host")]
    {
        let places: Vec<_> = std::iter::once((fault.body, fault.pc))
            .chain(fault.callers.iter().rev().copied())
            .collect();
        let said = fault.message.take();
        fault.message = crate::system::told(&fault.code, said, &places);
    }
    fault
}

// The locals of a line of the shell that ended well.
#[cfg(all(feature = "host", feature = "ide"))]
thread_local! {
    static LEFT: std::cell::RefCell<Option<Vec<Val>>> = const { std::cell::RefCell::new(None) };
}
#[cfg(all(feature = "host", feature = "ide"))]
fn leave(locals: &mut Vec<Val>) {
    LEFT.with_borrow_mut(|left| {
        if let Some(left) = left {
            *left = std::mem::take(locals);
        }
    });
}

/// Whether the instruction at `at` checks what a method has just changed in
/// place. The variable may have given the method its value, so nothing is left
/// to go back to: a failure there ends the program, handler or not.
pub(crate) fn follows_update<S: std::ops::Deref<Target = str>>(
    ops: &[Op],
    at: usize,
    strings: &[S],
) -> bool {
    matches!(at.checked_sub(1).map(|at| ops[at]), Some(Op::Method(k, n))
        if crate::values::updates(&strings[k as usize], n as usize))
}

/// The type that the next instruction checks the value just made against.
pub(crate) fn checked_next<'a, S: std::ops::Deref<Target = str>>(
    next: &[Op],
    strings: &'a [S],
) -> Option<std::borrow::Cow<'a, str>> {
    use std::borrow::Cow;
    match *next.first()? {
        Op::Refine(id, ..) => Some(Cow::Owned(format!("#{id}"))),
        Op::Cast(k) => Some(Cow::Borrowed(&*strings[k])),
        _ => None,
    }
}

/// Where the value just made goes, when the next instructions only check it
/// and store it: a local and the number of keys under it. A failed check ends
/// the program, even inside `try`, and `release_path` proved that the store
/// finds its place, so nothing reads the local in between. `Boundary` is not
/// listed because its failure can be caught.
pub(crate) fn destination(next: &[Op]) -> Option<(usize, usize)> {
    let next = match next {
        [Op::Cast(_) | Op::Refine(..), rest @ ..] => rest,
        _ => next,
    };
    match *next.first()? {
        Op::Store(slot) => Some((slot, 0)),
        Op::SetPath(slot, keys) => Some((slot as usize, (keys & !crate::values::WRITTEN) as usize)),
        _ => None,
    }
}

impl Program {
    #[allow(dead_code)]
    pub fn run(&self) -> Result<String, Fault> {
        self.run_all().map(|(text, _)| text)
    }

    /// What the program printed, and how many bytes were left out before it.
    pub fn run_all(&self) -> Result<(String, usize), Fault> {
        let mut output = Output::new();
        let mut result = self.run_to(
            &mut output,
            #[cfg(feature = "debug")]
            None,
        );
        // Also what it printed before it failed.
        if let Err(code) = output.send()
            && result.is_ok()
        {
            result = Err(Fault {
                code,
                body: 0,
                pc: 0,
                callers: Vec::new(),
                message: None,
                problems: Default::default(),
            });
        }
        result.map(|()| output.end())
    }

    pub(crate) fn run_to(
        &self,
        output: &mut Output,
        #[cfg(feature = "debug")] mut observer: Option<&mut Observer<'_>>,
    ) -> Result<(), Fault> {
        let _memory = crate::memory::enter(false);
        let mut here = Frame::default();
        let mut frames = Vec::new();
        let result =
            words::locals::<ANYTHING>(&self.rules, self.bodies[0].slots).and_then(|locals| {
                self.execute_with(
                    &mut here,
                    locals,
                    output,
                    &mut frames,
                    Vec::with_capacity(32),
                    #[cfg(feature = "parallel-exec")]
                    &mut Default::default(),
                    #[cfg(feature = "debug")]
                    observer.as_deref_mut(),
                )
            });
        #[cfg(feature = "debug")]
        if let Some(visit) = observer {
            let locals = KEPT.take();
            if let Err(code) = &result {
                visit(Live {
                    frame: &here,
                    callers: &frames,
                    locals: &locals,
                    stack: &[],
                    output,
                    moment: Moment::Failed(code),
                });
            }
        }
        let result = result.and_then(runtime::exit).map_err(crate::memory::cause);
        // Also when it ends well: a caught exception does not outlive its run.
        match result {
            Ok(done) => {
                runtime::uncaught("", None);
                runtime::problems("");
                Ok(done)
            }
            Err(code) => Err(fault(code, &here, &frames)),
        }
    }

    /// Runs one line of the shell with the values of the lines before it. Gives
    /// what its last expression left and the locals of the frame.
    #[cfg(all(feature = "host", feature = "ide"))]
    pub(crate) fn run_line(
        &self,
        mut locals: Vec<Val>,
        output: &mut Output,
    ) -> Result<(Option<Val>, Vec<Val>), Fault> {
        crate::slots::clear();
        let _memory = crate::memory::enter(false);
        locals.resize(self.bodies[0].slots, Val::Null);
        LEFT.set(Some(vec![]));
        let (mut here, mut frames) = (Frame::default(), Vec::new());
        let result = self.execute_with(
            &mut here,
            locals,
            output,
            &mut frames,
            Vec::with_capacity(32),
            #[cfg(feature = "parallel-exec")]
            &mut Default::default(),
            #[cfg(feature = "debug")]
            None,
        );
        let left = LEFT.take().unwrap_or_default();
        let sent = output.send();
        let result = result.and_then(|value| sent.map(|()| (value, left)));
        let result = result.map_err(crate::memory::cause);
        match result {
            Ok(done) => {
                runtime::uncaught("", None);
                runtime::problems("");
                Ok(done)
            }
            Err(code) => Err(fault(code, &here, &frames)),
        }
    }

    /// Gives each `check:` of a type its code: a copy of this program with only
    /// the bodies that the checks can reach. The compiler refused each one that
    /// could call the host, so the copy holds no instruction that does.
    pub(crate) fn link_checks(&mut self) {
        let hooks = self.rules.iter().flat_map(|rule| &rule.hooks);
        let mut roots: Vec<usize> = hooks.map(|hook| hook.body).collect();
        if roots.is_empty() {
            return;
        }
        let mut found = vec![false; self.bodies.len()];
        while let Some(body) = roots.pop() {
            if found.get(body).copied() != Some(false) {
                continue;
            }
            found[body] = true;
            for op in &self.bodies[body].ops {
                named(*op, |next| roots.push(next));
            }
        }
        let only = |(body, found): (&Body, bool)| Body {
            slots: body.slots,
            ops: if found { body.ops.clone() } else { Vec::new() },
            #[cfg(any(feature = "host", feature = "parallel-exec"))]
            joins: Default::default(),
        };
        let parts = std::sync::Arc::new(Parts {
            bodies: self.bodies.iter().zip(found).map(only).collect(),
            slots: self.slots.clone(),
            rules: self.rules.clone(),
            strings: self.strings.iter().map(crate::stored).collect(),
        });
        for hook in self.rules.iter_mut().flat_map(|rule| &mut rule.hooks) {
            let (parts, body) = (parts.clone(), hook.body);
            hook.run = Some(std::sync::Arc::new(move |value| {
                Parts::program(&parts).check(body, value)
            }));
        }
    }

    fn check(&self, body: usize, value: Val) -> Result<Val, String> {
        let mut locals = vec![Val::Null; self.bodies.get(body).ok_or("KS_INSTRUCTION")?.slots];
        // The parameter takes the first slot.
        *locals.first_mut().ok_or("KS_INSTRUCTION")? = value;
        let value = self.execute_with(
            &mut Frame {
                body,
                pc: 0,
                base: 0,
                back: 0,
            },
            locals,
            &mut Output::held(),
            &mut Vec::new(),
            Vec::with_capacity(32),
            #[cfg(feature = "parallel-exec")]
            &mut Default::default(),
            #[cfg(feature = "debug")]
            None,
        )?;
        value.ok_or_else(|| "KS_RETURN".into())
    }

    /// `hostGuard`: runs the function on the stack with steps of its own. A
    /// failure is its answer and not the end of the program, unless nothing
    /// can go on after it. That one keeps its place, below `f`.
    #[cfg(feature = "host")]
    #[inline(never)]
    fn guard(
        &self,
        f: &mut Frame,
        frames: &mut Vec<Frame>,
        stack: &mut Vec<Val>,
        output: &mut Output,
        methods: &runtime::MethodScope,
    ) -> Result<Val, String> {
        let _level = crate::own::enter()?;
        let _event = runtime::bounded();
        let callee = methods.function(stack, 0)?;
        stack.pop();
        let slots = self.bodies.get(callee.body).ok_or("KS_INSTRUCTION")?.slots;
        let mut locals = vec![Val::Null; slots];
        callee.restore(&mut locals)?;
        let mut here = Frame {
            body: callee.body,
            ..Frame::default()
        };
        let mut calls = Vec::new();
        let _event = runtime::bounded();
        let result = self.execute_in(
            methods,
            &mut here,
            locals,
            output,
            &mut calls,
            Vec::with_capacity(32),
            #[cfg(feature = "parallel-exec")]
            &mut Default::default(),
            #[cfg(feature = "debug")]
            None,
        );
        let code = match result.map_err(crate::memory::cause) {
            Ok(value) => return Ok(crate::own::worked(value.ok_or("KS_RETURN")?)),
            Err(code) => code,
        };
        // It can leave a block before its end, and work on a pattern unpaid.
        crate::ahead::finish();
        crate::regex::spent();
        if crate::own::fatal(&code) {
            frames.push(std::mem::replace(f, here));
            frames.extend(calls);
            return Err(code);
        }
        let (message, mut stood) = runtime::uncaught(&code, None);
        if stood.is_empty() {
            stood = places(&here, &calls).collect();
        }
        let problems = runtime::problems(&code);
        Ok(crate::own::failed(
            &code,
            message,
            &stood,
            problems,
            &self.places,
        ))
    }

    /// Runs one entry of a block on a helper thread, for its reads. It stops
    /// where the entry ends, and nothing it computed is kept.
    #[cfg(feature = "host")]
    pub(crate) fn run_entry(&self, body: usize, pc: usize, locals: Vec<Val>) {
        let _memory = crate::memory::enter(true);
        let _ = self.execute_with(
            &mut Frame {
                body,
                pc,
                base: 0,
                back: 0,
            },
            locals,
            &mut Output::held(),
            &mut Vec::new(),
            Vec::with_capacity(32),
            #[cfg(feature = "parallel-exec")]
            &mut Default::default(),
            #[cfg(feature = "debug")]
            None,
        );
        runtime::uncaught("", None);
    }

    /// A word of the program's table.
    #[cfg(feature = "debug")]
    pub(crate) fn word(&self, at: u32) -> String {
        self.strings
            .get(at as usize)
            .map(|word| word.to_string())
            .unwrap_or_default()
    }

    /// Runs the one body of an expression on copies of a paused frame's values.
    /// `None` when the observer ended it.
    #[cfg(feature = "debug")]
    pub(crate) fn evaluate(
        &self,
        body: usize,
        locals: Vec<Val>,
        theirs: bool,
        observer: &mut Observer<'_>,
    ) -> Result<Option<Val>, String> {
        // For a person's question, the paused program's function values run:
        // the same files compile to the same bodies.
        let _theirs = runtime::Theirs::new(theirs);
        self.execute(
            &mut Frame {
                body,
                pc: 0,
                base: 0,
                back: 0,
            },
            locals,
            &mut Output::held(),
            Some(observer),
        )
    }

    /// Only for a compiler-produced export entry. No execution state is reused.
    #[cfg(any(feature = "mcp", feature = "lsp"))]
    pub(crate) fn call_export(&self, args: Vec<Val>) -> Result<Val, String> {
        if args.len() != self.bodies[0].slots {
            return Err("KS_ARGUMENT".into());
        }
        // Nor does an earlier caller's kept value.
        crate::slots::clear();
        let _memory = crate::memory::enter(false);
        let mut output = Output::held();
        let value = self.execute(
            &mut Frame::default(),
            args,
            &mut output,
            #[cfg(feature = "debug")]
            None,
        );
        runtime::uncaught("", None);
        let value = value.map_err(crate::memory::cause)?;
        if !output.text.is_empty() {
            return Err("KS_OUTPUT".into());
        }
        value.ok_or_else(|| "KS_RETURN".into())
    }

    #[cfg(any(feature = "debug", feature = "mcp", feature = "lsp"))]
    fn execute(
        &self,
        f: &mut Frame,
        locals: Vec<Val>,
        output: &mut Output,
        #[cfg(feature = "debug")] observer: Option<&mut Observer<'_>>,
    ) -> Result<Option<Val>, String> {
        self.execute_with(
            f,
            locals,
            output,
            &mut Vec::new(),
            Vec::with_capacity(32),
            #[cfg(feature = "parallel-exec")]
            &mut Default::default(),
            #[cfg(feature = "debug")]
            observer,
        )
    }

    // The caller's frames stay readable after a fault, so a diagnostic can
    // name the application's own call site.
    #[cfg_attr(feature = "parallel-exec", allow(clippy::too_many_arguments))]
    fn execute_with(
        &self,
        f: &mut Frame,
        locals: Vec<Val>,
        output: &mut Output,
        frames: &mut Vec<Frame>,
        stack: Vec<Val>,
        #[cfg(feature = "parallel-exec")] state: &mut parallel::State,
        #[cfg(feature = "debug")] observer: Option<&mut Observer<'_>>,
    ) -> Result<Option<Val>, String> {
        // Dropped after everything this run made.
        let _memory = crate::memory::enter(false);
        crate::regex::spent();
        let methods = runtime::MethodScope::default();
        // A joined entry counts its caller's captures against the same limit.
        #[cfg(feature = "parallel-exec")]
        methods.set_live(state.live);
        self.execute_in(
            &methods,
            f,
            locals,
            output,
            frames,
            stack,
            #[cfg(feature = "parallel-exec")]
            state,
            #[cfg(feature = "debug")]
            observer,
        )
    }

    /// Puts what a call is to give back into the frame it begins.
    fn take_in(&self, locals: &mut [Val], back: usize, callee: usize, caller: usize) {
        let Some(layout) = back.checked_sub(1) else {
            return;
        };
        for pair in self.slots[layout].chunks_exact(2) {
            locals[callee + pair[0]] = locals[caller + pair[1]].clone();
        }
    }

    /// Puts what `callee` gives back into the frame of its caller.
    fn give_back(&self, locals: &mut [Val], callee: &Frame, caller: usize) {
        let Some(layout) = callee.back.checked_sub(1) else {
            return;
        };
        for pair in self.slots[layout].chunks_exact(2) {
            let value = std::mem::replace(&mut locals[callee.base + pair[0]], Val::Null);
            locals[caller + pair[1]] = value;
        }
    }

    // Function values belong to the execution whose `methods` they were made
    // with, and a guarded call runs in that of its caller.
    #[allow(clippy::too_many_arguments)]
    fn execute_in(
        &self,
        methods: &runtime::MethodScope,
        f: &mut Frame,
        #[cfg_attr(feature = "debug", allow(unused_mut))] mut locals: Vec<Val>,
        output: &mut Output,
        frames: &mut Vec<Frame>,
        mut stack: Vec<Val>,
        #[cfg(feature = "parallel-exec")] state: &mut parallel::State,
        #[cfg(feature = "debug")] mut observer: Option<&mut Observer<'_>>,
    ) -> Result<Option<Val>, String> {
        use Op::*;
        let mut guards: Vec<((usize, usize, usize), bool)> = Vec::new();
        // What the next call gives back.
        let mut back = 0;
        crate::memory::mark();
        #[cfg(feature = "debug")]
        let mut locals = Kept {
            locals,
            keep: observer.is_some(),
        };
        macro_rules! pop {
            () => {
                stack.pop().ok_or("KS_STACK")?
            };
        }
        let strings = &self.strings;
        let mut ops = &self.bodies[f.body].ops;
        #[cfg(feature = "host")]
        let mut remaining = crate::system::steps();
        #[cfg(not(feature = "host"))]
        let mut remaining = match ASKED.load(std::sync::atomic::Ordering::Relaxed) {
            0 => runtime::steps(),
            steps => steps,
        };
        // A joined entry has what is left of its block's budget, and one
        // step for the `Halt` that ends it.
        #[cfg(feature = "parallel-exec")]
        if let Some(budget) = state.budget {
            remaining = budget + 1;
        }
        // A `check:` of a type has a budget of its own.
        let checking = crate::refinement::checking();
        if checking {
            remaining = crate::refinement::CHECK_STEPS;
        }
        #[cfg(feature = "host")]
        let _allowed = crate::room::allow(
            remaining,
            crate::system::check_deadline,
            crate::system::answering,
        );
        #[cfg(not(feature = "host"))]
        let _allowed = crate::room::allow(remaining, || Ok(()), || false);
        let mut ranges = Ranges::default();
        let mut literals: Vec<Option<Val>> = Vec::new();
        // The list, map and struct constants that this run has made.
        let mut constants: Vec<Option<Val>> = Vec::new();
        #[cfg(feature = "debug")]
        let observed = observer.is_some();
        #[cfg(not(feature = "debug"))]
        let observed = false;
        // Scalar folding must guard virtual temporaries and the leaf frame.
        // Periodic plans execute an entire period with normal checks first.
        macro_rules! visit_range {
            ($start:expr, $end:expr) => {
                if !observed {
                    let allowed = frames.len() < crate::runtime::FRAMES
                        && locals.len() <= 65_536 - reduction::MAX_VALUES
                        && stack.len() <= 65_536 - reduction::MAX_VALUES;
                    ranges.visit(
                        self,
                        (f.body, $start),
                        &ops[$start..$end],
                        &mut locals[f.base..],
                        &mut remaining,
                        allowed,
                    );
                }
            };
        }
        macro_rules! raise {
            ($value:expr,$code:expr) => {{
                let exception = $value;
                // A pattern that did not match costs as much as one that did.
                remaining = remaining.saturating_sub(crate::regex::spent());
                if checking {
                    crate::refinement::left(remaining);
                }
                #[cfg(feature = "debug")]
                if let Some(visit) = &mut observer
                    && !visit(Live {
                        frame: f,
                        callers: frames,
                        locals: &locals,
                        stack: &stack,
                        output,
                        moment: Moment::Thrown(&exception, &guards),
                    })
                {
                    return Ok(None);
                }
                let Some((depth, height, dest)) = crate::faults::landing(&mut guards, &exception)
                else {
                    #[cfg(feature = "testing")]
                    crate::checked::threw(&exception);
                    let code: std::string::String = $code.into();
                    crate::problems::note(&exception, &code);
                    return Err(code);
                };
                crate::problems::forget();
                runtime::handled();
                // The handler may re-enter a loop this exception interrupted.
                ranges.cycle = Default::default();
                back = 0;
                while frames.len() > depth {
                    let caller = frames.pop().unwrap();
                    self.give_back(&mut locals, f, caller.base);
                    locals.truncate(f.base);
                    *f = caller;
                }
                ops = &self.bodies[f.body].ops;
                f.pc = dest;
                #[cfg(feature = "host")]
                crate::ahead::caught(frames.len(), dest);
                stack.truncate(height);
                exception
            }};
        }
        // A mistake in a value reaches only a handler that names it.
        macro_rules! failed {
            ($code:expr, $null:expr) => {{
                let code: std::string::String = $code.into();
                let said = crate::memory::mark().filter(|_| code == LIMIT);
                let taken = guards.iter().any(|(_, all)| *all)
                    || !guards.is_empty() && crate::faults::any_catch(&code);
                if !taken {
                    return Err(code);
                }
                // A stop of the whole run comes before a limit of one call.
                if said.is_some() {
                    remaining = remaining.saturating_sub(crate::runtime::may_catch()?);
                    #[cfg(feature = "parallel-exec")]
                    if state.cancelled() {
                        return Err("KS_CANCELLED".into());
                    }
                    output.late()?;
                }
                let places = places(f, frames).collect();
                let value = match said {
                    Some(said) => Some(crate::faults::limit(said, places)),
                    None => crate::faults::caught(&code, $null, places),
                };
                match value {
                    Some(value) => raise!(value, code),
                    None => return Err(code),
                }
            }};
        }
        // An operation whose only catchable failure is a limit of one call.
        macro_rules! limited {
            ($result:expr) => {
                match $result {
                    Ok(value) => value,
                    Err(code) => {
                        let value = failed!(code, false);
                        stack.push(value);
                        continue;
                    }
                }
            };
        }
        // Copying captures checks every captured value. Charge that work
        // as steps, so creating values in a loop stays within the budget.
        // Charges and fused operations can step over any one value, so poll
        // once the count has passed a threshold.
        let mut next_check = remaining.saturating_sub(1) / 1024 * 1024;
        macro_rules! charge {
            ($cost:expr) => {{
                let cost: usize = $cost;
                remaining = remaining.checked_sub(cost).ok_or("KS_STEP_LIMIT")?;
                #[cfg(feature = "host")]
                if cost >= 1024 {
                    crate::system::check_deadline()?;
                }
            }};
        }
        // Matching a pattern costs steps too. See regex.rs.
        macro_rules! matched {
            ($value:expr) => {{
                let value = $value;
                charge!(crate::regex::spent());
                value
            }};
        }
        // A call too deep is a limit of that call alone, so `catch Limit` takes
        // it. It is made here, where the call is refused, and nowhere else.
        macro_rules! too_deep {
            () => {{
                let owed = crate::runtime::may_catch()? + frames.len();
                remaining = remaining.saturating_sub(owed);
                #[cfg(feature = "parallel-exec")]
                if state.cancelled() {
                    return Err("KS_CANCELLED".into());
                }
                output.late()?;
                let code = crate::memory::deep();
                if !guards.iter().any(|(_, all)| *all) {
                    return Err(code);
                }
                let places = places(f, frames).collect();
                raise!(crate::faults::limit("Too much recursion", places), code)
            }};
        }
        while remaining > 0 {
            remaining -= 1;
            if remaining <= next_check {
                charge!(crate::room::worked());
                #[cfg(feature = "host")]
                crate::system::check_deadline()?;
                output.late()?;
                #[cfg(feature = "parallel-exec")]
                if state.cancelled() {
                    return Err("KS_CANCELLED".into());
                }
                next_check = remaining.saturating_sub(1) / 1024 * 1024;
                if checking {
                    crate::refinement::left(next_check);
                } else if crate::meter::tidy::pending() {
                    // Ctrl+C: each `finally` runs on the way out.
                    let value = failed!("KS_CANCELLED", false);
                    stack.push(value);
                    continue;
                }
            }
            if stack.len() > 65_536 {
                return Err(LIMIT.into());
            }
            // What the last operation took.
            crate::memory::check()?;
            let op = *ops.get(f.pc).ok_or("KS_INSTRUCTION")?;
            #[cfg(feature = "debug")]
            if let Some(visit) = &mut observer
                && !visit(Live {
                    frame: f,
                    callers: frames,
                    locals: &locals,
                    stack: &stack,
                    output,
                    moment: Moment::Step(op),
                })
            {
                return Ok(None);
            }
            f.pc += 1;
            let value = match op {
                Halt => {
                    // Work that ran past a run deadline is not a success.
                    #[cfg(feature = "host")]
                    crate::system::check_run()?;
                    #[cfg(feature = "parallel-exec")]
                    {
                        state.left = remaining;
                    }
                    if checking {
                        crate::refinement::left(remaining);
                    }
                    #[cfg(all(feature = "host", feature = "ide"))]
                    if !checking {
                        leave(&mut locals);
                    }
                    return Ok(stack.pop());
                }
                #[cfg(feature = "parallel-exec")]
                Fork(n) => {
                    let join = &self.bodies[f.body].joins[n];
                    let at = parallel::At {
                        body: f.body,
                        base: f.base,
                        depth: frames.len(),
                        height: stack.len(),
                        live: methods.live(),
                        remaining,
                    };
                    match (!observed)
                        .then(|| parallel::join(self, n, at, &locals, state))
                        .flatten()
                    {
                        Some((values, used)) => {
                            remaining -= used;
                            for (&(start, _), value) in join.entries.iter().zip(values) {
                                // Each value's key is the instruction before it.
                                let key = match ops[start - 1] {
                                    String(k) => k,
                                    _ => join.key,
                                };
                                stack.push(Val::Str((&strings[key]).into()));
                                stack.push(value);
                            }
                            f.pc = join.end;
                            continue;
                        }
                        None => Val::Str((&strings[join.key]).into()),
                    }
                }
                Int(n) => Val::Int(n),
                Float(n) => Val::Float(n),
                Bool(b) => Val::Bool(b),
                Null => Val::Null,
                String(i) => Val::Str((&strings[i]).into()),
                // Parsing depends only on the constant text. Keep each value
                // for this execution. A failure is never stored.
                Literal(i) => {
                    if literals.is_empty() {
                        literals.resize(strings.len(), None);
                    }
                    match &literals[i] {
                        Some(value) => value.clone(),
                        None => {
                            let value = Val::literal(&strings[i])?;
                            literals[i] = Some(value.clone());
                            value
                        }
                    }
                }
                Load(i) => locals[f.base + i].clone(),
                Append(i) => {
                    let (more, held) = (pop!(), pop!());
                    let null = matches!(held, Val::Null) || matches!(more, Val::Null);
                    let Err(code) = crate::values::grow(&mut locals[f.base + i], held, more) else {
                        continue;
                    };
                    // What stands for a failed `+` is what the local is given.
                    let instead: Val = failed!(code, null);
                    locals[f.base + i] = instead;
                    continue;
                }
                Store(i) => {
                    locals[f.base + i] = pop!();
                    continue;
                }
                SetPath(i, n) => {
                    let value = pop!();
                    let written = n & crate::values::WRITTEN != 0;
                    let n = n & !crate::values::WRITTEN;
                    let at = stack.len().checked_sub(n as usize).ok_or("KS_STACK")?;
                    let mut cost = 0;
                    let local = &mut locals[f.base + i as usize];
                    let done = local.set_path(&stack[at..], value, &mut cost, written);
                    let null = done.is_err() && locals[f.base + i as usize].null_on(&stack[at..]);
                    stack.truncate(at);
                    charge!(cost);
                    match done {
                        Ok(()) => continue,
                        Err(code) => failed!(code, null),
                    }
                }
                Clear(start, end) => {
                    locals[f.base + start as usize..f.base + end as usize].fill(Val::Null);
                    continue;
                }
                Pop => {
                    pop!();
                    continue;
                }
                Echo => {
                    output.echo(pop!())?;
                    continue;
                }
                List(n) => runtime::list(&mut stack, n)?,
                Map(n) => match runtime::map(&mut stack, n) {
                    Ok(value) => value,
                    Err(code) => failed!(code, false),
                },
                MapAs(n, k) => {
                    match runtime::map_as(&mut stack, n as usize, self.rules[k as usize].shape) {
                        Ok(value) => value,
                        Err(code) => failed!(code, false),
                    }
                }
                Mark => Val::Int(pop!().mark()),
                Where => runtime::came(frames.len(), &self.places),
                Cached(slot, end) => {
                    if let Some(Some(value)) = constants.get(slot as usize) {
                        stack.push(value.clone());
                        f.pc = end as usize;
                    }
                    continue;
                }
                Keep(slot) => {
                    let slot = slot as usize;
                    if constants.len() <= slot {
                        constants.resize(slot + 1, None);
                    }
                    constants[slot] = stack.last().cloned();
                    continue;
                }
                Join(n) => runtime::join(&mut stack, n)?,
                Index => {
                    let idx = pop!();
                    let base = pop!();
                    match base.index(&idx) {
                        Ok(value) => value,
                        Err(code) => failed!(code, base == Val::Null),
                    }
                }
                LocalField(slot, key, optional) => {
                    // This fuses a Load with a Field. Charge both steps.
                    remaining = remaining.checked_sub(1).ok_or("KS_STEP_LIMIT")?;
                    let base = &locals[f.base + slot as usize];
                    match runtime::local_field(base, &strings[key as usize], optional, stack.len())
                    {
                        Ok(value) => value,
                        Err(code) => {
                            let null = *base == Val::Null;
                            failed!(code, null)
                        }
                    }
                }
                Field(k, optional) => {
                    let v = pop!();
                    if optional && v == Val::Null {
                        v
                    } else {
                        match v.field(&strings[k]) {
                            Ok(value) => value,
                            Err(code) => failed!(code, v == Val::Null),
                        }
                    }
                }
                #[cfg(feature = "host")]
                Host(k) if strings[k].starts_with('#') => {
                    let marker = &strings[k];
                    let id = marker.split(':').nth(1).and_then(|id| id.parse().ok());
                    let layout = id.and_then(|id: usize| self.slots.get(id));
                    crate::ahead::mark(
                        marker,
                        layout.ok_or("KS_INSTRUCTION")?,
                        frames.len(),
                        &locals[f.base..],
                        &mut stack,
                        remaining,
                        || self.ahead.0.clone().filter(|_| !observed),
                    )?
                }
                #[cfg(feature = "host")]
                Host(k) if crate::own::HERE && &*strings[k] == "hostGuard" => {
                    output.send()?;
                    self.guard(f, frames, &mut stack, output, methods)?
                }
                // The steps and the printed text of this program are here.
                #[cfg(all(feature = "host", feature = "testing"))]
                Host(k)
                    if matches!(
                        &*strings[k],
                        "hostTestSteps" | "hostTestMark" | "hostTestPrinted"
                    ) && crate::test_runner::calls::running() =>
                {
                    match &*strings[k] {
                        "hostTestSteps" => Val::Int(remaining as i64),
                        "hostTestMark" => Val::Int(output.text.len() as i64),
                        _ => {
                            let Val::Int(mark) = pop!() else {
                                return Err("KS_TYPE".into());
                            };
                            let mark = usize::try_from(mark).unwrap_or(0).min(output.text.len());
                            let mark = output.text.floor_char_boundary(mark);
                            Val::Str(output.text.split_off(mark).into())
                        }
                    }
                }
                #[cfg(feature = "host")]
                Host(k) => {
                    output.send()?;
                    if &*strings[k] == "hostRandom" {
                        charge!(crate::system::random_steps(&stack));
                    }
                    let call = |stack: &mut _| crate::system::call(&strings[k], stack);
                    match crate::faults::outside(&strings[k], &mut stack, call) {
                        Ok(value) => {
                            if &*strings[k] == "hostExtend" {
                                remaining =
                                    remaining.saturating_add_signed(crate::system::gained_steps());
                                next_check = remaining.saturating_sub(1) / 1024 * 1024;
                                crate::room::renew(remaining);
                            }
                            // What came before the wait is over: a window may stay open.
                            if crate::own::HERE && &*strings[k] == "hostOwnWait" {
                                remaining = crate::system::steps();
                                next_check = remaining.saturating_sub(1) / 1024 * 1024;
                                crate::room::renew(remaining);
                            }
                            value
                        }
                        Err((code, None)) => failed!(code, false),
                        Err((code, Some(failure))) => {
                            runtime::first(&failure, places(f, frames));
                            raise!(failure, code)
                        }
                    }
                }
                Guard(dest, all) => {
                    guards.push(((frames.len(), stack.len(), dest), all));
                    continue;
                }
                Unguard => {
                    guards.pop().ok_or("KS_STACK")?;
                    continue;
                }
                NotSql => {
                    stack.last().ok_or("KS_STACK")?.not_sql()?;
                    continue;
                }
                IsStruct(k) => Val::Bool(self.rules[k].holds(&pop!(), &self.rules)),
                Reproof(k, n) => {
                    let at = stack.len().checked_sub(n as usize).ok_or("KS_STACK")?;
                    let keys = stack.split_off(at);
                    let after = pop!();
                    let before = pop!();
                    crate::refinement::reproof(&self.rules, k as usize, &before, after, &keys)
                }
                Unwritten(_, name) => {
                    return Err(crate::problems::untyped(&strings[name as usize]));
                }
                Fail(k) => return Err(strings[k].to_string()),
                Raise => {
                    let (value, code) = runtime::raise(pop!(), places(f, frames))?;
                    raise!(value, code)
                }
                Method(k, n) => {
                    if !guards.is_empty()
                        && let Some(ty) = checked_next(&ops[f.pc..], strings)
                        && crate::values::updates(&strings[k as usize], n as usize)
                        && let Some(failure) = limited!(runtime::refused_addition(
                            &stack,
                            n as usize,
                            &strings[k as usize],
                            &ty,
                            &self.rules,
                        ))
                    {
                        let code = runtime::failure_code(&failure);
                        runtime::first(&failure, places(f, frames));
                        let value = raise!(failure, code);
                        stack.push(value);
                        continue;
                    }
                    // A debugger may show the variable before it is stored.
                    if !observed
                        && let Some((slot, keys)) = destination(&ops[f.pc..])
                        && crate::values::updates(&strings[k as usize], n as usize)
                    {
                        let local = &mut locals[f.base + slot];
                        match keys {
                            0 => runtime::release(&stack, n as usize, &strings[k as usize], local),
                            _ => local.release_path(&stack, n as usize, &strings[k as usize], keys),
                        }
                    }
                    let receiver = stack.len().checked_sub(n as usize + 1).map(|at| &stack[at]);
                    let null = matches!(receiver, Some(Val::Null));
                    match runtime::method(&mut stack, &strings[k as usize], n as usize) {
                        Ok(value) => matched!(value),
                        Err(code) if code == "KS_TYPE" => {
                            let failure = runtime::type_error();
                            runtime::first(&failure, places(f, frames));
                            raise!(failure, code)
                        }
                        Err(code) => failed!(code, null),
                    }
                }
                Unary(k) => {
                    let value = pop!();
                    let null = matches!(value, Val::Null);
                    match value.unary(&strings[k]) {
                        Ok(value) => value,
                        Err(code) => failed!(code, null),
                    }
                }
                AddInt | SubInt | MulInt => {
                    let (Val::Int(rhs), Val::Int(lhs)) = (pop!(), pop!()) else {
                        return Err("KS_TYPE".into());
                    };
                    let n = match op {
                        AddInt => lhs.checked_add(rhs),
                        SubInt => lhs.checked_sub(rhs),
                        _ => lhs.checked_mul(rhs),
                    };
                    match n {
                        Some(n) => Val::Int(n),
                        None => failed!("KS_OVERFLOW", false),
                    }
                }
                RangeEnd(counter, bound, end) => {
                    // The header has already consumed one step. Charging full
                    // iterations also accounts for the final exit check.
                    visit_range!(f.pc - 1, end as usize);
                    if locals[f.base + counter as usize] == locals[f.base + bound as usize] {
                        f.pc = end as usize;
                    }
                    continue;
                }
                Binary(k) | Compare(k) => {
                    let (right, left) = (pop!(), pop!());
                    let null = matches!(left, Val::Null) || matches!(right, Val::Null);
                    let result = match op {
                        Compare(_) => crate::checked::compare(left, &strings[k], right),
                        _ => left.binary(&strings[k], right),
                    };
                    match result {
                        Ok(value) => value,
                        Err(code) => failed!(code, null),
                    }
                }
                Handle(k) => Val::Handle((&strings[k]).into()),
                Refine(k, nullable, choice) => {
                    let value = pop!();
                    match crate::refinement::refine(&self.rules, k, value, nullable, choice) {
                        // See `follows_update`.
                        Err(code) if follows_update(ops, f.pc - 1, strings) => return Err(code),
                        checked => matched!(limited!(checked)),
                    }
                }
                Boundary(k) => match limited!({
                    let value = pop!();
                    runtime::boundary(value, &strings[k], &self.rules)
                }) {
                    Ok(value) => matched!(value),
                    Err(failure) => {
                        let code = runtime::failure_code(&failure);
                        runtime::first(&failure, places(f, frames));
                        raise!(failure, code)
                    }
                },
                CastChoice(k) => runtime::choice(pop!(), &strings[k])?,
                Parse(k) => {
                    let value = pop!();
                    matched!(limited!(runtime::parse_op(value, &strings[k], &self.rules)))
                }
                OptionalField(k) => runtime::optional_field(pop!(), &strings[k])?,
                Cast(k) => {
                    let value = pop!();
                    match runtime::cast(value, &strings[k], &self.rules) {
                        Err(code) if follows_update(ops, f.pc - 1, strings) => return Err(code),
                        checked => matched!(limited!(checked)),
                    }
                }
                CastOwn(k, words) => {
                    let (kind, words) = (&strings[k as usize], &strings[words as usize]);
                    matched!(runtime::cast_own(pop!(), kind, &self.rules, words)?)
                }
                Assert => {
                    if !boolean(&pop!())? {
                        return Err("KS_ASSERT".into());
                    }
                    Val::Null
                }
                AssertBool => {
                    boolean(stack.last().ok_or("KS_STACK")?)?;
                    continue;
                }
                Advance(counter, bound, exit) => {
                    if !runtime::advance(&mut locals[f.base..], counter as usize, bound as usize)? {
                        f.pc = exit as usize
                    }
                    continue;
                }
                Jump(dest) => {
                    // Inclusive ranges have no RangeEnd instruction. The
                    // reduction leaves the bound itself to ordinary dispatch.
                    if dest < f.pc
                        && !matches!(ops[dest], RangeEnd(..))
                        && matches!(ops[dest..f.pc], [.., Advance(..), Jump(_)])
                    {
                        visit_range!(dest, f.pc);
                    }
                    f.pc = dest;
                    continue;
                }
                BranchFalse(dest) => {
                    if !boolean(&pop!())? {
                        f.pc = dest
                    }
                    continue;
                }
                KeepTrue(dest) | KeepFalse(dest) | KeepValue(dest) => {
                    let val = stack.last().ok_or("KS_STACK")?;
                    let keep = if matches!(op, KeepValue(_)) {
                        !matches!(val, Val::Null)
                    } else {
                        boolean(val)? == matches!(op, KeepTrue(_))
                    };
                    if keep {
                        f.pc = dest
                    } else {
                        pop!();
                    }
                    continue;
                }
                Attach(id, body, layout) => {
                    let cost = methods.attach(
                        stack.last_mut().ok_or("KS_STACK")?,
                        id as usize,
                        body as usize,
                        &locals[f.base..],
                        self.slots.get(layout as usize).ok_or("KS_STACK")?,
                    )?;
                    charge!(cost);
                    continue;
                }
                Call(id, layout) | Invoke(id, layout, _) => {
                    let args = self.slots.get(layout as usize).ok_or("KS_STACK")?;
                    let method = match op {
                        Invoke(_, _, required) => {
                            methods.resolve(&stack, args.len(), id as usize, required)?
                        }
                        _ => None,
                    };
                    let id = method.as_ref().map_or(id, |m| m.body as u32);
                    #[cfg(feature = "testing")]
                    if runtime::replaced::any()
                        && matches!(op, Call(..))
                        && let Some(with) = {
                            // The arguments in the order of the parameters.
                            let first = stack.len().checked_sub(args.len()).ok_or("KS_STACK")?;
                            let mut ordered = vec![Val::Null; args.len()];
                            for (&slot, value) in args.iter().zip(&stack[first..]) {
                                *ordered.get_mut(slot).ok_or("KS_STACK")? = value.clone();
                            }
                            runtime::replaced::find(id as usize, &ordered)
                                .map(|with| (with, ordered))
                        }
                    {
                        let (with, ordered) = with;
                        let base = locals.len();
                        let count = self.bodies.get(with.body).ok_or("KS_INSTRUCTION")?.slots;
                        if frames.len() >= 256 || count < ordered.len() || count > 65_536 - base {
                            return Err(LIMIT.into());
                        }
                        stack.truncate(stack.len() - ordered.len());
                        locals.resize(base + count, Val::Null);
                        for (slot, value) in ordered.into_iter().enumerate() {
                            locals[base + slot] = value;
                        }
                        with.restore(&mut locals[base..])?;
                        frames.push(std::mem::replace(
                            f,
                            Frame {
                                body: with.body,
                                pc: 0,
                                base,
                                back: std::mem::take(&mut back),
                            },
                        ));
                        ops = &self.bodies[with.body].ops;
                        continue;
                    }
                    let base = locals.len();
                    let count = self.bodies.get(id as usize).ok_or("KS_INSTRUCTION")?.slots;
                    if count > 65_536 - base {
                        return Err(LIMIT.into());
                    }
                    if frames.len() >= crate::runtime::FRAMES {
                        too_deep!()
                    } else {
                        locals.resize(base + count, Val::Null);
                        for &slot in args.iter().rev() {
                            *locals[base..].get_mut(slot).ok_or("KS_STACK")? = pop!();
                        }
                        if let Some(method) = method {
                            method.restore(&mut locals[base..])?;
                        }
                        frames.push(std::mem::replace(
                            f,
                            Frame {
                                body: id as usize,
                                pc: 0,
                                base,
                                back: std::mem::take(&mut back),
                            },
                        ));
                        ops = &self.bodies[id as usize].ops;
                        continue;
                    }
                }
                Closure(body, layout, signature) => {
                    let (value, cost) = limited!(methods.closure(
                        body as usize,
                        signature as usize,
                        self.rules.get(signature as usize).ok_or("KS_INSTRUCTION")?,
                        &locals[f.base..],
                        self.slots.get(layout as usize).ok_or("KS_STACK")?,
                    ));
                    charge!(cost);
                    value
                }
                Apply(count) => {
                    // Taken first, so that a refused call leaves nothing.
                    let back = std::mem::take(&mut back);
                    let callee = methods.function(&stack, count)?;
                    let id = callee.body;
                    let base = locals.len();
                    let slots = self.bodies.get(id).ok_or("KS_INSTRUCTION")?.slots;
                    if slots < count || slots > 65_536 - base {
                        return Err(LIMIT.into());
                    }
                    if frames.len() >= crate::runtime::FRAMES {
                        too_deep!()
                    } else {
                        locals.resize(base + slots, Val::Null);
                        for slot in (0..count).rev() {
                            locals[base + slot] = pop!();
                        }
                        pop!();
                        callee.restore(&mut locals[base..])?;
                        // What it gives back it takes as it is now, not as it
                        // was before the arguments were worked out.
                        self.take_in(&mut locals, back, base, f.base);
                        frames.push(std::mem::replace(
                            f,
                            Frame {
                                body: id,
                                pc: 0,
                                base,
                                back,
                            },
                        ));
                        ops = &self.bodies[id].ops;
                        continue;
                    }
                }
                Group(layout, required) => {
                    runtime::group(&mut locals[f.base..], &self.slots[layout], required)?;
                    continue;
                }
                Back(layout) => {
                    back = layout + 1;
                    continue;
                }
                Return => {
                    let caller = frames.pop();
                    if let Some(caller) = &caller {
                        self.give_back(&mut locals, f, caller.base);
                    }
                    locals.truncate(f.base);
                    // Only a function that a type runs, or a guarded one, has
                    // no caller.
                    let Some(caller) = caller else {
                        if checking {
                            crate::refinement::left(remaining);
                        }
                        // The end of a guarded call or of a check.
                        return stack.pop().map(Some).ok_or_else(|| "KS_RETURN".into());
                    };
                    *f = caller;
                    ops = &self.bodies[f.body].ops;
                    continue;
                }
            };
            stack.push(value)
        }
        Err("KS_STEP_LIMIT".into())
    }
}
