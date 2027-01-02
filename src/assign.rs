//! Index and field assignment. Kept apart from `values` so a standalone program
//! that never assigns under a binding does not carry it.
use crate::{
    room,
    values::{
        LIMIT, MAX_BYTES, SECRET,
        Val::{self, *},
    },
};

impl Val {
    /// Measures, adding the walk to `cost`, including one that fails. A size
    /// already known takes no walk, unless its depth may no longer fit here.
    fn charged(&self, depth: usize, cost: &mut usize) -> Result<(usize, usize), String> {
        let (size, height) = self.measured();
        let walks = size == 0 || depth + height > 64;
        let measured = self.measure(depth);
        if walks || measured.is_err() {
            *cost += measured.as_ref().map_or(MAX_BYTES, |n| n.0) / 16;
        }
        measured
    }

    /// `r.xs = r.xs->push(x)` replaces what `keys` lead to. Put null there
    /// first when it is the method's receiver and nothing else holds any
    /// container on the way, so the method can change it in place.
    pub(crate) fn release_path(&mut self, stack: &[Val], count: usize, name: &str, keys: usize) {
        if !crate::values::certain(stack, count, name) {
            return;
        }
        let Some(at) = stack.len().checked_sub(count + 1) else {
            return;
        };
        let Some(keys) = at.checked_sub(keys).map(|start| &stack[start..at]) else {
            return;
        };
        let receiver = &stack[at];
        let mut found = &*self;
        for key in keys {
            if !found.unshared() {
                return;
            }
            let next = match (found, key) {
                (List(xs), Int(n)) => usize::try_from(*n).ok().and_then(|n| xs.get(n)),
                (Map(xs), Str(k)) => xs.get(&**k),
                _ => None,
            };
            let Some(next) = next else { return };
            found = next;
        }
        if !found.same_object(receiver) {
            return;
        }
        // Null renders to 4 bytes.
        let ((size, height), (gone, _)) = (self.measured(), receiver.measured());
        let known = size != 0 && gone != 0;
        let size = if known { size - gone + 4 } else { 0 };
        let mut at = self;
        let mut root = Some((size, height));
        for key in keys {
            let (size, height) = root.take().unwrap_or_default();
            at = match (at, key) {
                (List(xs), Int(n)) => {
                    xs.make_mut();
                    xs.set_measured(size, height);
                    &mut xs.contents()[*n as usize]
                }
                (Map(xs), Str(k)) => {
                    xs.make_mut();
                    xs.set_measured(size, height);
                    let Some(next) = xs.contents().get_mut(&**k) else {
                        return;
                    };
                    next
                }
                _ => return,
            };
        }
        *at = Null;
    }

    /// Whether `keys` lead over a null.
    pub(crate) fn null_on(&self, keys: &[Val]) -> bool {
        let mut at = self;
        for key in keys {
            let next = match (at, key) {
                (List(xs), Int(n)) => usize::try_from(*n).ok().and_then(|n| xs.get(n)),
                (Map(xs), Str(k)) => xs.get(&**k),
                (Null, _) => return true,
                _ => None,
            };
            let Some(next) = next else { return false };
            at = next;
        }
        false
    }

    /// `root[k1][k2] = value`, in place wherever nothing else holds the
    /// container. Nothing changes on failure. The caller charges `cost` either
    /// way, so failed writes cannot do unpaid work.
    pub(crate) fn set_path(
        &mut self,
        keys: &[Val],
        value: Val,
        cost: &mut usize,
        written: bool,
    ) -> Result<(), String> {
        // Check the whole path before measuring or writing any of it.
        let (mut at, mut removed, mut extra) = (&*self, None, 0);
        for (depth, key) in keys.iter().enumerate() {
            let last = depth + 1 == keys.len();
            let next = match (at, key) {
                (List(xs), Int(n)) => {
                    let n = usize::try_from(*n).map_err(|_| "KS_INDEX")?;
                    if last && n == xs.len() {
                        extra = if n == 0 { 0 } else { 2 };
                        None
                    } else {
                        Some(xs.get(n).ok_or("KS_INDEX")?)
                    }
                }
                (Map(xs), Str(k)) => {
                    let found = xs.get(&**k);
                    if found.is_none() {
                        if !last {
                            return Err("KS_KEY".into());
                        }
                        extra = k.len() + if xs.is_empty() { 2 } else { 4 };
                    }
                    found
                }
                (Hidden(_), _) | (_, Hidden(_)) => return Err(SECRET.into()),
                _ => return Err("KS_INDEX".into()),
            };
            match next {
                Some(v) if last => removed = Some(v),
                Some(v) => at = v,
                None => {}
            }
        }
        // Replacing a hidden entry keeps it hidden, as `set` does. That adds a
        // level, so it comes before measuring.
        let value = match removed {
            Some(Hidden(_)) => value.hide(),
            _ => value,
        };
        let (added, levels) = value.charged(keys.len(), cost)?;
        let removed = match removed {
            Some(v) => v.charged(keys.len(), cost)?.0,
            None => 0,
        };
        let (held, height) = self.charged(0, cost)?;
        let total = (held + added + extra).saturating_sub(removed);
        if total > room::MOST {
            return Err(LIMIT.into());
        }
        let height = height.max(keys.len() + levels);
        let mut at = self;
        let mut size = total;
        let mut value = Some(value);
        for (depth, key) in keys.iter().enumerate() {
            crate::memory::check()?;
            let last = depth + 1 == keys.len();
            match (at, key) {
                (List(xs), Int(n)) => {
                    let n = *n as usize;
                    if xs.is_shared() {
                        *cost += xs.len();
                        room::items(xs.len())?;
                    }
                    let (kind, checked) = xs.checked_items();
                    xs.make_mut();
                    xs.set_measured(size, height);
                    xs.set_checked(kind, checked.min(n));
                    let items = xs.contents();
                    if last {
                        let value = value.take().ok_or("KS_STACK")?;
                        match items.get_mut(n) {
                            Some(slot) => *slot = value,
                            None => room::keep(items, value)?,
                        }
                        break;
                    }
                    at = &mut items[n];
                }
                (Map(xs), Str(k)) => {
                    if xs.is_shared() {
                        *cost += xs.len();
                        crate::values::may_copy_map(xs)?;
                    }
                    if last && !written && crate::values::closed_shape(xs.shape()) {
                        xs.unshape();
                    }
                    let map = xs.make_mut();
                    if last && extra != 0 {
                        crate::values::may_grow(map)?;
                    }
                    xs.set_measured(size, height);
                    let items = xs.contents();
                    if last {
                        let value = value.take().ok_or("KS_STACK")?;
                        items.insert(k.to_string(), value);
                        break;
                    }
                    at = items.get_mut(&**k).ok_or("KS_KEY")?;
                }
                _ => return Err("KS_INDEX".into()),
            }
            // Only the root keeps a size: an inner one would miss later writes.
            size = 0;
        }
        Ok(())
    }
}
