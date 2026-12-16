// Shared value and effect checks for both execution backends.
use crate::gc::Shared;
use crate::values::{JOIN_BYTES, MAX_BYTES, Text, TextOutput, Val, copy_fragment};
use std::collections::BTreeMap;

pub const LIMIT: &str = "KS_RESOURCE_LIMIT";
pub const STEPS: usize = 50_000_000;
/// Method operands already occupy a contiguous suffix of the value stack.
/// Draining drops exactly that suffix even when the method returns an error.
pub fn method(stack: &mut Vec<Val>, name: &str, count: usize) -> Result<Val, String> {
    let start = stack
        .len()
        .checked_sub(count)
        .and_then(|n| n.checked_sub(1))
        .ok_or("KS_STACK")?;
    let mut operands = stack.drain(start..);
    let receiver = operands.next().ok_or("KS_STACK")?;
    crate::domain::call(receiver, name, operands.as_slice())
}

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
    v.check_text_limits()?;
    Ok(v)
}
pub fn map(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let mut items = BTreeMap::new();
    for _ in 0..n {
        let value = stack.pop().ok_or("KS_STACK")?;
        let Some(Val::Str(key)) = stack.pop() else {
            return Err("KS_KEY".into());
        };
        items.insert(key.to_string(), value);
    }
    let v = Val::Map(Shared::new(items));
    v.check_text_limits()?;
    Ok(v)
}
// Render short joins into a stack buffer. Spill once on larger output.
// No fragment is split across buffers or UTF-8 code points.
struct JoinBuffer {
    bytes: [u8; JOIN_BYTES],
    len: usize,
    spill: String,
}

impl JoinBuffer {
    // A signed 64-bit decimal, including the sign, fits in 20 bytes.
    // Keep the spill path on the ordinary bounded formatter.
    fn push_integer(&mut self, n: i64) -> bool {
        let mut digits = [0; 20];
        let mut start = digits.len();
        let mut value = n.unsigned_abs();
        loop {
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        if n < 0 {
            start -= 1;
            digits[start] = b'-';
        }
        self.push_short(&digits[start..])
    }

    fn push_short(&mut self, s: &[u8]) -> bool {
        let end = self.len + s.len();
        if end > self.bytes.len() || !self.spill.is_empty() {
            return false;
        }
        copy_fragment(&mut self.bytes[self.len..end], s);
        self.len = end;
        true
    }

    fn text(&self) -> &str {
        if self.spill.is_empty() {
            std::str::from_utf8(&self.bytes[..self.len]).expect("whole UTF-8 fragments")
        } else {
            &self.spill
        }
    }
}

impl TextOutput for JoinBuffer {
    fn push_checked(&mut self, s: &str) -> Result<(), &'static str> {
        if !self.spill.is_empty() {
            return self.spill.push_checked(s);
        }
        if self.push_short(s.as_bytes()) {
            return Ok(());
        }
        self.spill = self.text().to_owned();
        self.spill.push_checked(s)
    }
}

pub fn join(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let start = stack.len().checked_sub(n).ok_or("KS_STACK")?;
    let operands = stack.drain(start..);
    let mut result = JoinBuffer {
        bytes: [0; JOIN_BYTES],
        len: 0,
        spill: String::new(),
    };
    for v in operands.as_slice() {
        let appended = match v {
            Val::Str(s) | Val::Handle(s) | Val::Email(s) | Val::Path(s) | Val::Uuid(s) => {
                result.push_short(s.as_bytes())
            }
            Val::Int(n) => result.push_integer(*n),
            _ => false,
        };
        if !appended {
            v.append_text(&mut result, LIMIT)?;
        }
    }
    Ok(Val::Str(Text::joined(result.text())))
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

pub fn exception(value: Val) -> Result<Val, String> {
    if !matches!(value, Val::Map(_))
        || !matches!(value.field("type")?, Val::Str(_))
        || !matches!(value.field("message")?, Val::Str(_))
    {
        return Err("KS_THROW".into());
    }
    Ok(value)
}

pub fn type_error() -> Val {
    Val::Map(Shared::new(BTreeMap::from([
        ("type".into(), Val::Str("Type".into())),
        ("message".into(), Val::Str("Invalid value type".into())),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Val::{Int, List, Money, Null, Str};

    #[test]
    fn method_drops_only_its_own_operands() {
        let mut stack = vec![Int(42), Str("a|b".into()), Str("|".into())];
        assert_eq!(method(&mut stack, "after", 1), Ok(Str("b".into())));
        assert_eq!(stack, [Int(42)]);
        stack.extend([Str("a".into()), Null]);
        assert_eq!(method(&mut stack, "after", 1), Err("KS_ARGUMENT".into()));
        assert_eq!(stack, [Int(42)]);
        assert_eq!(
            method(&mut stack, "abs", usize::MAX),
            Err("KS_STACK".into())
        );
        assert_eq!(method(&mut stack, "abs", 0), Ok(Int(42)));
        assert!(stack.is_empty());
    }

    #[test]
    fn join_spills_only_between_complete_utf8_fragments() {
        for n in [0, 18, 19, 124, 125, 128, 129, 1024] {
            let prefix = "x".repeat(n);
            let mut stack = vec![Str(prefix.clone().into()), Str("🦀".into()), Int(42)];
            assert_eq!(join(&mut stack, 3), Ok(Str(format!("{prefix}🦀42").into())));
        }
    }

    #[test]
    fn join_preserves_operands_below_the_stack_slice() {
        let mut stack = vec![Int(42)];
        assert_eq!(join(&mut stack, usize::MAX), Err("KS_STACK".into()));
        assert_eq!(join(&mut stack, 0), Ok(Str("".into())));
        stack.extend([Str("".into()), Int(i64::MIN), Str("".into())]);
        assert_eq!(join(&mut stack, 3), Ok(Str(i64::MIN.to_string().into())));
        assert_eq!(stack, [Int(42)]);
    }

    #[test]
    fn joined_integers_match_the_formatter_before_and_after_spill() {
        for n in [i64::MIN, -100, -9, -1, 0, 9, 10, 100, i64::MAX] {
            let digits = n.to_string();
            for len in [
                0,
                JOIN_BYTES - digits.len(),
                JOIN_BYTES - digits.len() + 1,
                JOIN_BYTES + 1,
            ] {
                let prefix = "x".repeat(len);
                let mut stack = vec![Str(prefix.as_str().into()), Int(n)];
                assert_eq!(
                    join(&mut stack, 2),
                    Ok(Str(format!("{prefix}{digits}").into()))
                );
            }
        }
    }

    #[test]
    fn join_checks_each_operand_before_reporting_aggregate_overflow() {
        let full = Str("🦀".repeat(MAX_BYTES / 4).into());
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
