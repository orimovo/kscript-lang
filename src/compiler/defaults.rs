//! Defaults that run: see `modules::defaults`.
use super::{scoped::reached, *};
use crate::modules::defaults::hidden;

impl Compiler<'_, '_> {
    /// Runs the hidden function `name` of `owner` for a slot written as
    /// `written` there.
    pub(super) fn computed_default(
        &mut self,
        owner: usize,
        name: &str,
        written: &str,
    ) -> Result<()> {
        let id = self.cx.names[owner][name];
        let layout = self.layout(vec![]);
        self.emit(Op::Call(id, layout));
        let result = self.cx.functions[id - 1].1.result.as_deref();
        let kind = self.cx.resolve(owner, result.unwrap_or("any"));
        self.cast(&kind, &self.cx.resolve(owner, written), None)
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
                        return refuse("KS_CYCLE", "This default needs itself");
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
const DEFAULT_CALLS: [&str; 7] = [
    "hostClock",
    "hostNow",
    "hostUuid",
    "hostUuidSorted",
    "hostEntropy",
    "hostRandom",
    "hostByteLength",
];
