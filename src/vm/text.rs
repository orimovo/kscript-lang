// Memoize a pure projection of immutable list entries for one range.
// The index can depend on the previous integer state. Only successful
// projections are cached, keyed by the actual index, and all writes are
// speculative until the entire range succeeds with its original step cost.
use super::{Op, Program, Val, integers::Modulus, reduction};
use crate::values::Text;

// Bound the scratch space and virtual operand stack, including LocalField.
const MAX: usize = reduction::MAX_VALUES - 1;

pub(super) fn apply(
    program: &Program,
    ops: &[Op],
    locals: &mut [Val],
    remaining: &mut usize,
) -> Option<()> {
    use Op::*;
    let &[
        RangeEnd(counter, bound, exit),
        ref body @ ..,
        Store(acc),
        Clear(start, end),
        Advance(c, b, d),
        Jump(back),
    ] = ops
    else {
        return None;
    };
    if (c, b, d) != (counter, bound, exit)
        || exit != (back + ops.len()) as u32
        || body.len() > MAX
        || bound != counter + 1
        || start != bound + 1
        || end <= start
        || end - start > MAX as u32
        || acc >= counter as usize
        || !locals[start as usize..end as usize]
            .iter()
            .all(|v| matches!(v, Val::Null))
    {
        return None;
    }
    let read = |i: usize| match locals[i] {
        Val::Int(n) => Some(n),
        _ => None,
    };
    let mut i = read(counter as usize)?;
    let stop = read(bound as usize)?;
    let count = usize::try_from(i.abs_diff(stop)).ok()?;
    let steps = ops.len()
        + body
            .iter()
            .filter(|op| matches!(op, LocalField(..)))
            .count();
    if count < 64 || count > *remaining / steps {
        return None;
    }
    let (projection, subtract) = match body {
        [rest @ .., AddInt] => (rest, false),
        [rest @ .., SubInt] => (rest, true),
        [rest @ .., Binary(k), Cast(t)] if &*program.strings[*t] == "int" => (
            rest,
            match &*program.strings[*k] {
                "+" => false,
                "-" => true,
                _ => return None,
            },
        ),
        _ => return None,
    };
    // A local index is computed from the counter, or from a separate
    // persistent integer updated immediately before computing that index.
    let (input, transform, dest, after) = assignment(program, projection)?;
    let (step, index, expr) = if dest == start as usize && input == counter as usize {
        (None, transform, after)
    } else {
        if input != dest || dest >= counter as usize || input == acc {
            return None;
        }
        let (source, index, dest, expr) = assignment(program, after)?;
        if source != input || dest != start as usize {
            return None;
        }
        (Some(transform), index, expr)
    };
    let mut state = read(input)?;
    let mut total = read(acc)?;
    let direction = if i < stop { 1 } else { -1 };
    let mut cache = [None; 16];
    for _ in 0..count {
        state = match &step {
            Some(update) => update.eval(state)?,
            None => i,
        };
        let key = index.eval(state)?;
        let slot = &mut cache[key as usize % 16];
        let contribution = match *slot {
            Some((cached, n)) if cached == key => n,
            _ => {
                let n = project(
                    program,
                    expr,
                    locals,
                    acc,
                    input,
                    start as usize..end as usize,
                    key,
                )?;
                *slot = Some((key, n));
                n
            }
        };
        total = if subtract {
            total.checked_sub(contribution)?
        } else {
            total.checked_add(contribution)?
        };
        i += direction;
    }
    if step.is_some() {
        locals[input] = Val::Int(state);
    }
    locals[counter as usize] = Val::Int(stop);
    locals[acc] = Val::Int(total);
    *remaining -= count * steps;
    Some(())
}

struct Transform {
    multiplier: i64,
    offset: i64,
    modulus: Option<Modulus>,
}

impl Transform {
    #[inline(always)]
    fn eval(&self, input: i64) -> Option<i64> {
        let n = input
            .checked_mul(self.multiplier)?
            .checked_add(self.offset)?;
        match &self.modulus {
            Some(m) => m.remainder(n),
            None => Some(n),
        }
    }
}

fn assignment<'a>(program: &Program, ops: &'a [Op]) -> Option<(usize, Transform, usize, &'a [Op])> {
    use Op::*;
    let [Load(source), tail @ ..] = ops else {
        return None;
    };
    let (multiplier, tail) = match tail {
        [Int(m), MulInt, tail @ ..] => (*m, tail),
        tail => (1, tail),
    };
    let (offset, tail) = match tail {
        [Int(b), AddInt, tail @ ..] => (*b, tail),
        [Int(b), SubInt, tail @ ..] => (b.checked_neg()?, tail),
        tail => (0, tail),
    };
    let (modulus, tail) = match tail {
        [Int(m), Binary(k), tail @ ..] if &*program.strings[*k] == "%" => {
            (Some(Modulus::new(*m)), tail)
        }
        tail => (None, tail),
    };
    let [Store(dest), tail @ ..] = tail else {
        return None;
    };
    Some((
        *source,
        Transform {
            multiplier,
            offset,
            modulus,
        },
        *dest,
        tail,
    ))
}

#[derive(Clone, Copy)]
enum Item<'a> {
    Text(&'a str),
    List(&'a [Val]),
    Int(i64),
    Bool(bool),
    Null,
}

fn borrowed(value: &Val) -> Option<Item<'_>> {
    match value {
        Val::Str(s) => Some(Item::Text(s)),
        Val::List(xs) => Some(Item::List(xs)),
        Val::Int(n) => Some(Item::Int(*n)),
        _ => None,
    }
}

// Only the index and immutable inputs may affect the summand. Prove this
// while evaluating it. Unsupported instructions and failures resume the
// original interpreter with the starting state, fuel and error location.
fn project(
    program: &Program,
    ops: &[Op],
    locals: &[Val],
    acc: usize,
    state: usize,
    temps: std::ops::Range<usize>,
    key: i64,
) -> Option<i64> {
    use Op::*;
    let mut stack = [Item::Null; MAX];
    let mut vars = [None; MAX];
    vars[0] = Some(Item::Int(key));
    let mut adding = false;
    let mut depth = 0usize;
    for &op in ops {
        let load = |slot| {
            if temps.contains(&slot) {
                vars[slot - temps.start]
            } else if slot < temps.start - 2 && slot != acc && slot != state {
                borrowed(&locals[slot])
            } else {
                None
            }
        };
        let item = match op {
            Load(slot) if slot == acc && depth == 0 && !adding => {
                // Keep the accumulator outside the expression stack.
                adding = true;
                continue;
            }
            Load(slot) => load(slot)?,
            Int(n) => Item::Int(n),
            String(k) => Item::Text(&program.strings[k]),
            Store(slot) if !adding && depth == 1 && temps.contains(&slot) => {
                vars[slot - temps.start] = Some(stack[0]);
                depth = 0;
                continue;
            }
            Index => {
                depth = depth.checked_sub(2)?;
                let (Item::List(xs), Item::Int(idx)) = (stack[depth], stack[depth + 1]) else {
                    return None;
                };
                borrowed(xs.get(usize::try_from(idx).ok()?)?)?
            }
            Method(k, 1) => {
                depth = depth.checked_sub(2)?;
                let (Item::Text(text), Item::Text(sep)) = (stack[depth], stack[depth + 1]) else {
                    return None;
                };
                let before = match &*program.strings[k as usize] {
                    "before" => true,
                    "after" => false,
                    _ => return None,
                };
                Item::Text(Text::segment(text, sep, before, false))
            }
            Binary(k) | Compare(k) => {
                depth = depth.checked_sub(2)?;
                let (Item::Text(a), Item::Text(b)) = (stack[depth], stack[depth + 1]) else {
                    return None;
                };
                Item::Bool(match &*program.strings[k] {
                    "==" | "===" => a == b,
                    "!=" | "!==" => a != b,
                    _ => return None,
                })
            }
            Assert => {
                depth = depth.checked_sub(1)?;
                if !matches!(stack[depth], Item::Bool(true)) {
                    return None;
                }
                Item::Null
            }
            Pop => {
                depth = depth.checked_sub(1)?;
                continue;
            }
            LocalField(slot, k, false) if &*program.strings[k as usize] == "length" => {
                let Item::Text(text) = load(slot as usize)? else {
                    return None;
                };
                Item::Int(text.chars().count() as i64)
            }
            Cast(k)
                if &*program.strings[k] == "int"
                    && depth > 0
                    && matches!(stack[depth - 1], Item::Int(_)) =>
            {
                continue;
            }
            _ => return None,
        };
        stack[depth] = item;
        depth += 1;
    }
    match stack[0] {
        Item::Int(n) if depth == 1 && adding => Some(n),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::Shared;

    fn fixture(bad: bool) -> (Program, Vec<Op>, Vec<Val>) {
        use Op::*;
        let program = Program {
            strings: ["%", "💡", "after", "length", "==", "+", "int"]
                .map(Into::into)
                .to_vec(),
            ..Program::default()
        };
        // state = (state + 1) % 17
        // let key = state
        // let field = rows[key]->after("💡")
        // assert(field == expected[key])
        // total += field.length
        let ops = vec![
            RangeEnd(4, 5, 30),
            Load(2),
            Int(1),
            AddInt,
            Int(17),
            Binary(0),
            Store(2),
            Load(2),
            Store(6),
            Load(0),
            Load(6),
            Index,
            String(1),
            Method(2, 1),
            Store(7),
            Load(7),
            Load(1),
            Load(6),
            Index,
            Binary(4),
            Assert,
            Pop,
            Load(3),
            LocalField(7, 3, false),
            Binary(5),
            Cast(6),
            Store(3),
            Clear(6, 8),
            Advance(4, 5, 30),
            Jump(0),
        ];
        let mut rows = vec![];
        let mut expected = vec![];
        for i in 0..17 {
            let value = "猫".repeat(i);
            rows.push(Val::Str(format!("header💡{value}").into()));
            expected.push(Val::Str(if bad && i == 16 {
                "mismatch".into()
            } else {
                value.into()
            }));
        }
        let locals = vec![
            Val::List(Shared::new(rows)),
            Val::List(Shared::new(expected)),
            Val::Int(0),
            Val::Int(0),
            Val::Int(172),
            Val::Int(0),
            Val::Null,
            Val::Null,
        ];
        (program, ops, locals)
    }

    #[test]
    fn collision_eviction_keeps_original_cost_and_final_state() {
        let (program, ops, mut locals) = fixture(false);
        let mut fuel = (ops.len() + 1) * 172;
        assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), Some(()));
        assert_eq!(fuel, 0);
        assert_eq!(
            &locals[2..],
            &[
                Val::Int(2),
                Val::Int(1363),
                Val::Int(0),
                Val::Int(0),
                Val::Null,
                Val::Null
            ]
        );
    }

    #[test]
    fn a_late_failure_or_short_budget_preserves_every_slot_for_replay() {
        for (bad, sum, missing) in [(true, 0, 0), (false, i64::MAX - 500, 0), (false, 0, 1)] {
            let (program, ops, mut locals) = fixture(bad);
            locals[3] = Val::Int(sum);
            let original = locals.clone();
            let budget = (ops.len() + 1) * 172 - missing;
            let mut fuel = budget;
            assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), None);
            assert_eq!(fuel, budget);
            assert_eq!(locals, original);
        }
    }

    #[test]
    fn unused_entries_are_not_evaluated_and_mutable_inputs_cannot_be_cached() {
        let (program, mut ops, mut locals) = fixture(true);
        // A constant state never visits the mismatching entry.
        ops[2] = Op::Int(0);
        let mut fuel = 10_000;
        assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), Some(()));
        assert_eq!(locals[3], Val::Int(0));

        for slot in [2, 3, 4] {
            // A summand using the changing state, total or counter cannot
            // be reused merely because two indices happen to coincide.
            let (program, mut ops, mut locals) = fixture(false);
            ops[23] = Op::Load(slot);
            let before = locals.clone();
            let mut fuel = 10_000;
            assert_eq!(apply(&program, &ops, &mut locals, &mut fuel), None);
            assert_eq!(fuel, 10_000);
            assert_eq!(locals, before);
        }
    }
}
