// Shared by the checker, interpreter and standalone Rust output.
use crate::gc::Shared;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt::{self, Write};

pub const TYPES: &[&str] = &[
    "int", "float", "bool", "null", "string", "list", "map", "money", "duration", "handle",
    "email", "uuid", "filePath",
];

pub const FIELDS: &[(&str, &str, &str)] = &[
    ("email", "local", "string"),
    ("email", "domain", "string"),
    ("handle", "name", "string"),
    ("uuid", "version", "int"),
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
];

pub const METHODS: &[(&str, &str, usize, &str)] = &[
    ("int", "abs", 0, "int"),
    ("float", "abs", 0, "float"),
    ("float", "round", 0, "float"),
    ("float", "floor", 0, "float"),
    ("float", "ceil", 0, "float"),
    ("string", "trim", 0, "string"),
    ("string", "upper", 0, "string"),
    ("string", "lower", 0, "string"),
    ("string", "startsWith", 1, "bool"),
    ("string", "endsWith", 1, "bool"),
    ("string", "contains", 1, "bool"),
    ("string", "split", 1, "list"),
    ("string", "replace", 2, "string"),
    ("string", "length", 0, "int"),
    ("email", "upper", 0, "string"),
    ("email", "lower", 0, "string"),
    ("email", "split", 1, "list"),
    ("email", "startsWith", 1, "bool"),
    ("email", "endsWith", 1, "bool"),
    ("email", "contains", 1, "bool"),
    ("handle", "upper", 0, "string"),
    ("handle", "startsWith", 1, "bool"),
    ("handle", "endsWith", 1, "bool"),
    ("handle", "contains", 1, "bool"),
    ("uuid", "upper", 0, "string"),
    ("uuid", "split", 1, "list"),
    ("uuid", "startsWith", 1, "bool"),
    ("uuid", "endsWith", 1, "bool"),
    ("uuid", "contains", 1, "bool"),
    ("list", "length", 0, "int"),
    ("list", "contains", 1, "bool"),
    ("list", "join", 1, "string"),
    ("list", "sum", 0, "any"),
    ("list", "first", 0, "any"),
    ("list", "last", 0, "any"),
    ("map", "keys", 0, "list"),
    ("map", "values", 0, "list"),
    ("map", "contains", 1, "bool"),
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

// Immutable UTF-8. Keep short strings in the space already required by
// a money value and share larger strings between locals, calls and lists.
const INLINE: usize = 22;

#[derive(Clone, Debug, PartialEq)]
pub struct Text(Storage);

#[derive(Clone, Debug, PartialEq)]
enum Storage {
    Inline(u8, [u8; INLINE]),
    Shared(std::rc::Rc<str>),
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        if s.len() > INLINE {
            return Self(Storage::Shared(s.into()));
        }
        let mut bytes = [0; INLINE];
        bytes[..s.len()].copy_from_slice(s.as_bytes());
        Self(Storage::Inline(s.len() as u8, bytes))
    }
}

impl From<String> for Text {
    fn from(s: String) -> Self {
        Self::from(s.as_str())
    }
}

impl Text {
    // A join copies whole pieces and validates the combined UTF-8 once.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        match &self.0 {
            Storage::Inline(len, bytes) => &bytes[..*len as usize],
            Storage::Shared(s) => s.as_bytes(),
        }
    }

    fn as_str(&self) -> &str {
        self
    }
}

impl std::ops::Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        match &self.0 {
            Storage::Inline(len, bytes) => std::str::from_utf8(&bytes[..*len as usize])
                .expect("inline text is copied from a complete str"),
            Storage::Shared(s) => s,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    Str(Text),
    List(Shared<Vec<Val>>),
    Map(Shared<BTreeMap<String, Val>>),
    Money(String, i64), // integer minor units
    Duration(i64),      // fixed milliseconds
    Handle(String),
    Email(String),
    Uuid(Text),
    Path(String),
}

type ValueResult = Result<Val, String>;
use Val::*;

const LIMIT: &str = "KS_VALUE_LIMIT";
const OVERFLOW: &str = "KS_OVERFLOW";
const ZERO: &str = "KS_DIV_ZERO";
pub(crate) const MAX_BYTES: usize = 1 << 20;
const MAX_ITEMS: usize = 10000;
const UNITS: &[(&str, i64)] = &[
    ("w", 604800000),
    ("d", 86400000),
    ("h", 3600000),
    ("m", 60000),
    ("s", 1000),
    ("ms", 1),
];

// A finite prototype catalogue. Never guess the precision of an unknown currency.
fn digits(code: &str) -> Result<u32, String> {
    match code {
        "JPY" | "KRW" | "XAU" | "XAG" | "XDR" | "XAF" | "XPF" | "XOF" | "VND" | "CLP" => Ok(0),
        "GBP" | "EUR" | "USD" | "CAD" | "AUD" | "NZD" | "INR" | "CHF" | "CNY" | "HKD" | "SGD"
        | "ZAR" | "MXN" | "BRL" | "PLN" | "SEK" | "DKK" | "NOK" | "AED" | "THB" | "CZK" | "XCD"
        | "BTN" => Ok(2),
        "KWD" | "BHD" | "OMR" | "JOD" | "TND" => Ok(3),
        _ => Err("KS_CURRENCY".into()),
    }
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
    Ok(Money(code, i64::try_from(minor).map_err(|_| OVERFLOW)?))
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
    if s.len() > MAX_BYTES.saturating_sub(to.len()) {
        return Err(LIMIT);
    }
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

// Track the current operand independently from the aggregate. Once the
// aggregate fills, validate the rest of this operand without copying it.
// A malformed or oversized operand must still win over a full join.
struct Renderer<'a, T> {
    out: &'a mut T,
    remaining: usize,
    overflowed: bool,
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

fn finite(n: f64) -> ValueResult {
    if n.is_finite() {
        Ok(Float(n))
    } else {
        Err(OVERFLOW.into())
    }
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
            Path(_) => "filePath",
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
        let ty = ty.strip_suffix('?').unwrap_or(ty);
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
            let checked = items
                .iter()
                .map(|v| v.clone().coerce(inner))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(List(Shared::new(checked)));
        }
        let ty = match ty {
            "text" => "string",
            "number" => "float",
            _ => ty,
        };
        if ty == "any" || ty == self.ty() {
            return Ok(self);
        }
        match (ty, self) {
            ("float", Int(n)) => Ok(Float(n as f64)),
            ("string", Uuid(s)) => Ok(Str(s)),
            ("string", v @ (Email(_) | Handle(_) | Path(_) | Money(..) | Duration(_))) => {
                Ok(Str(v.checked_text()?.into()))
            }
            (_, Str(s)) if s.len() > MAX_BYTES => Err(LIMIT.into()),
            ("uuid", Str(s)) => Ok(Uuid(uuid(s)?)),
            ("email", Str(s)) => {
                let e = crate::email::Email::parse(&s)?;
                Ok(Email(format!(
                    "{}@{}",
                    e.field("local").unwrap(),
                    e.field("domain").unwrap()
                )))
            }
            ("handle", Str(s)) => {
                let name = s.trim().strip_prefix('@').ok_or("KS_HANDLE")?;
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
                Ok(Handle(format!("@{}", name.to_ascii_lowercase())))
            }
            ("filePath", Str(s)) if !s.trim().is_empty() && !s.contains('\0') => {
                Ok(Path(s.to_string()))
            }
            ("money", Str(s)) => money(s.trim()),
            ("duration", Str(s)) => duration(s.trim()),
            ("duration", Int(n)) => Ok(Duration(n.checked_mul(1000).ok_or(OVERFLOW)?)),
            _ => Err("KS_TYPE".into()),
        }
    }

    pub fn text(&self) -> String {
        self.checked_text()
            .unwrap_or_else(|_| "<value exceeds limit>".into())
    }

    pub fn checked_text(&self) -> Result<String, String> {
        let mut out = String::new();
        self.append_text(&mut out, LIMIT)?;
        Ok(out)
    }

    pub(crate) fn append_text(
        &self,
        out: &mut impl TextOutput,
        aggregate_limit: &str,
    ) -> Result<(), String> {
        let mut target = Renderer {
            out,
            remaining: MAX_BYTES,
            overflowed: false,
        };
        self.render(&mut target, 0)?;
        if target.overflowed {
            return Err(aggregate_limit.into());
        }
        Ok(())
    }

    fn render(&self, out: &mut Renderer<'_, impl TextOutput>, depth: usize) -> Result<(), String> {
        if depth > 64 {
            return Err(LIMIT.into());
        }
        match self {
            Str(s) | Uuid(s) => out.push(s),
            Email(s) | Handle(s) | Path(s) => out.push(s),
            Bool(b) => out.push(if *b { "true" } else { "false" }),
            Null => out.push("null"),
            Int(n) => out.format(format_args!("{n}")),
            Float(n) => out.format(format_args!("{n}")),
            Money(code, n) => {
                let places = digits(code)? as usize;
                let scale = 10u64.pow(places as u32);
                let mag = n.unsigned_abs();
                let sign = if *n < 0 { "-" } else { "" };
                out.format(format_args!("{code} {sign}{}", mag / scale))?;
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
            List(xs) => {
                if xs.len() > MAX_ITEMS {
                    return Err(LIMIT.into());
                }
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
                if xs.len() > MAX_ITEMS {
                    return Err(LIMIT.into());
                }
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
            (Str(a), Str(b)) | (Uuid(a), Uuid(b)) => Some(a.cmp(b)),
            (Str(_), Uuid(_)) => self.clone().coerce("uuid").ok()?.compare(r),
            (Uuid(_), Str(_)) => r.compare(self).map(Ordering::reverse),
            (Email(a), Email(b)) | (Handle(a), Handle(b)) | (Path(a), Path(b)) => Some(a.cmp(b)),
            _ => None,
        }
    }

    fn equals(&self, r: &Self) -> bool {
        match (self, r) {
            (Str(_), Email(_) | Handle(_) | Uuid(_) | Money(..) | Path(_) | Duration(_)) => {
                self.clone().coerce(r.ty()).as_ref() == Ok(r)
            }
            (_, Str(_)) if !matches!(self, Str(_)) => r.equals(self),
            (Int(_), Float(_)) | (Float(_), Int(_)) => self.compare(r) == Some(Ordering::Equal),
            _ => self == r,
        }
    }

    pub fn binary(self, op: &str, right: Self) -> ValueResult {
        match op {
            "==" | "!=" | "===" | "!==" => {
                let eq = if op.len() == 3 {
                    self == right
                } else {
                    self.equals(&right)
                };
                return Ok(Bool(eq != op.starts_with('!')));
            }
            "<" | ">" | "<=" | ">=" => {
                let cmp = self.compare(&right).ok_or("KS_COMPARE")?;
                return Ok(Bool(match op {
                    "<" => cmp.is_lt(),
                    ">" => cmp.is_gt(),
                    "<=" => cmp.is_le(),
                    _ => cmp.is_ge(),
                }));
            }
            "??" => return Ok(if self == Null { right } else { self }),
            "in" => return right.method("contains", vec![self]),
            "+" if matches!(self, Str(_)) || matches!(right, Str(_)) => {
                let mut s = self.checked_text()?;
                right.append_text(&mut s, LIMIT)?;
                return Ok(Str(s.into()));
            }
            _ => {}
        }
        match (self, op, right) {
            (Bool(a), "and" | "&&", Bool(b)) => Ok(Bool(a && b)),
            (Bool(a), "or" | "||", Bool(b)) => Ok(Bool(a || b)),
            (Int(a), ".." | "..=", Int(b)) => {
                let count = a.abs_diff(b).saturating_add(u64::from(op == "..="));
                if count > MAX_ITEMS as u64 {
                    return Err(LIMIT.into());
                }
                Ok(List(Shared::new(
                    (0..count as i64)
                        .map(|i| Int(if a <= b { a + i } else { a - i }))
                        .collect(),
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
            (Int(a), "**", Int(b)) if b >= 0 => Ok(Int(a
                .checked_pow(b.try_into().map_err(|_| OVERFLOW)?)
                .ok_or(OVERFLOW)?)),
            (a @ (Int(_) | Float(_)), _, b @ (Int(_) | Float(_))) => {
                let Float(a) = a.coerce("float")? else {
                    unreachable!()
                };
                let Float(b) = b.coerce("float")? else {
                    unreachable!()
                };
                finite(match op {
                    "/" | "%" if b == 0.0 => return Err(ZERO.into()),
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => a / b,
                    "%" => a % b,
                    "**" => a.powf(b),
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
                    "/" => Int(a).binary("/", Int(b)),
                    _ => Err("KS_OPERATOR".into()),
                }
            }
            (Duration(a), "/", Duration(b)) => Int(a).binary("/", Int(b)),
            (Duration(a), "+" | "-" | "%", Duration(b)) => {
                let Int(n) = Int(a).binary(op, Int(b))? else {
                    unreachable!()
                };
                Ok(Duration(n))
            }
            (f @ (Int(_) | Float(_)), "*", v @ (Money(..) | Duration(_))) => v.binary("*", f),
            (v @ (Money(..) | Duration(_)), "*" | "/", f @ (Int(_) | Float(_))) => {
                let (mut n, mut d) = decimal(f.text().trim_start_matches('-'))?;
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
            (Email(s), "domain" | "local") => {
                let (local, domain) = s.split_once('@').ok_or("KS_EMAIL")?;
                Ok(Str(if name == "local" { local } else { domain }.into()))
            }
            (Handle(s), "name") => Ok(Str(s.trim_start_matches('@').into())),
            (Uuid(s), "version") => s
                .as_bytes()
                .get(14)
                .and_then(|&b| char::from(b).to_digit(16))
                .map(|version| Int(version.into()))
                .ok_or_else(|| "KS_UUID".into()),
            (Money(c, _), "currency") => Ok(Str(c.as_str().into())),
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
            (Str(s), "length") => Ok(Int(s.chars().count() as i64)),
            (List(xs), "length") => Ok(Int(xs.len() as i64)),
            (Map(xs), k) if xs.contains_key(k) => Ok(xs[k].clone()),
            (Map(xs), "length") => Ok(Int(xs.len() as i64)),
            _ => Err("KS_FIELD".into()),
        }
    }

    pub fn index(&self, idx: &Self) -> ValueResult {
        match (self, idx) {
            (List(xs), Int(n)) => xs
                .get(usize::try_from(*n).map_err(|_| "KS_INDEX")?)
                .cloned(),
            (Str(s), Int(n)) => s
                .chars()
                .nth(usize::try_from(*n).map_err(|_| "KS_INDEX")?)
                .map(|c| Str(c.to_string().into())),
            (Map(xs), Str(k)) => xs.get(k.as_str()).cloned(),
            _ => None,
        }
        .ok_or_else(|| "KS_INDEX".into())
    }

    pub fn method(self, name: &str, args: Vec<Self>) -> ValueResult {
        if !METHODS
            .iter()
            .any(|&(ty, m, n, _)| ty == self.ty() && m == name && args.len() == n)
        {
            return Err("KS_METHOD".into());
        }
        match (self, name, args.as_slice()) {
            (Uuid(s), "toString", _) => Ok(Str(s)),
            (v, "toString", _) => Ok(Str(v.checked_text()?.into())),
            (v, "length", _) => v.field("length"),
            (Int(n), "abs", _) => Ok(Int(n.checked_abs().ok_or(OVERFLOW)?)),
            (Float(n), "abs", _) => finite(n.abs()),
            (Float(n), "round", _) => finite(n.round()),
            (Float(n), "floor", _) => finite(n.floor()),
            (Float(n), "ceil", _) => finite(n.ceil()),
            (Email(s) | Handle(s), _, _) => Str(s.into()).method(name, args),
            (Uuid(s), _, _) => Str(s).method(name, args),
            (Str(s), "trim", _) => Ok(Str(s.trim().into())),
            (Str(s), "upper" | "lower", _) => {
                let out = if name == "upper" {
                    s.to_uppercase()
                } else {
                    s.to_lowercase()
                };
                if out.len() > MAX_BYTES {
                    return Err(LIMIT.into());
                }
                Ok(Str(out.into()))
            }
            (Str(s), "startsWith", [Str(t)]) => Ok(Bool(s.starts_with(t.as_str()))),
            (Str(s), "endsWith", [Str(t)]) => Ok(Bool(s.ends_with(t.as_str()))),
            (Str(s), "contains", [Str(t)]) => Ok(Bool(s.contains(t.as_str()))),
            (Str(s), "split", [Str(t)]) => {
                let v: Vec<_> = s
                    .split(t.as_str())
                    .take(MAX_ITEMS + 1)
                    .map(|s| Str(s.into()))
                    .collect();
                if v.len() > MAX_ITEMS {
                    return Err(LIMIT.into());
                }
                Ok(List(Shared::new(v)))
            }
            (Str(s), "replace", [Str(from), Str(to)]) => {
                let mut out = String::new();
                for (i, item) in s.split(from.as_str()).enumerate() {
                    if i > 0 {
                        append(&mut out, to)?;
                    }
                    append(&mut out, item)?;
                }
                Ok(Str(out.into()))
            }
            (List(xs), "contains", [x]) => Ok(Bool(xs.iter().any(|item| item.equals(x)))),
            (List(xs), "first", _) => Ok(xs.first().cloned().unwrap_or(Null)),
            (List(xs), "last", _) => Ok(xs.last().cloned().unwrap_or(Null)),
            (List(xs), "sum", _) => {
                let mut iter = xs.iter().cloned();
                let start = iter.next().unwrap_or(Int(0));
                iter.try_fold(start, |a, b| a.binary("+", b))
            }
            (List(xs), "join", [Str(sep)]) => {
                let mut out = String::new();
                for (i, item) in xs.iter().enumerate() {
                    if i > 0 {
                        append(&mut out, sep)?;
                    }
                    item.append_text(&mut out, LIMIT)?;
                }
                Ok(Str(out.into()))
            }
            (Map(xs), "keys", _) => Ok(List(Shared::new(
                xs.keys().map(|k| Str(k.as_str().into())).collect(),
            ))),
            (Map(xs), "values", _) => Ok(List(Shared::new(xs.values().cloned().collect()))),
            (Map(xs), "contains", [Str(k)]) => Ok(Bool(xs.contains_key(k.as_str()))),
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
                v.binary(if name == "add" { "+" } else { "-" }, other.clone())
            }
            _ => Err("KS_ARGUMENT".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_keeps_minor_units() {
        let price = Val::literal("GBP19.99").unwrap();
        assert_eq!(
            price.clone().binary("*", Int(3)).unwrap().text(),
            "GBP 59.97"
        );
        let half = price
            .clone()
            .unary("-")
            .unwrap()
            .binary("/", Int(2))
            .unwrap();
        assert_eq!(half.text(), "GBP -10.00");
        let shares = price.clone().method("split", vec![Int(3)]).unwrap();
        assert_eq!(shares.method("sum", vec![]).unwrap(), price);
        assert!(price.binary("+", Val::literal("EUR1").unwrap()).is_err());
        assert_eq!(Val::literal("JPY124").unwrap().text(), "JPY 124");
        for invalid in [
            "JPY1.2",
            "BAD1",
            "GBP1.005",
            "GBP1.",
            "GBP92233720368547758.08",
        ] {
            assert!(Val::literal(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn durations_normalize_and_check_precision() {
        let total = Val::literal("5m")
            .unwrap()
            .binary("+", Val::literal("30s").unwrap())
            .unwrap();
        assert_eq!(total.text(), "5m30s");
        assert_eq!(total.field("minutes"), Ok(Float(5.5)));
        assert_eq!(total.binary("==", Str("330s".into())), Ok(Bool(true)));
        assert_eq!(
            Val::literal("1h30m").unwrap().field("seconds"),
            Ok(Float(5400.0))
        );
        for invalid in ["1xs", "0.0001s", "9223372036854775808ms", "1.2.3s"] {
            assert!(Val::literal(invalid).is_err());
        }
    }

    #[test]
    fn normalized_names_compare_as_text() {
        let address = Str(" Joan@ExAmple.com ".into()).coerce("email").unwrap();
        assert_eq!(address.field("local"), Ok(Str("Joan".into())));
        assert_eq!(address.field("domain"), Ok(Str("example.com".into())));
        assert_eq!(
            address.binary("==", Str("Joan@EXAMPLE.com".into())),
            Ok(Bool(true))
        );
        let h = Val::literal("@Joan").unwrap();
        assert_eq!(h.field("name"), Ok(Str("joan".into())));
        assert_eq!(h.clone().method("upper", vec![]), Ok(Str("@JOAN".into())));
        assert!(h.method("trim", vec![]).is_err());
        for invalid in ["@-joan", "@a..b", "@", "@bad#"] {
            assert!(Val::literal(invalid).is_err());
        }
    }

    #[test]
    fn uuid_checks_version_and_variant_and_reuses_canonical_text() {
        #[cfg(target_arch = "x86_64")]
        assert!(size_of::<Val>() <= 32);
        for version in 1..=8 {
            for variant in ["8", "9", "a", "b"] {
                let canonical = format!("3f2a8c1e-9b7d-{version}c2a-{variant}e1f-0a9b8c7d6e5f");
                let raw = Text::from(canonical.as_str());
                let id = Str(raw.clone()).coerce("uuid").unwrap();
                assert_eq!(id.field("version"), Ok(Int(version)));
                let urn = format!(" urn:uuid:{{{canonical}}} ");
                assert_eq!(Str(urn.into()).coerce("uuid"), Ok(id.clone()));
                let Str(text) = id.coerce("string").unwrap() else {
                    panic!("expected string");
                };
                assert_eq!(text.as_ptr(), raw.as_ptr());
            }
        }
        let nil = Str("00000000000000000000000000000000".into())
            .coerce("uuid")
            .unwrap();
        assert_eq!(nil.binary("<", Str("bad".into())), Err("KS_COMPARE".into()));
        assert_eq!(Int(0).coerce("uuid"), Err("KS_TYPE".into()));
    }

    #[test]
    fn arithmetic_errors_are_checked() {
        for result in [
            Int(i64::MAX).binary("+", Int(1)),
            Int(i64::MIN).binary("%", Int(-1)),
            Int(i64::MIN).unary("-"),
            Int(1).binary("/", Int(0)),
            Int(2).binary("**", Int(100)),
            Float(f64::MAX).binary("*", Float(2.0)),
            Duration(i64::MIN).binary("/", Int(-1)),
            Duration(i64::MAX).binary("*", Int(2)),
        ] {
            assert!(result.is_err());
        }
        assert_eq!(
            Int(9007199254740993).binary(">", Float(9007199254740992.)),
            Ok(Bool(true))
        );
    }

    #[test]
    fn immutable_text_preserves_unicode_and_shares_large_copies() {
        for len in [INLINE - 1, INLINE, INLINE + 1, 128, 129, 8192] {
            let source = "x".repeat(len - 4) + "🦀";
            let text = Text::from(source.as_str());
            let copy = text.clone();
            assert_eq!(text, Text::from(source.clone()));
            assert_eq!(copy.as_str(), source);
            if len > INLINE {
                assert_eq!(text.as_ptr(), copy.as_ptr());
            }
            assert_eq!(Str(text).field("length"), Ok(Int((len - 3) as i64)));
        }
        assert_eq!(
            Str("a".into()).binary("<", Str("z".repeat(50).into())),
            Ok(Bool(true))
        );
    }

    #[test]
    fn unicode_and_limits() {
        let s = Str("a🧭".into());
        assert_eq!(s.field("length"), Ok(Int(2)));
        assert_eq!(s.index(&Int(1)), Ok(Str("🧭".into())));
        assert!(s.index(&Int(-1)).is_err());
        assert!(Int(i64::MIN).binary("..=", Int(i64::MAX)).is_err());
        assert!(
            Str("aa".into())
                .method(
                    "replace",
                    vec![Str("a".into()), Str("x".repeat(MAX_BYTES).into())]
                )
                .is_err()
        );
        let mut nested = Null;
        for _ in 0..65 {
            nested = List(Shared::new(vec![nested]));
        }
        assert_eq!(nested.checked_text(), Err(LIMIT.into()));
    }
}
