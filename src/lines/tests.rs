use super::*;
use crate::system::configure;
use std::{io::Write, path::PathBuf};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "klines-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        configure(&["--read".into(), root.to_str().unwrap().into()]).unwrap();
        Self(root)
    }

    fn write(&self, bytes: &[u8]) {
        fs::write(self.0.join("log"), bytes).unwrap();
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        configure(&[]).unwrap();
        fs::remove_dir_all(&self.0).unwrap();
    }
}

type Place = [Val; 3];

const START: Place = [Val::Int(0), Val::Null, Val::Null];

/// The lines of one call and where the next one begins.
fn part(place: &Place) -> Result<Option<(Vec<String>, Place)>, String> {
    let mut args = vec![Val::Str("log".into())];
    args.extend(place.iter().cloned());
    let found = crate::system::call("hostReadLines", &mut args)?;
    if found == Val::Null {
        return Ok(None);
    }
    let Val::List(items) = found.field("items").unwrap() else {
        panic!("{found:?}")
    };
    let text = |item: &Val| match item {
        Val::Str(text) => text.to_string(),
        other => panic!("{other:?}"),
    };
    let next = ["next", "until", "seen"].map(|name| found.field(name).unwrap());
    Ok(Some((items.iter().map(text).collect(), next)))
}

/// All lines, and how many calls gave them.
fn whole() -> Result<(Vec<String>, usize), String> {
    let (mut all, mut place, mut calls) = (vec![], START, 0);
    while let Some((lines, next)) = part(&place)? {
        assert!(!lines.is_empty());
        all.extend(lines);
        place = next;
        calls += 1;
    }
    Ok((all, calls))
}

#[test]
fn lines_end_as_they_do_in_an_editor() {
    let dir = Temp::new();
    for (bytes, expected) in [
        ("", vec![]),
        ("a", vec!["a"]),
        ("a\n", vec!["a"]),
        ("a\r\nb\n", vec!["a", "b"]),
        ("\n\nx\n\n", vec!["", "", "x", ""]),
        ("a\rb\r", vec!["a\rb\r"]),
        ("é\nü", vec!["é", "ü"]),
    ] {
        dir.write(bytes.as_bytes());
        assert_eq!(whole().unwrap().0, expected, "{bytes:?}");
    }
}

#[test]
fn a_part_ends_between_two_lines_wherever_its_window_ends() {
    let dir = Temp::new();
    // Lines whose end, or a character of two bytes, is at the end of a window.
    for before in PART as usize - 4..PART as usize + 2 {
        for text in ["é\r\né\r\n", "\r\n\r\nx", "é"] {
            let bytes = format!("{}{text}", "a".repeat(before));
            dir.write(bytes.as_bytes());
            let expected: Vec<_> = bytes.lines().map(str::to_owned).collect();
            assert_eq!(whole().unwrap().0, expected, "{before} {text:?}");
        }
    }
    let many = "x\n".repeat(25_000);
    dir.write(many.as_bytes());
    let (lines, calls) = whole().unwrap();
    assert_eq!((lines.len(), calls), (25_000, 3));
}

#[test]
fn one_line_may_hold_as_much_as_one_value() {
    let dir = Temp::new();
    let line = "a".repeat(MAX_BYTES);
    for end in ["", "\n", "\r\n", "\r\nb"] {
        dir.write(format!("x\n{line}{end}").as_bytes());
        let (lines, _) = whole().unwrap();
        assert_eq!(lines[1].len(), MAX_BYTES, "{end:?}");
        assert_eq!(lines.len(), if end.ends_with('b') { 3 } else { 2 });
    }
    for end in ["a", "a\n", "a\r\n", "aaaa\n"] {
        dir.write(format!("x\n{line}{end}").as_bytes());
        assert_eq!(whole(), Err("KS_VALUE_LIMIT".into()), "{end:?}");
    }
    dir.write(b"ok\n\xff\n");
    assert_eq!(whole(), Err("KS_UTF8".into()));
}

fn long() -> String {
    (0..20_000).map(|n| format!("line {n}\n")).collect()
}

#[test]
fn a_file_that_grows_ends_where_it_ended_at_first() {
    let dir = Temp::new();
    dir.write(long().as_bytes());
    let (mut count, mut place) = (0, START);
    while let Some((lines, next)) = part(&place).unwrap() {
        count += lines.len();
        place = next;
        let path = dir.0.join("log");
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(long().as_bytes()).unwrap();
    }
    assert_eq!(count, 20_000);
}

type Change = fn(&PathBuf);

/// A slow program holds the name while another file takes it.
#[test]
fn another_file_under_the_name_is_noticed() {
    let changes: [(&str, Change); 6] = [
        ("shorter", |path| {
            fs::write(path, long().split_at(70_000).0).unwrap()
        }),
        ("empty", |path| fs::write(path, "").unwrap()),
        ("gone", |path| fs::remove_file(path).unwrap()),
        // Emptied and filled again, so it is the same file for the disk.
        ("filled again", |path| {
            fs::write(path, long().replace("line", "LINE")).unwrap()
        }),
        ("renamed over", |path| {
            let new = path.with_file_name("new");
            fs::write(&new, long().replace("line", "row number")).unwrap();
            fs::rename(new, path).unwrap();
        }),
        ("rotated", |path| {
            fs::rename(path, path.with_file_name("log.1")).unwrap();
            fs::write(path, long().replace("line", "next line")).unwrap();
        }),
    ];
    let dir = Temp::new();
    for (name, change) in changes {
        dir.write(long().as_bytes());
        let (_, place) = part(&START).unwrap().unwrap();
        change(&dir.0.join("log"));
        assert_eq!(part(&place), Err(CHANGED.into()), "{name}");
    }
    // Behind the last line there is nothing left to read, so nothing to ask.
    dir.write(b"a\n");
    let (_, place) = part(&START).unwrap().unwrap();
    fs::remove_file(dir.0.join("log")).unwrap();
    assert_eq!(part(&place), Ok(None));
}

#[test]
fn odd_places_are_refused() {
    let dir = Temp::new();
    dir.write(long().as_bytes());
    let (_, [next, until, seen]) = part(&START).unwrap().unwrap();
    for place in [
        [Val::Int(-1), Val::Null, Val::Null],
        [Val::Int(5), Val::Null, Val::Null],
        [next.clone(), until.clone(), Val::Null],
        [next.clone(), Val::Int(-1), seen.clone()],
        [next.clone(), until.clone(), Val::Str("x".into())],
        [Val::Null, until.clone(), seen.clone()],
    ] {
        assert!(part(&place).is_err(), "{place:?}");
    }
    // In the middle of the file is a place that no call gave.
    assert_eq!(part(&[Val::Int(3), until, seen]), Err(CHANGED.into()));
    let args = [Val::Str("log".into()), Val::Int(0), Val::Null, Val::Null];
    let past = Instant::now();
    std::thread::sleep(std::time::Duration::from_millis(1));
    assert_eq!(
        call(&Root::one(dir.0.clone()), &args, past),
        Err("KS_TIMEOUT")
    );
    configure(&[]).unwrap();
    assert_eq!(part(&START), Err("KS_GRANT".into()));
}
