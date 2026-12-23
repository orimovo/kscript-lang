//! The one memory budget of a process (docs/security.md, "Memory budget").
//! `meter` counts what every thread takes. This lends each running program a
//! part of the budget and stops the one that asks for more than there is.
//! Std alone, because standalone programs compile this file.
use crate::meter::{grant, left};
use std::{
    cell::Cell,
    marker::PhantomData,
    sync::{Mutex, MutexGuard, PoisonError},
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
const SHARE: usize = MB;
/// How much is borrowed at a time.
const STEP: isize = 256 * 1024;
/// Taken from a failed run, so its next check fails too.
const SPENT: isize = isize::MAX / 4;

struct Pool {
    /// Zero until it is looked up.
    budget: usize,
    workers: usize,
    /// Runs with a guaranteed share.
    running: usize,
    /// What the threads held when their last run began: the program, caches.
    base: isize,
    /// Borrowed from the common part.
    lent: isize,
    /// Held between threads, also out of the common part.
    shelf: isize,
}

static POOL: Mutex<Pool> = Mutex::new(Pool {
    budget: 0,
    workers: 1,
    running: 0,
    base: 0,
    lent: 0,
    shelf: 0,
});

fn pool() -> MutexGuard<'static, Pool> {
    POOL.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pool {
    /// What each run is guaranteed, and what they all borrow from.
    fn parts(&self) -> (isize, isize) {
        let kept = self.base.max(0) as usize + RESERVE * self.workers;
        let free = self.budget.saturating_sub(kept);
        let common = if self.workers == 1 {
            free / 4
        } else {
            free / 2
        };
        let share = (free - common) / self.workers;
        (share as isize, common as isize)
    }

    fn free(&self) -> isize {
        self.parts().1 - self.lent - self.shelf
    }
}

/// This thread's side. `lease - left()` is what it holds.
#[derive(Clone, Copy)]
struct Own {
    lease: isize,
    base: isize,
    share: isize,
    lent: isize,
    entered: bool,
    guaranteed: bool,
    failed: bool,
}

thread_local! {
    static OWN: Cell<Own> = const {
        Cell::new(Own {
            lease: 0,
            base: 0,
            share: 0,
            lent: 0,
            entered: false,
            guaranteed: false,
            failed: false,
        })
    };
}

impl Own {
    fn held(&self) -> isize {
        self.lease - left()
    }

    fn lease(&mut self, to: isize) {
        grant(to - self.lease);
        self.lease = to;
    }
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
    let held = own.held();
    let mut pool = pool();
    pool.base += held - own.base;
    own.base = held;
    own.entered = true;
    // More runs than workers, such as an editor's: the extra ones borrow.
    own.guaranteed = !helper && pool.running < pool.workers;
    pool.running += usize::from(own.guaranteed);
    own.share = match (own.guaranteed, pool.budget) {
        (false, _) => 0,
        (true, 0) => FREE,
        (true, _) => pool.parts().0,
    };
    drop(pool);
    own.lease(held + own.share);
    OWN.set(own);
    Some(Run(PhantomData))
}

impl Drop for Run {
    fn drop(&mut self) {
        let mut own = OWN.get();
        let mut pool = pool();
        pool.running -= usize::from(own.guaranteed);
        pool.lent -= own.lent;
        drop(pool);
        own.lease(own.held());
        (own.lent, own.entered, own.failed) = (0, false, false);
        OWN.set(own);
    }
}

/// Why a run ended. What stops inside an operation can surface as another
/// failure of it, such as text that did not parse.
#[cold]
pub fn cause(code: String) -> String {
    if OWN.get().failed { CODE.into() } else { code }
}

/// Asked after every operation of a program, and inside those that build many
/// values.
#[inline(always)]
pub fn check() -> Result<(), &'static str> {
    if left() < 0 { more() } else { Ok(()) }
}

#[cold]
#[inline(never)]
fn more() -> Result<(), &'static str> {
    let mut own = OWN.get();
    // The compiler and the editor use the same functions outside a run.
    if !own.entered {
        return Ok(());
    }
    let borrowed = !own.failed && borrow(&mut own);
    if !borrowed && !own.failed {
        own.failed = true;
        own.lease(own.lease - SPENT);
    }
    OWN.set(own);
    if borrowed { Ok(()) } else { Err(CODE) }
}

fn borrow(own: &mut Own) -> bool {
    let mut pool = pool();
    if pool.budget == 0 {
        pool.budget = available();
        if own.guaranteed {
            own.share = pool.parts().0;
        }
    }
    let over = own.held() - own.base - own.share - own.lent;
    if over > 0 {
        let free = pool.free();
        if over > free {
            return false;
        }
        let lent = (over + STEP).min(free);
        pool.lent += lent;
        own.lent += lent;
    }
    drop(pool);
    own.lease(own.base + own.share + own.lent);
    true
}

/// Keeps room for `bytes` that one thread will make and another take. Without
/// this, whoever takes them would hold them uncounted.
#[allow(dead_code)]
pub fn reserve(bytes: usize) -> bool {
    let mut pool = pool();
    if pool.budget == 0 {
        pool.budget = available();
    }
    let fits = bytes as isize <= pool.free();
    if fits {
        pool.shelf += bytes as isize;
    }
    fits
}

/// This thread made `bytes` of what it reserved and no longer holds them.
#[allow(dead_code)]
pub fn put(reserved: usize, bytes: usize) {
    pool().shelf += bytes as isize - reserved as isize;
    grant(bytes as isize);
}

/// This thread now holds `bytes` that were put.
#[allow(dead_code)]
pub fn take(bytes: usize) {
    pool().shelf -= bytes as isize;
    grant(-(bytes as isize));
}

/// Sets the budget from `--memory`, or from the container or machine.
#[allow(dead_code)] // A program without host calls takes no flags.
pub fn configure(value: Option<&str>) -> Result<(), &'static str> {
    let budget = match value {
        Some(text) => {
            let budget = size(text).ok_or(SETTING)?;
            // Above it the system would end the process instead.
            if limit().or_else(physical).is_some_and(|most| budget > most) {
                return Err(SETTING);
            }
            budget
        }
        None => available(),
    };
    if budget < MIN {
        return Err(SETTING);
    }
    pool().budget = budget;
    Ok(())
}

/// The one flag of a built program without host calls. It ignores the rest.
#[allow(dead_code)]
pub fn arguments() -> Result<(), &'static str> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|flag| flag != "--memory") {
        return Ok(());
    }
    let value = args.next().and_then(|v| v.into_string().ok());
    configure(Some(value.as_deref().unwrap_or_default()))
}

/// How many of `wanted` workers the budget has room for, each with a program
/// of its own the size of this thread's.
#[allow(dead_code)]
pub fn workers(wanted: usize) -> usize {
    let mut pool = pool();
    if pool.budget == 0 {
        pool.budget = available();
    }
    let program = OWN.get().held().max(0) as usize;
    // Half of what is free is guaranteed.
    let each = program + RESERVE + 2 * SHARE;
    pool.workers = wanted.min(pool.budget / each).max(1);
    pool.workers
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
    match (limit(), physical()) {
        // The rest is for the program file, stacks and the allocator.
        (Some(limit), _) => limit / 5 * 4,
        (None, Some(all)) => DEFAULT.min(all / 2),
        // Every machine these systems run on has more than twice as much.
        (None, None) => DEFAULT,
    }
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

/// Where one line of `/proc/self/cgroup` keeps a memory limit: version 2,
/// then version 1.
fn group(line: &str) -> Option<(&'static str, &str, &'static str)> {
    let mut parts = line.splitn(3, ':').skip(1);
    let (kinds, path) = (parts.next()?, parts.next()?);
    if kinds.is_empty() {
        return Some(("/sys/fs/cgroup", path, "memory.max"));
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
    let mut path = if path.split('/').any(|part| part == "..") {
        ""
    } else {
        path.trim_end_matches('/')
    };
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
