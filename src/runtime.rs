// Shared value and effect checks for both execution backends.
use crate::gc::Shared;
use crate::values::{MAX_BYTES, Val};
use std::collections::BTreeMap;

pub const LIMIT: &str = "KS_RESOURCE_LIMIT";
pub const STEPS: usize = 50_000_000;
pub fn boolean(v: &Val) -> Result<bool, String> {
    match v {
        Val::Bool(b) => Ok(*b),
        _ => Err("KS_EXPECT_BOOL".into()),
    }
}
pub fn local_field(value: &Val, key: &str, optional: bool, depth: usize) -> Result<Val, String> {
    // The unfused Load would have pushed the receiver before Field.
    if depth >= 65_536 {
        return Err(LIMIT.into());
    }
    if optional && matches!(value, Val::Null) {
        return Ok(Val::Null);
    }
    value.field(key)
}
pub fn echo(out: &mut String, v: Val) -> Result<(), String> {
    let text = v.checked_text()?;
    if out.len() + text.len() + 1 > MAX_BYTES {
        return Err(LIMIT.into());
    }
    out.push_str(&text);
    out.push('\n');
    Ok(())
}
pub fn list(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let v = Val::List(Shared::new(stack.split_off(stack.len() - n)));
    v.checked_text()?;
    Ok(v)
}
pub fn map(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let mut items = BTreeMap::new();
    for _ in 0..n {
        let value = stack.pop().ok_or("KS_STACK")?;
        let Some(Val::Str(key)) = stack.pop() else {
            return Err("KS_KEY".into());
        };
        items.insert(key, value);
    }
    let v = Val::Map(Shared::new(items));
    v.checked_text()?;
    Ok(v)
}
pub fn join(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    // Reserve a small initial buffer for short fragments, capped at 128 bytes.
    let mut result = String::with_capacity(n.min(16) * 8);
    for v in stack.drain(stack.len() - n..) {
        v.append_text(&mut result, LIMIT)?;
    }
    Ok(Val::Str(result))
}
pub fn choice(value: Val, expected: &str) -> Result<Val, String> {
    if matches!(value, Val::Null | Val::Bool(false)) {
        Ok(Val::Null)
    } else {
        value.coerce(expected)
    }
}
pub fn group(locals: &mut [Val], slots: &[usize], required: bool) -> Result<(), String> {
    let mut active = 0;
    for slot in slots {
        let val = &mut locals[*slot];
        if matches!(val, Val::Null | Val::Bool(false)) {
            *val = Val::Null
        } else {
            active += 1
        }
    }
    if active > 1 {
        return Err("KS_GROUP_CONFLICT".into());
    }
    if required && active == 0 {
        return Err("KS_MISSING".into());
    }
    Ok(())
}
pub fn advance(locals: &mut [Val], counter: usize, bound: usize) -> Result<bool, String> {
    let (Val::Int(i), Val::Int(stop)) = (&locals[counter], &locals[bound]) else {
        return Err("KS_TYPE".into());
    };
    if i == stop {
        return Ok(false);
    }
    locals[counter] = Val::Int(if i < stop { i + 1 } else { i - 1 });
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Val::{Int, List, Money, Null, Str};

    #[test]
    fn join_preserves_operands_below_the_stack_slice() {
        let mut stack = vec![Int(42)];
        assert_eq!(join(&mut stack, 0), Ok(Str(String::new())));
        stack.extend([Str(String::new()), Int(i64::MIN), Str(String::new())]);
        assert_eq!(join(&mut stack, 3), Ok(Str(i64::MIN.to_string())));
        assert_eq!(stack, [Int(42)]);
    }

    #[test]
    fn join_checks_each_operand_before_reporting_aggregate_overflow() {
        let full = Str("🦀".repeat(MAX_BYTES / 4));
        let mut nested = Null;
        for _ in 0..64 {
            nested = List(Shared::new(vec![nested]));
        }
        let mut stack = vec![full.clone(), nested.clone()];
        assert_eq!(join(&mut stack, 2), Err(LIMIT.into()));

        // The opening bracket already exceeds the join limit. Errors later in
        // this operand must still take precedence, including malformed values
        // that cannot be produced by the language's list constructor.
        for (item, error) in [
            (nested, "KS_VALUE_LIMIT"),
            (full.clone(), "KS_VALUE_LIMIT"),
            (Money("BAD".into(), 1), "KS_CURRENCY"),
        ] {
            let mut stack = vec![Int(7), full.clone(), List(Shared::new(vec![item]))];
            assert_eq!(join(&mut stack, 2), Err(error.into()));
            assert_eq!(stack, [Int(7)]);
        }
        let mut stack = vec![full, Int(1), Money("BAD".into(), 1)];
        assert_eq!(join(&mut stack, 3), Err(LIMIT.into()));
    }
}
