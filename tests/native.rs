use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-domains-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let script = Self(dir);
        fs::write(script.0.join("main.test.kscript"), source).unwrap();
        script
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.test.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            json["result"].take()
        } else {
            json["diagnostics"][0].take()
        }
    }

    fn native(&self) -> std::process::Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }
}

#[test]
fn checked_network_values_and_version_precedence_on_both_backends() {
    let s = Script::new(
        r#"
let site: cidr = "192.168.0.99/24"
let ip: ip = "192.168.0.12"
assert(ip in site)
assert(ip->in("0.0.0.0/0"))
assert(site == "192.168.0.0/24")
assert(site.last - ip == 243)
assert(ip > "192.168.0.9")
assert(3 + ip == "192.168.0.15")
assert(ip - 3 == "192.168.0.9")
assert(ip.isPrivate and not ip.isLoopback)
let all: cidr = "::/0"
let local: ip = "[::1]"
assert(local.version == 6 and local.isLoopback)
assert(all->contains(local) and not all->contains(ip))
assert(all.last == "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff")
let one: cidr = "2001:db8::c/128"
assert(one.network == one.last and one.size == 1)
let v: semver = "v1.10.0-rc.10+abc"
assert(v > "1.10.0-rc.2" and v < "1.10.0")
assert(v == "1.10.0-rc.10+build.2" and v != "1.10.0-rc.9")
assert(v->bump("patch") == "1.10.0")
assert(v->compare("1.9.0") == 1)
assert(v->satisfies(">=1.9.0 <2.0.0") and not v->satisfies("~1.10"))
assert(v->satisfies("0.x || ^1.2.0") and not v->satisfies("1.9.*"))
let init: semver = "0.0.3"
assert(not init->satisfies("^0.0.2"))
assert(init->satisfies("^0.0.3"))
let tag: slug = "order-by-id"
let code: hex = "0x00fF"
let hw: mac = "001a.2B3C.4d5e"
let port: port = 443
let lo: port = "80"
assert(port > lo and port == 443)
assert(code.bytes == 2 and code->toNumber() == 255)
let text: string = code
assert(text == "00ff")
// A live component carries each changed field as JSON.
let kept = [ip->toJson(), site->toJson(), hw->toJson(), port->toJson(), v->toJson(), code->toJson(), tag->toJson()]
for text in kept { assert(text->parseJson()->type() == "string") }
assert(tag->toJson()->parseJson() == "order-by-id")
echo tag.words->join(" ")
echo "{site} {site.size} {v} {v.prerelease} {hw} {port}"
"#,
    );
    let expected = "order by id\n192.168.0.0/24 256 1.10.0-rc.10+abc rc.10 00:1a:2b:3c:4d:5e 443";
    assert_eq!(s.invoke("run", &[], 0)["output"], expected);
    let out = s.native();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn dates_and_times_are_checked_ordered_and_written_in_one_form() {
    let s = Script::new(
        r#"
struct Entry { due: date, at: datetime }
let due: date = " 2028-02-29 "
let at: datetime = "2026-12-31t23:30:05.999-01:30"
echo "{due} {at}"
echo "{due.year} {due.month} {due.day} {at.date} {at.year} {at.hour} {at.minute} {at.second}"
let next: date = "2028-03-01"
assert(due < next and due == "2028-02-29" and due != next and next >= "2028-03-01")
assert(at > "2027-01-01T00:00:00Z" and at == "2027-01-01T02:00:05+01:00")
let text: string = due
assert(text == "2028-02-29" and due->type() == "date" and at->type() == "datetime")
// Each form of one moment prints the same, and every text has the same width.
let same: list<datetime> = ["2026-06-01 12:00+02:00", "2026-06-01T10:00:00Z", "2026-06-01t10:00:00.000001z", "2026-05-31T23:00:00-11:00"]
for one in same { assert(one == "2026-06-01T10:00:00Z" and "{one}".length == 20) }
// An offset may move a moment over a month, a year or a leap day.
let over: datetime = "2028-03-01T00:30:00+01:00"
let back: datetime = "2026-12-31T23:30:00-01:00"
echo "{over} {back}"
let entry: Entry = '{"due": "2026-01-02", "at": "2026-01-02T03:04:05+00:00"}'->parseJson()
echo entry->toJson()
let form = Entry.fromForm({due: "2028-02-29", at: "2026-01-02T03:04:05+01:00"})
echo "{form.due} {form.at}"
fn taken(text: string): bool {
    let _: date = text catch Type => return false
    return true
}
assert(taken("2028-02-29") and not taken("2027-02-29"))
"#,
    );
    let expected = "2028-02-29 2027-01-01T01:00:05Z\n2028 2 29 2027-01-01 2027 1 0 5\n2028-02-29T23:30:00Z 2027-01-01T00:30:00Z\n{\"at\":\"2026-01-02T03:04:05Z\",\"due\":\"2026-01-02\"}\n2028-02-29 2026-01-02T02:04:05Z";
    assert_eq!(s.invoke("run", &[], 0)["output"], expected);
    let out = s.native();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn text_reads_as_a_date_or_a_time_by_the_rule_of_the_literal() {
    let s = Script::new(
        r#"
// Text whose type is not known before it runs, as a column or JSON gives it.
let row = '{"day": " 2028-02-29 ", "at": "2026-12-31t23:30:05.999-01:30"}'->parseJson()
let day = row.day->toDate()
let at = row.at->toDateTime()
assert(day->type() == "date" and day.year == 2028 and day.day == 29 and day == "2028-02-29")
assert(at->type() == "datetime" and at.year == 2027 and at == "2027-01-01T01:00:05Z")
let written: string = "2026-03-01"
let checked: date = written->toDate()
assert(checked.month == 3 and "2026-03-01T12:00:00+02:00"->toDateTime().hour == 10)
let none: string? = null
assert(none?->toDate() == null and none?->toDateTime() == null)
fn dayRefused(text: string): bool {
    let _ = text->toDate() catch Type => return true
    return false
}
fn timeRefused(text: string): bool {
    let _ = text->toDateTime() catch Type => return true
    return false
}
// A date with a time is not a date, and a time without its offset is not one.
for text in ["", "today", "2026-02-29", "2026-1-02", "26-01-02", "2026-01-02T00:00:00Z", "2026-01-02 10:00"] { assert(dayRefused(text)) }
for text in ["", "now", "2026-01-02", "2026-01-02T10:00:00", "2026-02-30T10:00:00Z", "2026-01-02T24:00:00Z", "2026-01-02T10:00:00+0100"] { assert(timeRefused(text)) }
echo "{day} {at}"
"#,
    );
    let expected = "2028-02-29 2027-01-01T01:00:05Z";
    assert_eq!(s.invoke("run", &[], 0)["output"], expected);
    let out = s.native();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, format!("{expected}\n").as_bytes());
    for source in [
        "echo '2026-02-29'->toDate()",
        "echo '2026-01-02'->toDateTime()",
    ] {
        assert_eq!(Script::new(source).invoke("run", &[], 3)["code"], "KS_TYPE");
    }
}

#[test]
fn malformed_literals_and_dynamic_boundaries_have_precise_diagnostics() {
    for (kind, literal, code) in [
        ("ip", "'1.2.3.999'", "KS_IP"),
        ("ip", "'fe80::1%7'", "KS_IP"),
        ("cidr", "'::1/129'", "KS_CIDR"),
        ("cidr", "'127.0.0.1/33'", "KS_CIDR"),
        ("semver", "'1.2.03'", "KS_SEMVER"),
        ("semver", "'1.2.3-rc..1'", "KS_SEMVER"),
        ("hex", "'0x'", "KS_HEX"),
        ("hex", "'aZ'", "KS_HEX"),
        ("mac", "'abcd'", "KS_MAC"),
        ("port", "0", "KS_PORT"),
        ("port", "65536", "KS_PORT"),
        ("slug", "'bad--tag'", "KS_SLUG"),
        ("date", "'2026-02-29'", "KS_DATE"),
        ("date", "'1900-02-29'", "KS_DATE"),
        ("date", "'2026-04-31'", "KS_DATE"),
        ("date", "'2026-13-01'", "KS_DATE"),
        ("date", "'2026-00-10'", "KS_DATE"),
        ("date", "'0000-01-01'", "KS_DATE"),
        ("date", "'2026-1-02'", "KS_DATE"),
        ("date", "'26-01-02'", "KS_DATE"),
        ("date", "'2026-01-02T00:00:00Z'", "KS_DATE"),
        ("date", "''", "KS_DATE"),
        ("datetime", "'2026-01-02'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T10:00:00'", "KS_DATETIME"),
        ("datetime", "'2026-02-30T10:00:00Z'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T24:00:00Z'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T10:60:00Z'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T10:00:60Z'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T10:00:00+24:00'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T10:00:00+0100'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T10:00:00.Z'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T10Z'", "KS_DATETIME"),
        ("datetime", "'0001-01-01T00:00:00+01:00'", "KS_DATETIME"),
        ("datetime", "'9999-12-31T23:00:00-01:00'", "KS_DATETIME"),
        ("datetime", "'2026-01-02T10:00:00Zé'", "KS_DATETIME"),
    ] {
        let prefix = format!("// 🧭\nlet x: {kind} = ");
        let s = Script::new(&format!("{prefix}{literal}"));
        let error = s.invoke("check", &[], 3);
        assert_eq!(error["code"], code);
        assert_eq!(error["start"], prefix.len());
        assert_eq!(error["end"], prefix.len() + literal.len());
    }
    for (i, (source, code)) in [
        ("let ip: ip = '255.255.255.255'\necho ip + 1", "KS_OVERFLOW"),
        ("let data = '1.2'\nlet v: semver = data", "KS_SEMVER"),
        (
            "let v: semver = '1.0.0'\necho v->satisfies('^broken')",
            "KS_SEMVER_RANGE",
        ),
        (
            "let a: ip = '::1'\nlet b: ip = '127.0.0.1'\necho a - b",
            "KS_IP_VERSION",
        ),
        (
            "let raw: hex = 'FFFFFFFFFFFFFFFF'\necho raw->toNumber()",
            "KS_OVERFLOW",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let s = Script::new(source);
        assert_eq!(s.invoke("run", &[], 3)["code"], code);
        if i < 2 {
            let out = s.native();
            assert_eq!(out.status.code(), Some(3));
            assert!(String::from_utf8(out.stderr).unwrap().starts_with(code));
        }
    }
}

#[test]
fn editor_offers_typed_members_once() {
    for (t, suffix, item) in [
        ("ip", ".isL", "isLoopback"),
        ("cidr", "->con", "contains()"),
        ("semver", "->sat", "satisfies()"),
        ("slug", ".wo", "words"),
        ("hex", "->toN", "toNumber()"),
        ("date", ".ye", "year"),
        ("datetime", ".sec", "second"),
    ] {
        let prefix = format!("fn demo(value: {t}) => value{suffix}");
        let s = Script::new(&format!("{prefix}XX"));
        let result = s.invoke("complete", &[&prefix.len().to_string()], 0);
        assert_eq!(result["items"], json!([item]));
        assert_eq!(result["end"], prefix.len() + 2);
    }
}

#[test]
fn method_results_cannot_bypass_nested_collection_limits() {
    let script = Script::new("var x = {}\nfor i in 0..100 { x = x->set('item', x) }");
    assert_eq!(script.invoke("run", &[], 3)["code"], "KS_VALUE_LIMIT");
    let native = script.native();
    assert_eq!(native.status.code(), Some(3));
    assert!(native.stderr.starts_with(b"KS_VALUE_LIMIT "));
}
