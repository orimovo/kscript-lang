//! `parallel { name: value }`, plan step 11. Entries run one after another in
//! the order written and build one record. Each must be independent, so a
//! later executor can run them at once without changing what a program means.
//! An entry is rejected unless that is proved from its instructions and those
//! of every function it can call.
use super::*;
use std::fmt::Write as _;

const MUTABLE: &str = "A parallel entry cannot use a var binding. Copy it into a let first";
const ESCAPES: &str = "A parallel entry cannot return from the enclosing function";
const OUTPUT: &str = "A parallel entry cannot write output";
#[cfg(feature = "host")]
const HOST: &str = "A parallel entry can only read through the host";
/// The host operations an entry may use: a file, a length, and a provider
/// operation or Redis command the host itself knows is a read. Anything not listed is refused,
/// so a new operation stays out until it is added here.
#[cfg(feature = "host")]
const READS: [&str; 10] = [
    "hostRead",
    "hostReadBytes",
    "hostByteLength",
    "hostInRequest",
    "hostServiceRead",
    "hostRedisRead",
    // Every thread finds the values the program started with.
    "hostSetting",
    "hostSettingKept",
    "hostSettingKeep",
    "hostSettingFailed",
];
const SLOT: &str = "A parallel entry cannot use an add-on's slot";
const DYNAMIC: &str = "A parallel entry cannot call a function value or a contract method";
/// A result's type name is for diagnostics. A nested result is abbreviated
/// and the whole name capped, or each level of nesting would double it.
const NAME_LIMIT: usize = 120;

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
        #[cfg(any(feature = "host", feature = "parallel-exec"))]
        let mut bounds = Vec::new();
        for (name, value) in items {
            let key = self.key(name);
            self.emit(Op::String(key));
            let first = self.body.ops.len();
            let kind = self.expr(value)?;
            if fields.insert(name.clone(), kind).is_some() {
                return Err(err("KS_DUPLICATE", span(value), "Duplicate field"));
            }
            #[cfg(any(feature = "host", feature = "parallel-exec"))]
            bounds.push((first, self.body.ops.len()));
            let ops = self.body.ops[first..].to_vec();
            let at = span(value);
            self.independent(&ops, &mutable, outer, at)?;
            self.cx.parallel.push(Entry {
                module: self.module,
                at,
                ops,
            });
        }
        let _end = self.emit(Op::Map(items.len()));
        #[cfg(any(feature = "host", feature = "parallel-exec"))]
        if let Some((name, _)) = items.first() {
            let key = self.key(name);
            self.body.joins.push(crate::vm::Join {
                key,
                entries: bounds,
                end: _end,
            });
        }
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
                Op::Load(slot) if mutable.contains(&slot) => return reject(MUTABLE),
                Op::LocalField(slot, _, _) if mutable.contains(&(slot as usize)) => {
                    return reject(MUTABLE);
                }
                Op::Store(slot) if slot < outer => return reject(MUTABLE),
                Op::SetPath(slot, _) if (slot as usize) < outer => return reject(MUTABLE),
                Op::Attach(_, _, layout) | Op::Closure(_, layout, _)
                    if self.cx.program.slots[layout as usize]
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
    pub(super) fn record(&mut self, fields: BTreeMap<String, String>) -> usize {
        if let Some(&id) = self.record_ids.get(&fields) {
            return id;
        }
        let mut spelled = String::from("{ ");
        for (index, (name, kind)) in fields.iter().enumerate() {
            if index > 0 {
                spelled.push_str(", ");
            }
            if spelled.len() + name.len() > NAME_LIMIT {
                spelled.push('…');
                break;
            }
            let kind = self.spell_kind(kind);
            let nested = kind.starts_with('{') || spelled.len() + kind.len() > NAME_LIMIT;
            let kind = if nested { "…" } else { &kind };
            let _ = write!(spelled, "{name}: {kind}");
        }
        spelled.push_str(" }");
        let id = self.push_record(fields.clone(), spelled);
        self.record_ids.insert(fields, id);
        id
    }

    /// What `err->where()` gives.
    pub(super) fn origin_rule(&mut self) -> usize {
        let place = [("file", "string"), ("line", "int"), ("column", "int")];
        let place = |more: (&str, &str)| -> BTreeMap<String, String> {
            let all = place.into_iter().chain([more]);
            all.map(|(k, t)| (k.to_owned(), t.to_owned())).collect()
        };
        let call = self.named_record(place(("function", "string")), "Call");
        self.named_record(place(("calls", &format!("#{call}[]"))), "Where")
    }

    fn named_record(&mut self, fields: BTreeMap<String, String>, name: &str) -> usize {
        if let Some(&id) = self.record_ids.get(&fields) {
            return id;
        }
        let id = self.push_record(fields.clone(), name.into());
        self.record_ids.insert(fields, id);
        id
    }

    /// A record type that no declaration names.
    pub(super) fn push_record(&mut self, fields: BTreeMap<String, String>, name: String) -> usize {
        // IDs name declarations and rules alike, so pad as signatures do.
        while self.declarations.len() < self.program.rules.len() {
            self.declarations.push(&SIGNATURE);
        }
        self.declarations.push(&SIGNATURE);
        let id = self.program.rules.len();
        self.program.rules.push(crate::refinement::Rule {
            shape: 0,
            base: "map",
            min: None,
            max: None,
            one_of: false,
            fold: 0,
            pattern: None,
            numbers: vec![],
            text: vec![],
            variants: vec![],
            checks: vec![],
            hooks: vec![],
            fields,
            optional: Default::default(),
            name,
            hidden: false,
        });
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
        // Shared by the entries. The first failure returns, so a body seen
        // before has been proved.
        let mut seen = HashSet::new();
        for entry in &self.parallel {
            let mut pending = vec![entry.ops.as_slice()];
            while let Some(ops) = pending.pop() {
                for &op in ops {
                    let message = match op {
                        Op::Echo => OUTPUT,
                        #[cfg(feature = "host")]
                        Op::Host(k) if READS.contains(&&*self.program.strings[k]) => continue,
                        #[cfg(feature = "host")]
                        Op::Host(_) => HOST,
                        Op::Apply(_) | Op::Invoke(..) => DYNAMIC,
                        Op::Method(k, _)
                            if matches!(
                                &*self.program.strings[k as usize],
                                "#slotGet" | "#slotPut"
                            ) =>
                        {
                            SLOT
                        }
                        Op::Call(target, _) => {
                            if seen.insert(target) {
                                pending.push(&bodies[target as usize].ops);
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
