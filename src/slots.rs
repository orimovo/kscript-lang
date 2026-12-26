//! `call.key` and `slot` of library add-ons, plan step 18d. The one state that
//! outlives a request, so everything here fails closed: what has no exact
//! encoding gets no key and is never kept, and whatever is not found, fresh and
//! whole is a miss. Std alone, because standalone programs compile this file.
use crate::{
    gc::{Shared, TAGGED},
    sha256,
    values::{MAX_BYTES, Val},
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

const LIMIT: &str = "KS_VALUE_LIMIT";
const MAX_DEPTH: usize = 64;
/// Most bytes of arguments one key covers.
const MAX_KEY: usize = 4 * MAX_BYTES;
/// Most values one slot keeps, and their size.
const MAX_ENTRIES: usize = 1024;
const MAX_SLOT: usize = 4 * MAX_BYTES;
/// Most bytes all slots keep.
const MAX_TOTAL: usize = 64 * MAX_BYTES;
/// Charged for each entry beside its value.
const ENTRY: usize = 256;
/// The longest a value is kept.
const MAX_AGE: i64 = 24 * 60 * 60 * 1000;

struct Entry {
    until: Instant,
    bytes: Arc<Vec<u8>>,
}

#[derive(Default)]
struct Slot {
    size: usize,
    entries: BTreeMap<String, Entry>,
}

impl Slot {
    fn remove(&mut self, key: &str) -> usize {
        let freed = self
            .entries
            .remove(key)
            .map_or(0, |e| e.bytes.len() + ENTRY);
        self.size -= freed;
        freed
    }

    fn expire(&mut self, now: Instant) -> usize {
        let before = self.size;
        self.entries.retain(|_, e| e.until > now);
        self.size = self.entries.values().map(|e| e.bytes.len() + ENTRY).sum();
        before - self.size
    }
}

/// The most clears that are remembered.
const MAX_CLEARS: usize = 1024;

struct Clear {
    number: u64,
    slot: String,
    /// One call's, or every one of the slot.
    key: Option<String>,
}

/// What was cleared and when, so that a value computed across its clear is not
/// kept. Outlives an eviction.
#[derive(Default)]
struct Clears {
    last: u64,
    /// The latest that is no longer on the list.
    gone: u64,
    list: VecDeque<Clear>,
}

impl Clears {
    fn add(&mut self, slot: &str, key: Option<&str>) {
        if self.list.len() == MAX_CLEARS {
            self.gone = self.list.pop_front().map_or(self.gone, |c| c.number);
        }
        self.last += 1;
        self.list.push_back(Clear {
            number: self.last,
            slot: slot.to_owned(),
            key: key.map(str::to_owned),
        });
    }

    /// Whether the key was cleared after `ticket`, or might have been.
    fn since(&self, ticket: u64, slot: &str, key: &str) -> bool {
        let after = self.list.iter().rev().take_while(|c| c.number > ticket);
        let cleared = |c: &Clear| c.slot == slot && c.key.as_deref().is_none_or(|k| k == key);
        ticket < self.gone || after.into_iter().any(cleared)
    }
}

struct Store {
    clears: Clears,
    size: usize,
    /// The most it may keep, `MAX_TOTAL` or less where memory is small.
    most: usize,
    swept: Option<Instant>,
    slots: BTreeMap<String, Slot>,
}

static STORE: Mutex<Store> = Mutex::new(Store::new());

fn store() -> MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Forget everything, before another program runs in this process.
#[allow(dead_code)] // The production build runs one.
pub fn clear() {
    *store() = Store::new();
}

/// Lets go of every kept value when memory is short: each is a miss next time.
/// Not while this thread reads one, which then stops instead.
pub fn evict() {
    if let Ok(mut store) = STORE.try_lock() {
        let clears = std::mem::take(&mut store.clears);
        *store = Store::new();
        store.clears = clears;
    }
}

impl Store {
    const fn new() -> Self {
        Store {
            clears: Clears {
                last: 0,
                gone: 0,
                list: VecDeque::new(),
            },
            size: 0,
            most: MAX_TOTAL,
            swept: None,
            slots: BTreeMap::new(),
        }
    }

    fn find(&mut self, slot: &str, key: &str, now: Instant) -> Option<Arc<Vec<u8>>> {
        let entry = self.slots.get(slot)?.entries.get(key)?;
        if entry.until > now {
            return Some(Arc::clone(&entry.bytes));
        }
        self.remove(slot, key);
        None
    }

    /// Drops one call's value, or every value of the slot.
    fn forget(&mut self, slot: &str, key: Option<&str>) {
        self.clears.add(slot, key);
        match key {
            Some(key) => self.remove(slot, key),
            None => self.size -= self.slots.remove(slot).map_or(0, |s| s.size),
        }
    }

    fn remove(&mut self, slot: &str, key: &str) {
        if let Some(found) = self.slots.get_mut(slot) {
            self.size -= found.remove(key);
        }
    }

    #[cfg(test)]
    fn get(&mut self, slot: &str, key: &str, now: Instant) -> Option<Val> {
        let value = decode(&self.find(slot, key, now)?);
        if value.is_none() {
            self.remove(slot, key);
        }
        value
    }

    // A full slot drops its own oldest values. A full store keeps nothing
    // new, so no function can push out what another one kept.
    fn put(&mut self, slot: &str, key: &str, bytes: Vec<u8>, age: Duration, now: Instant) {
        if let Some(found) = self.slots.get_mut(slot) {
            self.size -= found.remove(key);
        }
        let size = bytes.len() + ENTRY;
        let Some(until) = now.checked_add(age).filter(|_| size <= MAX_SLOT) else {
            return;
        };
        if self.size + size > self.most
            && self
                .swept
                .is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1))
        {
            self.swept = Some(now);
            for found in self.slots.values_mut() {
                self.size -= found.expire(now);
            }
            self.slots.retain(|_, found| !found.entries.is_empty());
        }
        if self.size + size > self.most {
            return;
        }
        let found = self.slots.entry(slot.to_owned()).or_default();
        while found.entries.len() >= MAX_ENTRIES || found.size + size > MAX_SLOT {
            let first = found
                .entries
                .iter()
                .min_by_key(|(_, e)| e.until)
                .map(|(key, _)| key.clone());
            let Some(first) = first else { break };
            self.size -= found.remove(&first);
        }
        found.size += size;
        self.size += size;
        found.entries.insert(
            key.to_owned(),
            Entry {
                until,
                bytes: Arc::new(bytes),
            },
        );
    }
}

/// The compiler's own calls. The receiver names the function or the slot.
pub fn call(receiver: &Val, name: &str, args: &[Val]) -> Result<Val, String> {
    let Val::Str(id) = receiver else {
        return Err("KS_TYPE".into());
    };
    match (name, args) {
        ("#slotKey", args) => {
            let mut out = Vec::new();
            text(id, &mut out);
            for arg in args {
                encode(arg, &mut out, 0, MAX_KEY)?;
            }
            Ok(Val::Str(sha256::digest(&out).into()))
        }
        ("#slotTicket", []) => {
            let last = store().clears.last;
            Ok(Val::Int(i64::try_from(last).map_err(|_| LIMIT)?))
        }
        ("#slotForget", []) => {
            store().forget(id, None);
            Ok(Val::Null)
        }
        ("#slotForget", [Val::Str(key)]) => {
            store().forget(id, Some(key));
            Ok(Val::Null)
        }
        ("#slotGet", [Val::Str(key)]) => {
            let Some(bytes) = store().find(id, key, Instant::now()) else {
                return Ok(Val::Null);
            };
            // Reading takes memory and can wait for it, so not while the
            // store is locked for every other request.
            let value = decode(&bytes);
            crate::memory::aside(|| drop(bytes));
            if value.is_none() {
                store().remove(id, key);
            }
            Ok(value.unwrap_or(Val::Null))
        }
        ("#slotPut", [Val::Str(key), value, Val::Duration(age), Val::Int(ticket)]) => {
            let ticket = u64::try_from(*ticket).map_err(|_| "KS_TYPE")?;
            let age = u64::try_from(*age)
                .ok()
                .filter(|ms| (1..=MAX_AGE as u64).contains(ms))
                .ok_or("KS_ADDON_SLOT")?;
            let mut bytes = Vec::new();
            match encode(value, &mut bytes, 0, MAX_BYTES) {
                // Too large to keep, which is a miss next time.
                Err(code) if code == LIMIT => bytes.clear(),
                other => other?,
            }
            // `null` is what a miss reads as.
            if bytes.is_empty() || *value == Val::Null {
                crate::memory::aside(|| store().remove(id, key));
            } else {
                // Kept beside the runs, which come first on a small server.
                let most = MAX_TOTAL.min(crate::memory::part());
                crate::memory::sent(bytes.capacity());
                let age = Duration::from_millis(age);
                let mut store = store();
                store.most = most;
                // The value may be from before the clear.
                if !store.clears.since(ticket, id, key) {
                    crate::memory::aside(|| store.put(id, key, bytes, age, Instant::now()));
                }
            }
            Ok(Val::Null)
        }
        _ => Err("KS_TYPE".into()),
    }
}

fn text(s: &str, out: &mut Vec<u8>) {
    out.extend((s.len() as u64).to_le_bytes());
    out.extend(s.as_bytes());
}

// Each value has one encoding and no two values share one: a tag, then a fixed
// size or a length before the content.
fn encode(value: &Val, out: &mut Vec<u8>, depth: usize, limit: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(LIMIT.into());
    }
    match value {
        Val::Null => out.push(b'n'),
        Val::Bool(b) => out.extend([b'b', u8::from(*b)]),
        Val::Int(n) => {
            out.push(b'i');
            out.extend(n.to_le_bytes());
        }
        Val::Float(n) => {
            out.push(b'f');
            out.extend(n.to_bits().to_le_bytes());
        }
        Val::Duration(n) => {
            out.push(b'd');
            out.extend(n.to_le_bytes());
        }
        Val::Money(code, n) => {
            out.push(b'c');
            text(code, out);
            out.extend(n.to_le_bytes());
        }
        Val::Str(s) => {
            out.push(b's');
            text(s, out);
        }
        Val::Bytes(b) => {
            out.push(b'y');
            out.extend((b.len() as u64).to_le_bytes());
            out.extend(b.iter());
        }
        Val::List(items) => {
            out.push(b'l');
            out.extend((items.len() as u64).to_le_bytes());
            for item in items.iter() {
                encode(item, out, depth + 1, limit)?;
            }
        }
        // Methods hold captured values that nothing here can compare.
        Val::Map(items) if !items.metadata.is_empty() => return Err("KS_TYPE".into()),
        // Any other proof is a struct with private fields.
        Val::Map(items) if items.proof() > TAGGED => return Err("KS_HIDDEN".into()),
        Val::Map(items) => {
            out.extend([b'm', items.proof() as u8]);
            // Two structs of a union can hold the same fields.
            out.extend(items.member().to_le_bytes());
            out.push(items.written().is_some() as u8);
            if let Some(written) = items.written() {
                text(written, out);
            }
            out.extend((items.len() as u64).to_le_bytes());
            for (key, item) in items.iter() {
                text(key, out);
                encode(item, out, depth + 1, limit)?;
            }
        }
        Val::Hidden(_) => return Err("KS_HIDDEN".into()),
        Val::Function(_) => return Err("KS_TYPE".into()),
        Val::Handle(_) | Val::Email(_) | Val::Uuid(_) | Val::Path(_) | Val::Native(_) => {
            out.push(b'x');
            text(value.ty(), out);
            text(&value.checked_text()?, out);
        }
    }
    // Checked after every value: shared subtrees cannot expand without bound.
    if out.len() > limit {
        return Err(LIMIT.into());
    }
    Ok(())
}

/// The value kept, or `None` for anything `encode` did not write.
fn decode(bytes: &[u8]) -> Option<Val> {
    let mut input = Input(bytes);
    let value = input.value(0)?;
    input.0.is_empty().then_some(value)
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(head)
    }
    fn word(&mut self) -> Option<[u8; 8]> {
        self.take(8)?.try_into().ok()
    }
    fn len(&mut self) -> Option<usize> {
        usize::try_from(u64::from_le_bytes(self.word()?)).ok()
    }
    fn text(&mut self) -> Option<&'a str> {
        let count = self.len()?;
        std::str::from_utf8(self.take(count)?).ok()
    }
    fn value(&mut self, depth: usize) -> Option<Val> {
        if depth > MAX_DEPTH || crate::memory::check().is_err() {
            return None;
        }
        Some(match self.take(1)?[0] {
            b'n' => Val::Null,
            b'b' => Val::Bool(self.take(1)?[0] == 1),
            b'i' => Val::Int(i64::from_le_bytes(self.word()?)),
            b'f' => Val::Float(f64::from_bits(u64::from_le_bytes(self.word()?))),
            b'd' => Val::Duration(i64::from_le_bytes(self.word()?)),
            b'c' => {
                let code = self.text()?.into();
                Val::Money(code, i64::from_le_bytes(self.word()?))
            }
            b's' => Val::Str(self.text()?.into()),
            b'y' => {
                let count = self.len()?;
                Val::Bytes(self.take(count)?.into())
            }
            b'l' => {
                let items = (0..self.len()?)
                    .map(|_| self.value(depth + 1))
                    .collect::<Option<Vec<_>>>()?;
                Val::List(Shared::new(items))
            }
            b'm' => {
                let mark = u32::from(self.take(1)?[0]);
                let member = u32::from_le_bytes(self.take(4)?.try_into().ok()?);
                let written = match self.take(1)?[0] {
                    1 => Some(self.text()?.into()),
                    _ => None,
                };
                let mut items = BTreeMap::new();
                for _ in 0..self.len()? {
                    items.insert(self.text()?.to_owned(), self.value(depth + 1)?);
                }
                let map = Shared::new(items);
                let map = map.with_written(written);
                Val::Map(match (mark, member) {
                    (TAGGED, _) => map.with_mark(TAGGED),
                    (_, 0) => map,
                    (_, member) => map.with_member(member),
                })
            }
            b'x' => {
                let (kind, text) = (self.text()?, self.text()?);
                let value = Val::Str(text.into()).coerce(kind).ok()?;
                if value.ty() != kind || value.checked_text().ok()? != text {
                    return None;
                }
                value
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
