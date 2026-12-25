//! Signs what a page carries for its next request, so that a visitor can send
//! it back but not change it. Generated programs carry this file too.
use std::sync::OnceLock;

const BLOCK: usize = 64;
/// Shorter secrets can be guessed from one signed page.
const SHORTEST: usize = 32;
const NAME: &str = "KSCRIPT_SECRET";

/// `TIME.MAC` for `text`.
pub(crate) fn sign(text: &str, now: u64) -> String {
    format!("{now}.{}", mac(key(), &format!("{now}.{text}")))
}

/// What stands for `text` in a page that may not show it. The same text gives
/// the same name under one secret.
pub(crate) fn name(text: &str) -> String {
    // A signed text starts with a time, so neither can pass for the other.
    mac(key(), &format!("name.{text}"))
}

/// Whether `stamp` was made here for this text, at most `seconds` ago.
pub(crate) fn holds(text: &str, stamp: &str, now: u64, seconds: i64) -> bool {
    let Some((time, sent)) = stamp.split_once('.') else {
        return false;
    };
    let made = mac(key(), &format!("{time}.{text}"));
    // Takes as long for every wrong text, so that it says nothing about the right one.
    let differs = made
        .bytes()
        .zip(sent.bytes())
        .fold(0, |d, (a, b)| d | (a ^ b));
    let fresh = time.parse::<u64>().is_ok_and(|time| {
        // A second host can be a little ahead.
        time <= now.saturating_add(60)
            && now.saturating_sub(time) <= u64::try_from(seconds).unwrap_or(0)
    });
    made.len() == sent.len() && differs == 0 && fresh
}

/// A secret too short to protect anything stops the start.
pub(crate) fn check() -> Result<(), &'static str> {
    match std::env::var_os(NAME) {
        Some(secret) if secret.len() < SHORTEST => Err("KS_SECRET"),
        _ => Ok(()),
    }
}

/// The operator's secret, for several processes and restarts, or one that ends
/// with this process.
fn key() -> &'static [u8] {
    static KEY: OnceLock<Vec<u8>> = OnceLock::new();
    KEY.get_or_init(|| match std::env::var_os(NAME) {
        Some(secret) => secret.into_encoded_bytes(),
        None => random(),
    })
}

/// 256 bits from the system. The standard library offers them only as the keys
/// of a hash map, which it draws once for each thread.
fn random() -> Vec<u8> {
    use std::hash::{BuildHasher, RandomState};
    let mut drawn = Vec::new();
    #[cfg(unix)]
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        let mut bytes = [0; SHORTEST];
        if std::io::Read::read_exact(&mut file, &mut bytes).is_ok() {
            drawn.extend(bytes);
        }
    }
    for _ in 0..4 {
        let state = std::thread::spawn(RandomState::new).join();
        let state = state.unwrap_or_default();
        for block in 0..4u8 {
            drawn.extend(state.hash_one(block).to_be_bytes());
        }
    }
    drawn
}

/// HMAC-SHA-256 (RFC 2104), in hexadecimal digits.
fn mac(key: &[u8], text: &str) -> String {
    let mut block = [0; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&raw(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = block.map(|b| b ^ 0x36).to_vec();
    inner.extend(text.bytes());
    let mut outer = block.map(|b| b ^ 0x5c).to_vec();
    outer.extend(raw(&inner));
    crate::sha256::digest(&outer)
}

fn raw(bytes: &[u8]) -> [u8; 32] {
    let text = crate::sha256::digest(bytes);
    let digit = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
    let mut out = [0; 32];
    for (to, pair) in out.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *to = digit(pair[0]) << 4 | digit(pair[1]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_matches_the_published_cases() {
        // RFC 4231, cases 2 and 6.
        assert_eq!(
            mac(b"Jefe", "what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            mac(
                &[0xaa; 131],
                "Test Using Larger Than Block-Size Key - Hash Key First"
            ),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn a_stamp_holds_for_its_text_and_time_alone() {
        let stamp = sign("a", 1000);
        assert!(holds("a", &stamp, 1000, 10) && holds("a", &stamp, 1010, 10));
        assert!(!holds("a", &stamp, 1011, 10));
        assert!(!holds("a", &stamp, 900, 10));
        assert!(!holds("b", &stamp, 1000, 10));
        let mac = stamp.split_once('.').unwrap().1;
        for forged in [
            "",
            ".",
            "1000",
            "1000.",
            &format!("1001.{mac}"),
            &format!("01000.{mac}"),
            &format!("1000.{}", &mac[1..]),
            &format!("1000.{mac}0"),
        ] {
            assert!(!holds("a", forged, 1000, 10), "{forged}");
        }
        assert!(name("a") == name("a") && name("a") != name("b"));
        assert!(!holds("a", &format!("name.{}", name("a")), 1000, 10));
        assert_ne!(random(), random());
    }
}
