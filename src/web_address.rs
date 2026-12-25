//! `url`: an address of the web, checked and written in one way. It opens
//! nothing: a program still needs the right to connect.
use crate::{
    domain::Domain,
    gc::Shared,
    values::Val::{self, Int, List, Map, Native, Null, Str},
};
use std::{
    collections::BTreeMap,
    fmt::Write,
    net::{Ipv4Addr, Ipv6Addr},
    rc::Rc,
};

const WRONG: &str = "KS_URL";
const LIMIT: usize = 8192;
/// The schemes, with the port that each has when none is written.
const SCHEMES: [(&str, u16); 5] = [
    ("http", 80),
    ("https", 443),
    ("ws", 80),
    ("wss", 443),
    ("ftp", 21),
];

type Checked<T> = Result<T, &'static str>;
type ValueResult = Result<Val, String>;

/// The whole address in one text, and where each part ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    text: String,
    scheme: usize,
    host: usize,
    origin: usize,
    path: usize,
    query: usize,
    port: u16,
}

/// Bytes that mean something else in every part of an address.
fn unsafe_byte(b: u8) -> bool {
    !b.is_ascii_graphic() || b"\"<>\\^`{|}".contains(&b)
}

/// Keeps what is already escaped and escapes what has to be.
fn clean(part: &str, out: &mut String) -> Checked<()> {
    let bytes = part.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        let next = |n: usize| bytes.get(i + n).is_some_and(u8::is_ascii_hexdigit);
        match b {
            b'%' if !next(1) || !next(2) => return Err(WRONG),
            _ if unsafe_byte(b) => escape(b, out),
            _ => out.push(b.into()),
        }
    }
    Ok(())
}

fn escape(b: u8, out: &mut String) {
    write!(out, "%{b:02X}").expect("text takes every write");
}

/// A name or a value of the query.
fn encode(text: &str, out: &mut String) {
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b.into());
        } else {
            escape(b, out);
        }
    }
}

fn decode(text: &str) -> String {
    let mut rest = text.as_bytes();
    let mut out = Vec::with_capacity(rest.len());
    while let [b, after @ ..] = rest {
        rest = after;
        out.push(match (b, after) {
            (b'+', _) => b' ',
            (b'%', [a, b, after @ ..]) => {
                rest = after;
                let digit = |b: &u8| char::from(*b).to_digit(16).unwrap_or(0) as u8;
                digit(a) << 4 | digit(b)
            }
            _ => *b,
        });
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `/a/./b/../c` is `/a/c`, also where the dots are escaped.
fn walk(path: &str, out: &mut String) -> Checked<()> {
    let start = out.len();
    let mut parts = path.split('/').skip(1).peekable();
    while let Some(part) = parts.next() {
        let plain = part.replace("%2e", ".").replace("%2E", ".");
        match plain.as_str() {
            "." | ".." => {
                if plain == ".." {
                    let last = out[start..].rfind('/').unwrap_or(0);
                    out.truncate(start + last);
                }
                if parts.peek().is_none() {
                    out.push('/');
                }
            }
            _ => {
                out.push('/');
                clean(part, out)?;
            }
        }
    }
    if out.len() == start {
        out.push('/');
    }
    Ok(())
}

fn host(text: &str, out: &mut String) -> Checked<()> {
    if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        let ip: Ipv6Addr = inner.parse().map_err(|_| WRONG)?;
        write!(out, "[{ip}]").expect("text takes every write");
        return Ok(());
    }
    let named = text.split('.').all(|label| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    });
    if !named || text.len() > 253 {
        return Err(WRONG);
    }
    // `127.1` and `0x7f000001` are other spellings of an address, and would
    // pass a check that compares the host.
    let last = text.rsplit('.').next().unwrap_or(text);
    let number = last.bytes().all(|b| b.is_ascii_digit())
        || last.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("0x"));
    if number && text.parse::<Ipv4Addr>().is_err() {
        return Err(WRONG);
    }
    out.push_str(&text.to_ascii_lowercase());
    Ok(())
}

/// Splits at the first of `marks`. The rest keeps the mark.
fn until<'a>(text: &'a str, marks: &[char]) -> (&'a str, &'a str) {
    text.split_at(text.find(marks).unwrap_or(text.len()))
}

/// What follows the one mark of a query or a fragment.
fn after(part: &str) -> &str {
    part.get(1..).unwrap_or_default()
}

/// What would end a part of an address, or has no place in one, is a letter of
/// it here.
fn letters(text: &str, ends: &[u8]) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | '\0'..=' ' | '\x7f' => escape(c as u8, &mut out),
            '?' | '#' if ends.contains(&(c as u8)) => escape(c as u8, &mut out),
            _ => out.push(c),
        }
    }
    out
}

impl Url {
    pub fn parse(text: &str) -> Checked<Self> {
        let (scheme, rest) = text.split_once("://").ok_or(WRONG)?;
        let (scheme, usual) = SCHEMES
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(scheme))
            .ok_or(WRONG)?;
        let (authority, rest) = until(rest, &['/', '?', '#']);
        let (name, port) = match authority.rsplit_once(':') {
            Some((name, port)) if !port.ends_with(']') => (name, Some(port)),
            _ => (authority, None),
        };
        let port = match port {
            Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => {
                port.parse().ok().filter(|n| *n > 0).ok_or(WRONG)?
            }
            Some(_) => return Err(WRONG),
            None => usual,
        };
        let mut out = format!("{scheme}://");
        host(name, &mut out)?;
        let host = out.len();
        if port != usual {
            write!(out, ":{port}").expect("text takes every write");
        }
        Self::finish(out, (scheme.len(), host, port), rest)
    }

    /// Adds the path, the query and the fragment to an origin.
    fn finish(mut text: String, place: (usize, usize, u16), rest: &str) -> Checked<Self> {
        if rest.len() > LIMIT || rest.bytes().any(|b| b <= b' ' || b == 0x7f || b == b'\\') {
            return Err(WRONG);
        }
        let origin = text.len();
        let (rest, fragment) = until(rest, &['#']);
        let (path, query) = until(rest, &['?']);
        walk(path, &mut text)?;
        let path = text.len();
        if query.len() > 1 {
            text.push('?');
            clean(&query[1..], &mut text)?;
        }
        let query = text.len();
        if fragment.len() > 1 {
            text.push('#');
            clean(&fragment[1..], &mut text)?;
        }
        if text.len() > LIMIT {
            return Err(WRONG);
        }
        let (scheme, host, port) = place;
        Ok(Self {
            text,
            scheme,
            host,
            origin,
            path,
            query,
            port,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The same origin with another path, query and fragment.
    fn at(&self, rest: &str) -> Checked<Self> {
        let place = (self.scheme, self.host, self.port);
        Self::finish(self.text[..self.origin].to_owned(), place, rest)
    }

    fn pairs(&self) -> impl Iterator<Item = &str> {
        let query = after(&self.text[self.path..self.query]);
        query.split('&').filter(|pair| !pair.is_empty())
    }

    pub fn field(&self, name: &str) -> ValueResult {
        let part = match name {
            "scheme" => &self.text[..self.scheme],
            "host" => &self.text[self.scheme + 3..self.host],
            "origin" => &self.text[..self.origin],
            "path" => &self.text[self.origin..self.path],
            "fragment" => after(&self.text[self.query..]),
            "port" => return Ok(Int(self.port.into())),
            "query" => return Ok(Map(Shared::new(self.query()))),
            _ => return Err("KS_FIELD".into()),
        };
        Ok(Str(part.into()))
    }

    /// A name that is there more than once has a list of its values.
    fn query(&self) -> BTreeMap<String, Val> {
        let mut all: BTreeMap<String, Val> = BTreeMap::new();
        for pair in self.pairs() {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = Str(decode(value).as_str().into());
            match all.get_mut(&decode(name)) {
                Some(List(values)) => values.make_mut().push(value),
                Some(first) => *first = List(Shared::new(vec![first.clone(), value])),
                None => {
                    all.insert(decode(name), value);
                }
            }
        }
        all
    }

    /// The query with `changes` made to it: another value, or none.
    fn asking(&self, changes: &BTreeMap<String, Val>) -> Result<String, String> {
        let named = |pair: &&str| decode(pair.split('=').next().unwrap_or(pair));
        let mut kept = String::new();
        for pair in self.pairs().filter(|p| !changes.contains_key(&named(p))) {
            kept.push_str(pair);
            kept.push('&');
        }
        for (name, value) in changes {
            let values: &[Val] = match value {
                Null => &[],
                List(values) => values,
                value => std::slice::from_ref(value),
            };
            for value in values {
                if matches!(
                    value,
                    Map(_) | List(_) | Null | Val::Function(_) | Val::Bytes(_)
                ) {
                    return Err("KS_TYPE".into());
                }
                encode(name, &mut kept);
                kept.push('=');
                encode(&value.checked_text()?, &mut kept);
                kept.push('&');
            }
        }
        kept.pop();
        Ok(kept)
    }

    /// `with(path:, query:, fragment:)`, which the compiler makes one map.
    fn with(&self, changes: &BTreeMap<String, Val>) -> ValueResult {
        let text = |name: &str, old: &str| match changes.get(name) {
            None => Ok(old.to_owned()),
            Some(Null) => Ok(String::new()),
            Some(Str(text)) => Ok(text.to_string()),
            Some(_) => Err("KS_TYPE"),
        };
        let path = text("path", &self.text[self.origin..self.path])?;
        let fragment = text("fragment", after(&self.text[self.query..]))?;
        let query = match changes.get("query") {
            None => after(&self.text[self.path..self.query]).to_owned(),
            Some(Null) => String::new(),
            Some(Map(changes)) => self.asking(changes)?,
            Some(_) => return Err("KS_TYPE".into()),
        };
        let (path, fragment) = (letters(&path, b"?#"), letters(&fragment, b""));
        let slash = if path.is_empty() || path.starts_with('/') {
            ""
        } else {
            "/"
        };
        Ok(value(
            self.at(&format!("{slash}{path}?{query}#{fragment}"))?,
        ))
    }

    /// What a link on this page points to. It stays on this origin, except
    /// where it is a whole address.
    fn join(&self, link: &str) -> Checked<Self> {
        let (first, _) = until(link, &['/', '?', '#']);
        if link.contains("://") && first.ends_with(':') {
            return Self::parse(link);
        }
        if first.contains(':') || link.starts_with("//") {
            return Err(WRONG);
        }
        let end = match link.as_bytes().first() {
            Some(b'/') => self.origin,
            Some(b'?') => self.path,
            Some(b'#') | None => self.query,
            _ => {
                let path = &self.text[self.origin..self.path];
                self.origin + path.rfind('/').map_or(0, |i| i + 1)
            }
        };
        self.at(&format!("{}{link}", &self.text[self.origin..end]))
    }
}

fn value(url: Url) -> Val {
    Native(Domain::Url(Rc::new(url)))
}

pub fn method(url: &Url, name: &str, args: &[Val]) -> ValueResult {
    match (name, args) {
        ("with", [Map(changes)]) => url.with(changes),
        ("join", [Str(link)]) => Ok(value(url.join(link.trim())?)),
        ("join", [link @ Native(Domain::Url(_))]) => Ok(link.clone()),
        _ => Err("KS_METHOD".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_one_spelling() {
        for (given, expected) in [
            (
                "HTTPS://Example.com:443/a/../b?x=1#y",
                "https://example.com/b?x=1#y",
            ),
            ("http://a.b", "http://a.b/"),
            ("http://a.b:8080?q", "http://a.b:8080/?q"),
            ("ws://[2001:DB8:0::1]:80/", "ws://[2001:db8::1]/"),
            ("ftp://a/..//%2e%2E/x/.", "ftp://a/x/"),
            ("http://a/caf\u{e9}", "http://a/caf%C3%A9"),
            ("http://a/?#", "http://a/"),
        ] {
            let found = Url::parse(given).unwrap();
            assert_eq!(found.text(), expected, "{given}");
            assert_eq!(Url::parse(found.text()).unwrap(), found, "{given}");
        }
    }

    #[test]
    fn what_can_mislead_is_refused() {
        for given in [
            "https://me@example.com/",
            "https://example.com\\@evil.test/",
            "https://a b/",
            "https:///x",
            "https://a:0/",
            "https://a:99999/",
            "https://a:+1/",
            "https://b\u{fc}cher.example/",
            "https://a..b/",
            "https://a/%zz",
            "http://127.1/",
            "http://0x7f000001/",
            "http://2130706433/",
            "http://[::1/",
            "javascript:alert(1)",
            "javascript://a/%0a",
            "mailto:a@b.c",
            "/only/a/path",
        ] {
            assert_eq!(Url::parse(given), Err(WRONG), "{given}");
        }
    }

    #[test]
    fn a_link_stays_on_its_origin() {
        let page = Url::parse("https://a.test/x/y?q=1#z").unwrap();
        for (link, expected) in [
            ("../b", "https://a.test/b"),
            ("../../../b", "https://a.test/b"),
            ("c", "https://a.test/x/c"),
            ("?r=2", "https://a.test/x/y?r=2"),
            ("#t", "https://a.test/x/y?q=1#t"),
            ("", "https://a.test/x/y?q=1"),
            ("http://b.test", "http://b.test/"),
        ] {
            assert_eq!(page.join(link).unwrap().text(), expected, "{link}");
        }
        for link in [
            "//b.test/",
            "/\\b.test",
            "javascript:x",
            "javascript://b.test/x",
        ] {
            assert_eq!(page.join(link), Err(WRONG), "{link}");
        }
    }
}
