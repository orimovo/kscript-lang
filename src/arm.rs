//! Finds the `parallel` blocks worth reading ahead for, once a program has its
//! final instructions. Marking a block changes no position and no step count.
use crate::vm::{Op, Program};
use std::collections::BTreeSet;

/// The slots of the enclosing frame that these instructions read.
pub(crate) fn inputs(program: &Program, ops: &[Op]) -> BTreeSet<usize> {
    let mut slots = BTreeSet::new();
    for &op in ops {
        match op {
            Op::Load(slot) => {
                slots.insert(slot);
            }
            Op::LocalField(slot, _, _) => {
                slots.insert(slot as usize);
            }
            Op::RangeEnd(a, b, _) | Op::Advance(a, b, _) => slots.extend([a as usize, b as usize]),
            Op::Group(layout, _) => slots.extend(&program.slots[layout]),
            Op::Attach(_, _, layout) | Op::Closure(_, layout, _) => {
                slots.extend(program.slots[layout as usize].iter().step_by(2));
            }
            _ => {}
        }
    }
    slots
}

#[cfg(feature = "host")]
impl Program {
    /// Mark each block with at least two entries that can read outside the
    /// process. The key of every entry, and the record after the last, become
    /// a host operation named `#block` that pushes the same value
    /// (`ahead::mark`). A layout tells it where entries start and what they
    /// use: body, slots, end, count, then per entry its first instruction,
    /// whether it reads, how many slots it uses, and those.
    pub(crate) fn arm_reads(&mut self) {
        let reads = self.readers();
        for body in 0..self.bodies.len() {
            for join in self.bodies[body].joins.clone() {
                let ops = &self.bodies[body].ops;
                let reading: Vec<bool> = join
                    .entries
                    .iter()
                    .map(|&(start, end)| self.reaches(&ops[start..end], &reads))
                    .collect();
                if reading.iter().filter(|reads| **reads).count() < 2 {
                    continue;
                }
                let keys: Option<Vec<usize>> = join
                    .entries
                    .iter()
                    .map(|&(start, _)| match ops.get(start.checked_sub(1)?) {
                        Some(&Op::String(key)) => Some(key),
                        _ => None,
                    })
                    .collect();
                let count = join.entries.len();
                let (Some(keys), Some(&Op::Map(n))) = (keys, ops.get(join.end)) else {
                    continue;
                };
                if n != count || keys[0] != join.key {
                    continue;
                }
                let mut layout = vec![body, self.bodies[body].slots, join.end, count];
                for (&(start, end), &reads) in join.entries.iter().zip(&reading) {
                    let used = inputs(self, &ops[start..end]);
                    layout.extend([start, usize::from(reads), used.len()]);
                    layout.extend(used);
                }
                let id = self.slots.len();
                self.slots.push(layout);
                for (entry, (&(start, _), key)) in join.entries.iter().zip(keys).enumerate() {
                    let name = format!("#block:{id}:{entry}:{}", self.strings[key]);
                    self.mark(body, start - 1, name);
                }
                self.mark(body, join.end, format!("#block:{id}:{count}"));
            }
        }
    }

    /// Lets helper threads run this program. Its text is copied once for all
    /// of them, and each keeps the last program it ran.
    pub(crate) fn lend(&mut self) {
        use std::{cell::RefCell, rc::Rc, sync::Arc};
        let marked = |op: &Op| matches!(*op, Op::Host(k) if self.strings[k].starts_with('#'));
        if !self.bodies.iter().flat_map(|body| &body.ops).any(marked) {
            return;
        }
        struct Parts {
            bodies: Vec<crate::vm::Body>,
            slots: Vec<Vec<usize>>,
            rules: Vec<crate::refinement::Rule>,
            strings: Vec<String>,
        }
        thread_local! {
            static LAST: RefCell<Option<(Arc<Parts>, Rc<Program>)>> = const { RefCell::new(None) };
        }
        let parts = Arc::new(Parts {
            bodies: self.bodies.clone(),
            slots: self.slots.clone(),
            rules: self.rules.clone(),
            strings: self.strings.iter().map(|s| s.to_string()).collect(),
        });
        self.ahead.0 = Some(Arc::new(move |body, pc, locals| {
            let program = LAST.with_borrow_mut(|last| match last {
                Some((held, program)) if Arc::ptr_eq(held, &parts) => program.clone(),
                _ => {
                    let program = Rc::new(Program {
                        bodies: parts.bodies.clone(),
                        slots: parts.slots.clone(),
                        rules: parts.rules.clone(),
                        strings: parts.strings.iter().map(|s| s.as_str().into()).collect(),
                        ..Program::default()
                    });
                    *last = Some((parts.clone(), program.clone()));
                    program
                }
            });
            program.run_entry(body, pc, locals);
        }));
    }

    fn mark(&mut self, body: usize, pc: usize, name: String) {
        self.bodies[body].ops[pc] = Op::Host(self.strings.len());
        self.strings.push(name.as_str().into());
    }

    fn reaches(&self, ops: &[Op], bodies: &[bool]) -> bool {
        ops.iter().any(|op| match *op {
            Op::Host(k) => crate::system::AHEAD.contains(&&*self.strings[k]),
            Op::Call(next, _) => bodies[next as usize],
            _ => false,
        })
    }

    // The bodies that hold such a read or can call one.
    fn readers(&self) -> Vec<bool> {
        let mut found = vec![false; self.bodies.len()];
        loop {
            let next: Vec<bool> = self
                .bodies
                .iter()
                .map(|body| self.reaches(&body.ops, &found))
                .collect();
            if next == found {
                return found;
            }
            found = next;
        }
    }
}
