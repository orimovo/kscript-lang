// Checked, pure domain values. Neither backend resolves names or opens sockets.
use crate::{
    dates::{self, Moment},
    gc::Shared,
    regex::Regex,
    values::{MAX_BYTES, Text, Val, table},
    version::Version,
    web_address,
};
use std::{
    cmp::Ordering,
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    rc::Rc,
};

pub const TYPES: &[&str] = &[
    "ip", "cidr", "mac", "port", "semver", "hex", "slug", "date", "datetime", "url", "regex",
];
pub const METHODS: &[(&str, &str, usize, &str)] = &[
    ("ip", "in", 1, "bool"),
    ("cidr", "contains", 1, "bool"),
    ("hex", "toNumber", 0, "int"),
    ("semver", "bump", 1, "semver"),
    ("semver", "compare", 1, "int"),
    ("semver", "satisfies", 1, "bool"),
    ("date", "isPast", 0, "bool"),
    ("date", "isToday", 0, "bool"),
    ("date", "isFuture", 0, "bool"),
    ("datetime", "isPast", 0, "bool"),
    ("datetime", "isToday", 0, "bool"),
    ("datetime", "isFuture", 0, "bool"),
    ("datetime", "withOffset", 1, "datetime"),
    ("url", "with", 1, "url"),
    ("url", "without", 1, "url"),
    ("url", "join", 1, "url"),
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
    /// Days since 1970-01-01.
    Date(i32),
    Datetime(Moment),
    Url(Rc<web_address::Url>),
    Regex(Rc<Regex>),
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

impl fmt::Display for Domain {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ip(ip) => write!(out, "{ip}"),
            Cidr(net, prefix) => write!(out, "{net}/{prefix}"),
            Mac([a, b, c, d, e, f]) => {
                write!(out, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}")
            }
            Port(port) => write!(out, "{port}"),
            Hex(text) | Slug(text) => out.write_str(text),
            Semver(version) => out.write_str(&version.text),
            Date(day) => dates::write_date(*day, out),
            Datetime(at) => dates::write_moment(*at, out),
            Url(url) => out.write_str(url.text()),
            Self::Regex(regex) => out.write_str(&regex.text()),
        }
    }
}

impl Domain {
    pub fn parse(kind: &str, input: &str) -> Result<Self, &'static str> {
        let s = input.trim();
        match kind {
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
            "semver" => Ok(Semver(Rc::new(Version::parse(s)?))),
            "date" => Ok(Date(dates::parse_date(s)?)),
            "datetime" => Ok(Datetime(dates::parse_moment(s)?)),
            "url" => Ok(Url(Rc::new(web_address::Url::parse(s)?))),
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
            Semver(_) => "semver",
            Date(_) => "date",
            Datetime(_) => "datetime",
            Url(_) => "url",
            Self::Regex(_) => "regex",
        }
    }

    pub fn text(&self) -> Text {
        match self {
            Hex(text) | Slug(text) => text.as_ref().into(),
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
            (Hex(a), Hex(b)) | (Slug(a), Slug(b)) => a.cmp(b),
            (Semver(a), Semver(b)) => a.compare(b),
            (Date(a), Date(b)) => a.cmp(b),
            // The same moment, whatever clock it is shown on.
            (Datetime(a), Datetime(b)) => a.ms.cmp(&b.ms),
            (Url(a), Url(b)) => a.text().cmp(b.text()),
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
            (Semver(v), "major") => Int(v.parts[0]),
            (Semver(v), "minor") => Int(v.parts[1]),
            (Semver(v), "patch") => Int(v.parts[2]),
            (Date(_) | Datetime(_), _) => return dates::field(self, name),
            (Url(url), _) => return url.field(name),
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
            (value @ (Date(_) | Datetime(_)), ..) => return dates::method(&value, name, args),
            (Url(url), ..) => return web_address::method(&url, name, args),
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
    if let ("#isPast" | "#isToday" | "#isFuture", [now]) = (name, args) {
        return dates::against(&receiver, name, now);
    }
    if name.starts_with('#') {
        return receiver.internal(name, args);
    }
    let mut receiver = receiver;
    if receiver.update(name, args)? {
        return Ok(receiver);
    }
    let result = match receiver {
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
