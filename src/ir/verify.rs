//! Checks a module without running it. Every block is checked once against its
//! own declaration, so the work is linear in the encoded size and a loop needs
//! no iteration. Writer and reader both apply it.
use super::*;

/// What is known at one point in a block.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub locals: Vec<Ty>,
    pub stack: Vec<Ty>,
}

/// The block a terminator names, then the block that follows it.
pub type Edges = (Option<(u32, State)>, Option<State>);

/// The parts of a module an instruction can refer to.
pub struct Scope<'a> {
    pub strings: usize,
    pub signatures: &'a [(Vec<Ty>, Ty)],
}

impl State {
    fn push(&mut self, ty: Ty) -> Checked<()> {
        if self.stack.len() >= MAX_STACK {
            return Err(Reject::Limit);
        }
        self.stack.push(ty);
        Ok(())
    }
    fn pop(&mut self) -> Checked<Ty> {
        self.stack.pop().ok_or(Reject::Flow)
    }
    fn expect(&mut self, ty: Ty) -> Checked<()> {
        if self.pop()? == ty {
            Ok(())
        } else {
            Err(Reject::Type)
        }
    }
    fn local(&mut self, slot: u32) -> Checked<&mut Ty> {
        self.locals.get_mut(slot as usize).ok_or(Reject::Flow)
    }
    fn counter(&mut self, slot: u32) -> Checked<()> {
        if *self.local(slot)? == Ty::INT {
            Ok(())
        } else {
            Err(Reject::Type)
        }
    }

    /// Applies an instruction that does not end a block.
    pub fn step(&mut self, inst: Inst, scope: &Scope<'_>) -> Checked<()> {
        use Inst::*;
        let ty = match inst {
            Int(_) => Ty::INT,
            // The language has no infinity or NaN, and NaN has many encodings.
            Float(n) if n.is_finite() => Ty::FLOAT,
            Float(_) => return Err(Reject::Encoding),
            Bool(_) => Ty::BOOL,
            Null => Ty::NULL,
            Text(k) if (k as usize) < scope.strings => Ty::TEXT,
            Text(_) => return Err(Reject::Flow),
            Load(slot) => match *self.local(slot)? {
                Ty::UNSET => return Err(Reject::Type),
                ty => ty,
            },
            Store(slot) => {
                let ty = self.pop()?;
                *self.local(slot)? = ty;
                return Ok(());
            }
            Clear(start, end) => {
                self.locals
                    .get_mut(start as usize..end as usize)
                    .ok_or(Reject::Flow)?
                    .fill(Ty::UNSET);
                return Ok(());
            }
            Pop | Echo => {
                self.pop()?;
                return Ok(());
            }
            Join(n) => {
                let left = self.stack.len().checked_sub(n as usize);
                self.stack.truncate(left.ok_or(Reject::Flow)?);
                Ty::TEXT
            }
            Convert(to) => {
                if to.name().is_none() || !self.pop()?.fits(to) {
                    return Err(Reject::Type);
                }
                to
            }
            AssertBool | Not => {
                self.expect(Ty::BOOL)?;
                Ty::BOOL
            }
            Negate | Plus => {
                let ty = self.pop()?;
                if !ty.numeric() {
                    return Err(Reject::Type);
                }
                ty
            }
            Equal | NotEqual | Same | NotSame => {
                self.pop()?;
                self.pop()?;
                Ty::BOOL
            }
            Less | LessEqual | Greater | GreaterEqual => {
                let (right, left) = (self.pop()?, self.pop()?);
                if !(left.numeric() && right.numeric() || left == Ty::TEXT && right == Ty::TEXT) {
                    return Err(Reject::Type);
                }
                Ty::BOOL
            }
            Add | Subtract | Multiply | Divide | Remainder => {
                let (right, left) = (self.pop()?, self.pop()?);
                match (left, right) {
                    (Ty::TEXT, Ty::TEXT) if inst == Add => Ty::TEXT,
                    (Ty::INT, Ty::INT) if inst != Divide => Ty::INT,
                    _ if left.numeric() && right.numeric() => Ty::FLOAT,
                    _ => return Err(Reject::Type),
                }
            }
            AddInt | SubtractInt | MultiplyInt => {
                self.expect(Ty::INT)?;
                self.expect(Ty::INT)?;
                Ty::INT
            }
            Call(f) => {
                // The entry is not a function a program can name.
                if f == 0 {
                    return Err(Reject::Flow);
                }
                let (params, result) = scope.signatures.get(f as usize).ok_or(Reject::Flow)?;
                let start = self.stack.len().checked_sub(params.len());
                let args = self.stack.split_off(start.ok_or(Reject::Flow)?);
                if !args.iter().zip(params).all(|(arg, param)| arg.fits(*param)) {
                    return Err(Reject::Type);
                }
                *result
            }
            _ => return Err(Reject::Flow),
        };
        self.push(ty)
    }

    /// The state on each edge out of a terminator.
    pub fn leave(mut self, inst: Inst, entry: bool, result: Ty) -> Checked<Edges> {
        use Inst::*;
        Ok(match inst {
            Fall => (None, Some(self)),
            Jump(d) => (Some((d, self)), None),
            BranchFalse(d) => {
                self.expect(Ty::BOOL)?;
                (Some((d, self.clone())), Some(self))
            }
            KeepTrue(d) | KeepFalse(d) => {
                let mut next = self.clone();
                next.expect(Ty::BOOL)?;
                (Some((d, self)), Some(next))
            }
            KeepValue(d) => {
                let mut next = self.clone();
                let kept = next.pop()?.present();
                *self.stack.last_mut().ok_or(Reject::Flow)? = kept;
                (Some((d, self)), Some(next))
            }
            RangeEnd(counter, bound, d) | Advance(counter, bound, d) => {
                self.counter(counter)?;
                self.counter(bound)?;
                (Some((d, self.clone())), Some(self))
            }
            Return if !entry => {
                if !self.pop()?.fits(result) {
                    return Err(Reject::Type);
                }
                // Operands left behind would leak into the caller.
                if !self.stack.is_empty() {
                    return Err(Reject::Flow);
                }
                (None, None)
            }
            Halt if entry && self.stack.is_empty() => (None, None),
            _ => return Err(Reject::Flow),
        })
    }
}

fn arrives(state: &State, block: Option<&Block>) -> Checked<()> {
    let block = block.ok_or(Reject::Flow)?;
    if state.stack.len() != block.stack.len() {
        return Err(Reject::Flow);
    }
    let pairs = |from: &[Ty], to: &[Ty]| from.iter().zip(to).all(|(a, b)| a.fits(*b));
    if pairs(&state.stack, &block.stack) && pairs(&state.locals, &block.locals) {
        Ok(())
    } else {
        Err(Reject::Type)
    }
}

fn body(f: &Function, entry: bool, scope: &Scope<'_>, work: &mut usize) -> Checked<()> {
    let slots = f.slots as usize;
    // A first block may also be a loop head, so it states what callers give.
    let mut start = State {
        locals: f.params.clone(),
        stack: Vec::new(),
    };
    start.locals.resize(slots, Ty::UNSET);
    arrives(&start, f.blocks.first())?;
    for (at, block) in f.blocks.iter().enumerate() {
        if block.locals.len() != slots || block.stack.contains(&Ty::UNSET) {
            return Err(Reject::Type);
        }
        let mut state = State {
            locals: block.locals.clone(),
            stack: block.stack.clone(),
        };
        let (&last, code) = block.code.split_last().ok_or(Reject::Flow)?;
        for &inst in code {
            let cost = match inst {
                Inst::Clear(start, end) => end.saturating_sub(start) as usize,
                Inst::Call(f) => scope.signatures.get(f as usize).map_or(0, |s| s.0.len()),
                _ => 0,
            };
            *work = work.checked_sub(1 + cost).ok_or(Reject::Limit)?;
            state.step(inst, scope)?;
        }
        if !last.ends_block() {
            return Err(Reject::Flow);
        }
        let (named, next) = state.leave(last, entry, f.result)?;
        if let Some((target, state)) = named {
            // A range leaves forwards. The VM reads the loop body between.
            if matches!(last, Inst::RangeEnd(..)) && target as usize <= at {
                return Err(Reject::Flow);
            }
            arrives(&state, f.blocks.get(target as usize))?;
        }
        if let Some(state) = next {
            arrives(&state, f.blocks.get(at + 1))?;
        }
    }
    Ok(())
}

/// The effects of each function with those of everything it calls.
pub fn effects(functions: &[Function]) -> Vec<u32> {
    let mut found = vec![0; functions.len()];
    let mut callers = vec![Vec::new(); functions.len()];
    for (id, f) in functions.iter().enumerate() {
        for inst in f.blocks.iter().flat_map(|b| &b.code) {
            match *inst {
                Inst::Echo => found[id] |= OUTPUT,
                Inst::Call(to) => {
                    if let Some(list) = callers.get_mut(to as usize) {
                        list.push(id);
                    }
                }
                _ => {}
            }
        }
    }
    // An effect travels each edge once.
    let mut pending: Vec<usize> = (0..found.len()).filter(|&id| found[id] != 0).collect();
    while let Some(id) = pending.pop() {
        for &caller in &callers[id] {
            if found[caller] | found[id] != found[caller] {
                found[caller] |= found[id];
                pending.push(caller);
            }
        }
    }
    found
}

fn source_map(module: &Module, map: &SourceMap) -> Checked<()> {
    if map.modules.len() > MAX_FUNCTIONS {
        return Err(Reject::Limit);
    }
    if map.functions.len() != module.functions.len() {
        return Err(Reject::SourceMap);
    }
    for (f, ranges) in module.functions.iter().zip(&map.functions) {
        let count: usize = f.blocks.iter().map(|b| b.code.len()).sum();
        let len = map.modules.get(ranges.module as usize);
        let len = *len.ok_or(Reject::SourceMap)?;
        if ranges.spans.len() != count
            || ranges
                .spans
                .iter()
                .any(|&(start, end)| start > end || end > len)
        {
            return Err(Reject::SourceMap);
        }
    }
    Ok(())
}

pub fn module(module: &Module) -> Checked<()> {
    let functions = &module.functions;
    let blocks = functions.iter().map(|f| f.blocks.len()).sum::<usize>();
    let code = functions.iter().flat_map(|f| &f.blocks);
    if module.strings.len() > MAX_STRINGS
        || functions.len() > MAX_FUNCTIONS
        || blocks > MAX_BLOCKS
        || code.map(|b| b.code.len()).sum::<usize>() > MAX_INSTRUCTIONS
        || functions.iter().any(|f| f.slots as usize > MAX_SLOTS)
        || functions
            .iter()
            .flat_map(|f| &f.blocks)
            .any(|b| b.stack.len() > MAX_STACK)
    {
        return Err(Reject::Limit);
    }
    let entry = functions.first().ok_or(Reject::Flow)?;
    if !entry.params.is_empty() || entry.result != Ty::NULL {
        return Err(Reject::Type);
    }
    for f in functions {
        if f.params.len() > f.slots as usize || f.params.contains(&Ty::UNSET) {
            return Err(Reject::Type);
        }
        if f.result == Ty::UNSET {
            return Err(Reject::Type);
        }
    }
    let signatures: Vec<_> = functions
        .iter()
        .map(|f| (f.params.clone(), f.result))
        .collect();
    let scope = Scope {
        strings: module.strings.len(),
        signatures: &signatures,
    };
    let mut work = MAX_WORK;
    for (id, f) in functions.iter().enumerate() {
        body(f, id == 0, &scope, &mut work)?;
    }
    // Declared too low hides an effect. Declared too high is not canonical.
    if functions.iter().map(|f| f.effects).ne(effects(functions)) {
        return Err(Reject::Effect);
    }
    module
        .map
        .as_ref()
        .map_or(Ok(()), |map| source_map(module, map))
}
