//! Index and field assignment. Kept apart from `values` so the production CLI,
//! which never compiles it, neither links nor embeds it.
use crate::values::{
    Discard, LIMIT, MAX_BYTES, MAX_ITEMS, Renderer,
    Val::{self, *},
};

impl Val {
    /// Bytes this value renders to, refusing one too deep or too large to hold.
    fn measure(&self, depth: usize) -> Result<usize, String> {
        let mut out = Discard;
        let mut target = Renderer {
            out: &mut out,
            remaining: MAX_BYTES,
            overflowed: false,
        };
        self.render(&mut target, depth)?;
        Ok(MAX_BYTES - target.remaining)
    }

    /// `root[k1][k2] = value`, in place wherever nothing else holds the
    /// container. Returns the steps to charge. Nothing changes on failure.
    pub(crate) fn set_path(&mut self, keys: &[Val], value: Val) -> Result<usize, String> {
        let added = value.measure(keys.len())?;
        // Check the whole path before writing any of it.
        let (mut at, mut removed, mut extra) = (&*self, 0, 0);
        for (depth, key) in keys.iter().enumerate() {
            let last = depth + 1 == keys.len();
            let next = match (at, key) {
                (List(xs), Int(n)) => {
                    let n = usize::try_from(*n).map_err(|_| "KS_INDEX")?;
                    if last && n == xs.len() {
                        if n == MAX_ITEMS {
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
                        if xs.len() == MAX_ITEMS {
                            return Err(LIMIT.into());
                        }
                        extra = k.len() + if xs.is_empty() { 2 } else { 4 };
                    }
                    found
                }
                _ => return Err("KS_INDEX".into()),
            };
            match next {
                Some(v) if last => removed = v.measure(keys.len())?,
                Some(v) => at = v,
                None => {}
            }
        }
        let mut cost = 0;
        let held = match self {
            List(xs) => xs.size().get(),
            Map(xs) => xs.size().get(),
            _ => 0,
        };
        let held = if held == 0 {
            let size = self.measure(0)?;
            cost += size / 16;
            size
        } else {
            held
        };
        let total = (held + added + extra).saturating_sub(removed);
        if total > MAX_BYTES {
            return Err(LIMIT.into());
        }
        cost += added / 16;
        let mut at = self;
        let mut size = total;
        let mut value = Some(value);
        for (depth, key) in keys.iter().enumerate() {
            let last = depth + 1 == keys.len();
            match (at, key) {
                (List(xs), Int(n)) => {
                    let n = *n as usize;
                    if xs.is_shared() {
                        cost += xs.len();
                    }
                    xs.make_mut();
                    xs.size().set(size);
                    let items = xs.make_mut();
                    if last {
                        let value = value.take().ok_or("KS_STACK")?;
                        if n == items.len() {
                            items.push(value);
                        } else {
                            items[n] = value;
                        }
                        break;
                    }
                    at = &mut items[n];
                }
                (Map(xs), Str(k)) => {
                    if xs.is_shared() {
                        cost += xs.len();
                    }
                    xs.make_mut();
                    xs.size().set(size);
                    let items = xs.make_mut();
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
        Ok(cost)
    }
}
