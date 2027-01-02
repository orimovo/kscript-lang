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
    /// With `own.rs`.
    #[cfg(feature = "host")]
    Own,
}
pub struct Image {
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

/// Words, and apart from them all text in one piece.
#[derive(Default)]
struct Encoder {
    words: Vec<u8>,
    text: String,
}
impl Encoder {
    fn word(&mut self, n: u32) -> Option<()> {
        self.words.extend_from_slice(&n.to_le_bytes());
        (self.words.len() + self.text.len() < LIMIT).then_some(())
    }
    fn usize(&mut self, n: impl TryInto<u32>) -> Option<()> {
        self.word(n.try_into().ok()?)
    }
    /// In the instruction just written, above its number.
    fn at(&mut self, n: impl TryInto<u32>) -> Option<()> {
        let index: u32 = n.try_into().ok().filter(|n| n >> 24 == 0)?;
        let start = self.words.len() - 3;
        self.words[start..].copy_from_slice(&index.to_le_bytes()[..3]);
        Some(())
    }
    fn i64(&mut self, n: i64) -> Option<()> {
        self.words.extend_from_slice(&n.to_le_bytes());
        Some(())
    }
    fn f64(&mut self, n: f64) -> Option<()> {
        self.words.extend_from_slice(&n.to_le_bytes());
        Some(())
    }
    fn bool(&mut self, b: bool) -> Option<()> {
        self.word(b.into())
    }
    fn text(&mut self, s: &str) -> Option<()> {
        self.text.push_str(s);
        self.usize(s.len())
    }
    fn program(mut self, program: &Program) -> Option<Vec<u8>> {
        macro_rules! write_ops {
            ($($tag:literal $op:ident $(($($arg:ident:$kind:ident),+))?),*) => {
                fn put(e:&mut Encoder, op:Op) -> Option<()> {
                    match op {
                        $(Op::$op $(($($arg),+))? => {
                            e.word($tag)?;
                            $($(e.$kind($arg)?;)+)?
                        })*
                        #[cfg(feature="host")]
                        Op::Host(k) => {e.word(40)?;e.at(k)?;},
                        // Only `run` arms a program, and it writes no image.
                        #[cfg(feature="parallel-exec")]
                        Op::Fork(_) => return None,
                        // A built program tells its code and place only.
                        Op::Compare(k) => return put(e, Op::Binary(k)),
                    }
                    Some(())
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
        self.usize(program.slots.iter().map(Vec::len).sum::<usize>())?;
        for layout in &program.slots {
            self.usize(layout.len())?;
            for &i in layout {
                self.usize(i)?;
            }
        }
        #[cfg(feature = "host")]
        self.usize(usize::from(program.ahead.1))?;
        #[cfg(not(feature = "host"))]
        self.usize(0)?;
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
                self.text(&pat.text())?;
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
            self.usize(rule.shape as usize)?;
            self.usize(rule.checks.len())?;
            for term in &rule.checks {
                self.text(term)?;
            }
            self.usize(rule.hooks.len())?;
            for hook in &rule.hooks {
                self.bool(hook.tidy)?;
                self.text(hook.reads.as_deref().unwrap_or_default())?;
                self.usize(hook.body)?;
            }
        }
        self.text(&program.places)?;
        self.image()
    }
    fn image(self) -> Option<Vec<u8>> {
        let mut image = u32::try_from(self.text.len()).ok()?.to_le_bytes().to_vec();
        image.extend_from_slice(self.text.as_bytes());
        image.extend_from_slice(&self.words);
        (image.len() <= LIMIT).then_some(image)
    }
}

/// The program as the runtime of each system reads it, whatever is in it.
#[cfg(all(feature = "host", feature = "fast-build"))]
pub fn whole(program: &Program) -> crate::Result<Vec<u8>> {
    Encoder::default()
        .program(program)
        .ok_or_else(|| crate::diagnostic("KS_NATIVE_LIMIT", text!("Generated program too large")))
}

/// `beside` is what else goes into the slot of the program.
pub fn emit(program: &Program, beside: usize) -> crate::Result<Image> {
    let scalar = scalar_output(program);
    let mut encoder = Encoder::default();
    if scalar {
        // Keep literal-only executables independent of the VM decoder. Use
        // the same scalar representation as other programs, without indices.
        let all = program.bodies[0].ops.chunks_exact(2).try_for_each(|pair| {
            use Op::*;
            match pair[0] {
                Int(n) => encoder.word(0).and_then(|()| encoder.i64(n)),
                Float(n) => encoder.word(1).and_then(|()| encoder.f64(n)),
                Bool(b) => encoder.word(2).and_then(|()| encoder.bool(b)),
                Null => encoder.word(3),
                String(k) => encoder
                    .word(4)
                    .and_then(|()| encoder.text(&program.strings[k])),
                Handle(k) => encoder
                    .word(5)
                    .and_then(|()| encoder.text(&program.strings[k])),
                _ => unreachable!(),
            }
        });
        if let Some(bytes) = all.and_then(|()| encoder.image())
            && bytes.len() + beside <= crate::image_codec::INLINE
        {
            return Ok(Image {
                kind: Kind::Scalar,
                bytes,
            });
        }
        encoder = Encoder::default();
    }
    let bytes = encoder.program(program).ok_or_else(|| {
        crate::diagnostic("KS_NATIVE_LIMIT", text!("Generated program too large"))
    })?;
    let kind = Kind::Pure;
    #[cfg(feature = "host")]
    let kind = if program.owns() {
        Kind::Own
    } else if program
        .bodies
        .iter()
        .flat_map(|b| &b.ops)
        .any(|op| matches!(op, Op::Host(_)))
    {
        Kind::Host
    } else {
        kind
    };
    Ok(Image { kind, bytes })
}
