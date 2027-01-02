//! `error SeatTaken(status: 409, exposed)`: what a web visitor gets when a
//! handler throws it. The rule of the error holds the status as `min` and
//! `exposed` as `one_of`, which no check of a record reads.
use super::*;

/// The statuses an error may choose. A 500 is what an unknown failure gives,
/// and a 405 needs the list of methods, which only the library has.
fn allowed(status: i64) -> bool {
    (400..600).contains(&status) && !matches!(status, 405 | 500)
}

/// How long a visitor should wait, as `kscript/routes` sends it.
const RETRY: &str = "retryAfter";

impl Context<'_> {
    pub(super) fn finish_answers(&mut self, first: usize) -> Result<()> {
        let modules = self.modules;
        for (owner, module) in modules.iter().enumerate().skip(first) {
            for (index, stmt) in module.stmts.iter().enumerate() {
                let S::Type(decl) = &stmt.kind else { continue };
                if decl.error && crate::faults::NAMES.contains(&decl.name.as_str()) {
                    let text = text!("KScript gives this name to a mistake in a value");
                    let from = module.source.get(stmt.start..).unwrap_or_default();
                    let start = stmt.start + from.find(decl.name.as_str()).unwrap_or_default();
                    let at = (start, start + decl.name.len());
                    return Err(in_declaration(module, index, err("KS_NAME", at, text)));
                }
                let Some(status) = decl.choices.first().filter(|_| decl.error) else {
                    continue;
                };
                let id = self.type_ids[owner][decl.name.as_str()];
                let status = self
                    .answer(owner, id, decl, status)
                    .map_err(|e| in_declaration(module, index, e))?;
                let rule = &mut self.program.rules[id];
                (rule.min, rule.one_of) = (Some(status), decl.one_of);
            }
        }
        // After every status that is written, whose errors may stand below.
        for (owner, module) in modules.iter().enumerate().skip(first) {
            for (index, stmt) in module.stmts.iter().enumerate() {
                let S::Type(decl) = &stmt.kind else { continue };
                if !decl.error || !decl.choices.is_empty() || decl.with.is_empty() {
                    continue;
                }
                let id = self.type_ids[owner][decl.name.as_str()];
                let (status, exposed) = self.inherited_status(id);
                if exposed {
                    self.sendable_fields(id, decl)
                        .map_err(|e| in_declaration(module, index, e))?;
                }
                let rule = &mut self.program.rules[id];
                (rule.min, rule.one_of) = (status, exposed);
            }
        }
        Ok(())
    }

    /// A child of an exposed error shows its own fields too.
    fn sendable_fields(&self, id: usize, decl: &Refinement) -> Result<()> {
        let fields = &self.program.rules[id].fields;
        for ((name, _), &at) in decl.members.iter().zip(&decl.spans).skip(OWN) {
            self.sendable(fields.get(name).map_or("", String::as_str), at)?;
        }
        Ok(())
    }

    fn answer(&self, owner: usize, id: usize, decl: &Refinement, status: &Expr) -> Result<i64> {
        let constant = self.exported_constant(owner, status).or_else(|| {
            let E::Name(name) = &status.kind else {
                return None;
            };
            *self.local_constants[owner].get(name.as_str())?
        });
        let value = match (&status.kind, constant) {
            (E::Int(n), _) => Some(*n),
            (E::Unary(..) | E::Float(_) | E::Str(_), _) => None,
            (_, Some(index)) => match self.constant_values[index].value {
                Val::Int(n) => Some(n),
                _ => None,
            },
            _ => {
                let text =
                    text!("status: is written as a number or a constant such as http.conflict");
                return Err(err("KS_CONST", span(status), text));
            }
        };
        let Some(value) = value.filter(|&n| allowed(n)) else {
            let text = text!("An error answers with a status from 400 to 599, except 405 and 500");
            return Err(err("KS_REFINEMENT", span(status), text));
        };
        let fields = &self.program.rules[id].fields;
        for ((name, _), &at) in decl.members.iter().zip(&decl.spans).skip(OWN) {
            let kind = fields.get(name).map_or("", String::as_str);
            let base = self.underlying(kind);
            if name == RETRY && !matches!(base.trim_end_matches('?'), "duration" | "int") {
                let text = text!("retryAfter is a duration or whole seconds");
                return Err(err("KS_TYPE", at, text));
            }
            if decl.one_of {
                self.sendable(kind, at)?;
            }
        }
        Ok(value)
    }
}

/// `type`, `message` and `cause`, which every error has.
const OWN: usize = 3;

impl Compiler<'_, '_> {
    /// Mark the checked failure on the stack as the declared error `ty`, whose
    /// status then travels with the value until something writes to it.
    pub(super) fn mark_answer(&mut self, ty: &str) {
        let answers = rule_id(ty).is_some_and(|id| self.cx.program.rules[id].min.is_some());
        if answers {
            let key = self.key(&format!("^{ty}"));
            self.emit(Op::Boundary(key));
        }
    }

    /// Before the library's `fail` gets the failure on the stack: say what its
    /// mark allows, whatever the failure itself claims.
    pub(super) fn say_answer(&mut self) {
        let key = self.key("^");
        self.emit(Op::Boundary(key));
    }
}
