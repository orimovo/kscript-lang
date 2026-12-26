use super::*;
use std::collections::BTreeMap;

fn values(entries: Vec<(&'static str, Val)>) -> Vec<(&'static str, Val)> {
    entries
}

fn written_as(message: &str, from: &str, fields: &[(&'static str, Val)]) -> (String, String) {
    let fields = || {
        let fields = fields.iter();
        fields.map(|(key, value)| (Cow::Borrowed(*key), value))
    };
    (
        json(1_766_567_523_120, 1, from, message, fields()),
        plain(1_766_567_523_120, 1, from, message, fields()),
    )
}

fn map(entries: Vec<(&str, Val)>) -> Val {
    let entries: crate::values::Entries = entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
    Map(crate::gc::Shared::new(entries))
}

/// As any other program reads the line.
fn read(line: &str) -> crate::values::Entries {
    match crate::codec::method(&Str(line.into()), "parseJson", &[]) {
        Ok(Map(entries)) => entries
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        other => panic!("{other:?} {line}"),
    }
}

fn list(items: Vec<Val>) -> Val {
    List(crate::gc::Shared::new(items))
}

#[test]
fn json_is_one_object_that_a_program_reads_back() {
    let deep = (0..200).fold(Null, |inner, _| list(vec![inner]));
    let fields = values(vec![
        ("a", Str("say \"hi\"\\\n\u{1b}[2J\u{85}\u{202e}é".into())),
        (
            "b",
            map(vec![("x", Int(1)), ("y", list(vec![Bool(true), Null]))]),
        ),
        ("c", Float(0.5)),
        ("d", Val::Duration(12)),
        ("e", Str("secret".into()).hide()),
    ]);
    let (line, _) = written_as("a \"b\"\nc", "db", &fields);
    assert!(!line.contains(['\n', '\u{1b}', '\u{85}', '\u{202e}']));
    let expected = [
        ("time", Str("2025-12-24T09:12:03.120Z".into())),
        ("level", Str("info".into())),
        ("message", Str("a \"b\"\nc".into())),
        ("logger", Str("db".into())),
        ("a", fields[0].1.clone()),
        ("b", fields[1].1.clone()),
        ("c", Float(0.5)),
        ("d", Str("12ms".into())),
        ("e", Str("<hidden>".into())),
    ];
    let expected = expected.into_iter().map(|(k, v)| (k.to_owned(), v));
    assert_eq!(read(&line), expected.collect());
    assert!(line.starts_with("{\"time\":"));
    let (line, _) = written_as("deep", "", &[("deep", deep)]);
    let read = read(&line);
    assert_eq!(read["cut"], Bool(true));
    assert!(!read.contains_key("logger"));
}

#[test]
fn a_line_has_a_largest_size_and_stays_whole() {
    let long = |c: char| Str(c.to_string().repeat(40_000).into());
    let many = list((0..40_000).map(Int).collect());
    let keys = map((0..5000).map(|n| (KEYS[n % 5], Int(n as i64))).collect());
    let name: &'static str = Box::leak("k\u{1}".repeat(9000).into_boxed_str());
    for value in [
        long('a'),
        long('\u{1}'),
        long('"'),
        long('é'),
        many,
        list(vec![long('\\'), keys]),
    ] {
        let (line, text) = written_as("m", "", &[("f", value.clone()), ("g", Int(1))]);
        assert!(
            line.len() <= LONGEST && line.len() > LONGEST / 4,
            "{}",
            line.len()
        );
        assert!(text.len() <= LONGEST && text.ends_with(" cut=true"));
        let read = read(&line);
        assert_eq!((&read["cut"], read.get("g")), (&Bool(true), None));
    }
    let (line, text) = written_as("m", "", &[(name, Int(1))]);
    assert!(line.len() < 200 && text.len() < 200);
    let (line, _) = written_as(&"m\n".repeat(20_000), &"n".repeat(20_000), &[]);
    let read = read(&line);
    assert!(line.len() <= LONGEST && read["cut"] == Bool(true));
}
const KEYS: [&str; 5] = ["a", "b", "c", "d", "e"];

#[test]
fn a_terminal_shows_a_field_so_that_it_is_clear_where_it_ends() {
    let fields = values(vec![
        ("id", Int(4)),
        ("took", Val::Duration(12)),
        ("who", Str("Ann Lee".into())),
        ("odd", Str("a=b".into())),
        ("none", Str("".into())),
        ("tags", list(vec![Str("x".into()), Int(1)])),
        ("key", Str("secret".into()).hide()),
    ]);
    let (_, line) = written_as("saved\n\u{1b}[31m", "db", &fields);
    let (_, rest) = line.split_once(" INFO  ").unwrap();
    assert_eq!(
        rest,
        "[db] saved\\n\\u001b[31m id=4 took=12ms who=\"Ann Lee\" odd=\"a=b\" none=\"\" \
         tags=[\"x\",1] key=<hidden>"
    );
}

#[test]
fn a_field_with_a_name_of_the_logger_gets_one_that_is_free() {
    let taken = ["message", "message_", "message__", "cut", "name", "times"];
    let name = |key| named(key, |name| taken.contains(&name)).into_owned();
    assert_eq!(
        taken.map(name).join(" "),
        "message___ message_ message__ cut_ name times"
    );
    for own in OWN {
        assert_eq!(named(own, |_| false), format!("{own}_"));
    }
}

#[test]
fn a_failed_request_names_places_of_the_program_once() {
    // Function 1 is in the first file, function 2 in the second.
    let table = "a.kscript\tb.kscript\n1\t0\tone\t0 2:5 4 3:9\n2\t1\ttwo\t3 1:4";
    let found = places(&[(1, 4), (1, 5), (2, 3), (9, 0), (1, 0)], table);
    assert_eq!(found, ["a.kscript:3", "b.kscript:1", "a.kscript:2"]);
    assert_eq!(places(&[(1, 4)], ""), [""; 0]);
    let deep: Vec<_> = (0..4000).map(|n| (1 + n % 2, 4)).collect();
    assert_eq!(places(&deep, table).len(), CALLS + 1);
}
