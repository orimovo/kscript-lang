//! The system allocator, counting what each thread may still take. This is
//! the only unsafe code of KScript (docs/security.md, "Memory budget"): it
//! forwards every call unchanged and decides nothing. It never refuses an
//! allocation. The runtime asks `left` between operations and stops there.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

/// Charged for each block beside its size: the allocator's own header and
/// rounding.
const HEADER: usize = 16;

thread_local! {
    // Constant and without a destructor, so reading it never allocates and it
    // stays readable while a thread ends.
    static LEFT: Cell<isize> = const { Cell::new(0) };
}

pub struct Meter;

/// Bytes this thread may still take. Below zero it has taken too much.
#[inline(always)]
pub fn left() -> isize {
    LEFT.get()
}

/// Lets this thread take `bytes` more, or fewer when negative.
#[inline]
pub fn grant(bytes: isize) {
    LEFT.set(LEFT.get().wrapping_add(bytes));
}

// A layout's size is at most `isize::MAX`, so the casts keep their value.
#[inline(always)]
fn take(size: usize) {
    grant(-(size as isize) - HEADER as isize);
}

#[inline(always)]
fn give(size: usize) {
    grant(size as isize + HEADER as isize);
}

// SAFETY: every method passes its arguments to `System` unchanged and returns
// its result unchanged, so `System` upholds the contract of `GlobalAlloc` as
// long as the caller does. Counting touches one thread-local integer: it
// neither allocates nor panics.
unsafe impl GlobalAlloc for Meter {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        take(layout.size());
        // SAFETY: the caller's guarantees for `layout` are those of `System`.
        unsafe { System.alloc(layout) }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        take(layout.size());
        // SAFETY: as in `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    #[inline]
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        give(layout.size());
        // SAFETY: `block` came from `System`, through this type, with `layout`.
        unsafe { System.dealloc(block, layout) }
    }

    #[inline]
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as in `dealloc`, and the caller vouches for `size`.
        let moved = unsafe { System.realloc(block, layout, size) };
        // On failure the old block is still there.
        if !moved.is_null() {
            grant(layout.size() as isize - size as isize);
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static METER: Meter = Meter;

    fn taken<T>(work: impl FnOnce() -> T) -> (T, isize) {
        let before = left();
        let value = work();
        (value, before - left())
    }

    #[test]
    fn a_block_is_charged_while_it_lives() {
        let (block, cost) = taken(|| Vec::<u8>::with_capacity(1000));
        assert_eq!(cost, 1016);
        assert_eq!(taken(|| drop(block)).1, -1016);
        let (block, cost) = taken(|| vec![0u64; 100]);
        assert_eq!(cost, 816);
        assert_eq!(taken(|| drop(block)).1, -816);
    }

    #[test]
    fn a_resized_block_is_charged_its_new_size() {
        let (mut block, _) = taken(|| Vec::<u8>::with_capacity(100));
        assert_eq!(taken(|| block.reserve_exact(5000)).1, 4900);
        block.push(1);
        assert_eq!(taken(|| block.shrink_to_fit()).1, -4999);
        assert_eq!(block, [1]);
    }

    #[test]
    fn another_thread_has_its_own_count() {
        let (block, cost) = taken(|| {
            // Joining frees nothing of the block on this thread.
            std::thread::spawn(|| Vec::<u8>::with_capacity(1 << 20))
                .join()
                .unwrap()
        });
        assert!(cost < 1 << 16, "{cost}");
        // Whoever frees it is credited. The runtime moves the charge.
        assert!(taken(|| drop(block)).1 <= -(1 << 20));
    }

    #[test]
    fn a_grant_moves_the_count_alone() {
        assert_eq!(taken(|| grant(-64)).1, 64);
        assert_eq!(taken(|| grant(64)).1, -64);
    }
}
