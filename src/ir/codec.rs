//! Bytes to a module and back. Little-endian and fixed-width throughout. One
//! module has one encoding, the same on any machine. Floats keep their sign bit,
//! so `0.0` and `-0.0` differ here though they compare equal.
//!
//! Header: magic, major and minor (u16), host ABI (u32), required features
//! (u64), section count (u32), SHA-256 of everything but itself. A section is
//! an ID, flags and a length (u32 each), then its bytes, in ID order.
//! The digest finds damage. It says nothing about who wrote the file.
use super::*;
use sha2::{Digest, Sha256};

pub const MAGIC: &[u8; 8] = b"\x89KSIR\r\n\x1a";
pub const DIGEST: std::ops::Range<usize> = 28..60;
const REQUIRED: u32 = 1;
const STRINGS: u32 = 1;
const FUNCTIONS: u32 = 2;
const RANGES: u32 = 3;
const MAX_SECTIONS: usize = 64;

pub fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(&bytes[..DIGEST.start])
        .chain_update(&bytes[DIGEST.end..])
        .finalize()
        .into()
}

struct Writer(Vec<u8>);
impl Writer {
    fn u32(&mut self, n: u32) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }
    fn i64(&mut self, n: i64) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }
    fn f64(&mut self, n: f64) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }
    fn bool(&mut self, b: bool) {
        self.0.push(b.into());
    }
    fn ty(&mut self, ty: Ty) {
        self.0.push(ty.0);
    }
    fn list<T>(&mut self, items: &[T], put: impl Fn(&mut Self, &T)) {
        self.u32(u32::try_from(items.len()).expect("bounded by the verifier"));
        items.iter().for_each(|item| put(self, item));
    }
    fn inst(&mut self, inst: Inst) {
        macro_rules! write {
            ($($id:literal $op:ident $(($($arg:ident: $kind:ident),+))?),*) => {
                match inst {
                    $(Inst::$op $(($($arg),+))? => {
                        self.0.extend_from_slice(&u16::to_le_bytes($id));
                        $($(self.$kind($arg);)+)?
                    })*
                }
            };
        }
        operations!(write)
    }
    fn section(&mut self, id: u32, flags: u32, put: impl FnOnce(&mut Self)) {
        self.u32(id);
        self.u32(flags);
        let at = self.0.len();
        self.u32(0);
        put(self);
        let len = (self.0.len() - at - 4) as u32;
        self.0[at..at + 4].copy_from_slice(&len.to_le_bytes());
    }
}

/// Encodes a module that passes the verifier.
pub fn write(module: &Module) -> Checked<Vec<u8>> {
    verify::module(module)?;
    let mut w = Writer(MAGIC.to_vec());
    w.0.extend_from_slice(&MAJOR.to_le_bytes());
    w.0.extend_from_slice(&MINOR.to_le_bytes());
    w.u32(0);
    w.0.extend_from_slice(&0u64.to_le_bytes());
    w.u32(2 + u32::from(module.map.is_some()));
    w.0.extend_from_slice(&[0; 32]);
    w.section(STRINGS, REQUIRED, |w| {
        w.list(&module.strings, |w, s| {
            w.u32(s.len() as u32);
            w.0.extend_from_slice(s.as_bytes());
        });
    });
    w.section(FUNCTIONS, REQUIRED, |w| {
        w.list(&module.functions, |w, f| {
            w.u32(f.effects);
            w.list(&f.params, |w, &ty| w.ty(ty));
            w.ty(f.result);
            w.u32(f.slots);
            w.list(&f.blocks, |w, block| {
                block.locals.iter().for_each(|&ty| w.ty(ty));
                w.list(&block.stack, |w, &ty| w.ty(ty));
                w.list(&block.code, |w, &inst| w.inst(inst));
            });
        });
    });
    if let Some(map) = &module.map {
        w.section(RANGES, 0, |w| {
            w.list(&map.modules, |w, &len| w.u32(len));
            w.list(&map.functions, |w, f| {
                w.u32(f.module);
                w.list(&f.spans, |w, &(start, end)| {
                    w.u32(start);
                    w.u32(end);
                });
            });
        });
    }
    if w.0.len() > MAX_BYTES {
        return Err(Reject::Limit);
    }
    let digest = digest(&w.0);
    w.0[DIGEST].copy_from_slice(&digest);
    Ok(w.0)
}

struct Reader<'a> {
    bytes: &'a [u8],
    blocks: usize,
    instructions: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Reader {
            bytes,
            blocks: 0,
            instructions: 0,
        }
    }
    fn take(&mut self, len: usize) -> Checked<&'a [u8]> {
        let (head, tail) = self.bytes.split_at_checked(len).ok_or(Reject::Truncated)?;
        self.bytes = tail;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Checked<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| Reject::Truncated)
    }
    fn u16(&mut self) -> Checked<u16> {
        self.array().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Checked<u32> {
        self.array().map(u32::from_le_bytes)
    }
    fn i64(&mut self) -> Checked<i64> {
        self.array().map(i64::from_le_bytes)
    }
    fn f64(&mut self) -> Checked<f64> {
        self.array().map(f64::from_le_bytes)
    }
    fn bool(&mut self) -> Checked<bool> {
        match self.array()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(Reject::Encoding),
        }
    }
    fn ty(&mut self) -> Checked<Ty> {
        let [byte] = self.array()?;
        Some(Ty(byte)).filter(|t| t.known()).ok_or(Reject::Encoding)
    }
    /// Checks a count against its limit and the bytes left before allocating.
    fn count(&mut self, max: usize, smallest: usize) -> Checked<usize> {
        let n = self.u32()? as usize;
        if n > max {
            return Err(Reject::Limit);
        }
        if n * smallest > self.bytes.len() {
            return Err(Reject::Truncated);
        }
        Ok(n)
    }
    fn list<T>(
        &mut self,
        max: usize,
        smallest: usize,
        mut read: impl FnMut(&mut Self) -> Checked<T>,
    ) -> Checked<Vec<T>> {
        let n = self.count(max, smallest)?;
        let mut items = Vec::with_capacity(n);
        for _ in 0..n {
            items.push(read(self)?);
        }
        Ok(items)
    }
    fn inst(&mut self) -> Checked<Inst> {
        macro_rules! read {
            ($($id:literal $op:ident $(($($arg:ident: $kind:ident),+))?),*) => {
                match self.u16()? {
                    $($id => Inst::$op $(($(self.$kind()?),+))?,)*
                    other => return Err(Reject::Operation(other)),
                }
            };
        }
        Ok(operations!(read))
    }
    fn block(&mut self, slots: usize) -> Checked<Block> {
        let locals = self
            .take(slots)?
            .iter()
            .map(|&byte| Some(Ty(byte)).filter(|t| t.known()).ok_or(Reject::Encoding))
            .collect::<Checked<_>>()?;
        let stack = self.list(MAX_STACK, 1, Self::ty)?;
        let left = MAX_INSTRUCTIONS - self.instructions;
        let code = self.list(left, 2, Self::inst)?;
        self.instructions += code.len();
        Ok(Block {
            locals,
            stack,
            code,
        })
    }
    fn function(&mut self) -> Checked<Function> {
        let effects = self.u32()?;
        let params = self.list(MAX_SLOTS, 1, Self::ty)?;
        let result = self.ty()?;
        let slots = self.u32()?;
        if slots as usize > MAX_SLOTS {
            return Err(Reject::Limit);
        }
        let left = MAX_BLOCKS - self.blocks;
        let blocks = self.list(left, 8 + slots as usize, |r| r.block(slots as usize))?;
        self.blocks += blocks.len();
        Ok(Function {
            effects,
            params,
            result,
            slots,
            blocks,
        })
    }
    fn map(&mut self) -> Checked<SourceMap> {
        Ok(SourceMap {
            modules: self.list(MAX_FUNCTIONS, 4, Self::u32)?,
            functions: self.list(MAX_FUNCTIONS, 8, |r| {
                Ok(Ranges {
                    module: r.u32()?,
                    spans: r.list(MAX_INSTRUCTIONS, 8, |r| Ok((r.u32()?, r.u32()?)))?,
                })
            })?,
        })
    }
    fn end(&self) -> Checked<()> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(Reject::Encoding)
        }
    }
}

/// Decodes and verifies. Nothing from the file runs or reaches the host.
pub fn read(bytes: &[u8]) -> Checked<Module> {
    if bytes.len() > MAX_BYTES {
        return Err(Reject::Limit);
    }
    let mut r = Reader::new(bytes);
    if r.take(MAGIC.len()).ok() != Some(MAGIC) {
        return Err(Reject::Magic);
    }
    // A newer minor version may add operations and optional sections. What
    // this reader does not know is refused where it is met.
    if r.u16()? != MAJOR {
        return Err(Reject::Version);
    }
    r.u16()?;
    if r.u32()? != 0 {
        return Err(Reject::HostAbi);
    }
    if r.array::<8>()? != [0; 8] {
        return Err(Reject::Feature);
    }
    let count = r.u32()? as usize;
    if r.array::<32>()? != digest(bytes) {
        return Err(Reject::Digest);
    }
    if count > MAX_SECTIONS {
        return Err(Reject::Limit);
    }
    let (mut strings, mut functions, mut map) = (None, None, None);
    let mut last = 0;
    for _ in 0..count {
        let (id, flags, len) = (r.u32()?, r.u32()?, r.u32()? as usize);
        // Ascending IDs also exclude a second section of the same kind.
        let required = match id {
            STRINGS | FUNCTIONS => REQUIRED,
            RANGES => 0,
            _ => flags,
        };
        if id <= last || flags != required || flags > REQUIRED {
            return Err(Reject::Section);
        }
        last = id;
        let mut body = Reader::new(r.take(len)?);
        match id {
            STRINGS => {
                strings = Some(body.list(MAX_STRINGS, 4, |r| {
                    let len = r.u32()? as usize;
                    let text = std::str::from_utf8(r.take(len)?).map_err(|_| Reject::Encoding)?;
                    Ok(text.to_owned())
                })?);
            }
            FUNCTIONS => functions = Some(body.list(MAX_FUNCTIONS, 17, Reader::function)?),
            RANGES => map = Some(body.map()?),
            _ if flags == REQUIRED => return Err(Reject::Section),
            _ => continue,
        }
        body.end()?;
    }
    r.end()?;
    let module = Module {
        strings: strings.ok_or(Reject::Section)?,
        functions: functions.ok_or(Reject::Section)?,
        map,
    };
    verify::module(&module)?;
    Ok(module)
}
