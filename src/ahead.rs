//! Reads ahead for `parallel { .. }`, plan step 11. The block still runs on
//! its caller, one entry after another, so values, failures, positions and
//! steps are those of the order written. Helper threads run later entries
//! early for their reads alone: what a helper computes is dropped, and the
//! caller takes each finished read instead of asking again. A read is claimed
//! once, by whichever thread gets to it first. Rules: docs/processes.md,
//! "Reading ahead".
use crate::{
    packed::{Packed, Room, unpack},
    system::{Checked, Reply},
    values::{MAX_BYTES, Val},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

/// Threads beside the callers, across the process. They stay until its run ends.
pub const HELPERS: usize = 3;
/// Entries of one block that a helper may run. Later ones wait for the caller.
const MAX_ENTRIES: usize = 16;
/// Read text one block may hold before its caller asks for it.
const MAX_HELD: usize = MAX_ENTRIES * MAX_BYTES;
/// What a helper may compute in one entry, beside the caller's own steps, and
/// never more than the caller has left.
const STEPS: usize = 100_000;
/// Bounds on the values copied to the helpers of one block.
const MAX_NODES: usize = 10_000;
const MAX_COPIED: usize = 256 * 1024;
/// How long a block that failed waits for its helpers to stop. Longer than a
/// provider has to acknowledge that (500 ms), so a silent one is ended first.
const GRACE: Duration = Duration::from_millis(750);
/// Never seen by a program: only a helper meets it, and its result is dropped.
const STOPPED: &str = "KS_CANCELLED";

/// Runs one body from an instruction, with these locals, until it stops.
pub type Run = dyn Fn(usize, usize, Vec<Val>) + Send + Sync;
type Inputs = Vec<(usize, Packed)>;
/// The operation and its text arguments.
type Request = (&'static str, Vec<String>);

enum Read {
    /// By the caller itself, or by a helper that has not finished.
    Claimed,
    Done(Request, Checked<Reply>),
}

#[derive(Default)]
struct State {
    /// The entry the caller is in, and the next one a helper would take.
    reached: usize,
    next: usize,
    inputs: Vec<Option<Inputs>>,
    /// By entry and position in it.
    reads: BTreeMap<(usize, usize), Read>,
    /// Bytes held or reserved in `reads`.
    held: usize,
    helpers: usize,
}

#[derive(Default)]
struct Block {
    state: Mutex<State>,
    changed: Condvar,
    stop: AtomicBool,
}

// Reads nobody asked for: this thread frees them, so it holds them first.
impl Drop for Block {
    fn drop(&mut self) {
        let state = self.state.get_mut().unwrap_or_else(|e| e.into_inner());
        crate::memory::received(state.held);
    }
}

impl Block {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take(&self) -> Option<(usize, Inputs)> {
        let mut state = self.state();
        while !self.stop.load(SeqCst) {
            let entry = state.next.max(state.reached + 1);
            let inputs = state.inputs.get_mut(entry)?.take();
            state.next = entry + 1;
            if let Some(inputs) = inputs {
                return Some((entry, inputs));
            }
        }
        None
    }
}

/// What this thread is doing.
#[derive(Default)]
enum Role {
    #[default]
    Idle,
    Caller(Place, Arc<Block>),
    Helper(Place, Arc<Block>),
}

struct Place {
    marker: usize,
    depth: usize,
    /// The block's instructions, first to last.
    range: (usize, usize),
    entry: usize,
    read: usize,
}

thread_local! {
    static ROLE: RefCell<Role> = RefCell::default();
}

pub fn helping() -> bool {
    ROLE.with_borrow(|role| matches!(role, Role::Helper(..)))
}

/// Asked wherever a deadline is, so a helper leaves its work as early.
pub fn stopped() -> bool {
    ROLE.with_borrow(|role| matches!(role, Role::Helper(_, block) if block.stop.load(SeqCst)))
}

/// The instruction before an entry, which pushes its key, or the one after
/// the last, which builds the record. `layout` is written by `arm.rs`.
pub fn mark(
    marker: &str,
    layout: &[usize],
    depth: usize,
    locals: &[Val],
    stack: &mut Vec<Val>,
    steps: usize,
    run: impl FnOnce() -> Option<Arc<Run>>,
) -> Result<Val, String> {
    let mut parts = marker.splitn(4, ':').skip(1);
    let mut number = || parts.next()?.parse::<usize>().ok();
    let (Some(id), Some(entry)) = (number(), number()) else {
        return Err("KS_INSTRUCTION".into());
    };
    let key = parts.next();
    let mine = |place: &Place| place.marker == id && place.depth == depth;
    let begin = ROLE.with_borrow_mut(|role| match role {
        // This helper's entry ends where the next one begins.
        Role::Helper(place, _) if mine(place) => Err(STOPPED),
        Role::Caller(place, block) if mine(place) && entry > 0 => {
            if key.is_some() {
                (place.entry, place.read) = (entry, 0);
                block.state().reached = entry;
            }
            Ok(false)
        }
        // A block inside an entry runs in order: its reads are the entry's.
        Role::Caller(..) | Role::Helper(..) => Ok(false),
        Role::Idle => Ok(entry == 0),
    })?;
    if key.is_none() {
        let ends = ROLE.with_borrow(|role| matches!(role, Role::Caller(place, _) if mine(place)));
        if ends {
            finish();
        }
        return crate::runtime::map(stack, entry);
    }
    if begin && let Some(run) = run() {
        start(id, layout, depth, locals, steps, run);
    }
    Ok(Val::Str(key.unwrap_or_default().into()))
}

fn start(
    marker: usize,
    layout: &[usize],
    depth: usize,
    locals: &[Val],
    steps: usize,
    run: Arc<Run>,
) {
    let &[body, slots, end, count, ref rest @ ..] = layout else {
        return;
    };
    if crate::gc::measuring() {
        return;
    }
    let Some(lent) = crate::system::lend(steps.min(STEPS)) else {
        return;
    };
    // Each entry: its first instruction, whether it reads, and the locals it uses.
    let mut entries = Vec::new();
    let mut rest = rest;
    while let &[pc, reads, size, ref tail @ ..] = rest {
        let Some((used, tail)) = tail.split_at_checked(size) else {
            return;
        };
        entries.push((pc, reads == 1, used));
        rest = tail;
    }
    if entries.len() != count {
        return;
    }
    let wanted = entries.iter().skip(1).filter(|entry| entry.1).count();
    let helpers = Pool::reserve(wanted);
    if helpers == 0 {
        return;
    }
    let mut room = Room::new(MAX_NODES, MAX_COPIED);
    let mut inputs = vec![None];
    for &(_, reads, used) in entries.iter().take(MAX_ENTRIES).skip(1) {
        let mut copy = || {
            used.iter()
                .map(|&slot| Some((slot, room.pack(locals.get(slot)?, 0)?)))
                .collect::<Option<Inputs>>()
        };
        inputs.push(if reads { copy() } else { None });
    }
    if inputs.iter().all(Option::is_none) {
        Pool::release(helpers);
        return;
    }
    // The helpers free these.
    crate::memory::sent(room.used());
    let block = Arc::new(Block {
        state: Mutex::new(State {
            next: 1,
            inputs,
            helpers,
            ..State::default()
        }),
        changed: Condvar::new(),
        stop: AtomicBool::new(false),
    });
    let range = (entries[0].0, end);
    let starts: Arc<[usize]> = entries.iter().map(|entry| entry.0).collect();
    for _ in 0..helpers {
        let (block, run, starts, lent) = (block.clone(), run.clone(), starts.clone(), lent.clone());
        Pool::submit(Job {
            block: block.clone(),
            work: Box::new(move || {
                crate::system::borrow(lent);
                while let Some((entry, inputs)) = block.take() {
                    let mut locals = vec![Val::Null; slots];
                    for (slot, value) in &inputs {
                        locals[*slot] = unpack(value);
                    }
                    let place = Place {
                        marker,
                        depth: 0,
                        range,
                        entry,
                        read: 0,
                    };
                    ROLE.set(Role::Helper(place, block.clone()));
                    run(body, starts[entry], locals);
                }
            }),
        });
    }
    let place = Place {
        marker,
        depth,
        range,
        entry: 0,
        read: 0,
    };
    ROLE.set(Role::Caller(place, block));
}

/// Ends this thread's block, if it is in one: helpers are told to stop, and
/// have when this returns. One that cannot within the grace time, such as in
/// a connection attempt, keeps its place in the pool until its deadline.
pub fn finish() {
    let Role::Caller(_, block) = ROLE.with_borrow_mut(|role| match role {
        Role::Caller(..) => std::mem::take(role),
        _ => Role::Idle,
    }) else {
        return;
    };
    block.stop.store(true, SeqCst);
    block.changed.notify_all();
    let until = Instant::now() + GRACE;
    let mut state = block.state();
    while state.helpers > 0 {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        state = wait(&block, state, left);
    }
}

/// A handler goes on at this instruction. Outside the block, that ends it.
pub fn caught(depth: usize, pc: usize) {
    let left = ROLE.with_borrow(|role| match role {
        Role::Caller(place, _) => {
            depth < place.depth
                || depth == place.depth && !(place.range.0..=place.range.1).contains(&pc)
        }
        _ => false,
    });
    if left {
        finish();
    }
}

fn wait<'a>(
    block: &'a Block,
    state: MutexGuard<'a, State>,
    left: Duration,
) -> MutexGuard<'a, State> {
    match block.changed.wait_timeout(state, left) {
        Ok((state, _)) => state,
        Err(e) => e.into_inner().0,
    }
}

fn request(name: &str, args: &[Val]) -> Option<Request> {
    let name = crate::system::AHEAD.into_iter().find(|n| *n == name)?;
    let text = |value: &Val| match value {
        Val::Str(text) => Some(text.to_string()),
        _ => None,
    };
    let number = |value: &Val| match value {
        Val::Int(number) => Some(number.to_string()),
        Val::Null => Some(String::new()),
        _ => None,
    };
    let args = match args {
        [Val::List(fields)] => fields.iter().map(text).collect::<Option<_>>()?,
        // Part of a file.
        [file, from, length] => vec![text(file)?, number(from)?, number(length)?],
        [value] => vec![text(value)?],
        _ => return None,
    };
    Some((name, args))
}

/// One read of an entry. `ready` prepares a helper's own channel, before it
/// claims anything. `run` asks for the read itself.
pub fn read(
    name: &str,
    args: &[Val],
    deadline: Instant,
    ready: impl FnOnce() -> bool,
    run: impl FnOnce() -> Checked<Reply>,
) -> Checked<Reply> {
    let found = ROLE.with_borrow_mut(|role| match role {
        Role::Idle => None,
        Role::Caller(place, block) | Role::Helper(place, block) => {
            let at = (place.entry, place.read);
            place.read += 1;
            Some((at, block.clone()))
        }
    });
    let Some((at, block)) = found else {
        return run();
    };
    if helping() {
        help(&block, at, name, args, ready, run)
    } else {
        collect(&block, at, name, args, deadline, run)
    }
}

fn collect(
    block: &Block,
    at: (usize, usize),
    name: &str,
    args: &[Val],
    deadline: Instant,
    run: impl FnOnce() -> Checked<Reply>,
) -> Checked<Reply> {
    let mut state = block.state();
    loop {
        match state.reads.get(&at) {
            None => break,
            Some(Read::Claimed) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err("KS_TIMEOUT");
                }
                state = wait(block, state, left);
            }
            Some(Read::Done(..)) => {
                let Some(Read::Done(asked, reply)) = state.reads.remove(&at) else {
                    break;
                };
                let bytes = size(&asked, &reply);
                state.held = state.held.saturating_sub(bytes);
                crate::memory::received(bytes);
                // The same entry with the same values asks the same thing.
                // Nothing else may answer it.
                if request(name, args).as_ref() == Some(&asked) {
                    return reply;
                }
                break;
            }
        }
    }
    state.reads.insert(at, Read::Claimed);
    drop(state);
    run()
}

fn help(
    block: &Block,
    at: (usize, usize),
    name: &str,
    args: &[Val],
    ready: impl FnOnce() -> bool,
    run: impl FnOnce() -> Checked<Reply>,
) -> Checked<Reply> {
    let asked = request(name, args).ok_or(STOPPED)?;
    // A channel that does not start is no answer: the caller has its own.
    if !ready() {
        return Err(STOPPED);
    }
    let mut state = block.state();
    // The caller is already here, or has not collected enough.
    if stopped() || state.reads.contains_key(&at) || state.held + MAX_BYTES > MAX_HELD {
        return Err(STOPPED);
    }
    if !crate::memory::fits(MAX_BYTES) {
        return Err(STOPPED);
    }
    state.held += MAX_BYTES;
    state.reads.insert(at, Read::Claimed);
    drop(state);
    // Gives the claim up if the read panics.
    let claim = Claim(block, at);
    let reply = run();
    std::mem::forget(claim);
    let mut state = block.state();
    state.held -= MAX_BYTES;
    // What a helper does not do is no answer: the caller reads it itself.
    if stopped() || matches!(reply, Err(STOPPED)) {
        state.reads.remove(&at);
    } else {
        let bytes = size(&asked, &reply);
        crate::memory::sent(bytes);
        state.held += bytes;
        state.reads.insert(at, Read::Done(asked, reply.clone()));
    }
    drop(state);
    block.changed.notify_all();
    reply
}

struct Claim<'a>(&'a Block, (usize, usize));
impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.held -= MAX_BYTES;
        state.reads.remove(&self.1);
        drop(state);
        self.0.changed.notify_all();
    }
}

fn size(asked: &Request, reply: &Checked<Reply>) -> usize {
    asked.1.iter().map(String::len).sum::<usize>() + reply.as_ref().map_or(0, Reply::size)
}

struct Job {
    block: Arc<Block>,
    work: Box<dyn FnOnce() + Send>,
}

/// Reserved before a job is made, so none ever waits for a thread.
struct Pool {
    threads: usize,
    busy: usize,
    jobs: VecDeque<Job>,
    closing: bool,
}
static POOL: Mutex<Pool> = Mutex::new(Pool {
    threads: 0,
    busy: 0,
    jobs: VecDeque::new(),
    closing: false,
});
static WORK: Condvar = Condvar::new();
static CLOSED: Condvar = Condvar::new();

impl Pool {
    fn get() -> MutexGuard<'static, Pool> {
        POOL.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn reserve(wanted: usize) -> usize {
        let mut pool = Self::get();
        let got = wanted.min(HELPERS - pool.busy);
        while pool.threads < pool.busy + got {
            // Fewer threads than allowed is slower, not a failure.
            let thread = std::thread::Builder::new().stack_size(crate::runtime::STACK);
            if thread.spawn(serve).is_err() {
                break;
            }
            pool.threads += 1;
        }
        let got = got.min(pool.threads - pool.busy);
        pool.busy += got;
        got
    }

    fn release(helpers: usize) {
        Self::get().busy -= helpers;
    }

    fn submit(job: Job) {
        Self::get().jobs.push_back(job);
        WORK.notify_one();
    }
}

/// At the end of a run: helpers at rest end, and their providers with them.
pub fn close() {
    let until = Instant::now() + GRACE;
    let mut pool = Pool::get();
    if pool.threads == 0 {
        return;
    }
    pool.closing = true;
    WORK.notify_all();
    while pool.threads > pool.busy {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        pool = match CLOSED.wait_timeout(pool, left) {
            Ok((pool, _)) => pool,
            Err(e) => e.into_inner().0,
        };
    }
    pool.closing = false;
}

fn serve() {
    loop {
        let mut pool = Pool::get();
        let job = loop {
            match pool.jobs.pop_front() {
                Some(job) => break job,
                // Never one that a block has reserved.
                None if pool.closing && pool.threads > pool.busy => {
                    crate::system::end_help();
                    pool.threads -= 1;
                    CLOSED.notify_all();
                    return;
                }
                None => pool = WORK.wait(pool).unwrap_or_else(|e| e.into_inner()),
            }
        };
        drop(pool);
        let _ = catch_unwind(AssertUnwindSafe(job.work));
        ROLE.set(Role::Idle);
        crate::system::give_back();
        // The place is free before the block is told, so a block that has
        // ended leaves nothing in use.
        Pool::release(1);
        job.block.state().helpers -= 1;
        job.block.changed.notify_all();
    }
}

/// Helpers at work. Zero between blocks.
#[cfg(test)]
pub fn busy() -> usize {
    Pool::get().busy
}

#[cfg(test)]
mod tests;
