//! Bounded JSON (RFC 8259), unpadded base64url, a seeded generator and the maths
//! it needs. Std alone, because standalone programs compile this file with
//! `rustc`.
use crate::{
    gc::Shared,
    room,
    values::{MAX_BYTES, MAX_ITEMS, Val},
};

const MAX_DEPTH: usize = 64;
// Below the runtime's depth cap, so a script can still wrap what it parsed.
const PARSE_DEPTH: usize = 48;
// Bounds memory: a small body can otherwise hold hundreds of thousands of values.
const MAX_NODES: usize = 100_000;
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub const METHODS: &[(&str, &str, usize, &str)] = &[
    ("string", "parseJson", 0, "any"),
    ("string", "toBase64Url", 0, "string"),
    ("string", "fromBase64Url", 0, "string?"),
    ("string", "toJson", 0, "string"),
    ("int", "toJson", 0, "string"),
    ("float", "toJson", 0, "string"),
    ("bool", "toJson", 0, "string"),
    ("list", "toJson", 0, "string"),
    ("map", "toJson", 0, "string"),
    // `toJson(pretty: true)`: one value a line, to be read.
    ("list", "toJson", 1, "string"),
    ("map", "toJson", 1, "string"),
    ("map", "jsonAs", 1, "map"),
    ("null", "toJson", 0, "string"),
    ("money", "toJson", 0, "string"),
    ("duration", "toJson", 0, "string"),
    ("email", "toJson", 0, "string"),
    ("handle", "toJson", 0, "string"),
    ("uuid", "toJson", 0, "string"),
    ("filePath", "toJson", 0, "string"),
    ("ip", "toJson", 0, "string"),
    ("cidr", "toJson", 0, "string"),
    ("mac", "toJson", 0, "string"),
    ("port", "toJson", 0, "string"),
    ("semver", "toJson", 0, "string"),
    ("hex", "toJson", 0, "string"),
    ("slug", "toJson", 0, "string"),
    ("regex", "toJson", 0, "string"),
    ("date", "toJson", 0, "string"),
    ("datetime", "toJson", 0, "string"),
    ("string", "randomGenerator", 0, "string"),
    ("string", "randomNext", 0, "map"),
    ("string", "randomFloat", 0, "map"),
    ("string", "randomInt", 2, "map"),
    ("string", "randomPick", 1, "map"),
    ("string", "randomShuffle", 1, "map"),
    ("float", "exp", 0, "float"),
    ("float", "atan2", 1, "float"),
    ("float", "min", 1, "float"),
    ("float", "max", 1, "float"),
    ("int", "min", 1, "int"),
    ("int", "max", 1, "int"),
];

/// JSON for one output with hidden values included: all of them, or those of
/// the fields `args` names.
pub fn shown(value: &Val, args: &[Val]) -> Result<Val, String> {
    let mut out = String::new();
    match args {
        [Val::List(names)] => selected(value, names, &mut out, 0)?,
        _ => encode(value, &mut out, 0, true, &mut 0)?,
    }
    Ok(Val::Str(out.into()))
}

// The named fields of a record, or of each record in a list. Anything hidden
// below them stays out.
fn selected(value: &Val, names: &[Val], out: &mut String, depth: usize) -> Result<(), String> {
    let Some(value) = value.json_view() else {
        out.push_str("null");
        return Ok(());
    };
    match value {
        Val::List(items) if depth == 0 => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match item.json_view() {
                    None | Some(Val::Hidden(_)) => out.push_str("null"),
                    Some(item) => selected(item, names, out, depth + 1)?,
                }
            }
            out.push(']');
        }
        Val::Map(items) => {
            let named = |key: &str| {
                names
                    .iter()
                    .any(|n| matches!(n, Val::Str(n) if &**n == key))
            };
            out.push('{');
            // A named field is uncovered, and only that one level: the
            // cover comes off the entry itself, never off what it is written as.
            let written = items.iter().filter_map(|(k, v)| {
                let item = match v {
                    Val::Hidden(inner) if named(k) && !v.is_private() => inner,
                    v => v,
                };
                let item = item.json_view()?;
                (!matches!(item, Val::Hidden(_))).then_some((k, item))
            });
            for (i, (key, item)) in written.enumerate() {
                if i > 0 {
                    out.push(',');
                }
                quote(key, out)?;
                out.push(':');
                encode(item, out, depth + 1, false, &mut 0)?;
            }
            out.push('}');
        }
        other => encode(other, out, depth, false, &mut 0)?,
    }
    Ok(())
}

// sfc32's state is text, so a generator is an ordinary immutable value.
const STATE: &str = "sfc32:";
// The largest whole number a double holds exactly, as C# limits `int`.
const SAFE: i64 = 1 << 53;

/// Reached for any method the runtime's own table does not have.
pub fn method(value: &Val, name: &str, args: &[Val]) -> Result<Val, String> {
    if !crate::domain::CODEC
        .iter()
        .any(|(kind, n, count, _)| n == name && count == args.len() && kind == value.ty())
    {
        return Err("KS_METHOD".into());
    }
    match (name, value) {
        ("jsonAs", Val::Map(items)) => {
            let written: &str = match args {
                [Val::Null] => "",
                [Val::Str(key)] if !key.is_empty() && items.contains_key(&**key) => key,
                _ => return Err("KS_TYPE".into()),
            };
            Ok(Val::Map(items.clone().with_written(Some(written.into()))))
        }
        ("toJson", _) => {
            let mut out = String::new();
            let mut paid = 0;
            encode(value, &mut out, 0, false, &mut paid)?;
            room::charge(out.len() - paid, room::READ)?;
            match args {
                [] | [Val::Bool(false)] => Ok(Val::Str(out.into())),
                [Val::Bool(true)] => Ok(Val::Str(indented(&out)?.into())),
                _ => Err("KS_TYPE".into()),
            }
        }
        // Every malformed or over-limit input is one catchable code, so hostile
        // input never ends the program.
        ("parseJson", Val::Str(s)) => {
            room::charge(s.len(), room::READ)?;
            parse(s).ok_or_else(refused)
        }
        ("toBase64Url", Val::Str(s)) => to_base64(s.as_bytes()),
        ("fromBase64Url", Val::Str(s)) => {
            room::room(s.len() * 2)?;
            Ok(from_base64(s.as_bytes())
                .and_then(|b| String::from_utf8(b).ok())
                .map_or(Val::Null, |s| Val::Str(s.into())))
        }
        ("randomGenerator", Val::Str(seed)) => {
            let mut state = seeded(seed).ok_or("KS_TYPE")?;
            for _ in 0..15 {
                next(&mut state);
            }
            Ok(Val::Str(text(state).into()))
        }
        (_, Val::Str(s)) => draw(s, name, args).ok_or_else(refused),
        ("exp", Val::Float(n)) => float(n.exp()),
        ("atan2", Val::Float(y)) => match args {
            [Val::Float(x)] => float(y.atan2(*x)),
            _ => Err("KS_TYPE".into()),
        },
        ("min" | "max", _) => match (value, args) {
            (Val::Int(a), [Val::Int(b)]) => {
                Ok(Val::Int(if name == "min" { *a.min(b) } else { *a.max(b) }))
            }
            (Val::Float(a), [Val::Float(b)]) => {
                float(if name == "min" { a.min(*b) } else { a.max(*b) })
            }
            _ => Err("KS_TYPE".into()),
        },
        _ => Err("KS_METHOD".into()),
    }
}

/// Without memory it was not the input that is wrong.
fn refused() -> String {
    crate::memory::check().err().unwrap_or("KS_TYPE").into()
}

fn float(n: f64) -> Result<Val, String> {
    if n.is_finite() {
        Ok(Val::Float(n))
    } else {
        Err("KS_TYPE".into())
    }
}

/// The first 16 bytes of hex text, as four big-endian words.
fn seeded(seed: &str) -> Option<[u32; 4]> {
    let hex = seed.trim().as_bytes();
    if hex.len() < 32 || hex.len() & 1 != 0 || !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    words(&hex[..32])
}

fn words(hex: &[u8]) -> Option<[u32; 4]> {
    if hex.len() != 32 || !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut state = [0; 4];
    for (word, digits) in state.iter_mut().zip(hex.chunks(8)) {
        *word = u32::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
    }
    Some(state)
}

fn text([a, b, c, d]: [u32; 4]) -> String {
    format!("{STATE}{a:08x}{b:08x}{c:08x}{d:08x}")
}

fn next([a, b, c, d]: &mut [u32; 4]) -> u32 {
    let t = a.wrapping_add(*b);
    *a = *b ^ (*b >> 9);
    *b = c.wrapping_add(*c << 3);
    *c = c.rotate_left(21);
    *d = d.wrapping_add(1);
    let r = t.wrapping_add(*d);
    *c = c.wrapping_add(r);
    r
}

fn fraction(state: &mut [u32; 4]) -> f64 {
    f64::from(next(state)) / 4294967296.0
}

/// A whole number from low to high, computed in doubles so it matches C#.
fn between(state: &mut [u32; 4], low: i64, high: i64) -> i64 {
    let (low, high) = (low as f64, high as f64);
    (low + (fraction(state) * (high - low + 1.0)).floor()) as i64
}

/// One draw: `{value, next}`, where `next` is the generator to use afterwards.
fn draw(generator: &str, name: &str, args: &[Val]) -> Option<Val> {
    let mut state = words(generator.strip_prefix(STATE)?.as_bytes())?;
    let value = match (name, args) {
        ("randomNext", []) => Val::Int(next(&mut state).into()),
        ("randomFloat", []) => Val::Float(fraction(&mut state)),
        ("randomInt", [Val::Int(low), Val::Int(high)])
            if low <= high && *low >= -SAFE && *high <= SAFE =>
        {
            Val::Int(between(&mut state, *low, *high))
        }
        ("randomPick", [Val::List(items)]) if !items.is_empty() => {
            items[between(&mut state, 0, items.len() as i64 - 1) as usize].clone()
        }
        ("randomShuffle", [Val::List(items)]) => {
            room::items(items.len()).ok()?;
            let mut copy = items.to_vec();
            for i in (1..copy.len()).rev() {
                let j = between(&mut state, 0, i as i64) as usize;
                copy.swap(i, j);
            }
            Val::List(Shared::new(copy))
        }
        _ => return None,
    };
    let result = crate::values::Entries::from([
        ("next".into(), Val::Str(text(state).into())),
        ("value".into(), value),
    ]);
    Some(Val::Map(Shared::new(result)))
}

fn to_base64(bytes: &[u8]) -> Result<Val, String> {
    room::room(bytes.len().div_ceil(3) * 8)?;
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut word = [0; 4];
        word[1..1 + chunk.len()].copy_from_slice(chunk);
        let word = u32::from_be_bytes(word);
        for i in 0..=chunk.len() {
            out.push(ALPHABET[(word >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    Ok(Val::Str(out.into()))
}

/// Rejects padding, other alphabets, impossible lengths and non-zero spare bits,
/// so each value has exactly one accepted spelling.
fn from_base64(text: &[u8]) -> Option<Vec<u8>> {
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
    let (mut bits, mut held) = (0u32, 0);
    for &c in text {
        let digit = ALPHABET.iter().position(|&a| a == c)? as u32;
        bits = (bits << 6 | digit) & 0xfff;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    (bits & ((1 << held) - 1) == 0).then_some(out)
}

// Without `shown`, a hidden map entry is left out and a hidden list element is
// `null`. A hidden value on its own has no JSON.
/// The same JSON with each item on a line of its own, two spaces a level.
#[inline(never)]
fn indented(json: &str) -> Result<String, String> {
    let mut out = String::new();
    let (mut depth, mut quoted, mut escaped) = (0_usize, false, false);
    let line = |out: &mut String, depth: usize| -> Result<(), String> {
        room::fit(out, 2 * depth + 64)?;
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', 2 * depth));
        Ok(())
    };
    let mut chars = json.chars().peekable();
    while let Some(c) = chars.next() {
        room::fit(&mut out, 8)?;
        if quoted {
            out.push(c);
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                // An empty one stays on its line.
                match chars.next_if(|&next| next == '}' || next == ']') {
                    Some(end) => out.push(end),
                    None => {
                        depth += 1;
                        line(&mut out, depth)?;
                    }
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth)?;
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth)?;
            }
            ':' => out.push_str(": "),
            _ => out.push(c),
        }
    }
    Ok(out)
}

/// `paid` is how much of `out` is counted in steps: what is written is counted
/// as it goes, as its length is not known before.
fn encode(
    value: &Val,
    out: &mut String,
    depth: usize,
    shown: bool,
    paid: &mut usize,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("KS_VALUE_LIMIT".into());
    }
    let Some(value) = value.json_view() else {
        out.push_str("null");
        return Ok(());
    };
    // Asked before every value: shared subtrees cannot expand without bound.
    room::fit(out, 64)?;
    if out.len() >= *paid + (64 << 10) {
        room::charge(out.len() - *paid, room::READ)?;
        *paid = out.len();
    }
    match value {
        Val::Null => out.push_str("null"),
        Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Val::Int(i) => out.push_str(&i.to_string()),
        Val::Float(f) if f.is_finite() => out.push_str(&format!("{f:?}")),
        Val::Float(_) => return Err("KS_OVERFLOW".into()),
        Val::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match item.json_view() {
                    Some(item @ Val::Hidden(_)) if !shown || item.is_private() => {
                        out.push_str("null")
                    }
                    Some(item) => encode(item, out, depth + 1, shown, paid)?,
                    None => out.push_str("null"),
                }
            }
            out.push(']');
        }
        Val::Map(items) => {
            out.push('{');
            let written = items
                .iter()
                .filter_map(|(k, v)| Some((k, v.json_view()?)))
                .filter(|(_, v)| !v.is_private() && (shown || !matches!(v, Val::Hidden(_))));
            for (i, (key, item)) in written.enumerate() {
                if i > 0 {
                    out.push(',');
                }
                quote(key, out)?;
                out.push(':');
                encode(item, out, depth + 1, shown, paid)?;
            }
            out.push('}');
        }
        Val::Hidden(v) if shown && !value.is_private() => encode(v, out, depth + 1, shown, paid)?,
        Val::Hidden(_) => return Err("KS_HIDDEN".into()),
        // A function has no data form.
        Val::Function(_) => return Err("KS_TYPE".into()),
        Val::Str(text) => quote(text, out)?,
        _ => quote(&value.checked_text()?, out)?,
    }
    Ok(())
}

fn quote(text: &str, out: &mut String) -> Result<(), &'static str> {
    // An escape is up to six times as long as what it stands for.
    let long = text.bytes().map(|b| match b {
        b' '.. => 1 + usize::from(matches!(b, b'"' | b'\\')),
        _ => 6,
    });
    room::fit(out, long.sum::<usize>() + 64)?;
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(())
}

pub(crate) fn parse(text: &str) -> Option<Val> {
    parse_or_stop(text).ok()
}

/// The value, or the byte where reading stopped.
pub(crate) fn parse_or_stop(text: &str) -> Result<Val, usize> {
    // What a visitor sent stays small, however short its text is.
    let small = room::request();
    if small && text.len() > MAX_BYTES {
        return Err(0);
    }
    let mut parser = Parser::new(text);
    if !small {
        (parser.most, parser.items) = (usize::MAX, usize::MAX);
    }
    let value = parser.value(0).ok_or(parser.at)?;
    parser.space();
    // The runtime's aggregate size cap is fatal later, so apply it here where
    // the failure is still catchable.
    match parser.at == text.len() && value.check_text_limits().is_ok() {
        true => Ok(value),
        false => Err(parser.at),
    }
}

pub(crate) struct Parser<'a> {
    text: &'a str,
    at: usize,
    nodes: usize,
    /// How many values, and how many in one list or map.
    most: usize,
    items: usize,
}

impl<'a> Parser<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            text,
            at: 0,
            nodes: 0,
            most: MAX_NODES,
            items: MAX_ITEMS,
        }
    }

    /// How far the text is read.
    #[cfg(feature = "host")]
    pub(crate) fn at(&self) -> usize {
        self.at
    }

    /// The type of the next value, which is no list and no object.
    #[cfg(feature = "host")]
    pub(crate) fn plain(&mut self) -> Option<&'static str> {
        Some(match self.value(PARSE_DEPTH)? {
            Val::Null => "null",
            Val::Bool(_) => "bool",
            Val::Int(_) => "int",
            Val::Float(_) => "float",
            _ => "string",
        })
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    pub(crate) fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.at += usize::from(found);
        found
    }

    pub(crate) fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Option<Val> {
        self.nodes += 1;
        if self.nodes > self.most || crate::memory::check().is_err() {
            return None;
        }
        self.space();
        Some(match self.peek()? {
            b'"' => Val::Str(self.string()?.into()),
            b'[' if depth < PARSE_DEPTH => {
                self.at += 1;
                let mut items = Vec::new();
                self.space();
                while !self.eat(b']') {
                    if !items.is_empty() && !self.eat(b',') || items.len() == self.items {
                        return None;
                    }
                    let item = self.value(depth + 1)?;
                    room::keep(&mut items, item).ok()?;
                    self.space();
                }
                Val::List(Shared::new(items))
            }
            b'{' if depth < PARSE_DEPTH => {
                self.at += 1;
                let mut items = crate::values::Entries::new();
                self.space();
                while !self.eat(b'}') {
                    if !items.is_empty() && !self.eat(b',') || items.len() == self.items {
                        return None;
                    }
                    self.space();
                    let key = self.string()?;
                    self.space();
                    if !self.eat(b':') {
                        return None;
                    }
                    let item = self.value(depth + 1)?;
                    crate::values::may_grow(&items).ok()?;
                    // Two readers must never disagree about a repeated key.
                    if items.insert(key, item).is_some() {
                        return None;
                    }
                    self.space();
                }
                Val::Map(Shared::new(items))
            }
            b'n' => self.word("null", Val::Null)?,
            b't' => self.word("true", Val::Bool(true))?,
            b'f' => self.word("false", Val::Bool(false))?,
            _ => self.number()?,
        })
    }

    fn word(&mut self, word: &str, value: Val) -> Option<Val> {
        self.text[self.at..].starts_with(word).then(|| {
            self.at += word.len();
            value
        })
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }

    /// Integers keep every digit or fail: they are never rounded to a float.
    fn number(&mut self) -> Option<Val> {
        let start = self.at;
        self.eat(b'-');
        if !self.eat(b'0') && self.digits() == 0 {
            return None;
        }
        let mut whole = true;
        if self.eat(b'.') {
            whole = false;
            if self.digits() == 0 {
                return None;
            }
        }
        if self.eat(b'e') || self.eat(b'E') {
            whole = false;
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            if self.digits() == 0 {
                return None;
            }
        }
        let number = &self.text[start..self.at];
        if whole {
            number.parse().ok().map(Val::Int)
        } else {
            number
                .parse()
                .ok()
                .filter(|f: &f64| f.is_finite())
                .map(Val::Float)
        }
    }

    pub(crate) fn string(&mut self) -> Option<String> {
        if !self.eat(b'"') {
            return None;
        }
        let mut out = String::new();
        loop {
            // Copy each plain run in one piece. Quote, backslash and controls
            // are ASCII, so the run always ends on a character boundary.
            let start = self.at;
            while matches!(self.peek(), Some(c) if c >= b' ' && c != b'"' && c != b'\\') {
                self.at += 1;
            }
            room::fit(&mut out, self.at - start).ok()?;
            out.push_str(&self.text[start..self.at]);
            if self.eat(b'"') {
                return Some(out);
            }
            if !self.eat(b'\\') {
                return None;
            }
            let escape = self.peek()?;
            self.at += 1;
            out.push(match escape {
                b'"' => '"',
                b'\\' => '\\',
                b'/' => '/',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'u' => {
                    let mut code = self.hex()?;
                    if (0xd800..0xdc00).contains(&code) {
                        if !self.eat(b'\\') || !self.eat(b'u') {
                            return None;
                        }
                        let low = self.hex()?;
                        if !(0xdc00..0xe000).contains(&low) {
                            return None;
                        }
                        code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                    }
                    // A lone low surrogate is not a character.
                    char::from_u32(code)?
                }
                _ => return None,
            });
        }
    }

    fn hex(&mut self) -> Option<u32> {
        let digits = self.text.as_bytes().get(self.at..self.at + 4)?;
        let mut code = 0;
        for &d in digits {
            code = code * 16 + (d as char).to_digit(16)?;
        }
        self.at += 4;
        Some(code)
    }
}
