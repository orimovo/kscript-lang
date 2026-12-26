// Exact reduction of integer ranges with one additive assignment. A candidate
// must be a pure expression of the counter and unchanged integer values.
// Any unsupported operation, uncertain bound or resource risk declines the
// entire reduction before the first visible write.
use super::{Op, Program, Val};

const MAX_OPS: usize = 16;
// The loaded accumulator, caller expression and a single leaf expression.
pub(super) const MAX_VALUES: usize = 1 + 2 * MAX_OPS;

pub(super) fn apply(
    program: &Program,
    ops: &[Op],
    locals: &mut [Val],
    remaining: &mut usize,
) -> Option<()> {
    let &[.., Op::Advance(counter, bound, _), Op::Jump(_)] = ops else {
        return None;
    };
    let read = |slot: usize| match locals[slot] {
        Val::Int(n) => Some(n),
        _ => None,
    };
    let (acc, value, cost) = fold(program, ops, read, *remaining)?;
    let stop = read(bound as usize)?;
    locals[acc] = Val::Int(value);
    locals[counter as usize] = Val::Int(stop);
    *remaining -= cost;
    Some(())
}

/// Return the accumulator slot, its value at the bound and exact step cost.
/// Both backends must guard the same input values, operand stack, frame,
/// deadline and fuel limits. Leave the bound itself for normal execution.
pub(crate) fn fold(
    program: &Program,
    ops: &[Op],
    read: impl Fn(usize) -> Option<i64>,
    remaining: usize,
) -> Option<(usize, i64, usize)> {
    use Op::*;
    let &[ref body @ .., Advance(counter, bound, exit), Jump(start)] = ops else {
        return None;
    };
    if exit != (start + ops.len()) as u32 {
        return None;
    }
    // Both range kinds can advance to the bound. The original RangeEnd
    // exits there, or the inclusive loop executes its last iteration there.
    let body = match body {
        [RangeEnd(c, b, e), rest @ ..] if (*c, *b, *e) == (counter, bound, exit) => rest,
        other => other,
    };
    let &[
        Load(acc),
        ref expr @ ..,
        sign @ (AddInt | SubInt),
        Store(dest),
    ] = body
    else {
        return None;
    };
    if acc != dest || acc == counter as usize || acc == bound as usize || expr.len() > MAX_OPS {
        return None;
    }
    let first = read(counter as usize)?;
    let stop = read(bound as usize)?;
    let count = usize::try_from(first.abs_diff(stop)).ok()?;
    // Amortise analysis and ensure the first four samples are in the range.
    if count < 64 || count > remaining / ops.len() {
        return None;
    }
    let mut steps = ops.len();
    let term = expression(expr, Some(program), &mut steps, &|slot| {
        if slot == acc {
            None
        } else if slot == counter as usize {
            Some(Term::range(first, stop))
        } else {
            Some(Term::constant(read(slot)?))
        }
    })?;
    let cost = count.checked_mul(steps)?;
    if cost > remaining {
        return None;
    }
    let value = term.accumulate(read(acc)?, count, matches!(sign, SubInt))?;
    Some((acc, value, cost))
}

// Evaluate only straight-line integer code. A call must bind every slot
// exactly once and return from a bounded leaf. Its instructions, including
// Return, are charged for every iteration just like caller instructions.
fn expression(
    ops: &[Op],
    calls: Option<&Program>,
    steps: &mut usize,
    load: &dyn Fn(usize) -> Option<Term>,
) -> Option<Term> {
    use Op::*;
    let mut stack = [Term::constant(0); MAX_OPS];
    let mut depth = 0usize;
    for &op in ops {
        let value = match op {
            Load(slot) => load(slot)?,
            Int(n) => Term::constant(n),
            AddInt | SubInt | MulInt => {
                depth = depth.checked_sub(2)?;
                stack[depth].combine(stack[depth + 1], op)?
            }
            Call(id, layout) => {
                let program = calls?;
                let callee = &program.bodies[id as usize];
                let args = &program.slots[layout as usize];
                if args.len() != callee.slots {
                    return None;
                }
                depth = depth.checked_sub(args.len())?;
                let end = callee
                    .ops
                    .iter()
                    .take(MAX_OPS)
                    .position(|op| matches!(op, Return))?;
                *steps += end + 1;
                expression(&callee.ops[..end], None, steps, &|slot| {
                    Some(stack[depth + args.iter().position(|&arg| arg == slot)?])
                })?
            }
            _ => return None,
        };
        stack[depth] = value;
        depth += 1;
    }
    (depth == 1).then_some(stack[0])
}

// A polynomial of degree at most three is determined by its first four
// samples. The interval covers every iteration, including unsampled ones.
#[derive(Clone, Copy)]
struct Term {
    degree: usize,
    samples: [i64; 4],
    lo: i64,
    hi: i64,
}

impl Term {
    fn constant(n: i64) -> Self {
        Self {
            degree: 0,
            samples: [n; 4],
            lo: n,
            hi: n,
        }
    }

    fn range(first: i64, stop: i64) -> Self {
        let step = if first < stop { 1 } else { -1 };
        let last = stop - step;
        Self {
            degree: 1,
            samples: std::array::from_fn(|i| first + i as i64 * step),
            lo: first.min(last),
            hi: first.max(last),
        }
    }

    fn combine(self, rhs: Self, op: Op) -> Option<Self> {
        let (degree, apply) = match op {
            Op::AddInt => (
                self.degree.max(rhs.degree),
                i64::checked_add as fn(i64, i64) -> Option<i64>,
            ),
            Op::SubInt => (self.degree.max(rhs.degree), i64::checked_sub as _),
            Op::MulInt => (self.degree + rhs.degree, i64::checked_mul as _),
            _ => return None,
        };
        if degree > 3 {
            return None;
        }
        // Each operator is affine in either input with the other held
        // constant. Its extrema over the rectangle occur at the corners.
        let corners = [
            apply(self.lo, rhs.lo)?,
            apply(self.lo, rhs.hi)?,
            apply(self.hi, rhs.lo)?,
            apply(self.hi, rhs.hi)?,
        ];
        let mut samples = self.samples;
        for (sample, right) in samples.iter_mut().zip(rhs.samples) {
            *sample = apply(*sample, right)?;
        }
        Some(Self {
            degree,
            samples,
            lo: *corners.iter().min()?,
            hi: *corners.iter().max()?,
        })
    }

    fn accumulate(self, initial: i64, count: usize, subtract: bool) -> Option<i64> {
        let n = count as i128;
        let update = |delta: i128| {
            let initial = i128::from(initial);
            i64::try_from(if subtract {
                initial.checked_sub(delta)?
            } else {
                initial.checked_add(delta)?
            })
            .ok()
        };
        // Mixed signs could cause a transient overflow even if the result
        // fits. Enclose all prefixes. One-sign sums are monotone.
        if self.lo < 0 && self.hi > 0 {
            update(n * i128::from(self.lo))?;
            update(n * i128::from(self.hi))?;
        }
        // Newton forward differences. Summing the kth binomial basis over
        // 0..n gives C(n, k+1), for either direction of counter movement.
        let mut diffs = self.samples.map(i128::from);
        let mut weight = n;
        let mut sum = 0i128;
        for k in 0..=self.degree {
            sum = sum.checked_add(weight.checked_mul(diffs[0])?)?;
            for j in 0..self.degree - k {
                diffs[j] = diffs[j + 1] - diffs[j];
            }
            weight = weight.checked_mul(n - k as i128 - 1)? / (k as i128 + 2);
        }
        update(sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::Body;

    #[test]
    fn exact_fuel_includes_named_calls_and_preserves_state_on_decline() {
        use Op::*;
        // n += difference(b: 3, a: i)
        let program = Program {
            bodies: vec![Body {
                slots: 2,
                ops: vec![Load(0), Load(1), SubInt, Return],
                #[cfg(any(feature = "host", feature = "parallel-exec"))]
                joins: Default::default(),
            }],
            slots: [vec![1, 0]].into_iter().collect(),
            ..Program::default()
        };
        let ops = [
            RangeEnd(1, 2, 9),
            Load(0),
            Int(3),
            Load(1),
            Call(0, 0),
            AddInt,
            Store(0),
            Advance(1, 2, 9),
            Jump(0),
        ];
        let mut locals = [Val::Int(11), Val::Int(0), Val::Int(100)];
        let mut fuel = 100 * (ops.len() + 4) - 1;
        assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), None);
        assert_eq!(fuel, 1299);
        assert_eq!(locals, [Val::Int(11), Val::Int(0), Val::Int(100)]);
        fuel += 1;
        assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), Some(()));
        assert_eq!(fuel, 0);
        assert_eq!(locals, [Val::Int(4661), Val::Int(100), Val::Int(100)]);
    }

    #[test]
    fn cubic_difference_sum_matches_both_counter_directions() {
        use Op::*;
        for (first, stop) in [(-400_i64, 237), (237, -400), (12, 210), (-12, -345)] {
            let i = Term::range(first, stop);
            let offset = i.combine(Term::constant(11), SubInt).unwrap();
            let square = offset.combine(offset, MulInt).unwrap();
            let cubic = i.combine(square, MulInt).unwrap();
            assert!(cubic.combine(i, MulInt).is_none());
            let step = if first < stop { 1 } else { -1 };
            let count = first.abs_diff(stop) as usize;
            let sum = (0..count as i64)
                .map(|k| first + k * step)
                .map(|x| x * (x - 11).pow(2))
                .sum::<i64>();
            assert_eq!(cubic.accumulate(123, count, false), Some(123 + sum));
            assert_eq!(cubic.accumulate(123, count, true), Some(123 - sum));
        }
    }

    #[cfg(feature = "debug")]
    #[test]
    fn observer_sees_every_iteration_and_callee() {
        let source =
            "fn add(x: int): int => x + 1\nvar n = 0\nfor i in 0..100 { n += add(i) }\necho n";
        let module = crate::modules::memory(source).unwrap();
        let program = crate::compiler::compile(&[module]).unwrap().program;
        let mut visits = 0;
        let mut output = crate::runtime::Output::held();
        program
            .run_to(
                &mut output,
                Some(&mut |live| {
                    if live.frame.body == 1 && live.frame.pc == 0 {
                        visits += 1;
                    }
                    true
                }),
            )
            .unwrap();
        assert_eq!(visits, 100);
        assert_eq!(output.text, "5050\n");
    }
}
