//! Index and field assignment. Kept apart from `values` so a standalone program
//! that never assigns under a binding does not carry it.
use crate::caps;
use crate::values::{
    Discard, LIMIT, Renderer, SECRET, Secrets,
    Val::{self, *},
    key, loose, nodes,
};

impl Val {
    /// Bytes this value renders to, refusing one too deep or too large to hold.
    fn measure(&self, depth: usize) -> Result<usize, String> {
        let mut out = Discard;
        let mut target = Renderer {
            secrets: Secrets::Count,
            out: &mut out,
            remaining: caps::rendered(),
            overflowed: false,
        };
        self.render(&mut target, depth)?;
        Ok(caps::rendered() - target.remaining)
    }

    /// Measures, adding the walk to `cost`, including one that fails.
    fn charged(&self, depth: usize, cost: &mut usize) -> Result<usize, String> {
        let size = self.measure(depth);
        *cost += size.as_ref().map_or(caps::rendered(), |n| *n) / 16;
        size
    }

    /// `root[k1][k2] = value`, in place wherever nothing else holds the
    /// container. Nothing changes on failure. The caller charges `cost` either
    /// way, so failed writes cannot do unpaid work.
    pub(crate) fn set_path(
        &mut self,
        keys: &[Val],
        value: Val,
        cost: &mut usize,
    ) -> Result<(), String> {
        // Check the whole path before measuring or writing any of it.
        let (mut at, mut removed, mut extra) = (&*self, None, 0);
        for (depth, name) in keys.iter().enumerate() {
            let last = depth + 1 == keys.len();
            let next = match (at, name) {
                (List(xs), Int(n)) => {
                    let n = usize::try_from(*n).map_err(|_| "KS_INDEX")?;
                    if last && n == xs.len() {
                        if n == caps::items() {
                            return Err(LIMIT.into());
                        }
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
                        if xs.len() == caps::items() {
                            return Err(LIMIT.into());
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
        let added = value.charged(keys.len(), cost)?;
        let removed = match removed {
            Some(v) => v.charged(keys.len(), cost)?,
            None => 0,
        };
        let held = match self {
            List(xs) => xs.size().get(),
            Map(xs) => xs.size().get(),
            _ => 0,
        };
        let held = if held == 0 {
            self.charged(0, cost)?
        } else {
            held
        };
        let total = (held + added + extra).saturating_sub(removed);
        if total > caps::rendered() {
            return Err(LIMIT.into());
        }
        let mut at = self;
        let mut size = total;
        let mut value = Some(value);
        for (depth, name) in keys.iter().enumerate() {
            let last = depth + 1 == keys.len();
            match (at, name) {
                (List(xs), Int(n)) => {
                    let n = *n as usize;
                    if xs.is_shared() {
                        *cost += xs.len();
                    }
                    xs.make_mut();
                    xs.size().set(size);
                    if last {
                        let items = xs.make_mut();
                        let value = value.take().ok_or("KS_STACK")?;
                        let before = items.capacity();
                        let gone = items.get(n).map_or(0, loose);
                        match items.get_mut(n) {
                            Some(slot) => *slot = covered(slot, value),
                            None => items.push(value),
                        }
                        let grown = (items.capacity() - before) * size_of::<Val>();
                        let added = grown + loose(&items[n]);
                        xs.reweigh(added, gone);
                        break;
                    }
                    at = &mut xs.make_mut()[n];
                }
                (Map(xs), Str(k)) => {
                    if xs.is_shared() {
                        *cost += xs.len();
                    }
                    xs.make_mut();
                    xs.size().set(size);
                    if last {
                        let items = xs.make_mut();
                        let value = value.take().ok_or("KS_STACK")?;
                        let value = match items.get(&**k) {
                            Some(old) => covered(old, value),
                            None => value,
                        };
                        let (before, mut added) = (items.len(), loose(&value));
                        let gone = items.insert(k.to_string(), value).as_ref().map_or(0, loose);
                        if items.len() > before {
                            added += key(k) + nodes(before + 1) - nodes(before);
                        }
                        xs.reweigh(added, gone);
                        break;
                    }
                    at = xs.make_mut().get_mut(&**k).ok_or("KS_KEY")?;
                }
                _ => return Err("KS_INDEX".into()),
            }
            // Only the root keeps a size: an inner one would miss later writes.
            size = 0;
        }
        Ok(())
    }
}

// Replacing a hidden entry keeps it hidden, as `set` does.
fn covered(old: &Val, value: Val) -> Val {
    match old {
        Hidden(_) => value.hide(),
        _ => value,
    }
}
