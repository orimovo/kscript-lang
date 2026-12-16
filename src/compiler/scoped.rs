//! Scoped calls are a compile-time protocol. The VM sees direct calls,
//! lexical slots and branches, with no handler objects or lookup tables.
use super::*;
use crate::syntax::Child;

pub(crate) fn scope_child(block: &Function, child: &Function) -> bool {
    block.export
        && child.export
        && !matches!(
            child.name.as_str(),
            "block" | "matches" | "finish" | "handle"
        )
        && child.result == block.result
        && child.params.first().is_some_and(|p| {
            p.name == "self"
                && Some(&p.ty) == block.result.as_ref()
                && !p.optional
                && p.group.is_none()
                && p.default.is_none()
        })
}

// A return inside a handler must leave only that handler. The lexical
// environment stays in the enclosing frame, even for nested scoped calls.
pub(super) struct Handler {
    result: String,
    first_local: usize,
    exits: Vec<usize>,
}

impl Compiler<'_, '_> {
    fn scoped_export(&self, owner: usize, name: &str, at: Span) -> Result<usize> {
        let id = *self.cx.names[owner]
            .get(name)
            .ok_or_else(|| err("KS_CALL", at, &format!("Missing block export {name}")))?;
        self.check_access(owner, id, at)?;
        Ok(id)
    }

    pub(super) fn scoped_call(
        &mut self,
        alias: &Expr,
        args: &[Arg],
        children: &[Child],
    ) -> Result<String> {
        let E::Name(name) = &alias.kind else {
            unreachable!()
        };
        let owner = *self.cx.modules[self.module]
            .imports
            .get(name)
            .ok_or_else(|| err("KS_IMPORT", span(alias), "Import a block library directly"))?;
        let init = self.scoped_export(owner, "block", span(alias))?;
        let block = self.cx.functions[init - 1].1;
        let state = self.bind_call(owner, init, args, None)?;
        if !rule_id(&state).is_some_and(|id| {
            let decl = self.cx.declarations[id];
            decl.export && decl.base == "interface" && !state.ends_with('?')
        }) {
            return Err(err(
                "KS_SIGNATURE",
                span(alias),
                "A scoped block must return an exported interface",
            ));
        }
        let mut handlers = None;
        let mut exits = vec![];
        let at = self.at;
        for child in children {
            self.at = (child.start, child.end);
            let member = (child.start, child.start + child.name.len());
            let id = self.scoped_export(owner, &child.name, member)?;
            if !super::scope_child(block, self.cx.functions[id - 1].1) {
                return Err(err(
                    "KS_SIGNATURE",
                    member,
                    "A block member must take self and return the block type",
                ));
            }
            // Keep the state on the stack across chained configuration calls.
            self.bind_call(owner, id, &child.args, Some((&state, alias)))?;
            let Some(body) = child.body.as_deref() else {
                if self.cx.names[owner]
                    .get("matches")
                    .is_some_and(|id| self.cx.functions[id - 1].1.export)
                {
                    return Err(err(
                        "KS_SIGNATURE",
                        member,
                        "This block requires a handler body",
                    ));
                }
                continue;
            };
            if handlers.is_none() {
                let test = self.scoped_export(owner, "matches", member)?;
                let hit = self.scoped_export(owner, "handle", member)?;
                let miss = self.scoped_export(owner, "finish", member)?;
                let hook = |id: usize, count| {
                    let f = self.cx.functions[id - 1].1;
                    f.params.len() == count
                        && f.params[0].name == "self"
                        && Some(&f.params[0].ty) == block.result.as_ref()
                        && f.params
                            .iter()
                            .all(|p| !p.optional && p.group.is_none() && p.default.is_none())
                        && f.result.is_some()
                };
                let f = self.cx.functions[hit - 1].1;
                if !hook(test, 1)
                    || !hook(hit, 2)
                    || !hook(miss, 1)
                    || self.cx.functions[test - 1].1.result.as_deref() != Some("bool")
                    || f.result != self.cx.functions[miss - 1].1.result
                {
                    return Err(err(
                        "KS_SIGNATURE",
                        member,
                        "Expected matches(self): bool, handle(self, value) and finish(self) with matching results",
                    ));
                }
                handlers = Some((
                    test,
                    hit,
                    miss,
                    self.slot()?,
                    self.layout(vec![0]),
                    self.layout(vec![0, 1]),
                ));
            }
            let (test, hit, _, slot, one, two) = handlers.unwrap();
            self.emit(Op::Store(slot));
            self.emit(Op::Load(slot));
            self.emit(Op::Call(test, one));
            let next = self.emit(Op::BranchFalse(0));
            self.emit(Op::Load(slot));
            let value = self
                .cx
                .resolve(owner, &self.cx.functions[hit - 1].1.params[1].ty);
            self.handler_body(body, value)?;
            self.at = member;
            self.emit(Op::Call(hit, two));
            exits.push(self.emit(Op::Jump(0)));
            self.patch(next);
            self.emit(Op::Load(slot));
        }
        self.at = at;
        if let Some((_, _, miss, slot, one, _)) = handlers {
            self.emit(Op::Call(miss, one));
            for i in exits {
                self.patch(i)
            }
            self.clear_from(slot);
            self.live = slot;
            return Ok(self.cx.resolve(
                owner,
                self.cx.functions[miss - 1].1.result.as_deref().unwrap(),
            ));
        }
        Ok(state)
    }

    fn handler_body(&mut self, stmts: &[Stmt], result: String) -> Result<()> {
        if !returns(stmts) {
            return Err(err(
                "KS_RETURN",
                self.at,
                "A block handler must return a value on every path",
            ));
        }
        let outer = self.handler.replace(Box::new(Handler {
            result,
            first_local: self.live,
            exits: vec![],
        }));
        let loops = std::mem::take(&mut self.loops);
        self.block(stmts)?;
        self.loops = loops;
        let handler = std::mem::replace(&mut self.handler, outer).unwrap();
        for i in handler.exits {
            self.patch(i)
        }
        Ok(())
    }

    pub(super) fn handler_return(&mut self, value: Option<&Expr>) -> Result<()> {
        let value = value.ok_or_else(|| err("KS_RETURN", self.at, "Expected a handler result"))?;
        let expected = self.handler.as_ref().unwrap().result.clone();
        let actual = self.expr_for(value, &expected)?;
        self.cast(&actual, &expected, Some(value))?;
        self.clear_from(self.handler.as_ref().unwrap().first_local);
        let i = self.emit(Op::Jump(0));
        self.handler.as_mut().unwrap().exits.push(i);
        Ok(())
    }
}
