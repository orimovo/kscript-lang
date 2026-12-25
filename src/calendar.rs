//! The days of the Gregorian calendar, for the years 1 to 9999.
/// The first and last day, counted from 1970-01-01.
const FIRST: i64 = -719_162;
const LAST: i64 = 2_932_896;

pub fn days(year: i64, month: i64, day: i64) -> i64 {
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

pub fn day(n: i64) -> Result<i32, &'static str> {
    match n {
        FIRST..=LAST => Ok(n as i32),
        _ => Err("KS_DATE"),
    }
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
