//! The system allocator, counting what the process holds and what each run may
//! still take. This is the only unsafe code of KScript (docs/security.md,
//! "Memory budget"): it forwards every call unchanged, decides nothing and
//! never refuses an allocation. The runtime asks `left` between operations and
//! stops there.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::atomic::{AtomicIsize, Ordering::Relaxed},
};

/// Charged for each block beside its size: the allocator's own header and
/// rounding.
pub const HEADER: usize = 16;
/// Taken from a run when the process passes its ceiling, so its next look at
/// `left` finds nothing.
const TRIP: isize = isize::MAX / 8;

/// What the process holds. Exact whenever no run is under way, and otherwise
/// off by at most one batch for each run.
static HELD: AtomicIsize = AtomicIsize::new(0);
/// The part of it that runs under way took since they began.
static RUNS: AtomicIsize = AtomicIsize::new(0);
static CEILING: AtomicIsize = AtomicIsize::new(isize::MAX);

struct Count {
    left: Cell<isize>,
    pending: Cell<isize>,
    /// Zero outside a run: every change goes to the total at once, so a
    /// thread leaves nothing uncounted when it ends.
    batch: Cell<usize>,
    tripped: Cell<bool>,
}

thread_local! {
    // Constant and without a destructor, so reading it never allocates and it
    // stays readable while a thread ends.
    static COUNT: Count = const {
        Count {
            left: Cell::new(0),
            pending: Cell::new(0),
            batch: Cell::new(0),
            tripped: Cell::new(false),
        }
    };
}

impl Count {
    #[inline(always)]
    fn add(&self, bytes: isize) {
        self.left.set(self.left.get().wrapping_sub(bytes));
        let pending = self.pending.get().wrapping_add(bytes);
        self.pending.set(pending);
        if pending.unsigned_abs() > self.batch.get() {
            self.flush();
        }
    }

    #[cold]
    fn flush(&self) {
        let bytes = self.pending.replace(0);
        let held = HELD.fetch_add(bytes, Relaxed).wrapping_add(bytes);
        if self.batch.get() == 0 {
            return;
        }
        RUNS.fetch_add(bytes, Relaxed);
        if held > CEILING.load(Relaxed) && !self.tripped.replace(true) {
            self.left.set(self.left.get().wrapping_sub(TRIP));
        }
    }
}

/// Bytes this run may still take. Below zero it has taken too much, or the
/// process has.
#[inline(always)]
pub fn left() -> isize {
    COUNT.with(|count| count.left.get())
}

/// Lets this run take `bytes` more, or fewer when negative.
pub fn grant(bytes: isize) {
    COUNT.with(|count| count.left.set(count.left.get().wrapping_add(bytes)));
}

/// A run begins on this thread and may take `bytes`. The total learns of its
/// changes once they pass `batch`.
pub fn begin(bytes: isize, batch: usize) {
    COUNT.with(|count| {
        count.left.set(bytes);
        count.batch.set(batch);
    });
}

/// The run ends. `net` is what it took and did not give back.
pub fn end(net: isize) {
    COUNT.with(|count| {
        count.flush();
        count.batch.set(0);
        count.tripped.set(false);
    });
    RUNS.fetch_sub(net, Relaxed);
}

/// This run now holds `bytes` another thread made, or with a negative number
/// gave them away. The process holds as much as before.
pub fn adopt(bytes: isize) {
    COUNT.with(|count| {
        if count.batch.get() > 0 {
            count.left.set(count.left.get().wrapping_sub(bytes));
            RUNS.fetch_add(bytes, Relaxed);
        }
    });
}

/// Whether the process passed its ceiling since this was last asked.
pub fn tripped() -> bool {
    COUNT.with(|count| {
        let tripped = count.tripped.replace(false);
        if tripped {
            count.left.set(count.left.get().wrapping_add(TRIP));
        }
        tripped
    })
}

/// Runs are told once the process holds more than this.
pub fn ceiling(bytes: isize) {
    CEILING.store(bytes, Relaxed);
}

/// What the process holds, and how much of it belongs to runs under way.
pub fn held() -> (isize, isize) {
    (HELD.load(Relaxed), RUNS.load(Relaxed))
}

pub struct Meter;

impl Meter {
    // A block's size is at most `isize::MAX`. Wrapping keeps even a wrong one
    // from panicking inside the allocator.
    #[inline(always)]
    fn took(block: *mut u8, size: usize) -> *mut u8 {
        if !block.is_null() {
            COUNT.with(|count| count.add(size.wrapping_add(HEADER) as isize));
        }
        block
    }
}

// SAFETY: every method passes its arguments to `System` unchanged and returns
// its result unchanged, so `System` upholds the contract of `GlobalAlloc` as
// long as the caller does. Counting touches one thread-local without a
// destructor and three atomics: it neither allocates nor panics.
unsafe impl GlobalAlloc for Meter {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's guarantees for `layout` are those of `System`.
        Self::took(unsafe { System.alloc(layout) }, layout.size())
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as in `alloc`.
        Self::took(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }

    #[inline]
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: `block` came from `System`, through this type, with `layout`.
        unsafe { System.dealloc(block, layout) };
        COUNT.with(|count| count.add((layout.size().wrapping_add(HEADER) as isize).wrapping_neg()));
    }

    #[inline]
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as in `dealloc`, and the caller vouches for `size`.
        let moved = unsafe { System.realloc(block, layout, size) };
        // On failure the old block is still there.
        if !moved.is_null() {
            COUNT.with(|count| count.add((size as isize).wrapping_sub(layout.size() as isize)));
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    #[global_allocator]
    static METER: Meter = Meter;

    // The totals belong to the process, so one test at a time.
    static ONE: Mutex<()> = Mutex::new(());
    fn alone() -> MutexGuard<'static, ()> {
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn taken<T>(work: impl FnOnce() -> T) -> (T, isize) {
        let before = left();
        let value = work();
        (value, before - left())
    }

    #[test]
    fn a_block_is_charged_while_it_lives() {
        let _alone = alone();
        let (block, cost) = taken(|| Vec::<u8>::with_capacity(1000));
        assert_eq!(cost, 1016);
        assert_eq!(taken(|| drop(block)).1, -1016);
        let (block, cost) = taken(|| vec![0u64; 100]);
        assert_eq!(cost, 816);
        assert_eq!(taken(|| drop(block)).1, -816);
    }

    #[test]
    fn a_resized_block_is_charged_its_new_size() {
        let _alone = alone();
        let (mut block, _) = taken(|| Vec::<u8>::with_capacity(100));
        assert_eq!(taken(|| block.reserve_exact(5000)).1, 4900);
        block.push(1);
        assert_eq!(taken(|| block.shrink_to_fit()).1, -4999);
        assert_eq!(block, [1]);
    }

    const BIG: isize = 1 << 24;

    #[test]
    fn the_total_is_right_whichever_thread_frees() {
        let _alone = alone();
        let (before, _) = held();
        for _ in 0..20 {
            let block = std::thread::spawn(|| Vec::<u8>::with_capacity(BIG as usize))
                .join()
                .unwrap();
            assert!(held().0 - before > BIG / 2);
            drop(block);
        }
        assert!((held().0 - before).abs() < 1 << 20);
    }

    #[test]
    fn a_run_is_told_when_the_process_holds_too_much() {
        let _alone = alone();
        ceiling(held().0 + BIG);
        begin(8 * BIG, 1024);
        let start = left();
        let small = vec![1u8; 4096];
        assert!(left() > 0 && !tripped());
        let large = vec![1u8; 2 * BIG as usize];
        assert!(left() < 0);
        assert!(tripped() && !tripped());
        // Only what it took is gone.
        let net = start - left();
        assert_eq!(net, 4096 + 2 * BIG + 32);
        assert_eq!(held().1, net, "flushed");
        drop((small, large));
        ceiling(isize::MAX);
        tripped();
        end(start - left());
        assert_eq!(held().1, 0);
    }

    #[test]
    fn adopted_bytes_belong_to_the_run_alone() {
        let _alone = alone();
        begin(0, 1024);
        let before = held().0;
        adopt(100);
        assert_eq!((left(), held().1), (-100, 100));
        adopt(-100);
        assert_eq!(left(), 0);
        assert!((held().0 - before).abs() < 1 << 16);
        end(0);
        // Outside a run there is nothing to move.
        assert_eq!(taken(|| adopt(5)).1, 0);
    }
}
