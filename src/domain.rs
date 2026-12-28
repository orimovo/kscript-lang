// Checked, pure domain values. Neither backend resolves names or opens sockets.
use crate::{
    gc::Shared,
    regex::Regex,
    values::{MAX_BYTES, Text, Val, table},
    version::Version,
};
use std::{
    cmp::Ordering,
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    rc::Rc,
};

pub const TYPES: &[&str] = &[
    "ip", "cidr", "mac", "port", "semver", "hex", "slug", "regex", "date", "datetime", "decimal",
];
pub const METHODS: &[(&str, &str, usize, &str)] = &[
    ("ip", "in", 1, "bool"),
    ("cidr", "contains", 1, "bool"),
    ("hex", "toNumber", 0, "int"),
    ("semver", "bump", 1, "semver"),
    ("semver", "compare", 1, "int"),
    ("decimal", "round", 1, "decimal"),
    ("decimal", "toFloat", 0, "float"),
    ("semver", "satisfies", 1, "bool"),
    ("date", "isPast", 0, "bool"),
    ("date", "isToday", 0, "bool"),
    ("date", "isFuture", 0, "bool"),
    ("datetime", "isPast", 0, "bool"),
    ("datetime", "isToday", 0, "bool"),
    ("datetime", "isFuture", 0, "bool"),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Domain {
    Ip(IpAddr),
    Cidr(IpAddr, u8),
    Mac([u8; 6]),
    Port(u16),
    Semver(Rc<Version>),
    Hex(Rc<str>),
    Slug(Rc<str>),
    Regex(Rc<Regex>),
    /// A day of the calendar, `2026-12-25`.
    Date(Rc<str>),
    /// A moment in UTC, `2026-12-25T10:00:00Z`. Both are one width, so text order is time order.
    DateTime(Rc<str>),
    /// An exact number of base 10. Behind a pointer, so no value grows.
    Decimal(Rc<Decimal>),
}

/// `units` divided by ten `scale` times. No zero ends the digits after the
/// point, so two equal numbers are written alike.
#[derive(Debug, PartialEq)]
pub struct Decimal {
    units: i128,
    scale: u32,
}

/// The most digits after the point, and the largest number of units.
const PLACES: u32 = 18;
const UNITS: i128 = 10_i128.pow(34);

impl Decimal {
    fn pow(n: u32) -> Result<i128, &'static str> {
        10_i128.checked_pow(n).ok_or("KS_OVERFLOW")
    }

    /// `units` at `scale`, rounded to `places` digits, half away from zero.
    fn at(mut units: i128, mut scale: u32, places: u32) -> Result<Self, &'static str> {
        if scale > places {
            let by = Self::pow(scale - places)?;
            let rest = (units % by).unsigned_abs();
            let up = rest >= by.unsigned_abs().div_ceil(2);
            units = units / by + if up { units.signum() } else { 0 };
            scale = places;
        }
        while scale > 0 && units % 10 == 0 {
            units /= 10;
            scale -= 1;
        }
        if units.unsigned_abs() >= UNITS.unsigned_abs() {
            return Err("KS_OVERFLOW");
        }
        Ok(Self { units, scale })
    }

    /// `-12.50`: digits, with a point between them or none.
    fn parse(text: &str) -> Result<Self, &'static str> {
        let (sign, digits) = match text.strip_prefix('-') {
            Some(digits) => (-1, digits),
            None => (1, text),
        };
        let (whole, part) = match digits.split_once('.') {
            Some((_, "")) => return Err("KS_DECIMAL"),
            Some(parts) => parts,
            None => (digits, ""),
        };
        let all = |part: &str| part.bytes().all(|c| c.is_ascii_digit());
        if whole.is_empty() || !all(whole) || !all(part) {
            return Err("KS_DECIMAL");
        }
        if part.len() > PLACES as usize || whole.len() + part.len() > 34 {
            return Err("KS_OVERFLOW");
        }
        let mut units: i128 = 0;
        for c in whole.bytes().chain(part.bytes()) {
            units = units * 10 + i128::from(c - b'0');
        }
        Self::at(sign * units, part.len() as u32, PLACES)
    }

    /// Both as units of the finer scale.
    fn level(&self, other: &Self) -> Result<(i128, i128, u32), &'static str> {
        let scale = self.scale.max(other.scale);
        let of = |n: &Self| {
            n.units
                .checked_mul(Self::pow(scale - n.scale)?)
                .ok_or("KS_OVERFLOW")
        };
        Ok((of(self)?, of(other)?, scale))
    }

    /// Exact, but for a quotient that does not end, which is rounded at the
    /// last place.
    fn apply(&self, op: &str, other: &Self) -> Result<Self, &'static str> {
        match op {
            "+" | "-" | "%" => {
                let (a, b, scale) = self.level(other)?;
                let units = match op {
                    "+" => a.checked_add(b),
                    "-" => a.checked_sub(b),
                    _ if b == 0 => return Err("KS_DIV_ZERO"),
                    _ => a.checked_rem(b),
                };
                Self::at(units.ok_or("KS_OVERFLOW")?, scale, PLACES)
            }
            "*" => {
                let units = self.units.checked_mul(other.units).ok_or("KS_OVERFLOW")?;
                Self::at(units, self.scale + other.scale, PLACES)
            }
            "/" => {
                let (a, b, _) = self.level(other)?;
                if b == 0 {
                    return Err("KS_DIV_ZERO");
                }
                let (mut units, mut rest, mut scale) = (a / b, a % b, 0);
                while rest != 0
                    && scale <= PLACES
                    && units.unsigned_abs() < UNITS.unsigned_abs() / 10
                {
                    // A divisor near the widest number leaves no room for
                    // the next digit.
                    rest = rest.checked_mul(10).ok_or("KS_OVERFLOW")?;
                    units = units * 10 + rest / b;
                    rest %= b;
                    scale += 1;
                }
                Self::at(units, scale, PLACES)
            }
            _ => Err("KS_OPERATOR"),
        }
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scale = self.scale as usize;
        let digits = format!("{:0width$}", self.units.unsigned_abs(), width = scale + 1);
        let (whole, part) = digits.split_at(digits.len() - scale);
        let sign = if self.units < 0 { "-" } else { "" };
        let point = if scale > 0 { "." } else { "" };
        write!(out, "{sign}{whole}{point}{part}")
    }
}

/// The sum, product and so on of two decimals, or of a decimal and a whole
/// number. A `float` is not exact, so it takes part in none.
pub(crate) fn decimal_arithmetic(left: &Val, op: &str, right: &Val) -> Option<ValueResult> {
    let of = |value: &Val| match value {
        Native(Domain::Decimal(n)) => Some((**n).level(n).map(|_| (n.units, n.scale))),
        Int(n) => Some(Ok((i128::from(*n), 0))),
        _ => None,
    };
    if !matches!(left, Native(Domain::Decimal(_))) && !matches!(right, Native(Domain::Decimal(_))) {
        return None;
    }
    let (a, b) = (of(left)?, of(right)?);
    let made = a.and_then(|(units, scale)| {
        let (other, places) = b?;
        let other = Decimal {
            units: other,
            scale: places,
        };
        Decimal { units, scale }.apply(op, &other)
    });
    let made = made.map(|n| Native(Domain::Decimal(Rc::new(n))));
    Some(made.map_err(String::from))
}

use Domain::*;
use Val::{Bool, Int, Native, Str};
type ValueResult = Result<Val, String>;

fn ip(s: &str) -> Result<IpAddr, &'static str> {
    let inner = s
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(s);
    inner.parse().map_err(|_| "KS_IP")
}

fn width(addr: IpAddr) -> u8 {
    if addr.is_ipv4() { 32 } else { 128 }
}

fn bits(addr: IpAddr) -> u128 {
    match addr {
        IpAddr::V4(a) => u32::from(a) as u128,
        IpAddr::V6(a) => u128::from(a),
    }
}

fn address(model: IpAddr, n: u128) -> Result<IpAddr, &'static str> {
    if model.is_ipv4() {
        Ok(IpAddr::V4(Ipv4Addr::from(
            u32::try_from(n).map_err(|_| "KS_OVERFLOW")?,
        )))
    } else {
        Ok(IpAddr::V6(Ipv6Addr::from(n)))
    }
}
fn host_mask(ip: IpAddr, prefix: u8) -> u128 {
    // /0 on IPv6 spans 128 bits, /32 and /128 have no host bits.
    u128::MAX
        .checked_shr(128 - u32::from(width(ip) - prefix))
        .unwrap_or(0)
}
fn inside(ip: IpAddr, network: IpAddr, prefix: u8) -> bool {
    width(ip) == width(network) && bits(ip) & !host_mask(network, prefix) == bits(network)
}
/// Whether a connection to this address stays on this machine or a network of
/// its own. An IPv4 address written as IPv6 reaches the IPv4 one, and `0.0.0.0`
/// and `::` reach this machine.
fn private(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    ip.is_loopback()
        || ip.is_unspecified()
        || match ip {
            IpAddr::V4(v) => {
                v.is_private() || v.is_link_local() || matches!(v.octets(), [100, 64..=127, _, _])
            }
            IpAddr::V6(v) => {
                v.is_unique_local()
                    || v.is_unicast_link_local()
                    || v.segments()[0] & 0xffc0 == 0xfec0
            }
        }
}

// The one or two digits at a place of a date or time.
fn two(s: &str, at: usize) -> Option<u32> {
    let part = s.get(at..at + 2)?;
    part.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| part.parse().ok())?
}

fn month_length(year: u32, month: u32) -> u32 {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `YYYY-MM-DD`, of a day that exists from the year 1.
fn day(s: &str) -> Option<(u32, u32, u32)> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let year = two(s, 0)? * 100 + two(s, 2)?;
    let (month, day) = (two(s, 5)?, two(s, 8)?);
    (year > 0 && (1..=12).contains(&month) && (1..=month_length(year, month)).contains(&day))
        .then_some((year, month, day))
}

/// A moment as RFC 3339 writes it, moved to UTC. A fraction of a second is left out.
fn moment(s: &str) -> Option<String> {
    let (year, month, date) = day(s.get(..10)?)?;
    let b = s.as_bytes();
    if !matches!(b.get(10), Some(b'T' | b't' | b' ')) || b.get(13) != Some(&b':') {
        return None;
    }
    let (hour, minute) = (two(s, 11)?, two(s, 14)?);
    let mut at = 16;
    let mut second = 0;
    if b.get(at) == Some(&b':') {
        second = two(s, at + 1)?;
        at += 3;
        if b.get(at) == Some(&b'.') {
            let digits = b[at + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if digits == 0 {
                return None;
            }
            at += digits + 1;
        }
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Minutes to take away to reach UTC.
    let offset: i32 = match b.get(at..)? {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let (hours, minutes) = (two(s, at + 1)?, two(s, at + 4)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let ahead = (hours * 60 + minutes) as i32;
            if *sign == b'+' { ahead } else { -ahead }
        }
        _ => return None,
    };
    let minutes = i64::from((hour * 60 + minute) as i32 - offset);
    let at = (days(year.into(), month, date) * 1440 + minutes) * 60 + i64::from(second);
    text_at(at)
}

/// Days from 1970 to this one. Years start in March here, so a leap day comes
/// last.
fn days(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = i64::from((153 * ((month + 9) % 12) + 2) / 5 + day) - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// Year, month and day of a number of days since 1970.
pub(crate) fn civil(day: i64) -> (i64, i64, i64) {
    let day = day + 719_468;
    let (era, day) = (day.div_euclid(146_097), day.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let number = rest - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (era * 400 + year + i64::from(month <= 2), month, number)
}

/// The moment so many seconds after 1970 began, in the years 1 to 9999.
fn text_at(seconds: i64) -> Option<String> {
    let (year, month, date) = civil(seconds.div_euclid(86_400));
    let rest = seconds.rem_euclid(86_400);
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    (1..=9999)
        .contains(&year)
        .then(|| format!("{year:04}-{month:02}-{date:02}T{hour:02}:{minute:02}:{second:02}Z"))
}

/// Seconds from 1970 to a day or a moment. Its text was checked when it was made.
fn seconds(text: &str) -> Option<i64> {
    let (year, month, date) = day(text.get(..10)?)?;
    let of_day = match text.len() {
        10 => 0,
        _ => two(text, 11)? * 3600 + two(text, 14)? * 60 + two(text, 17)?,
    };
    Some(days(year.into(), month, date) * 86_400 + i64::from(of_day))
}

const DAY: i64 = 86_400_000;

/// `due + 7d`, `at - 90m`, and what lies between two of a kind.
pub(crate) fn time_arithmetic(left: &Val, op: &str, right: &Val) -> Option<ValueResult> {
    let (at, by) = match (left, op, right) {
        (Native(at @ (Date(_) | DateTime(_))), "+", Val::Duration(by))
        | (Val::Duration(by), "+", Native(at @ (Date(_) | DateTime(_)))) => (at, Some(*by)),
        (Native(at @ (Date(_) | DateTime(_))), "-", Val::Duration(by)) => (at, by.checked_neg()),
        (Native(Date(a)), "-", Native(Date(b)))
        | (Native(DateTime(a)), "-", Native(DateTime(b))) => {
            let between = seconds(a).zip(seconds(b)).map(|(a, b)| (a - b) * 1000);
            return Some(between.map(Val::Duration).ok_or_else(|| "KS_TYPE".into()));
        }
        _ => return None,
    };
    Some(moved(at, by).map(Native).map_err(String::from))
}

/// A day moves by whole days. A moment holds whole seconds.
fn moved(at: &Domain, by: Option<i64>) -> Result<Domain, &'static str> {
    let (text, code) = match at {
        DateTime(text) => (text, "KS_DATETIME"),
        Date(text) => (text, "KS_DATE"),
        _ => return Err("KS_TYPE"),
    };
    let by = by.ok_or(code)?;
    if matches!(at, Date(_)) && by % DAY != 0 {
        return Err("KS_DAYS");
    }
    let found = seconds(text).and_then(|from| text_at(from + by.div_euclid(1000)));
    let found = found.ok_or(code)?;
    Ok(match at {
        Date(_) => Date(found[..10].into()),
        _ => DateTime(found.into()),
    })
}

/// What `#date`, `#datetime`, `#isPast` and its like give. The compiler reads
/// the clock for them, in milliseconds. A day is one of UTC.
fn beside(receiver: &Val, name: &str, args: &[Val]) -> Option<ValueResult> {
    let at = |ms: i64| text_at(ms.div_euclid(1000)).ok_or("KS_DATETIME");
    let made = match (receiver, name, args) {
        (Int(ms), "#date", []) => at(*ms).map(|text| Native(Date(text[..10].into()))),
        (Int(ms), "#datetime", []) => at(*ms).map(|text| Native(DateTime(text.into()))),
        (Native(Date(text) | DateTime(text)), "#isPast" | "#isToday" | "#isFuture", [Int(ms)]) => {
            at(*ms).map(|now| {
                // One width each, so the order of the text is that of time.
                Bool(match name {
                    "#isPast" => **text < now[..text.len()],
                    "#isFuture" => **text > now[..text.len()],
                    _ => text[..10] == now[..10],
                })
            })
        }
        _ => return None,
    };
    Some(made.map_err(String::from))
}

impl fmt::Display for Domain {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ip(ip) => write!(out, "{ip}"),
            Cidr(net, prefix) => write!(out, "{net}/{prefix}"),
            Mac([a, b, c, d, e, f]) => {
                write!(out, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}")
            }
            Port(port) => write!(out, "{port}"),
            Hex(text) | Slug(text) | Date(text) | DateTime(text) => out.write_str(text),
            Semver(version) => out.write_str(&version.text),
            Self::Regex(regex) => out.write_str(&regex.text()),
            Self::Decimal(n) => n.fmt(out),
        }
    }
}

impl Domain {
    pub fn parse(kind: &str, input: &str) -> Result<Self, &'static str> {
        let s = input.trim();
        match kind {
            "decimal" => Ok(Self::Decimal(Rc::new(Decimal::parse(s)?))),
            "ip" => Ok(Ip(ip(s)?)),
            "cidr" => {
                let (raw, n) = s.split_once('/').ok_or("KS_CIDR")?;
                let addr = ip(raw).map_err(|_| "KS_CIDR")?;
                let prefix = n.parse::<u8>().map_err(|_| "KS_CIDR")?;
                if !n.bytes().all(|c| c.is_ascii_digit()) || prefix > width(addr) {
                    return Err("KS_CIDR");
                }
                Ok(Cidr(
                    address(addr, bits(addr) & !host_mask(addr, prefix))?,
                    prefix,
                ))
            }
            "port" => {
                if !s.bytes().all(|c| c.is_ascii_digit()) {
                    return Err("KS_PORT");
                }
                Self::port(s.parse().map_err(|_| "KS_PORT")?)
            }
            "mac" => {
                let mut bytes = [0u8; 6];
                let mut digits = 0;
                for c in s.bytes().filter(|c| !matches!(c, b':' | b'-' | b'.')) {
                    let x = bytes.get_mut(digits / 2).ok_or("KS_MAC")?;
                    *x = (*x << 4) | char::from(c).to_digit(16).ok_or("KS_MAC")? as u8;
                    digits += 1;
                }
                if digits != 12 {
                    return Err("KS_MAC");
                }
                Ok(Mac(bytes))
            }
            "hex" => {
                let s = s
                    .strip_prefix("0x")
                    .or_else(|| s.strip_prefix("0X"))
                    .unwrap_or(s);
                if s.is_empty() || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Err("KS_HEX");
                }
                Ok(Hex(s.to_ascii_lowercase().into()))
            }
            "slug" => {
                if !s.split('-').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                }) {
                    return Err("KS_SLUG");
                }
                Ok(Slug(s.into()))
            }
            "date" => {
                day(s).ok_or("KS_DATE")?;
                Ok(Date(s.into()))
            }
            "datetime" => Ok(DateTime(moment(s).ok_or("KS_DATETIME")?.into())),
            "semver" => Ok(Semver(Rc::new(Version::parse(s)?))),
            "regex" => {
                let made = crate::regex::parse(s).ok_or("KS_REGEX")?;
                Ok(Self::Regex(Rc::new(made)))
            }
            _ => Err("KS_TYPE"),
        }
    }

    pub fn port(n: i64) -> Result<Self, &'static str> {
        if (1..=65535).contains(&n) {
            Ok(Port(n as u16))
        } else {
            Err("KS_PORT")
        }
    }

    pub fn ty(&self) -> &'static str {
        match self {
            Ip(_) => "ip",
            Cidr(..) => "cidr",
            Mac(_) => "mac",
            Port(_) => "port",
            Hex(_) => "hex",
            Slug(_) => "slug",
            Date(_) => "date",
            DateTime(_) => "datetime",
            Self::Decimal(_) => "decimal",
            Semver(_) => "semver",
            Self::Regex(_) => "regex",
        }
    }

    pub fn text(&self) -> Text {
        match self {
            Hex(text) | Slug(text) | Date(text) | DateTime(text) => text.as_ref().into(),
            Semver(version) => version.text.as_str().into(),
            _ => self.to_string().into(),
        }
    }

    pub fn compare(&self, r: &Self) -> Option<Ordering> {
        Some(match (self, r) {
            (Ip(a), Ip(b)) => a.cmp(b),
            (Cidr(a, x), Cidr(b, y)) => (a, x).cmp(&(b, y)),
            (Port(a), Port(b)) => a.cmp(b),
            (Mac(a), Mac(b)) => a.cmp(b),
            (Hex(a), Hex(b))
            | (Slug(a), Slug(b))
            | (Date(a), Date(b))
            | (DateTime(a), DateTime(b)) => a.cmp(b),
            (Semver(a), Semver(b)) => a.compare(b),
            (Self::Decimal(a), Self::Decimal(b)) => {
                let (a, b, _) = a.level(b).ok()?;
                a.cmp(&b)
            }
            _ => return None,
        })
    }

    pub fn field(&self, name: &str) -> ValueResult {
        Ok(match (self, name) {
            (Ip(a), "version") => Int(if a.is_ipv4() { 4 } else { 6 }),
            (Ip(a), "isLoopback") => Bool(a.to_canonical().is_loopback()),
            (Ip(a), "isPrivate") => Bool(private(*a)),
            (Cidr(net, _), "network") => Native(Ip(*net)),
            (Cidr(net, n), "last") => Native(Ip(address(*net, bits(*net) | host_mask(*net, *n))?)),
            (Cidr(_, n), "prefix") => Int((*n).into()),
            (Cidr(net, n), "size") => {
                let power = width(*net) - n;
                if power < 63 {
                    Int(1i64 << power)
                } else {
                    Val::Float(2_f64.powi(power.into()))
                }
            }
            (Hex(s), "bytes") => Int(s.len().div_ceil(2) as i64),
            (Slug(s), "words") => {
                let mut words = Vec::new();
                for word in s.split('-') {
                    crate::room::keep(&mut words, Str(word.into()))?;
                }
                Val::List(Shared::new(words))
            }
            (Date(s) | DateTime(s), "year") => Int(s[..4].parse().map_err(|_| "KS_DATE")?),
            (Date(s) | DateTime(s), "month") => Int(two(s, 5).ok_or("KS_DATE")?.into()),
            (Date(s) | DateTime(s), "day") => Int(two(s, 8).ok_or("KS_DATE")?.into()),
            (DateTime(s), "hour") => Int(two(s, 11).ok_or("KS_DATETIME")?.into()),
            (DateTime(s), "minute") => Int(two(s, 14).ok_or("KS_DATETIME")?.into()),
            (DateTime(s), "second") => Int(two(s, 17).ok_or("KS_DATETIME")?.into()),
            (DateTime(s), "date") => Native(Date(s[..10].into())),
            (Semver(v), "major") => Int(v.parts[0]),
            (Semver(v), "minor") => Int(v.parts[1]),
            (Semver(v), "patch") => Int(v.parts[2]),
            (Semver(v), "prerelease") => Str(v.pre.as_str().into()),
            (Self::Regex(r), "pattern") => Str(r.pattern.as_str().into()),
            (Self::Regex(r), "flags") => Str(r.flags.as_str().into()),
            _ => return Err("KS_FIELD".into()),
        })
    }

    pub fn offset(ip: IpAddr, n: i128) -> ValueResult {
        let next = bits(ip).checked_add_signed(n).ok_or("KS_OVERFLOW")?;
        Ok(Native(Ip(address(ip, next)?)))
    }
    pub fn distance(a: IpAddr, b: IpAddr) -> ValueResult {
        if width(a) != width(b) {
            return Err("KS_IP_VERSION".into());
        }
        let x = bits(a);
        let y = bits(b);
        let v = i128::try_from(x.abs_diff(y)).map_err(|_| "KS_OVERFLOW")?;
        Ok(Int(
            i64::try_from(if x < y { -v } else { v }).map_err(|_| "KS_OVERFLOW")?
        ))
    }

    fn invoke(self, name: &str, args: &[Val]) -> ValueResult {
        if name == "toString" && args.is_empty() {
            return Ok(Str(self.text()));
        }
        // A text search reads the canonical text. Only a CIDR has members.
        if matches!(name, "startsWith" | "endsWith" | "includes" | "split")
            && !matches!(self, Port(_) | Self::Regex(_))
            && args.len() == 1
        {
            let name = if name == "includes" { "contains" } else { name };
            return Str(self.text()).method(name, args);
        }
        let argument = |ty: &str| -> Result<Domain, String> {
            match args.first() {
                Some(Native(v)) if v.ty() == ty => Ok(v.clone()),
                Some(Str(v)) => Ok(Self::parse(ty, v)?),
                _ => Err("KS_TYPE".into()),
            }
        };
        Ok(match (self, name, args) {
            (Ip(ip), "in", [_]) => {
                let Cidr(net, prefix) = argument("cidr")? else {
                    return Err("KS_TYPE".into());
                };
                Bool(inside(ip, net, prefix))
            }
            (Cidr(net, prefix), "contains", [_]) => {
                let Ip(ip) = argument("ip")? else {
                    return Err("KS_TYPE".into());
                };
                Bool(inside(ip, net, prefix))
            }
            (Hex(text), "toNumber", []) => {
                Int(i64::from_str_radix(&text, 16).map_err(|_| "KS_OVERFLOW")?)
            }
            (Self::Decimal(n), "round", [Int(places)]) => {
                let places = u32::try_from(*places).map_err(|_| "KS_DECIMAL")?;
                let rounded = Decimal::at(n.units, n.scale, places.min(PLACES))?;
                Native(Self::Decimal(Rc::new(rounded)))
            }
            (Self::Decimal(n), "toFloat", []) => {
                Val::Float(n.units as f64 / 10_f64.powi(n.scale as i32))
            }
            (Semver(v), "compare", [_]) => {
                let Semver(other) = argument("semver")? else {
                    return Err("KS_TYPE".into());
                };
                Int(v.compare(&other) as i64)
            }
            (Semver(v), "bump", [Str(part)]) => {
                let next = v.bump(part)?;
                if next.text.len() > MAX_BYTES {
                    return Err("KS_VALUE_LIMIT".into());
                }
                Native(Semver(Rc::new(next)))
            }
            (Semver(v), "satisfies", [Str(range)]) => Bool(v.satisfies(range)?),
            _ => return Err("KS_METHOD".into()),
        })
    }
}

table!(OWN = METHODS);
// Here, because a built program that needs no codec carries another `codec`.
table!(pub CODEC = crate::codec::METHODS);

// Native methods share their descriptors with the compiler, editor and MCP.
pub fn methods() -> impl Iterator<Item = (&'static str, &'static str, usize, &'static str)> {
    crate::values::OWN
        .iter()
        .chain(OWN.iter())
        .chain(CODEC.iter())
        .chain(
            crate::values::TYPES
                .iter()
                .copied()
                .chain(["any"])
                .map(|kind| (kind, "type", 0, "string")),
        )
        .chain(TYPES.iter().flat_map(|&kind| {
            [
                ("toString", 0, "string"),
                ("startsWith", 1, "bool"),
                ("endsWith", 1, "bool"),
                ("includes", 1, "bool"),
                ("split", 1, "list"),
            ]
            .into_iter()
            // Only `toString`, which comes first, for what is no text to search.
            .take(if matches!(kind, "port" | "regex") {
                1
            } else {
                5
            })
            .map(move |(name, n, result)| (kind, name, n, result))
        }))
}

pub fn call(receiver: Val, name: &str, args: &[Val]) -> ValueResult {
    if args.is_empty() {
        match name {
            "type" => return Ok(Val::Str(receiver.ty().into())),
            "reveal" if receiver.is_private() => return Err("KS_PRIVATE".into()),
            "reveal" => return Ok(receiver.reveal()),
            "hide" => return Ok(receiver.hide()),
            // Whether a `catch` without a name takes this failure.
            "#ordinary" => return Ok(Val::Bool(!crate::faults::named_only(&receiver))),
            "isHidden" => return Ok(Val::Bool(matches!(receiver, Val::Hidden(_)))),
            _ => {}
        }
    }
    // `->withHidden(..)->toJson()`, spelled as one call by the compiler.
    if name == "#toJsonShown" {
        return crate::codec::shown(&receiver, args);
    }
    // Compiler-owned helpers for loops and callbacks. Source cannot spell them.
    if name.starts_with("#slot") {
        return crate::slots::call(&receiver, name, args);
    }
    if name.starts_with('#') {
        if let Some(found) = beside(&receiver, name, args) {
            return found;
        }
        return receiver.internal(name, args);
    }
    let mut receiver = receiver;
    if receiver.update(name, args)? {
        return Ok(receiver);
    }
    let result = match receiver {
        // JSON is the codec's own method, so it goes the way of every other value.
        Native(value) if name != "toJson" => value.invoke(name, args),
        value => value.method(name, args),
    }?;
    // Method calls can build nested values without going through a literal.
    // Apply the same aggregate depth and output bounds as list/map construction.
    if matches!(result, Val::List(_) | Val::Map(_)) {
        result.check_text_limits()?;
    }
    Ok(result)
}

#[cfg(test)]
mod decimal_tests {
    use super::Decimal;

    // Release builds stop the process on an overflow, so every one has to be
    // an error here.
    #[test]
    fn no_operation_on_wide_decimals_overflows() {
        let wide = Decimal::parse("123456789012345678901234.56789").unwrap();
        let small = Decimal::parse("1000000000000000000000000000000000").unwrap();
        assert_eq!(wide.apply("/", &small).err(), Some("KS_OVERFLOW"));
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let mut any = move || {
            let digits = 1 + next(34) as usize;
            let after = next(19).min(digits as u64 - 1) as usize;
            let mut text = String::from(if next(2) == 0 { "-" } else { "" });
            for i in 0..digits {
                if i == digits - after {
                    text.push('.');
                }
                text.push(char::from(b'0' + next(10) as u8));
            }
            Decimal::parse(&text).unwrap()
        };
        for _ in 0..100_000 {
            let (a, b) = (any(), any());
            for op in ["+", "-", "*", "/", "%"] {
                let _ = a.apply(op, &b);
            }
        }
    }
}
