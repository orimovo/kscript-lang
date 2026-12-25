//! `date` and `datetime`: what they read, count and refuse.
use crate::support::program::{Program, documented, rejects};

#[test]
fn a_date_is_a_day() {
    Program::new(
        r#"struct Booking { from: date, until: date?, at: datetime? = null }
let due: date = "2027-01-31"
let start: date = " 2026-12-24 "
echo due - start
echo start + 7d
echo due - 31d
echo 1d + due
echo due > start
echo due == "2027-01-31"
echo "2028-02-29" > due
echo "{due.year} {due.month} {due.day}"
let days: list<date> = ["2027-01-31", "0001-01-01", "9999-12-31", "2026-02-01"]
echo days->sortBy(fn(day) => day)->join(" ")
let booking: Booking = {from: "2027-02-01", until: null}
echo booking->toJson()
fn read(data: any): Booking => data
let back = read('{"until":null,"from":"2024-02-29","at":"2024-02-29T01:02:03.004-03:30"}'->parseJson())
echo back.from + 366d
echo back.at?.offset
echo back.at?.date
echo due->type()
echo "due {due}"
echo due->toString().length
let loose: any = due
echo loose + 1d
echo due->toJson()
echo loose->toJson()"#,
    )
    .prints(
        r#"5w3d
2026-12-31
2026-12-31
2027-02-01
true
true
true
2027 1 31
0001-01-01 2026-02-01 2027-01-31 9999-12-31
{"at":null,"from":"2027-02-01","until":null}
2025-03-01
-3h30m
2024-02-29
date
due 2027-01-31
10
2027-02-01
"2027-01-31"
"2027-01-31""#,
    );
}

#[test]
fn a_moment_keeps_its_offset() {
    Program::new(
        r#"let at: datetime = "2026-12-24T09:12:03+01:00"
let same: datetime = "2026-12-24T08:12:03Z"
echo at
echo at == same
echo at === same
echo at <= same
echo at + 1h30m
echo at - 1d
echo at - same
echo same + 5ms
echo "{at.hour} {at.minute} {at.second} {(same + 5ms).millisecond} {at.offset} {at.date}"
echo at->withOffset(-5h)
echo at->withOffset(0s) - at
let late: datetime = "2026-12-31t23:30z"
echo late
echo late->withOffset(1h).date
echo late + 1h
let far: datetime = "2026-12-24T09:12:03.123456789-00:00"
echo far"#,
    )
    .prints(
        "2026-12-24T09:12:03+01:00\ntrue\nfalse\ntrue\n2026-12-24T10:42:03+01:00\n2026-12-23T09:12:03+01:00\n0s\n2026-12-24T08:12:03.005Z\n9 12 3 5 1h 2026-12-24\n2026-12-24T03:12:03-05:00\n0s\n2026-12-31T23:30:00Z\n2027-01-01\n2027-01-01T00:30:00Z\n2026-12-24T09:12:03.123Z",
    );
}

#[test]
fn what_is_no_date_is_refused() {
    for text in [
        "2027-02-29",
        "2027-13-01",
        "2027-00-01",
        "2027-01-00",
        "2027-1-1",
        "0000-01-01",
        "10000-01-01",
        "2027-01-01T00:00:00Z",
        "+027-01-01",
        "",
    ] {
        Program::new(&format!(
            "let text = \"{text}\"\nfn read(day: date): date => day\necho read(text)"
        ))
        .stops("KS_DATE");
    }
    for text in [
        "2027-01-01",
        "2027-01-01T09:00:00",
        "2027-01-01T24:00:00Z",
        "2027-01-01T09:60:00Z",
        "2027-01-01T09:00:60Z",
        "2027-01-01T09:00:00+24:00",
        "2027-01-01T09:00:00.Z",
        "0000-12-31T23:30:00-01:00",
        "2027-01-01T09:00:00+0100",
    ] {
        Program::new(&format!(
            "let text = \"{text}\"\nfn read(at: datetime): datetime => at\necho read(text)"
        ))
        .stops("KS_DATE");
    }
    rejects(
        "let due: date = \"2027-02-31\"",
        "KS_DATE",
        "\"2027-02-31\"",
    );
    Program::new("let last: date = \"9999-12-31\"\necho last + 1d").stops("KS_DATE");
    Program::new("let day: date = \"2027-01-01\"\nlet by = 5h\necho day + by").stops("KS_OPERATOR");
}

#[test]
fn a_date_and_a_moment_do_not_mix() {
    let both = "let day: date = \"2027-01-01\"\nlet at: datetime = \"2027-01-01T00:00:00Z\"\n";
    for (line, offending) in [
        ("echo day < at", "day < at"),
        ("echo at == day", "at == day"),
        ("echo day - at", "day - at"),
        ("echo day + 1", "day + 1"),
        ("echo day + day", "day + day"),
    ] {
        rejects(&format!("{both}{line}"), "KS_OPERATOR", offending);
    }
    rejects(&format!("{both}let wrong: date = at"), "KS_TYPE", "at");
}

#[test]
fn the_documented_dates_run() {
    documented("native-types.md", "## Dates and times");
}

#[test]
fn completion_offers_the_calls_and_the_members() {
    for (source, expected) in [
        ("let now = datetime.n", "now()"),
        ("let now = date.t", "today()"),
        ("let id = uuid.v", "v7()"),
        ("let day: date = \"2027-01-01\"\necho day.mon", "month"),
        ("let day: date = \"2027-01-01\"\necho day->isP", "isPast()"),
    ] {
        let found = Program::new(source).invoke("complete", &[&source.len().to_string()], 0);
        assert_eq!(found["items"], serde_json::json!([expected]), "{source}");
    }
}

#[test]
fn a_rule_compares_two_days() {
    let booking = "struct Booking {\n    from: date\n    until: date?\n    rule until == null or until >= from\n}\n\
        fn read(data: any): Booking => data\n";
    Program::new(&format!(
        "{booking}echo read({{from: \"2026-01-02\", until: \"2026-01-02\"}}).until\necho read({{from: \"2026-01-02\", until: null}}).from"
    ))
    .prints("2026-01-02\n2026-01-02");
    Program::new(&format!(
        "{booking}echo read({{from: \"2026-01-02\", until: \"2026-01-01\"}}).from"
    ))
    .stops("KS_REFINEMENT");
}
