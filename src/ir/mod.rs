//! Portable IR prototype, plan step 11 ([plan](../../plans/plan-runtime.md),
//! section 2). Compiled for tests only: no build of the CLI can read or write
//! it, and nothing loads one from disk. Separate from the private image codec.
//!
//! A module is a closed set of typed functions over basic blocks. Each block
//! states the type of every local and operand on entry, so one linear pass
//! checks it. The first slice holds constants, locals, branches, checked
//! arithmetic, typed calls, returns, interpolation and `echo`. Lowering refuses
//! every other instruction by name.
mod codec;
mod lower;
#[cfg(test)]
mod tests;
mod verify;

pub const MAJOR: u16 = 1;
pub const MINOR: u16 = 0;

pub const MAX_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_STRINGS: usize = 65_536;
pub const MAX_FUNCTIONS: usize = 4096;
/// Across the module, so many small functions cannot multiply them.
pub const MAX_BLOCKS: usize = 65_536;
pub const MAX_INSTRUCTIONS: usize = 262_144;
pub const MAX_SLOTS: usize = 4096;
pub const MAX_STACK: usize = 1024;
/// Verifier steps. A small file must not buy a long check.
pub const MAX_WORK: usize = 8_000_000;

/// Why a module was refused. Never carries content from the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    Magic,
    Version,
    Feature,
    HostAbi,
    Digest,
    Section,
    Truncated,
    Encoding,
    Operation(u16),
    Limit,
    Type,
    Flow,
    Effect,
    SourceMap,
    /// Lowering only: the instruction or declaration has no portable form.
    Unsupported(&'static str),
}
pub type Checked<T> = Result<T, Reject>;

/// A value type as its encoded byte. `UNSET` is a local that may not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ty(pub u8);

impl Ty {
    pub const UNSET: Ty = Ty(0);
    pub const INT: Ty = Ty(1);
    pub const FLOAT: Ty = Ty(2);
    pub const BOOL: Ty = Ty(3);
    pub const TEXT: Ty = Ty(4);
    pub const NULL: Ty = Ty(5);
    const NULLABLE: u8 = 0x10;

    pub fn known(self) -> bool {
        matches!(self.0, 0..=5 | 0x11..=0x14)
    }
    pub fn nullable(self) -> Ty {
        match self {
            Ty::UNSET | Ty::NULL => self,
            Ty(n) => Ty(n | Self::NULLABLE),
        }
    }
    /// The type once a null test has passed.
    pub fn present(self) -> Ty {
        Ty(self.0 & !Self::NULLABLE)
    }
    /// Whether every value of this type is one of `wider`.
    pub fn fits(self, wider: Ty) -> bool {
        wider == Ty::UNSET
            || self != Ty::UNSET
                && (self == wider
                    || wider.0 & Self::NULLABLE != 0
                        && (self == Ty::NULL || self.nullable() == wider))
    }
    /// The narrowest type that holds both.
    pub fn join(self, other: Ty) -> Option<Ty> {
        if self == Ty::UNSET || other == Ty::UNSET {
            Some(Ty::UNSET)
        } else if self.fits(other) {
            Some(other)
        } else if other.fits(self) {
            Some(self)
        } else if self == Ty::NULL || other == Ty::NULL || self.present() == other.present() {
            Some(self.nullable().max(other.nullable()))
        } else {
            None
        }
    }
    fn max(self, other: Ty) -> Ty {
        Ty(self.0.max(other.0)).nullable()
    }
    pub fn numeric(self) -> bool {
        matches!(self, Ty::INT | Ty::FLOAT)
    }
    fn parse(name: &str) -> Option<Ty> {
        let (base, optional) = match name.strip_suffix('?') {
            Some(base) => (base, true),
            None => (name, false),
        };
        let ty = match base {
            "int" => Ty::INT,
            "float" => Ty::FLOAT,
            "bool" => Ty::BOOL,
            "string" => Ty::TEXT,
            _ => return None,
        };
        Some(if optional { ty.nullable() } else { ty })
    }
    fn name(self) -> Option<&'static str> {
        Some(match self.0 {
            1 => "int",
            2 => "float",
            3 => "bool",
            4 => "string",
            0x11 => "int?",
            0x12 => "float?",
            0x13 => "bool?",
            0x14 => "string?",
            _ => return None,
        })
    }
}

/// Numbers that once named an operation. They are never given another meaning.
pub const RETIRED: &[u16] = &[];

// One table for both directions. A number, its operands and its meaning are
// permanent within a major version. Gaps leave each group room to grow.
macro_rules! operations {
    ($visitor:ident) => {
        $visitor! {
            1 Int(n: i64), 2 Float(n: f64), 3 Bool(b: bool), 4 Null, 5 Text(k: u32),
            16 Load(i: u32), 17 Store(i: u32), 18 Clear(a: u32, b: u32),
            32 Pop, 33 Echo, 34 Join(n: u32), 35 Convert(t: ty), 36 AssertBool,
            48 Not, 49 Negate, 50 Plus,
            64 Equal, 65 NotEqual, 66 Same, 67 NotSame,
            68 Less, 69 LessEqual, 70 Greater, 71 GreaterEqual,
            72 Add, 73 Subtract, 74 Multiply, 75 Divide, 76 Remainder,
            77 AddInt, 78 SubtractInt, 79 MultiplyInt,
            96 Call(f: u32),
            // Terminators. One that can continue continues at the next block.
            128 Fall, 129 Jump(d: u32), 130 BranchFalse(d: u32),
            131 KeepTrue(d: u32), 132 KeepFalse(d: u32), 133 KeepValue(d: u32),
            134 RangeEnd(counter: u32, bound: u32, d: u32),
            135 Advance(counter: u32, bound: u32, d: u32),
            136 Return, 137 Halt
        }
    };
}
use operations;

macro_rules! operand {
    (ty) => {
        Ty
    };
    ($kind:ident) => {
        $kind
    };
}
macro_rules! declare {
    ($($id:literal $op:ident $(($($arg:ident: $kind:ident),+))?),*) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum Inst { $($op $(($(operand!($kind)),+))?),* }
        pub const OPERATIONS: &[(u16, &str)] = &[$(($id, stringify!($op))),*];
    };
}
operations!(declare);

impl Inst {
    pub fn ends_block(self) -> bool {
        use Inst::*;
        matches!(
            self,
            Fall | Jump(_)
                | BranchFalse(_)
                | KeepTrue(_)
                | KeepFalse(_)
                | KeepValue(_)
                | RangeEnd(..)
                | Advance(..)
                | Return
                | Halt
        )
    }
}

/// Effects a function or anything it calls can have. A set of bits.
pub const OUTPUT: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// One per slot of the function.
    pub locals: Vec<Ty>,
    pub stack: Vec<Ty>,
    pub code: Vec<Inst>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub effects: u32,
    pub params: Vec<Ty>,
    pub result: Ty,
    pub slots: u32,
    pub blocks: Vec<Block>,
}
/// Byte ranges into one source module, one per instruction in block order.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranges {
    pub module: u32,
    pub spans: Vec<(u32, u32)>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceMap {
    /// The byte length of each source module. Paths stay out of the file.
    pub modules: Vec<u32>,
    pub functions: Vec<Ranges>,
}
/// Function 0 is the entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Module {
    pub strings: Vec<String>,
    pub functions: Vec<Function>,
    pub map: Option<SourceMap>,
}
