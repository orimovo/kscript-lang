//! The moment that it is, and random values. Every random byte comes from the
//! system, and nothing stands in where it gives none.
use crate::{
    system::Checked,
    values::Val::{self, Bytes, Int, Null, Uuid},
};
use std::time::{SystemTime, UNIX_EPOCH};

/// The most bytes that one call gives.
const LARGEST: i64 = 1024;

/// Milliseconds since 1970 began, as the system says.
fn system_ms() -> Checked<i64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let since = since.map_err(|_| "KS_IO")?;
    i64::try_from(since.as_millis()).map_err(|_| "KS_IO")
}

pub fn ms() -> Checked<i64> {
    #[cfg(feature = "testing")]
    if let Some((ms, _)) = crate::fixed::clock() {
        return Ok(ms);
    }
    system_ms()
}

/// This moment, on the clock of the machine.
pub fn now() -> Checked<Val> {
    let ms = ms()?;
    #[cfg(feature = "testing")]
    if let Some((ms, offset)) = crate::fixed::clock() {
        return crate::dates::at(ms, offset);
    }
    crate::dates::at(ms, crate::zone::ahead(ms.div_euclid(1000)))
}

fn fill(bytes: &mut [u8]) -> Checked<()> {
    #[cfg(feature = "testing")]
    if crate::fixed::fill(bytes) {
        return Ok(());
    }
    system(bytes)
}

#[cfg(not(windows))]
fn system(bytes: &mut [u8]) -> Checked<()> {
    use std::{fs::File, io::Read, sync::OnceLock};
    static SOURCE: OnceLock<Option<File>> = OnceLock::new();
    let source = SOURCE.get_or_init(|| File::open("/dev/urandom").ok());
    let mut source = source.as_ref().ok_or("KS_IO")?;
    source.read_exact(bytes).map_err(|_| "KS_IO")
}

#[cfg(windows)]
fn system(bytes: &mut [u8]) -> Checked<()> {
    crate::meter::system::random(bytes)
        .then_some(())
        .ok_or("KS_IO")
}

/// A number from `from` to `to`, each as likely as the others.
fn between(from: i64, to: i64) -> Checked<i64> {
    if from > to {
        return Err("KS_ARGUMENT");
    }
    // 0 stands for all 2^64 of them.
    let count = (to.wrapping_sub(from) as u64).wrapping_add(1);
    loop {
        let mut bytes = [0; 8];
        fill(&mut bytes)?;
        let drawn = u64::from_le_bytes(bytes);
        if count == 0 {
            return Ok(drawn as i64);
        }
        // Past the last whole set some numbers would come up more often.
        let most = u64::MAX - (u64::MAX - count + 1) % count;
        if drawn <= most {
            return Ok(from.wrapping_add((drawn % count) as i64));
        }
    }
}

fn uuid(mut bytes: [u8; 16], version: u8) -> Val {
    bytes[6] = bytes[6] & 0x0f | version << 4;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let mut text = String::with_capacity(36);
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        for half in [byte >> 4, byte & 15] {
            text.push(char::from_digit(half.into(), 16).unwrap_or('0'));
        }
    }
    Uuid(text.as_str().into())
}

/// Works out an ID from the last one, and keeps it.
fn after(next: impl FnOnce(u128) -> u128) -> u128 {
    #[cfg(feature = "testing")]
    return crate::fixed::after(next);
    #[cfg(not(feature = "testing"))]
    {
        use std::cell::Cell;
        thread_local!(static LAST: Cell<u128> = const { Cell::new(0) });
        let id = next(LAST.get());
        LAST.set(id);
        id
    }
}

/// An ID that starts with the time. Each is greater than the last one, also
/// inside one millisecond: 74 bits count on from a random start.
fn sorted() -> Checked<Val> {
    const ROOM: u32 = 74;
    let mut random = [0; 16];
    fill(&mut random)?;
    let random = u128::from_le_bytes(random);
    let ms = u128::try_from(ms()?).map_err(|_| "KS_IO")?;
    let fresh = ms << ROOM | random & ((1 << ROOM) - 1);
    // A step of up to 2^32, so that one ID does not tell the next.
    let step = 1 + (random >> 96);
    let id = after(|last| if fresh > last { fresh } else { last + step });
    // The version and the variant take six bits between these.
    let (time, high, low) = (id >> ROOM, id >> 62 & 0xfff, id & ((1 << 62) - 1));
    Ok(uuid((time << 80 | high << 64 | low).to_be_bytes(), 7))
}

pub fn call(name: &str, args: &[Val]) -> Checked<Val> {
    match (name, args) {
        ("hostNow", []) => now(),
        ("hostUuid", []) => {
            let mut bytes = [0; 16];
            fill(&mut bytes)?;
            Ok(uuid(bytes, 4))
        }
        ("hostUuidSorted", []) => sorted(),
        ("hostEntropy", [Int(count)]) => {
            if !(1..=LARGEST).contains(count) {
                return Err("KS_ARGUMENT");
            }
            let mut bytes = vec![0; *count as usize];
            fill(&mut bytes)?;
            Ok(Bytes(bytes.into()))
        }
        ("hostRandom", [Int(from), Int(to)]) => between(*from, *to).map(Int),
        #[cfg(feature = "testing")]
        ("hostFixClock" | "hostMoveClock" | "hostFixRandom", [value]) => {
            crate::fixed::set(name, value).map(|()| Null)
        }
        _ => Err("KS_TYPE"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_of_a_range_can_come_up() {
        for (from, to) in [
            (1, 6),
            (-3, 3),
            (i64::MIN, i64::MAX),
            (i64::MAX, i64::MAX),
            (0, 0),
        ] {
            for _ in 0..200 {
                assert!((from..=to).contains(&between(from, to).unwrap()));
            }
        }
        let mut seen = [0; 6];
        for _ in 0..6000 {
            seen[between(0, 5).unwrap() as usize] += 1;
        }
        // Four standard deviations are about 115.
        assert!(seen.iter().all(|n| (800..1200).contains(n)), "{seen:?}");
        assert_eq!(between(6, 1), Err("KS_ARGUMENT"));
    }

    #[test]
    fn an_id_rises_inside_one_millisecond() {
        let mut last = String::new();
        for _ in 0..5000 {
            let Uuid(id) = sorted().unwrap() else {
                panic!("no ID")
            };
            assert!(*id > *last, "{last} {}", &*id);
            assert_eq!((&id[14..15], id.len()), ("7", 36));
            assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"));
            last = id.to_string();
        }
    }
}
