use super::*;
use std::collections::BTreeMap;

fn values(entries: Vec<(&'static str, Val)>) -> Vec<(&'static str, Val)> {
    entries
}

fn written_as(message: &str, from: &str, fields: &[(&'static str, Val)]) -> (String, String) {
    let fields = || fields.iter().map(|(key, value)| (*key, value));
    (
        json(1_766_567_523_120, 1, from, message, fields()),
        plain(1_766_567_523_120, 1, from, message, fields()),
    )
}

fn map(entries: Vec<(&str, Val)>) -> Val {
    let entries: BTreeMap<_, _> = entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
    Map(crate::gc::Shared::new(entries))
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
    let read: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        read,
        serde_json::json!({
            "time": "2025-12-24T09:12:03.120Z", "level": "info", "message": "a \"b\"\nc",
            "name": "db", "a": "say \"hi\"\\\n\u{1b}[2J\u{85}\u{202e}é",
            "b": {"x": 1, "y": [true, null]}, "c": 0.5, "d": "12ms", "e": "<hidden>",
        })
    );
    assert!(line.starts_with("{\"time\":"));
    let (line, _) = written_as("deep", "", &[("deep", deep)]);
    let read: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(read["cut"], true);
    assert!(read.get("name").is_none());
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
        let read: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!((&read["cut"], read.get("g")), (&true.into(), None));
    }
    let (line, text) = written_as("m", "", &[(name, Int(1))]);
    assert!(line.len() < 200 && text.len() < 200);
    let (line, _) = written_as(&"m\n".repeat(20_000), &"n".repeat(20_000), &[]);
    let read: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert!(line.len() <= LONGEST && read["cut"] == true);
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
