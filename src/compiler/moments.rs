//! `date.today()`, `datetime.now()` and `due->isPast()`: what a day or a moment
//! asks the clock. They need no right, and a test can hold the clock.
use super::*;

/// The call that a type itself has.
pub(crate) fn type_call(kind: &str) -> Option<&'static str> {
    match kind {
        "date" => Some("today"),
        "datetime" => Some("now"),
        _ => None,
    }
}

impl Compiler<'_, '_> {
    /// `datetime.now()`, where no name of the file hides the type.
    pub(super) fn moment_call(&mut self, target: &Expr, args: &[Arg]) -> Result<Option<String>> {
        let E::Property(receiver, name, false, _) = &target.kind else {
            return Ok(None);
        };
        let E::Name(kind) = &receiver.kind else {
            return Ok(None);
        };
        let Some(call) = type_call(kind) else {
            return Ok(None);
        };
        if self.bound_word(kind) || self.cx.modules[self.module].imports.contains_key(kind) {
            return Ok(None);
        }
        if name != call {
            let message = format!("{kind} has no {name}(). It has {kind}.{call}()");
            return Err(err("KS_CALL", span(target), &message));
        }
        if !args.is_empty() {
            return Err(err(
                "KS_ARGUMENT",
                self.at,
                text!("Wrong number of arguments"),
            ));
        }
        self.clock()?;
        let made = self.key(&format!("#{kind}"));
        self.emit(Op::Method(made as u32, 0));
        Ok(Some(kind.clone()))
    }

    /// `isPast` and its like on a value whose type is written, which is on the
    /// stack.
    pub(super) fn beside_now(&mut self, kind: &str, name: &str, args: &[Arg]) -> Result<bool> {
        if !matches!(receiver(kind), "date" | "datetime")
            || !matches!(name, "isPast" | "isToday" | "isFuture")
            || !args.is_empty()
        {
            return Ok(false);
        }
        self.clock()?;
        let key = self.key(&format!("#{name}"));
        self.emit(Op::Method(key as u32, 1));
        Ok(true)
    }

    fn clock(&mut self) -> Result<()> {
        if cfg!(not(feature = "host")) {
            return Err(err("KS_HOST", self.at, text!("This program has no clock")));
        }
        let key = self.key("hostClock");
        #[cfg(feature = "host")]
        self.emit(Op::Host(key));
        let _ = key;
        Ok(())
    }
}
