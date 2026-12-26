// Checked affine recurrences. Each iteration updates one integer from its
// previous value and invariant coefficients, optionally takes its remainder
// and optionally adds or subtracts the new value from a second integer.
use super::{Op, Program, Val};

pub(super) fn apply(
    program: &Program,
    ops: &[Op],
    locals: &mut [Val],
    remaining: &mut usize,
) -> Option<()> {
    use Op::*;
    let &[ref body @ .., Advance(counter, bound, exit), Jump(start)] = ops else {
        return None;
    };
    if exit != (start + ops.len()) as u32 || bound != counter + 1 {
        return None;
    }
    let body = match body {
        [RangeEnd(c, b, e), rest @ ..] if (*c, *b, *e) == (counter, bound, exit) => rest,
        other => other,
    };

    let read = |slot: usize| match locals[slot] {
        Val::Int(n) => Some(n),
        _ => None,
    };
    let stop = read(bound as usize)?;
    let count = usize::try_from(read(counter as usize)?.abs_diff(stop)).ok()?;
    if count < 64 || count > *remaining / ops.len() {
        return None;
    }

    let &[Load(state), ref rest @ ..] = body else {
        return None;
    };
    if state >= counter as usize {
        return None;
    }
    let (expr, accumulator, subtract) = match rest {
        [
            expr @ ..,
            Store(d),
            Load(a),
            Load(s),
            sign @ (AddInt | SubInt),
            Store(b),
        ] if *d == state && *s == state && a == b && *a < counter as usize && *a != state => {
            (expr, Some(*a), matches!(sign, SubInt))
        }
        [expr @ .., Store(d)] if *d == state => (expr, None, false),
        _ => return None,
    };
    let invariant = |op: &Op| match *op {
        Int(n) => Some(n),
        Load(slot) if slot != counter as usize && slot != state && Some(slot) != accumulator => {
            read(slot)
        }
        _ => None,
    };
    let (expr, scale) = match expr {
        [m, MulInt, tail @ ..] => (tail, invariant(m)?),
        other => (other, 1),
    };
    let (expr, offset) = match expr {
        [b, AddInt, tail @ ..] => (tail, invariant(b)?),
        [b, SubInt, tail @ ..] => (tail, invariant(b)?.checked_neg()?),
        other => (other, 0),
    };
    let modulus = match expr {
        [m, Binary(k)] if &*program.strings[*k] == "%" => Some(Modulus::new(invariant(m)?)),
        [] => None,
        _ => return None,
    };

    // Keep both values unboxed. Commit only after the last successful
    // iteration so ordinary execution reports the original fault and span.
    let mut value = read(state)?;
    let mut sum = match accumulator {
        Some(slot) => read(slot)?,
        None => 0,
    };
    for _ in 0..count {
        value = value.checked_mul(scale)?.checked_add(offset)?;
        if let Some(m) = &modulus {
            value = m.remainder(value)?;
        }
        if accumulator.is_some() {
            sum = if subtract {
                sum.checked_sub(value)?
            } else {
                sum.checked_add(value)?
            };
        }
    }
    locals[state] = Val::Int(value);
    if let Some(slot) = accumulator {
        locals[slot] = Val::Int(sum);
    }
    locals[counter as usize] = Val::Int(stop);
    *remaining -= count * ops.len();
    Some(())
}

pub(super) struct Modulus {
    divisor: i64,
    reciprocal: u64,
}

impl Modulus {
    pub(super) fn new(divisor: i64) -> Self {
        let reciprocal = if divisor > 0 {
            u64::MAX / divisor as u64
        } else {
            0
        };
        Self {
            divisor,
            reciprocal,
        }
    }

    #[inline(always)]
    pub(super) fn remainder(&self, value: i64) -> Option<i64> {
        let m = self.divisor;
        if value < 0 || m <= 0 {
            return value.checked_rem(m);
        }
        // The rounded-down reciprocal errs by at most 2^-64, so the
        // estimated quotient is exact or one too small. Its product with
        // m is at most value, and one correction suffices.
        let quotient = ((u128::from(value as u64) * u128::from(self.reciprocal)) >> 64) as i64;
        let r = value - quotient * m;
        Some(if r >= m { r - m } else { r })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invariant_remainder_matches_checked_integer_semantics() {
        for divisor in [
            i64::MIN,
            -7,
            -1,
            0,
            1,
            2,
            3,
            13,
            1 << 32,
            i64::MAX - 2,
            i64::MAX,
        ] {
            let modulus = Modulus::new(divisor);
            for value in [
                i64::MIN,
                -1,
                0,
                1,
                divisor.saturating_sub(1),
                divisor,
                divisor.saturating_add(1),
                i64::MAX - 1,
                i64::MAX,
            ] {
                assert_eq!(modulus.remainder(value), value.checked_rem(divisor));
            }
        }
    }

    #[test]
    fn fuel_and_faults_preserve_all_state_on_decline() {
        use Op::*;
        let program = Program {
            strings: vec!["%".into()],
            ..Program::default()
        };
        let ops = [
            RangeEnd(3, 4, 13),
            Load(0),
            Int(3),
            MulInt,
            Load(2),
            Binary(0),
            Store(0),
            Load(1),
            Load(0),
            AddInt,
            Store(1),
            Advance(3, 4, 13),
            Jump(0),
        ];
        let cost = ops.len() * 100;
        let initial = [7, 0, 17, 100, 0].map(Val::Int);
        for (total, divisor, budget) in
            [(0, 17, cost - 1), (0, 0, cost), (i64::MAX - 100, 17, cost)]
        {
            let mut locals = initial.clone();
            locals[1] = Val::Int(total);
            locals[2] = Val::Int(divisor);
            let before = locals.clone();
            let mut fuel = budget;
            assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), None);
            assert_eq!(locals, before);
            assert_eq!(fuel, budget);
        }
        // Near the VM stack/frame limits no scalar plan may execute.
        let mut locals = initial.clone();
        let mut fuel = cost;
        super::super::Ranges::default().visit(
            &program,
            (0, 0),
            &ops,
            &mut locals,
            &mut fuel,
            false,
        );
        assert_eq!(locals, initial);
        assert_eq!(fuel, cost);
        locals[2] = Val::Null;
        assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), None);
        assert_eq!(fuel, cost);
        let mut locals = initial;
        assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), Some(()));
        assert_eq!(fuel, 0);
        let (mut x, mut sum) = (7, 0);
        for _ in 0..100 {
            x = x * 3 % 17;
            sum += x;
        }
        assert_eq!(locals, [x, sum, 17, 0, 0].map(Val::Int));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debugger_observes_each_store() {
        let source = "var x = 5\nfor i in 0..100 { x = (x * 3) % 19 }";
        let module = crate::modules::memory(source).unwrap();
        let program = crate::compiler::compile(&[module]).unwrap().program;
        let mut stores = 0;
        program
            .run_to(
                &mut crate::runtime::Output::held(),
                Some(&mut |live| {
                    if matches!(live.moment, crate::vm::Moment::Step(Op::Store(0))) {
                        stores += 1;
                    }
                    true
                }),
            )
            .unwrap();
        assert_eq!(stores, 101);
    }
}
