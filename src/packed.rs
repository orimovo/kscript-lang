//! Copies of plain values for another thread. Each heap stays on its own.
use crate::{gc::Shared, values::Val};
use std::rc::Rc;

const MAX_DEPTH: usize = 32;

/// A value on its way between two threads' heaps. Whoever packs sets the bounds.
pub enum Packed {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Duration(i64),
    Str(String),
    Handle(String),
    Email(String),
    Uuid(String),
    Path(String),
    Money(String, i64),
    Bytes(Vec<u8>),
    List(Vec<Packed>),
    Map(Vec<(String, Packed)>, (u32, u32), Option<String>),
    Hidden(Box<Packed>),
}

pub struct Room {
    nodes: usize,
    bytes: usize,
    all: (usize, usize),
}

impl Room {
    pub fn new(nodes: usize, bytes: usize) -> Self {
        Room {
            nodes,
            bytes,
            all: (nodes, bytes),
        }
    }

    /// About what the copies take.
    #[allow(dead_code)] // Only a block's reads need it.
    pub fn used(&self) -> usize {
        (self.all.0 - self.nodes) * size_of::<Packed>() + self.all.1 - self.bytes
    }

    fn text(&mut self, text: &str) -> Option<String> {
        self.bytes = self.bytes.checked_sub(text.len())?;
        Some(text.to_owned())
    }

    /// `None` past a bound. Functions, attached methods and domain values stay
    /// on their thread.
    pub fn pack(&mut self, value: &Val, depth: usize) -> Option<Packed> {
        self.nodes = self.nodes.checked_sub(1)?;
        if depth > MAX_DEPTH {
            return None;
        }
        Some(match value {
            Val::Null => Packed::Null,
            Val::Bool(v) => Packed::Bool(*v),
            Val::Int(v) => Packed::Int(*v),
            Val::Float(v) => Packed::Float(*v),
            Val::Duration(v) => Packed::Duration(*v),
            Val::Str(v) => Packed::Str(self.text(v)?),
            Val::Handle(v) => Packed::Handle(self.text(v)?),
            Val::Email(v) => Packed::Email(self.text(v)?),
            Val::Uuid(v) => Packed::Uuid(self.text(v)?),
            Val::Path(v) => Packed::Path(self.text(v)?),
            Val::Money(code, units) => Packed::Money(self.text(code)?, *units),
            Val::Bytes(v) => {
                self.bytes = self.bytes.checked_sub(v.len())?;
                Packed::Bytes(v.to_vec())
            }
            Val::List(items) => Packed::List(
                items
                    .iter()
                    .map(|item| self.pack(item, depth + 1))
                    .collect::<Option<_>>()?,
            ),
            Val::Map(items) if items.metadata.is_empty() => Packed::Map(
                items
                    .iter()
                    .map(|(key, item)| Some((self.text(key)?, self.pack(item, depth + 1)?)))
                    .collect::<Option<_>>()?,
                (items.mark(), items.shape()),
                match items.written() {
                    Some(written) => Some(self.text(written)?),
                    None => None,
                },
            ),
            Val::Hidden(inner) => Packed::Hidden(Box::new(self.pack(inner, depth + 1)?)),
            Val::Map(_) | Val::Native(_) | Val::Function(_) => return None,
        })
    }
}

pub fn unpack(value: &Packed) -> Val {
    let text = |v: &String| v.as_str().into();
    match value {
        Packed::Null => Val::Null,
        Packed::Bool(v) => Val::Bool(*v),
        Packed::Int(v) => Val::Int(*v),
        Packed::Float(v) => Val::Float(*v),
        Packed::Duration(v) => Val::Duration(*v),
        Packed::Str(v) => Val::Str(text(v)),
        Packed::Handle(v) => Val::Handle(text(v)),
        Packed::Email(v) => Val::Email(text(v)),
        Packed::Uuid(v) => Val::Uuid(text(v)),
        Packed::Path(v) => Val::Path(text(v)),
        Packed::Money(code, units) => Val::Money(text(code), *units),
        Packed::Bytes(v) => Val::Bytes(v.as_slice().into()),
        Packed::List(items) => Val::List(Shared::new(items.iter().map(unpack).collect())),
        Packed::Map(items, (mark, shape), written) => {
            let map: std::collections::BTreeMap<_, _> =
                items.iter().map(|(k, v)| (k.clone(), unpack(v))).collect();
            let written = written.as_deref().map(Into::into);
            let map = Shared::new(map).with_mark(*mark).with_shape(*shape);
            Val::Map(map.with_written(written))
        }
        Packed::Hidden(inner) => Val::Hidden(Rc::new(unpack(inner))),
    }
}
