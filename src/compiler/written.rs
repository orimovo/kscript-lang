//! SQL that is written in the program. A parameter marked `written` takes only
//! a text, or a list of texts, whose every possible value stands in the source.
//! The files of the application, and of a folder it wrote, are held to that.
//! The packages of `builds_sql` write SQL of their own. What cannot be told
//! to be written is not.
use super::*;
use crate::syntax::Param;

/// The rule refuses with one code, while compiling and while running.
pub(super) const CODE: &str = "KS_SQL";
const ARGUMENT: &str = "This SQL must be written in the program. Pass what changes as params";
const SERVICE: &str = "A frame begins with its operation, such as redis.get. Call the database through kscript/sql, with SQL written in the program";

/// Whether a name outside is written, or None for one that is not there.
type Outer<'c> = &'c dyn Fn(&str) -> Option<bool>;

/// Reads expressions of the source, and the functions that they call.
struct Reading<'c, 'a> {
    cx: &'c Context<'a>,
    module: usize,
    /// The names declared so far, innermost last.
    names: Vec<(&'c str, bool)>,
    /// What is known of the names outside, for an expression of a body that
    /// is being compiled.
    outer: Option<Outer<'c>>,
}

impl<'c, 'a> Reading<'c, 'a> {
    fn known(&self, name: &str) -> Option<bool> {
        let own = self.names.iter().rev().find(|(n, _)| *n == name);
        own.map(|&(_, written)| written)
            .or_else(|| self.outer.and_then(|find| find(name)))
    }

    fn constant(&self, module: usize, name: &str) -> bool {
        self.cx.constants[module].contains_key(name)
            || self.cx.local_constants[module].contains_key(name)
    }

    /// Whether `e` can only be a text that is written, or a list of them.
    fn value(&mut self, e: &'c Expr) -> bool {
        match &e.kind {
            // A null is no SQL, and a throw gives no value at all.
            E::Str(_) | E::Int(_) | E::Float(_) | E::Bool(_) | E::Null | E::Throw(_) => true,
            E::Interpolate(parts) | E::List(parts) => parts.iter().all(|part| self.value(part)),
            E::Binary(left, op, right) if op == "+" || op == "??" => {
                self.value(left) && self.value(right)
            }
            E::Ternary(_, yes, no) => self.value(yes) && self.value(no),
            E::Match(_, arms, any) => {
                arms.iter().all(|(_, value)| self.value(value))
                    && any.as_ref().is_none_or(|(_, value)| self.value(value))
            }
            // An arm that leaves gives the match nothing. What its statements
            // return is refused by `statement`.
            E::Block(stmts) => match stmts.last().map(|s| &s.kind) {
                Some(S::Expr(last)) => self.value(last),
                _ => super::nullability::exits(stmts),
            },
            E::Catch(input, _, fallback) => self.value(input) && self.value(fallback),
            E::Name(name) => self
                .known(name)
                .unwrap_or_else(|| self.constant(self.module, name)),
            E::Property(base, name, false, _) => match &base.kind {
                E::Name(alias) if self.known(alias).is_none() => self.cx.modules[self.module]
                    .imports
                    .get(alias)
                    .is_some_and(|&owner| self.cx.constants[owner].contains_key(name.as_str())),
                _ => false,
            },
            E::Call(callee, _) => self.call(callee),
            _ => false,
        }
    }

    /// A function of the source, by name, whose every result is written.
    fn call(&mut self, callee: &Expr) -> bool {
        let (owner, name) = match &callee.kind {
            E::Name(name) if self.known(name).is_none() => (self.module, name),
            E::Property(base, name, false, _) => match &base.kind {
                E::Name(alias) if self.known(alias).is_none() => {
                    match self.cx.modules[self.module].imports.get(alias) {
                        Some(&owner) => (owner, name),
                        None => return false,
                    }
                }
                _ => return false,
            },
            _ => return false,
        };
        let Some(&id) = self.cx.names[owner].get(name.as_str()) else {
            return false;
        };
        if let Some(&written) = self.cx.written.borrow().get(&id) {
            return written;
        }
        // A function that reaches itself cannot be told.
        self.cx.written.borrow_mut().insert(id, false);
        let function: &'a Function = self.cx.functions[id - 1].1;
        let mut inside = Reading {
            cx: self.cx,
            module: owner,
            names: function
                .params
                .iter()
                .map(|p| (p.name.as_str(), false))
                .collect(),
            outer: None,
        };
        let written = inside.body(&function.body);
        self.cx.written.borrow_mut().insert(id, written);
        written
    }

    /// Whether every `return` under these statements gives a written value. A
    /// statement that this does not know gives no.
    fn body(&mut self, stmts: &'c [Stmt]) -> bool {
        let mark = self.names.len();
        let all = stmts.iter().all(|stmt| self.statement(stmt));
        self.names.truncate(mark);
        all
    }

    /// `x catch => return value` leaves the function too.
    fn leaves(&mut self, e: &'c Expr) -> bool {
        match &e.kind {
            E::Catch(input, _, fallback) => {
                let out = match &fallback.kind {
                    E::Unary(op, value) if op == "return" => self.value(value),
                    _ => true,
                };
                out && self.leaves(input)
            }
            _ => true,
        }
    }

    fn statement(&mut self, stmt: &'c Stmt) -> bool {
        // What an arm of a `match` returns is not read, so it is not written.
        let arms = crate::naming::arm_blocks(stmt);
        if arms.into_iter().any(super::updates::gives_value) {
            return false;
        }
        match &stmt.kind {
            S::Return(value) => value.as_ref().is_none_or(|value| self.value(value)),
            S::Bind {
                mode, name, value, ..
            } => {
                let leaves = self.leaves(value);
                let written = mode != "var" && self.value(value);
                self.names.push((name, written));
                leaves
            }
            S::Assign { value, .. } => self.leaves(value),
            S::Echo(_) | S::Expr(_) | S::Break | S::Continue => true,
            S::If(branches, other) => {
                branches.iter().all(|(_, body)| self.body(body)) && self.body(other)
            }
            S::While(_, body) => self.body(body),
            S::For(each) => {
                let mark = self.names.len();
                self.names.push((&each.name, false));
                if let Some(value) = &each.value {
                    self.names.push((value, false));
                }
                let all = self.body(&each.body);
                self.names.truncate(mark);
                all
            }
            _ => false,
        }
    }
}

impl Compiler<'_, '_> {
    /// Whether `e`, in the body that is being compiled, can only be written.
    pub(super) fn is_written(&self, e: &Expr) -> bool {
        let find = |name: &str| {
            let found = self.scopes.iter().rev().find_map(|scope| scope.get(name));
            found.map(|binding| binding.written)
        };
        let mut reading = Reading {
            cx: self.cx,
            module: self.module,
            names: vec![],
            outer: Some(&find),
        };
        reading.value(e)
    }

    /// Whether the file that is being compiled may only give written SQL.
    pub(super) fn holds_sql(&self) -> bool {
        !self.cx.modules[self.module].builds_sql
    }

    /// The argument of a parameter marked `written`.
    pub(super) fn written_argument(&self, e: &Expr) -> Result<()> {
        if self.holds_sql() && !self.is_written(e) {
            return Err(err(CODE, span(e), ARGUMENT));
        }
        Ok(())
    }

    /// Whether `param` of a function of `owner` is the frame of a call to
    /// kscript/service, from a file that may not send SQL of its own.
    pub(super) fn guards_frame(&self, owner: usize, param: &Param) -> bool {
        param.name == "fields"
            && self.holds_sql()
            && self.cx.modules[owner].package() == Some("kscript/service")
    }

    /// Refuses a frame that the source shows to fail `sql_free`, and checks one
    /// that only the run can tell. The frame is on the stack.
    pub(super) fn guard_frame(&mut self, e: &Expr) -> Result<()> {
        let text = |at: usize| match &e.kind {
            E::List(items) => match &items.get(at)?.kind {
                E::Str(text) => Some(text.as_str()),
                _ => None,
            },
            _ => None,
        };
        let third = text(2);
        match text(0) {
            // A route says what it asks for in its third field.
            Some(first) if third.is_some() || !first.ends_with(".on") => {
                match crate::values::sql_free(Some(first), third) {
                    true => Ok(()),
                    false => Err(err(CODE, span(e), SERVICE)),
                }
            }
            _ => {
                let pc = self.emit(Op::NotSql);
                self.spans[pc] = span(e);
                Ok(())
            }
        }
    }

    /// A function of kscript/service as a value could be called with any
    /// frame, and one with a `written` parameter with any text.
    pub(super) fn value_keeps_the_rule(&self, owner: usize, id: usize) -> bool {
        let f = self.cx.functions[id - 1].1;
        !self.holds_sql()
            || !f
                .params
                .iter()
                .any(|p| p.written || self.guards_frame(owner, p))
    }
}
