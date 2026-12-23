// The caps of one value, and the memory a worker may hold. Only a worker named
// in the application's manifest raises them, before its program starts. They
// belong to the process: a raised worker never listens, so no request sees them.
use crate::values::{MAX_BYTES, MAX_ITEMS};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Items and bytes of one value, then bytes held by all of them.
pub type Caps = [usize; 3];
/// No manifest, image or build can ask for more.
const MOST: Caps = [1 << 23, 64 << 20, 2 << 30];
const LEAST: Caps = [MAX_ITEMS, MAX_BYTES, 64 << 20];
const FULL: &str = "KS_MEMORY_LIMIT";

static ITEMS: AtomicUsize = AtomicUsize::new(MAX_ITEMS);
static BYTES: AtomicUsize = AtomicUsize::new(MAX_BYTES);
/// Zero unless raised.
static MEMORY: AtomicUsize = AtomicUsize::new(0);
static HELD: AtomicUsize = AtomicUsize::new(0);

pub fn valid(caps: &Caps) -> bool {
    (0..3).all(|i| (LEAST[i]..=MOST[i]).contains(&caps[i]))
}

pub fn set(caps: Option<Caps>) {
    let [items, bytes, memory] = caps.unwrap_or([MAX_ITEMS, MAX_BYTES, 0]);
    ITEMS.store(items, Relaxed);
    BYTES.store(bytes, Relaxed);
    MEMORY.store(memory, Relaxed);
}

pub fn items() -> usize {
    ITEMS.load(Relaxed)
}

pub fn bytes() -> usize {
    BYTES.load(Relaxed)
}

/// The size a collection may render to. Its text can pass the cap of one text
/// in a raised worker, where memory bounds it.
pub fn rendered() -> usize {
    // Past the point where the process ends, so memory always answers first.
    let most = MEMORY.load(Relaxed);
    (most + most / 4).max(MAX_BYTES)
}

pub fn raised() -> bool {
    MEMORY.load(Relaxed) != 0
}

/// Fails once the values held pass the memory bound.
pub fn check() -> Result<(), &'static str> {
    let most = MEMORY.load(Relaxed);
    if most != 0 && HELD.load(Relaxed) > most {
        return Err(FULL);
    }
    Ok(())
}

/// What is left of the memory bound.
pub fn left() -> usize {
    match MEMORY.load(Relaxed) {
        0 => usize::MAX,
        most => most.saturating_sub(HELD.load(Relaxed)),
    }
}

/// Fails unless a copy of this size still fits. Asked before it is made.
pub fn fits(size: usize) -> Result<(), &'static str> {
    if size > left() {
        return Err(FULL);
    }
    Ok(())
}

/// As `fits`, where no code can be returned.
pub fn need(size: usize) {
    if let Err(code) = fits(size) {
        stop(code);
    }
}

/// Fails once memory or a deadline has run out. A long operation is one step.
pub fn poll() -> Result<(), &'static str> {
    crate::system::check_deadline()
}

/// Count storage about to be used. One operation can build many values before
/// the next check, so an eighth past the bound the process ends here.
pub fn hold(size: usize) {
    let held = HELD.fetch_add(size, Relaxed) + size;
    let most = MEMORY.load(Relaxed);
    if most != 0 && held > most + most / 8 {
        stop(FULL);
    }
}

pub fn free(size: usize) {
    HELD.fetch_sub(size, Relaxed);
}

/// End a worker that cannot reach its next check. A limit is never caught.
pub fn stop(code: &str) -> ! {
    eprintln!("{code}");
    std::process::exit(3)
}
