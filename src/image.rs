use crate::{
    image_codec::{LIMIT, instructions},
    vm::{Op, Program},
};

// A single frame with only literal/echo pairs never holds more than one
// operand. Count every instruction including Halt before omitting dispatch.
fn scalar_output(p: &Program) -> bool {
    use Op::*;
    let [body] = p.bodies.as_slice() else {
        return false;
    };
    let [ops @ .., Halt] = body.ops.as_slice() else {
        return false;
    };
    body.slots == 0
        && body.ops.len() <= crate::runtime::STEPS
        && ops.chunks(2).all(|pair| {
            matches!(
                pair,
                [
                    Int(_) | Float(_) | Bool(_) | Null | String(_) | Handle(_),
                    Echo
                ]
            )
        })
}

pub enum Kind {
    Scalar,
    Pure,
    Copy,
    #[cfg(feature = "host")]
    Host,
}
pub struct Image {
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

struct Encoder(Vec<u8>);
impl Encoder {
    fn usize(&mut self, n: usize) -> Option<()> {
        self.0
            .extend_from_slice(&u32::try_from(n).ok()?.to_le_bytes());
        Some(())
    }
    fn i64(&mut self, n: i64) -> Option<()> {
        self.0.extend_from_slice(&n.to_le_bytes());
        Some(())
    }
    fn f64(&mut self, n: f64) -> Option<()> {
        self.0.extend_from_slice(&n.to_le_bytes());
        Some(())
    }
    fn bool(&mut self, b: bool) -> Option<()> {
        self.0.push(b.into());
        Some(())
    }
    fn text(&mut self, s: &str) -> Option<()> {
        self.usize(s.len())?;
        self.0.extend_from_slice(s.as_bytes());
        (self.0.len() <= LIMIT).then_some(())
    }
    fn program(mut self, program: &Program) -> Option<Vec<u8>> {
        macro_rules! write_ops {
            ($($tag:literal $op:ident $(($($arg:ident:$kind:ident),+))?),*) => {
                fn put(e:&mut Encoder, op:Op) -> Option<()> {
                    match op {
                        $(Op::$op $(($($arg),+))? => {
                            e.0.push($tag);
                            $($(e.$kind($arg)?;)+)?
                        })*
                        #[cfg(feature="host")]
                        Op::Host(k) => {e.0.push(40);e.usize(k)?;},
                        // Only `run` arms a program, and it writes no image.
                        #[cfg(feature="parallel-exec")]
                        Op::Fork(_) => return None,
                    }
                    (e.0.len() <= LIMIT).then_some(())
                }
            }
        }
        instructions!(write_ops);
        self.usize(program.bodies.len())?;
        for body in &program.bodies {
            self.usize(body.slots)?;
            self.usize(body.ops.len())?;
            for &op in &body.ops {
                put(&mut self, op)?;
            }
        }
        self.usize(program.strings.len())?;
        for s in &program.strings {
            self.text(s)?;
        }
        self.usize(program.slots.len())?;
        for layout in &program.slots {
            self.usize(layout.len())?;
            for &i in layout {
                self.usize(i)?;
            }
        }
        self.usize(program.rules.len())?;
        for rule in &program.rules {
            self.text(rule.base)?;
            for bound in [rule.min, rule.max] {
                self.bool(bound.is_some())?;
                if let Some(n) = bound {
                    self.i64(n)?;
                }
            }
            self.bool(rule.one_of)?;
            self.usize(rule.fold as usize)?;
            self.bool(rule.pattern.is_some())?;
            if let Some(pat) = &rule.pattern {
                self.text(&pat.0)?;
            }
            self.usize(rule.numbers.len())?;
            for &n in &rule.numbers {
                self.i64(n)?;
            }
            for group in [&rule.text, &rule.variants] {
                self.usize(group.len())?;
                for s in group {
                    self.text(s)?;
                }
            }
            self.usize(rule.fields.len())?;
            for (key, value) in &rule.fields {
                self.text(key)?;
                self.text(value)?;
            }
            self.usize(rule.optional.len())?;
            for key in &rule.optional {
                self.text(key)?;
            }
            self.text(&rule.name)?;
            self.bool(rule.hidden)?;
            self.usize(rule.checks.len())?;
            for term in &rule.checks {
                self.text(term)?;
            }
        }
        // Read back only by the host runtime, which alone can raise a cap.
        #[cfg(feature = "host")]
        if hosted(program) {
            for cap in program.caps.unwrap_or_default() {
                self.usize(cap)?;
            }
        }
        (self.0.len() <= LIMIT).then_some(self.0)
    }
}

// Raised caps need a deadline, which only the host runtime takes.
#[cfg(feature = "host")]
fn hosted(program: &Program) -> bool {
    program.caps.is_some()
        || program
            .bodies
            .iter()
            .flat_map(|b| &b.ops)
            .any(|op| matches!(op, Op::Host(_)))
}

pub fn emit(program: &Program) -> crate::Result<Image> {
    let scalar = scalar_output(program);
    #[cfg(feature = "host")]
    let scalar = scalar && program.caps.is_none();
    let mut encoder = Encoder(Vec::new());
    let bytes = if scalar {
        // Keep literal-only executables independent of the VM decoder. Use
        // the same scalar representation as other programs, without indices.
        for pair in program.bodies[0].ops.chunks_exact(2) {
            use Op::*;
            match pair[0] {
                Int(n) => {
                    encoder.0.push(0);
                    encoder.i64(n);
                }
                Float(n) => {
                    encoder.0.push(1);
                    encoder.f64(n);
                }
                Bool(b) => {
                    encoder.0.push(2);
                    encoder.bool(b);
                }
                Null => encoder.0.push(3),
                String(k) | Handle(k) => {
                    encoder
                        .0
                        .push(if matches!(pair[0], String(_)) { 4 } else { 5 });
                    if encoder.text(&program.strings[k]).is_none() {
                        break;
                    }
                }
                _ => unreachable!(),
            }
        }
        if encoder.0.len() <= crate::image_codec::INLINE {
            return Ok(Image {
                kind: Kind::Scalar,
                bytes: encoder.0,
            });
        }
        Encoder(Vec::new()).program(program)
    } else {
        encoder.program(program)
    };
    let bytes =
        bytes.ok_or_else(|| crate::diagnostic("KS_NATIVE_LIMIT", "Generated program too large"))?;
    let kind = Kind::Pure;
    #[cfg(feature = "host")]
    let kind = if hosted(program) { Kind::Host } else { kind };
    Ok(Image { kind, bytes })
}
