//! `parallel { name: value }`, plan step 11. Entries run one after another in
//! the order written and build one record. Each must be independent, so a
//! later executor can run them at once without changing what a program means.
//! An entry is rejected unless that is proved from its instructions and those
//! of every function it can call.
use super::*;

const MUTABLE: &str = "A parallel entry cannot use a var binding. Copy it into a let first";
const ESCAPES: &str = "A parallel entry cannot return from the enclosing function";
const OUTPUT: &str = "A parallel entry cannot write output";
const HOST: &str = "A parallel entry cannot use a host operation";
const DYNAMIC: &str = "A parallel entry cannot call a function value or a contract method";

/// The instructions of one entry, checked once every function has a body.
pub(super) struct Entry {
    module: usize,
    at: Span,
    ops: Vec<Op>,
}

impl Compiler<'_, '_> {
    pub(super) fn parallel(&mut self, entries: &Expr) -> Result<String> {
        let E::Map(items, _) = &entries.kind else {
            unreachable!("the parser builds a map")
        };
        let mutable: HashSet<usize> = self
            .scopes
            .iter()
            .flat_map(HashMap::values)
            .filter(|binding| binding.mutable)
            .map(|binding| binding.slot)
            .collect();
        let outer = self.live;
        let mut fields = BTreeMap::new();
        for (name, value) in items {
            let key = self.key(name);
            self.emit(Op::String(key));
            let first = self.body.ops.len();
            let kind = self.expr(value)?;
            if fields.insert(name.clone(), kind).is_some() {
                return Err(err("KS_DUPLICATE", span(value), "Duplicate field"));
            }
            let ops = self.body.ops[first..].to_vec();
            let at = span(value);
            self.independent(&ops, &mutable, outer, at)?;
            self.cx.parallel.push(Entry {
                module: self.module,
                at,
                ops,
            });
        }
        self.emit(Op::Map(items.len()));
        Ok(format!("#{}", self.cx.record(fields)))
    }

    // The rules only the enclosing frame can decide.
    fn independent(
        &self,
        ops: &[Op],
        mutable: &HashSet<usize>,
        outer: usize,
        at: Span,
    ) -> Result<()> {
        let reject = |message| Err(err("KS_PARALLEL", at, message));
        for &op in ops {
            match op {
                Op::Load(slot) | Op::LocalField(slot, _, _) if mutable.contains(&slot) => {
                    return reject(MUTABLE);
                }
                Op::Store(slot) | Op::SetPath(slot, _) if slot < outer => return reject(MUTABLE),
                Op::Attach(_, _, layout) | Op::Closure(_, layout, _)
                    if self.cx.program.slots[layout]
                        .iter()
                        .step_by(2)
                        .any(|slot| mutable.contains(slot)) =>
                {
                    return reject(MUTABLE);
                }
                Op::Return => return reject(ESCAPES),
                _ => {}
            }
        }
        Ok(())
    }
}

impl Context<'_> {
    // A record type for the result, so each field keeps its own kind.
    fn record(&mut self, fields: BTreeMap<String, String>) -> usize {
        if let Some(&id) = self.record_ids.get(&fields) {
            return id;
        }
        let spelled: Vec<_> = fields
            .iter()
            .map(|(name, kind)| format!("{name}: {}", self.spell_kind(kind)))
            .collect();
        let id = self.program.rules.len();
        self.program.rules.push(crate::refinement::Rule {
            base: "map",
            min: None,
            max: None,
            one_of: false,
            fold: 0,
            pattern: None,
            numbers: vec![],
            text: vec![],
            variants: vec![],
            fields: fields.clone(),
            optional: Default::default(),
            name: format!("{{ {} }}", spelled.join(", ")),
            hidden: false,
        });
        self.record_ids.insert(fields, id);
        id
    }

    // Follow every direct call. Anything whose target is only known when the
    // program runs is refused rather than assumed pure.
    pub(super) fn check_parallel(&self) -> Result<()> {
        let bodies: Vec<&Body> = self
            .program
            .bodies
            .iter()
            .chain(self.deferred.iter().map(|d| &d.body))
            .collect();
        for entry in &self.parallel {
            let mut seen = HashSet::new();
            let mut pending = vec![entry.ops.as_slice()];
            while let Some(ops) = pending.pop() {
                for &op in ops {
                    let message = match op {
                        Op::Echo => OUTPUT,
                        #[cfg(feature = "host")]
                        Op::Host(_) => HOST,
                        Op::Apply(_) | Op::Invoke(..) => DYNAMIC,
                        Op::Call(target, _) => {
                            if seen.insert(target) {
                                pending.push(&bodies[target].ops);
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    let error = err("KS_PARALLEL", entry.at, message);
                    return Err(in_module(&self.modules[entry.module], error));
                }
            }
        }
        Ok(())
    }
}
