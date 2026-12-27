//! Sums with `date` and `datetime`, and what they ask the clock.
#[cfg(feature = "host")]
use crate::support::program::documented;
use crate::support::program::{Program, rejects};

/// Worked out by Python's datetime: a day, days to add, and the day found.
const DAYS: [(&str, i64, &str); 40] = [
    ("2024-02-28", 2, "2024-03-01"),
    ("2023-02-28", 1, "2023-03-01"),
    ("1900-02-28", 1, "1900-03-01"),
    ("2000-02-28", 1, "2000-02-29"),
    ("0001-01-01", 365, "0002-01-01"),
    ("9999-12-30", 1, "9999-12-31"),
    ("1970-01-01", -1, "1969-12-31"),
    ("2024-12-31", 1, "2025-01-01"),
    ("2024-03-01", -1, "2024-02-29"),
    ("3719-10-10", -20228, "3664-05-22"),
    ("4535-01-01", -33672, "4442-10-23"),
    ("0832-10-30", 30239, "0915-08-16"),
    ("1081-12-15", 7931, "1103-09-03"),
    ("6693-07-07", -32398, "6604-10-24"),
    ("5828-03-13", -11860, "5795-09-22"),
    ("0431-08-03", -28735, "0352-11-30"),
    ("4980-10-26", 14810, "5021-05-15"),
    ("0803-03-12", -8456, "0780-01-16"),
    ("1042-09-18", 32226, "1130-12-12"),
    ("4876-01-06", -32253, "4787-09-17"),
    ("9496-04-02", 34115, "9589-08-28"),
    ("1422-09-12", -10740, "1393-04-16"),
    ("7242-11-12", 36414, "7342-07-25"),
    ("0711-05-28", 35642, "0808-12-26"),
    ("6725-02-18", 11993, "6757-12-20"),
    ("0570-06-19", -11023, "0540-04-14"),
    ("0535-12-09", 32963, "0626-03-10"),
    ("9859-04-28", -22545, "9797-08-05"),
    ("3326-10-06", 14937, "3367-08-29"),
    ("1657-07-27", 30868, "1742-01-31"),
    ("1353-09-06", 34830, "1449-01-16"),
    ("3543-06-28", 33434, "3635-01-10"),
    ("9373-01-30", -16312, "9328-06-03"),
    ("1184-06-14", 36231, "1283-08-25"),
    ("6560-06-28", -15376, "6518-05-24"),
    ("4277-06-21", -27230, "4202-12-02"),
    ("6291-02-01", -31771, "6204-02-07"),
    ("6481-12-27", -32188, "6393-11-11"),
    ("7109-06-21", -13005, "7073-11-11"),
    ("5701-08-20", 29693, "5782-12-06"),
];

/// The same for moments and seconds.
const MOMENTS: [(&str, i64, &str); 20] = [
    ("7006-06-15T18:59:29Z", -223507796, "6999-05-15T21:29:33Z"),
    ("4912-04-26T05:44:49Z", -475806723, "4897-03-28T05:12:46Z"),
    ("1342-10-10T16:31:56Z", -262391578, "1334-06-17T17:58:58Z"),
    ("7354-05-20T02:07:32Z", -102088076, "7351-02-23T12:19:36Z"),
    ("2703-06-05T15:26:02Z", 434982632, "2717-03-18T03:56:34Z"),
    ("1272-09-19T10:21:44Z", -247997635, "1264-11-10T02:07:49Z"),
    ("9739-08-19T14:04:53Z", -799004133, "9714-04-24T20:29:20Z"),
    ("4423-08-23T21:04:03Z", 570152711, "4441-09-16T20:49:14Z"),
    ("5073-11-19T21:52:28Z", -388835753, "5061-07-25T11:56:35Z"),
    ("6321-11-12T00:29:22Z", -639118861, "6301-08-11T19:28:21Z"),
    ("1919-08-02T06:49:18Z", -722243993, "1896-09-10T23:29:25Z"),
    ("4057-07-13T15:05:10Z", -35377407, "4056-05-30T04:01:43Z"),
    ("6581-09-09T04:52:27Z", 855392516, "6608-10-18T13:54:23Z"),
    ("9015-05-23T13:22:43Z", 898789634, "9043-11-15T05:09:57Z"),
    ("6234-04-05T02:11:09Z", -501876421, "6218-05-10T08:04:08Z"),
    ("3823-01-16T18:11:16Z", -394558370, "3810-07-17T02:38:26Z"),
    ("0068-03-14T17:23:39Z", 216208520, "0075-01-20T03:18:59Z"),
    ("5221-03-23T16:39:41Z", 452128621, "5235-07-21T15:56:42Z"),
    ("0885-08-28T21:51:35Z", -157372719, "0880-09-02T11:12:56Z"),
    ("6522-07-13T03:30:40Z", -140055997, "6518-02-03T03:04:03Z"),
];

#[test]
fn days_and_moments_move_as_the_calendar_does() {
    let mut source = String::new();
    let mut expected = vec![];
    let sums = DAYS.iter().map(|row| ("date", "1d", row));
    for (kind, unit, (from, by, to)) in
        sums.chain(MOMENTS.iter().map(|row| ("datetime", "1s", row)))
    {
        source += &format!(
            "{{\n    let a: {kind} = \"{from}\"\n    let b: {kind} = \"{to}\"\n    \
             echo \"{{a + {by} * {unit}}} {{b - {by} * {unit}}} {{b - a == {by} * {unit}}}\"\n}}\n"
        );
        expected.push(format!("{to} {from} true"));
    }
    let source = source.replace("{\n    let a", "if true {\n    let a");
    Program::new(&source).prints(&expected.join("\n"));
}

#[test]
fn a_sum_that_has_no_answer_says_why() {
    for (sum, code) in [
        ("day + 1h", "KS_DAYS"),
        ("day - 36h", "KS_DAYS"),
        ("last + 1d", "KS_DATE"),
        ("first - 1d", "KS_DATE"),
        ("end + 1s", "KS_DATETIME"),
        ("end + 9000000000000000000 * 1ms", "KS_DATETIME"),
    ] {
        Program::new(&format!(
            "let day: date = \"2026-12-26\"\nlet first: date = \"0001-01-01\"\nlet last: date = \"9999-12-31\"\n\
             let end: datetime = \"9999-12-31T23:59:59Z\"\necho {sum}"
        ))
        .stops(code);
    }
}

#[test]
fn a_sum_of_two_kinds_is_refused_before_it_runs() {
    let given = "let day: date = \"2026-12-26\"\nlet at: datetime = \"2026-12-26T10:00:00Z\"\n";
    for sum in [
        "day - at",
        "day + at",
        "day + day",
        "day * 2",
        "1h - at",
        "day + 1",
    ] {
        rejects(&format!("{given}echo {sum}"), "KS_OPERATOR", sum);
    }
}

#[test]
fn a_moment_holds_whole_seconds() {
    Program::new(
        "let at: datetime = \"2026-12-26T10:00:00Z\"\necho at + 1500ms\necho at - 1ms\necho 1h + at",
    )
    .prints("2026-12-26T10:00:01Z\n2026-12-26T09:59:59Z\n2026-12-26T11:00:00Z");
}

#[cfg(feature = "host")]
#[test]
fn now_is_between_yesterday_and_tomorrow() {
    Program::new(
        "let now = datetime.now()\nlet day = date.today()\n\
         echo [now->isToday(), (now - 1h)->isPast(), (now + 1h)->isFuture(), now + 48h > now]\n\
         echo [day->isToday(), day->isPast(), day->isFuture(), (day - 1d)->isPast(), (day + 1d)->isFuture()]\n\
         echo [now.type(), day.type()]"
            .replace(".type()", "->type()")
            .as_str(),
    )
    .prints("[true, true, true, true]\n[true, false, false, true, true]\n[datetime, date]");
}

#[test]
fn a_name_of_the_file_hides_the_call() {
    Program::new("let date = {today: fn(): int => 3}\necho (date.today)()").prints("3");
    rejects("echo date.now()", "KS_CALL", "date.now");
    rejects("echo datetime.now(1)", "KS_ARGUMENT", "datetime.now(1)");
}

#[cfg(feature = "host")]
#[test]
fn a_default_can_be_now() {
    Program::new(
        "fn note(text: string, at: datetime = datetime.now()): bool => at->isToday()\necho note(\"a\")",
    )
    .prints("true");
}

#[cfg(feature = "host")]
#[test]
fn the_documented_sums_run() {
    documented("native-types.md", "### Sums with dates, and now");
}
