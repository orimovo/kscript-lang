//! Runs the `check` and `tidy` functions of a type while a value is checked.
//! The compiler lets them read nothing and keep nothing.
use crate::{
    values::Val,
    vm::{Frame, Program},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// A built program leaves out what none of its types has: functions, and
/// messages of their rules.
pub const VETS: bool = true;
pub const SAYS: bool = true;

/// The steps of one call: far more than looking at one value takes.
pub const STEPS: usize = 100_000;
/// How deep the values that these functions check themselves may lie.
const DEPTH: usize = 8;

thread_local! {
    static PROGRAM: RefCell<Option<Rc<Program>>> = const { RefCell::new(None) };
    static RUNNING: Cell<usize> = const { Cell::new(0) };
}

/// Puts the program before this one back.
pub struct Within(Option<Rc<Program>>, usize);

impl Drop for Within {
    fn drop(&mut self) {
        PROGRAM.set(self.0.take());
        RUNNING.set(self.1);
    }
}

/// Values checked from here on belong to `program`.
pub fn within(program: &Program) -> Within {
    let next = program.vetted.get_or_init(|| {
        let vetted = program
            .rules
            .iter()
            .any(|rule| rule.vets().next().is_some());
        vetted.then(|| {
            Rc::new(Program {
                #[cfg(feature = "host")]
                ahead: Default::default(),
                ..program.clone()
            })
        })
    });
    Within(PROGRAM.replace(next.clone()), RUNNING.replace(0))
}

#[cfg(feature = "parallel-exec")]
pub fn running() -> bool {
    RUNNING.get() > 0
}

/// The steps a run starts with.
pub fn budget(steps: usize) -> usize {
    if RUNNING.get() > 0 { STEPS } else { steps }
}

pub fn call(id: usize, value: Val) -> Result<Val, String> {
    let program = PROGRAM.with_borrow(Clone::clone).ok_or("KS_TYPE")?;
    let depth = RUNNING.get();
    if depth >= DEPTH {
        return Err("KS_RESOURCE_LIMIT".into());
    }
    RUNNING.set(depth + 1);
    let body = program.bodies.get(id).ok_or("KS_CALL");
    let result = body.map_err(String::from).and_then(|body| {
        let mut locals = vec![Val::Null; body.slots.max(1)];
        locals[0] = value;
        program.run_vet(
            Frame {
                body: id,
                ..Frame::default()
            },
            locals,
        )
    });
    RUNNING.set(depth);
    // What fails next is another failure.
    result.inspect_err(|_| crate::runtime::handled())
}
