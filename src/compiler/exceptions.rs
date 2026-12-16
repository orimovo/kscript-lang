use super::*;
use crate::syntax::Catch;

// Each protected region has a single cleanup block. Remember which exit
// brought us here so nested finally clauses do not duplicate user code.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Exit {
    Return,
    Break,
    Continue,
}

pub(super) struct Region {
    loops: usize,
    mode: usize,
    pending: Vec<(Exit, usize)>,
}

impl Compiler<'_, '_> {
    pub(super) fn leave_region(&mut self, exit: Exit) -> bool {
        let Some(region) = self.regions.last() else {
            return false;
        };
        if exit != Exit::Return && self.loops.len() > region.loops {
            return false;
        }
        let mode = region.mode;
        self.emit(Op::Unguard);
        if exit == Exit::Return {
            self.emit(Op::Store(mode + 1));
        }
        self.emit(Op::Int(exit as i64));
        self.emit(Op::Store(mode));
        let jump = self.emit(Op::Jump(0));
        self.regions.last_mut().unwrap().pending.push((exit, jump));
        true
    }
    pub(super) fn finish_exit(&mut self, exit: Exit) -> Result<()> {
        if self.leave_region(exit) {
            return Ok(());
        }
        if exit == Exit::Return {
            if self.handler.is_some() {
                self.handler_exit();
            } else {
                self.emit(Op::Return);
            }
        } else {
            let active = self
                .loops
                .last()
                .ok_or_else(|| err("KS_LOOP", self.at, "Expected an enclosing loop"))?;
            self.clear_from(active.first_local);
            let mark = self.emit(Op::Jump(0));
            let l = self.loops.last_mut().unwrap();
            if exit == Exit::Break {
                l.breaks.push(mark)
            } else {
                l.continues.push(mark)
            }
        }
        Ok(())
    }
    fn filter_error(&mut self, slot: usize, kind: &str) -> usize {
        let field = self.key("type");
        let equal = self.key("==");
        let mut found = vec![];
        for (i, part) in kind.split('|').enumerate() {
            if i > 0 {
                found.push(self.emit(Op::KeepTrue(0)));
            }
            let word = self.key(part);
            self.emit(Op::LocalField(slot, field, false));
            self.emit(Op::String(word));
            self.emit(Op::Binary(equal));
        }
        for jump in found {
            self.patch(jump)
        }
        self.emit(Op::BranchFalse(0))
    }
    pub(super) fn recover(
        &mut self,
        input: &Expr,
        kind: Option<&str>,
        fallback: &Expr,
    ) -> Result<String> {
        let guard = self.emit(Op::Guard(0));
        let normal = self.expr(input)?;
        self.emit(Op::Unguard);
        let end = self.emit(Op::Jump(0));
        self.patch(guard);
        self.scopes.push(HashMap::new());
        let slot = self.declare("err", "map".into(), false)?;
        self.emit(Op::Store(slot));
        let skip = kind.map(|k| self.filter_error(slot, k));
        self.caught.push(slot);
        let other = self.expr(fallback)?;
        self.caught.pop();
        self.clear_from(slot);
        self.live = slot;
        self.pop_scope();
        if let Some(skip) = skip {
            let done = self.emit(Op::Jump(0));
            self.patch(skip);
            self.emit(Op::Load(slot));
            self.emit(Op::Raise);
            self.patch(done);
        }
        self.patch(end);
        Ok(if normal == other {
            normal
        } else {
            "any".into()
        })
    }
    pub(super) fn protected(
        &mut self,
        body: &[Stmt],
        catches: &[Catch],
        cleanup: &[Stmt],
    ) -> Result<()> {
        let mode = self.slot()?;
        let payload = self.slot()?;
        self.regions.push(Region {
            loops: self.loops.len(),
            mode,
            pending: vec![],
        });
        let guard = self.emit(Op::Guard(0));
        self.block(body)?;
        let mut success = vec![self.emit(Op::Jump(0))];
        self.patch(guard);
        // A catch may itself throw. Save the original independently of
        // the handler's local binding for a bare rethrow.
        self.emit(Op::Store(payload));
        // Establish the handler with a clean operand stack.
        let second = self.emit(Op::Guard(0));
        for catch in catches {
            self.scopes.push(HashMap::new());
            let slot = self.declare(&catch.name, "map".into(), false)?;
            self.emit(Op::Load(payload));
            self.emit(Op::Store(slot));
            let skip = catch.kind.as_ref().map(|k| self.filter_error(slot, k));
            self.caught.push(payload);
            let filter = if let Some(test) = &catch.filter {
                self.condition(test)?;
                Some(self.emit(Op::BranchFalse(0)))
            } else {
                None
            };
            self.scoped_statements(&catch.body)?;
            self.caught.pop();
            self.pop_scope();
            self.live = slot;
            success.push(self.emit(Op::Jump(0)));
            for i in skip.into_iter().chain(filter) {
                self.patch(i)
            }
        }
        self.emit(Op::Unguard);
        self.emit(Op::Load(payload));
        self.patch(second);
        self.emit(Op::Store(payload));
        self.emit(Op::Int(-1));
        self.emit(Op::Store(mode));
        let failed = self.emit(Op::Jump(0));
        for i in success {
            self.patch(i)
        }
        self.emit(Op::Unguard);
        self.emit(Op::Int(-2));
        self.emit(Op::Store(mode));
        let region = self.regions.pop().unwrap();
        self.patch(failed);
        for &(_, i) in &region.pending {
            self.patch(i)
        }
        self.block(cleanup)?;
        let eq = self.key("==");
        for exit in [Exit::Return, Exit::Break, Exit::Continue] {
            if !region.pending.iter().any(|&(e, _)| e == exit) {
                continue;
            }
            self.emit(Op::Load(mode));
            self.emit(Op::Int(exit as i64));
            self.emit(Op::Binary(eq));
            let next = self.emit(Op::BranchFalse(0));
            if exit == Exit::Return {
                self.emit(Op::Load(payload));
            }
            self.finish_exit(exit)?;
            self.patch(next);
        }
        self.emit(Op::Load(mode));
        self.emit(Op::Int(-1));
        self.emit(Op::Binary(eq));
        let done = self.emit(Op::BranchFalse(0));
        self.emit(Op::Load(payload));
        self.emit(Op::Raise);
        self.patch(done);
        self.clear_from(mode);
        self.live = mode;
        Ok(())
    }
}
