// Nested additive reductions with invariant assertions. Group the outer
// range by remainder, then propagate exact first and last values within
// each arithmetic progression. Non-affine operations require constants.
use super::{Op, Program, Val};
use std::ops::Range;

#[derive(Clone)]
enum Value {
    Linear(i64, i64),
    Constant(Val),
}

impl Value {
    fn new(v: Val) -> Self {
        match v {
            Val::Int(n) => Self::Linear(n, n),
            _ => Self::Constant(v),
        }
    }
    fn pair(self) -> Option<(i64, i64)> {
        match self {
            Self::Linear(a, b) => Some((a, b)),
            _ => None,
        }
    }
    fn constant(self) -> Option<Val> {
        match self {
            Self::Constant(v) => Some(v),
            Self::Linear(a, b) if a == b => Some(Val::Int(a)),
            _ => None,
        }
    }
}

struct Pass<'a> {
    program: &'a Program,
    locals: &'a [Val],
    slots: [Option<Value>; 32],
    counter: usize,
    period: i64,
    acc: usize,
}
impl Pass<'_> {
    fn get(&self, i: usize) -> Option<Value> {
        if i == self.acc {
            return None;
        }
        if i < self.counter {
            return Some(Value::new(self.locals[i].clone()));
        }
        self.slots.get(i - self.counter)?.clone()
    }
    fn put(&mut self, i: usize, v: Value) {
        self.slots[i - self.counter] = Some(v);
    }
    fn evaluate(&mut self, ops: &[Op], writes: Range<usize>, sum: bool) -> Option<(i64, i64)> {
        use Op::*;
        let mut stack: [Option<Value>; 16] = std::array::from_fn(|_| None);
        let mut depth = 0usize;
        macro_rules! pop {
            () => {{
                depth = depth.checked_sub(1)?;
                stack[depth].take()?
            }};
        }
        let mut adding = false;
        let mut pc = 0;
        while pc < ops.len() {
            let op = ops[pc];
            pc += 1;
            let key = |k: usize| &*self.program.strings[k];
            let value = match op {
                Load(s) if sum && !adding && s == self.acc && depth == 0 => {
                    adding = true;
                    continue;
                }
                Load(s) if s == self.counter => {
                    let (a, b) = self.get(s)?.pair()?;
                    if let [Int(m), Binary(k), ..] = &ops[pc..]
                        && key(*k) == "%"
                        && *m == self.period
                    {
                        pc += 2;
                        Value::new(Val::Int(a % m))
                    } else {
                        Value::Linear(a, b)
                    }
                }
                Load(s) => self.get(s)?,
                Int(n) => Value::Linear(n, n),
                Store(s) if !adding && depth == 1 && writes.contains(&s) => {
                    self.put(s, pop!());
                    continue;
                }
                AddInt | SubInt | MulInt => {
                    let (c, d) = pop!().pair()?;
                    let (a, b) = pop!().pair()?;
                    if matches!(op, MulInt) && a != b && c != d {
                        return None;
                    }
                    let calc = |x: i64, y| match op {
                        AddInt => x.checked_add(y),
                        SubInt => x.checked_sub(y),
                        _ => x.checked_mul(y),
                    };
                    Value::Linear(calc(a, c)?, calc(b, d)?)
                }
                Refine(k, false, false) => {
                    let rule = &self.program.rules[k];
                    // A `check:` runs once for each value, as written.
                    if !rule.hooks.is_empty() {
                        return None;
                    }
                    let v = pop!();
                    match v {
                        Value::Linear(a, b) if rule.base == "int" && rule.numbers.is_empty() => {
                            for n in [a, b] {
                                rule.check(Val::Int(n), false, false, &self.program.rules)
                                    .ok()?;
                            }
                            v
                        }
                        _ if matches!(rule.base, "int" | "handle" | "string") => Value::new(
                            rule.check(v.constant()?, false, false, &self.program.rules)
                                .ok()?,
                        ),
                        _ => return None,
                    }
                }
                Index => {
                    let idx = pop!().constant()?;
                    Value::new(pop!().constant()?.index(&idx).ok()?)
                }
                LocalField(s, k, false) if matches!(key(k as usize), "name" | "length") => {
                    Value::new(
                        self.get(s as usize)?
                            .constant()?
                            .field(key(k as usize))
                            .ok()?,
                    )
                }
                Binary(k) | Compare(k) if matches!(key(k), "==" | "!=" | "===" | "!==") => {
                    let rhs = pop!().constant()?;
                    let lhs = pop!().constant()?;
                    if !matches!((&lhs, &rhs), (Val::Str(_), Val::Str(_))) {
                        return None;
                    }
                    Value::new(lhs.binary(key(k), rhs).ok()?)
                }
                Assert => {
                    if !matches!(pop!().constant()?, Val::Bool(true)) {
                        return None;
                    }
                    Value::Constant(Val::Null)
                }
                Pop => {
                    pop!();
                    continue;
                }
                _ => return None,
            };
            *stack.get_mut(depth)? = Some(value);
            depth += 1;
        }
        if sum && adding && depth == 1 {
            stack[0].take()?.pair()
        } else if !sum && depth == 0 {
            Some((0, 0))
        } else {
            None
        }
    }
}

pub(super) fn apply(
    program: &Program,
    ops: &[Op],
    locals: &mut [Val],
    remaining: &mut usize,
) -> Option<()> {
    use Op::*;
    let &[
        RangeEnd(i, b, end),
        ref body @ ..,
        Clear(first, last),
        Advance(c, d, exit),
        Jump(back),
    ] = ops
    else {
        return None;
    };
    if ops.len() > 96
        || (i, b, end) != (c, d, exit)
        || end != (back + ops.len()) as u32
        || b != i + 1
        || first != b + 1
    {
        return None;
    }
    let j = body.iter().position(|op| matches!(op, RangeEnd(..)))?;
    let (prefix, inner) = body.split_at(j);
    let &[
        RangeEnd(k, l, out),
        ref expr @ ..,
        sign @ (AddInt | SubInt),
        Store(acc),
        Clear(start, stop),
        Advance(u, v, to),
        Jump(e),
    ] = inner
    else {
        return None;
    };
    if last < first
        || stop < start
        || k != last
        || l != k + 1
        || start != l + 1
        || stop - i > 32
        || acc >= i as usize
        || (k, l, out) != (u, v, to)
        || out != (e + inner.len()) as u32
        || out != exit - 3
        || !locals[first as usize..stop as usize]
            .iter()
            .all(|v| matches!(v, Val::Null))
    {
        return None;
    }
    let (Val::Int(lo), Val::Int(hi), Val::Int(total)) =
        (&locals[i as usize], &locals[b as usize], &locals[acc])
    else {
        return None;
    };
    let (lo, hi, total) = (*lo, *hi, i128::from(*total));
    let count = usize::try_from(lo.abs_diff(hi)).ok()?;
    if count < 64 || count > *remaining / ops.len() || lo.min(hi) < 0 && lo.max(hi) > 0 {
        return None;
    }
    let direction = if lo < hi { 1 } else { -1 };
    let period = prefix
        .windows(3)
        .find_map(|p| match p {
            [Load(s), Int(m @ 1..=16), Binary(op)]
                if *s == i as usize && &*program.strings[*op] == "%" =>
            {
                Some(*m as usize)
            }
            _ => None,
        })
        .unwrap_or(1);
    let hidden = |code: &[Op]| {
        code.iter()
            .filter(|op| matches!(op, LocalField(..)))
            .count()
    };
    let outer_steps = ops.len() - inner.len() + 1 + hidden(prefix);
    let inner_steps = inner.len() + hidden(expr);
    let (mut sum, mut min, mut max) = (total, total, total);
    let mut fuel = *remaining;
    let mut endpoint = None;
    for phase in 0..period {
        let n = (count - 1 - phase) / period + 1;
        let a = lo + direction * phase as i64;
        let z = a + direction * ((n - 1) * period) as i64;
        let mut pass = Pass {
            program,
            locals,
            slots: std::array::from_fn(|_| None),
            counter: i as usize,
            period: period as i64,
            acc,
        };
        pass.put(i as usize, Value::Linear(a, z));
        pass.put(b as usize, Value::Linear(hi, hi));
        pass.evaluate(prefix, first as usize..start as usize, false)?;
        let (Val::Int(x), Val::Int(y)) = (
            pass.get(k as usize)?.constant()?,
            pass.get(l as usize)?.constant()?,
        ) else {
            return None;
        };
        let length = usize::try_from(x.abs_diff(y)).ok()?;
        if length > 32 {
            return None;
        }
        fuel = fuel.checked_sub(n.checked_mul(outer_steps + length * inner_steps)?)?;
        if phase == (count - 1) % period {
            endpoint = Some(y);
        }
        for offset in 0..length {
            let cur = x + if x < y {
                offset as i64
            } else {
                -(offset as i64)
            };
            pass.put(k as usize, Value::Linear(cur, cur));
            pass.slots[(start - i) as usize..(stop - i) as usize].fill(None);
            let (p, q) = pass.evaluate(expr, start as usize..stop as usize, true)?;
            let direction = if matches!(sign, AddInt) { 1i128 } else { -1 };
            let (p, q) = (direction * i128::from(p), direction * i128::from(q));
            // Enclose every possible prefix before summing the progression.
            min += p.min(q).min(0) * n as i128;
            max += p.max(q).max(0) * n as i128;
            sum += (p + q) * n as i128 / 2;
        }
    }
    i64::try_from(min).ok()?;
    i64::try_from(max).ok()?;
    let endpoint = endpoint?;
    locals[acc] = Val::Int(i64::try_from(sum).ok()?);
    locals[i as usize] = Val::Int(hi);
    locals[k as usize] = Val::Int(endpoint);
    locals[l as usize] = Val::Int(endpoint);
    *remaining = fuel;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_headers_charge_their_exit_test_and_faults_leave_state_untouched() {
        use Op::*;
        // for i in 0..100 { let a = i + 3
        //   for j in 1..5 { let b = a; total += b + j } }
        let mut ops = [
            RangeEnd(1, 2, 24),
            Load(1),
            Int(3),
            AddInt,
            Store(3),
            Int(1),
            Store(4),
            Int(5),
            Store(5),
            RangeEnd(4, 5, 21),
            Load(3),
            Store(6),
            Load(0),
            Load(6),
            Load(4),
            AddInt,
            AddInt,
            Store(0),
            Clear(6, 7),
            Advance(4, 5, 21),
            Jump(9),
            Clear(3, 4),
            Advance(1, 2, 24),
            Jump(0),
        ];
        let p = Program::default();
        let initial = [
            Val::Int(0),
            Val::Int(0),
            Val::Int(100),
            Val::Null,
            Val::Null,
            Val::Null,
            Val::Null,
        ];
        let mut locals = initial.clone();
        let mut remaining = 100 * (13 + 4 * 12) - 1;
        assert_eq!(apply(&p, &ops, &mut locals, &mut remaining), None);
        assert_eq!(locals, initial);
        assert_eq!(remaining, 6099);
        remaining += 1;
        assert_eq!(apply(&p, &ops, &mut locals, &mut remaining), Some(()));
        assert_eq!(
            locals,
            [
                Val::Int(22000),
                Val::Int(100),
                Val::Int(100),
                Val::Null,
                Val::Int(5),
                Val::Int(5),
                Val::Null
            ]
        );
        assert_eq!(remaining, 0);
        let mut locals = initial.clone();
        ops[2] = Int(i64::MAX - 80);
        let mut remaining = 6100;
        assert_eq!(apply(&p, &ops, &mut locals, &mut remaining), None);
        assert_eq!(locals, initial);
        assert_eq!(remaining, 6100);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn denied_interior_values_and_late_failures_match_observed_execution() {
        for body in [
            "let a: Identifier = i + 1",
            "let a = i + 1",
            "let a = i * i",
        ] {
            let src = format!(
                "type Identifier with [int] {{ min: 1\nmax: 40000\nnot: [78] }}\nvar sum = 0\nfor i in 0..200 {{ {body}\nfor j in 0..8 {{ let term = a\nassert(term != 150)\nsum += term + j }} }}\necho sum"
            );
            let module = crate::modules::memory_source(&src, true).unwrap();
            let program = crate::compiler::compile(&[module]).unwrap().program;
            let mut observed = crate::runtime::Output::held();
            let slow = program.run_to(&mut observed, Some(&mut |_| true));
            let fast = program.run();
            match (slow, fast) {
                (Ok(()), Ok(value)) => assert_eq!(observed.text, value),
                (Err(a), Err(b)) => assert_eq!((a.code, a.body, a.pc), (b.code, b.body, b.pc)),
                other => panic!("{other:?}"),
            }
        }
    }
}
