//! The clock and the random values that a test sets. They hold for its case,
//! and for what the program of the project answers to it.
use crate::{
    domain::Domain,
    gc::Shared as List,
    packed::{Packed, unpack},
    sha256,
    system::Checked,
    values::Val,
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

#[derive(Default)]
pub(crate) struct Fixed {
    /// Milliseconds since 1970 began, and the minutes the place is ahead.
    clock: Option<(i64, i16)>,
    /// The seed, and how many blocks it gave.
    random: Option<(String, u64)>,
    /// The last sorted ID, which the next one is greater than.
    last: u128,
    /// What was logged. Without a test there is none, and it is written.
    logged: Option<Vec<Packed>>,
}

/// The most entries that one case keeps.
const ENTRIES: usize = 10_000;

/// What one test file and the program it asks share.
pub(crate) type Shared = Arc<Mutex<Fixed>>;

thread_local! {
    static FIXED: RefCell<Shared> = RefCell::default();
}

fn with<T>(run: impl FnOnce(&mut Fixed) -> T) -> T {
    FIXED.with_borrow(|fixed| {
        let mut held: MutexGuard<Fixed> = fixed.lock().unwrap_or_else(PoisonError::into_inner);
        run(&mut held)
    })
}

pub(crate) fn share() -> Shared {
    FIXED.with_borrow(Arc::clone)
}

/// Follows what another thread sets.
pub(crate) fn follow(shared: Shared) {
    FIXED.set(shared);
}

/// Before each case.
pub(crate) fn clear() {
    with(|fixed| {
        *fixed = Fixed {
            logged: Some(Vec::new()),
            ..Fixed::default()
        }
    });
}

/// Keeps what a test logs. False outside one. A log never ends a program, so
/// only a test that reads too many entries is told.
pub(crate) fn log(entry: impl FnOnce() -> Option<Packed>) -> bool {
    with(|fixed| {
        let Some(logged) = &mut fixed.logged else {
            return false;
        };
        if logged.len() <= ENTRIES {
            logged.extend(entry());
        }
        true
    })
}

pub(crate) fn logged() -> Checked<Val> {
    with(|fixed| {
        let entries = fixed.logged.as_ref().ok_or("KS_TEST_ONLY")?;
        if entries.len() > ENTRIES {
            return Err("KS_RESOURCE_LIMIT");
        }
        Ok(Val::List(List::new(entries.iter().map(unpack).collect())))
    })
}

pub(crate) fn clock() -> Option<(i64, i16)> {
    with(|fixed| fixed.clock)
}

pub(crate) fn fill(bytes: &mut [u8]) -> bool {
    with(|fixed| {
        let Some((seed, count)) = &mut fixed.random else {
            return false;
        };
        for part in bytes.chunks_mut(32) {
            let block = sha256::digest(format!("{count}:{seed}").as_bytes());
            *count += 1;
            for (byte, digits) in part.iter_mut().zip(block.as_bytes().chunks_exact(2)) {
                let digit = |b: u8| char::from(b).to_digit(16).unwrap_or(0) as u8;
                *byte = digit(digits[0]) << 4 | digit(digits[1]);
            }
        }
        true
    })
}

/// Works out an ID from the last one, and keeps it.
pub(crate) fn after(next: impl FnOnce(u128) -> u128) -> u128 {
    with(|fixed| {
        fixed.last = next(fixed.last);
        fixed.last
    })
}

pub(crate) fn set(name: &str, value: &Val) -> Checked<()> {
    match (name, value) {
        ("hostFixClock", Val::Native(Domain::Datetime(at))) => {
            with(|fixed| {
                fixed.clock = Some((at.ms, at.offset));
                fixed.last = 0;
            });
        }
        ("hostMoveClock", Val::Duration(by)) => {
            let now = crate::entropy::now()?;
            let moved = now.arithmetic("+", Val::Duration(*by));
            let Ok(Val::Native(Domain::Datetime(at))) = moved else {
                return Err("KS_DATE");
            };
            with(|fixed| fixed.clock = Some((at.ms, at.offset)));
        }
        ("hostFixRandom", Val::Str(seed)) => {
            with(|fixed| {
                fixed.random = Some((seed.to_string(), 0));
                fixed.last = 0;
            });
        }
        _ => return Err("KS_TYPE"),
    }
    Ok(())
}
