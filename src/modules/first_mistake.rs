//! The small command tells the first mistake of a program, and has no code for
//! the others. The developer command and the editor [list them all](mistakes.rs).

use crate::{
    Result,
    syntax::{Child, Stmt},
};
use serde_json::Value;
use std::{convert::Infallible, marker::PhantomData, path::Path};

/// Neither of these exists, so what is done with one is not in the command.
pub(crate) struct Mistakes(Infallible);
pub(super) struct Mask<'s>(Infallible, PhantomData<&'s ()>);

pub(crate) fn program(first: Value, _: &Path, _: bool) -> Value {
    first
}

#[inline(always)]
pub(crate) fn of<T>(result: Result<T>, _: &Path, _: bool) -> Result<T> {
    result
}

impl Mistakes {
    pub(super) fn broken(&mut self, _: &Path, _: &str, _: bool) -> Value {
        match self.0 {}
    }

    pub(super) fn apply(&mut self, _: &Path, _: &str, _: &mut Vec<Stmt>) {
        match self.0 {}
    }
}

impl Mask<'_> {
    pub(super) fn stmt(&mut self, _: &mut Stmt) {
        match self.0 {}
    }

    pub(super) fn child(&mut self, _: &mut Child) -> bool {
        match self.0 {}
    }
}
