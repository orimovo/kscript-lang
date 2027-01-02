//! The operations that surely run when their function or file does. `check`
//! refuses one of those that fails every time, and says nothing of any other.
//! Only what is listed here is followed, so what it does not know is not told.
use crate::maps::HashMap;
use crate::syntax::{E, Expr, S, Stmt};

/// An operation by its span, with the failures that a `catch` around it takes:
/// a flag for each that a constant operation can have. A `catch` can name
/// thousands, and a list of them for each operation would fill the memory.
/// It has the types of another map of the compiler, so that it adds no code of
/// its own to the command.
pub(super) type Sure = HashMap<(usize, usize), usize>;

/// Where the operation `e` of a file stands in the map.
pub(super) fn place(module: usize, e: &Expr) -> (usize, usize) {
    (e.start << 16 | module, e.end)
}

const NAMED: [&str; 3] = ["Math", "Index", "Key"];

/// The flag of a failure that a `catch` takes by `name`.
pub(super) fn flag(name: &str) -> u8 {
    NAMED
        .iter()
        .position(|named| *named == name)
        .map_or(0, |at| 1 << at)
}

struct Walk<'a> {
    module: usize,
    held: u8,
    found: &'a mut Sure,
}

pub(super) fn operations(module: usize, stmts: &[Stmt], found: &mut Sure) {
    let mut walk = Walk {
        module,
        held: 0,
        found,
    };
    walk.block(stmts);
}

/// Whether the code after `stmt` may be left out: something in it returns,
/// throws or leaves a loop.
fn may_leave(stmt: &Stmt) -> bool {
    use crate::naming::{Item, visit};
    if matches!(stmt.kind, S::Fn(_) | S::Lambda(..) | S::Type(_)) {
        return false;
    }
    let mut leaves = false;
    visit(std::slice::from_ref(stmt), &mut |item| match item {
        Item::Stmt(s) => {
            let out = matches!(s.kind, S::Return(_) | S::Break | S::Continue | S::Guard(..));
            leaves |= out;
        }
        Item::Expr(e) => leaves |= matches!(e.kind, E::Throw(_)),
        Item::Function(_) => {}
    });
    leaves
}

impl Walk<'_> {
    fn block(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.statement(stmt);
            if may_leave(stmt) {
                break;
            }
        }
    }

    fn statement(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            S::Echo(e) | S::Expr(e) | S::Return(Some(e)) => self.expr(e),
            S::Bind { value, .. } | S::Constant { value, .. } => self.expr(value),
            S::Assign { path, value, .. } => {
                for key in path {
                    self.expr(key);
                }
                self.expr(value);
            }
            // The first test of a chain is always made.
            S::If(branches, _) => {
                if let Some((test, _)) = branches.first() {
                    self.expr(test);
                }
            }
            S::While(test, _) => self.expr(test),
            S::For(each) => {
                self.expr(&each.items);
                if let Some(step) = &each.step {
                    self.expr(step);
                }
            }
            S::Try(_, _, cleanup) => self.block(cleanup),
            // A declared function runs on its own.
            S::Fn(f) => self.function(&f.body),
            S::Lambda(_, f) => self.function(&f.body),
            _ => {}
        }
    }

    fn function(&mut self, body: &[Stmt]) {
        let held = std::mem::take(&mut self.held);
        self.block(body);
        self.held = held;
    }

    fn note(&mut self, e: &Expr) {
        self.found.insert(place(self.module, e), self.held.into());
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Binary(a, op, b) => {
                self.note(e);
                self.expr(a);
                if !matches!(op.as_str(), "and" | "&&" | "or" | "||" | "??") {
                    self.expr(b);
                }
            }
            E::Index(of, key) => {
                self.note(e);
                self.expr(of);
                self.expr(key);
            }
            E::Unary(_, x) | E::Property(x, ..) | E::Safe(x, _) | E::Await(x) => self.expr(x),
            E::Throw(Some(x)) => self.expr(x),
            E::Ternary(test, ..) => self.expr(test),
            E::Match(subject, ..) => self.expr(subject),
            E::Catch(tried, kind, _) => {
                let before = self.held;
                for name in kind.iter().flat_map(|kind| kind.split('|')) {
                    self.held |= flag(name.trim());
                }
                self.expr(tried);
                self.held = before;
            }
            E::List(items) | E::Interpolate(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            E::Map(fields, _) => {
                for (_, value) in fields {
                    self.expr(value);
                }
            }
            E::Method(target, _, args, _) | E::Call(target, args) => {
                self.expr(target);
                for arg in args {
                    self.expr(&arg.value);
                }
            }
            E::Block(stmts) => self.block(stmts),
            _ => {}
        }
    }
}
