// Runtime shared with generated applications. The compiler has proved that
// the only changes surviving an iteration are the counter and an integer
// sum. Its update is periodic or has a constant first difference.
use crate::values::Val;

#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub counter: usize,
    pub bound: usize,
    pub acc: usize,
    pub steps: usize,
    pub period: usize,
    pub slope: i64,
    pub subtract: bool,
}

#[derive(Default)]
pub struct Cycle {
    pending: usize,
    next_fuel: usize,
    next_counter: i64,
    first: i64,
    min: i64,
    max: i64,
}

impl Cycle {
    /// Run one complete period normally, including all assertions, stack
    /// checks and dynamic casts. Only then can subsequent periods be reused.
    /// Returns true while sampling, false on completion or a declined proof.
    pub fn observe(&mut self, plan: Plan, locals: &mut [Val], remaining: &mut usize) -> bool {
        let (Val::Int(i), Val::Int(stop), Val::Int(total)) = (
            &locals[plan.counter],
            &locals[plan.bound],
            &locals[plan.acc],
        ) else {
            self.pending = 0;
            return false;
        };
        let (i, stop, total) = (*i, *stop, *total);
        let distance = i.abs_diff(stop);
        // Signed remainder does not repeat across zero. Require enough fuel
        // for the entire range, otherwise leave the fault to normal execution.
        if plan.slope == 0 && i.min(stop) < 0 && i.max(stop) > 0
            || distance > (*remaining / plan.steps) as u64
        {
            self.pending = 0;
            return false;
        }
        let count = distance as usize;
        if self.pending == 0 {
            if count < 4 || count < 2 * plan.period {
                return false;
            }
            self.pending = plan.period;
            self.first = total;
            self.min = total;
            self.max = total;
        } else {
            // A sample continues only at the very next iteration. Anything
            // else re-entered the loop, so the earlier values are unrelated.
            if *remaining != self.next_fuel || i != self.next_counter {
                self.pending = 0;
                return false;
            }
            self.min = self.min.min(total);
            self.max = self.max.max(total);
            self.pending -= 1;
            if self.pending == 0 {
                if plan.slope != 0 {
                    let step = if i < stop { plan.slope } else { -plan.slope };
                    if let Some(value) = self.affine(total, count, step, plan.subtract) {
                        locals[plan.acc] = Val::Int(value);
                        locals[plan.counter] = Val::Int(stop);
                        *remaining -= count * plan.steps;
                    }
                    return false;
                }
                let cycles = count / plan.period;
                let skip = cycles * plan.period;
                let delta = (i128::from(total) - i128::from(self.first)) * cycles as i128;
                // At each phase, the same partial sum shifts linearly with
                // the number of complete periods. Bound both extrema in the
                // final period before changing the accumulator or counter.
                if i64::try_from(i128::from(self.min) + delta).is_ok()
                    && i64::try_from(i128::from(self.max) + delta).is_ok()
                {
                    let steps = skip as i64;
                    locals[plan.acc] = Val::Int((i128::from(total) + delta) as i64);
                    locals[plan.counter] = Val::Int(if i < stop { i + steps } else { i - steps });
                    *remaining -= skip * plan.steps;
                }
                return false;
            }
        }
        self.next_fuel = *remaining - plan.steps;
        self.next_counter = if i < stop { i + 1 } else { i.wrapping_sub(1) };
        true
    }

    // The sampled contribution is known to have succeeded. Check the
    // opposite endpoint of the linear expression and bound every following
    // partial sum before applying the arithmetic-series identity.
    fn affine(&self, total: i64, count: usize, step: i64, subtract: bool) -> Option<i64> {
        let n = count as i128;
        let total = i128::from(total);
        let initial = total - i128::from(self.first);
        let delta = if subtract { -step } else { step } as i128;
        let last = initial + n * delta;
        i64::try_from(if subtract { -last } else { last }).ok()?;
        i64::try_from(total + n * (initial + delta)).ok()?;
        i64::try_from(total + n * last).ok()?;
        i64::try_from(total + n * initial + delta * n * (n + 1) / 2).ok()
    }
}
