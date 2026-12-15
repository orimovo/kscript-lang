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
        ("domain", include_str!("domain.rs")),
        ("version", include_str!("version.rs")),
        ("email", include_str!("email.rs")),
        ("gc", include_str!("gc.rs")),
        ("refinement", include_str!("refinement.rs")),
        ("values", include_str!("values.rs")),
        ("runtime", include_str!("runtime.rs")),
    ] {
        writeln!(source, "pub mod {name} {{\n{code}\n}}").unwrap();
    }
    #[cfg(not(feature = "host"))]
    let setup = "";
    #[cfg(feature = "host")]
    let mut setup = "";
    #[cfg(feature = "host")]
    if program
        .bodies
        .iter()
        .any(|body| body.ops.iter().any(|op| matches!(op, Op::Host(_))))
    {
        let uses = |name: &str| {
            program
                .bodies
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(*op,Op::Host(k) if program.strings[k].as_ref()==name))
        };
        let connect = if uses("hostExchange") {
            include_str!("connect.rs")
        } else {
            r#"pub fn grant(_: &str) -> Result<std::net::SocketAddr,&'static str> {Err("KS_GRANT")}
            pub fn exchange(_: std::net::SocketAddr,_:&str,_:&str,_:std::time::Instant)->Result<crate::values::Val,&'static str>{Err("KS_GRANT")}"#
        };
        writeln!(source, "mod connect {{\n{connect}\n}}").unwrap();
        let process = if uses("hostProcess") {
            include_str!("process.rs")
        } else {
            r#"pub fn grant(_: &str) -> Result<std::path::PathBuf,&'static str> {Err("KS_GRANT")}
            pub fn run(_: &std::path::Path, _: &crate::values::Val, _:std::time::Instant)->Result<crate::values::Val,&'static str>{Err("KS_GRANT")}"#
        };
        writeln!(source, "mod process {{\n{process}\n}}").unwrap();
        writeln!(
            source,
            "pub mod system {{\n{}\n}}",
            include_str!("system.rs")
        )
        .unwrap();
        setup = r#"if let Err(code) = system::configure(&std::env::args().skip(1).collect::<Vec<_>>()) { eprintln!("{code}"); std::process::exit(3); }"#;
    }
    if setup.is_empty() {
        source.push_str("use execute as dispatch;\nfn check_deadline() -> Result<(), &'static str> { Ok(()) }\n");
    } else {
        source.push_str(
            "use system::check_deadline;\nfn dispatch(slots: usize) -> Execution { system::run(|| execute(slots), |error| &error.0) }\n"
        );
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
        source.push_str("],variants:vec![");
        for member in &rule.variants {
            write!(source, "{member:?}.to_owned(),").unwrap();
        }
        source.push_str("],fields:std::collections::BTreeMap::from([");
        for (key, kind) in &rule.fields {
            write!(source, "({key:?}.to_owned(),{kind:?}.to_owned()),").unwrap();
        }
        source.push_str("])},");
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
        let mut pc = 0;
        while pc < body.ops.len() {
            let op = body.ops[pc];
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
            if let Some((code, end)) = scalar_assignment(program, id, pc, &blocks) {
                source.push_str(&code);
                pc = end + 1;
            } else if let [Op::Load(receiver), Op::Load(index), Op::Index, ..] = &body.ops[pc..]
                && blocks.range(pc + 1..=pc + 2).next().is_none()
            {
                // Index only borrows its operands. Keep both virtual loads
                // visible to the fuel, deadline and stack checks.
                writeln!(source, "s.tick({id},{pc})?;").unwrap();
                writeln!(source, "s.tick_at({id},{},1)?;", pc + 1).unwrap();
                writeln!(source, "s.tick_at({id},{},2)?;", pc + 2).unwrap();
                writeln!(source, "{{let value=s.locals[base+{receiver}].index(&s.locals[base+{index}])?; s.stack.push(value);}}").unwrap();
                pc += 3;
            } else {
                writeln!(source, "s.tick({id},{pc})?;").unwrap();
                if matches!(op, Op::LocalField(..)) {
                    writeln!(source, "s.tick({id},{pc})?;").unwrap();
                }
                instruction(&mut source, program, op);
                pc += 1;
            }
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
        "fn main() {{ {setup} launch({}); }}",
        program.bodies[0].slots
    )
    .unwrap();
    Ok(source)
}

// Bound speculative work and generated code growth. Larger assignments or
// callees, incoming branches and non-arithmetic effects keep the stack path.
const ASSIGNMENT_OPS: usize = 24;
const LEAF_OPS: usize = 8;

fn scalar_assignment(
    p: &Program,
    id: usize,
    pc: usize,
    blocks: &BTreeSet<usize>,
) -> Option<(String, usize)> {
    use Op::*;
    let ops = &p.bodies[id].ops;
    if !matches!(ops[pc], Load(_) | Int(_)) {
        return None;
    }
    let end = pc
        + ops[pc..]
            .iter()
            .take(ASSIGNMENT_OPS)
            .position(|op| matches!(op, Store(_)))?;
    if !matches!(ops[end - 1], AddInt | SubInt | MulInt | Call(..))
        || blocks.range(pc + 1..=end).next().is_some()
    {
        return None;
    }
    let mut run = Scalars {
        code: "{\n".into(),
        depth: 0,
    };
    run.expression(p, id, pc..end + 1, false)?;
    run.code.push_str("}\n");
    Some((run.code, end))
}

struct Scalars {
    code: String,
    depth: usize,
}

impl Scalars {
    // t0, t1, ... are virtual stack entries. A failed integer extraction is
    // reported at the consuming operator, just as for a normal Load.
    fn expression(
        &mut self,
        p: &Program,
        id: usize,
        range: std::ops::Range<usize>,
        leaf: bool,
    ) -> Option<()> {
        use Op::*;
        let entry = self.depth;
        let ops = &p.bodies[id].ops;
        for pc in range {
            let d = self.depth;
            writeln!(self.code, "s.tick_at({id},{pc},{d})?;").unwrap();
            let rhs = match ops[pc] {
                Int(n) => format!("Some({n}i64)"),
                Load(i) if leaf => format!("arg{i}"),
                Load(i) => format!("match s.locals[base+{i}]{{ Val::Int(n)=>Some(n), _=>None }}"),
                AddInt | SubInt | MulInt if d >= entry + 2 => {
                    self.depth -= 2;
                    let method = checked_method(ops[pc]);
                    format!(
                        "Some(t{}.ok_or(\"KS_TYPE\")?.{method}(t{}.ok_or(\"KS_TYPE\")?).ok_or(\"KS_OVERFLOW\")?)",
                        d - 2,
                        d - 1
                    )
                }
                Call(target, layout) if !leaf => {
                    let callee = &p.bodies[target];
                    let args = &p.slots[layout];
                    if args.len() != callee.slots || args.len() > LEAF_OPS {
                        return None;
                    }
                    self.depth = d.checked_sub(args.len())?;
                    writeln!(self.code, "s.check_frame({})?;", callee.slots).unwrap();
                    for (index, slot) in args.iter().enumerate() {
                        writeln!(self.code, "let arg{slot}=t{};", self.depth + index).unwrap();
                    }
                    // A leaf cannot enter another frame, mutate locals, or
                    // observe the frame other than by loading its arguments.
                    self.expression(p, target, 0..callee.ops.len().min(LEAF_OPS), true)?;
                    continue;
                }
                Return
                    if leaf
                        && d == entry + 1
                        && matches!(ops[pc - 1], AddInt | SubInt | MulInt) =>
                {
                    return Some(());
                }
                Store(slot) if !leaf && d == 1 => {
                    writeln!(
                        self.code,
                        "s.store_int(base+{slot},t0.ok_or(\"KS_TYPE\")?);"
                    )
                    .unwrap();
                    return Some(());
                }
                _ => return None,
            };
            writeln!(self.code, "let t{}={rhs};", self.depth).unwrap();
            self.depth += 1;
        }
        None
    }
}

fn checked_method(op: Op) -> &'static str {
    match op {
        Op::AddInt => "checked_add",
        Op::SubInt => "checked_sub",
        Op::MulInt => "checked_mul",
        _ => unreachable!(),
    }
}

fn instruction(code: &mut String, p: &Program, op: Op) {
    use Op::*;
    let string = |i: usize| format!("{:?}", p.strings[i]);
    let text = match op {
        Int(n) => format!("Val::Int({n})"),
        Float(n) => format!("Val::Float({n:?})"),
        Null => "Val::Null".into(),
        Bool(b) => format!("Val::Bool({b})"),
        String(i) => format!("Val::Str(values::Text::literal({}))", string(i)),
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
        #[cfg(feature = "host")]
        Host(k) => format!("system::call({}, &mut s.stack)?", string(k)),
        Method(k, n) => format!("runtime::method(&mut s.stack,{}, {n})?", string(k)),
        Handle(k) => format!("Val::Handle({}.into())", string(k)),
        Refine(k, nullable, choice) => {
            format!(
                "{{let input=s.pop()?;s.rules[{k}].check(input,{nullable},{choice},&s.rules)?}}"
            )
        }
        CastChoice(k) => format!("runtime::choice(s.pop()?,{})?", string(k)),
        Cast(k) => format!("s.pop()?.coerce({})?", string(k)),
        Unary(k) => format!("s.pop()?.unary({})?", string(k)),
        Binary(k) => format!("{{let r=s.pop()?;s.pop()?.binary({},r)?}}", string(k)),
        AddInt | SubInt | MulInt => {
            let method = checked_method(op);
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
