// Lists and maps are values: the one mutation, `make_mut`, copies a shared
// object first and writes a value evaluated while the old one was still held,
// so no cycle can form and reference counting collects the entire graph.
use std::{cell::Cell, ops::Deref, rc::Rc};

/// The mark of a constructed tagged variant. A struct's mark is its type's
/// rule ID plus two, so it is never zero or this.
pub const TAGGED: u32 = 1;
/// Set in the mark of a struct held as a union member. It says which member,
/// and proves nothing: it is not part of the value's equality.
pub const MEMBER: u32 = 1 << 31;
/// Set beside `MEMBER` when the mark only names the member: the value never
/// had that type's own mark, and a union must not hand it one.
pub const UNPROVED: u32 = 1 << 30;

/// The mark, without what a union added.
fn proof(mark: u32) -> u32 {
    if mark & UNPROVED == 0 {
        mark & !MEMBER
    } else {
        0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shared<T, M = ()> {
    value: Rc<Object<T>>,
    pub(crate) metadata: M,
}

#[derive(Debug)]
struct Object<T> {
    value: T,
    // Rendered size and how deep the contents nest, at most. Zero means
    // unknown. A write states the new size or forgets it.
    size: Cell<u32>,
    height: Cell<u8>,
    // The element type a list was checked as, and how many of its first items
    // hold it. Any write forgets it unless it says what still holds.
    checked: Cell<(u32, u32)>,
    // Runtime provenance: `TAGGED` on a map a tagged enum's construction or
    // explicit decode produced, or the type of a struct with private fields.
    // Any write clears it. An add-on's `slot` keeps `TAGGED` and `MEMBER`.
    mark: Cell<u32>,
    // The declared type a check gave this map: its rule ID plus one, else zero.
    // Only for an error, and for a struct whose methods are picked when the
    // call runs. A write keeps it, and such a call checks the value again.
    // Never part of equality, never written out.
    shape: Cell<u32>,
    // What `jsonAs` asked JSON to write: one entry's key, or "" for nothing.
    // Not part of the value's equality. Any write clears it.
    written: Option<Rc<str>>,
}

impl<T: PartialEq> PartialEq for Object<T> {
    fn eq(&self, other: &Self) -> bool {
        crate::room::walk()
            && self.value == other.value
            && proof(self.mark.get()) == proof(other.mark.get())
    }
}

impl<T: Clone> Clone for Object<T> {
    fn clone(&self) -> Self {
        record(|stats| {
            stats.created += 1;
            stats.peak_live = stats.peak_live.max(stats.live());
        });
        Self {
            value: self.value.clone(),
            size: self.size.clone(),
            height: self.height.clone(),
            checked: self.checked.clone(),
            mark: self.mark.clone(),
            shape: self.shape.clone(),
            written: self.written.clone(),
        }
    }
}

impl<T, M: Default> Shared<T, M> {
    pub fn new(value: T) -> Self {
        let handle = Self {
            value: Rc::new(Object {
                value,
                size: Cell::new(0),
                height: Cell::new(0),
                checked: Cell::new((0, 0)),
                mark: Cell::new(0),
                shape: Cell::new(0),
                written: None,
            }),
            metadata: M::default(),
        };
        record(|stats| {
            stats.created += 1;
            stats.peak_live = stats.peak_live.max(stats.live());
        });
        handle
    }
}

impl<T, M> Deref for Shared<T, M> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value.value
    }
}

impl<T: Clone, M> Shared<T, M> {
    pub fn is_shared(&self) -> bool {
        Rc::strong_count(&self.value) > 1
    }

    /// The contents, copied first when another handle also holds them. All
    /// that was known about them is forgotten.
    pub fn make_mut(&mut self) -> &mut T {
        let object = Rc::make_mut(&mut self.value);
        object.mark.set(0);
        object.size.set(0);
        object.checked.set((0, 0));
        object.written = None;
        &mut object.value
    }

    /// The contents, for the rest of a write `make_mut` began. The caller has
    /// stated what is known of the result.
    pub fn contents(&mut self) -> &mut T {
        &mut Rc::make_mut(&mut self.value).value
    }

    /// This map with the provenance mark set, copied first when shared.
    pub fn with_mark(mut self, mark: u32) -> Self {
        if self.mark() != mark {
            Rc::make_mut(&mut self.value).mark.set(mark);
        }
        self
    }

    pub fn shape(&self) -> u32 {
        self.value.shape.get()
    }

    /// This map as a value of the declared type `shape`, copied first when shared.
    pub fn with_shape(mut self, shape: u32) -> Self {
        if self.shape() != shape {
            Rc::make_mut(&mut self.value).shape.set(shape);
        }
        self
    }

    /// This map as a plain one again, copied first when shared.
    pub fn unshape(&mut self) {
        if self.shape() != 0 {
            Rc::make_mut(&mut self.value).shape.set(0);
        }
    }

    /// This map with what `jsonAs` asked for, copied first when shared.
    pub fn with_written(mut self, written: Option<Rc<str>>) -> Self {
        if self.value.written != written {
            Rc::make_mut(&mut self.value).written = written;
        }
        self
    }

    pub fn written(&self) -> Option<&Rc<str>> {
        self.value.written.as_ref()
    }

    pub fn mark(&self) -> u32 {
        self.value.mark.get()
    }

    /// The mark of a constructed variant or a struct with private fields.
    pub fn proof(&self) -> u32 {
        proof(self.mark())
    }

    /// `MEMBER` and the member's mark while held as one, else zero.
    pub fn member(&self) -> u32 {
        let mark = self.mark();
        if mark & MEMBER == 0 {
            0
        } else {
            mark & !UNPROVED
        }
    }

    /// This map held as that `member`, keeping only that type's own proof.
    pub fn with_member(self, member: u32) -> Self {
        let proved = self.proof() | MEMBER == member;
        self.with_mark(if proved { member } else { member | UNPROVED })
    }

    /// Both handles hold the same object.
    pub fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.value, &other.value)
    }

    /// The rendered size and nesting, once measured: `(0, 0)` until then.
    pub fn measured(&self) -> (usize, usize) {
        let object = &self.value;
        (object.size.get() as usize, object.height.get().into())
    }

    /// Record what a measurement found, or what a write made of it.
    pub fn set_measured(&self, size: usize, height: usize) {
        // Nothing larger than either fits is ever kept.
        let known = u32::try_from(size).ok().zip(u8::try_from(height).ok());
        let (size, height) = known.unwrap_or_default();
        self.value.size.set(size);
        self.value.height.set(height);
    }

    /// How many leading items are known to hold this element type.
    pub fn checked(&self, kind: u32) -> usize {
        match self.value.checked.get() {
            (known, count) if known == kind => count as usize,
            _ => 0,
        }
    }

    pub fn set_checked(&self, kind: u32, count: usize) {
        let count = u32::try_from(count).unwrap_or_default();
        self.value.checked.set((kind, count));
    }

    /// The element type and count, to carry over a write that keeps them.
    pub fn checked_items(&self) -> (u32, usize) {
        let (kind, count) = self.value.checked.get();
        (kind, count as usize)
    }
}

// Runs once per object, regardless of how many locals alias the handle.
impl<T> Drop for Object<T> {
    fn drop(&mut self) {
        record(|stats| stats.reclaimed += 1);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stats {
    pub created: u64,
    pub reclaimed: u64,
    pub peak_live: u64,
}

impl Stats {
    pub fn live(self) -> u64 {
        self.created - self.reclaimed
    }
}

thread_local! {
    static ACTIVE: Cell<Option<Stats>> = const { Cell::new(None) };
}

/// Counts belong to one thread, so a profiled run must not spread.
#[allow(dead_code)] // For builds with threads: the host and `parallel-exec`.
pub(crate) fn measuring() -> bool {
    ACTIVE.get().is_some()
}

fn record(change: impl FnOnce(&mut Stats)) {
    ACTIVE.with(|cell| {
        if let Some(mut stats) = cell.get() {
            change(&mut stats);
            cell.set(Some(stats));
        }
    });
}

// Profile one isolated execution on its own thread. Compiled programs hold
// no Shared values. Only output text or diagnostics may leave this boundary.
pub(crate) fn measure<T>(execute: impl FnOnce() -> T) -> (T, Stats) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ACTIVE.set(None);
        }
    }
    assert!(ACTIVE.get().is_none(), "nested GC profiling");
    ACTIVE.set(Some(Stats::default()));
    let _reset = Reset;
    let result = execute();
    (result, ACTIVE.get().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_keep_children_alive_and_runs_are_isolated() {
        for _ in 0..2 {
            let (_, stats) = measure::<Result<String, ()>>(|| {
                let child: Shared<_> = Shared::new(7);
                let parent: Shared<_> = Shared::new(vec![child.clone(), child.clone()]);
                drop(child);
                assert_eq!(ACTIVE.get().unwrap().live(), 2);
                let saved = parent[0].clone();
                drop(parent);
                assert_eq!(ACTIVE.get().unwrap().live(), 1);
                assert_eq!(*saved, 7);
                Err(())
            });
            assert_eq!((stats.created, stats.peak_live, stats.reclaimed), (2, 2, 2));
            assert!(ACTIVE.get().is_none());
        }
    }
}
