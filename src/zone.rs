//! How far the clock of this machine is ahead of UTC, in minutes. It reads the
//! file that the system keeps, once. The name of the place never leaves here.
#[cfg(unix)]
use std::{io::Read, sync::OnceLock};

/// The largest zone file. The largest real one is about 4 KiB.
#[cfg(unix)]
const LARGEST: u64 = 64 * 1024;
#[cfg(unix)]
const FOLDER: &str = "/usr/share/zoneinfo";

const DAY: i64 = 86_400;

/// Minutes ahead of UTC at a moment. UTC where the system does not say.
#[cfg(unix)]
pub fn ahead(seconds: i64) -> i16 {
    static ZONE: OnceLock<Option<Zone>> = OnceLock::new();
    let zone = ZONE.get_or_init(|| match std::env::var("TZ") {
        Ok(name) => named(name.trim_start_matches(':')),
        Err(_) => file("/etc/localtime"),
    });
    let offset = zone.as_ref().and_then(|zone| zone.at(seconds)).unwrap_or(0);
    i16::try_from(offset.div_euclid(60)).unwrap_or(0)
}

#[cfg(windows)]
pub fn ahead(_: i64) -> i16 {
    crate::meter::system::ahead().unwrap_or(0)
}

#[cfg(not(any(unix, windows)))]
pub fn ahead(_: i64) -> i16 {
    0
}

/// `Europe/London`, or a rule such as `CET-1CEST,M3.5.0,M10.5.0/3`.
#[cfg(unix)]
fn named(name: &str) -> Option<Zone> {
    if name.is_empty() {
        return None;
    }
    let path = match name.strip_prefix('/') {
        Some(_) => name.to_owned(),
        None if name.split('/').any(|part| part == "..") => return None,
        None => format!("{FOLDER}/{name}"),
    };
    file(&path).or_else(|| {
        Rule::parse(name).map(|rule| Zone {
            changes: Vec::new(),
            first: rule.usual,
            rule: Some(rule),
        })
    })
}

#[cfg(unix)]
fn file(path: &str) -> Option<Zone> {
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LARGEST + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LARGEST {
        return None;
    }
    Zone::parse(&bytes)
}

/// The changes of one place, with the offset in seconds from each on.
#[cfg_attr(not(unix), allow(dead_code))]
struct Zone {
    changes: Vec<(i64, i64)>,
    first: i64,
    /// What holds after the last change.
    rule: Option<Rule>,
}

#[cfg_attr(not(unix), allow(dead_code))]
impl Zone {
    /// A `TZif` file, RFC 9636.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let old = bytes.get(4)? == &0;
        let (body, end) = block(bytes, 4)?;
        if old {
            return Self::block(body, 4, None);
        }
        let rest = bytes.get(end..)?;
        let (body, end) = block(rest, 8)?;
        let rule = std::str::from_utf8(rest.get(end..)?).ok()?.trim();
        Self::block(body, 8, Rule::parse(rule))
    }

    fn block((counts, body): Block<'_>, width: usize, rule: Option<Rule>) -> Option<Self> {
        let [_, _, _, times, types, _] = counts;
        let number = |bytes: &[u8]| {
            let sign = if bytes.first()? & 0x80 == 0 { 0 } else { -1 };
            Some(bytes.iter().fold(sign, |n: i64, &b| n << 8 | i64::from(b)))
        };
        let (moments, rest) = body.split_at_checked(times * width)?;
        let (kinds, rest) = rest.split_at_checked(times)?;
        let offsets = rest
            .get(..types * 6)?
            .chunks_exact(6)
            .map(|kind| number(&kind[..4]))
            .collect::<Option<Vec<i64>>>()?;
        let changes = moments
            .chunks_exact(width)
            .zip(kinds)
            .map(|(at, &kind)| Some((number(at)?, *offsets.get(usize::from(kind))?)))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            changes,
            first: *offsets.first()?,
            rule,
        })
    }

    fn at(&self, seconds: i64) -> Option<i64> {
        let next = self.changes.partition_point(|(from, _)| *from <= seconds);
        match (&self.rule, next.checked_sub(1)) {
            (Some(rule), _) if next == self.changes.len() => rule.at(seconds),
            (_, Some(last)) => Some(self.changes[last].1),
            (_, None) => Some(self.first),
        }
    }
}

/// The six counts of a header, and what follows it.
type Block<'a> = ([usize; 6], &'a [u8]);

/// One block of a zone file, and where it ends.
#[cfg_attr(not(unix), allow(dead_code))]
fn block(bytes: &[u8], width: usize) -> Option<(Block<'_>, usize)> {
    if !bytes.starts_with(b"TZif") {
        return None;
    }
    let mut counts = [0; 6];
    for (count, bytes) in counts.iter_mut().zip(bytes.get(20..44)?.chunks_exact(4)) {
        *count = u32::from_be_bytes(bytes.try_into().ok()?) as usize;
        // More would not fit in the largest file.
        if *count > 65_536 {
            return None;
        }
    }
    let [utc, standard, leaps, times, types, letters] = counts;
    let size = times * (width + 1) + types * 6 + letters + leaps * (width + 4) + standard + utc;
    Some(((counts, bytes.get(44..44 + size)?), 44 + size))
}

/// The rule for the years to come, in the POSIX form.
#[cfg_attr(not(unix), allow(dead_code))]
struct Rule {
    usual: i64,
    summer: Option<(i64, Change, Change)>,
}

/// A day of the year, and the second of it.
#[cfg_attr(not(unix), allow(dead_code))]
struct Change {
    day: Day,
    second: i64,
}

#[cfg_attr(not(unix), allow(dead_code))]
enum Day {
    /// Month, week and weekday. Week 5 is the last one.
    Week(i64, i64, i64),
    /// Counted from 1, where 29 February has no number.
    Julian(i64),
    /// Counted from 0, with 29 February.
    Count(i64),
}

#[cfg_attr(not(unix), allow(dead_code))]
impl Rule {
    fn parse(text: &str) -> Option<Self> {
        let rest = letters(text)?;
        let (west, rest) = clock(rest)?;
        if rest.is_empty() {
            return Some(Self {
                usual: -west,
                summer: None,
            });
        }
        let rest = letters(rest)?;
        let (ahead, rest) = match clock(rest) {
            Some((west, rest)) => (-west, rest),
            None => (3600 - west, rest),
        };
        let (from, until) = rest.strip_prefix(',')?.split_once(',')?;
        Some(Self {
            usual: -west,
            summer: Some((ahead, Change::parse(from)?, Change::parse(until)?)),
        })
    }

    fn at(&self, seconds: i64) -> Option<i64> {
        let Some((summer, from, until)) = &self.summer else {
            return Some(self.usual);
        };
        let day = i32::try_from((seconds + self.usual).div_euclid(DAY)).ok()?;
        let year = crate::calendar::civil(day).0;
        let begins = from.of(year)? - self.usual;
        let ends = until.of(year)? - summer;
        let inside = match begins <= ends {
            true => (begins..ends).contains(&seconds),
            // South of the equator summer goes over the new year.
            false => !(ends..begins).contains(&seconds),
        };
        Some(if inside { *summer } else { self.usual })
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
impl Change {
    fn parse(text: &str) -> Option<Self> {
        let (day, time) = text.split_once('/').unwrap_or((text, "2"));
        let (second, "") = clock(time)? else {
            return None;
        };
        let number = |text: &str, from: i64, to: i64| {
            let all = text.bytes().all(|b| b.is_ascii_digit());
            let number = text.parse().ok().filter(|_| all)?;
            (from..=to).contains(&number).then_some(number)
        };
        let day = if let Some(text) = day.strip_prefix('M') {
            let mut parts = text.splitn(3, '.');
            Day::Week(
                number(parts.next()?, 1, 12)?,
                number(parts.next()?, 1, 5)?,
                number(parts.next()?, 0, 6)?,
            )
        } else if let Some(text) = day.strip_prefix('J') {
            Day::Julian(number(text, 1, 365)?)
        } else {
            Day::Count(number(day, 0, 365)?)
        };
        Some(Self { day, second })
    }

    /// Seconds since 1970 in that year, on the clock of the place.
    fn of(&self, year: i64) -> Option<i64> {
        let first = |month: i64| crate::calendar::day_number(year, month, 1);
        let start = first(1)?;
        let day = match self.day {
            Day::Count(day) => start + day,
            Day::Julian(day) => {
                let leap = first(3)? - start == 60;
                start + day - i64::from(!leap || day < 60)
            }
            Day::Week(month, week, weekday) => {
                let from = first(month)?;
                let next = match month {
                    12 => from + 31,
                    _ => first(month + 1)?,
                };
                // 1970 began on a Thursday.
                let ahead = (weekday - (from + 4)).rem_euclid(7);
                let day = from + ahead + (week - 1) * 7;
                if day >= next { day - 7 } else { day }
            }
        };
        Some(day * DAY + self.second)
    }
}

/// Skips the name of a zone.
#[cfg_attr(not(unix), allow(dead_code))]
fn letters(text: &str) -> Option<&str> {
    if let Some(quoted) = text.strip_prefix('<') {
        return quoted.split_once('>').map(|(_, rest)| rest);
    }
    let end = text.find(|c: char| !c.is_ascii_alphabetic());
    let end = end.unwrap_or(text.len());
    (end >= 3).then(|| &text[end..])
}

/// `-1`, `+05:30` or `26:00:00` in seconds.
#[cfg_attr(not(unix), allow(dead_code))]
fn clock(text: &str) -> Option<(i64, &str)> {
    let west = text.starts_with('-');
    let mut rest = text.strip_prefix(['+', '-']).unwrap_or(text);
    let mut seconds = 0;
    for (place, unit) in [3600, 60, 1].into_iter().enumerate() {
        if place > 0 {
            match rest.strip_prefix(':') {
                Some(more) => rest = more,
                None => break,
            }
        }
        let end = rest.bytes().take_while(u8::is_ascii_digit).count();
        let number: i64 = rest[..end].parse().ok()?;
        if number > if place == 0 { 167 } else { 59 } {
            return None;
        }
        seconds += number * unit;
        rest = &rest[end..];
    }
    Some((if west { -seconds } else { seconds }, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(text: &str) -> i64 {
        crate::dates::parse_moment(text).unwrap().ms / 1000
    }

    #[test]
    fn a_rule_says_when_summer_is() {
        for (rule, at, hours) in [
            ("GMT0BST,M3.5.0/1,M10.5.0", "2026-03-29T00:59:59Z", 0.),
            ("GMT0BST,M3.5.0/1,M10.5.0", "2026-03-29T01:00:00Z", 1.),
            ("GMT0BST,M3.5.0/1,M10.5.0", "2026-10-25T00:59:59Z", 1.),
            ("GMT0BST,M3.5.0/1,M10.5.0", "2026-10-25T01:00:00Z", 0.),
            ("EST5EDT,M3.2.0,M11.1.0", "2026-07-01T00:00:00Z", -4.),
            ("EST5EDT,M3.2.0,M11.1.0", "2026-12-24T00:00:00Z", -5.),
            ("AEST-10AEDT,M10.1.0,M4.1.0/3", "2026-12-31T23:00:00Z", 11.),
            ("AEST-10AEDT,M10.1.0,M4.1.0/3", "2026-07-01T00:00:00Z", 10.),
            ("<+0530>-5:30", "2026-07-01T00:00:00Z", 5.5),
            ("AAA0BBB,J60/0,J61/0", "2024-03-01T12:00:00Z", 1.),
            ("AAA0BBB,59/0,60/0", "2024-02-29T12:00:00Z", 1.),
        ] {
            let found = Rule::parse(rule).unwrap().at(seconds(at)).unwrap();
            assert_eq!(found as f64 / 3600., hours, "{rule} {at}");
        }
        for wrong in [
            "",
            "Z",
            "GMT",
            "GMT0BST",
            "GMT0BST,M3",
            "GMT0BST,M13.1.0,M1.1.0",
            "GMT999",
        ] {
            assert!(Rule::parse(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn a_broken_file_is_no_zone() {
        let mut bytes = b"TZif2".to_vec();
        bytes.resize(44, 0);
        assert!(Zone::parse(&bytes).is_none());
        bytes[32..36].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Zone::parse(&bytes).is_none());
        for end in 0..44 {
            assert!(Zone::parse(&bytes[..end]).is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_files_of_the_system_are_read() {
        for (place, at, minutes) in [
            ("Europe/London", "2026-07-01T00:00:00Z", 60),
            ("Europe/London", "2026-12-24T00:00:00Z", 0),
            ("America/New_York", "2039-07-01T00:00:00Z", -240),
            ("Asia/Kolkata", "2026-07-01T00:00:00Z", 330),
        ] {
            // A small Linux image has none.
            let Some(zone) = file(&format!("{FOLDER}/{place}")) else {
                continue;
            };
            assert_eq!(zone.at(seconds(at)), Some(minutes * 60), "{place} {at}");
        }
        assert!(named("../../etc/passwd").is_none());
    }
}
