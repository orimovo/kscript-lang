// Eligibility for range reductions with a periodic or affine summand.
// Only immutable operands and checked subexpressions can contribute.
// Reject unrecognised effects by default.
use super::{Op, Program, cycle::Plan};

const LIMIT: usize = 64;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Unknown,
    Integer,
    Text,
}

pub(crate) fn analyze(program: &Program, ops: &[Op]) -> Option<Plan> {
    use Kind::*;
    use Op::*;
    let &[ref body @ .., Advance(counter, bound, exit), Jump(start)] = ops else {
        return None;
    };
    if ops.len() > LIMIT || exit != (start + ops.len()) as u32 || bound != counter + 1 {
        return None;
    }
    let body = match body {
        [RangeEnd(c, b, e), rest @ ..] if (*c, *b, *e) == (counter, bound, exit) => rest,
        other => other,
    };
    let (body, temp_count) = match body {
        [rest @ .., Clear(a, b)] if *a == bound + 1 => (rest, b - a),
        other => (other, 0),
    };
    let key = |k: usize| &*program.strings[k];
    // A dynamic + can concatenate or convert values. Only accept it when
    // the right-hand side itself is proved to yield an integer on success.
    let (body, acc, dynamic, subtract) = match body {
        [rest @ .., op @ (AddInt | SubInt), Store(a)] => (rest, *a, false, matches!(op, SubInt)),
        [rest @ .., Binary(k), Cast(t), Store(a)]
            if matches!(key(*k), "+" | "-") && key(*t) == "int" =>
        {
            (rest, *a, true, key(*k) == "-")
        }
        _ => return None,
    };
    if acc >= counter as usize {
        return None;
    }
    // An invariant value followed by ± counter has a constant first
    // difference. Bound it independently of the accumulator at runtime.
    // Plain scalar expressions are already covered by polynomial lowering.
    let (body, slope) = match body {
        [rest @ .., Load(c), op @ (AddInt | SubInt)]
            if *c == counter as usize && temp_count != 0 =>
        {
            (rest, if matches!(op, AddInt) { 1 } else { -1 })
        }
        _ => (body, 0),
    };
    let mut stack = [Unknown; LIMIT];
    let mut temps = [None; LIMIT];
    let mut steps = ops.len();
    let mut depth = 0usize;
    let mut period = None;
    let mut adding = false;
    let mut pc = 0;
    while pc < body.len() {
        let load = |slot| {
            if slot == counter as usize || slot == acc {
                None
            } else if slot <= bound as usize {
                Some(Unknown)
            } else {
                *temps.get(slot - bound as usize - 1)?
            }
        };
        let op = body[pc];
        pc += 1;
        let kind = match op {
            Load(slot) if slot == acc && depth == 0 && !adding => {
                // Interpret the summand on a fresh stack. It must not consume
                // or otherwise depend on the already loaded accumulator.
                adding = true;
                continue;
            }
            Load(slot) if slot == counter as usize => {
                let [Int(divisor @ 1..=64), Binary(k), ..] = &body[pc..] else {
                    return None;
                };
                if slope != 0 || key(*k) != "%" || period.is_some_and(|p| p != *divisor as usize) {
                    return None;
                }
                period = Some(*divisor as usize);
                pc += 2;
                Integer
            }
            Load(slot) => load(slot)?,
            Int(_) => Integer,
            String(_) => Text,
            Bool(_) | Null => Unknown,
            Store(slot)
                if !adding
                    && depth == 1
                    && slot > bound as usize
                    && slot <= (bound + temp_count) as usize =>
            {
                *temps.get_mut(slot - bound as usize - 1)? = Some(stack[0]);
                depth = 0;
                continue;
            }
            Pop => {
                depth = depth.checked_sub(1)?;
                continue;
            }
            Assert if depth > 0 => {
                stack[depth - 1] = Unknown;
                continue;
            }
            Index => {
                depth = depth.checked_sub(2)?;
                Unknown
            }
            Binary(k) | Compare(k)
                if matches!(
                    key(k),
                    "==" | "!=" | "===" | "!==" | "<" | "<=" | ">" | ">=" | "%"
                ) =>
            {
                depth = depth.checked_sub(2)?;
                Unknown
            }
            AddInt | SubInt | MulInt => {
                depth = depth.checked_sub(2)?;
                Integer
            }
            Cast(k) if key(k) == "int" => {
                depth = depth.checked_sub(1)?;
                Integer
            }
            LocalField(slot, k, false) if key(k as usize) == "length" => {
                steps += 1;
                if load(slot as usize)? == Text {
                    Integer
                } else {
                    Unknown
                }
            }
            LocalField(slot, k, false) if key(k as usize) == "name" => {
                steps += 1;
                load(slot as usize)?;
                Unknown
            }
            Field(k, false) if key(k) == "length" => {
                depth = depth.checked_sub(1)?;
                if stack[depth] == Text {
                    Integer
                } else {
                    Unknown
                }
            }
            Method(k, arity) => {
                depth = depth.checked_sub((arity + 1) as usize)?;
                match key(k as usize) {
                    "before" | "after" | "trim" | "upper" | "lower" | "title" | "toString" => Text,
                    "count" | "countOf" | "indexOf" => Integer,
                    "toInt" if arity == 0 => Integer,
                    _ => return None,
                }
            }
            _ => return None,
        };
        stack[depth] = kind;
        depth += 1;
    }
    if !adding || depth != 1 || dynamic && stack[0] != Integer {
        return None;
    }
    Some(Plan {
        counter: counter as usize,
        bound: bound as usize,
        acc,
        steps,
        period: if slope == 0 { period? } else { 1 },
        slope,
        subtract,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Val;
    use crate::vm::cycle::Cycle;

    #[test]
    fn step_cost_includes_local_fields_and_only_charges_complete_cycles() {
        use Op::*;
        let program = Program {
            strings: ["%", "trim", "length", "+", "int"].map(Into::into).to_vec(),
            ..Program::default()
        };
        // let field = rows[i % 2]->trim()
        // total += field.length
        let ops = [
            RangeEnd(2, 3, 16),
            Load(0),
            Load(2),
            Int(2),
            Binary(0),
            Index,
            Method(1, 0),
            Store(4),
            Load(1),
            LocalField(4, 2, false),
            Binary(3),
            Cast(4),
            Store(1),
            Clear(4, 5),
            Advance(2, 3, 16),
            Jump(0),
        ];
        let plan = analyze(&program, &ops).unwrap();
        assert_eq!(plan.steps, 17);
        assert_eq!(plan.period, 2);
        let mut cycle = Cycle::default();
        let mut fuel = 101 * 17;
        let mut locals = [
            Val::Null,
            Val::Int(0),
            Val::Int(0),
            Val::Int(101),
            Val::Null,
        ];
        assert!(cycle.observe(plan, &mut locals, &mut fuel));
        // The two ordinary iterations contribute lengths of 3 and 4.
        locals[1] = Val::Int(3);
        locals[2] = Val::Int(1);
        fuel -= 17;
        assert!(cycle.observe(plan, &mut locals, &mut fuel));
        locals[1] = Val::Int(7);
        locals[2] = Val::Int(2);
        fuel -= 17;
        assert!(!cycle.observe(plan, &mut locals, &mut fuel));
        assert_eq!(locals[1], Val::Int(350));
        assert_eq!(locals[2], Val::Int(100));
        assert_eq!(fuel, 17);
    }
}
