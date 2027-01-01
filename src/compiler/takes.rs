//! A struct method may change `this`: assign it or a field, or update one in
//! place. It gives back its result beside the changed value, and a call on a
//! `var` puts that into the `var`. Every other way of calling it is refused.
use super::*;
use crate::naming::{Item, visit};

/// Whether the body says anything that could change `this`. Which of these do
/// depends on types, so the method is then compiled once to see.
fn may_take(body: &[Stmt]) -> bool {
    let mut found = false;
    visit(body, &mut |item| match item {
        Item::Stmt(Stmt {
            kind: S::Assign { name, .. },
            ..
        }) => found |= name == "this",
        Item::Expr(Expr {
            kind: E::Method(receiver, ..),
            ..
        }) => {
            let root = updates::target(receiver).0;
            found |= matches!(&root.kind, E::Name(name) if name == "this");
        }
        _ => {}
    });
    found
}

impl Context<'_> {
    /// Fill `takes` with the methods that write `this`. One that does it
    /// through another is found on the next round.
    pub(super) fn find_takers(&mut self) {
        let mut open: Vec<usize> = (1..=self.functions.len())
            .filter(|&id| {
                let f = self.functions[id - 1].1;
                f.name.starts_with('#')
                    && f.params.first().is_some_and(|p| p.name == "this")
                    && !self.self_only.contains(&id)
                    && may_take(&f.body)
            })
            .collect();
        let notes = self.notes.len();
        loop {
            let found = self.takes.len();
            open.retain(|&id| {
                let (module, f) = self.functions[id - 1];
                let (deferred, closures) = (self.deferred.len(), self.closures.len());
                let parallel = self.parallel.len();
                let copied = self.stamped.values().any(|&(_, stamp)| stamp == id);
                self.wrote_this = false;
                let mut probe = Compiler::blank(self, module, Some(f));
                probe.takes_this = true;
                probe.copied = copied;
                // The main pass tells every mistake.
                let _ = probe.build_function(f);
                self.deferred.truncate(deferred);
                self.closures.truncate(closures);
                self.parallel.truncate(parallel);
                if self.wrote_this {
                    self.takes.insert(id);
                    let name = f.name.rsplit_once('.').map_or("", |(_, name)| name);
                    self.take_names.insert(name.to_owned());
                }
                !self.wrote_this
            });
            if found == self.takes.len() {
                break;
            }
        }
        self.notes.truncate(notes);
    }
}

impl Compiler<'_, '_> {
    /// A write of the binding `name`.
    pub(super) fn note_write(&mut self, name: &str) {
        if self.takes_this && name == "this" {
            self.cx.wrote_this = true;
        }
    }

    /// Return the value on the stack, beside `this` in a method that changes it.
    pub(super) fn emit_return(&mut self) -> Result<()> {
        if let Some((check, at)) = self.late_result {
            let pc = self.emit(check);
            self.spans[pc] = at;
        }
        if self.takes_this {
            let this = self.find("this")?.slot;
            self.emit(Op::Load(this));
            self.emit(Op::List(2));
        }
        self.emit(Op::Return);
        Ok(())
    }

    /// After the call of a method that changes `this`: store the changed value
    /// in the `var` it was called on, and leave the result.
    pub(super) fn take_back(
        &mut self,
        owner: usize,
        f: &Function,
        receiver: Option<&Expr>,
    ) -> Result<()> {
        let name = f.name.rsplit_once('.').map_or("", |(_, name)| name);
        let binding = match receiver {
            Some(receiver) => self.written(receiver, name)?,
            None => {
                let text = format!("->{name} changes this. Call it on a var");
                return Err(err("KS_IMMUTABLE", self.at, &text));
            }
        };
        let pair = self.slot()?;
        self.emit(Op::Store(pair));
        self.emit(Op::Load(pair));
        self.emit(Op::Int(1));
        self.emit(Op::Index);
        // A generic record's method does not know the arguments of the `var`.
        let declared = self.cx.resolve(owner, &f.params[0].ty);
        if binding.kind.trim_end_matches('?') != declared {
            self.cast("any", &binding.kind, None)?;
        }
        self.emit(Op::Store(binding.slot));
        self.emit(Op::Load(pair));
        self.emit(Op::Int(0));
        self.emit(Op::Index);
        self.emit(Op::Clear(pair as u32, pair as u32 + 1));
        self.live = pair;
        // The `var` stays present. What was known of its fields is not.
        self.facts
            .retain(|(slot, path)| *slot != binding.slot || path.is_empty());
        self.assigned.push(binding.slot);
        Ok(())
    }
}
