//! Cancellable file reads for a group of independent entries, plan step 11
//! ([plan](../plans/plan-runtime.md), section 1). Compiled for tests only:
//! the reads of a `parallel` entry still run one after another.
//!
//! A group returns every text or none. A failure stops only the entries after
//! it, so whichever read finishes first, the one reported is the one reading in
//! order would have met. Only a deadline, which depends on time, can differ.
//! Every thread has ended
//! and every file is closed before the group returns.
use crate::system::{open_text, read_string};
use std::{
    io::{self, Read},
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    time::Instant,
};

type Checked<T> = Result<T, &'static str>;

/// Refused before the first file is opened. With the size limit of one read
/// this bounds what a group can hold.
pub const MAX_ENTRIES: usize = 16;
/// Threads beside the callers, across the process.
pub const MAX_HELPERS: usize = 3;
pub const CANCELLED: &str = "KS_CANCELLED";

/// What every group in the process shares.
#[derive(Default)]
pub struct Pool {
    helpers: AtomicUsize,
    open: AtomicUsize,
}

/// Gives its place back when dropped, on success, failure and panic alike.
struct Held<'a>(&'a AtomicUsize);
impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

impl Pool {
    fn helper(&self) -> Option<Held<'_>> {
        self.helpers
            .fetch_update(SeqCst, SeqCst, |n| (n < MAX_HELPERS).then_some(n + 1))
            .ok()
            .map(|_| Held(&self.helpers))
    }
    fn opened(&self) -> Held<'_> {
        self.open.fetch_add(1, SeqCst);
        Held(&self.open)
    }
    /// Helpers and open inputs. Both are zero between groups.
    pub fn in_use(&self) -> (usize, usize) {
        (self.helpers.load(SeqCst), self.open.load(SeqCst))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub code: &'static str,
    /// The entry that failed. None when the group was refused or cancelled.
    pub entry: Option<usize>,
    /// Later entries seen to fail by themselves, in order. Best effort: it
    /// depends on timing, and never lists one that was only stopped.
    pub others: Vec<(usize, &'static str)>,
}

// Asks before each bounded transfer. One transfer already inside the operating
// system finishes first, which is what the caller waits for.
struct Polled<'a, R> {
    input: R,
    stopped: &'a dyn Fn() -> bool,
}
impl<R: Read> Read for Polled<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if (self.stopped)() {
            return Err(io::Error::other(CANCELLED));
        }
        self.input.read(buffer)
    }
}

/// Reads granted files. `root` is the caller's read grant and `allowed` its
/// package's permission: without both, every name is denied as it is alone.
pub fn files(
    pool: &Pool,
    root: &Option<PathBuf>,
    allowed: bool,
    names: &[&str],
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<String>, Failure> {
    let root = root.clone().filter(|_| allowed);
    let open = |entry: usize| open_text(&root, names[entry], deadline);
    group(pool, names.len(), open, cancelled, deadline)
}

/// The caller reads too, so a busy pool only means reading in order.
fn group<R: Read>(
    pool: &Pool,
    count: usize,
    open: impl Fn(usize) -> Checked<R> + Sync,
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<String>, Failure> {
    let refused = |code| Failure {
        code,
        entry: None,
        others: Vec::new(),
    };
    if count > MAX_ENTRIES {
        return Err(refused(crate::runtime::LIMIT));
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(usize::MAX);
    // Remembered, so a caller that clears its flag early cannot turn a
    // stopped entry into a missing text.
    let latched = AtomicBool::new(false);
    let gave_up = || {
        if cancelled.load(SeqCst) {
            latched.store(true, SeqCst);
        }
        latched.load(SeqCst)
    };
    let read = |entry: usize| -> Option<Checked<String>> {
        let stopped = || gave_up() || failed.load(SeqCst) < entry;
        if stopped() {
            return None;
        }
        let result = open(entry).and_then(|input| {
            let _open = pool.opened();
            let input = Polled {
                input,
                stopped: &stopped,
            };
            read_string(input, None, deadline).map(|(text, _)| text)
        });
        if result.is_err() {
            // Its own error or the stop: a stopped entry is never the answer.
            if stopped() {
                return None;
            }
            failed.fetch_min(entry, SeqCst);
        }
        Some(result)
    };
    let work = || {
        let mut done = Vec::new();
        loop {
            let entry = next.fetch_add(1, SeqCst);
            if entry >= count {
                return done;
            }
            if let Some(result) = read(entry) {
                done.push((entry, result));
            }
        }
    };
    let mut done = std::thread::scope(|scope| {
        let mut helpers = Vec::new();
        while helpers.len() + 1 < count
            && let Some(held) = pool.helper()
        {
            let run = || {
                let _held = held;
                work()
            };
            // Fewer threads than allowed is slower, not a failure.
            match std::thread::Builder::new().spawn_scoped(scope, run) {
                Ok(helper) => helpers.push(helper),
                Err(_) => break,
            }
        }
        let mut done = work();
        for helper in helpers {
            done.extend(helper.join().expect("a read does not panic"));
        }
        done
    });
    // The caller gave up, whatever the entries met on the way.
    if gave_up() {
        return Err(refused(CANCELLED));
    }
    done.sort_unstable_by_key(|(entry, _)| *entry);
    let mut failures = done
        .iter()
        .filter_map(|(entry, result)| result.as_ref().err().map(|code| (*entry, *code)));
    if let Some((entry, code)) = failures.next() {
        return Err(Failure {
            code,
            entry: Some(entry),
            others: failures.collect(),
        });
    }
    Ok(done.into_iter().filter_map(|(_, r)| r.ok()).collect())
}

#[cfg(test)]
mod tests;
