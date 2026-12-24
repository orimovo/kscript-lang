//! `date` and `datetime`: days, and moments with the offset they are shown
//! in. The calendar is the Gregorian one, for the years 1 to 9999.
use crate::{
    domain::Domain,
    values::Val::{self, Bool, Duration, Int, Native},
};
use std::fmt;

const WRONG: &str = "KS_DATE";
const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;
/// The first and last day, counted from 1970-01-01.
const FIRST: i64 = -719_162;
const LAST: i64 = 2_932_896;

type Checked<T> = Result<T, &'static str>;
type ValueResult = Result<Val, String>;

/// A moment in milliseconds since 1970, and the minutes its place is ahead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub ms: i64,
    pub offset: i16,
}

fn days(year: i64, month: i64, day: i64) -> i64 {
    // Years start in March here, so the leap day comes last.
    let year = if month > 2 { year } else { year - 1 };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The year, month and day of a day number.
pub fn civil(day: i32) -> (i64, i64, i64) {
    let day = i64::from(day) + 719_468;
    let (era, left) = (day.div_euclid(146_097), day.rem_euclid(146_097));
    let of_era = (left - left / 1460 + left / 36_524 - left / 146_096) / 365;
    let left = left - (365 * of_era + of_era / 4 - of_era / 100);
    let at = (5 * left + 2) / 153;
    let month = (at + 2) % 12 + 1;
    let year = era * 400 + of_era + i64::from(month <= 2);
    (year, month, left - (153 * at + 2) / 5 + 1)
}

/// Days since 1970-01-01 of a day in the years 1 to 9999.
#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub fn day_number(year: i64, month: i64, number: i64) -> Option<i64> {
    day(days(year, month, number)).ok().map(i64::from)
}

fn day(n: i64) -> Checked<i32> {
    match n {
        FIRST..=LAST => Ok(n as i32),
        _ => Err(WRONG),
    }
}

fn moment(ms: i64, offset: i16) -> Checked<Moment> {
    let at = Moment { ms, offset };
    day(at.local()?.div_euclid(DAY)).map(|_| at)
}

impl Moment {
    /// Milliseconds on the clock of its place.
    fn local(self) -> Checked<i64> {
        let ahead = i64::from(self.offset) * MINUTE;
        self.ms.checked_add(ahead).ok_or(WRONG)
    }
    pub fn date(self) -> Checked<i32> {
        day(self.local()?.div_euclid(DAY))
    }
}

/// `count` digits at the start of `text`, and what follows.
fn digits(text: &str, count: usize) -> Checked<(i64, &str)> {
    let (number, rest) = text.split_at_checked(count).ok_or(WRONG)?;
    if !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(WRONG);
    }
    Ok((number.parse().map_err(|_| WRONG)?, rest))
}

fn after<'a>(text: &'a str, mark: &str) -> Checked<&'a str> {
    text.strip_prefix(mark).ok_or(WRONG)
}

fn date_part(text: &str) -> Checked<(i32, &str)> {
    let (year, rest) = digits(text, 4)?;
    let (month, rest) = digits(after(rest, "-")?, 2)?;
    let (number, rest) = digits(after(rest, "-")?, 2)?;
    if !(1..=12).contains(&month) || number == 0 {
        return Err(WRONG);
    }
    let found = day(days(year, month, number))?;
    // The 31st of a shorter month is a day of the next one.
    if civil(found) != (year, month, number) {
        return Err(WRONG);
    }
    Ok((found, rest))
}

pub fn parse_date(text: &str) -> Checked<i32> {
    match date_part(text)? {
        (day, "") => Ok(day),
        _ => Err(WRONG),
    }
}

/// `2026-12-24T09:12:03.250+01:00`. Seconds and their parts may be left out,
/// and the offset may not.
pub fn parse_moment(text: &str) -> Checked<Moment> {
    let clock = |hour, minute, second| {
        (hour < 24 && minute < 60 && second < 60)
            .then_some((hour * 60 + minute) * MINUTE + second * 1000)
            .ok_or(WRONG)
    };
    let (day, rest) = date_part(text)?;
    let rest = rest.strip_prefix(['T', 't', ' ']).ok_or(WRONG)?;
    let (hour, rest) = digits(rest, 2)?;
    let (minute, mut rest) = digits(after(rest, ":")?, 2)?;
    let (mut second, mut part) = (0, 0);
    if let Some(more) = rest.strip_prefix(':') {
        (second, rest) = digits(more, 2)?;
        if let Some(more) = rest.strip_prefix('.') {
            let count = more.bytes().take_while(u8::is_ascii_digit).count();
            if !(1..=9).contains(&count) {
                return Err(WRONG);
            }
            let kept = count.min(3);
            part = digits(more, kept)?.0 * [100, 10, 1][kept - 1];
            rest = &more[count..];
        }
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let west = rest.starts_with('-');
            let rest = rest.strip_prefix(['+', '-']).ok_or(WRONG)?;
            let (hours, rest) = digits(rest, 2)?;
            let (minutes, rest) = digits(after(rest, ":")?, 2)?;
            if !rest.is_empty() {
                return Err(WRONG);
            }
            clock(hours, minutes, 0)?;
            let ahead = hours * 60 + minutes;
            if west { -ahead } else { ahead }
        }
    };
    let local = i64::from(day) * DAY + clock(hour, minute, second)? + part;
    moment(local - offset * MINUTE, offset as i16)
}

pub fn write_date(day: i32, out: &mut fmt::Formatter<'_>) -> fmt::Result {
    let (year, month, day) = civil(day);
    write!(out, "{year:04}-{month:02}-{day:02}")
}

pub fn write_moment(at: Moment, out: &mut fmt::Formatter<'_>) -> fmt::Result {
    // Every moment was checked when it was made.
    let local = at.local().map_err(|_| fmt::Error)?;
    write_date(local.div_euclid(DAY) as i32, out)?;
    let ms = local.rem_euclid(DAY);
    let (minutes, ms) = (ms / MINUTE, ms % MINUTE);
    write!(
        out,
        "T{:02}:{:02}:{:02}",
        minutes / 60,
        minutes % 60,
        ms / 1000
    )?;
    if ms % 1000 != 0 {
        write!(out, ".{:03}", ms % 1000)?;
    }
    if at.offset == 0 {
        return out.write_str("Z");
    }
    let sign = if at.offset < 0 { '-' } else { '+' };
    let ahead = at.offset.unsigned_abs();
    write!(out, "{sign}{:02}:{:02}", ahead / 60, ahead % 60)
}

pub fn field(value: &Domain, name: &str) -> ValueResult {
    let (day, ms, offset) = match *value {
        Domain::Date(day) => (day, None, 0),
        Domain::Datetime(at) => (at.date()?, Some(at.local()?.rem_euclid(DAY)), at.offset),
        _ => return Err("KS_FIELD".into()),
    };
    let (year, month, number) = civil(day);
    Ok(Int(match (name, ms) {
        ("year", _) => year,
        ("month", _) => month,
        ("day", _) => number,
        ("hour", Some(ms)) => ms / (60 * MINUTE),
        ("minute", Some(ms)) => ms / MINUTE % 60,
        ("second", Some(ms)) => ms / 1000 % 60,
        ("millisecond", Some(ms)) => ms % 1000,
        ("offset", Some(_)) => return Ok(Duration(i64::from(offset) * MINUTE)),
        ("date", Some(_)) => return Ok(Native(Domain::Date(day))),
        _ => return Err("KS_FIELD".into()),
    }))
}

pub fn method(value: &Domain, name: &str, args: &[Val]) -> ValueResult {
    match (value, name, args) {
        // The same moment on the clock of another place.
        (Domain::Datetime(at), "withOffset", [offset]) => {
            let Duration(offset) = offset.clone().coerce("duration")? else {
                return Err("KS_TYPE".into());
            };
            if offset % MINUTE != 0 || offset.abs() >= DAY {
                return Err(WRONG.into());
            }
            Ok(Native(Domain::Datetime(moment(
                at.ms,
                (offset / MINUTE) as i16,
            )?)))
        }
        _ => Err("KS_METHOD".into()),
    }
}

/// `isPast`, `isToday` and `isFuture`, where the compiler adds the present.
pub fn against(value: &Val, name: &str, now: &Val) -> ValueResult {
    use std::cmp::Ordering::{Greater, Less};
    let Native(Domain::Datetime(now)) = now else {
        return Err("KS_TYPE".into());
    };
    let today = now.date()?;
    let (day, order) = match value {
        Native(Domain::Date(day)) => (*day, day.cmp(&today)),
        // Which day it is depends on where the clock is.
        Native(Domain::Datetime(at)) => (Moment { ms: at.ms, ..*now }.date()?, at.ms.cmp(&now.ms)),
        _ => return Err("KS_METHOD".into()),
    };
    Ok(Bool(match name {
        "#isPast" => order == Less,
        "#isFuture" => order == Greater,
        _ => day == today,
    }))
}

/// `date + 7d`, `datetime - 90m`, and what is between two of a kind.
pub fn arithmetic(left: &Val, op: &str, right: &Val) -> Option<ValueResult> {
    let shift = |value: &Domain, by: i64| -> Checked<Val> {
        let by = if op == "-" {
            by.checked_neg()
        } else {
            Some(by)
        }
        .ok_or(WRONG)?;
        Ok(Native(match *value {
            Domain::Date(_) if by % DAY != 0 => return Err("KS_OPERATOR"),
            Domain::Date(from) => Domain::Date(day(i64::from(from) + by / DAY)?),
            Domain::Datetime(at) => {
                Domain::Datetime(moment(at.ms.checked_add(by).ok_or(WRONG)?, at.offset)?)
            }
            _ => return Err("KS_OPERATOR"),
        }))
    };
    let done = match (left, op, right) {
        (Native(at @ (Domain::Date(_) | Domain::Datetime(_))), "+" | "-", Duration(by))
        | (Duration(by), "+", Native(at @ (Domain::Date(_) | Domain::Datetime(_)))) => {
            shift(at, *by)
        }
        (Native(Domain::Date(a)), "-", Native(Domain::Date(b))) => {
            Ok(Duration((i64::from(*a) - i64::from(*b)) * DAY))
        }
        (Native(Domain::Datetime(a)), "-", Native(Domain::Datetime(b))) => {
            Ok(Duration(a.ms - b.ms))
        }
        _ => return None,
    };
    Some(done.map_err(String::from))
}

/// The moment `ms` after 1970 began, on a clock `offset` minutes ahead.
#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub fn at(ms: i64, offset: i16) -> Checked<Val> {
    Ok(Native(Domain::Datetime(moment(ms, offset)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_day_has_one_date() {
        let mut last = (0, 12, 31);
        for n in FIRST..=LAST {
            let found = civil(n as i32);
            assert_eq!(days(found.0, found.1, found.2), n);
            assert!(found > last, "{found:?}");
            last = found;
        }
        assert_eq!((civil(FIRST as i32), last), ((1, 1, 1), (9999, 12, 31)));
        assert_eq!(civil(0), (1970, 1, 1));
    }
}
