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
const UNPROVED: u32 = 1 << 30;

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

/// Storage a value takes, for a worker with a memory bound.
pub trait Weigh {
    fn weigh(&self) -> usize;
}

#[derive(Debug)]
struct Object<T> {
    value: T,
    // What this object counts for in a raised worker. Zero in any other.
    weight: Cell<usize>,
    // Rendered size, kept by index assignment. Zero means unknown.
    size: Cell<usize>,
    // Runtime provenance: `TAGGED` on a map a tagged enum's construction or
    // explicit decode produced, or the type of a struct with private fields.
    // Any write clears it. An add-on's `slot` keeps `TAGGED` and `MEMBER`.
    mark: Cell<u32>,
    // What `jsonAs` asked JSON to write: one entry's key, or "" for nothing.
    // Not part of the value's equality. Any write clears it.
    written: Option<Rc<str>>,
}

impl<T: PartialEq> PartialEq for Object<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value && proof(self.mark.get()) == proof(other.mark.get())
    }
}

impl<T: Clone + Weigh> Clone for Object<T> {
    fn clone(&self) -> Self {
        record(|stats| {
            stats.created += 1;
            stats.peak_live = stats.peak_live.max(stats.live());
        });
        crate::caps::need(self.weight.get());
        let value = self.value.clone();
        Self {
            weight: hold(&value),
            value,
            size: self.size.clone(),
            mark: self.mark.clone(),
            written: self.written.clone(),
        }
    }
}

/// Immutable storage outside any collection. It is counted once, however many
/// values, locals and captures share it.
#[derive(Debug, PartialEq)]
pub struct Raw<T: Weigh + ?Sized>(Rc<T>);

impl<T: Weigh + ?Sized> Raw<T> {
    pub fn new(value: Rc<T>) -> Self {
        crate::caps::hold(value.weigh());
        Self(value)
    }
}
impl<T: Weigh + ?Sized> Clone for Raw<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T: Weigh + ?Sized> Drop for Raw<T> {
    fn drop(&mut self) {
        if Rc::strong_count(&self.0) == 1 {
            crate::caps::free(self.0.weigh());
        }
    }
}
impl<T: Weigh + ?Sized> Deref for Raw<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T: Weigh + ?Sized, V: Into<Rc<T>>> From<V> for Raw<T> {
    fn from(value: V) -> Self {
        Self::new(value.into())
    }
}
impl Weigh for [u8] {
    fn weigh(&self) -> usize {
        32 + self.len()
    }
}
impl Weigh for str {
    fn weigh(&self) -> usize {
        32 + self.len()
    }
}

fn hold<T: Weigh>(value: &T) -> Cell<usize> {
    let mut weight = 0;
    if crate::caps::raised() {
        weight = value.weigh();
        crate::caps::hold(weight);
    }
    Cell::new(weight)
}

impl<T: Weigh, M: Default> Shared<T, M> {
    pub fn new(value: T) -> Self {
        let handle = Self {
            value: Rc::new(Object {
                weight: hold(&value),
                value,
                size: Cell::new(0),
                mark: Cell::new(0),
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

impl<T: Clone + Weigh, M> Shared<T, M> {
    pub fn is_shared(&self) -> bool {
        Rc::strong_count(&self.value) > 1
    }

    /// The contents, copied first when another handle also holds them.
    pub fn make_mut(&mut self) -> &mut T {
        let object = Rc::make_mut(&mut self.value);
        object.mark.set(0);
        object.written = None;
        &mut object.value
    }

    /// Fails unless a raised worker has room for a copy of this collection.
    pub fn room(&self) -> Result<(), &'static str> {
        crate::caps::fits(self.weight())
    }

    /// What this collection counts for. Zero unless raised.
    pub fn weight(&self) -> usize {
        self.value.weight.get()
    }

    /// Count what one write in place added and removed.
    pub fn reweigh(&self, added: usize, gone: usize) {
        let weight = self.value.weight.get();
        if weight != 0 {
            crate::caps::hold(added);
            // Never more than is counted, so the total cannot wrap.
            let gone = gone.min(weight + added);
            crate::caps::free(gone);
            self.value.weight.set(weight + added - gone);
        }
    }

    /// This map with the provenance mark set, copied first when shared.
    pub fn with_mark(mut self, mark: u32) -> Self {
        if self.mark() != mark {
            Rc::make_mut(&mut self.value).mark.set(mark);
        }
        self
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

    pub fn size(&self) -> &Cell<usize> {
        &self.value.size
    }
}

// Runs once per object, regardless of how many locals alias the handle.
impl<T> Drop for Object<T> {
    fn drop(&mut self) {
        record(|stats| stats.reclaimed += 1);
        if self.weight.get() != 0 {
            crate::caps::free(self.weight.get());
        }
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
pub(crate) fn measure<E>(
    execute: impl FnOnce() -> Result<String, E>,
) -> (Result<String, E>, Stats) {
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

    impl Weigh for i32 {
        fn weigh(&self) -> usize {
            0
        }
    }
    impl Weigh for Vec<Shared<i32>> {
        fn weigh(&self) -> usize {
            0
        }
    }

    #[test]
    fn aliases_keep_children_alive_and_runs_are_isolated() {
        for _ in 0..2 {
            let (_, stats) = measure::<()>(|| {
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
