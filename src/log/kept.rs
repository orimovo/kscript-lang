//! What a test logged, instead of a line on standard error. It holds for its
//! case, and for what the program of the project answers to it.
use crate::{
    gc::Shared as List,
    packed::{Packed, unpack},
    system::Checked,
    values::Val,
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, PoisonError},
};

/// The most entries that one case keeps.
const ENTRIES: usize = 10_000;

/// What one test file and the program it asks share. None outside a test.
pub(crate) type Shared = Arc<Mutex<Option<Vec<Packed>>>>;

thread_local! {
    static KEPT: RefCell<Shared> = RefCell::default();
}

fn with<T>(run: impl FnOnce(&mut Option<Vec<Packed>>) -> T) -> T {
    KEPT.with_borrow(|kept| run(&mut kept.lock().unwrap_or_else(PoisonError::into_inner)))
}

pub(crate) fn share() -> Shared {
    KEPT.with_borrow(Arc::clone)
}

/// Follows what another thread logs.
pub(crate) fn follow(shared: Shared) {
    KEPT.set(shared);
}

/// Before each case.
pub(crate) fn clear() {
    with(|kept| *kept = Some(Vec::new()));
}

/// Keeps an entry. False outside a test. A log never ends a program, so only a
/// test that reads too many entries is told.
pub(crate) fn log(entry: impl FnOnce() -> Option<Packed>) -> bool {
    with(|kept| {
        let Some(kept) = kept else {
            return false;
        };
        if kept.len() <= ENTRIES {
            kept.extend(entry());
        }
        true
    })
}

pub(crate) fn logged() -> Checked<Val> {
    with(|kept| {
        let entries = kept.as_ref().ok_or("KS_TEST_ONLY")?;
        if entries.len() > ENTRIES {
            return Err("KS_RESOURCE_LIMIT");
        }
        Ok(Val::List(List::new(entries.iter().map(unpack).collect())))
    })
}
