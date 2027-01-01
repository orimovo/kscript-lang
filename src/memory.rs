//! The one memory budget of a process (docs/security.md, "Memory budget").
//! `meter` counts what every thread takes. This lends each running program a
//! part of the budget and stops the one that asks for more than there is.
//! Std alone, because standalone programs compile this file.
use crate::meter::{adopt, left, unspent};
use std::{
    cell::Cell,
    marker::PhantomData,
    sync::{
        Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicIsize, Ordering},
    },
    time::{Duration, Instant},
};

/// A program took more than its part. Never caught: `failed` keeps every
/// later check failing until the run ends.
pub const CODE: &str = "KS_MEMORY";
/// The budget itself cannot work: too small to start, or above what the
/// container has.
#[allow(dead_code)] // Only a command line sets one.
pub const SETTING: &str = "KS_MEMORY_BUDGET";

const MB: usize = 1 << 20;
/// Without a container limit, and never more than half of the machine.
const DEFAULT: usize = 512 * MB;
/// On Linux when nothing says whether there is a limit. Too little ends one
/// request, too much the process.
const UNKNOWN: usize = 64 * MB;
/// The smallest budget that starts.
const MIN: usize = 16 * MB;
/// The largest one this version takes. Raising it breaks nothing.
const MAX: usize = 1024 * 1024 * MB;
/// What a plain run may take before the budget is even looked up, so a small
/// script pays nothing for it.
const FREE: isize = 8 * MB as isize;
/// Kept back for each worker. Memory is checked between operations, and one
/// operation can take this much before the next check.
const RESERVE: usize = 4 * MB;
/// A worker with less guaranteed than this is not started.
const SHARE: usize = 2 * MB;
/// What the process takes that is no heap block, such as stacks. A container
/// keeps more than this outside the budget.
const SPARE: isize = 8 * MB as isize;
/// How much is borrowed at a time.
const STEP: isize = 256 * 1024;
/// How much a run takes before the total learns of it.
const BATCH: usize = 64 * 1024;
/// Taken from a failed run, so its next check fails too.
const SPENT: isize = isize::MAX / 4;

struct Pool {
    /// Zero until it is looked up.
    budget: usize,
    workers: usize,
    /// Runs with a guaranteed share, and those shares.
    running: usize,
    promised: isize,
    /// Borrowed from the common part.
    lent: isize,
    /// What the process has from the system above what is counted, when last
    /// looked at: freed blocks the allocator keeps, and the holes between
    /// blocks in use.
    slack: isize,
    /// Requests under way, the oldest first.
    turns: Vec<(u64, State)>,
    turn: u64,
    /// Since when all of them wait.
    stuck: Option<Instant>,
    /// Whether one of them is to give its worker to a request that waits for
    /// one.
    pressed: bool,
}

/// What the system buffers for this container's connections, if it has a limit.
/// Without one that ends nobody, and other programs may be in the same group.
static BUFFERS: AtomicIsize = AtomicIsize::new(0);

/// Looks at that. A service with open connections does so now and then: they
/// take it without any run asking.
#[allow(dead_code)]
pub fn outside() -> usize {
    static FILE: OnceLock<Option<String>> = OnceLock::new();
    let file = FILE.get_or_init(|| {
        limit()?;
        let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
        // Version 1 has no such figure.
        let (root, path, _) = groups
            .lines()
            .filter_map(group)
            .find(|g| g.2 == VERSION_2)?;
        Some(format!("{root}{}/memory.stat", inside(path)))
    });
    let read = || {
        let text = std::fs::read_to_string(file.as_ref()?).ok()?;
        let line = text.lines().find_map(|l| l.strip_prefix("sock "))?;
        line.trim().parse().ok()
    };
    let bytes: isize = read().unwrap_or(0);
    BUFFERS.store(bytes, Ordering::Relaxed);
    bytes.max(0) as usize
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Runs,
    /// For memory, with this much borrowed already.
    Waits(isize),
    /// It waited, and has not looked yet whether what was freed is enough.
    Woken,
    /// It has to end, so that the oldest can go on.
    Leaves,
}

/// A request has waited for a worker for too long, or none does any more. One
/// that waits for memory then gives up its worker, if that is what holds them.
/// Whether it is.
#[allow(dead_code)]
pub fn press(on: bool) -> bool {
    let mut pool = pool();
    pool.pressed = on && pool.held();
    if pool.pressed {
        FREED.notify_all();
    }
    pool.pressed
}

/// A run has ended, so there is more to borrow.
static FREED: Condvar = Condvar::new();

static POOL: Mutex<Pool> = Mutex::new(Pool {
    budget: 0,
    workers: 1,
    running: 0,
    promised: 0,
    lent: 0,
    slack: 0,
    turns: Vec::new(),
    turn: 0,
    stuck: None,
    pressed: false,
});

fn pool() -> MutexGuard<'static, Pool> {
    POOL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the process holds beside its runs: programs, caches, buffers between
/// threads.
fn beside() -> isize {
    let (held, runs) = crate::meter::held();
    (held - runs).max(0)
}

/// What the process really has, in memory no file backs. Only Linux says.
fn resident() -> Option<isize> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("RssAnon:"))?;
    let kilobytes: isize = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kilobytes.checked_mul(1024)
}

impl Pool {
    fn look(&mut self) {
        let held = crate::meter::held().0;
        self.slack = resident().map_or(0, |all| (all - held - SPARE).max(0))
            + BUFFERS.load(Ordering::Relaxed);
    }

    /// What all runs together may take.
    fn room(&self, beside: isize) -> isize {
        self.budget as isize - (RESERVE * self.workers) as isize - beside
    }

    /// What a run that begins now is guaranteed. Whatever else is there, a
    /// small one can go on: a service that is short must still get out of it.
    fn share(&self, beside: isize) -> isize {
        let room = self.room(beside).max(0);
        // They borrow from the rest.
        let kept = if self.workers == 1 {
            room / 4 * 3
        } else {
            room / 2
        };
        (kept / self.workers as isize).max(SHARE as isize)
    }

    fn mark(&mut self, turn: u64, state: State) {
        if let Some(found) = self.turns.iter_mut().find(|other| other.0 == turn) {
            found.1 = state;
        }
    }

    /// Whether it helps this request to wait. The last one that starts to wait
    /// lets another go, or nobody would ever end.
    fn wait(&mut self, turn: u64, lent: isize) -> bool {
        if self.turns.contains(&(turn, State::Leaves)) {
            return false;
        }
        self.mark(turn, State::Waits(lent));
        if !self
            .turns
            .iter()
            .all(|other| matches!(other.1, State::Waits(_)))
        {
            self.stuck = None;
            return true;
        }
        // The allocator can be slow to give back what a run left.
        if self.stuck.get_or_insert_with(Instant::now).elapsed() < STUCK {
            return true;
        }
        let oldest = self.turns[0].0;
        let mut later = self.turns.iter_mut().skip(1).rev();
        let Some(other) = later.find(|other| other.1 != State::Waits(0)) else {
            // What is short is kept beside the requests, and may still go.
            return turn != oldest;
        };
        other.1 = State::Leaves;
        FREED.notify_all();
        other.0 != turn
    }

    /// Whether all workers but one wait for memory. More than one at work ends
    /// soon enough by itself, and so does one that already gives way.
    fn held(&self) -> bool {
        let waits = |other: &&(u64, State)| matches!(other.1, State::Waits(_) | State::Woken);
        let waiting = self.turns.iter().filter(waits).count();
        waiting > 0 && self.workers <= waiting + 1
    }

    /// Whether this is the one to give its worker to a request that waits for
    /// one: the youngest that waits for memory. The oldest never has to, and
    /// one is enough.
    fn gives_way(&mut self, turn: u64) -> bool {
        let gives = self.pressed
            && self.held()
            && turn != self.turns[0].0
            && self
                .turns
                .iter()
                .rfind(|other| matches!(other.1, State::Waits(_) | State::Woken))
                .is_some_and(|last| last.0 == turn);
        self.pressed &= !gives;
        gives
    }

    /// There is more to borrow. Those that wait have not looked yet whether it
    /// is enough for them.
    fn wake(&mut self) {
        for other in &mut self.turns {
            if matches!(other.1, State::Waits(_)) {
                other.1 = State::Woken;
            }
        }
        self.stuck = None;
    }

    /// What only the oldest request may borrow, so it never waits for one that
    /// waits for it. A single worker has nobody to keep it from.
    fn lane(&self, beside: isize) -> isize {
        if self.workers == 1 {
            0
        } else {
            self.room(beside).max(0) / 4
        }
    }

    /// What runs may borrow when none has.
    fn common(&self, beside: isize) -> isize {
        self.room(beside) - self.share(beside) * self.workers as isize - self.lane(beside)
    }

    /// What is free to borrow. Workers at rest keep their share.
    fn free(&self, beside: isize) -> isize {
        let resting = self.workers.saturating_sub(self.running) as isize;
        self.room(beside)
            - self.promised
            - self.share(beside) * resting
            - self.lane(beside)
            - self.lent
            - self.slack
    }

    /// Whether the guaranteed shares are not really there. A single worker has
    /// nobody to wait for.
    fn short(&self, beside: isize) -> bool {
        self.budget > 0 && self.workers > 1 && self.room(beside) < self.promised
    }

    fn stack(&self) -> usize {
        let most = crate::runtime::STACK / 2;
        match self.budget {
            0 => most,
            budget => (budget / 16 / self.workers).clamp(MB, most),
        }
    }

    fn look_up(&mut self) {
        if self.budget == 0 {
            self.set(available());
        }
    }

    fn set(&mut self, budget: usize) {
        self.budget = budget;
        crate::meter::ceiling(self.room(0));
    }
}

/// This thread's run. `granted - left()` is what it took.
#[derive(Clone, Copy)]
struct Own {
    granted: isize,
    share: isize,
    lent: isize,
    /// Borrowed from what is kept for the oldest request.
    lane: isize,
    /// Its place among the requests, and until when it may wait. A run that
    /// answers no request never waits: nobody else would end.
    turn: Option<(u64, Instant)>,
    entered: bool,
    guaranteed: bool,
    failed: bool,
    /// The most that the run may have taken, while a part of it is held to
    /// less than the budget.
    cap: isize,
}

thread_local! {
    static OWN: Cell<Own> = const {
        Cell::new(Own {
            granted: 0,
            share: 0,
            lent: 0,
            lane: 0,
            turn: None,
            entered: false,
            guaranteed: false,
            failed: false,
            cap: isize::MAX,
        })
    };
}

impl Own {
    fn took(&self) -> isize {
        self.granted - unspent()
    }

    fn grant(&mut self, to: isize) {
        crate::meter::grant(to - self.granted);
        self.granted = to;
    }

    /// Leaves no more to take than the cap allows, so that the next check
    /// after it asks again.
    fn trim(&mut self) {
        let over = unspent() - self.cap.saturating_sub(self.took()).max(0);
        if over > 0 {
            self.grant(self.granted - over);
        }
    }
}

/// Holds what follows to `bytes` more than the run has now, for `test.within`.
/// A looser limit than the one that holds changes nothing. Returns the one to
/// give back to [`release`].
#[cfg(feature = "testing")]
pub fn narrow(bytes: Option<usize>) -> isize {
    crate::meter::settle();
    let mut own = OWN.get();
    let held = own.cap;
    if let Some(bytes) = bytes {
        let bytes = isize::try_from(bytes).unwrap_or(isize::MAX);
        own.cap = held.min(own.took().saturating_add(bytes));
        own.trim();
        OWN.set(own);
    }
    held
}

/// Ends the part. What it still holds is looked at once more.
#[cfg(feature = "testing")]
pub fn release(held: isize) -> Result<(), &'static str> {
    crate::meter::settle();
    let mut own = OWN.get();
    let over = own.took() > own.cap;
    own.cap = held;
    if over {
        own.failed = true;
        own.grant(own.granted - SPENT);
    }
    OWN.set(own);
    if over { Err(CODE) } else { Ok(()) }
}

/// A program runs on this thread until this is dropped.
pub struct Run(PhantomData<*const ()>);

/// Starts counting one run. A helper is guaranteed nothing: it borrows what is
/// free or stops, and its caller does the work instead. `None` inside a run,
/// which goes on counting.
pub fn enter(helper: bool) -> Option<Run> {
    let mut own = OWN.get();
    if own.entered {
        return None;
    }
    let mut pool = pool();
    // More runs than workers, such as an editor's: the extra ones borrow.
    own.guaranteed = !helper && pool.running < pool.workers;
    own.share = match (own.guaranteed, pool.budget) {
        (false, _) => 0,
        (true, 0) => FREE,
        (true, _) => pool.share(beside()),
    };
    pool.running += usize::from(own.guaranteed);
    pool.promised += own.share;
    if pool.budget == 0 {
        crate::meter::ceiling(crate::meter::held().0 + FREE);
    }
    // The rest of it comes in steps, each with a look at the whole process.
    own.granted = if pool.budget == 0 {
        own.share
    } else {
        own.share.min(SHARE as isize)
    };
    drop(pool);
    own.entered = true;
    OWN.set(own);
    crate::meter::begin(own.granted, BATCH);
    Some(Run(PhantomData))
}

impl Drop for Run {
    fn drop(&mut self) {
        crate::room::settle();
        let mut own = OWN.get();
        crate::meter::settle();
        crate::meter::end(own.took());
        let mut pool = pool();
        pool.running -= usize::from(own.guaranteed);
        pool.promised -= own.share;
        pool.lent -= own.lent;
        // Any other state than this can be asleep.
        let asleep = pool.turns.iter().any(|other| other.1 != State::Runs);
        if let Some((turn, _)) = own.turn {
            pool.turns.retain(|other| other.0 != turn);
            pool.wake();
        }
        if (own.failed || own.granted > SHARE as isize) && pool.budget > 0 {
            // The next run may be on another thread, which cannot use what
            // the allocator keeps for this one.
            pool.look();
            if pool.slack > pool.budget as isize / 8 {
                crate::meter::trim();
                pool.look();
            }
        }
        let budgeted = pool.budget > 0;
        drop(pool);
        // A run that answered requests ends when one of them failed. What it
        // freed would stay with its thread's part of the allocator.
        if budgeted && own.guaranteed {
            crate::meter::trim();
        }
        if asleep {
            FREED.notify_all();
        }
        (own.lent, own.lane, own.turn) = (0, 0, None);
        (own.entered, own.failed) = (false, false);
        own.cap = isize::MAX;
        OWN.set(own);
    }
}

/// Why a run ended. What stops inside an operation can surface as another
/// failure of it, such as text that did not parse.
#[cold]
pub fn cause(code: String) -> String {
    match crate::room::late() {
        Err(late) => late.into(),
        Ok(()) if OWN.get().failed => CODE.into(),
        Ok(()) => code,
    }
}

/// Whether what is kept between two runs leaves room for the next.
#[cfg(all(feature = "host", feature = "ide"))]
pub fn room_left() -> bool {
    let mut pool = pool();
    pool.look_up();
    pool.look();
    crate::meter::held().0 + pool.slack < pool.room(0)
}

/// Asked after every operation of a program, and inside those that build many
/// values.
#[inline(always)]
pub fn check() -> Result<(), &'static str> {
    if left() < 0 { more() } else { Ok(()) }
}

thread_local! {
    /// Whether the last call that found no room was one too many inside each other.
    static DEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The failure of a call with no frame left for it.
#[cold]
pub fn deep() -> String {
    DEEP.set(true);
    crate::runtime::LIMIT.into()
}

thread_local! {
    /// The types of two keys that the last `KS_TYPE` found no order between.
    static UNORDERED: std::cell::Cell<Option<(&'static str, &'static str)>> =
        const { std::cell::Cell::new(None) };
}

/// The failure of keys with no order. No handler catches it.
#[cold]
pub fn unordered(types: (&'static str, &'static str)) -> String {
    UNORDERED.set(Some(types));
    "KS_TYPE".into()
}

/// The failure was taken, so a later one is not told as this.
pub fn taken() {
    DEEP.set(false);
    UNORDERED.set(None);
}

thread_local! {
    /// What the last refusal that `catch Limit` may take said. Only the place
    /// that refuses sets it: the same code also tells limits of the whole run.
    static MARK: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// The code of a limit of one call, refused here.
#[cold]
pub fn marked(said: &'static str) -> &'static str {
    MARK.set(Some(said));
    crate::runtime::LIMIT
}

/// Takes the mark, so that it is never read for a later failure. Called where
/// a failure is handled or dropped.
pub fn mark() -> Option<&'static str> {
    MARK.take()
}

/// What a person who ran out of the budget, or of calls, can do. Nobody else
/// reads it.
pub fn said(code: &str) -> Option<String> {
    if code == crate::runtime::LIMIT && DEEP.take() {
        return Some(format!(
            "Too much recursion: at most {} calls can be inside each other",
            crate::runtime::FRAMES
        ));
    }
    if code == "KS_TYPE"
        && let Some((a, b)) = UNORDERED.take()
    {
        return Some(format!(
            "A key cannot be ordered ({a} and {b}). Give every item the same kind of key: a \
             number, a text, a date or a list of these, such as fn(x) => [x.name, x.age]"
        ));
    }
    (code == CODE).then(|| {
        let most = pool().budget / MB;
        format!("The program needs more than its {most} MB. Give it more with --memory")
    })
}

/// Whether a program runs on this thread.
pub fn entered() -> bool {
    OWN.get().entered
}

/// Whether the program may take `bytes` more. It takes nothing yet.
pub fn ask(bytes: usize) -> Result<(), &'static str> {
    if left() > bytes as isize {
        return check();
    }
    adopt(bytes as isize);
    let found = check();
    adopt(-(bytes as isize));
    found
}

/// Makes the next check ask [`crate::room::late`].
pub fn halt() {
    let mut own = OWN.get();
    if own.entered {
        own.grant(own.granted - SPENT);
        OWN.set(own);
    }
}

#[cold]
#[inline(never)]
fn more() -> Result<(), &'static str> {
    crate::room::late()?;
    let mut own = OWN.get();
    // The compiler and the editor use the same functions outside a run.
    if !own.entered {
        return Ok(());
    }
    crate::meter::settle();
    let enough = !own.failed && own.took() <= own.cap && borrow_or_wait(&mut own);
    if enough {
        own.trim();
    }
    if !enough && !own.failed {
        own.failed = true;
        own.grant(own.granted - SPENT);
    }
    OWN.set(own);
    if enough { Ok(()) } else { Err(CODE) }
}

/// A request that finds no memory waits for another to end, as long as its own
/// deadline allows and it could fit at all. When all of them would wait, one
/// that has borrowed gives way to the oldest, the youngest first.
fn borrow_or_wait(own: &mut Own) -> bool {
    let mut pool = pool();
    loop {
        let done = borrow(&mut pool, own);
        let Some((turn, until)) = own.turn else {
            return done;
        };
        if done {
            pool.mark(turn, State::Runs);
            return true;
        }
        let beside = beside();
        let most = pool.share(beside) + pool.lane(beside) + pool.common(beside);
        if own.took() > most {
            return false;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || !pool.wait(turn, own.lent) || pool.gives_way(turn) {
            pool.mark(turn, State::Leaves);
            // With no other and next to nothing beside it, it is too large and
            // another try is no use.
            WAITED.set(pool.turns.len() > 1 || beside > pool.budget as isize / 8);
            return false;
        }
        // What is kept beside the runs changes without a notice.
        pool = FREED
            .wait_timeout(pool, left.min(STUCK))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

fn borrow(pool: &mut Pool, own: &mut Own) -> bool {
    let new = pool.budget == 0;
    pool.look_up();
    pool.look();
    let mut others = beside();
    if new && own.guaranteed {
        pool.promised -= own.share;
        pool.running -= 1;
        own.share = pool.share(others);
        pool.promised += own.share;
        pool.running += 1;
    }
    let took = own.took();
    let over = took - own.share - own.lent - own.lane;
    let first = own
        .turn
        .is_some_and(|(turn, _)| pool.turns.first().is_some_and(|first| first.0 == turn));
    let kept = own.lane;
    let lane = |pool: &Pool, others| {
        if first {
            (pool.lane(others) - kept).max(0)
        } else {
            0
        }
    };
    // What the process really has never lies, whoever a block was charged to.
    // A run inside its own share is not the first to stop, and one that has
    // next to nothing never does.
    let most = match took {
        // Alone it is the only one that could: a long run loses count of a few
        // hundred bytes for each program it starts.
        _ if took <= SHARE as isize && pool.workers > 1 => isize::MAX / 2,
        _ if took <= own.share => pool.budget as isize - RESERVE as isize,
        _ => pool.room(0),
    };
    let short = |pool: &Pool, others, more| {
        crate::meter::held().0 + pool.slack + more > most
            || over > 0 && over + more > pool.free(others).max(0) + lane(pool, others)
    };
    if short(pool, others, 0) {
        // What is kept only to save time goes first.
        aside(crate::slots::evict);
        crate::meter::trim();
        pool.look();
        others = beside();
        // That takes a while, so it has to be worth it. A run that needs it at
        // every step would only crawl to its end.
        if short(pool, others, pool.budget as isize / 32) {
            return false;
        }
    }
    if over > 0 {
        let lent = (over + STEP).min(pool.free(others)).max(0);
        pool.lent += lent;
        own.lent += lent;
        if over > lent {
            own.lane += (over - lent + STEP).min(lane(pool, others));
        }
    }
    own.grant((own.share + own.lent + own.lane).min(took + STEP));
    true
}

/// For how long all requests wait before one gives way. Each looks at least this
/// often whether it can go on.
const STUCK: Duration = Duration::from_millis(100);

/// Of a request's time, what is left for its answer once it has waited.
const ANSWER: Duration = Duration::from_millis(500);

/// The run on this thread now answers a request that ends at `deadline`, and
/// may wait for memory until shortly before.
#[allow(dead_code)]
pub fn accepted(deadline: Instant) {
    let mut own = OWN.get();
    if own.entered && own.turn.is_none() {
        let mut pool = pool();
        pool.turn += 1;
        let turn = pool.turn;
        pool.turns.push((turn, State::Runs));
        drop(pool);
        own.turn = Some((turn, deadline.checked_sub(ANSWER).unwrap_or(deadline)));
        OWN.set(own);
    }
}

thread_local! {
    static WAITED: Cell<bool> = const { Cell::new(false) };
}

/// Whether the last run here ended because its wait for memory did.
#[allow(dead_code)]
pub fn waited() -> bool {
    WAITED.take()
}

/// Whether the process has no room for one more request, so that a worker
/// should leave it where it is for a while. Kept values go first.
#[allow(dead_code)]
pub fn full() -> bool {
    #[cfg(test)]
    if SHORT.get() {
        return true;
    }
    let short = || {
        let pool = pool();
        pool.short(beside())
    };
    short() && {
        aside(crate::slots::evict);
        short()
    }
}

#[cfg(test)]
thread_local! {
    /// What a test says of the memory.
    pub static SHORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether there is room for `bytes` more beside the runs, such as an answer
/// one thread fetches for another.
#[allow(dead_code)]
pub fn fits(bytes: usize) -> bool {
    let mut pool = pool();
    pool.look_up();
    bytes as isize <= pool.free(beside())
}

/// The most one thing beside the runs may keep, such as a cache or what has
/// arrived and waits, so it never crowds them out.
#[allow(dead_code)]
pub fn part() -> usize {
    let mut pool = pool();
    pool.look_up();
    pool.budget / 8
}

/// Changes what is kept beside the runs, such as a cache. Neither what this
/// takes nor what it lets go of is this run's, or a run that replaces a kept
/// value again and again would seem to hold less and less.
#[allow(dead_code)]
pub fn aside<T>(change: impl FnOnce() -> T) -> T {
    let before = unspent();
    let result = change();
    adopt(unspent() - before);
    result
}

/// What a block of `bytes` counts for, but for what the allocator rounds up.
fn block(bytes: usize) -> isize {
    bytes as isize
        + if bytes > 0 {
            crate::meter::HEADER as isize
        } else {
            0
        }
}

/// Another thread made these `bytes` and this run holds them now.
#[allow(dead_code)]
pub fn received(bytes: usize) {
    adopt(block(bytes));
}

/// This run made these `bytes` and another thread frees them.
#[allow(dead_code)]
pub fn sent(bytes: usize) {
    adopt(-block(bytes));
}

/// Sets the budget from `--memory`, or from the container or machine.
#[allow(dead_code)] // A program without host calls takes no flags.
pub fn configure(value: Option<&str>) -> Result<(), &'static str> {
    let budget = match value {
        Some(text) => {
            let budget = size(text).ok_or(SETTING)?;
            // Above it the system would end the process instead.
            let most = limit().map(within).or_else(physical);
            if most.is_some_and(|most| budget > most) {
                return Err(SETTING);
            }
            budget
        }
        None => available(),
    };
    if budget < MIN {
        return Err(SETTING);
    }
    pool().set(budget);
    Ok(())
}

/// The one option of a built program without host calls. It ignores the rest,
/// except a limit that would not hold.
#[allow(dead_code)]
pub fn arguments(options: &[String]) -> Result<(), &'static str> {
    let options = match options {
        [flag, rest @ ..] if flag == "--gc-stats" => rest,
        all => all,
    };
    let Some((flag, rest)) = options.split_first() else {
        return Ok(());
    };
    match flag.as_str() {
        "--memory" => configure(Some(rest.first().map_or("", String::as_str))),
        "--deadline" | "--steps" => Err("KS_USAGE"),
        _ => Ok(()),
    }
}

/// How many of `wanted` workers the budget has room for, each with a program
/// of its own the size of this thread's. A built program is there only once, so
/// for its workers this keeps more free than they need.
#[allow(dead_code)]
pub fn workers(wanted: usize) -> usize {
    let mut pool = pool();
    pool.look_up();
    let program = beside() as usize;
    // Half of what is free is guaranteed.
    let each = program + RESERVE + 2 * SHARE;
    pool.workers = wanted.min(pool.budget / each).max(1);
    let budget = pool.budget;
    pool.set(budget);
    // Reading threads come and go beside the workers and share their pools.
    crate::meter::pools(pool.workers);
    pool.workers
}

/// How much of its stack a run may use. What it used stays with the process, so
/// all of them together get a sixteenth of the budget where that is enough.
#[allow(dead_code)]
pub fn stack() -> usize {
    pool().stack()
}

/// How many of them are there. The others' shares go to these.
#[allow(dead_code)]
pub fn started(count: usize) {
    pool().workers = count.max(1);
}

/// `64MB` or `2GB`, in powers of two like a container's own limit.
fn size(text: &str) -> Option<usize> {
    let (number, unit) = match text.strip_suffix("MB") {
        Some(number) => (number, MB),
        None => (text.strip_suffix("GB")?, 1024 * MB),
    };
    let count: usize = number.parse().ok()?;
    if count.to_string() != number {
        return None;
    }
    count.checked_mul(unit).filter(|n| *n <= MAX)
}

fn available() -> usize {
    if hidden() {
        return UNKNOWN;
    }
    match (limit(), physical()) {
        (Some(limit), _) => within(limit),
        (None, Some(all)) => DEFAULT.min(all / 2),
        // Every machine these systems run on has more than twice as much.
        (None, None) => DEFAULT,
    }
}

/// Whether a container's limit could be there without this process seeing it.
fn hidden() -> bool {
    cfg!(target_os = "linux")
        && (std::fs::read_to_string("/proc/self/cgroup").is_err()
            || std::fs::read_dir("/sys/fs/cgroup").map_or(true, |mut all| all.next().is_none()))
}

/// What of a container's limit is for the budget. A fifth, and at least 12 MB,
/// is for the program file, stacks, programs it starts and what the allocator
/// keeps.
fn within(limit: usize) -> usize {
    limit.saturating_sub((limit / 5).max(12 * MB))
}

/// The container's limit, if it is below the machine's memory.
fn limit() -> Option<usize> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let limits = groups.lines().filter_map(group);
    let lowest = limits
        .filter_map(|(root, path, file)| lowest(root, path, file))
        .min()?;
    (physical().is_none_or(|all| lowest < all)).then_some(lowest)
}

const VERSION_2: &str = "memory.max";

/// A container often sees a path outside its own view.
fn inside(path: &str) -> &str {
    if path.split('/').any(|part| part == "..") {
        ""
    } else {
        path.trim_end_matches('/')
    }
}

/// Where one line of `/proc/self/cgroup` keeps a memory limit: version 2,
/// then version 1.
fn group(line: &str) -> Option<(&'static str, &str, &'static str)> {
    let mut parts = line.splitn(3, ':').skip(1);
    let (kinds, path) = (parts.next()?, parts.next()?);
    if kinds.is_empty() {
        return Some(("/sys/fs/cgroup", path, VERSION_2));
    }
    kinds.split(',').any(|kind| kind == "memory").then_some((
        "/sys/fs/cgroup/memory",
        path,
        "memory.limit_in_bytes",
    ))
}

/// Each group is also held to the limits of those above it. A container often
/// sees only its own, at the root.
fn lowest(root: &str, path: &str, file: &str) -> Option<usize> {
    let mut path = inside(path);
    let mut lowest: Option<usize> = None;
    loop {
        let found = std::fs::read_to_string(format!("{root}{path}/{file}"))
            .ok()
            .and_then(|text| text.trim().parse().ok());
        lowest = lowest.into_iter().chain(found).min();
        let Some((above, _)) = path.rsplit_once('/') else {
            return lowest;
        };
        path = above;
    }
}

fn physical() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    let kilobytes: usize = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kilobytes.checked_mul(1024)
}

#[cfg(test)]
mod tests;
