// Lower the same checked operations as the VM into ordinary Rust functions.
// Branches target basic blocks. Program data is emitted only as quoted
// literals, numeric IDs and compiler-owned instructions.
use crate::vm::{Op, Program};
use serde_json::json;
use std::{collections::BTreeSet, fmt::Write};

pub fn emit(program: &Program) -> crate::Result<String> {
    let mut source = String::from(
        "#![forbid(unsafe_code)]\n#![allow(unused_imports,unused_variables,unused_mut,dead_code)]\n",
    );
    for (name, code) in [
        ("email", include_str!("email.rs")),
        ("gc", include_str!("gc.rs")),
        ("refinement", include_str!("refinement.rs")),
        ("values", include_str!("values.rs")),
        ("runtime", include_str!("runtime.rs")),
    ] {
        writeln!(source, "pub mod {name} {{\n{code}\n}}").unwrap();
    }
    source.push_str(include_str!("standalone.in"));
    source.push_str("fn rules() -> Vec<refinement::Rule> { vec![");
    for rule in &program.rules {
        write!(
            source,
            "refinement::Rule{{base:{:?},min:{:?},max:{:?},numbers:vec!{:?},text:vec![",
            rule.base, rule.min, rule.max, rule.numbers
        )
        .unwrap();
        for item in &rule.text {
            write!(source, "{item:?}.to_owned(),").unwrap();
        }
        source.push_str("]},");
    }
    source.push_str("] }\n");
    for (id, body) in program.bodies.iter().enumerate() {
        let mut blocks = BTreeSet::from([0]);
        for (i, op) in body.ops.iter().enumerate() {
            match *op {
                Op::BranchFalse(d)
                | Op::Jump(d)
                | Op::KeepTrue(d)
                | Op::KeepFalse(d)
                | Op::KeepValue(d)
                | Op::RangeEnd(_, _, d)
                | Op::Advance(_, _, d) => {
                    blocks.insert(d);
                }
                _ => {}
            }
            if matches!(op, Op::Return | Op::Halt | Op::Jump(_)) && i + 1 < body.ops.len() {
                blocks.insert(i + 1);
            }
        }
        writeln!(source,"fn f{id}(s:&mut State,base:usize)->Result<(),String>{{ let mut block=0usize; loop {{ match block {{").unwrap();
        let mut terminates = true;
        for (pc, &op) in body.ops.iter().enumerate() {
            if blocks.contains(&pc) {
                if !terminates {
                    writeln!(source, "block={pc};").unwrap();
                }
                if pc != 0 {
                    source.push_str("}\n")
                }
                writeln!(source, "{pc}=>{{").unwrap();
            }
            terminates = matches!(op, Op::Return | Op::Jump(_) | Op::Halt);
            writeln!(source, "s.tick({id},{pc})?;").unwrap();
            if matches!(op, Op::LocalField(..)) {
                writeln!(source, "s.tick({id},{pc})?;").unwrap();
            }
            instruction(&mut source, program, op);
            if source.len() > 16 * 1024 * 1024 {
                return Err(
                    json!({"code":"KS_NATIVE_LIMIT","message":"Generated program too large"}),
                );
            }
        }
        source.push_str("}\n_=>return Err(\"KS_BRANCH\".into())}}}\n");
    }
    writeln!(
        source,
        "fn main() {{ launch({}); }}",
        program.bodies[0].slots
    )
    .unwrap();
    Ok(source)
}

fn instruction(code: &mut String, p: &Program, op: Op) {
    use Op::*;
    let string = |i: usize| format!("{:?}", p.strings[i]);
    let text = match op {
        Int(n) => format!("Val::Int({n})"),
        Float(n) => format!("Val::Float({n:?})"),
        Null => "Val::Null".into(),
        Bool(b) => format!("Val::Bool({b})"),
        String(i) => format!("Val::Str({}.into())", string(i)),
        Literal(i) => format!("Val::literal({})?", string(i)),
        Load(i) => format!("s.locals[base+{i}].clone()"),
        List(n) => format!("runtime::list(&mut s.stack,{n})?"),
        Map(n) => format!("runtime::map(&mut s.stack,{n})?"),
        Join(n) => format!("runtime::join(&mut s.stack,{n})?"),
        LocalField(slot, k, optional) => format!(
            "runtime::local_field(&s.locals[base+{slot}], {}, {optional}, s.stack.len())?",
            string(k)
        ),
        Field(k, optional) => format!(
            "{{let v=s.pop()?; if {optional} && v==Val::Null{{v}}else{{v.field({})?}}}}",
            string(k)
        ),
        Index => "{let i=s.pop()?;s.pop()?.index(&i)?}".into(),
        Method(k, n) => format!(
            "{{let args=s.stack.split_off(s.stack.len()-{n});s.pop()?.method({},args)?}}",
            string(k)
        ),
        Handle(k) => format!("Val::Handle({}.into())", string(k)),
        Refine(k, nullable, choice) => {
            format!("{{let input=s.pop()?;s.rules[{k}].check(input,{nullable},{choice})?}}")
        }
        CastChoice(k) => format!("runtime::choice(s.pop()?,{})?", string(k)),
        Cast(k) => format!("s.pop()?.coerce({})?", string(k)),
        Unary(k) => format!("s.pop()?.unary({})?", string(k)),
        Binary(k) => format!("{{let r=s.pop()?;s.pop()?.binary({},r)?}}", string(k)),
        AddInt | SubInt | MulInt => {
            let method = match op {
                AddInt => "checked_add",
                SubInt => "checked_sub",
                _ => "checked_mul",
            };
            format!(
                "{{let (Val::Int(r),Val::Int(l))=(s.pop()?,s.pop()?) else{{return Err(\"KS_TYPE\".into())}};Val::Int(l.{method}(r).ok_or(\"KS_OVERFLOW\")?)}}"
            )
        }
        Assert => "{if !boolean(&s.pop()?)?{return Err(\"KS_ASSERT\".into())}Val::Null}".into(),
        _ => {
            let stmt = match op {
                Store(i) => format!("s.locals[base+{i}]=s.pop()?;"),
                Clear(start, end) => {
                    format!("s.locals[base+{start}..base+{end}].fill(Val::Null);")
                }
                Pop => "s.pop()?;".into(),
                Echo => "let v=s.pop()?;runtime::echo(&mut s.output,v)?;".into(),
                Jump(d) => format!("block={d};continue;"),
                BranchFalse(d) => format!("if !boolean(&s.pop()?)?{{block={d};continue}}"),
                KeepTrue(d) | KeepFalse(d) | KeepValue(d) => {
                    let cond = match op {
                        KeepTrue(_) => "boolean(s.top()?)?",
                        KeepFalse(_) => "!boolean(s.top()?)?",
                        _ => "!matches!(s.top()?,Val::Null)",
                    };
                    format!("if {cond}{{block={d};continue}}s.pop()?;")
                }
                RangeEnd(a, b, d) => {
                    format!("if s.locals[base+{a}]==s.locals[base+{b}]{{block={d};continue}}")
                }
                Advance(a, b, d) => format!(
                    "if !runtime::advance(&mut s.locals[base..],{a},{b})?{{block={d};continue}}"
                ),
                Group(layout, required) => format!(
                    "runtime::group(&mut s.locals[base..],&{:?},{required})?;",
                    p.slots[layout]
                ),
                AssertBool => "boolean(s.top()?)?;".into(),
                Call(id, layout) => format!(
                    "{{let next=s.enter({}, &{:?})?;f{id}(s,next)?;s.leave(next);}}",
                    p.bodies[id].slots, p.slots[layout]
                ),
                Return | Halt => "return Ok(());".into(),
                _ => unreachable!(),
            };
            writeln!(code, "{stmt}").unwrap();
            return;
        }
    };
    writeln!(code, "{{let value={text}; s.stack.push(value);}}").unwrap();
}
