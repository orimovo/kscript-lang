// Shared value and effect checks for both execution backends.
use crate::values::Val;
use std::{collections::BTreeMap, rc::Rc};

pub const LIMIT: &str = "KS_RESOURCE_LIMIT";
pub const STEPS: usize = 50_000_000;
pub fn boolean(v: &Val) -> Result<bool, String> {
    match v {
        Val::Bool(b) => Ok(*b),
        _ => Err("KS_EXPECT_BOOL".into()),
    }
}
pub fn echo(out: &mut String, v: Val) -> Result<(), String> {
    let text = v.checked_text()?;
    if out.len() + text.len() + 1 > 1 << 20 {
        return Err(LIMIT.into());
    }
    out.push_str(&text);
    out.push('\n');
    Ok(())
}
pub fn list(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let v = Val::List(Rc::new(stack.split_off(stack.len() - n)));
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
    let v = Val::Map(Rc::new(items));
    v.checked_text()?;
    Ok(v)
}
pub fn join(stack: &mut Vec<Val>, n: usize) -> Result<Val, String> {
    let mut result = String::new();
    for v in stack.drain(stack.len() - n..) {
        result.push_str(&v.checked_text()?);
        if result.len() > 1 << 20 {
            return Err(LIMIT.into());
        }
    }
    Ok(Val::Str(result))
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
