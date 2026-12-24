//! Say which part of a kscript.json is wrong: its key as a JSON pointer, where
//! it stands, why it is refused and the name it may have meant. The checks
//! themselves are in `Package::validate`. Never repeats a value.
use super::{Result, manifest_error};
use serde_json::{Value, json};

/// Every top-level key and its type. `a` is for applications alone, `l` for
/// libraries.
const KEYS: [(&str, char, char); 17] = [
    ("schemaVersion", 'n', '*'),
    ("name", 's', '*'),
    ("version", 's', '*'),
    ("kind", 's', '*'),
    ("main", 's', 'a'),
    ("paths", 'o', 'a'),
    ("folders", 'l', 'l'),
    ("exports", 'o', 'l'),
    ("parts", 'l', 'l'),
    ("dependencies", 'o', '*'),
    ("devDependencies", 'o', 'a'),
    ("capabilities", 'l', '*'),
    ("commands", 'o', 'l'),
    ("http", 'o', 'a'),
    ("settings", 'o', 'a'),
    ("environments", 'o', 'a'),
    ("kscript", 's', 'l'),
];
const DEPENDENCY: [(&str, char, char); 8] = [
    ("path", 's', '*'),
    ("version", 's', '*'),
    ("labels", 'l', '*'),
    ("pin", 'o', '*'),
    ("service", 'b', '*'),
    ("listen", 'b', '*'),
    ("host", 'l', '*'),
    ("shared", 'b', 'l'),
];
const HTTP: [(&str, char, char); 9] = [
    ("contentSecurityPolicy", 'l', '*'),
    ("cacheControl", 'l', '*'),
    ("referrerPolicy", 'l', '*'),
    ("openerPolicy", 'l', '*'),
    ("permissionsPolicy", 'l', '*'),
    ("cookieDomains", 'l', '*'),
    ("redirectOrigins", 'l', '*'),
    ("sessionSameSite", 'l', '*'),
    ("port", 'n', '*'),
];
const ENVIRONMENT: [(&str, char, char); 3] = [
    ("settings", 'o', '*'),
    ("port", 'n', '*'),
    ("default", 'b', '*'),
];

type Span = (usize, usize);

/// The name closest to a mistyped one, when it is close.
pub(crate) fn nearest<'a>(name: &str, among: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let most = (name.chars().count() / 3).clamp(1, 3);
    among
        .map(|other| (distance(name, other), other))
        .filter(|(d, _)| *d <= most)
        .min()
        .map(|(_, other)| other)
}

/// Letters to add, drop, change or swap, without regard to case.
fn distance(a: &str, b: &str) -> usize {
    let letters = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
    let (a, b) = (letters(a), letters(b));
    let mut rows = vec![(0..=b.len()).collect::<Vec<_>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let above = &rows[i - 1];
            let mut best = (above[j] + 1)
                .min(row[j - 1] + 1)
                .min(above[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

/// One member of the text: its pointer, its key or value, and its value.
struct Place {
    pointer: String,
    name: Span,
    value: Span,
}

fn escaped(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// Every member and list item of valid JSON, in the order it is written.
fn places(text: &str) -> Vec<Place> {
    struct Scan<'a>(&'a str, usize, Vec<Place>);
    impl Scan<'_> {
        fn space(&mut self) -> u8 {
            let bytes = self.0.as_bytes();
            while bytes.get(self.1).is_some_and(u8::is_ascii_whitespace) {
                self.1 += 1;
            }
            bytes.get(self.1).copied().unwrap_or(0)
        }
        fn string(&mut self) -> Span {
            let start = self.1;
            let bytes = self.0.as_bytes();
            self.1 += 1;
            while bytes.get(self.1).is_some_and(|b| *b != b'"') {
                self.1 += 1 + usize::from(bytes[self.1] == b'\\');
            }
            self.1 += 1;
            (start, self.1)
        }
        fn value(&mut self, pointer: &str) -> Span {
            let open = self.space();
            let start = self.1;
            match open {
                b'"' => return self.string(),
                b'{' | b'[' => {
                    self.1 += 1;
                    let mut index = 0;
                    while !matches!(self.space(), b'}' | b']' | 0) {
                        if self.space() == b',' {
                            self.1 += 1;
                            self.space();
                        }
                        let mut name = (self.1, self.1);
                        let mut key = index.to_string();
                        if open == b'{' {
                            name = self.string();
                            key = serde_json::from_str(&self.0[name.0..name.1]).unwrap_or_default();
                            self.space();
                            self.1 += 1;
                        }
                        let pointer = format!("{pointer}/{}", escaped(&key));
                        let at = self.2.len();
                        self.2.push(Place {
                            pointer: pointer.clone(),
                            name,
                            value: name,
                        });
                        let value = self.value(&pointer);
                        self.2[at].value = value;
                        if open == b'[' {
                            self.2[at].name = value;
                        }
                        index += 1;
                    }
                    self.1 += 1;
                }
                _ => {
                    while self.0.as_bytes().get(self.1).is_some_and(|b| {
                        !b.is_ascii_whitespace() && !matches!(b, b',' | b'}' | b']')
                    }) {
                        self.1 += 1;
                    }
                }
            }
            (start, self.1)
        }
    }
    let mut scan = Scan(text, 0, vec![]);
    scan.value("");
    scan.2
}

/// Where a byte stands, counted from one.
fn position(text: &str, at: usize) -> (usize, usize) {
    let before = text.get(..at).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |n| n + 1);
    (line, before[start..].chars().count() + 1)
}

/// Put the place of `pointer` into a diagnostic about this text.
pub(super) fn locate(mut found: Value, text: &str, pointer: &str, value: bool) -> Value {
    found["key"] = json!(pointer);
    // A repeated key is the later one.
    let all = places(text);
    if let Some(place) = all.iter().rev().find(|p| p.pointer == pointer) {
        let (start, end) = if value { place.value } else { place.name };
        let (line, column) = position(text, start);
        // The span shows its whole line. A setting may hold a secret by
        // mistake, so a line with one is only named.
        let shows = all.iter().any(|p| {
            let (first, last) = (position(text, p.name.0).0, position(text, p.value.1).0);
            let parts: Vec<&str> = p.pointer.split('/').skip(1).collect();
            let setting = match parts[..] {
                ["settings", _, ..] => true,
                ["environments", _, "settings", _, ..] => true,
                _ => false,
            };
            setting && (first..=last).contains(&line)
        });
        if shows {
            for key in ["start", "end"] {
                found.as_object_mut().map(|found| found.remove(key));
            }
        } else {
            found["start"] = json!(start);
            found["end"] = json!(end);
        }
        found["line"] = json!(line);
        found["column"] = json!(column);
    }
    found
}

fn kind(value: &Value) -> char {
    match value {
        Value::Null => '0',
        Value::Bool(_) => 'b',
        Value::Number(_) => 'n',
        Value::String(_) => 's',
        Value::Array(_) => 'l',
        Value::Object(_) => 'o',
    }
}

/// What is wrong with a kscript.json that `check` refuses. `library` says
/// which of the two schemas applies.
pub(super) fn explain(text: &str, library: bool, check: impl Fn(&str) -> Result<()>) -> Value {
    let data: Value = match serde_json::from_str(text) {
        Ok(data) => data,
        Err(e) => {
            let mut found = manifest_error();
            found["reason"] = json!("syntax");
            found["line"] = json!(e.line());
            found["column"] = json!(e.column());
            let start = text.split_inclusive('\n').take(e.line() - 1).map(str::len);
            let at = start.sum::<usize>() + e.column().saturating_sub(1);
            found["start"] = json!(at.min(text.len()));
            found["end"] = json!(at.min(text.len()));
            found["message"] = json!("kscript.json is not valid JSON here");
            return found;
        }
    };
    let say = |pointer: &str, reason: &str, near: Option<&str>| {
        let key = pointer.rsplit('/').next().unwrap_or_default();
        let mut key = key.replace("~1", "/").replace("~0", "~");
        if key.bytes().all(|b| b.is_ascii_digit()) {
            let list = pointer.rsplit('/').nth(1).unwrap_or_default();
            key = format!("Item {key} of {list}");
        }
        let mut message = match reason {
            "unknown" => format!("kscript.json has no key named {key}"),
            "duplicate" => format!("kscript.json gives {key} twice"),
            "notHere" if library => format!("A library cannot set {key}"),
            "notHere" => format!("An application cannot set {key}"),
            "type" => format!("{key} has a value of the wrong type"),
            "missing" => format!("{key} is missing"),
            _ => format!("{key} has a value that is not allowed"),
        };
        if let Some(near) = near {
            message += &format!(". Did you mean {near}?");
        }
        let mut found = manifest_error();
        found["message"] = json!(message);
        found["reason"] = json!(reason);
        if let Some(near) = near {
            found["suggest"] = json!(near);
        }
        locate(found, text, pointer, matches!(reason, "type" | "value"))
    };
    let mut seen = std::collections::BTreeSet::new();
    for place in places(text) {
        if !seen.insert(place.pointer.clone()) {
            return say(&place.pointer, "duplicate", None);
        }
    }
    // Names first: a misspelt key also fails every other check.
    let empty = serde_json::Map::new();
    let members = |value: &Value| value.as_object().unwrap_or(&empty).clone();
    let mut tables = vec![(String::new(), members(&data), &KEYS[..])];
    for group in ["dependencies", "devDependencies"] {
        for (id, entry) in members(&data[group]) {
            let at = format!("/{group}/{}", escaped(&id));
            tables.push((at, members(&entry), &DEPENDENCY[..]));
        }
    }
    tables.push(("/http".into(), members(&data["http"]), &HTTP[..]));
    for (name, entry) in members(&data["environments"]) {
        let at = format!("/environments/{}", escaped(&name));
        tables.push((at, members(&entry), &ENVIRONMENT[..]));
    }
    for (at, fields, table) in &tables {
        for (key, value) in fields {
            let pointer = format!("{at}/{}", escaped(key));
            let role = if library { 'l' } else { 'a' };
            let Some((_, wanted, place)) = table.iter().find(|(name, ..)| name == key) else {
                let names = table.iter().filter(|(_, _, p)| *p == '*' || *p == role);
                let near = nearest(key, names.map(|(name, ..)| *name));
                return say(&pointer, "unknown", near);
            };
            if *place != '*' && *place != role {
                return say(&pointer, "notHere", None);
            }
            if kind(value) != *wanted {
                return say(&pointer, "type", None);
            }
        }
    }
    if data["schemaVersion"].is_null() {
        let mut found = say("/schemaVersion", "missing", None);
        found["suggest"] = json!("schemaVersion");
        return found;
    }
    #[cfg(feature = "host")]
    for (at, fields, _) in &tables {
        let grants = fields.get("host").and_then(Value::as_array);
        for (index, grant) in grants.into_iter().flatten().enumerate() {
            let name = grant.as_str().unwrap_or_default();
            if !super::grants::known(name) {
                let near = nearest(name, super::grants::NAMES.into_iter());
                return say(&format!("{at}/host/{index}"), "value", near);
            }
        }
    }
    // Without the one wrong part the rest is right.
    let passes = |data: &Value| match check(&data.to_string()) {
        Ok(()) => true,
        Err(e) => e["code"] != "KS_MANIFEST",
    };
    let mut pointer = String::new();
    loop {
        let children: Vec<String> = match data.pointer(&pointer) {
            Some(Value::Object(items)) => items.keys().map(|k| escaped(k)).collect(),
            Some(Value::Array(items)) => (0..items.len()).map(|i| i.to_string()).collect(),
            _ => vec![],
        };
        let culprit = children.into_iter().take(256).find(|key| {
            let mut without = data.clone();
            let bare = key.replace("~1", "/").replace("~0", "~");
            match without.pointer_mut(&pointer) {
                Some(Value::Object(items)) => drop(items.remove(&bare)),
                Some(Value::Array(items)) => drop(items.remove(key.parse().unwrap_or(0))),
                _ => {}
            }
            passes(&without)
        });
        match culprit {
            Some(key) => pointer = format!("{pointer}/{key}"),
            None => break,
        }
    }
    if pointer.is_empty() {
        return manifest_error();
    }
    say(&pointer, "value", None)
}

#[test]
fn a_mistyped_name_finds_the_one_it_meant() {
    let names = ["dependencies", "path", "host", "listen"];
    for (name, near) in [
        ("dependancies", Some("dependencies")),
        ("hots", Some("host")),
        ("Path", Some("path")),
        ("colour", None),
    ] {
        assert_eq!(nearest(name, names.into_iter()), near);
    }
}
