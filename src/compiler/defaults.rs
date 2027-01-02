//! Defaults that run: see `modules::defaults`.
use super::{scoped::reached, *};
use crate::modules::defaults::hidden;

impl Compiler<'_, '_> {
    /// Runs the hidden function `name` of `owner` for a slot written as
    /// `written` there. What it reads is on the stack: see `load_kept`.
    pub(super) fn computed_default(
        &mut self,
        owner: usize,
        name: &str,
        written: &str,
    ) -> Result<()> {
        let id = self.cx.names[owner][name];
        let taken = self.cx.functions[id - 1].1.params.len();
        let layout = self.layout((0..taken).collect());
        self.emit(Op::Call(id as u32, layout as u32));
        let result = self.cx.functions[id - 1].1.result.as_deref();
        let kind = self.cx.resolve(owner, result.unwrap_or("any"));
        self.cast(&kind, &self.cx.resolve(owner, written), None)
    }

    /// The parameters of `f` that a default of `f` reads.
    pub(super) fn read_by_defaults(&self, owner: usize, f: &Function) -> HashSet<String> {
        let names = f
            .params
            .iter()
            .filter_map(|p| computed(p.default.as_ref()?));
        names
            .filter_map(|name| self.cx.names[owner].get(name))
            .flat_map(|&id| self.cx.functions[id - 1].1.params.iter())
            .map(|p| p.name.clone())
            .collect()
    }

    /// Puts the parameters that `default` reads on the stack, from where the
    /// call keeps them. One that was left out without a default is null.
    pub(super) fn load_kept(
        &mut self,
        owner: usize,
        default: &Expr,
        kept: &HashMap<String, usize>,
    ) {
        let Some(&id) = computed(default).and_then(|name| self.cx.names[owner].get(name)) else {
            return;
        };
        for p in &self.cx.functions[id - 1].1.params {
            let op = kept.get(&p.name).map_or(Op::Null, |&slot| Op::Load(slot));
            self.emit(op);
        }
    }

    /// Keeps the value on the stack for the defaults after it.
    pub(super) fn keep(&mut self, name: &str, kept: &mut HashMap<String, usize>) -> Result<()> {
        let slot = self.slot()?;
        self.emit(Op::Store(slot));
        self.emit(Op::Load(slot));
        kept.insert(name.to_owned(), slot);
        Ok(())
    }
}

impl Context<'_> {
    /// A default may read the clock and draw at random, and nothing else of
    /// the host: a call does not show that it is there. It cannot need itself.
    pub(super) fn check_defaults(&self) -> Result<()> {
        let bodies = &self.program.bodies;
        for (id, &(module, f)) in self.functions.iter().enumerate() {
            if !hidden(&f.name) {
                continue;
            }
            let id = id + 1;
            let at = f.body.first().map_or((0, 0), |s| (s.start, s.end));
            let refuse =
                |code, message| Err(in_module(&self.modules[module], err(code, at, message)));
            let mut seen = HashSet::new();
            let mut pending = vec![id];
            while let Some(next) = pending.pop() {
                for op in bodies.get(next).map_or(&[][..], |body| &body.ops) {
                    #[cfg(feature = "host")]
                    if matches!(*op, Op::Host(k) if !DEFAULT_CALLS.contains(&&*self.program.strings[k]))
                    {
                        return refuse(
                            "KS_DEFAULT",
                            "A default reads no file, network, terminal or service. Do that in the body",
                        );
                    }
                    let Some(called) = reached(op) else { continue };
                    if called == id {
                        return refuse("KS_CYCLE", text!("This default needs itself"));
                    }
                    if seen.insert(called) {
                        pending.push(called);
                    }
                }
            }
        }
        Ok(())
    }
}

/// What a default may ask the host for.
#[cfg(feature = "host")]
const DEFAULT_CALLS: [&str; 3] = ["hostClock", "hostRandom", "hostByteLength"];
