// Shared by the checker, interpreter and standalone Rust output.
use crate::{domain::Domain, gc::Shared, room};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::rc::Rc;

pub const TYPES: &[&str] = &[
    "int", "float", "bool", "null", "string", "list", "map", "money", "duration", "handle",
    "email", "uuid", "filePath", "ip", "cidr", "mac", "port", "hex", "slug", "semver", "date",
    "datetime", "function", "bytes", "regex", "decimal",
];

pub const FIELDS: &[(&str, &str, &str)] = &[
    ("email", "local", "string"),
    ("email", "domain", "string"),
    ("handle", "name", "string"),
    ("uuid", "version", "int"),
    ("ip", "version", "int"),
    ("ip", "isPrivate", "bool"),
    ("ip", "isLoopback", "bool"),
    ("cidr", "network", "ip"),
    ("cidr", "last", "ip"),
    ("cidr", "prefix", "int"),
    ("cidr", "size", "any"),
    ("hex", "bytes", "int"),
    ("slug", "words", "list"),
    ("semver", "major", "int"),
    ("semver", "minor", "int"),
    ("semver", "patch", "int"),
    ("semver", "prerelease", "string"),
    ("regex", "pattern", "string"),
    ("regex", "flags", "string"),
    ("date", "year", "int"),
    ("date", "month", "int"),
    ("date", "day", "int"),
    ("datetime", "year", "int"),
    ("datetime", "month", "int"),
    ("datetime", "day", "int"),
    ("datetime", "hour", "int"),
    ("datetime", "minute", "int"),
    ("datetime", "second", "int"),
    ("datetime", "date", "date"),
    ("money", "currency", "string"),
    ("money", "amount", "float"),
    ("duration", "ms", "int"),
    ("duration", "seconds", "float"),
    ("duration", "minutes", "float"),
    ("duration", "hours", "float"),
    ("duration", "days", "float"),
    ("filePath", "name", "string"),
    ("filePath", "extension", "string"),
    ("filePath", "stem", "string"),
    ("list", "length", "int"),
    ("map", "length", "int"),
    ("string", "length", "int"),
    ("bytes", "length", "int"),
];

pub const METHODS: &[(&str, &str, usize, &str)] = &[
    ("int", "abs", 0, "int"),
    ("int", "divFloor", 1, "int"),
    ("int", "modFloor", 1, "int"),
    ("float", "abs", 0, "float"),
    ("float", "round", 0, "int"),
    ("float", "floor", 0, "int"),
    ("float", "ceil", 0, "int"),
    ("string", "trim", 0, "string"),
    ("string", "upper", 0, "string"),
    ("string", "lower", 0, "string"),
    ("string", "title", 0, "string"),
    ("string", "startsWith", 1, "bool"),
    ("string", "endsWith", 1, "bool"),
    ("string", "contains", 1, "bool"),
    ("string", "containsOnly", 1, "bool"),
    ("string", "split", 1, "string[]"),
    ("string", "replace", 2, "string"),
    ("string", "countOf", 1, "int"),
    ("string", "matches", 1, "bool"),
    ("string", "find", 1, "map?"),
    ("string", "findAll", 1, "list"),
    ("string", "toRegex", 0, "regex"),
    ("string", "toRegex", 1, "regex"),
    ("string", "escapeRegex", 0, "string"),
    ("string", "isEmpty", 0, "bool"),
    ("string", "isBlank", 0, "bool"),
    ("string", "isNumeric", 0, "bool"),
    ("string", "toBool", 0, "bool"),
    ("string", "toInt", 0, "int"),
    ("string", "toInt", 1, "any"),
    ("string", "toDate", 0, "date"),
    ("string", "toDateTime", 0, "datetime"),
    ("string", "toNumber", 0, "any"),
    ("string", "toNumber", 1, "any"),
    ("string", "startsWith", 2, "bool"),
    ("string", "endsWith", 2, "bool"),
    ("string", "contains", 2, "bool"),
    ("string", "replace", 3, "string"),
    ("string", "before", 1, "string"),
    ("string", "before", 2, "string"),
    ("string", "after", 1, "string"),
    ("string", "after", 2, "string"),
    ("string", "indexOf", 1, "int"),
    ("string", "indexOf", 2, "int"),
    ("string", "indexOf", 3, "int"),
    ("string", "repeat", 1, "string"),
    ("string", "reverse", 0, "string"),
    ("string", "first", 0, "string"),
    ("string", "last", 0, "string"),
    ("string", "slice", 1, "string"),
    ("string", "slice", 2, "string"),
    ("string", "chars", 0, "list"),
    ("string", "utf8Bytes", 0, "int[]"),
    ("string", "lines", 0, "list"),
    ("string", "blocks", 0, "list"),
    ("string", "grid", 0, "list"),
    ("string", "split", 0, "string[]"),
    ("string", "squish", 0, "string"),
    ("string", "words", 0, "list"),
    ("string", "numbers", 0, "list"),
    ("string", "wrap", 1, "string"),
    ("string", "mask", 0, "string"),
    ("string", "mask", 1, "string"),
    ("string", "mask", 2, "string"),
    ("email", "upper", 0, "string"),
    ("email", "lower", 0, "string"),
    ("email", "split", 1, "string[]"),
    ("email", "startsWith", 1, "bool"),
    ("email", "endsWith", 1, "bool"),
    ("email", "includes", 1, "bool"),
    ("handle", "upper", 0, "string"),
    ("handle", "startsWith", 1, "bool"),
    ("handle", "endsWith", 1, "bool"),
    ("handle", "includes", 1, "bool"),
    ("uuid", "upper", 0, "string"),
    ("uuid", "split", 1, "string[]"),
    ("uuid", "startsWith", 1, "bool"),
    ("uuid", "endsWith", 1, "bool"),
    ("uuid", "includes", 1, "bool"),
    ("list", "utf8Text", 0, "string?"),
    ("string", "toBytes", 0, "bytes"),
    ("string", "fromBase64", 0, "bytes?"),
    ("bytes", "toBase64", 0, "string"),
    ("bytes", "utf8Text", 0, "string?"),
    ("bytes", "slice", 1, "bytes"),
    ("bytes", "slice", 2, "bytes"),
    ("bytes", "join", 1, "bytes"),
    ("list", "contains", 1, "bool"),
    ("list", "join", 1, "string"),
    ("list", "sum", 0, "any"),
    ("list", "first", 0, "any"),
    ("list", "last", 0, "any"),
    ("list", "countOf", 1, "int"),
    ("list", "isEmpty", 0, "bool"),
    ("list", "join", 0, "string"),
    ("list", "indexOf", 1, "int"),
    ("list", "indexOf", 2, "int"),
    ("list", "reverse", 0, "list"),
    ("list", "push", 0, "list"),
    ("list", "push", 1, "list"),
    ("list", "push", 2, "list"),
    ("list", "prepend", 0, "list"),
    ("list", "prepend", 1, "list"),
    ("list", "prepend", 2, "list"),
    ("list", "insert", 2, "list"),
    // Shortens its `var`. The compiler lowers it, so no value runs it.
    ("list", "pop", 0, "any"),
    ("list", "remove", 1, "list"),
    ("list", "removeAt", 1, "list"),
    ("list", "replaceAt", 2, "list"),
    ("list", "take", 1, "list"),
    ("list", "skip", 1, "list"),
    ("list", "slice", 1, "list"),
    ("list", "slice", 2, "list"),
    ("list", "rotate", 1, "list"),
    ("list", "chunk", 1, "list"),
    ("list", "window", 1, "list"),
    ("list", "window", 2, "list"),
    ("list", "flatten", 0, "list"),
    ("list", "zip", 1, "list"),
    ("list", "split", 1, "list"),
    ("list", "pluck", 1, "list"),
    ("list", "unique", 0, "list"),
    ("list", "common", 0, "list"),
    ("list", "common", 1, "list"),
    ("list", "difference", 1, "list"),
    ("list", "intersect", 1, "list"),
    ("list", "union", 1, "list"),
    ("list", "product", 0, "any"),
    ("list", "average", 0, "float?"),
    ("list", "filter", 1, "list"),
    ("list", "count", 1, "int"),
    ("list", "map", 1, "list"),
    ("list", "sortBy", 1, "list"),
    ("list", "sortBy", 2, "list"),
    ("list", "max", 0, "any"),
    ("list", "max", 1, "any"),
    ("list", "min", 0, "any"),
    ("list", "min", 1, "any"),
    ("map", "keys", 0, "list"),
    ("map", "values", 0, "list"),
    ("map", "contains", 1, "bool"),
    ("map", "isEmpty", 0, "bool"),
    ("map", "entries", 0, "list"),
    ("map", "has", 1, "bool"),
    ("map", "get", 1, "any"),
    ("map", "get", 2, "any"),
    ("map", "set", 2, "map"),
    ("map", "remove", 1, "map"),
    ("map", "merge", 1, "map"),
    ("map", "sortKeys", 0, "map"),
    ("money[]", "total", 0, "money?"),
    ("money", "split", 1, "list"),
    ("money", "add", 1, "money"),
    ("money", "subtract", 1, "money"),
    ("duration", "add", 1, "duration"),
    ("duration", "subtract", 1, "duration"),
    ("int", "toString", 0, "string"),
    ("float", "toString", 0, "string"),
    ("bool", "toString", 0, "string"),
    ("string", "toString", 0, "string"),
    ("list", "toString", 0, "string"),
    ("map", "toString", 0, "string"),
    ("handle", "toString", 0, "string"),
    ("email", "toString", 0, "string"),
    ("uuid", "toString", 0, "string"),
    ("money", "toString", 0, "string"),
    ("duration", "toString", 0, "string"),
    ("filePath", "toString", 0, "string"),
];

/// A type, a name, how many arguments it takes, and what it gives.
pub type Method = (&'static str, &'static str, usize, &'static str);

/// A table of methods as the program carries it: all texts as one. In a program
/// that loads at any address each text of a plain table costs 40 bytes more.
/// `table!` makes one, and the plain table then takes no room.
pub struct Rows {
    pub text: &'static str,
    pub rows: &'static [Row],
}

/// Where the texts of a row start, and how long each of the three is.
#[derive(Clone, Copy)]
pub struct Row {
    at: u16,
    sizes: [u8; 3],
    count: u8,
}

impl Rows {
    pub fn get(&self, i: usize) -> Method {
        let row = self.rows[i];
        let kind = usize::from(row.at);
        let name = kind + usize::from(row.sizes[0]);
        let result = name + usize::from(row.sizes[1]);
        let end = result + usize::from(row.sizes[2]);
        let text = self.text;
        (
            &text[kind..name],
            &text[name..result],
            row.count.into(),
            &text[result..end],
        )
    }

    /// Whether row `i` is this method of `kind`. Only what is compared is cut
    /// out of the text, as a program asks at each call of a method.
    fn is_method(&self, i: usize, kind: &str, name: &str, arity: usize) -> bool {
        let row = self.rows[i];
        if usize::from(row.count) != arity || usize::from(row.sizes[1]) != name.len() {
            return false;
        }
        let at = usize::from(row.at);
        let (ty, rest) = self.text.as_bytes()[at..].split_at(usize::from(row.sizes[0]));
        rest.starts_with(name.as_bytes())
            && (ty == kind.as_bytes() || ty == b"money[]" && kind == "list")
    }

    pub fn iter(&'static self) -> impl Iterator<Item = Method> {
        (0..self.rows.len()).map(|i| self.get(i))
    }
}

pub const fn placed<const N: usize>(table: &[Method]) -> [Row; N] {
    const fn size(n: usize) -> u8 {
        assert!(n <= u8::MAX as usize);
        n as u8
    }
    let mut rows = [Row {
        at: 0,
        sizes: [0; 3],
        count: 0,
    }; N];
    let (mut i, mut at) = (0, 0);
    while i < N {
        let (kind, name, count, result) = table[i];
        assert!(at <= u16::MAX as usize);
        rows[i] = Row {
            at: at as u16,
            sizes: [size(kind.len()), size(name.len()), size(result.len())],
            count: size(count),
        };
        at += kind.len() + name.len() + result.len();
        i += 1;
    }
    rows
}

pub const fn size(table: &[Method]) -> usize {
    let (mut size, mut i) = (0, 0);
    while i < table.len() {
        size += table[i].0.len() + table[i].1.len() + table[i].3.len();
        i += 1;
    }
    size
}

pub const fn joined<const SIZE: usize>(table: &[Method]) -> [u8; SIZE] {
    let mut text = [0; SIZE];
    let (mut i, mut at) = (0, 0);
    while i < table.len() {
        let parts = [table[i].0, table[i].1, table[i].3];
        let mut part = 0;
        while part < parts.len() {
            let mut n = 0;
            while n < parts[part].len() {
                text[at] = parts[part].as_bytes()[n];
                (n, at) = (n + 1, at + 1);
            }
            part += 1;
        }
        i += 1;
    }
    text
}

macro_rules! table {
    ($show:vis $name:ident = $table:expr) => {
        $show static $name: $crate::values::Rows = {
            const ROWS: [$crate::values::Row; $table.len()] = $crate::values::placed($table);
            const TEXT: [u8; $crate::values::size($table)] = $crate::values::joined($table);
            $crate::values::Rows {
                text: match std::str::from_utf8(&TEXT) {
                    Ok(text) => text,
                    Err(_) => panic!(),
                },
                rows: &ROWS,
            }
        };
    };
}
pub(crate) use table;

table!(pub OWN = METHODS);
table!(
    READ = &{
        let mut rows = [("", "", 0, ""); FIELDS.len()];
        let mut i = 0;
        while i < rows.len() {
            rows[i] = (FIELDS[i].0, FIELDS[i].1, 0, FIELDS[i].2);
            i += 1;
        }
        rows
    }
);

/// `FIELDS` as the program carries it.
pub fn fields() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    READ.iter()
        .map(|(kind, name, _, result)| (kind, name, result))
}

// Index the signature catalogue at compile time. A collision costs another
// exact comparison, never a relaxed type or arity check.
const fn bucket(name: &str) -> usize {
    let b = name.as_bytes();
    if b.is_empty() {
        return 0;
    }
    (b[0] as usize * 31 + b.len() * 7 + b[b.len() - 1] as usize) & 127
}
const INDEX: ([u8; 128], [u8; METHODS.len()]) = {
    assert!(METHODS.len() < u8::MAX as usize);
    let mut starts = [u8::MAX; 128];
    let mut links = [u8::MAX; METHODS.len()];
    let mut i = METHODS.len();
    while i != 0 {
        i -= 1;
        let slot = bucket(METHODS[i].1);
        links[i] = starts[slot];
        starts[slot] = i as u8;
    }
    (starts, links)
};
fn accepts_method(kind: &str, name: &str, arity: usize) -> bool {
    let mut i = INDEX.0[bucket(name)];
    while i != u8::MAX {
        if OWN.is_method(i.into(), kind, name, arity) {
            return true;
        }
        i = INDEX.1[i as usize];
    }
    false
}

// Immutable UTF-8. Keep short strings in the space already required by
// a money value and share larger strings between locals, calls and lists.
const INLINE: usize = 22;
pub(crate) const JOIN_BYTES: usize = 128;

// Small variable-length copies are costly on musl. The fixed-width copies
// overlap with identical bytes. Decode UTF-8 only after copying both ends.
#[inline]
pub(crate) fn copy_fragment(dst: &mut [u8], src: &[u8]) {
    #[inline]
    fn edges<const N: usize>(dst: &mut [u8], src: &[u8]) {
        let last = src.len() - N;
        dst[..N].copy_from_slice(&src[..N]);
        dst[last..].copy_from_slice(&src[last..]);
    }
    let dst = &mut dst[..src.len()];
    match src.len() {
        0 => (),
        1 => dst[0] = src[0],
        2..=3 => edges::<2>(dst, src),
        4..=7 => edges::<4>(dst, src),
        8..=15 => edges::<8>(dst, src),
        16..=31 => edges::<16>(dst, src),
        _ => dst.copy_from_slice(src),
    }
}

// Keep at most one short join allocation per worker. A live alias prevents
// recycling, and the spare never retains text from a previous request.
thread_local! {
    static SPARE: std::cell::Cell<Option<Rc<[u8]>>> = const { std::cell::Cell::new(None) };
}

#[derive(Clone, Debug, PartialEq)]
struct Joined(Rc<[u8]>);

impl Drop for Joined {
    fn drop(&mut self) {
        if let Some(bytes) = Rc::get_mut(&mut self.0) {
            bytes.fill(0);
            let _ = SPARE.try_with(|slot| slot.set(Some(self.0.clone())));
        }
    }
}

#[derive(Clone, Debug)]
pub struct Text(Storage);

// Text equality is independent of how the immutable bytes are stored.
impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Storage {
    Inline(u8, [u8; INLINE]),
    Shared(Rc<str>),
    Static(&'static str),
    Joined(Joined),
}

// Long VM literals already have an interned allocation. Keep short values
// inline so common string operands need no reference-count traffic.
impl From<&Rc<str>> for Text {
    fn from(s: &Rc<str>) -> Self {
        if s.len() <= INLINE {
            Self::from(s.as_ref())
        } else {
            Self(Storage::Shared(s.clone()))
        }
    }
}
impl From<&str> for Text {
    fn from(s: &str) -> Self {
        if s.len() > INLINE {
            return Self(Storage::Shared(s.into()));
        }
        let mut bytes = [0; INLINE];
        copy_fragment(&mut bytes, s.as_bytes());
        Self(Storage::Inline(s.len() as u8, bytes))
    }
}

impl From<String> for Text {
    fn from(s: String) -> Self {
        Self::from(s.as_str())
    }
}

impl Text {
    pub(crate) fn joined(s: &str) -> Self {
        if s.len() <= INLINE || s.len() > JOIN_BYTES {
            return s.into();
        }
        let bytes = match SPARE.take() {
            Some(mut bytes) if bytes.len() == s.len() => {
                copy_fragment(Rc::make_mut(&mut bytes), s.as_bytes());
                bytes
            }
            _ => Rc::from(s.as_bytes()),
        };
        Self(Storage::Joined(Joined(bytes)))
    }

    #[allow(dead_code)] // Called by standalone programs for compile-time constants.
    pub fn literal(s: &'static str) -> Self {
        Self(Storage::Static(s))
    }

    // A join copies whole pieces and validates the combined UTF-8 once.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        match &self.0 {
            Storage::Inline(len, bytes) => &bytes[..*len as usize],
            Storage::Shared(s) => s.as_bytes(),
            Storage::Static(s) => s.as_bytes(),
            Storage::Joined(s) => &s.0,
        }
    }

    fn as_str(&self) -> &str {
        self
    }

    // These read the stored bytes. Through `str` a short text would have its
    // UTF-8 checked first.

    pub(crate) fn len(&self) -> usize {
        self.as_bytes().len()
    }

    /// Characters: every byte that does not continue one.
    pub(crate) fn count_chars(&self) -> usize {
        match &self.0 {
            Storage::Inline(..) => self
                .as_bytes()
                .iter()
                .filter(|&&b| b & 0xc0 != 0x80)
                .count(),
            _ => self.chars().count(),
        }
    }

    pub fn segment<'a>(text: &'a str, separator: &str, before: bool, last: bool) -> &'a str {
        let found = match separator.as_bytes() {
            [] => None,
            // A one-byte UTF-8 separator is ASCII. Use the character
            // searcher instead of preparing a substring search.
            [b] if last => text.rfind(char::from(*b)),
            [b] => text.find(char::from(*b)),
            _ if last => text.rfind(separator),
            _ => text.find(separator),
        };
        let Some(at) = found else {
            return text;
        };
        if before {
            &text[..at]
        } else {
            &text[at + separator.len()..]
        }
    }

    fn part(self, separator: &Text, before: bool, last: bool) -> Self {
        if let Storage::Static(s) = self.0 {
            return Self::literal(Self::segment(s, separator, before, last));
        }
        // Decoding an inline value validates its UTF-8 on every call. Search
        // the stored bytes instead. A match of whole UTF-8 text inside whole
        // UTF-8 text starts and ends on a character boundary, and at most
        // INLINE bytes bound the plain window search.
        if let Storage::Inline(len, bytes) = &self.0 {
            let text = &bytes[..*len as usize];
            let found = match separator.as_bytes() {
                [] => None,
                [b] if last => text.iter().rposition(|x| x == b),
                [b] => text.iter().position(|x| x == b),
                s if last => text.windows(s.len()).rposition(|w| w == s),
                s => text.windows(s.len()).position(|w| w == s),
            };
            let Some(at) = found else {
                return self;
            };
            let part = if before {
                &text[..at]
            } else {
                &text[at + separator.as_bytes().len()..]
            };
            let mut copy = [0; INLINE];
            copy_fragment(&mut copy, part);
            return Self(Storage::Inline(part.len() as u8, copy));
        }
        let part = Self::segment(&self, separator, before, last);
        if part.len() == self.as_bytes().len() {
            self
        } else {
            Self::from(part)
        }
    }
}

impl std::ops::Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        match &self.0 {
            Storage::Inline(len, bytes) => std::str::from_utf8(&bytes[..*len as usize])
                .expect("inline text is copied from a complete str"),
            Storage::Shared(s) => s,
            Storage::Static(s) => s,
            Storage::Joined(s) => std::str::from_utf8(&s.0).expect("whole UTF-8 fragments"),
        }
    }
}

/// The entries of a map value, in the order that they were written.
pub type Entries = crate::maps::Written<Val>;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    Str(Text),
    List(Shared<Vec<Val>>),
    Map(Shared<Entries, crate::runtime::Methods>),
    Money(Text, i64), // integer minor units
    Duration(i64),    // fixed milliseconds
    Handle(Text),
    Email(Text),
    Uuid(Text),
    Native(Domain),
    Path(Text),
    /// Immutable raw bytes. Never text until converted.
    Bytes(Rc<[u8]>),
    Function(FunctionValue),
    /// A value a `hidden` mark covers. Never wraps `null` or another mark.
    Hidden(Rc<Val>),
}

// A function value. Its captures stay private: rendering shows only the
// kind. Two values are equal when they share a body and equal captures.
#[derive(Clone)]
pub struct FunctionValue(pub(crate) Rc<crate::runtime::Callback>);

impl fmt::Debug for FunctionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Function")
    }
}
impl PartialEq for FunctionValue {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.same(&other.0)
    }
}

type ValueResult = Result<Val, String>;
use Val::*;

pub(crate) const LIMIT: &str = "KS_VALUE_LIMIT";
pub(crate) const SECRET: &str = "KS_HIDDEN";
const OVERFLOW: &str = "KS_OVERFLOW";
const ZERO: &str = "KS_DIV_ZERO";
/// What enters a program or leaves it at once keeps to these. A value that a
/// program makes has the room of the budget (src/room.rs).
pub(crate) const MAX_BYTES: usize = 1 << 20;
pub(crate) const MAX_ITEMS: usize = 10000;
const UNITS: &[(&str, i64)] = &[
    ("w", 604800000),
    ("d", 86400000),
    ("h", 3600000),
    ("m", 60000),
    ("s", 1000),
    ("ms", 1),
];

// Never guess the precision of an unknown currency.
fn digits(code: &str) -> Result<u32, String> {
    crate::currencies::decimals(code).ok_or_else(|| "KS_CURRENCY".into())
}

// Convert decimal text to an integer ratio without floating point.
fn decimal(text: &str) -> Result<(i128, i128), String> {
    let (whole, frac) = match text.split_once('.') {
        Some((_, "")) => return Err("KS_DECIMAL".into()),
        Some(parts) => parts,
        None => (text, ""),
    };
    if whole.is_empty()
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return Err("KS_DECIMAL".into());
    }
    let scale = 10i128.checked_pow(frac.len() as u32).ok_or(OVERFLOW)?;
    let n = format!("{whole}{frac}").parse().map_err(|_| OVERFLOW)?;
    Ok((n, scale))
}

fn money(text: &str) -> ValueResult {
    // Printed negative amounts use the source form -GBP1.50.
    if let Some(rest) = text.strip_prefix('-')
        && rest.starts_with(|c: char| c.is_ascii_alphabetic())
        && !rest.contains('-')
    {
        return money(rest)?.unary("-");
    }
    let (code, num) = match text.chars().next() {
        Some('£') => ("GBP", &text['£'.len_utf8()..]),
        Some('€') => ("EUR", &text['€'.len_utf8()..]),
        Some('¥') => ("JPY", &text['¥'.len_utf8()..]),
        Some('$') => ("USD", &text[1..]),
        Some(c) if c.is_ascii_alphabetic() => text.split_at_checked(3).ok_or("KS_MONEY")?,
        _ => {
            let (num, code) = text
                .split_at_checked(text.len().saturating_sub(3))
                .ok_or("KS_MONEY")?;
            (code, num)
        }
    };
    let code = code.to_ascii_uppercase();
    let unit = 10i128.pow(digits(&code)?);
    let num = num.trim();
    let (n, scale) = decimal(num.strip_prefix('-').unwrap_or(num))?;
    if scale > unit {
        return Err("KS_MONEY_PRECISION".into());
    }
    let minor = n.checked_mul(unit / scale).ok_or(OVERFLOW)?;
    let minor = if num.starts_with('-') { -minor } else { minor };
    Ok(Money(
        code.into(),
        i64::try_from(minor).map_err(|_| OVERFLOW)?,
    ))
}

fn duration(text: &str) -> ValueResult {
    let mut part = text.strip_prefix('-').unwrap_or(text);
    if part.is_empty() {
        return Err("KS_DURATION".into());
    }
    let mut ms = 0i128;
    while !part.is_empty() {
        let end = part
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(part.len());
        let (n, scale) = decimal(&part[..end])?;
        let unit = part[end..].trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let label = &part[end..part.len() - unit.len()];
        let factor = UNITS
            .iter()
            .find(|(u, _)| *u == label)
            .ok_or("KS_DURATION")?
            .1;
        let raw = n.checked_mul(factor.into()).ok_or(OVERFLOW)?;
        if raw % scale != 0 {
            return Err("KS_DURATION_PRECISION".into());
        }
        ms = ms.checked_add(raw / scale).ok_or(OVERFLOW)?;
        part = unit;
    }
    if text.starts_with('-') {
        ms = -ms;
    }
    Ok(Duration(i64::try_from(ms).map_err(|_| OVERFLOW)?))
}

fn uuid(raw: Text) -> Result<Text, &'static str> {
    let mut text = raw.trim();
    if let Some((prefix, rest)) = text.split_at_checked(9)
        && prefix.eq_ignore_ascii_case("urn:uuid:")
    {
        text = rest;
    }
    // As in UuidValue.TryParse, braces wrap only the dashed form.
    if text.len() == 38 && text.starts_with('{') && text.ends_with('}') {
        text = &text[1..37];
    }
    if !matches!(text.len(), 32 | 36) {
        return Err("KS_UUID");
    }
    let mut bytes = text.bytes();
    let mut canonical = [b'-'; 36];
    for (i, digit) in canonical.iter_mut().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if text.len() == 36 && bytes.next() != Some(b'-') {
                return Err("KS_UUID");
            }
        } else {
            let hex = bytes
                .next()
                .filter(u8::is_ascii_hexdigit)
                .ok_or("KS_UUID")?;
            *digit = hex.to_ascii_lowercase();
        }
    }
    let normalized = std::str::from_utf8(&canonical).expect("ASCII hex and hyphens");
    if !matches!(
        normalized,
        "00000000-0000-0000-0000-000000000000" | "ffffffff-ffff-ffff-ffff-ffffffffffff"
    ) {
        if !matches!(canonical[14], b'1'..=b'8') {
            return Err("KS_UUID_VERSION");
        }
        if !matches!(canonical[19], b'8' | b'9' | b'a' | b'b') {
            return Err("KS_UUID_VARIANT");
        }
    }
    Ok(if raw.as_str() == normalized {
        raw
    } else {
        normalized.into()
    })
}

fn append(to: &mut String, s: &str) -> Result<(), &'static str> {
    room::fit(to, s.len())?;
    to.push_str(s);
    Ok(())
}

pub(crate) trait TextOutput {
    fn push_checked(&mut self, text: &str) -> Result<(), &'static str>;
}

impl TextOutput for String {
    fn push_checked(&mut self, text: &str) -> Result<(), &'static str> {
        append(self, text)
    }
}

// Renderer checks each value's byte budget before forwarding a fragment.
// Construction needs those checks without storing a second copy of the value.
pub(crate) struct Discard;
impl TextOutput for Discard {
    fn push_checked(&mut self, _: &str) -> Result<(), &'static str> {
        Ok(())
    }
}

// Track the current operand independently from the aggregate. Once the
// aggregate fills, validate the rest of this operand without copying it.
// A malformed or oversized operand must still win over a full join.
/// What text does with a hidden value. Rejecting is the default, so a new
/// consumer of text fails closed.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Secrets {
    Reject,
    /// Echo, logs and debugger previews.
    Mask,
    /// Size checks count the covered value and never expose it.
    Count,
}

pub(crate) struct Renderer<'a, T> {
    pub(crate) secrets: Secrets,
    pub(crate) out: &'a mut T,
    pub(crate) remaining: usize,
    pub(crate) overflowed: bool,
    /// The deepest level reached, counted from the outermost value.
    pub(crate) deepest: usize,
}

impl<T: TextOutput> Write for Renderer<'_, T> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.remaining = self.remaining.checked_sub(s.len()).ok_or(fmt::Error)?;
        if !self.overflowed {
            self.overflowed = self.out.push_checked(s).is_err();
        }
        Ok(())
    }
}

impl<T: TextOutput> Renderer<'_, T> {
    fn push(&mut self, s: &str) -> Result<(), String> {
        self.write_str(s).map_err(|_| LIMIT.into())
    }

    fn format(&mut self, args: fmt::Arguments<'_>) -> Result<(), String> {
        self.write_fmt(args).map_err(|_| LIMIT.into())
    }
}

/// Why a value that [`Val::holds_hidden`] found is refused: it holds one, or
/// there was no time to look.
pub(crate) fn covered() -> &'static str {
    room::late().err().unwrap_or(SECRET)
}

fn finite(n: f64) -> ValueResult {
    if n.is_finite() {
        Ok(Float(n))
    } else {
        Err(OVERFLOW.into())
    }
}

/// Whether a frame of kscript/service shows that it asks the database nothing.
/// It begins with an operation, `area.name`, outside `sql`. A field of another
/// kind in front of an operation is not one. A route by name, `area.on`, has
/// its operation third, of the same area and not a route itself.
pub(crate) fn sql_free(first: Option<&str>, third: Option<&str>) -> bool {
    let Some((area, name)) = first.and_then(|field| field.split_once('.')) else {
        return false;
    };
    let routed = |field: &str| matches!(field.split_once('.'), Some((own, name)) if own == area && name != "on");
    area != "sql" && (name != "on" || third.is_some_and(routed))
}

impl Val {
    pub fn ty(&self) -> &'static str {
        match self {
            Int(_) => "int",
            Float(_) => "float",
            Bool(_) => "bool",
            Null => "null",
            Str(_) => "string",
            List(_) => "list",
            Map(_) => "map",
            Money(..) => "money",
            Duration(_) => "duration",
            Email(_) => "email",
            Handle(_) => "handle",
            Uuid(_) => "uuid",
            Native(n) => n.ty(),
            Path(_) => "filePath",
            Bytes(_) => "bytes",
            Function(_) => "function",
            Hidden(_) => "hidden",
        }
    }

    /// What JSON writes in this value's place: itself, the one entry of a
    /// map that `jsonAs` names, or nothing. Every JSON encoder asks first, so
    /// the hidden and private rules apply to what is written.
    pub(crate) fn json_view(&self) -> Option<&Val> {
        let Map(items) = self else { return Some(self) };
        match items.written().map(|key| &**key) {
            None => Some(self),
            Some("") => None,
            Some(key) => items.get(key).map_or(Some(self), Val::json_view),
        }
    }

    pub fn hide(self) -> Val {
        match self {
            Null | Hidden(_) => self,
            v => Hidden(Rc::new(v)),
        }
    }

    /// A private value stays covered: nothing reveals it.
    pub fn reveal(self) -> Val {
        match self {
            Hidden(v) if !matches!(*v, Hidden(_)) => Rc::unwrap_or_clone(v),
            v => v,
        }
    }

    // A `private` field's value is covered twice. `hide` never nests covers,
    // so only the field's own check makes one.
    pub(crate) fn is_private(&self) -> bool {
        matches!(self, Hidden(v) if matches!(**v, Hidden(_)))
    }

    pub(crate) fn seal(self) -> Val {
        match self.hide() {
            Null => Null,
            v if v.is_private() => v,
            v => Hidden(Rc::new(v)),
        }
    }

    /// A private value as an ordinary hidden one, for its declaring file.
    pub(crate) fn unseal(self) -> Val {
        match self {
            Hidden(v) if matches!(*v, Hidden(_)) => Rc::unwrap_or_clone(v),
            v => v,
        }
    }

    /// Whether comparing or passing on this value would expose a hidden one.
    #[inline]
    pub(crate) fn holds_hidden(&self) -> bool {
        // Every comparison asks, and most are of plain values.
        matches!(self, Hidden(_) | List(_) | Map(_) | Function(_)) && self.hidden_within(0)
    }

    pub(crate) fn hidden_within(&self, depth: usize) -> bool {
        // Past the depth every value allows, assume the worst.
        if depth > 64 {
            return true;
        }
        match self {
            Hidden(_) => true,
            List(xs) => !room::walk() || xs.iter().any(|v| v.hidden_within(depth + 1)),
            Map(xs) => !room::walk() || xs.values().any(|v| v.hidden_within(depth + 1)),
            Function(f) => f.0.holds_hidden(depth + 1),
            _ => false,
        }
    }

    pub fn literal(text: &str) -> ValueResult {
        if text.len() > MAX_BYTES {
            return Err(LIMIT.into());
        }
        match text {
            "true" => Ok(Bool(true)),
            "false" => Ok(Bool(false)),
            "null" => Ok(Null),
            _ if text.starts_with('@') => Str(text.into()).coerce("handle"),
            _ if text.starts_with('/') => {
                let made = crate::regex::literal(text).ok_or("KS_REGEX")?;
                Ok(Native(Domain::Regex(made)))
            }
            _ if text
                .get(..3)
                .is_some_and(|c| c.bytes().all(|b| b.is_ascii_uppercase())) =>
            {
                money(text)
            }
            _ if text.ends_with(['d', 'w', 'm', 'h', 's']) => duration(text),
            _ if text.contains(['.', 'e', 'E']) => finite(text.parse().map_err(|_| "KS_NUMBER")?),
            _ => text.parse().map(Int).map_err(|_| OVERFLOW.into()),
        }
    }

    pub fn coerce(self, ty: &str) -> ValueResult {
        if ty.ends_with('?') && self == Null {
            return Ok(self);
        }
        if let Some(inner) = ty.strip_prefix("hidden ") {
            return self.reveal().coerce(inner).map(Val::hide);
        }
        let ty = ty.strip_suffix('?').unwrap_or(ty);
        // A declared type cannot uncover a hidden value.
        if matches!(self, Hidden(_)) && ty != "any" {
            return Err(SECRET.into());
        }
        if ty.contains('|') {
            if ty.split('|').any(|part| part == self.ty()) {
                return Ok(self);
            }
            return ty
                .split('|')
                .find_map(|part| self.clone().coerce(part).ok())
                .ok_or_else(|| "KS_TYPE".into());
        }
        if let Some(inner) = ty.strip_suffix("[]") {
            let List(items) = self else {
                return Err("KS_TYPE".into());
            };
            // Casting an element to its own type returns it unchanged, so a
            // list that already conforms needs no copy. Items checked for an
            // earlier cast are not looked at again.
            if inner == "any" {
                return Ok(List(items));
            }
            let kind = builtin_kind(inner);
            let known = kind.map_or(0, |kind| items.checked(kind));
            if items[known..].iter().all(|v| v.ty() == inner) {
                if let Some(kind) = kind {
                    items.set_checked(kind, items.len());
                }
                return Ok(List(items));
            }
            room::items(items.len())?;
            conversion_cost(items[known..].iter(), inner)?;
            let checked = items[known..]
                .iter()
                .map(|v| {
                    crate::memory::check()?;
                    v.clone().coerce(inner)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut items = items;
            replace_tail(&mut items, known, checked);
            if let Some(kind) = kind {
                items.set_checked(kind, items.len());
            }
            return Ok(List(items));
        }
        if let Some(inner) = crate::refinement::entry(ty) {
            let Map(items) = self else {
                return Err("KS_TYPE".into());
            };
            // As for a list: a map that already conforms needs no copy.
            if inner == "any" || items.values().all(|v| v.ty() == inner) {
                return Ok(Map(items));
            }
            room::items(items.len())?;
            conversion_cost(items.values(), inner)?;
            let mut items = items;
            for value in items.make_mut().values_mut() {
                crate::memory::check()?;
                *value = value.clone().coerce(inner)?;
            }
            return Ok(Map(items));
        }
        if ty == "any" || ty == self.ty() {
            return Ok(self);
        }
        match (ty, self) {
            ("float", Int(n)) => Ok(Float(n as f64)),
            ("string", Uuid(s) | Handle(s)) => Ok(Str(s)),
            ("string", Native(n)) => Ok(Str(n.text())),
            ("port", Int(n)) => Ok(Native(Domain::port(n)?)),
            // A number of data, such as of JSON, is taken by its shortest digits.
            ("decimal", Int(n)) => Ok(Native(Domain::parse("decimal", &n.to_string())?)),
            ("decimal", Float(n)) => Ok(Native(Domain::parse("decimal", &n.to_string())?)),
            ("int", Native(Domain::Port(n))) => Ok(Int(n.into())),
            ("string", v @ (Email(_) | Path(_) | Money(..) | Duration(_))) => {
                Ok(Str(v.checked_text()?.into()))
            }
            (_, Str(s)) if s.len() > MAX_BYTES => Err(LIMIT.into()),
            ("uuid", Str(s)) => Ok(Uuid(uuid(s)?)),
            (kind, Str(s)) if crate::domain::TYPES.contains(&kind) => {
                Ok(Native(Domain::parse(kind, &s)?))
            }
            ("email", Str(s)) => {
                let e = crate::email::Email::parse(&s)?;
                Ok(Email(
                    format!(
                        "{}@{}",
                        e.field("local").unwrap(),
                        e.field("domain").unwrap()
                    )
                    .into(),
                ))
            }
            ("handle", Str(s)) => {
                let text = s.trim();
                let name = text.strip_prefix('@').ok_or("KS_HANDLE")?;
                if !(1..=30).contains(&name.len())
                    || name.starts_with(['.', '-'])
                    || name.ends_with(['.', '-'])
                    || name.contains("..")
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                {
                    return Err("KS_HANDLE".into());
                }
                // A handle is at most 31 ASCII bytes. Normalize on the stack,
                // keep short results inline and share longer immutable copies.
                let mut bytes = [0; 31];
                let result = &mut bytes[..text.len()];
                result.copy_from_slice(text.as_bytes());
                result.make_ascii_lowercase();
                let normalized = std::str::from_utf8(result).expect("validated ASCII handle");
                Ok(Handle(normalized.into()))
            }
            ("filePath", Str(s)) if !s.trim().is_empty() && !s.contains('\0') => Ok(Path(s)),
            ("money", Str(s)) => money(s.trim()),
            ("duration", Str(s)) => duration(s.trim()),
            _ => Err("KS_TYPE".into()),
        }
    }

    /// A frame of kscript/service from a file that may not send SQL of its
    /// own: see `compiler/written.rs`.
    pub fn not_sql(&self) -> Result<(), &'static str> {
        let List(items) = self else {
            return Err("KS_SQL");
        };
        let text = |at| match items.get(at) {
            Some(Str(text)) => Some(&**text),
            _ => None,
        };
        // A frame with no field asks for nothing: the host refuses it.
        match items.is_empty() || sql_free(text(0), text(2)) {
            true => Ok(()),
            false => Err("KS_SQL"),
        }
    }

    /// Text for a person reading output: hidden values are masked.
    pub fn text(&self) -> String {
        self.masked_text()
            .unwrap_or_else(|_| "<value exceeds limit>".into())
    }

    pub(crate) fn masked_text(&self) -> Result<String, String> {
        let mut out = String::new();
        self.append(&mut out, LIMIT, Secrets::Mask)?;
        Ok(out)
    }

    pub fn checked_text(&self) -> Result<String, String> {
        let mut out = String::new();
        self.append_text(&mut out, LIMIT)?;
        Ok(out)
    }

    pub(crate) fn check_text_limits(&self) -> Result<(), String> {
        self.measure(0).map(drop)
    }

    /// Bytes this value renders to inside `depth` others, and how many levels
    /// it nests. Refuses one too deep or too large to hold. A list or map
    /// keeps the answer until it is written to.
    pub(crate) fn measure(&self, depth: usize) -> Result<(usize, usize), String> {
        let mut target = Renderer {
            secrets: Secrets::Count,
            out: &mut Discard,
            remaining: room::MOST,
            overflowed: false,
            deepest: depth,
        };
        self.render(&mut target, depth)?;
        let (size, height) = (room::MOST - target.remaining, target.deepest - depth);
        match self {
            List(xs) => xs.set_measured(size, height),
            Map(xs) => xs.set_measured(size, height),
            _ => {}
        }
        Ok((size, height))
    }

    pub(crate) fn measured(&self) -> (usize, usize) {
        match self {
            List(xs) => xs.measured(),
            Map(xs) => xs.measured(),
            _ => (0, 0),
        }
    }

    pub(crate) fn append_text(
        &self,
        out: &mut impl TextOutput,
        aggregate_limit: &str,
    ) -> Result<(), String> {
        self.append(out, aggregate_limit, Secrets::Reject)
    }

    fn append(
        &self,
        out: &mut impl TextOutput,
        aggregate_limit: &str,
        secrets: Secrets,
    ) -> Result<(), String> {
        let mut target = Renderer {
            secrets,
            out,
            remaining: room::MOST,
            overflowed: false,
            deepest: 0,
        };
        self.render(&mut target, 0)?;
        if target.overflowed {
            return Err(aggregate_limit.into());
        }
        Ok(())
    }

    pub(crate) fn render(
        &self,
        out: &mut Renderer<'_, impl TextOutput>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 64 {
            return Err(LIMIT.into());
        }
        out.deepest = out.deepest.max(depth);
        if out.secrets == Secrets::Count
            && let (size @ 1.., height) = self.measured()
            && depth + height <= 64
        {
            out.deepest = out.deepest.max(depth + height);
            out.remaining = out.remaining.checked_sub(size).ok_or(LIMIT)?;
            return Ok(());
        }
        match self {
            // Reading short text as characters checks it, and a size needs none.
            Str(s) | Uuid(s) | Handle(s) | Email(s) | Path(s) if out.secrets == Secrets::Count => {
                let size = s.as_bytes().len();
                out.remaining = out.remaining.checked_sub(size).ok_or(LIMIT)?;
                Ok(())
            }
            Str(s) | Uuid(s) | Handle(s) | Email(s) | Path(s) => out.push(s),
            Native(n) => out.format(format_args!("{n}")),
            Bool(b) => out.push(if *b { "true" } else { "false" }),
            Null => out.push("null"),
            // Display only. A function has no source form and hides its captures.
            Function(_) => out.push("<function>"),
            // Bytes are never text: no join, interpolation, log or response
            // takes them. Size checks still count them.
            Bytes(b) if out.secrets == Secrets::Count => {
                out.remaining = out.remaining.checked_sub(b.len()).ok_or(LIMIT)?;
                Ok(())
            }
            Bytes(_) => Err("KS_TYPE".into()),
            Hidden(v) => match out.secrets {
                Secrets::Reject => Err(SECRET.into()),
                Secrets::Mask => out.push("<hidden>"),
                Secrets::Count => v.render(out, depth + 1),
            },
            Int(n) => out.format(format_args!("{n}")),
            // Keep the type visible: 3.0 is a float and 3 is an int.
            Float(n) => {
                // Fifteen digits, so that 0.1 + 0.2 reads 0.3. JSON keeps all.
                let shown = format!("{n:.14e}").parse::<f64>().unwrap_or(*n);
                out.format(format_args!("{shown}"))?;
                if shown.fract() == 0.0 {
                    out.push(".0")?;
                }
                Ok(())
            }
            Money(code, n) => {
                let places = digits(code)? as usize;
                let scale = 10u64.pow(places as u32);
                let mag = n.unsigned_abs();
                let sign = if *n < 0 { "-" } else { "" };
                // Print the literal form, so the output is valid source.
                out.format(format_args!("{sign}{}{}", code.as_str(), mag / scale))?;
                if places > 0 {
                    out.format(format_args!(".{:0places$}", mag % scale))?;
                }
                Ok(())
            }
            Duration(n) => {
                if *n == 0 {
                    return out.push("0s");
                }
                if *n < 0 {
                    out.push("-")?;
                }
                let mut left = n.unsigned_abs();
                for &(unit, size) in UNITS {
                    if unit == "s" {
                        if left != 0 {
                            out.format(format_args!("{}s", left as f64 / 1000.0))?;
                        }
                        break;
                    }
                    let count = left / size as u64;
                    if count > 0 {
                        out.format(format_args!("{count}{unit}"))?;
                    }
                    left %= size as u64;
                }
                Ok(())
            }
            List(_) | Map(_) if !room::walk() => Err(room::late().err().unwrap_or(LIMIT).into()),
            List(xs) => {
                out.push("[")?;
                for (i, v) in xs.iter().enumerate() {
                    if i > 0 {
                        out.push(", ")?;
                    }
                    v.render(out, depth + 1)?;
                }
                out.push("]")
            }
            Map(xs) => {
                out.push("{")?;
                for (i, (k, v)) in xs.iter().enumerate() {
                    if i > 0 {
                        out.push(", ")?;
                    }
                    out.push(k)?;
                    out.push(": ")?;
                    v.render(out, depth + 1)?;
                }
                out.push("}")
            }
        }
    }

    pub fn unary(self, op: &str) -> ValueResult {
        match (op, self) {
            ("!" | "not", Bool(x)) => Ok(Bool(!x)),
            ("+", x @ (Int(_) | Float(_))) => Ok(x),
            ("-", Int(n)) => Ok(Int(n.checked_neg().ok_or(OVERFLOW)?)),
            ("-", Float(n)) => finite(-n),
            ("-", Money(c, n)) => Ok(Money(c, n.checked_neg().ok_or(OVERFLOW)?)),
            ("-", Duration(n)) => Ok(Duration(n.checked_neg().ok_or(OVERFLOW)?)),
            (_, Hidden(_)) => Err(SECRET.into()),
            _ => Err("KS_OPERATOR".into()),
        }
    }

    fn compare(&self, r: &Self) -> Option<Ordering> {
        match (self, r) {
            (Int(a), Int(b)) | (Duration(a), Duration(b)) => Some(a.cmp(b)),
            (Float(a), Float(b)) => a.partial_cmp(b),
            (Int(a), Float(b)) => {
                // Preserve integer comparisons beyond f64's exact mantissa.
                let cmp = (*a as i128).cmp(&(*b as i128));
                if cmp == Ordering::Equal {
                    (*a as f64).partial_cmp(b)
                } else {
                    Some(cmp)
                }
            }
            (Float(_), Int(_)) => r.compare(self).map(Ordering::reverse),
            (Money(c, a), Money(d, b)) if c == d => Some(a.cmp(b)),
            (Native(a), Native(b)) => a.compare(b),
            (Native(a), Str(b)) => a.compare(&Domain::parse(a.ty(), b).ok()?),
            (Str(_), Native(_)) => r.compare(self).map(Ordering::reverse),
            (Native(Domain::Port(n)), Int(m)) => Some(i64::from(*n).cmp(m)),
            (Int(_), Native(Domain::Port(_))) => r.compare(self).map(Ordering::reverse),
            (Str(a), Str(b)) | (Uuid(a), Uuid(b)) => Some(a.cmp(b)),
            (Str(_), Uuid(_)) => self.clone().coerce("uuid").ok()?.compare(r),
            (Uuid(_), Str(_)) => r.compare(self).map(Ordering::reverse),
            (Email(a), Email(b)) | (Path(a), Path(b)) => Some(a.cmp(b)),
            (Handle(a), Handle(b)) => Some(a.as_str().cmp(b.as_str())),
            _ => None,
        }
    }

    /// The type a map carries, as a number: 0 for none.
    pub(crate) fn mark(&self) -> i64 {
        match self {
            Val::Map(items) => (items.shape() & !CLOSED).into(),
            _ => 0,
        }
    }

    /// Whether a check left this value as it was. Unlike `==` it also sees
    /// which union member a map was marked as.
    pub(crate) fn unchanged(&self, r: &Self) -> bool {
        match (self, r) {
            (Map(a), Map(b)) => {
                a.same(b)
                    || room::walk()
                        && a.mark() == b.mark()
                        && a.shape() == b.shape()
                        && a.len() == b.len()
                        && a.iter()
                            .zip(b.iter())
                            .all(|((j, x), (k, y))| j == k && x.unchanged(y))
            }
            (List(a), List(b)) => {
                a.same(b)
                    || room::walk()
                        && a.len() == b.len()
                        && a.iter().zip(b.iter()).all(|(x, y)| x.unchanged(y))
            }
            (Hidden(a), Hidden(b)) => a.unchanged(b) && self == r,
            _ => self == r,
        }
    }

    fn equals(&self, r: &Self) -> bool {
        match (self, r) {
            // A pattern is the same or not, and has no order.
            (Native(Domain::Regex(a)), v) | (v, Native(Domain::Regex(a))) => match v {
                Native(Domain::Regex(b)) => a == b,
                Str(s) => a.text() == s.as_str(),
                _ => false,
            },
            (Native(_), _) | (_, Native(_)) => self.compare(r) == Some(Ordering::Equal),
            (Str(_), Email(_) | Handle(_) | Uuid(_) | Money(..) | Path(_) | Duration(_)) => {
                self.clone().coerce(r.ty()).as_ref() == Ok(r)
            }
            (_, Str(_)) if !matches!(self, Str(_)) => r.equals(self),
            (Int(_), Float(_)) | (Float(_), Int(_)) => self.compare(r) == Some(Ordering::Equal),
            // Elements use the scalar rule, so [1] == [1.0] agrees with contains.
            (List(a), List(b)) => {
                room::walk()
                    && a.len() == b.len()
                    && a.iter().zip(b.iter()).all(|(x, y)| x.equals(y))
            }
            // A constructed variant never equals a map that only looks like one.
            // The order of the keys is not part of it.
            (Map(a), Map(b)) => {
                room::walk()
                    && a.proof() == b.proof()
                    && a.len() == b.len()
                    && a.iter()
                        .all(|(k, x)| b.get(k.as_str()).is_some_and(|y| x.equals(y)))
            }
            _ => self == r,
        }
    }

    pub fn binary(self, op: &str, right: Self) -> ValueResult {
        match Part::of(op) {
            Part::Equality => self.equality(op, right),
            Part::Order => self.order(op, right),
            Part::Member => self.member(op, right),
            Part::Power => self.power(op, right),
            Part::Arithmetic => self.arithmetic(op, right),
        }
    }

    /// Most operators take no hidden value.
    fn open(&self, right: &Self) -> Result<(), String> {
        match (self, right) {
            (Hidden(_), _) | (_, Hidden(_)) => Err(SECRET.into()),
            _ => Ok(()),
        }
    }

    /// A hidden value answers only `??` and a test for `null`.
    pub fn equality(self, op: &str, right: Self) -> ValueResult {
        // Most of what a request compares is two texts or two numbers. Neither
        // hides anything, and both operators compare them as they are.
        if let (Str(a), Str(b)) = (&self, &right) {
            let (a, b) = (a.as_bytes(), b.as_bytes());
            room::copied(a.len().max(b.len()))?;
            return Ok(Bool((a == b) != op.starts_with('!')));
        }
        if let (Int(a), Int(b)) = (&self, &right) {
            return Ok(Bool((a == b) != op.starts_with('!')));
        }
        let null = matches!(self, Null) || matches!(right, Null);
        if !null && (self.holds_hidden() || right.holds_hidden()) {
            return Err(covered().into());
        }
        // Counted after: a step count by the size of a hidden value would tell
        // it.
        room::copied(room::heft(&self).max(room::heft(&right)))?;
        room::charge(nested(&self).max(nested(&right)), room::LOOKED)?;
        let eq = if op.len() == 3 {
            self == right
        } else {
            self.equals(&right)
        };
        Ok(Bool(eq != op.starts_with('!')))
    }

    pub fn order(self, op: &str, right: Self) -> ValueResult {
        self.open(&right)?;
        room::copied(room::heft(&self).min(room::heft(&right)))?;
        // Text beside money or a duration is read as one, as `==` reads it.
        let cmp = match (&self, &right) {
            (Money(..) | Duration(_), Str(_)) => {
                let right = right.clone().coerce(self.ty())?;
                self.compare(&right)
            }
            (Str(_), Money(..) | Duration(_)) => self.coerce(right.ty())?.compare(&right),
            _ => self.compare(&right),
        }
        .ok_or("KS_COMPARE")?;
        Ok(Bool(match op {
            "<" => cmp.is_lt(),
            ">" => cmp.is_gt(),
            "<=" => cmp.is_le(),
            _ => cmp.is_ge(),
        }))
    }

    pub fn member(self, _: &str, right: Self) -> ValueResult {
        self.open(&right)?;
        crate::domain::call(right, "contains", &[self])
    }

    /// Apart from `arithmetic`, so only a program that uses `**` carries `pow`, the
    /// one thing it loads the system's maths library for.
    pub fn power(self, op: &str, right: Self) -> ValueResult {
        let number = |v: &Self| match v {
            Int(n) => Some(*n as f64),
            Float(n) => Some(*n),
            _ => None,
        };
        match (&self, &right) {
            (&Int(a), &Int(b)) if b >= 0 => Ok(Int(a
                .checked_pow(b.try_into().map_err(|_| OVERFLOW)?)
                .ok_or(OVERFLOW)?)),
            _ => match (number(&self), number(&right)) {
                (Some(a), Some(b)) => finite(a.powf(b)),
                // Nothing else has a power: the error is that of any operator.
                _ => self.arithmetic(op, right),
            },
        }
    }

    pub fn arithmetic(self, op: &str, right: Self) -> ValueResult {
        match op {
            "??" => return Ok(if matches!(self, Null) { right } else { self }),
            // A union arm asks for its member's mark. Source cannot write it.
            "#is" => {
                return Ok(Bool(matches!(
                    (&self, &right),
                    (Map(items), Int(tag)) if i64::from(items.member()) == *tag
                )));
            }
            _ => self.open(&right)?,
        }
        match op {
            // Text never converts a number implicitly. Use interpolation.
            "+" if matches!(
                (&self, &right),
                (Str(_), Int(_) | Float(_)) | (Int(_) | Float(_), Str(_))
            ) =>
            {
                return Err("KS_OPERATOR".into());
            }
            // Text added to money or a duration is read as one.
            "+" if matches!(self, Money(..) | Duration(_)) && matches!(right, Str(_)) => {
                let right = right.coerce(self.ty())?;
                return self.arithmetic(op, right);
            }
            // Text that starts with a letter or a digit is added under a
            // path. Other text is a suffix. Neither adds a `..` part.
            "+" if let (Path(path), Str(name)) = (&self, &right) => {
                let mut joined = self.checked_text()?;
                // `C:data` stays in a folder of the drive. `C:/data` would not.
                let drive =
                    matches!(path.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic());
                if name.starts_with(char::is_alphanumeric) && !drive && !path.ends_with(['/', '\\'])
                {
                    joined.push('/');
                }
                right.append_text(&mut joined, LIMIT)?;
                if parents(&joined) > parents(path) {
                    return Err("KS_ARGUMENT".into());
                }
                return Ok(Str(joined.into()));
            }
            "+" if matches!(self, Str(_)) || matches!(right, Str(_)) => {
                room::copied(room::heft(&self) + room::heft(&right))?;
                let mut s = self.checked_text()?;
                right.append_text(&mut s, LIMIT)?;
                return Ok(Str(s.into()));
            }
            _ => {}
        }
        if let Some(made) = crate::domain::decimal_arithmetic(&self, op, &right) {
            return made;
        }
        match (self, op, right) {
            (Native(Domain::Ip(ip)), "+", Int(n)) | (Int(n), "+", Native(Domain::Ip(ip))) => {
                Domain::offset(ip, n.into())
            }
            (Native(Domain::Ip(ip)), "-", Int(n)) => Domain::offset(ip, -i128::from(n)),
            (Native(Domain::Ip(a)), "-", Native(Domain::Ip(b))) => Domain::distance(a, b),
            (a @ Native(Domain::Date(_) | Domain::DateTime(_)), _, b)
            | (a @ Duration(_), _, b @ Native(_)) => crate::domain::time_arithmetic(&a, op, &b)
                .unwrap_or_else(|| Err("KS_OPERATOR".into())),
            (Bool(a), "and" | "&&", Bool(b)) => Ok(Bool(a && b)),
            (Bool(a), "or" | "||", Bool(b)) => Ok(Bool(a || b)),
            // A reversed range is empty, as in a for loop.
            (Int(a), ".." | "..=", Int(b)) => {
                let count = if a > b {
                    0
                } else {
                    a.abs_diff(b).saturating_add(u64::from(op == "..="))
                };
                let length = usize::try_from(count).unwrap_or(usize::MAX);
                room::items(length)?;
                let before = room::pending();
                let done = room::charge(length, room::MADE);
                room::one_call("..", (length, "items"), before, done.is_err(), || false);
                done?;
                Ok(List(Shared::new(
                    (0..count as i64).map(|i| Int(a + i)).collect(),
                )))
            }
            (Int(a), "+", Int(b)) => Ok(Int(a.checked_add(b).ok_or(OVERFLOW)?)),
            (Int(a), "-", Int(b)) => Ok(Int(a.checked_sub(b).ok_or(OVERFLOW)?)),
            (Int(a), "*", Int(b)) => Ok(Int(a.checked_mul(b).ok_or(OVERFLOW)?)),
            (Int(a), "%", Int(b)) => Ok(Int(a.checked_rem(b).ok_or(if b == 0 {
                ZERO
            } else {
                OVERFLOW
            })?)),
            (a @ (Int(_) | Float(_)), _, b @ (Int(_) | Float(_))) => {
                let number = |v| match v {
                    Int(n) => n as f64,
                    Float(n) => n,
                    _ => unreachable!(),
                };
                let (a, b) = (number(a), number(b));
                finite(match op {
                    "/" | "%" if b == 0.0 => return Err(ZERO.into()),
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => a / b,
                    "%" => a % b,
                    _ => return Err("KS_OPERATOR".into()),
                })
            }
            (Money(c, a), _, Money(d, b)) => {
                if c != d {
                    return Err("KS_CURRENCY".into());
                }
                match op {
                    "+" => Ok(Money(c, a.checked_add(b).ok_or(OVERFLOW)?)),
                    "-" => Ok(Money(c, a.checked_sub(b).ok_or(OVERFLOW)?)),
                    "/" => Int(a).arithmetic("/", Int(b)),
                    _ => Err("KS_OPERATOR".into()),
                }
            }
            (Duration(a), "/", Duration(b)) => Int(a).arithmetic("/", Int(b)),
            (Duration(a), "+" | "-" | "%", Duration(b)) => {
                let Int(n) = Int(a).arithmetic(op, Int(b))? else {
                    unreachable!()
                };
                Ok(Duration(n))
            }
            (f @ (Int(_) | Float(_)), "*", v @ (Money(..) | Duration(_))) => v.arithmetic("*", f),
            (v @ (Money(..) | Duration(_)), "*" | "/", f @ (Int(_) | Float(_))) => {
                let exact = match &f {
                    Float(x) => format!("{x}"),
                    other => other.text(),
                };
                let (mut n, mut d) = decimal(exact.trim_start_matches('-'))?;
                if matches!(f,Int(x) if x<0) || matches!(f,Float(x) if x<0.0) {
                    n = -n;
                }
                if op == "/" {
                    std::mem::swap(&mut n, &mut d);
                }
                if d == 0 {
                    return Err(ZERO.into());
                }
                let scale = |amount: i64| -> Result<i64, String> {
                    let raw = n.checked_mul(amount.into()).ok_or(OVERFLOW)?;
                    let mut q = raw / d;
                    if (raw % d).unsigned_abs() >= d.unsigned_abs().div_ceil(2) {
                        q += raw.signum() * d.signum();
                    }
                    q.try_into().map_err(|_| OVERFLOW.into())
                };
                match v {
                    Money(c, a) => Ok(Money(c, scale(a)?)),
                    Duration(a) => Ok(Duration(scale(a)?)),
                    _ => unreachable!(),
                }
            }
            _ => Err("KS_OPERATOR".into()),
        }
    }

    pub fn field(&self, name: &str) -> ValueResult {
        match (self, name) {
            (Hidden(_), _) => Err(SECRET.into()),
            (Native(n), _) => n.field(name),
            // A checked email and handle each have an `@`: the parts around it.
            (Email(s), "domain" | "local") => Ok(Str(s.clone().part(
                &Text::literal("@"),
                name == "local",
                false,
            ))),
            (Handle(s), "name") => Ok(Str(s.clone().part(&Text::literal("@"), false, false))),
            (Uuid(s), "version") => s
                .as_bytes()
                .get(14)
                .and_then(|&b| char::from(b).to_digit(16))
                .map(|version| Int(version.into()))
                .ok_or_else(|| "KS_UUID".into()),
            (Money(c, _), "currency") => Ok(Str(c.clone())),
            (Money(c, n), "amount") => finite(*n as f64 / 10u64.pow(digits(c)?) as f64),
            (Duration(n), "ms") => Ok(Int(*n)),
            (Duration(n), _) => finite(
                *n as f64
                    / match name {
                        "seconds" => 1000.,
                        "minutes" => 60000.,
                        "hours" => 3600000.,
                        "days" => 86400000.,
                        _ => return Err("KS_FIELD".into()),
                    },
            ),
            (Path(s), _) => {
                let last = s
                    .trim_end_matches(['/', '\\'])
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("");
                let (stem, ext) = last
                    .rsplit_once('.')
                    .filter(|(s, _)| !s.is_empty())
                    .unwrap_or((last, ""));
                Ok(Str(match name {
                    "name" => last,
                    "stem" => stem,
                    "extension" => ext,
                    _ => return Err("KS_FIELD".into()),
                }
                .into()))
            }
            (Str(s), "length") => {
                room::charge(s.len(), room::WALKED_BYTES)?;
                Ok(Int(s.count_chars() as i64))
            }
            (List(xs), "length") => Ok(Int(xs.len() as i64)),
            (Bytes(b), "length") => Ok(Int(b.len() as i64)),
            // `.length` is always the entry count. Read a stored key named
            // length with `m["length"]` or `m->get("length")`.
            (Map(xs), "length") => Ok(Int(xs.len() as i64)),
            (Map(xs), k) => xs.get(k).cloned().ok_or_else(|| "KS_KEY".into()),
            _ => Err("KS_FIELD".into()),
        }
    }

    pub fn index(&self, idx: &Self) -> ValueResult {
        match (self, idx) {
            (Hidden(_), _) | (_, Hidden(_)) => return Err(SECRET.into()),
            (List(xs), Int(n)) => xs
                .get(usize::try_from(*n).map_err(|_| "KS_INDEX")?)
                .cloned(),
            (Str(s), Int(n)) => {
                let at = usize::try_from(*n).map_err(|_| "KS_INDEX")?;
                room::charge(at.min(s.len()), room::WALKED_BYTES)?;
                s.chars().nth(at).map(|c| Str(c.to_string().into()))
            }
            (Map(xs), Str(k)) => {
                return xs.get(k.as_str()).cloned().ok_or_else(|| "KS_KEY".into());
            }
            _ => None,
        }
        .ok_or_else(|| "KS_INDEX".into())
    }

    /// `#items` gives a loop's elements: list items, sorted map keys or the
    /// characters of text. `#pairs` gives `[key, value]` map entries.
    /// `#sortBy` orders a list by a parallel list of keys, stably, and `#best`
    /// takes the item that would then come first.
    pub(crate) fn internal(self, name: &str, args: &[Self]) -> ValueResult {
        let (size, before) = (self.size(), room::pending());
        let done = self.run_internal(name, args);
        room::one_call(name, size, before, ran_out(&done), || false);
        done
    }

    /// How large a value is, as a person counts it.
    fn size(&self) -> (usize, &'static str) {
        match self {
            Str(text) => (text.len(), "bytes of text"),
            List(items) => (items.len(), "items"),
            Map(map) => (map.len(), "entries"),
            Bytes(bytes) => (bytes.len(), "bytes"),
            _ => (0, "bytes"),
        }
    }

    fn run_internal(self, name: &str, args: &[Self]) -> ValueResult {
        match (self, name, args) {
            (v, "#own", []) => Ok(v.unseal()),
            // The compiler puts this before a write that data names.
            (Map(mut xs), "#data", []) => {
                if closed_shape(xs.shape()) {
                    xs.unshape();
                }
                Ok(Map(xs))
            }
            (v, "#data", []) => Ok(v),
            (Hidden(_), _, _) => Err(SECRET.into()),
            (_, "#sortBy" | "#best", [keys, _]) if keys.holds_hidden() => Err(covered().into()),
            (v @ List(_), "#items", []) => Ok(v),
            (Map(xs), "#items", []) => {
                room::charge(xs.len(), room::MADE)?;
                made(&mut xs.keys().map(|k| Str(k.as_str().into())))
            }
            (Str(s), "#items", []) => {
                room::charge(s.len(), room::MADE)?;
                characters(&s)
            }
            (Map(xs), "#pairs", []) => made(
                &mut xs
                    .iter()
                    .map(|(k, v)| List(Shared::new(vec![Str(k.as_str().into()), v.clone()]))),
            ),
            (List(xs), "#sortBy", [List(keys), Bool(descending)]) if keys.len() == xs.len() => {
                // Two copies of the order while it is made, and one of the list.
                let (size, n) = (keys.iter().map(room::heft).sum::<usize>(), xs.len());
                room::items(n * 2)?;
                let compared = n.saturating_mul(n.max(1).ilog2() as usize);
                room::charge(compared, room::LOOKED)?;
                room::charge(n, room::MADE)?;
                room::copied(size)?;
                let mut order: Vec<usize> = (0..n).collect();
                let mut failed = None;
                arrange(&mut order, &mut |a, b| {
                    let ordering = order_keys(&keys[a], &keys[b]).unwrap_or_else(|types| {
                        failed = Some(types);
                        Ordering::Equal
                    });
                    if *descending {
                        ordering.reverse()
                    } else {
                        ordering
                    }
                });
                if let Some(types) = failed {
                    return Err(crate::memory::unordered(types));
                }
                Ok(List(Shared::new(
                    order.into_iter().map(|i| xs[i].clone()).collect(),
                )))
            }
            (List(xs), "#best", [List(keys), Bool(descending)]) if keys.len() == xs.len() => {
                room::charge(xs.len(), room::LOOKED)?;
                room::copied(keys.iter().map(room::heft).sum())?;
                let wanted = if *descending {
                    Ordering::Greater
                } else {
                    Ordering::Less
                };
                let mut best = 0;
                for i in 1..xs.len() {
                    // Only a better one replaces it, so the first of equal ones stays.
                    if order_keys(&keys[i], &keys[best]).map_err(crate::memory::unordered)?
                        == wanted
                    {
                        best = i;
                    }
                }
                Ok(xs.get(best).cloned().unwrap_or(Null))
            }
            (Str(s), "#round" | "#replaced", _) => crate::regex::method(&s, name, args),
            // `split` with a check: `found` marks the items that part the list.
            (List(xs), "#splitBy", [List(found)]) => {
                let mut rows = vec![vec![]];
                for (item, found) in xs.iter().zip(found.iter()) {
                    if *found == Bool(true) {
                        rows.push(vec![]);
                    } else if let Some(row) = rows.last_mut() {
                        row.push(item.clone());
                    }
                }
                made(&mut rows.into_iter().map(|row| List(Shared::new(row))))
            }
            (_, "#items" | "#pairs", []) => Err("KS_TYPE".into()),
            _ => Err("KS_METHOD".into()),
        }
    }

    pub fn method(self, name: &str, args: &[Self]) -> ValueResult {
        let (size, before) = (self.size(), room::pending());
        let done = self.run_method(name, args);
        // Nothing is said of a call that was given a hidden value.
        room::one_call(name, size, before, ran_out(&done), || {
            args.iter().any(Val::holds_hidden)
        });
        done
    }

    fn run_method(self, name: &str, args: &[Self]) -> ValueResult {
        let exposed = match &self {
            Hidden(_) => true,
            // Finding, grouping and removing elements compare them.
            List(_)
                if matches!(
                    name,
                    "contains"
                        | "countOf"
                        | "indexOf"
                        | "remove"
                        | "split"
                        | "unique"
                        | "common"
                        | "difference"
                        | "intersect"
                        | "union"
                ) =>
            {
                self.holds_hidden() || args.iter().any(Val::holds_hidden)
            }
            // Collections may store a hidden value. Nothing else reads one.
            List(_) | Map(_) => false,
            _ => args.iter().any(|v| matches!(v, Hidden(_))),
        };
        if exposed {
            return Err(covered().into());
        }
        // Only now: a step count by the size of a hidden value would tell it.
        cost(&self, name, args)?;
        if !accepts_method(self.ty(), name, args.len()) {
            // These keep their own table, so they pack separately.
            return crate::codec::method(&self, name, args);
        }
        match (self, name, args) {
            (Uuid(s), "toString", _) => Ok(Str(s)),
            (v, "toString", _) => Ok(Str(v.checked_text()?.into())),
            (Int(n), "abs", _) => Ok(Int(n.checked_abs().ok_or(OVERFLOW)?)),
            (Int(_), "divFloor", [Int(0)]) => Err(ZERO.into()),
            (Int(n), "divFloor", [Int(divisor)]) => {
                let quotient = n.checked_div(*divisor).ok_or(OVERFLOW)?;
                // Truncation and floor differ only for negative, inexact results.
                let round_down = (n < 0) != (*divisor < 0) && n % divisor != 0;
                Ok(Int(quotient - i64::from(round_down)))
            }
            (Float(n), "abs", _) => finite(n.abs()),
            (Int(_), "modFloor", [Int(0)]) => Err(ZERO.into()),
            (Int(n), "modFloor", [Int(divisor)]) => {
                // Pairs with divFloor: the result takes the divisor's sign.
                let rest = n.wrapping_rem(*divisor);
                Ok(Int(if rest != 0 && (rest < 0) != (*divisor < 0) {
                    rest + divisor
                } else {
                    rest
                }))
            }
            (Float(n), "round" | "floor" | "ceil", _) => {
                let whole = match name {
                    "round" => n.round(),
                    "floor" => n.floor(),
                    _ => n.ceil(),
                };
                // The upper bound is exclusive. i64::MAX rounds up as f64.
                if !((i64::MIN as f64)..-(i64::MIN as f64)).contains(&whole) {
                    return Err(OVERFLOW.into());
                }
                Ok(Int(whole as i64))
            }
            (Email(s) | Handle(s) | Uuid(s), _, _) => {
                Str(s).method(if name == "includes" { "contains" } else { name }, args)
            }
            (Str(s), "before" | "after", [Str(t)] | [Str(t), Bool(_)]) => {
                let last = matches!(args.get(1), Some(Bool(true)));
                Ok(Str(s.part(t, name == "before", last)))
            }
            (Str(s), _, _) => text_method(s, name, args),
            (Bytes(b), _, _) => bytes_method(&b, name, args),
            // What was checked of the items holds in a longer copy too.
            (List(xs), "push", _) => list_method(&xs, name, args).inspect(|made| {
                if let List(made) = made {
                    let (kind, checked) = xs.checked_items();
                    made.set_checked(kind, checked.min(xs.len()));
                }
            }),
            (List(xs), _, _) => list_method(&xs, name, args),
            // An error stays the one it is, and a struct while no new field joins it.
            (Map(xs), "set" | "merge" | "remove" | "sortKeys", _) if xs.shape() != 0 => {
                Ok(match map_method(&xs, name, args)? {
                    Map(out) => Map(out.with_shape(xs.shape())),
                    other => other,
                })
            }
            (Map(xs), _, _) => map_method(&xs, name, args),
            (Money(c, n), "split", [Int(p)]) if (1..=10000).contains(p) => Ok(List(Shared::new(
                (0..*p)
                    .map(|i| {
                        Money(
                            c.clone(),
                            n / p + if i < (n % p).abs() { n.signum() } else { 0 },
                        )
                    })
                    .collect(),
            ))),
            (v, "add" | "subtract", [other]) if v.ty() == other.ty() => {
                v.arithmetic(if name == "add" { "+" } else { "-" }, other.clone())
            }
            _ => Err("KS_ARGUMENT".into()),
        }
    }
}

/// Set in the shape of a model with a hidden field. A write whose field name
/// comes from data takes such a shape off its value (`#data`, and any write by
/// index). The shape itself says so, so two programs in one process never share
/// it.
pub(crate) const CLOSED: u32 = 1 << 31;

/// Set in the key count of `SetPath` when the last key stands in the source.
pub(crate) const WRITTEN: u32 = 1 << 31;

pub(crate) fn closed_shape(shape: u32) -> bool {
    shape & CLOSED != 0
}

/// Methods that give a changed list or map.
pub(crate) fn updates(name: &str, count: usize) -> bool {
    matches!(
        (name, count),
        ("push" | "prepend", 0..=2)
            | ("insert" | "replaceAt" | "set", 2)
            | ("removeAt" | "take" | "merge" | "remove", 1)
    )
}

/// Whether the call on the stack is one of those with operands that it takes,
/// so that nothing it can fail with is caught.
pub(crate) fn certain(stack: &[Val], count: usize, name: &str) -> bool {
    let Some(at) = stack.len().checked_sub(count + 1) else {
        return false;
    };
    match (&stack[at], name, &stack[at + 1..]) {
        (List(_), "push" | "prepend", [] | [_] | [_, _]) => true,
        (List(_), "insert" | "replaceAt", [Int(_), _]) => true,
        (List(_), "removeAt", [Int(_)]) => true,
        (List(_), "take", [Int(n)]) => *n >= 0,
        (Map(_), "set", [Str(_), _]) => true,
        (Map(_), "remove", [Str(_)]) => true,
        (Map(_), "merge", [Map(_)]) => true,
        _ => false,
    }
}

impl Val {
    pub(crate) fn unshared(&self) -> bool {
        match self {
            List(xs) => !xs.is_shared(),
            Map(xs) => !xs.is_shared(),
            _ => false,
        }
    }

    /// Both are the same list or map, not only equal ones.
    pub(crate) fn same_object(&self, other: &Self) -> bool {
        match (self, other) {
            (List(a), List(b)) => a.same(b),
            (Map(a), Map(b)) => a.same(b),
            _ => false,
        }
    }

    /// Run a changing method on a list or map that nothing else holds without
    /// copying it. False leaves the call to the general method, unchanged.
    pub(crate) fn update(&mut self, name: &str, args: &[Self]) -> Result<bool, String> {
        if !self.unshared() || !updates(name, args.len()) {
            return Ok(false);
        }
        // A host may give more than a program can build, and `take` cut it down.
        let Ok(known) = self.measure(0) else {
            return Ok(false);
        };
        match self {
            List(xs) => update_list(xs, known, name, args),
            Map(xs) => update_map(xs, known, name, args),
            _ => Ok(false),
        }
    }
}

// A list renders to the sum of its items plus 2 for each, a map to the sum of
// its keys and values plus 4 for each. Either renders to 2 when empty.
fn rendered(sum: usize) -> Result<usize, String> {
    if sum > room::MOST {
        return Err(LIMIT.into());
    }
    Ok(sum.max(2))
}

fn at_index(index: i64, len: usize) -> Option<usize> {
    let at = if index < 0 { index + len as i64 } else { index };
    usize::try_from(at).ok().filter(|at| *at < len)
}

/// The mark of a list whose first items are known to be values of the built-in
/// type `name`. A rule marks its lists from 64 on.
pub(crate) fn builtin_kind(name: &str) -> Option<u32> {
    const MORE: [&str; 9] = [
        "int", "float", "string", "bool", "email", "money", "handle", "uuid", "duration",
    ];
    let more = || Some(MORE.iter().position(|t| *t == name)? as u32 + 40);
    TYPES
        .iter()
        .position(|t| *t == name)
        .map(|at| at as u32 + 1)
        .or_else(more)
}

/// Puts `checked` in the place of the items from `known` on. The list is copied
/// only when it is shared, and its size follows from what changed.
pub(crate) fn replace_tail(items: &mut Shared<Vec<Val>>, known: usize, checked: Vec<Val>) {
    // The size follows from what changed, or is measured again later.
    let mut size = Some(items.measured()).filter(|(size, _)| *size != 0);
    for (old, new) in items[known..].iter().zip(&checked) {
        size = size.and_then(|(size, height)| {
            let (gone, (added, levels)) = (old.measure(1).ok()?.0, new.measure(1).ok()?);
            Some((size - gone + added, height.max(levels + 1)))
        });
    }
    let (size, height) = size
        .filter(|(size, _)| *size <= crate::room::MOST)
        .unwrap_or_default();
    items.make_mut().splice(known.., checked).for_each(drop);
    items.set_measured(size, height);
}

fn update_list(
    xs: &mut Shared<Vec<Val>>,
    (size, mut height): (usize, usize),
    name: &str,
    args: &[Val],
) -> Result<bool, String> {
    let len = xs.len();
    // Which items go, from where, and what takes their place.
    let (at, gone, added) = match (name, args) {
        ("push", [] | [_] | [_, _]) => (len, 0, args),
        ("prepend", [] | [_] | [_, _]) => (0, 0, args),
        ("insert", [Int(i), _]) => (cut(*i, len), 0, &args[1..]),
        ("removeAt", [Int(i)]) => match at_index(*i, len) {
            Some(at) => (at, 1, &args[1..]),
            None => (len, 0, &args[1..]),
        },
        ("replaceAt", [Int(i), _]) => (at_index(*i, len).ok_or("KS_ARGUMENT")?, 1, &args[1..]),
        ("take", [Int(n)]) if *n >= 0 => (cut(*n, len), len - cut(*n, len), &args[1..]),
        _ => return Ok(false),
    };
    // Everything behind the change moves.
    room::charge(len - at, room::LOOKED)?;
    let mut sum = if len == 0 { 0 } else { size };
    for item in added {
        let (size, levels) = item.measure(1)?;
        sum += size + 2;
        height = height.max(levels + 1);
    }
    for item in &xs[at..at + gone] {
        sum -= item.measure(1)?.0 + 2;
    }
    let size = rendered(sum)?;
    let (kind, checked) = xs.checked_items();
    let list = xs.make_mut();
    if len + added.len() > list.capacity() {
        room::grow(list, added.len())?;
    }
    list.splice(at..at + gone, added.iter().cloned())
        .for_each(drop);
    xs.set_measured(size, height);
    xs.set_checked(kind, checked.min(at));
    Ok(true)
}

fn update_map(
    xs: &mut Shared<Entries, crate::runtime::Methods>,
    (size, mut height): (usize, usize),
    name: &str,
    args: &[Val],
) -> Result<bool, String> {
    if !matches!(
        (name, args),
        ("set", [Str(_), _]) | ("merge", [Map(_)]) | ("remove", [Str(_)])
    ) {
        return Ok(false);
    }
    // As in a copy, no attached method survives.
    xs.metadata = Default::default();
    let items = xs.make_mut();
    let mut sum = if items.is_empty() { 0 } else { size };
    let mut set = |key: &str, value: &Val| -> Result<(), String> {
        let mut value = value.clone();
        let old = items.get_mut(key);
        // Replacing a hidden entry keeps it hidden.
        if matches!(old, Some(Hidden(_))) {
            value = value.hide();
        }
        let (size, levels) = value.measure(1)?;
        height = height.max(levels + 1);
        sum += size;
        match old {
            Some(old) => {
                sum -= old.measure(1)?.0;
                *old = value;
            }
            None => {
                sum += key.len() + 4;
                may_grow(items)?;
                items.insert(key.to_string(), value);
            }
        }
        Ok(())
    };
    match args {
        [Str(key), value] => set(key, value)?,
        [Map(other)] => {
            for (key, value) in other.iter() {
                set(key, value)?;
            }
        }
        [Str(key)] => {
            // An occasional compaction scans the physical array, gaps included.
            room::copied(items.removal_work(key, room::ENTRY))?;
            if let Some(old) = items.remove(key.as_str()) {
                sum -= key.len() + 4 + old.measure(1)?.0;
            }
        }
        _ => unreachable!(),
    }
    let size = rendered(sum)?;
    xs.set_measured(size, height);
    Ok(true)
}

/// The parts of `Val::binary`. Generated Rust calls the one it needs, so a
/// program that compares two numbers does not carry every method.
pub enum Part {
    Equality,
    Order,
    Member,
    Power,
    Arithmetic,
}

impl Part {
    pub fn of(op: &str) -> Self {
        match op {
            "==" | "!=" | "===" | "!==" => Self::Equality,
            "<" | ">" | "<=" | ">=" => Self::Order,
            "in" => Self::Member,
            "**" => Self::Power,
            _ => Self::Arithmetic,
        }
    }
}

/// Build a map by insertion. `collect` first sorts a temporary list, and each
/// item type and iterator adds its own copy of the sort: about 4 KB a site.
pub fn ordered<K: Ord, V>(items: impl IntoIterator<Item = (K, V)>) -> BTreeMap<K, V> {
    let mut map = BTreeMap::new();
    for (key, value) in items {
        map.insert(key, value);
    }
    map
}

/// A copy keeps only live entries. It copies the keys and rebuilds the index.
pub(crate) fn may_copy_map(map: &Entries) -> Result<(), &'static str> {
    let bytes = map
        .len()
        .saturating_mul(room::ENTRY)
        .saturating_add(map.key_bytes());
    // A copy builds the index anew: a step an entry.
    room::charge(map.len(), room::MADE)?;
    room::copied(map.key_bytes())?;
    room::room(bytes)
}

/// A map asks before it grows, as a list does: the old block is copied to the
/// new one, so both are there for a moment.
pub(crate) fn may_grow(map: &Entries) -> Result<(), &'static str> {
    room::copied(map.indexing_work())?;
    match map.full() {
        true => room::room(map.places().saturating_mul(room::ENTRY)),
        false => Ok(()),
    }
}

fn ran_out(done: &ValueResult) -> bool {
    matches!(done, Err(code) if code == "KS_STEP_LIMIT")
}

/// What converting `values` to `inner` costs. A scalar that becomes another is
/// read and built anew: two steps. One that stays, and a list or map, which
/// counts its own items, is only looked at.
fn conversion_cost<'a>(
    values: impl Iterator<Item = &'a Val>,
    inner: &str,
) -> Result<(), &'static str> {
    let plain = inner.strip_suffix('?').unwrap_or(inner);
    let nested = plain.ends_with("[]") || crate::refinement::entry(plain).is_some();
    let (mut all, mut built) = (0, 0usize);
    for value in values {
        all += 1;
        built += usize::from(!nested && value.ty() != plain && *value != Null);
    }
    room::charge(all, room::LOOKED)?;
    room::charge(built.saturating_mul(2), room::MADE)
}

/// The items of a list or map and of those directly in it, which a comparison
/// goes through. Bytes alone count them too lightly.
fn nested(value: &Val) -> usize {
    let held = |v: &Val| match v {
        List(items) => items.len(),
        Map(map) => map.len(),
        _ => 0,
    };
    match value {
        List(items) => items
            .iter()
            .fold(items.len(), |n, v| n.saturating_add(held(v))),
        Map(map) => map
            .values()
            .fold(map.len(), |n, v| n.saturating_add(held(v))),
        _ => 0,
    }
}

/// The steps of a built-in method, by what it does with its receiver and with
/// what it is given. One that finds a value where it stands costs nothing.
fn cost(receiver: &Val, name: &str, args: &[Val]) -> Result<(), &'static str> {
    let given = args
        .iter()
        .fold(0, |n: usize, v| n.saturating_add(room::heft(v)));
    let items = |v: &Val| match v {
        List(items) => items.len(),
        _ => 0,
    };
    match receiver {
        Str(text) => {
            let bytes = text.as_bytes().len().saturating_add(given);
            match name {
                // A value of its own for each character.
                "chars" => room::charge(bytes, room::MADE),
                "upper" | "lower" | "title" | "squish" | "trim" | "mask" | "wrap" | "replace"
                | "toBytes" | "split" | "lines" | "words" | "numbers" | "blocks" | "grid"
                | "toBase64Url" | "fromBase64" | "fromBase64Url" => room::charge(bytes, room::READ),
                "utf8Bytes" => room::charge(bytes, room::MADE),
                "slice" | "reverse" | "countOf" | "contains" => room::charge(bytes, room::HARD),
                "repeat" | "startsWith" | "endsWith" => room::copied(bytes),
                _ => room::charge(bytes, room::WALKED_BYTES),
            }
        }
        List(xs) => {
            let all = args
                .iter()
                .fold(xs.len(), |n, v| n.saturating_add(items(v)));
            // What a part of a list copies is the part.
            let count = |at: usize| match args.get(at) {
                Some(Int(n)) => usize::try_from(*n).unwrap_or(0).min(xs.len()),
                _ => xs.len(),
            };
            match name {
                "get" | "first" | "last" => Ok(()),
                // A negative end counts from the back.
                "slice" => room::charge(
                    slice_bounds(args, xs.len()).map_or(0, |part| part.len()),
                    room::LOOKED,
                ),
                "take" => room::charge(count(0), room::LOOKED),
                "skip" => room::charge(xs.len() - count(0).min(xs.len()), room::LOOKED),
                // What is looked for may be compared with each item.
                "contains" | "countOf" | "indexOf" | "remove" | "split" => {
                    // The receiver is gone through first for hidden values,
                    // the lists in it too.
                    let inner = nested(receiver).saturating_sub(xs.len());
                    room::charge(all.saturating_add(inner), room::LOOKED)?;
                    // A list that is looked for is compared item by item.
                    let needle = args.first().map_or(0, nested);
                    room::charge(xs.len().saturating_mul(needle), room::LOOKED)?;
                    room::copied(xs.len().saturating_mul(given))
                }
                "unique" | "common" | "union" | "intersect" | "difference" => {
                    room::charge(all, room::MADE)?;
                    room::copied(room::heft(receiver).saturating_add(given))
                }
                // Counted where it is known how many windows there are.
                "window" => Ok(()),
                "flatten" => {
                    let inner = xs.iter().fold(xs.len(), |n, v| n.saturating_add(items(v)));
                    room::charge(inner, room::MADE)
                }
                "chunk" | "zip" | "pluck" => room::charge(all, room::MADE),
                _ => room::charge(all, room::LOOKED),
            }
        }
        Map(map) => match name {
            "keys" | "values" => room::charge(map.len(), room::LOOKED),
            // Each entry is a map of its own.
            "entries" => room::charge(map.len().saturating_mul(2), room::MADE),
            "pluck" => room::charge(map.len(), room::MADE),
            "sortKeys" => {
                let n = map.len();
                room::charge(n, room::MADE)?;
                room::charge(n.saturating_mul(n.max(1).ilog2() as usize), room::LOOKED)
            }
            _ => room::copied(given),
        },
        // Bytes written as text, or read from it, are changed one by one.
        Bytes(bytes) if matches!(name, "toBase64" | "toBase64Url" | "utf8Text") => {
            room::charge(bytes.len(), room::READ)
        }
        _ => room::copied(room::heft(receiver).saturating_add(given)),
    }
}

/// The entries of a map value, in the order given. Of two with one key, the
/// last value counts and the key stands where it was first.
pub fn entries(items: impl IntoIterator<Item = (String, Val)>) -> Entries {
    let mut map = Entries::new();
    for (key, value) in items {
        map.insert(key, value);
    }
    map
}

/// A set built by insertion, for the same reason.
pub fn distinct<T: Ord>(items: impl IntoIterator<Item = T>) -> BTreeSet<T> {
    let mut set = BTreeSet::new();
    set.extend(items);
    set
}

fn list(items: impl Iterator<Item = Val>) -> ValueResult {
    let mut out = Vec::new();
    let least = items.size_hint().0;
    if least > 0 {
        room::grow(&mut out, least)?;
    }
    for item in items {
        room::keep(&mut out, item)?;
    }
    Ok(List(Shared::new(out)))
}

fn text_items<'a>(items: impl Iterator<Item = &'a str>) -> ValueResult {
    made(&mut items.map(|s| Str(s.into())))
}

fn characters(s: &str) -> ValueResult {
    made(&mut s.chars().map(|c| Str(c.to_string().into())))
}

/// `list` for items that each make a value of their own. Beside that, one call for
/// each costs little, and each kind of iterator would copy `list`.
#[inline(never)]
fn made(items: &mut dyn Iterator<Item = Val>) -> ValueResult {
    list(items)
}

/// The order of two keys of `sortBy`, `min` and `max`, or the types of the
/// two values that have none. Lists are compared item by item, and one that
/// runs out first is smaller. The operators `<` and `>` take no lists.
fn order_keys(a: &Val, b: &Val) -> Result<Ordering, (&'static str, &'static str)> {
    let (Val::List(left), Val::List(right)) = (a, b) else {
        return a.compare(b).ok_or_else(|| (a.ty(), b.ty()));
    };
    for (a, b) in left.iter().zip(right.iter()) {
        // After a `false` the run stops, so the answer means nothing.
        if !room::walk() {
            return Ok(Ordering::Equal);
        }
        match order_keys(a, b)? {
            Ordering::Equal => {}
            found => return Ok(found),
        }
    }
    Ok(left.len().cmp(&right.len()))
}

/// Sorts the numbers of items. Equal ones stay as they stand. The one stable sort
/// of the program: another costs 5 KB for each kind of item. Whatever `order`
/// answers, also against what it said before, it ends and keeps every number:
/// the standard sort panics then, which in a built program ends the process.
pub(crate) fn arrange(places: &mut [usize], order: &mut dyn FnMut(usize, usize) -> Ordering) {
    merge(places, &mut |a, b| Some(order(a, b)));
}

/// As [`arrange`], but stops as soon as `order` has no answer, and says so with
/// `false`. The numbers are then in no order and some may stand twice.
#[inline(never)]
pub(crate) fn merge(
    places: &mut [usize],
    order: &mut dyn FnMut(usize, usize) -> Option<Ordering>,
) -> bool {
    let mut from = places.to_vec();
    let mut width = 1;
    while width < from.len() {
        for (out, runs) in places.chunks_mut(2 * width).zip(from.chunks(2 * width)) {
            let (mut left, mut right) = runs.split_at(width.min(runs.len()));
            for slot in out {
                let run = match (left.first(), right.first()) {
                    (Some(&a), Some(&b)) => match order(a, b) {
                        None => return false,
                        Some(Ordering::Greater) => &mut right,
                        Some(_) => &mut left,
                    },
                    (Some(_), None) => &mut left,
                    _ => &mut right,
                };
                *slot = run[0];
                *run = &run[1..];
            }
        }
        from.copy_from_slice(places);
        width *= 2;
    }
    true
}

fn number(s: &str, whole: bool, fallback: Option<&Val>) -> ValueResult {
    let s = s.trim();
    let digits = s.strip_prefix(['-', '+']).unwrap_or(s);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return s.parse().map(Int).map_err(|_| OVERFLOW.into());
    }
    let Some(n) = s.parse::<f64>().ok().filter(|n| n.is_finite()) else {
        return fallback.cloned().ok_or_else(|| "KS_TYPE".into());
    };
    if !whole {
        return Ok(Float(n));
    }
    // The upper bound is exclusive. i64::MAX rounds up when cast to f64.
    if !((i64::MIN as f64)..-(i64::MIN as f64)).contains(&n) {
        return Err(OVERFLOW.into());
    }
    Ok(Int(n.trunc() as i64))
}

fn numbers(s: &str) -> ValueResult {
    let mut out = Vec::new();
    let mut cursor = 0;
    while let Some(offset) = s[cursor..].find(|c: char| c.is_ascii_digit()) {
        let first = cursor + offset;
        // A dash after a digit or identifier is a separator, as in 1-3.
        let negative = s[..first]
            .strip_suffix('-')
            .is_some_and(|prefix| !prefix.ends_with(|c: char| c.is_alphanumeric() || c == '_'));
        let start = first - usize::from(negative);
        cursor = first + s[first..].bytes().take_while(u8::is_ascii_digit).count();
        if let Some(fraction) = s[cursor..].strip_prefix('.') {
            let n = fraction.bytes().take_while(u8::is_ascii_digit).count();
            if n > 0 {
                cursor += n + 1;
            }
        }
        room::keep(&mut out, number(&s[start..cursor], false, None)?)?;
    }
    Ok(List(Shared::new(out)))
}

fn words(text: &str) -> ValueResult {
    let mut start = None;
    let mut chars = text.char_indices().peekable();
    let mut out = Vec::new();
    while let Some((i, c)) = chars.next() {
        if c.is_alphanumeric() {
            start.get_or_insert(i);
        } else if (!matches!(c, '\'' | '’' | '-')
            || !chars.peek().is_some_and(|(_, c)| c.is_alphanumeric()))
            && let Some(begin) = start.take()
        {
            room::keep(&mut out, Str(text[begin..i].into()))?;
        }
    }
    if let Some(begin) = start {
        room::keep(&mut out, Str(text[begin..].into()))?;
    }
    Ok(List(Shared::new(out)))
}

fn wrap(text: &str, width: i64) -> ValueResult {
    if width < 1 {
        return Err("KS_ARGUMENT".into());
    }
    let mut out = String::new();
    for (i, line) in text.replace("\r\n", "\n").split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut len = 0;
        for word in line.split(' ').filter(|w| !w.is_empty()) {
            let count = word.chars().count() as i64;
            if len > 0 {
                if len + 1 + count > width {
                    out.push('\n');
                    len = 0;
                } else {
                    out.push(' ');
                    len += 1;
                }
            }
            out.push_str(word);
            len += count;
        }
    }
    Ok(Str(out.into()))
}

fn rows(s: &str, name: &str) -> ValueResult {
    let text = s.replace("\r\n", "\n");
    if name == "lines" {
        // A line break at the very end makes no extra line.
        let text = text.strip_suffix('\n').unwrap_or(&text);
        return text_items(text.split('\n'));
    }
    let text = if name == "grid" {
        text.strip_suffix('\n').unwrap_or(&text)
    } else {
        text.trim_matches('\n')
    };
    let mut out = Vec::new();
    if text.is_empty() {
        return Ok(List(Shared::new(out)));
    }
    if name == "grid" {
        for line in text.split('\n') {
            room::keep(&mut out, characters(line)?)?;
        }
    } else {
        // Only interior blank lines separate blocks. Keep surrounding spaces.
        let mut start = 0;
        let mut pos = 0;
        for line in text.split_inclusive('\n') {
            let end = pos + line.len();
            if pos > 0 && line.ends_with('\n') && line.trim_matches([' ', '\t', '\n']).is_empty() {
                if start < pos {
                    room::keep(&mut out, Str(text[start..pos - 1].into()))?;
                }
                start = end;
            }
            pos = end;
        }
        room::keep(&mut out, Str(text[start..].into()))?;
    }
    Ok(List(Shared::new(out)))
}

fn cut(index: i64, len: usize) -> usize {
    let len = len as i64;
    if index < 0 {
        (len + index).max(0) as usize
    } else {
        index.min(len) as usize
    }
}

fn slice_bounds(args: &[Val], len: usize) -> Result<std::ops::Range<usize>, String> {
    let (start, end) = match args {
        [Int(i)] => (*i, len as i64),
        [Int(i), Int(j)] => (*i, *j),
        _ => return Err("KS_ARGUMENT".into()),
    };
    let start = cut(start, len);
    Ok(start..cut(end, len).max(start))
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(bytes: &[u8]) -> ValueResult {
    let size = bytes.len().div_ceil(3) * 4;
    room::room(size * 2)?;
    let mut out = String::with_capacity(size);
    for chunk in bytes.chunks(3) {
        let mut word = [0; 4];
        word[1..1 + chunk.len()].copy_from_slice(chunk);
        let word = u32::from_be_bytes(word);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(BASE64[(word >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    Ok(Str(out.into()))
}

/// Rejects missing or extra padding, other alphabets, spaces and non-zero
/// spare bits.
fn from_base64(text: &[u8]) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let padding = text
        .iter()
        .rev()
        .take(2)
        .take_while(|&&c| c == b'=')
        .count();
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0);
    for &c in &text[..text.len() - padding] {
        let digit = BASE64.iter().position(|&a| a == c)? as u32;
        bits = (bits << 6 | digit) & 0xfff;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    (bits & ((1 << held) - 1) == 0).then_some(out)
}

fn bytes_method(bytes: &[u8], name: &str, args: &[Val]) -> ValueResult {
    // None makes more than this, but for `toBase64` and `join`.
    room::room(bytes.len())?;
    match (name, args) {
        ("toBase64", []) => to_base64(bytes),
        ("utf8Text", []) => Ok(std::str::from_utf8(bytes).map_or(Null, |s| Str(s.into()))),
        ("slice", _) => Ok(Bytes(bytes[slice_bounds(args, bytes.len())?].into())),
        ("join", [Bytes(other)]) => {
            room::room((bytes.len() + other.len()) * 2)?;
            Ok(Bytes([bytes, other].concat().into()))
        }
        _ => Err("KS_ARGUMENT".into()),
    }
}

fn text_method(s: Text, name: &str, args: &[Val]) -> ValueResult {
    // These copy the text, once to change it and once as the value. The others
    // look at it or ask as they go. A short text needs no question.
    let folds = || args.get(1) == Some(&Bool(true));
    if s.as_bytes().len() > 1 << 16
        && (folds()
            || !matches!(
                name,
                "contains"
                    | "countOf"
                    | "endsWith"
                    | "first"
                    | "indexOf"
                    | "isBlank"
                    | "isEmpty"
                    | "last"
                    | "startsWith"
            ))
    {
        room::room(s.len() * 2)?;
    }
    match (name, args) {
        ("toBytes", []) => Ok(Bytes(s.as_bytes().into())),
        // Standard padded base64 with one spelling per value.
        ("fromBase64", []) => Ok(from_base64(s.as_bytes()).map_or(Null, |b| Bytes(b.into()))),
        ("utf8Bytes", []) => list(s.as_bytes().iter().map(|&b| Int(i64::from(b)))),
        ("containsOnly", [Str(allowed)]) => {
            // Avoid allocating a list of characters or repeatedly scanning a long alphabet.
            if allowed.as_bytes().is_ascii() {
                // A place for every byte, so none needs a check of its own.
                let mut set = [false; 256];
                for &b in allowed.as_bytes() {
                    set[usize::from(b)] = true;
                }
                Ok(Bool(s.as_bytes().iter().all(|&b| set[usize::from(b)])))
            } else {
                let set = distinct(allowed.chars());
                Ok(Bool(s.chars().all(|c| set.contains(&c))))
            }
        }
        ("trim", _) => Ok(Str(s.trim().into())),
        // Short text stays where it is, so no heap holds a copy on the way.
        ("upper" | "lower", _) if s.len() <= INLINE && s.as_bytes().is_ascii() => {
            let mut bytes = [0; INLINE];
            copy_fragment(&mut bytes, s.as_bytes());
            if name == "lower" {
                bytes.make_ascii_lowercase();
            } else {
                bytes.make_ascii_uppercase();
            }
            Ok(Str(Text(Storage::Inline(s.len() as u8, bytes))))
        }
        ("upper" | "lower" | "title", _) => {
            // Some letters are longer in the other case.
            if s.len() > 1 << 16 {
                let long = match name {
                    "lower" => s
                        .chars()
                        .flat_map(char::to_lowercase)
                        .map(char::len_utf8)
                        .sum(),
                    _ => s
                        .chars()
                        .flat_map(char::to_uppercase)
                        .map(char::len_utf8)
                        .sum::<usize>(),
                };
                if long > s.len() {
                    room::room(long * 5 / 2)?;
                }
            }
            let out = match name {
                "upper" => s.to_uppercase(),
                "lower" => s.to_lowercase(),
                _ => crate::title::title(&s),
            };
            Ok(Str(out.into()))
        }
        ("countOf", [Str(t)]) => Ok(Int(if t.is_empty() {
            0
        } else {
            s.matches(t.as_str()).count() as i64
        })),
        ("isEmpty", _) => Ok(Bool(s.is_empty())),
        ("isBlank", _) => Ok(Bool(s.trim().is_empty())),
        ("isNumeric", _) => Ok(Bool(s.trim().parse::<f64>().is_ok_and(f64::is_finite))),
        ("toInt" | "toNumber", _) => number(&s, name == "toInt", args.first()),
        // The rule of a date or datetime literal, and nothing more lenient.
        ("toDate" | "toDateTime", []) => {
            let kind = if name == "toDate" { "date" } else { "datetime" };
            let found = Domain::parse(kind, &s).map_err(|_| "KS_TYPE")?;
            Ok(Native(found))
        }
        ("toBool", _) => match s.trim().to_ascii_lowercase().as_str() {
            "yes" | "y" | "true" | "1" | "on" => Ok(Bool(true)),
            "no" | "n" | "false" | "0" | "off" | "" => Ok(Bool(false)),
            _ => Err("KS_TYPE".into()),
        },
        (
            "startsWith" | "endsWith" | "contains" | "indexOf",
            [Str(t)] | [Str(t), Bool(_)] | [Str(t), Bool(_), Bool(_)],
        ) => {
            let lowered;
            let ignores_case = args.get(1) == Some(&Bool(true));
            // Only the end being compared matters, whatever follows it.
            if ignores_case && name.ends_with("With") {
                let (text, part) = (s.chars().map(small), t.chars().map(small));
                let length = t.chars().count();
                return Ok(Bool(if name == "startsWith" {
                    text.take(length).eq(part)
                } else {
                    text.rev().take(length).eq(part.rev())
                }));
            }
            let (text, part) = if ignores_case {
                lowered = (folded(&s), folded(t));
                (lowered.0.as_str(), lowered.1.as_str())
            } else {
                (s.as_str(), t.as_str())
            };
            Ok(match name {
                "startsWith" => Bool(text.starts_with(part)),
                "endsWith" => Bool(text.ends_with(part)),
                "contains" => Bool(text.contains(part)),
                _ => {
                    let at = if args.get(2) == Some(&Bool(true)) {
                        text.rfind(part)
                    } else {
                        text.find(part)
                    };
                    Int(at.map_or(-1, |i| text[..i].chars().count() as i64))
                }
            })
        }
        ("split", []) => text_items(s.split_whitespace()),
        ("split", [Str(t)]) if t.is_empty() => Ok(List(Shared::new(vec![Str(s)]))),
        ("split", [Str(t)]) => text_items(s.split(t.as_str())),
        ("replace", [Str(from), Str(to)] | [Str(from), Str(to), Bool(_)]) => {
            if from.is_empty() {
                return Ok(Str(s));
            }
            let lowered;
            let ignores_case = args.get(2) == Some(&Bool(true));
            let (text, part) = if ignores_case {
                lowered = (folded(&s), folded(from));
                (lowered.0.as_str(), lowered.1.as_str())
            } else {
                (s.as_str(), from.as_str())
            };
            let mut out = String::new();
            let mut start = 0;
            // A small letter can take another number of bytes than its
            // capital, so places in `text` are counted over to places in `s`.
            let (mut seen, mut own) = (0, 0);
            let mut original = |to: usize| {
                if !ignores_case {
                    return to;
                }
                let count = text[seen..to].chars().count();
                own += s[own..]
                    .chars()
                    .take(count)
                    .map(char::len_utf8)
                    .sum::<usize>();
                seen = to;
                own
            };
            for (at, found) in text.match_indices(part) {
                let (from, to_end) = (original(at), original(at + found.len()));
                append(&mut out, &s[start..from])?;
                append(&mut out, to)?;
                start = to_end;
            }
            append(&mut out, &s[start..])?;
            room::charge(out.len(), room::READ)?;
            Ok(Str(out.into()))
        }
        ("repeat", [Int(n)]) => {
            if *n < 0 {
                return Err("KS_ARGUMENT".into());
            }
            if s.is_empty() || *n == 0 {
                return Ok(Str("".into()));
            }
            let size = s.len().saturating_mul(*n as usize);
            room::room(size.saturating_mul(2))?;
            room::copied(size)?;
            Ok(Str(s.repeat(*n as usize).into()))
        }
        ("reverse", _) => Ok(Str(s.chars().rev().collect::<String>().into())),
        ("first", _) => Ok(Str(s[..s.chars().next().map_or(0, char::len_utf8)].into())),
        ("last", _) => Ok(Str(s
            [s.len() - s.chars().next_back().map_or(0, char::len_utf8)..]
            .into())),
        ("slice", _) => {
            let range = slice_bounds(args, s.chars().count())?;
            Ok(Str(s
                .chars()
                .skip(range.start)
                .take(range.len())
                .collect::<String>()
                .into()))
        }
        ("chars", _) => characters(&s),
        ("lines" | "blocks" | "grid", _) => rows(&s, name),
        ("squish", _) => {
            let mut out = String::new();
            for word in s.split_whitespace() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(word);
            }
            Ok(Str(out.into()))
        }
        ("words", _) => words(&s),
        ("numbers", _) => numbers(&s),
        ("wrap", [Int(width)]) => wrap(&s, *width),
        ("mask", [] | [Str(_)] | [Str(_), Int(_)]) => {
            let fill = match args.first() {
                Some(Str(t)) => t.chars().next().unwrap_or('*'),
                _ => '*',
            };
            let keep = match args.get(1) {
                Some(Int(n)) => (*n).clamp(0, room::MOST as i64) as usize,
                _ => 0,
            };
            let hidden = s.chars().count().saturating_sub(keep);
            let suffix = s.char_indices().nth(hidden).map_or("", |(i, _)| &s[i..]);
            room::room((hidden * fill.len_utf8() + suffix.len()) * 2)?;
            let mut out = fill.to_string().repeat(hidden);
            append(&mut out, suffix)?;
            Ok(Str(out.into()))
        }
        ("toRegex" | "escapeRegex" | "matches" | "find" | "findAll", _)
        | ("split" | "replace", [Native(_), ..]) => crate::regex::method(&s, name, args),
        _ => Err("KS_ARGUMENT".into()),
    }
}

// Keep the first representative. Common's stable sort also preserves the
// original order of ties. Unlike the set operations, unique uses ===.
fn grouped(xs: &[Val], name: &str, args: &[Val]) -> ValueResult {
    let mut count = usize::MAX;
    let other: &[Val] = match (name, args) {
        ("common", []) | ("unique", []) => &[],
        ("common", [Int(n)]) if *n >= 0 => {
            count = *n as usize;
            &[]
        }
        ("difference" | "intersect" | "union", [List(items)]) => items,
        _ => return Err("KS_ARGUMENT".into()),
    };
    let mut groups: Vec<(&Val, usize)> = Vec::new();
    let extra = if name == "union" { other } else { &[] };
    // Whole numbers or texts alone have one order that agrees with both
    // equalities, so they are looked up. Anything else is compared in turn.
    let all = || xs.iter().chain(other);
    let ordered = all().all(|v| matches!(v, Int(_))) || all().all(|v| matches!(v, Str(_)));
    fn key(v: &Val) -> (i64, &str) {
        match v {
            Int(n) => (*n, ""),
            Str(s) => (0, s),
            _ => (0, ""),
        }
    }
    let all = xs.len() + other.len();
    room::room(all * 2 * size_of::<Val>())?;
    let size = xs.iter().chain(other).map(room::heft).sum::<usize>();
    if !ordered {
        // Each is compared with every group.
        let long = if size > MAX_BYTES { size / 16 } else { 0 };
        // Each comparison is an item looked at.
        room::charge((long + all).saturating_mul(all), room::LOOKED)?;
    }
    let mut places = BTreeMap::new();
    for item in xs.iter().chain(extra) {
        let found = if ordered {
            let next = groups.len();
            Some(*places.entry(key(item)).or_insert(next)).filter(|at| *at < next)
        } else {
            groups.iter().position(|(key, _)| {
                if name == "unique" {
                    *key == item
                } else {
                    key.equals(item)
                }
            })
        };
        if let Some(at) = found {
            groups[at].1 += 1;
        } else {
            groups.push((item, 1));
        }
    }
    match name {
        "common" => {
            let mut order: Vec<usize> = (0..groups.len()).collect();
            arrange(&mut order, &mut |a, b| groups[b].1.cmp(&groups[a].1));
            groups = order.into_iter().map(|at| groups[at]).collect();
        }
        "difference" | "intersect" => {
            // A group that `other` holds too has its count set to 0, so no
            // second set is built.
            for item in other.iter().filter(|_| ordered) {
                if let Some(&at) = places.get(&key(item)) {
                    groups[at].1 = 0;
                }
            }
            groups.retain(|(item, n)| {
                let found = if ordered {
                    *n == 0
                } else {
                    other.iter().any(|v| v.equals(item))
                };
                found == (name == "intersect")
            })
        }
        _ => {}
    }
    list(groups.into_iter().take(count).map(|(v, _)| v.clone()))
}

fn pluck(xs: &[Val], selector: &Val) -> ValueResult {
    let field = |row: &Val, key: &str| match row {
        Map(m) => m.get(key).cloned().unwrap_or(Null),
        _ => row.field(key).unwrap_or(Null),
    };
    match selector {
        Str(k) => list(xs.iter().map(|row| field(row, k))),
        List(keys) => {
            let mut names = Vec::new();
            for k in keys.iter() {
                let Str(key) = k else {
                    return Err("KS_ARGUMENT".into());
                };
                names.push(key.as_str());
            }
            list(xs.iter().map(|row| {
                Map(Shared::new(entries(
                    names.iter().map(|&key| (key.to_string(), field(row, key))),
                )))
            }))
        }
        _ => Err("KS_ARGUMENT".into()),
    }
}

fn copied(xs: &[Val]) -> Result<Vec<Val>, &'static str> {
    room::items(xs.len())?;
    Ok(xs.to_vec())
}

// How many `..` parts a path names. Windows drops spaces after a name.
fn parents(path: &str) -> usize {
    path.split(['/', '\\'])
        .filter(|part| part.trim_end_matches(' ') == "..")
        .count()
}

// `ignoreCase` compares the small letters that `lower` gives, one for each
// letter, so a place in the answer is the same place in the text. A letter
// whose small form is two characters, such as `İ`, stays as it is.
fn small(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some('ς'), None) => 'σ',
        (Some(one), None) => one,
        _ => c,
    }
}

fn folded(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars().map(small).collect()
}

fn list_method(xs: &[Val], name: &str, args: &[Val]) -> ValueResult {
    match (name, args) {
        ("utf8Text", []) => {
            let mut bytes = Vec::with_capacity(xs.len());
            for x in xs {
                let Int(b @ 0..=255) = x else {
                    return Ok(Null);
                };
                bytes.push(*b as u8);
            }
            Ok(match std::str::from_utf8(&bytes) {
                Ok(s) => Str(s.into()),
                Err(_) => Null,
            })
        }
        ("isEmpty", _) => Ok(Bool(xs.is_empty())),
        ("contains", [x]) => Ok(Bool(xs.iter().any(|item| item.equals(x)))),
        // A check is run where the compiler sees it. It is not a value to find.
        ("countOf" | "indexOf" | "split", [Function(_), ..]) => Err("KS_ARGUMENT".into()),
        ("countOf", [x]) => Ok(Int(xs.iter().filter(|v| v.equals(x)).count() as i64)),
        ("indexOf", [x] | [x, Bool(_)]) => {
            let at = if args.get(1) == Some(&Bool(true)) {
                xs.iter().rposition(|v| v.equals(x))
            } else {
                xs.iter().position(|v| v.equals(x))
            };
            Ok(Int(at.map_or(-1, |i| i as i64)))
        }
        ("first", _) => Ok(xs.first().cloned().unwrap_or(Null)),
        ("last", _) => Ok(xs.last().cloned().unwrap_or(Null)),
        ("sum" | "product" | "total", _) => {
            if name == "total" {
                if xs.is_empty() {
                    return Ok(Null);
                }
                if !xs.iter().all(|v| matches!(v, Money(..))) {
                    return Err("KS_TYPE".into());
                }
            }
            let mut iter = xs.iter().cloned();
            let product = name == "product";
            let start = iter.next().unwrap_or(Int(i64::from(product)));
            iter.try_fold(start, |a, b| {
                a.arithmetic(if product { "*" } else { "+" }, b)
            })
        }
        ("average", _) => {
            if xs.is_empty() {
                return Ok(Null);
            }
            let mut total = 0.;
            for item in xs {
                total += match item {
                    Float(n) => *n,
                    Int(n) => *n as f64,
                    Str(s) => s
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .ok_or("KS_TYPE")?,
                    _ => return Err("KS_TYPE".into()),
                };
            }
            finite(total / xs.len() as f64)
        }
        ("join", [] | [Str(_)]) => {
            let sep = match args.first() {
                Some(Str(s)) => s.as_str(),
                _ => ", ",
            };
            let mut out = String::new();
            // What is not text is written out, not only copied.
            let (mut numbers, mut written) = (0, 0);
            for (i, item) in xs.iter().enumerate() {
                if i > 0 {
                    append(&mut out, sep)?;
                }
                let before = out.len();
                item.append_text(&mut out, LIMIT)?;
                if !matches!(item, Str(_)) {
                    numbers += 1;
                    written += out.len() - before;
                }
            }
            room::charge(numbers, room::MADE)?;
            room::charge(written, room::READ)?;
            room::copied(out.len())?;
            Ok(Str(out.into()))
        }
        ("take" | "skip", [Int(n)]) => {
            if *n < 0 {
                return Err("KS_ARGUMENT".into());
            }
            let at = cut(*n, xs.len());
            let slice = if name == "take" { &xs[..at] } else { &xs[at..] };
            Ok(List(Shared::new(copied(slice)?)))
        }
        ("slice", _) => Ok(List(Shared::new(copied(
            &xs[slice_bounds(args, xs.len())?],
        )?))),
        ("push", _) => list(xs.iter().chain(args).cloned()),
        ("prepend", _) => list(args.iter().chain(xs).cloned()),
        ("reverse", _) => list(xs.iter().rev().cloned()),
        ("remove", [x]) => list(xs.iter().filter(|v| !v.equals(x)).cloned()),
        ("insert", [Int(i), x]) => {
            let mut copy = copied(xs)?;
            copy.insert(cut(*i, xs.len()), x.clone());
            Ok(List(Shared::new(copy)))
        }
        ("removeAt", [Int(i)]) | ("replaceAt", [Int(i), _]) => {
            let at = if *i < 0 { *i + xs.len() as i64 } else { *i };
            let mut copy = copied(xs)?;
            if !(0..xs.len() as i64).contains(&at) {
                if name == "replaceAt" {
                    return Err("KS_ARGUMENT".into());
                }
            } else if name == "replaceAt" {
                copy[at as usize] = args[1].clone();
            } else {
                copy.remove(at as usize);
            }
            Ok(List(Shared::new(copy)))
        }
        ("rotate", [Int(n)]) => {
            let mut copy = copied(xs)?;
            if !xs.is_empty() {
                copy.rotate_left(n.rem_euclid(xs.len() as i64) as usize);
            }
            Ok(List(Shared::new(copy)))
        }
        ("chunk", [Int(n)]) => {
            let size = (*n).clamp(1, xs.len().max(1) as i64) as usize;
            room::items(xs.len())?;
            list(xs.chunks(size).map(|row| List(Shared::new(row.to_vec()))))
        }
        ("window", [Int(n)] | [Int(n), Int(_)]) => {
            let step = match args.get(1) {
                Some(Int(i)) => *i,
                _ => 1,
            };
            if *n < 1 || step < 1 {
                return Err("KS_ARGUMENT".into());
            }
            if *n > xs.len() as i64 {
                return Ok(List(Shared::new(Vec::new())));
            }
            let size = *n as usize;
            let windows = xs
                .windows(size)
                .step_by(usize::try_from(step).unwrap_or(usize::MAX));
            // The outer list alone does not bound the cost of overlapping rows.
            room::items(windows.len().saturating_mul(size))?;
            // Each window is a list of its own.
            room::charge(windows.len().saturating_mul(size), room::LOOKED / 2)?;
            list(windows.map(|w| List(Shared::new(w.to_vec()))))
        }
        ("flatten", _) => list(
            xs.iter()
                .flat_map(|v| match v {
                    List(items) => items.as_slice(),
                    _ => std::slice::from_ref(v),
                })
                .cloned(),
        ),
        ("zip", [List(other)]) => made(
            &mut xs
                .iter()
                .zip(other.iter())
                .map(|(a, b)| List(Shared::new(vec![a.clone(), b.clone()]))),
        ),
        ("split", [separator]) => made(
            &mut xs
                .split(|v| v.equals(separator))
                .map(|row| List(Shared::new(row.to_vec()))),
        ),
        ("pluck", [selector]) => pluck(xs, selector),
        ("unique" | "common" | "difference" | "intersect" | "union", _) => grouped(xs, name, args),
        _ => Err("KS_ARGUMENT".into()),
    }
}

fn map_method(xs: &Entries, name: &str, args: &[Val]) -> ValueResult {
    if updates(name, args.len()) {
        // They change a copy.
        may_copy_map(xs)?;
    }
    match (name, args) {
        ("isEmpty", _) => Ok(Bool(xs.is_empty())),
        ("sortKeys", []) => {
            may_copy_map(xs)?;
            let mut copy = xs.clone();
            copy.sort_keys();
            Ok(Map(Shared::new(copy)))
        }
        ("keys", _) => made(&mut xs.keys().map(|k| Str(k.as_str().into()))),
        ("values", _) => list(xs.values().cloned()),
        ("entries", _) => made(&mut xs.iter().map(|(k, v)| {
            Map(Shared::new(entries([
                ("key".into(), Str(k.as_str().into())),
                ("value".into(), v.clone()),
            ])))
        })),
        ("has" | "contains", [Str(k)]) => Ok(Bool(xs.contains_key(k.as_str()))),
        ("get", [Str(k)] | [Str(k), _]) => Ok(xs
            .get(k.as_str())
            .or_else(|| args.get(1))
            .cloned()
            .unwrap_or(Null)),
        ("remove", [Str(k)]) => {
            let mut copy = xs.clone();
            copy.remove(k.as_str());
            Ok(Map(Shared::new(copy)))
        }
        ("set", [Str(_), _]) | ("merge", [Map(_)]) => {
            let mut copy = xs.clone();
            let mut set = |key: &str, value: &Val| {
                // Replacing a hidden entry keeps it hidden.
                let value = match copy.get(key) {
                    Some(Hidden(_)) => value.clone().hide(),
                    _ => value.clone(),
                };
                may_grow(&copy)?;
                copy.insert(key.to_string(), value);
                crate::memory::check()
            };
            match args {
                [Str(k), v] => set(k, v)?,
                [Map(other)] => {
                    for (k, v) in other.iter() {
                        set(k, v)?;
                    }
                }
                _ => unreachable!(),
            }
            Ok(Map(Shared::new(copy)))
        }
        _ => Err("KS_ARGUMENT".into()),
    }
}

#[cfg(test)]
mod tests;
