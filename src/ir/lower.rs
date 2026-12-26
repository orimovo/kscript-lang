//! Between the checked program and the portable form. `lower` types each body
//! from its declared signature and refuses what the first slice does not hold.
//! `raise` gives the VM the same instructions back, so both can be compared.
use super::{verify::State, *};
use crate::{
    compiler::Compiled,
    vm::{Body, Op, Program},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const OPERATORS: &[(&str, Inst)] = &[
    ("==", Inst::Equal),
    ("!=", Inst::NotEqual),
    ("===", Inst::Same),
    ("!==", Inst::NotSame),
    ("<", Inst::Less),
    ("<=", Inst::LessEqual),
    (">", Inst::Greater),
    (">=", Inst::GreaterEqual),
    ("+", Inst::Add),
    ("-", Inst::Subtract),
    ("*", Inst::Multiply),
    ("/", Inst::Divide),
    ("%", Inst::Remainder),
];
const PREFIXES: &[(&str, Inst)] = &[("not", Inst::Not), ("-", Inst::Negate), ("+", Inst::Plus)];

type Signature = (Vec<Ty>, Ty);

struct Lower<'a> {
    program: &'a Program,
    signatures: Vec<Signature>,
    strings: Vec<String>,
    interned: HashMap<usize, u32>,
}

/// `size` gives the byte length of a source file.
pub fn lower(compiled: &Compiled, size: impl Fn(&str) -> u32) -> Checked<Module> {
    let program = &compiled.program;
    let listing = compiled.disassemble();
    let mut cx = Lower {
        program,
        signatures: signatures(program, &compiled.symbols)?,
        strings: Vec::new(),
        interned: HashMap::new(),
    };
    let mut files: Vec<&str> = Vec::new();
    let (mut functions, mut ranges) = (Vec::new(), Vec::new());
    for (id, body) in program.bodies.iter().enumerate() {
        let source = &listing["bodies"][id];
        let file = source["file"].as_str().ok_or(Reject::SourceMap)?;
        let module = files.iter().position(|f| *f == file).unwrap_or_else(|| {
            files.push(file);
            files.len() - 1
        });
        let (function, pcs) = cx.body(id, body)?;
        let at = |pc: usize, end: &str| {
            let n = source["instructions"][pc][end].as_u64();
            n.and_then(|n| u32::try_from(n).ok())
                .ok_or(Reject::SourceMap)
        };
        ranges.push(Ranges {
            module: module as u32,
            spans: pcs
                .into_iter()
                .map(|pc| Ok((at(pc, "start")?, at(pc, "end")?)))
                .collect::<Checked<_>>()?,
        });
        functions.push(function);
    }
    for (f, effects) in verify::effects(&functions).into_iter().enumerate() {
        functions[f].effects = effects;
    }
    let module = Module {
        strings: cx.strings,
        functions,
        map: Some(SourceMap {
            modules: files.into_iter().map(size).collect(),
            functions: ranges,
        }),
    };
    verify::module(&module)?;
    Ok(module)
}

// Types come from declarations. A function without a full, plain signature
// would need the dynamic checks this slice does not carry.
fn signatures(program: &Program, symbols: &serde_json::Value) -> Checked<Vec<Signature>> {
    let mut found = vec![None; program.bodies.len()];
    found[0] = Some((Vec::new(), Ty::NULL));
    for symbol in symbols.as_array().into_iter().flatten() {
        let id = symbol["id"].as_u64().map(|n| n as usize);
        let Some(entry) = id.and_then(|id| found.get_mut(id)) else {
            continue;
        };
        let ty = |v: &serde_json::Value| v.as_str().and_then(Ty::parse);
        let params = symbol["parameters"].as_array().and_then(|params| {
            params
                .iter()
                .map(|p| {
                    let plain =
                        p["default"] == false && p["optional"] == false && p["group"].is_null();
                    ty(&p["type"]).filter(|_| plain)
                })
                .collect::<Option<Vec<_>>>()
        });
        *entry = params.zip(ty(&symbol["result"]));
    }
    found
        .into_iter()
        .collect::<Option<_>>()
        .ok_or(Reject::Unsupported("signature"))
}

impl Lower<'_> {
    fn text(&mut self, k: usize) -> u32 {
        *self.interned.entry(k).or_insert_with(|| {
            self.strings.push(self.program.strings[k].to_string());
            self.strings.len() as u32 - 1
        })
    }

    // Jump targets stay instruction positions until every block is known.
    fn inst(&mut self, op: Op) -> Checked<Inst> {
        let n = |n: usize| u32::try_from(n).map_err(|_| Reject::Limit);
        let named = |table: &[(&str, Inst)], k: usize| {
            let name = &*self.program.strings[k];
            let found = table.iter().find(|(spelling, _)| *spelling == name);
            found.map(|&(_, inst)| inst)
        };
        Ok(match op {
            Op::Int(n) => Inst::Int(n),
            Op::Float(n) => Inst::Float(n),
            Op::Bool(b) => Inst::Bool(b),
            Op::Null => Inst::Null,
            Op::String(k) => Inst::Text(self.text(k)),
            Op::Load(i) => Inst::Load(n(i)?),
            Op::Store(i) => Inst::Store(n(i)?),
            Op::Clear(a, b) => Inst::Clear(n(a as usize)?, n(b as usize)?),
            Op::Pop => Inst::Pop,
            Op::Echo => Inst::Echo,
            Op::Join(count) => Inst::Join(n(count)?),
            Op::Cast(k) => Inst::Convert(
                Ty::parse(&self.program.strings[k]).ok_or(Reject::Unsupported("conversion"))?,
            ),
            Op::AssertBool => Inst::AssertBool,
            Op::Unary(k) => named(PREFIXES, k).ok_or(Reject::Unsupported("operator"))?,
            Op::Binary(k) => named(OPERATORS, k).ok_or(Reject::Unsupported("operator"))?,
            Op::AddInt => Inst::AddInt,
            Op::SubInt => Inst::SubtractInt,
            Op::MulInt => Inst::MultiplyInt,
            Op::Call(id, layout) => {
                let params = self
                    .signatures
                    .get(id as usize)
                    .ok_or(Reject::Flow)?
                    .0
                    .len();
                if !self.program.slots[layout as usize]
                    .iter()
                    .copied()
                    .eq(0..params)
                {
                    return Err(Reject::Unsupported("argument layout"));
                }
                Inst::Call(n(id as usize)?)
            }
            Op::Jump(d) => Inst::Jump(n(d)?),
            Op::BranchFalse(d) => Inst::BranchFalse(n(d)?),
            Op::KeepTrue(d) => Inst::KeepTrue(n(d)?),
            Op::KeepFalse(d) => Inst::KeepFalse(n(d)?),
            Op::KeepValue(d) => Inst::KeepValue(n(d)?),
            Op::RangeEnd(a, b, d) => Inst::RangeEnd(n(a as usize)?, n(b as usize)?, n(d as usize)?),
            Op::Advance(a, b, d) => Inst::Advance(n(a as usize)?, n(b as usize)?, n(d as usize)?),
            Op::Return => Inst::Return,
            Op::Halt => Inst::Halt,
            #[cfg(feature = "host")]
            Op::Host(_) => return Err(Reject::Unsupported("host operation")),
            _ => return Err(Reject::Unsupported("instruction")),
        })
    }

    /// The function and the original position of each of its instructions.
    fn body(&mut self, id: usize, body: &Body) -> Checked<(Function, Vec<usize>)> {
        if body.slots > MAX_SLOTS || body.ops.len() > MAX_INSTRUCTIONS {
            return Err(Reject::Limit);
        }
        let mut leaders = BTreeSet::from([0]);
        for (pc, op) in body.ops.iter().enumerate() {
            match *op {
                Op::Jump(d)
                | Op::BranchFalse(d)
                | Op::KeepTrue(d)
                | Op::KeepFalse(d)
                | Op::KeepValue(d) => {
                    leaders.extend([d, pc + 1]);
                }
                Op::RangeEnd(_, _, d) | Op::Advance(_, _, d) => {
                    leaders.extend([d as usize, pc + 1]);
                }
                Op::Return | Op::Halt => {
                    leaders.insert(pc + 1);
                }
                _ => {}
            }
        }
        let (params, result) = self.signatures[id].clone();
        let mut locals = params.clone();
        locals.resize(body.slots, Ty::UNSET);
        let mut entries = BTreeMap::from([(
            0,
            State {
                locals,
                stack: Vec::new(),
            },
        )]);
        let mut done: BTreeMap<usize, (Vec<Inst>, Vec<usize>)> = BTreeMap::new();
        // Types only widen where paths meet, so this settles.
        let mut pending = BTreeSet::from([0]);
        while let Some(start) = pending.pop_first() {
            let mut state = entries[&start].clone();
            let (mut code, mut pcs) = (Vec::new(), Vec::new());
            let mut pc = start;
            let last = loop {
                let op = *body.ops.get(pc).ok_or(Reject::Flow)?;
                let inst = self.inst(op)?;
                pcs.push(pc);
                pc += 1;
                if inst.ends_block() {
                    break inst;
                }
                let scope = verify::Scope {
                    strings: self.strings.len(),
                    signatures: &self.signatures,
                };
                state.step(inst, &scope).map_err(untyped)?;
                code.push(inst);
                if leaders.contains(&pc) {
                    // Belongs to no instruction: reuse the range before it.
                    pcs.push(pc - 1);
                    break Inst::Fall;
                }
            };
            let (named, next) = state.leave(last, id == 0, result).map_err(untyped)?;
            code.push(last);
            done.insert(start, (code, pcs));
            let named = named.map(|(d, state)| (d as usize, state));
            for (at, state) in named.into_iter().chain(next.map(|state| (pc, state))) {
                match entries.get_mut(&at) {
                    None => {
                        entries.insert(at, state);
                        pending.insert(at);
                    }
                    Some(known) => {
                        if merge(known, &state)? {
                            pending.insert(at);
                        }
                    }
                }
            }
        }
        // Blocks no path reaches are dropped. They have no types.
        let index: HashMap<usize, u32> = done.keys().zip(0..).map(|(&pc, i)| (pc, i)).collect();
        let (mut blocks, mut positions) = (Vec::new(), Vec::new());
        for (start, (mut code, pcs)) in done {
            use Inst::*;
            if let Some(
                Jump(d)
                | BranchFalse(d)
                | KeepTrue(d)
                | KeepFalse(d)
                | KeepValue(d)
                | RangeEnd(_, _, d)
                | Advance(_, _, d),
            ) = code.last_mut()
            {
                *d = index[&(*d as usize)];
            }
            let State { locals, stack } = entries.remove(&start).expect("a reached block");
            blocks.push(Block {
                locals,
                stack,
                code,
            });
            positions.extend(pcs);
        }
        let function = Function {
            effects: 0,
            params,
            result,
            slots: body.slots as u32,
            blocks,
        };
        Ok((function, positions))
    }
}

// The compiler accepted the program, so a type this pass cannot follow is a
// gap in the prototype rather than a bad module.
fn untyped(reject: Reject) -> Reject {
    match reject {
        Reject::Type => Reject::Unsupported("operand types"),
        other => other,
    }
}

fn merge(known: &mut State, other: &State) -> Checked<bool> {
    let before = known.clone();
    if known.stack.len() != other.stack.len() {
        return Err(Reject::Flow);
    }
    for (a, b) in known.stack.iter_mut().zip(&other.stack) {
        *a = a.join(*b).ok_or(Reject::Unsupported("operand types"))?;
    }
    for (a, b) in known.locals.iter_mut().zip(&other.locals) {
        // A slot reused for another type is dead where the paths meet.
        *a = a.join(*b).unwrap_or(Ty::UNSET);
    }
    Ok(*known != before)
}

/// A program for the VM, and the block-order instruction behind each of its
/// positions. Takes only a verified module.
pub fn raise(module: &Module) -> (Program, Vec<Vec<usize>>) {
    let mut program = Program {
        strings: module.strings.iter().map(|s| s.as_str().into()).collect(),
        slots: module
            .functions
            .iter()
            .map(|f| (0..f.params.len()).collect())
            .collect(),
        ..Program::default()
    };
    let mut names: HashMap<&'static str, usize> = HashMap::new();
    let mut name = |text: &'static str| {
        *names.entry(text).or_insert_with(|| {
            program.strings.push(text.into());
            program.strings.len() - 1
        })
    };
    let mut origins = Vec::new();
    for f in &module.functions {
        let mut starts = Vec::new();
        let mut next = 0;
        for block in &f.blocks {
            starts.push(next);
            next += block.code.iter().filter(|i| **i != Inst::Fall).count();
        }
        let at = |d: u32| starts[d as usize];
        let (mut ops, mut origin) = (Vec::new(), Vec::new());
        for (n, &inst) in f.blocks.iter().flat_map(|b| &b.code).enumerate() {
            let op = match inst {
                Inst::Fall => continue,
                Inst::Int(n) => Op::Int(n),
                Inst::Float(n) => Op::Float(n),
                Inst::Bool(b) => Op::Bool(b),
                Inst::Null => Op::Null,
                Inst::Text(k) => Op::String(k as usize),
                Inst::Load(i) => Op::Load(i as usize),
                Inst::Store(i) => Op::Store(i as usize),
                Inst::Clear(a, b) => Op::Clear((a as usize) as u32, (b as usize) as u32),
                Inst::Pop => Op::Pop,
                Inst::Echo => Op::Echo,
                Inst::Join(n) => Op::Join(n as usize),
                Inst::Convert(ty) => Op::Cast(name(ty.name().expect("a verified type"))),
                Inst::AssertBool => Op::AssertBool,
                Inst::AddInt => Op::AddInt,
                Inst::SubtractInt => Op::SubInt,
                Inst::MultiplyInt => Op::MulInt,
                Inst::Call(f) => Op::Call((f as usize) as u32, (f as usize) as u32),
                Inst::Jump(d) => Op::Jump(at(d)),
                Inst::BranchFalse(d) => Op::BranchFalse(at(d)),
                Inst::KeepTrue(d) => Op::KeepTrue(at(d)),
                Inst::KeepFalse(d) => Op::KeepFalse(at(d)),
                Inst::KeepValue(d) => Op::KeepValue(at(d)),
                Inst::RangeEnd(a, b, d) => {
                    Op::RangeEnd((a as usize) as u32, (b as usize) as u32, (at(d)) as u32)
                }
                Inst::Advance(a, b, d) => {
                    Op::Advance((a as usize) as u32, (b as usize) as u32, (at(d)) as u32)
                }
                Inst::Return => Op::Return,
                Inst::Halt => Op::Halt,
                other => {
                    let find = |table: &[(&'static str, Inst)]| {
                        let found = table.iter().find(|(_, inst)| *inst == other);
                        found.map(|&(spelling, _)| spelling)
                    };
                    if let Some(spelling) = find(PREFIXES) {
                        Op::Unary(name(spelling))
                    } else {
                        Op::Binary(name(find(OPERATORS).expect("every operator is listed")))
                    }
                }
            };
            ops.push(op);
            origin.push(n);
        }
        program.bodies.push(Body {
            slots: f.slots as usize,
            ops,
            // A block's result is a record, which lowering refuses.
            #[cfg(any(feature = "host", feature = "parallel-exec"))]
            joins: Vec::new(),
        });
        origins.push(origin);
    }
    (program, origins)
}
