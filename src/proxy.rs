//! Who really asks when a proxy of the operator stands before the program. The
//! operator names it with `--trust-proxy`. Whatever anybody else says about an
//! address counts for nothing.
use std::net::{IpAddr, Ipv6Addr};

/// Proxies one program may stand behind.
const MOST: usize = 16;
const SECRET: usize = 16;
const FOR: &str = "x-forwarded-for";
const PROTO: &str = "x-forwarded-proto";
const KEY: &str = "x-proxy-secret";

/// The proxies to believe: their addresses, a secret they send, or both.
#[derive(Clone, Default)]
pub struct Trust {
    networks: Vec<(IpAddr, u32)>,
    secret: Option<Box<[u8]>>,
    /// The secret is that of the front in this process.
    pub(crate) front: bool,
}

/// Who sent a request, as far as the host believes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub ip: IpAddr,
    pub https: bool,
    /// The address came from a proxy that is trusted.
    pub proxied: bool,
    /// Something stands before the program, trusted or not.
    pub forwarded: bool,
}

impl Seen {
    /// The network that is one visitor: an IPv6 host has a /64 of its own.
    pub fn visitor(&self) -> IpAddr {
        network(self.ip)
    }

    /// The same as the program sees it.
    pub fn network(&self) -> String {
        match self.visitor() {
            IpAddr::V6(ip) => format!("{ip}/64"),
            ip => ip.to_string(),
        }
    }
}

/// The address that stands for one client: the /64 of an IPv6 one.
pub(crate) fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) => IpAddr::V6(masked(ip.to_bits(), 64, 128).into()),
        ip => ip,
    }
}

/// An address with nothing after `prefix` bits.
fn masked(bits: u128, prefix: u32, width: u32) -> u128 {
    bits & u128::MAX.checked_shl(width - prefix).unwrap_or(0)
}

fn bits(ip: IpAddr) -> (u128, u32) {
    match ip {
        IpAddr::V4(ip) => (ip.to_bits().into(), 32),
        IpAddr::V6(ip) => (ip.to_bits(), 128),
    }
}

/// `192.0.2.7`, `2001:db8::7`, either with a port, and an IPv4 address inside an
/// IPv6 one as itself.
fn address(text: &str) -> Option<IpAddr> {
    let text = text.trim();
    let bare = match text.strip_prefix('[') {
        Some(rest) => {
            let (ip, end) = rest.split_once(']')?;
            let port = end.strip_prefix(':');
            (end.is_empty() || port.is_some_and(|p| p.parse::<u16>().is_ok())).then_some(())?;
            return ip.parse::<Ipv6Addr>().ok().map(|ip| ip.to_canonical());
        }
        None => match text.split_once(':') {
            Some((ip, port)) if !port.contains(':') => {
                port.parse::<u16>().ok()?;
                ip
            }
            _ => text,
        },
    };
    bare.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

fn same(left: &[u8], right: &[u8]) -> bool {
    let mut other = left.len() ^ right.len();
    for (i, byte) in left.iter().enumerate() {
        other |= usize::from(byte ^ right.get(i).unwrap_or(&0));
    }
    std::hint::black_box(other) == 0
}

impl Trust {
    /// Takes one value of the flag. The error is a sentence for the operator.
    pub fn add(&mut self, value: &str) -> Result<(), &'static str> {
        if let Some(name) = value.strip_prefix("env:") {
            return self.expect(std::env::var(name).unwrap_or_default());
        }
        const FORM: &str = "--trust-proxy takes an address such as 127.0.0.1, a network such as 10.0.0.0/8 or env:NAME";
        let (ip, prefix) = match value.split_once('/') {
            Some((ip, prefix)) => (ip, Some(prefix)),
            None => (value, None),
        };
        let ip: IpAddr = ip.parse().map_err(|_| FORM)?;
        let ip = if prefix.is_none() {
            ip.to_canonical()
        } else {
            ip
        };
        let (all, width) = bits(ip);
        let prefix = match prefix {
            Some(text) => text
                .parse::<u32>()
                .ok()
                .filter(|n| *n <= width)
                .ok_or(FORM)?,
            None => width,
        };
        if prefix == 0 {
            return Err("--trust-proxy cannot trust every address: name the proxy");
        }
        if masked(all, prefix, width) != all {
            return Err("--trust-proxy takes a network that starts with its first address");
        }
        if self.networks.len() == MOST {
            return Err("--trust-proxy can name 16 addresses");
        }
        self.networks.push((ip, prefix));
        Ok(())
    }

    pub(crate) fn expect(&mut self, secret: String) -> Result<(), &'static str> {
        if self.secret.is_some() {
            return Err("--trust-proxy takes one env:NAME");
        }
        if secret.len() < SECRET || !secret.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(
                "--trust-proxy env:NAME needs a variable with a secret of 16 characters or more",
            );
        }
        self.secret = Some(secret.into_bytes().into());
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.networks.is_empty() && self.secret.is_none()
    }

    fn near(&self, ip: IpAddr) -> bool {
        let (own, wide) = bits(ip.to_canonical());
        self.networks.iter().any(|(net, prefix)| {
            let (net, width) = bits(*net);
            width == wide && masked(own, *prefix, width) == net
        })
    }

    /// Whether this address is a proxy of the operator, so no visitor.
    pub fn is_proxy(&self, ip: IpAddr) -> bool {
        self.near(ip)
    }

    /// Reads who asks from the head of a request, and takes the secret out of
    /// it. A trusted proxy may send its header on several lines, which mean
    /// what one with commas does.
    pub fn read(&self, peer: IpAddr, head: &mut String) -> Seen {
        let peer = peer.to_canonical();
        let mut seen = Seen {
            ip: peer,
            https: false,
            proxied: false,
            forwarded: false,
        };
        let named = |line: &str, name: &str| {
            let found = line.split_once(':');
            let found = found.filter(|(key, _)| key.eq_ignore_ascii_case(name));
            found.map(|(_, value)| value.trim().to_owned())
        };
        let values = |head: &str, name: &str| -> Vec<String> {
            head.lines()
                .skip(1)
                .filter_map(|line| named(line, name))
                .collect()
        };
        // On every request, so only lines that can match are compared.
        let mut lines = head.lines().skip(1);
        seen.forwarded = lines.any(|line| match line.as_bytes().first() {
            Some(b'x' | b'X') => line
                .get(..12)
                .is_some_and(|name| name.eq_ignore_ascii_case("x-forwarded-")),
            Some(b'f' | b'F') => named(line, "forwarded").is_some(),
            _ => false,
        });
        if self.is_empty() {
            return seen;
        }
        let mut known = self.networks.is_empty() || self.near(peer);
        if let Some(secret) = &self.secret {
            let sent = values(head, KEY);
            known &= matches!(&sent[..], [one] if same(secret, one.as_bytes()));
            if !sent.is_empty() {
                let kept = head.split_inclusive("\r\n");
                *head = kept.filter(|line| named(line, KEY).is_none()).collect();
            }
        }
        if !known {
            return seen;
        }
        seen.proxied = true;
        let hops = values(head, FOR);
        let line = hops.join(", ");
        for hop in line.rsplit(',').filter(|_| !hops.is_empty()) {
            let Some(ip) = address(hop) else { break };
            seen.ip = ip;
            if !self.near(ip) {
                break;
            }
        }
        let schemes = values(head, PROTO).join(",");
        let scheme = schemes.rsplit(',').next().unwrap_or_default().trim();
        seen.https = scheme.eq_ignore_ascii_case("https");
        for (name, value) in [("X-Forwarded-For", line), ("X-Forwarded-Proto", schemes)] {
            if values(head, name).len() > 1 {
                let kept = head.split_inclusive("\r\n");
                let mut whole: String = kept.filter(|l| named(l, name).is_none()).collect();
                whole.truncate(whole.len() - 2);
                *head = format!("{whole}{name}: {value}\r\n\r\n");
            }
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trust(values: &[&str]) -> Trust {
        let mut trust = Trust::default();
        for value in values {
            trust.add(value).unwrap();
        }
        trust
    }

    fn head(lines: &[&str]) -> String {
        format!(
            "GET / HTTP/1.1\r\nHost: a.test\r\n{}\r\n\r\n",
            lines.join("\r\n")
        )
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn read(trust: &Trust, peer: &str, lines: &[&str]) -> (String, bool, bool) {
        let seen = trust.read(ip(peer), &mut head(lines));
        (seen.ip.to_string(), seen.https, seen.proxied)
    }

    #[test]
    fn the_first_address_that_is_no_proxy_asks() {
        let near = trust(&["127.0.0.1", "10.0.0.0/8", "2001:db8::/32"]);
        for (lines, asks) in [
            (&["X-Forwarded-For: 203.0.113.9"][..], "203.0.113.9"),
            // What the client wrote itself stands before what the proxy added.
            (
                &["X-Forwarded-For: 198.51.100.1, 203.0.113.9"],
                "203.0.113.9",
            ),
            (&["X-Forwarded-For: 203.0.113.9, 10.1.2.3"], "203.0.113.9"),
            (
                &[
                    "x-forwarded-for: 198.51.100.1",
                    "X-FORWARDED-FOR: 203.0.113.9",
                ],
                "203.0.113.9",
            ),
            (&["X-Forwarded-For: 203.0.113.9:4711"], "203.0.113.9"),
            (&["X-Forwarded-For: ::ffff:203.0.113.9"], "203.0.113.9"),
            (
                &["X-Forwarded-For: 203.0.113.9, ::ffff:10.0.0.1"],
                "203.0.113.9",
            ),
            (&["X-Forwarded-For: [2001:db9::7]:4711"], "2001:db9::7"),
            (
                &["X-Forwarded-For: 203.0.113.9, 2001:db8::1"],
                "203.0.113.9",
            ),
            // Up to the last good one.
            (
                &["X-Forwarded-For: 203.0.113.9, evil, 10.0.0.5"],
                "10.0.0.5",
            ),
            (&["X-Forwarded-For: evil"], "127.0.0.1"),
            (&["X-Forwarded-For: 203.0.113.9,"], "127.0.0.1"),
            (&["X-Forwarded-For: 1.2.3.4:99999"], "127.0.0.1"),
            (&["X-Forwarded-For: [::1"], "127.0.0.1"),
            (
                &["Forwarded: for=203.0.113.9", "X-Real-IP: 203.0.113.9"],
                "127.0.0.1",
            ),
            (&[], "127.0.0.1"),
        ] {
            assert_eq!(read(&near, "127.0.0.1", lines).0, asks, "{lines:?}");
            // Nobody else is believed.
            assert_eq!(
                read(&near, "192.0.2.1", lines),
                ("192.0.2.1".into(), false, false)
            );
            assert_eq!(read(&Trust::default(), "127.0.0.1", lines).0, "127.0.0.1");
        }
    }

    #[test]
    fn the_scheme_is_what_the_nearest_proxy_says() {
        let near = trust(&["127.0.0.1"]);
        for (lines, https) in [
            (&["X-Forwarded-Proto: https"][..], true),
            (&["X-Forwarded-Proto: http, https"], true),
            (
                &["X-Forwarded-Proto: https", "X-Forwarded-Proto: http"],
                false,
            ),
            (&["X-Forwarded-Proto: wss"], false),
            (&[], false),
        ] {
            assert_eq!(read(&near, "127.0.0.1", lines).1, https, "{lines:?}");
            assert!(!read(&near, "192.0.2.1", lines).1);
        }
    }

    #[test]
    fn several_lines_reach_the_program_as_one() {
        let lines = [
            "X-Forwarded-For: 198.51.100.1",
            "Accept: */*",
            "x-forwarded-for: 203.0.113.9",
        ];
        let mut text = head(&lines);
        trust(&["127.0.0.1"]).read(ip("127.0.0.1"), &mut text);
        let one = ["Accept: */*", "X-Forwarded-For: 198.51.100.1, 203.0.113.9"];
        assert_eq!(text, head(&one));
        let mut text = head(&lines);
        trust(&["10.0.0.1"]).read(ip("127.0.0.1"), &mut text);
        assert_eq!(text, head(&lines));
    }

    #[test]
    fn a_secret_is_checked_and_never_passed_on() {
        let secret = "made-up-for-this-test";
        let key = format!("X-Proxy-Secret: {secret}");
        let asks = "X-Forwarded-For: 203.0.113.9";
        let mut alone = trust(&[]);
        alone.expect(secret.into()).unwrap();
        let mut both = trust(&["10.0.0.1"]);
        both.expect(secret.into()).unwrap();
        let cases = [
            (&alone, "192.0.2.1", &[&*key, asks][..], true),
            (
                &alone,
                "192.0.2.1",
                &["X-Proxy-Secret: made-up-for-this-tesT", asks],
                false,
            ),
            (
                &alone,
                "192.0.2.1",
                &["X-Proxy-Secret: made-up", asks],
                false,
            ),
            (&alone, "192.0.2.1", &[&key, &key, asks], false),
            (&alone, "192.0.2.1", &[asks], false),
            (&both, "10.0.0.1", &[&key, asks], true),
            (&both, "10.0.0.2", &[&key, asks], false),
            (&both, "10.0.0.1", &[asks], false),
        ];
        for (case, (trust, peer, sent, proxied)) in cases.into_iter().enumerate() {
            let mut text = head(sent);
            let read = trust.read(ip(peer), &mut text);
            assert_eq!(read.proxied, proxied, "case {case}");
            assert_eq!(text, head(&[asks]));
        }
        assert!(both.expect(secret.into()).is_err());
        for weak in ["", "fifteen-letters", "a secret with spaces in it"] {
            assert!(Trust::default().expect(weak.into()).is_err());
        }
    }

    #[test]
    fn every_address_is_never_a_proxy() {
        for value in [
            "0.0.0.0/0",
            "::/0",
            "10.0.0.1/8",
            "10.0.0.0/33",
            "::/129",
            "10.0.0",
            "proxy.test",
            "*",
            "",
            "10.0.0.0/",
            "env:",
            "env:KS_PROXY_TEST_MISSING",
            "127.0.0.1:80",
        ] {
            assert!(Trust::default().add(value).is_err(), "{value}");
        }
        let mut many = Trust::default();
        for i in 0..MOST {
            many.add(&format!("10.0.0.{i}")).unwrap();
        }
        assert!(many.add("10.0.1.1").is_err());
    }

    #[test]
    fn an_ipv6_visitor_is_its_network() {
        let seen = |text: &str| Trust::default().read(ip(text), &mut head(&[]));
        assert_eq!(seen("2001:db8:1:2:3:4:5:6").network(), "2001:db8:1:2::/64");
        assert_eq!(seen("::ffff:203.0.113.9").network(), "203.0.113.9");
    }
}
