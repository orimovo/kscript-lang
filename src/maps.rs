//! Maps and sets for the compiler and the editor, with the names and the
//! methods of the standard library's own.
//!
//! The standard library compiles its whole table again for every pair of
//! types, about 3 KB of machine code for a `HashMap` and 5 KB for a `BTreeMap`.
//! Here the entries stand in a list, and one search, compiled once, finds a
//! place in it (docs/performance.md, "Trimming the CLI without slowing it").
//! A map of a running program is `Written`, which keeps the order of its keys.
use std::{
    borrow::Borrow,
    cmp::Ordering,
    hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState},
    iter::Map,
    ops::{Bound, RangeBounds},
    slice, vec,
};

/// Up to this many entries are compared one by one, without a hash.
const FEW: usize = 8;
/// A written map compares up to this many keys one by one, also with an index:
/// a key of a running program is short, and hashing one costs more.
const SCAN: usize = 16;
const FREE: u64 = u64::MAX;

/// Where the entries of a `HashMap` stand: the upper half of a slot is the
/// hash, the lower half the place in the list. Empty while there are few.
#[derive(Clone, Debug, Default)]
struct Slots(Vec<u64>);

impl Slots {
    #[inline(never)]
    fn find(
        &self,
        len: usize,
        hash: &dyn Fn() -> u32,
        same: &dyn Fn(usize) -> bool,
    ) -> Option<usize> {
        if self.0.is_empty() {
            return (0..len).find(|&at| same(at));
        }
        let hash = hash();
        let mut slot = self.home(hash);
        while self.0[slot] != FREE {
            let at = place(self.0[slot]);
            if (self.0[slot] >> 32) as u32 == hash && same(at) {
                return Some(at);
            }
            slot = self.after(slot);
        }
        None
    }

    fn home(&self, hash: u32) -> usize {
        hash as usize & (self.0.len() - 1)
    }

    fn after(&self, slot: usize) -> usize {
        (slot + 1) & (self.0.len() - 1)
    }

    fn put(&mut self, entry: u64) {
        let mut slot = self.home((entry >> 32) as u32);
        while self.0[slot] != FREE {
            slot = self.after(slot);
        }
        self.0[slot] = entry;
    }

    /// The list has one entry more, at its end.
    #[inline(never)]
    fn push(&mut self, len: usize, hash: &dyn Fn(usize) -> u32) {
        if self.0.is_empty() {
            if len > FEW {
                self.rebuild(len, hash);
            }
            return;
        }
        // At most half full, so a search ends soon.
        if len * 2 > self.0.len() {
            let size = self.0.len() * 2;
            let old = std::mem::replace(&mut self.0, vec![FREE; size]);
            for entry in old.into_iter().filter(|&entry| entry != FREE) {
                self.put(entry);
            }
        }
        self.put(entry(hash(len - 1), len - 1));
    }

    #[inline(never)]
    fn rebuild(&mut self, len: usize, hash: &dyn Fn(usize) -> u32) {
        self.0.clear();
        if len > FEW {
            self.0.resize((len * 2).next_power_of_two(), FREE);
            for at in 0..len {
                self.put(entry(hash(at), at));
            }
        }
    }

    /// The slot of the entry `at`, whose key has this hash.
    fn holder(&self, at: usize, hash: u32) -> usize {
        let mut slot = self.home(hash);
        while place(self.0[slot]) != at || self.0[slot] == FREE {
            slot = self.after(slot);
        }
        slot
    }

    /// The entry `at` goes, and the last one takes its place.
    #[inline(never)]
    fn remove(&mut self, at: usize, last: usize, hash: &dyn Fn(usize) -> u32) {
        if self.0.is_empty() {
            return;
        }
        let gap = self.holder(at, hash(at));
        let moved = self.holder(last, hash(last));
        self.0[moved] = self.0[moved] >> 32 << 32 | at as u64;
        self.close(gap);
    }

    /// Empties a slot. Whatever the gap would hide from a search moves into it.
    fn close(&mut self, mut gap: usize) {
        self.0[gap] = FREE;
        let mut slot = self.after(gap);
        while self.0[slot] != FREE {
            let home = self.home((self.0[slot] >> 32) as u32);
            let mask = self.0.len() - 1;
            if slot.wrapping_sub(home) & mask >= slot.wrapping_sub(gap) & mask {
                self.0[gap] = std::mem::replace(&mut self.0[slot], FREE);
                gap = slot;
            }
            slot = self.after(slot);
        }
    }
}

fn place(entry: u64) -> usize {
    entry as u32 as usize
}

fn entry(hash: u32, at: usize) -> u64 {
    u64::from(hash) << 32 | at as u64
}

/// One seed for the whole process, from the system. Names that packages choose
/// cannot aim for one slot.
#[inline(never)]
fn hasher() -> Once {
    static SEED: std::sync::OnceLock<RandomState> = std::sync::OnceLock::new();
    Once(SEED.get_or_init(RandomState::new).build_hasher())
}

/// The hasher of the standard library, compiled once and not for every key.
struct Once(DefaultHasher);

impl Hasher for Once {
    #[inline(never)]
    fn write(&mut self, bytes: &[u8]) {
        self.0.write(bytes);
    }

    #[inline(never)]
    fn finish(&self) -> u64 {
        self.0.finish()
    }
}

fn hash<Q: Hash + ?Sized>(key: &Q) -> u32 {
    let mut state = hasher();
    key.hash(&mut state);
    state.finish() as u32
}

type Pairs<'a, K, V> = Map<slice::Iter<'a, (K, V)>, fn(&'a (K, V)) -> (&'a K, &'a V)>;

fn pair<K, V>((key, value): &(K, V)) -> (&K, &V) {
    (key, value)
}

macro_rules! map {
    ($Map:ident, $Set:ident, $Entry:ident, $($bound:tt)+) => {
        impl<K, V> $Map<K, V> {
            pub fn new() -> Self {
                Self::default()
            }
            pub fn len(&self) -> usize {
                self.items.len()
            }
            pub fn is_empty(&self) -> bool {
                self.items.is_empty()
            }
            pub fn clear(&mut self) {
                *self = Self::default();
            }
            pub fn iter(&self) -> Pairs<'_, K, V> {
                self.items.iter().map(pair)
            }
            pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> + ExactSizeIterator + Clone {
                self.items.iter().map(|(key, _)| key)
            }
            pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + ExactSizeIterator + Clone {
                self.items.iter().map(|(_, value)| value)
            }
            pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
                self.items.iter_mut().map(|(_, value)| value)
            }
            pub fn into_values(self) -> impl Iterator<Item = V> {
                self.items.into_iter().map(|(_, value)| value)
            }
            pub fn into_keys(self) -> impl Iterator<Item = K> {
                self.items.into_iter().map(|(key, _)| key)
            }
        }
        impl<K: $($bound)+, V> $Map<K, V> {
            #[inline(never)]
            pub fn get<Q: $($bound)+ + ?Sized>(&self, key: &Q) -> Option<&V>
            where
                K: Borrow<Q>,
            {
                Some(&self.items[self.find(key).ok()?].1)
            }
            pub fn get_mut<Q: $($bound)+ + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
            where
                K: Borrow<Q>,
            {
                let at = self.find(key).ok()?;
                Some(&mut self.items[at].1)
            }
            pub fn contains_key<Q: $($bound)+ + ?Sized>(&self, key: &Q) -> bool
            where
                K: Borrow<Q>,
            {
                self.get(key).is_some()
            }
            pub fn get_key_value<Q: $($bound)+ + ?Sized>(&self, key: &Q) -> Option<(&K, &V)>
            where
                K: Borrow<Q>,
            {
                Some(pair(&self.items[self.find(key).ok()?]))
            }
            #[inline(never)]
            pub fn insert(&mut self, key: K, value: V) -> Option<V> {
                match self.find(&key) {
                    Ok(at) => Some(std::mem::replace(&mut self.items[at].1, value)),
                    Err(at) => {
                        self.add(at, key, value);
                        None
                    }
                }
            }
            /// Where the entry stands among the others.
            pub fn position<Q: $($bound)+ + ?Sized>(&self, key: &Q) -> Option<usize>
            where
                K: Borrow<Q>,
            {
                self.find(key).ok()
            }
            pub fn entry(&mut self, key: K) -> $Entry<'_, K, V> {
                let at = self.find(&key);
                $Entry { map: self, key, at }
            }
        }
        impl<K: $($bound)+, V> FromIterator<(K, V)> for $Map<K, V> {
            fn from_iter<I: IntoIterator<Item = (K, V)>>(items: I) -> Self {
                let mut map = Self::default();
                map.extend(items);
                map
            }
        }
        impl<K: $($bound)+, V, const N: usize> From<[(K, V); N]> for $Map<K, V> {
            fn from(items: [(K, V); N]) -> Self {
                items.into_iter().collect()
            }
        }
        impl<K, V> IntoIterator for $Map<K, V> {
            type Item = (K, V);
            type IntoIter = vec::IntoIter<(K, V)>;
            fn into_iter(self) -> Self::IntoIter {
                self.items.into_iter()
            }
        }
        impl<'a, K, V> IntoIterator for &'a $Map<K, V> {
            type Item = (&'a K, &'a V);
            type IntoIter = Pairs<'a, K, V>;
            fn into_iter(self) -> Self::IntoIter {
                self.iter()
            }
        }
        impl<'a, K, V> IntoIterator for &'a mut $Map<K, V> {
            type Item = (&'a K, &'a mut V);
            type IntoIter = Map<slice::IterMut<'a, (K, V)>, fn(&'a mut (K, V)) -> (&'a K, &'a mut V)>;
            fn into_iter(self) -> Self::IntoIter {
                self.items.iter_mut().map(|(key, value)| (&*key, value))
            }
        }
        impl<K: $($bound)+ + Borrow<Q>, Q: $($bound)+ + ?Sized, V> std::ops::Index<&Q> for $Map<K, V> {
            type Output = V;
            #[track_caller]
            fn index(&self, key: &Q) -> &V {
                self.get(key).expect("no entry found for key")
            }
        }

        /// The place of a key that is there or not.
        pub struct $Entry<'a, K, V> {
            map: &'a mut $Map<K, V>,
            key: K,
            at: Result<usize, usize>,
        }
        impl<'a, K: $($bound)+, V> $Entry<'a, K, V> {
            pub fn and_modify(self, change: impl FnOnce(&mut V)) -> Self {
                if let Ok(at) = self.at {
                    change(&mut self.map.items[at].1);
                }
                self
            }
            pub fn or_insert_with(self, value: impl FnOnce() -> V) -> &'a mut V {
                let at = match self.at {
                    Ok(at) => at,
                    Err(at) => {
                        self.map.add(at, self.key, value());
                        at
                    }
                };
                &mut self.map.items[at].1
            }
            pub fn or_insert(self, value: V) -> &'a mut V {
                self.or_insert_with(|| value)
            }
            pub fn or_default(self) -> &'a mut V
            where
                V: Default,
            {
                self.or_insert_with(V::default)
            }
        }

        impl<K> $Set<K> {
            pub fn new() -> Self {
                Self::default()
            }
            pub fn len(&self) -> usize {
                self.0.len()
            }
            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }
            pub fn clear(&mut self) {
                self.0.clear();
            }
            pub fn iter(&self) -> Keys<'_, K> {
                self.0.items.iter().map(key)
            }
        }
        impl<K: $($bound)+> $Set<K> {
            pub fn contains<Q: $($bound)+ + ?Sized>(&self, key: &Q) -> bool
            where
                K: Borrow<Q>,
            {
                self.0.contains_key(key)
            }
            pub fn insert(&mut self, key: K) -> bool {
                self.0.insert(key, ()).is_none()
            }
            pub fn remove<Q: $($bound)+ + ?Sized>(&mut self, key: &Q) -> bool
            where
                K: Borrow<Q>,
            {
                self.0.remove(key).is_some()
            }
            pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
                self.0.retain(|key, ()| keep(key));
            }
            pub fn is_disjoint(&self, other: &Self) -> bool {
                self.iter().all(|key| !other.contains(key))
            }
            pub fn is_subset(&self, other: &Self) -> bool {
                self.iter().all(|key| other.contains(key))
            }
            pub fn difference<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = &'a K> + Clone {
                self.iter().filter(|key| !other.contains(*key))
            }
        }
        impl<K: $($bound)+> Extend<K> for $Set<K> {
            fn extend<I: IntoIterator<Item = K>>(&mut self, items: I) {
                self.0.extend(items.into_iter().map(|key| (key, ())));
            }
        }
        impl<K: $($bound)+> FromIterator<K> for $Set<K> {
            fn from_iter<I: IntoIterator<Item = K>>(items: I) -> Self {
                let mut set = Self::default();
                set.extend(items);
                set
            }
        }
        impl<K: $($bound)+, const N: usize> From<[K; N]> for $Set<K> {
            fn from(items: [K; N]) -> Self {
                items.into_iter().collect()
            }
        }
        impl<K> IntoIterator for $Set<K> {
            type Item = K;
            type IntoIter = Map<vec::IntoIter<(K, ())>, fn((K, ())) -> K>;
            fn into_iter(self) -> Self::IntoIter {
                self.0.items.into_iter().map(|(key, ())| key)
            }
        }
        impl<'a, K> IntoIterator for &'a $Set<K> {
            type Item = &'a K;
            type IntoIter = Keys<'a, K>;
            fn into_iter(self) -> Self::IntoIter {
                self.iter()
            }
        }
    };
}

type Keys<'a, K> = Map<slice::Iter<'a, (K, ())>, fn(&'a (K, ())) -> &'a K>;

fn key<K>((key, ()): &(K, ())) -> &K {
    key
}

/// In no particular order.
#[derive(Clone, Debug)]
pub struct HashMap<K, V> {
    items: Vec<(K, V)>,
    slots: Slots,
}
#[derive(Clone, Debug)]
pub struct HashSet<K>(HashMap<K, ()>);
map!(HashMap, HashSet, HashEntry, Hash + Eq);

impl<K, V> Default for HashMap<K, V> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            slots: Slots::default(),
        }
    }
}
impl<K> Default for HashSet<K> {
    fn default() -> Self {
        Self(HashMap::default())
    }
}

impl<K: Hash + Eq, V> HashMap<K, V> {
    /// Its place, or the end of the list.
    fn find<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Result<usize, usize>
    where
        K: Borrow<Q>,
    {
        let len = self.items.len();
        self.slots
            .find(len, &|| hash(key), &|at| self.items[at].0.borrow() == key)
            .ok_or(len)
    }

    fn add(&mut self, _: usize, key: K, value: V) {
        self.items.push((key, value));
        let items = &self.items;
        self.slots.push(items.len(), &|at| hash(&items[at].0));
    }

    pub fn remove<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let at = self.find(key).ok()?;
        let items = &self.items;
        self.slots
            .remove(at, items.len() - 1, &|at| hash(&items[at].0));
        Some(self.items.swap_remove(at).1)
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        self.items.retain_mut(|(key, value)| keep(key, value));
        let items = &self.items;
        self.slots.rebuild(items.len(), &|at| hash(&items[at].0));
    }
}

/// The map of a running program: a key stands where it was first written.
/// Two are equal when they hold the same entries, in any order.
pub struct Written<V> {
    items: Vec<Option<(String, V)>>,
    slots: Slots,
    len: usize,
    key_bytes: usize,
}

impl<V> Written<V> {
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            slots: Slots(Vec::new()),
            len: 0,
            key_bytes: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// Include the gaps when charging for the next allocation.
    pub fn places(&self) -> usize {
        self.items.len()
    }
    pub fn full(&self) -> bool {
        self.items.len() == self.items.capacity()
            || (self.items.len() >= FEW && self.items.len() * 2 >= self.slots.0.len())
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&String, &V)> + Clone {
        self.items.iter().flatten().map(pair)
    }
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &String> + Clone {
        self.iter().map(|(k, _)| k)
    }
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + Clone {
        self.iter().map(|(_, v)| v)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.items.iter_mut().flatten().map(|(_, v)| v)
    }

    /// Positions are for comparing order. Deleted keys leave gaps.
    pub fn position(&self, key: &str) -> Option<usize> {
        // Most maps are small. Compare in place, with no call per entry.
        if self.items.len() <= SCAN {
            return self
                .items
                .iter()
                .position(|item| matches!(item, Some((k, _)) if k == key));
        }
        self.slots.find(self.items.len(), &|| hash(key), &|i| {
            self.items[i].as_ref().is_some_and(|(k, _)| k == key)
        })
    }
    pub fn get(&self, key: &(impl AsRef<str> + ?Sized)) -> Option<&V> {
        Some(&self.items[self.position(key.as_ref())?].as_ref()?.1)
    }
    pub fn get_mut(&mut self, key: &(impl AsRef<str> + ?Sized)) -> Option<&mut V> {
        let at = self.position(key.as_ref())?;
        Some(&mut self.items[at].as_mut()?.1)
    }
    pub fn contains_key(&self, key: &(impl AsRef<str> + ?Sized)) -> bool {
        self.position(key.as_ref()).is_some()
    }

    pub fn insert(&mut self, key: String, value: V) -> Option<V> {
        if let Some(old) = self.get_mut(&key) {
            return Some(std::mem::replace(old, value));
        }
        self.key_bytes += key.len();
        self.items.push(Some((key, value)));
        self.len += 1;
        self.slots.push(self.items.len(), &|at| {
            hash(&self.items[at].as_ref().unwrap().0)
        });
        None
    }

    // Small maps stay dense so the first hash index can be built directly.
    // Otherwise moving the survivors costs at most one move per deleted key.
    fn compact_after_remove(&self) -> bool {
        self.items.len() <= FEW || self.len - 1 <= self.items.len() / 2
    }
    /// The first indexed insertion hashes the existing keys once.
    pub fn indexing_work(&self) -> usize {
        if self.items.len() == FEW {
            self.key_bytes
        } else {
            0
        }
    }
    pub fn key_bytes(&self) -> usize {
        self.key_bytes
    }

    /// Check before mutation. Compaction rehashes only the surviving keys.
    pub fn removal_work(&self, key: &str, entry: usize) -> usize {
        if self.contains_key(key) && self.compact_after_remove() {
            let rehash = if self.len > FEW + 1 {
                self.key_bytes - key.len()
            } else {
                0
            };
            self.items
                .len()
                .saturating_mul(entry)
                .saturating_add(rehash)
        } else {
            0
        }
    }

    pub fn remove(&mut self, key: &(impl AsRef<str> + ?Sized)) -> Option<V> {
        let key = key.as_ref();
        let at = self.position(key)?;
        let compact = self.compact_after_remove();
        let value = self.items[at].take()?.1;
        self.len -= 1;
        self.key_bytes -= key.len();
        if compact {
            self.items.retain(Option::is_some);
            self.reindex();
        } else {
            self.slots.close(self.slots.holder(at, hash(key)));
        }
        Some(value)
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&String, &mut V) -> bool) {
        self.items
            .retain_mut(|item| item.as_mut().is_some_and(|(k, v)| keep(k, v)));
        self.len = self.items.len();
        self.key_bytes = self.keys().map(String::len).sum();
        self.reindex();
    }

    fn reindex(&mut self) {
        self.slots
            .rebuild(self.len, &|i| hash(&self.items[i].as_ref().unwrap().0));
    }

    /// The same entries, in the order of their keys.
    pub fn sort_keys(&mut self) {
        self.items.retain(Option::is_some);
        arrange(&mut self.items, &mut |a, b| {
            a.as_ref().unwrap().0.cmp(&b.as_ref().unwrap().0)
        });
        self.reindex();
    }
}

impl<V> Default for Written<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V: Clone> Clone for Written<V> {
    fn clone(&self) -> Self {
        let mut items = Vec::with_capacity(self.len);
        items.extend(self.items.iter().flatten().cloned().map(Some));
        let mut copy = Self {
            items,
            key_bytes: self.key_bytes,
            slots: Slots::default(),
            len: self.len,
        };
        copy.reindex();
        copy
    }
}

impl<V> std::ops::Index<&str> for Written<V> {
    type Output = V;
    fn index(&self, key: &str) -> &V {
        self.get(key).expect("no entry found for key")
    }
}

impl<V: std::fmt::Debug> std::fmt::Debug for Written<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<V: PartialEq> PartialEq for Written<V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| other.get(key.as_str()) == Some(value))
    }
}

impl<V> Extend<(String, V)> for Written<V> {
    fn extend<I: IntoIterator<Item = (String, V)>>(&mut self, items: I) {
        for (key, value) in items {
            self.insert(key, value);
        }
    }
}

impl<V> FromIterator<(String, V)> for Written<V> {
    fn from_iter<I: IntoIterator<Item = (String, V)>>(items: I) -> Self {
        let mut map = Self::new();
        map.extend(items);
        map
    }
}

impl<V, const N: usize> From<[(String, V); N]> for Written<V> {
    fn from(items: [(String, V); N]) -> Self {
        items.into_iter().collect()
    }
}

impl<V> IntoIterator for Written<V> {
    type Item = (String, V);
    type IntoIter = std::iter::Flatten<vec::IntoIter<Option<(String, V)>>>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter().flatten()
    }
}

impl<'a, V> IntoIterator for &'a Written<V> {
    type Item = (&'a String, &'a V);
    type IntoIter = Map<
        std::iter::Flatten<slice::Iter<'a, Option<(String, V)>>>,
        fn(&'a (String, V)) -> (&'a String, &'a V),
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter().flatten().map(pair)
    }
}

impl<K: Hash + Eq, V> Extend<(K, V)> for HashMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, items: I) {
        for (key, value) in items {
            self.insert(key, value);
        }
    }
}

/// In the order of the keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BTreeMap<K, V> {
    items: Vec<(K, V)>,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BTreeSet<K>(BTreeMap<K, ()>);
map!(BTreeMap, BTreeSet, BTreeEntry, Ord);

impl<K, V> Default for BTreeMap<K, V> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}
impl<K> Default for BTreeSet<K> {
    fn default() -> Self {
        Self(BTreeMap::default())
    }
}

/// The place where `order` is equal, or the one where the key belongs.
#[inline(never)]
fn search(len: usize, order: &dyn Fn(usize) -> Ordering) -> Result<usize, usize> {
    let (mut from, mut to) = (0, len);
    while from < to {
        let at = usize::midpoint(from, to);
        match order(at) {
            Ordering::Less => from = at + 1,
            Ordering::Equal => return Ok(at),
            Ordering::Greater => to = at,
        }
    }
    Err(from)
}

impl<K: Ord, V> BTreeMap<K, V> {
    fn find<Q: Ord + ?Sized>(&self, key: &Q) -> Result<usize, usize>
    where
        K: Borrow<Q>,
    {
        search(self.items.len(), &|at| self.items[at].0.borrow().cmp(key))
    }

    fn add(&mut self, at: usize, key: K, value: V) {
        self.items.insert(at, (key, value));
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let at = self.find(key).ok()?;
        Some(self.items.remove(at).1)
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        self.items.retain_mut(|(key, value)| keep(key, value));
    }

    pub fn range(&self, range: impl RangeBounds<K>) -> Pairs<'_, K, V> {
        let edge = |bound: Bound<&K>, over: bool| match bound {
            Bound::Unbounded => None,
            Bound::Included(key) => Some(
                self.find(key)
                    .map_or_else(|at| at, |at| at + usize::from(over)),
            ),
            Bound::Excluded(key) => Some(
                self.find(key)
                    .map_or_else(|at| at, |at| at + usize::from(!over)),
            ),
        };
        let from = edge(range.start_bound(), false).unwrap_or(0);
        let to = edge(range.end_bound(), true).unwrap_or(self.items.len());
        self.items[from..to.max(from)].iter().map(pair)
    }
}

impl<K: Ord, V> Extend<(K, V)> for BTreeMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, items: I) {
        let sorted = self.items.len();
        self.items.extend(items);
        self.settle(sorted);
    }
}

impl<K: Ord, V> BTreeMap<K, V> {
    /// Entries stand behind the `sorted` first ones. All go to their places at
    /// once: one by one, each would move what comes after it, and a lock file
    /// can hold 600,000 names in falling order.
    #[inline(never)]
    fn settle(&mut self, sorted: usize) {
        let items = &mut self.items;
        if (sorted.max(1)..items.len()).all(|at| items[at - 1].0 < items[at].0) {
            return;
        }
        arrange(items, &mut |a, b| a.0.cmp(&b.0));
        items.dedup_by(|later, first| {
            let again = later.0 == first.0;
            if again {
                std::mem::swap(&mut later.1, &mut first.1);
            }
            again
        });
    }
}

impl<K: Ord> BTreeSet<K> {
    pub fn range(&self, range: impl RangeBounds<K>) -> impl DoubleEndedIterator<Item = &K> {
        self.0.range(range).map(|(key, ())| key)
    }
}

/// A map from pairs. Of two with one key, the last one counts.
pub fn ordered<K: Ord, V>(items: impl IntoIterator<Item = (K, V)>) -> BTreeMap<K, V> {
    items.into_iter().collect()
}

pub fn distinct<K: Ord>(items: impl IntoIterator<Item = K>) -> BTreeSet<K> {
    items.into_iter().collect()
}

/// Sorts a list. The sort of the standard library has about 4 KB of machine
/// code for every type of item.
pub fn sort<T: Ord>(items: &mut [T]) {
    arrange(items, &mut |a, b| a.cmp(b));
}

/// Puts the items in order. Equal ones keep theirs.
pub fn arrange<T>(items: &mut [T], order: &mut dyn FnMut(&T, &T) -> Ordering) {
    let mut places = places(items.len(), &mut |a, b| order(&items[a], &items[b]));
    for at in 0..places.len() {
        // Every swap puts one item in its last place.
        while places[at] != at {
            let place = places[at];
            items.swap(at, place);
            places.swap(at, place);
        }
    }
}

/// The place that each item goes to, or nothing when they are in order.
#[inline(never)]
fn places(len: usize, order: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<usize> {
    if (1..len).all(|at| order(at - 1, at).is_le()) {
        return vec![];
    }
    let mut sorted: Vec<usize> = (0..len).collect();
    crate::values::arrange(&mut sorted, order);
    let mut places = vec![0; len];
    for (place, &at) in sorted.iter().enumerate() {
        places[at] = place;
    }
    places
}

#[cfg(test)]
#[path = "maps/tests.rs"]
mod tests;
