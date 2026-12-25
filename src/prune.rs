//! Leave out the bodies an executable can never enter, before it is emitted.

#[cfg(any(test, feature = "fast-build"))]
use crate::vm::Body;
use crate::vm::{Op, Program};

impl Program {
    /// Which bodies the entry can reach. Every operand that names a body must
    /// be listed here: a new one left out is a miscompile.
    pub(crate) fn reachable(&self) -> Vec<bool> {
        let mut found = vec![false; self.bodies.len()];
        let mut pending = vec![0];
        pending.extend(self.rules.iter().flat_map(|rule| rule.vets()));
        while let Some(body) = pending.pop() {
            if std::mem::replace(&mut found[body], true) {
                continue;
            }
            for op in &self.bodies[body].ops {
                match *op {
                    Op::Call(id, _) | Op::Invoke(id, _, _) | Op::Closure(id, _, _) => {
                        pending.push(id)
                    }
                    // The first operand is the method's key, which is also
                    // its fallback body.
                    Op::Attach(key, body, _) => pending.extend([key, body]),
                    _ => {}
                }
            }
        }
        found
    }

    /// Whether it calls a library's own program: see `own.rs`.
    #[cfg(feature = "host")]
    pub(crate) fn owns(&self) -> bool {
        let own = |op: &Op| {
            matches!(*op, Op::Host(k) if matches!(
                &*self.strings[k],
                "hostOwn" | "hostOwnWait" | "hostGuard"
            ))
        };
        let bodies = self.bodies.iter().zip(self.reachable());
        bodies
            .filter(|(_, r)| *r)
            .any(|(b, _)| b.ops.iter().any(own))
    }

    /// Whether it can start the program of this name. The compiler writes the
    /// name just before it, below the request.
    #[cfg(feature = "host")]
    pub(crate) fn calls_own(&self, name: &str) -> bool {
        let text = |k: usize| &*self.strings[k];
        let bodies = self.bodies.iter().zip(self.reachable());
        bodies.filter(|(_, r)| *r).any(|(b, _)| {
            let named = |op: &Op| matches!(*op, Op::String(k) if text(k) == name);
            let asks = |op: &Op| matches!(*op, Op::Host(k) if matches!(text(k), "hostOwn" | "hostOwnWait"));
            b.ops.iter().any(asks) && b.ops.iter().any(named)
        })
    }

    /// Keep the reachable bodies and the argument layouts they use, in their
    /// original order. Every operand that names a layout must be listed here.
    #[cfg(any(test, feature = "fast-build"))]
    pub(crate) fn prune(&mut self) {
        let mut ids = vec![usize::MAX; self.bodies.len()];
        let kept = self.reachable();
        let kept = ids.iter_mut().zip(kept).filter(|(_, kept)| *kept);
        for (new, (id, _)) in kept.enumerate() {
            *id = new;
        }
        for rule in &mut self.rules {
            renumber(rule, &ids);
        }
        let mut layouts = vec![usize::MAX; self.slots.len()];
        let mut slots = Vec::new();
        let mut layout = |old: &mut usize, all: &mut Vec<Vec<usize>>| {
            if layouts[*old] == usize::MAX {
                layouts[*old] = slots.len();
                slots.push(std::mem::take(&mut all[*old]));
            }
            *old = layouts[*old];
        };
        let old = std::mem::take(&mut self.bodies);
        self.bodies = old
            .into_iter()
            .zip(&ids)
            .filter(|(_, id)| **id != usize::MAX)
            .map(|(mut body, _): (Body, _)| {
                for op in &mut body.ops {
                    match op {
                        Op::Call(id, at) | Op::Invoke(id, at, _) | Op::Closure(id, at, _) => {
                            *id = ids[*id];
                            layout(at, &mut self.slots);
                        }
                        Op::Attach(key, body, at) => {
                            *key = ids[*key];
                            *body = ids[*body];
                            layout(at, &mut self.slots);
                        }
                        Op::Group(at, _) => layout(at, &mut self.slots),
                        _ => {}
                    }
                }
                body
            })
            .collect();
        self.slots = slots;
    }
}

/// The functions of a type follow to their new numbers.
#[cfg(any(test, feature = "fast-build"))]
fn renumber(rule: &mut crate::refinement::Rule, ids: &[usize]) {
    if rule.base == "map" {
        return;
    }
    for term in &mut rule.checks {
        if let Some(id) = term
            .strip_prefix(['~', '?'])
            .and_then(|id| id.parse::<usize>().ok())
        {
            *term = format!("{}{}", &term[..1], ids[id]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(bodies: &[&[Op]], layouts: usize) -> Program {
        Program {
            bodies: bodies
                .iter()
                .map(|ops| Body {
                    slots: 0,
                    ops: ops.to_vec(),
                    #[cfg(any(feature = "host", feature = "parallel-exec"))]
                    joins: Default::default(),
                })
                .collect(),
            slots: (0..layouts).map(|i| vec![i]).collect(),
            ..Program::default()
        }
    }

    #[test]
    fn keeps_every_reference_and_drops_the_rest() {
        let mut p = program(
            &[
                &[Op::Call(2, 3), Op::Closure(3, 1, 0), Op::Group(1, true)],
                &[Op::Call(1, 0)],
                &[Op::Attach(4, 5, 2), Op::Invoke(4, 3, true)],
                &[Op::Call(3, 1)],
                &[Op::Return],
                &[Op::Halt],
            ],
            4,
        );
        for _ in 0..2 {
            p.prune();
            let ops: Vec<_> = p.bodies.iter().map(|b| b.ops.clone()).collect();
            assert_eq!(
                format!("{ops:?}"),
                format!(
                    "{:?}",
                    [
                        vec![Op::Call(1, 0), Op::Closure(2, 1, 0), Op::Group(1, true)],
                        vec![Op::Attach(3, 4, 2), Op::Invoke(3, 0, true)],
                        vec![Op::Call(2, 1)],
                        vec![Op::Return],
                        vec![Op::Halt],
                    ]
                )
            );
            assert_eq!(p.slots, [vec![3], vec![1], vec![2]]);
        }
    }
}
