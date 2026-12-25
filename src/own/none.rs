//! `own.rs` for a program that calls no library's own program.
use crate::{problems::Listed, refinement::Rule, runtime::Place, system::Checked, values::Val};
use std::{path::Path, time::Instant};

pub const HERE: bool = false;

#[derive(Default)]
pub struct Own;

impl Own {
    pub fn grant(&mut self, _: &str) -> Checked<bool> {
        Ok(false)
    }
    pub fn within(&self, _: &Path) -> bool {
        false
    }
    pub fn gone(&mut self) -> bool {
        false
    }
    pub fn call(&mut self, _: &str, _: &Val, _: bool, _: Option<Instant>) -> Checked<Val> {
        Err("KS_GRANT")
    }
}

pub struct Level;

pub fn enter() -> Checked<Level> {
    Err("KS_GRANT")
}
pub fn worked(value: Val) -> Val {
    value
}
pub fn fatal(_: &str) -> bool {
    true
}
pub fn failed(_: &str, _: Option<String>, _: &[Place], _: Listed, _: &[Rule]) -> Val {
    Val::Null
}
