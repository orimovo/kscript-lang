//! What one operation may take. A program asks for the memory of a value
//! before it builds it, and work on a large value counts as steps, so the step
//! count and the deadline of a request see it before it begins.
use crate::{
    memory,
    values::{LIMIT, MAX_BYTES, MAX_ITEMS, Val},
};
use std::cell::{Cell, RefCell};

/// The largest single value.
pub const MOST: usize = i32::MAX as usize;
const ITEM: usize = size_of::<Val>();
/// What an entry of a map takes beside its key and value.
pub const ENTRY: usize = 4 * ITEM;

type Look = fn() -> Result<(), &'static str>;

#[derive(Clone, Copy)]
struct Work {
    /// Steps that the run has not counted yet, and how many it has left.
    spent: usize,
    left: usize,
    /// How the run looks at its deadline.
    look: Look,
    /// Whether it answers a request now.
    request: fn() -> bool,
}

thread_local! {
    static WORK: Cell<Work> = const {
        Cell::new(Work { spent: 0, left: usize::MAX, look: || Ok(()), request: || false })
    };
}

/// The run that counts, until this is dropped.
pub struct Allowed(Work);

pub fn allow(left: usize, look: Look, request: fn() -> bool) -> Allowed {
    let work = Work {
        spent: 0,
        left,
        look,
        request,
    };
    settle();
    Allowed(WORK.replace(work))
}

impl Drop for Allowed {
    fn drop(&mut self) {
        WORK.set(self.0);
    }
}

/// A run that waited has its whole step budget again.
#[allow(dead_code)] // Only a program with windows waits.
pub fn renew(left: usize) {
    let mut work = WORK.get();
    (work.spent, work.left) = (0, left);
    WORK.set(work);
}

/// The steps that one operation may cost. Outside a run it is what a test has.
pub fn left() -> usize {
    match WORK.get().left {
        usize::MAX => crate::runtime::STEPS,
        left => left,
    }
}

/// Looks at the deadline of the run.
pub fn look() -> Result<(), &'static str> {
    (WORK.get().look)()
}

/// Whether the program answers a request. What a visitor sends keeps to
/// smaller limits then.
pub fn request() -> bool {
    (WORK.get().request)()
}

/// Refuses `bytes` that the budget does not have. Outside a run, where nothing
/// counts, a value keeps to a few MiB.
#[inline]
pub fn room(bytes: usize) -> Result<(), &'static str> {
    // The check after each operation sees what is small.
    if bytes <= 1 << 16 {
        return Ok(());
    }
    much(bytes)
}

#[inline(never)]
fn much(bytes: usize) -> Result<(), &'static str> {
    // The value itself and the copy that it is made from.
    if bytes > 2 * MOST || bytes > 4 * MAX_BYTES && !memory::entered() {
        return Err(LIMIT);
    }
    memory::ask(bytes)
}

/// Room for `n` items that are copied or made.
pub fn items(n: usize) -> Result<(), &'static str> {
    room(n.saturating_mul(ITEM))
}

/// A list doubles, a large one grows by half, and asks first. The old block is
/// copied to the new one, so both are there for a moment.
#[cold]
#[inline(never)]
pub fn grow(list: &mut Vec<Val>, more: usize) -> Result<(), &'static str> {
    let len = list.len();
    let next = more.max(if len < 1 << 16 { len } else { len / 2 }).max(4);
    items(len.saturating_add(next))?;
    list.reserve_exact(next);
    Ok(())
}

/// Adds an item to a list that is made. Each can be a record of its own.
pub fn keep(list: &mut Vec<Val>, item: Val) -> Result<(), &'static str> {
    if list.len() == list.capacity() {
        grow(list, 1)?;
    }
    list.push(item);
    memory::check()
}

/// Room for `more` text at the end.
#[inline]
pub fn fit(text: &mut String, more: usize) -> Result<(), &'static str> {
    if more <= text.capacity() - text.len() {
        return Ok(());
    }
    widen(text, more)
}

/// Text doubles, and is copied once more when it becomes a value.
#[cold]
#[inline(never)]
fn widen(text: &mut String, more: usize) -> Result<(), &'static str> {
    let next = more.max(text.len()).max(16);
    room(text.len().saturating_add(next).saturating_mul(2))?;
    if next > MAX_BYTES && !look_again() {
        return late();
    }
    text.reserve_exact(next);
    Ok(())
}

/// A step stands for about 100 ns of work (docs/security.md). These are how
/// much of each kind of work that is: bytes of text walked, or searched the
/// hard way, bytes read and changed, items looked at or copied, and items
/// made, hashed or checked.
pub const WALKED_BYTES: usize = 128;
pub const HARD: usize = 64;
pub const READ: usize = 16;
pub const LOOKED: usize = 8;
pub const MADE: usize = 1;

/// Text that is only copied or compared: a step for each 512 bytes, and for
/// each 128 of what one operation takes above 16 MiB, which no cache holds.
const NEAR: usize = 16 << 20;

#[inline]
pub fn copied(bytes: usize) -> Result<(), &'static str> {
    // Most text is short, and costs nothing more than its instruction.
    if bytes < 512 {
        return Ok(());
    }
    count_text(bytes)
}

#[inline(never)]
fn count_text(bytes: usize) -> Result<(), &'static str> {
    let steps = bytes.min(NEAR) / 512 + bytes.saturating_sub(NEAR) / 128;
    let (spent, times) = TEXT.get();
    TEXT.set((spent.saturating_add(steps), times + 1));
    count(steps)
}

/// From how many steps joined text in all, or one call, is worth naming: a
/// fifth and a tenth of the default limit.
const NAMED: usize = 10_000_000;
const NAMED_CALL: usize = 5_000_000;

/// The steps that wait to be counted.
pub fn pending() -> usize {
    WORK.get().spent
}

/// Remembers a call that began with `before` steps waiting, where it took many
/// of them, or ended the run. A hidden value takes no call, so its size is
/// never said.
pub fn one_call(
    name: &str,
    size: (usize, &str),
    before: usize,
    failed: bool,
    hidden: impl Fn() -> bool,
) {
    let took = pending().saturating_sub(before);
    // A small call that happened to be the last is not why the run ended.
    if (took >= NAMED_CALL || failed && took >= 100_000) && !hidden() {
        let (size, unit) = size;
        let call = match name {
            ".." => "A range".into(),
            "#sortBy" => "->sortBy".into(),
            "#best" => "->max or ->min".into(),
            "#items" | "#pairs" => "A loop".into(),
            _ => format!("->{name}"),
        };
        ONE.with_borrow_mut(|one| {
            if one.as_ref().is_none_or(|(most, _)| took > *most) {
                // A call that ran out was not given all it asked for.
                let took_or = if failed { "needs" } else { "took" };
                let said =
                    format!("Out of steps. {call} on {size} {unit} {took_or} {took} of them");
                *one = Some((took, said));
            }
        });
    }
}

/// What to say of a run that ended out of steps, where one thing took many of
/// them. Names and counts alone, nothing of a value.
pub fn spent_on() -> Option<String> {
    let (steps, times) = TEXT.get();
    let one = ONE.with_borrow(Clone::clone);
    match one {
        Some((most, said)) if most >= steps => Some(said),
        _ => (steps >= NAMED).then(|| {
            format!(
                "Out of steps. Joining and comparing text took {steps} of them, in {times} operations. To build a long text in a loop, collect the parts in a list and join them once"
            )
        }),
    }
}

/// Counts `units` of one kind of work, rounded down: the instruction itself
/// covers the rest. Say it before the work, so that work over the budget is not
/// begun.
#[inline]
pub fn charge(units: usize, per: usize) -> Result<(), &'static str> {
    match units / per {
        0 => Ok(()),
        steps => count(steps),
    }
}

/// For the host, which holds its state and looks at its own deadline: a step
/// for each 16 bytes above the first MiB of a file it reads.
#[allow(dead_code)] // Only a host reads files.
pub fn owe(bytes: usize) -> Result<(), &'static str> {
    let Some(more) = bytes.checked_sub(MAX_BYTES) else {
        return Ok(());
    };
    let mut work = WORK.get();
    work.spent = work.spent.saturating_add(more / 16);
    WORK.set(work);
    match work.spent > work.left {
        true => Err("KS_STEP_LIMIT"),
        false => Ok(()),
    }
}

/// Looks at the deadline of the run and counts `steps` that it has not.
#[cold]
#[inline(never)]
fn count(steps: usize) -> Result<(), &'static str> {
    let mut work = WORK.get();
    work.spent = work.spent.saturating_add(steps);
    WORK.set(work);
    if work.spent > work.left {
        return Err("KS_STEP_LIMIT");
    }
    (work.look)()
}

thread_local! {
    /// The lists and maps that walks went into since the last look.
    static WALKED: Cell<usize> = const { Cell::new(0) };
    /// The steps that copied text took, and in how many operations.
    static TEXT: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    /// The one call that took the most, as it is to be said.
    static ONE: RefCell<Option<(usize, String)>> = const { RefCell::new(None) };
    static LATE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Whether a walk through a value may go into one more list or map. A value
/// that holds another one many times takes little memory and no end of walking,
/// so each walk looks at the deadline now and then. After a `false` its answer
/// means nothing: [`late`] says why, and no instruction follows.
#[inline]
pub fn walk() -> bool {
    let walked = WALKED.get() + 1;
    WALKED.set(walked);
    !walked.is_multiple_of(1024) || look_again()
}

#[cold]
#[inline(never)]
fn look_again() -> bool {
    if LATE.get().is_none() {
        LATE.set(look().err());
        if LATE.get().is_some() {
            // The check after each operation finds it.
            memory::halt();
        }
    }
    // Every further step of the same walk asks again.
    let late = LATE.get().is_some();
    WALKED.set(if late { 1023 } else { 0 });
    !late
}

/// Forgets why the last run ended. Whoever tidies up after it begins anew.
pub fn settle() {
    LATE.set(None);
    WALKED.set(0);
    TEXT.set((0, 0));
    ONE.take();
}

/// Why a walk stopped before its end.
#[inline]
pub fn late() -> Result<(), &'static str> {
    LATE.get().map_or(Ok(()), Err)
}

/// Says how many steps the run has left, instructions taken off, so that a
/// built-in is held to that.
pub fn remain(left: usize) {
    let mut work = WORK.get();
    work.left = left;
    WORK.set(work);
}

/// The steps to count since the last call.
pub fn worked() -> usize {
    let mut work = WORK.get();
    let spent = std::mem::take(&mut work.spent);
    work.left = work.left.saturating_sub(spent);
    WORK.set(work);
    spent
}

/// Whether a value may enter or leave a program at once.
#[allow(dead_code)] // Only a command serves tools.
pub fn edge(value: &Val) -> Result<(), String> {
    fn narrow(value: &Val) -> bool {
        match value {
            Val::List(list) => list.len() <= MAX_ITEMS && list.iter().all(narrow),
            Val::Map(map) => map.len() <= MAX_ITEMS && map.values().all(narrow),
            Val::Hidden(value) => narrow(value),
            _ => true,
        }
    }
    match value.measure(0)?.0 <= MAX_BYTES && narrow(value) {
        true => Ok(()),
        false => Err(LIMIT.into()),
    }
}

/// How much there is to read in a value, near enough.
#[inline]
pub fn heft(value: &Val) -> usize {
    match value {
        // Reading it as a `str` checks each byte.
        Val::Str(text) => text.as_bytes().len(),
        Val::Int(_) | Val::Float(_) | Val::Bool(_) | Val::Null => 0,
        _ => whole(value),
    }
}

#[inline(never)]
fn whole(value: &Val) -> usize {
    match value {
        Val::Bytes(bytes) => bytes.len(),
        Val::List(list) => list.measured().0.max(list.len()),
        Val::Map(map) => map.measured().0.max(map.len()),
        // No step count goes by the size of a hidden value: it would tell it.
        Val::Hidden(_) => 0,
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
