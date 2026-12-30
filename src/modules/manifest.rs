//! Say which part of a kscript.json is wrong: its key as a JSON pointer, where
//! it stands, why it is refused and the name it may have meant. The checks
//! themselves are in `Package::validate`. Never repeats a value.
use super::{Result, manifest_error};
use crate::json::json;
use crate::maps::BTreeSet;
use crate::version::Version;
use serde_json::Value;

// The keys of each object: the type of the value, who may set it (`a` an
// application, `l` a library, `*` both), then the name. One text each, because
// a table of texts costs every program that carries it an address per name.
const KEYS: &str = "n*schemaVersion s*name s*version s*kind o*check oalog o*fmt o*test laagents samain oapaths llfolders olexports \
    llparts o*dependencies oadevDependencies l*capabilities olcommands larepositories oahttp oasettings \
    oaenvironments oaapp oabuild s*kscript olmenu olbundle laallowPlainHttp bacommitLibraries";
const DEPENDENCY: &str = "s*path s*version l*labels o*pin b*service b*listen \
    b*write b*edit b*handlers l*host blshared sacommit sasha256 s*git s*dir";
const HTTP: &str = "l*contentSecurityPolicy l*cacheControl l*referrerPolicy l*openerPolicy \
    l*permissionsPolicy l*cookieDomains l*redirectOrigins l*sessionSameSite l*sessionCookie n*port \
    s*origin o*headers l*corsOrigins l*corsHeaders l*corsPaths b*corsCredentials s*bodyLimit s*uploadLimit s*log";
const ENVIRONMENT: &str = "o*settings n*port s*origin b*default o*log";
/// How often a wrong part is looked for by leaving some out.
const TRIES: usize = 512;

type Span = (usize, usize);

/// The name closest to a mistyped one, when it is close.
pub(crate) fn nearest<'a>(name: &str, mut among: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    among.find(|other| crate::compiler::near_miss(name.as_bytes(), other.as_bytes()))
}

/// One member of the text: its pointer, its key or value, and its value.
struct Place {
    pointer: String,
    /// As it is written in JSON text, without its escapes. The index in a list.
    key: String,
    name: Span,
    value: Span,
}

/// A key as one step of a JSON pointer.
pub(crate) fn escaped(key: &str) -> String {
    key.replace("~", "~0").replace("/", "~1")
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
                            key,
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

/// The text without one member, and without the comma that came with it: the
/// rest is the file as it was before somebody added the key.
fn without(text: &str, place: &Place) -> String {
    let (mut start, mut end) = (place.name.0, place.value.1);
    let after = text[end..].trim_start();
    if let Some(next) = after.strip_prefix(',') {
        end = text.len() - next.trim_start().len();
    } else if let Some(before) = text[..start].trim_end().strip_suffix(',') {
        start = before.len();
    }
    [&text[..start], &text[end..]].concat()
}

/// The text a lock pins: without the values an environment may change, which
/// are no part of what a review of the packages covers. A lock holds neither
/// a setting nor its digest.
#[cfg(feature = "host")]
pub(super) fn pinned(text: &str, data: &Value, application: bool) -> String {
    let alone = data["http"].as_object().is_some_and(|http| http.len() == 1);
    let port = if alone { "/http" } else { "/http/port" };
    let mut cut = vec!["/settings", "/environments"];
    // How an application is checked, and which KScript its project asks for,
    // change nothing in the packages that the lock covers.
    cut.extend(
        application
            .then_some(["/agents", "/check", "/fmt", "/kscript", "/repositories"])
            .into_iter()
            .flatten(),
    );
    cut.extend(data.pointer("/http/port").map(|_| port));
    without_releases(&omit(text, &cut))
}

/// Without a host there are no such values.
#[cfg(not(feature = "host"))]
pub(super) fn pinned(text: &str, _: &Value, application: bool) -> String {
    let cut: &[&str] = if application {
        &["/agents", "/check", "/fmt", "/kscript", "/repositories"]
    } else {
        &[]
    };
    without_releases(&omit(text, cut))
}

/// The text without the `catalog` of each pin. It only says where the pinned
/// bytes can be downloaded, so no lock covers it.
fn without_releases(text: &str) -> String {
    let release = |p: &Place| {
        let pointer = &p.pointer;
        (pointer.starts_with("/dependencies/") || pointer.starts_with("/devDependencies/"))
            && pointer.ends_with("/pin/catalog")
    };
    let mut kept = text.to_owned();
    while let Some(place) = places(&kept).iter().find(|p| release(p)) {
        kept = without(&kept, place);
    }
    kept
}

/// The text of a kscript.json in which the pin of `id` names the release
/// `tag`. Nothing else is rewritten, so that no lock drifts. None where there
/// is no pin to write into.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn name_release(text: &str, id: &str, tag: &str) -> Option<String> {
    let all = places(text);
    let pin = ["dependencies", "devDependencies"]
        .iter()
        .find_map(|field| {
            let pointer = format!("/{field}/{}/pin", escaped(id));
            all.iter().rev().find(|p| p.pointer == pointer)
        })?;
    let inside = text[pin.value.0..pin.value.1].strip_suffix('}')?;
    let at = pin.value.0 + inside.trim_end().len();
    let member = format!(", \"catalog\": {}", Value::from(tag));
    Some([&text[..at], &member, &text[at..]].concat())
}

/// The text without the members at these pointers.
fn omit(text: &str, pointers: &[&str]) -> String {
    let mut kept = text.to_owned();
    for pointer in pointers {
        if let Some(place) = places(&kept).iter().find(|p| p.pointer == *pointer) {
            kept = without(&kept, place);
        }
    }
    kept
}

/// An exact release, such as `0.66.2` or `0.67.0-rc.1`, and nothing else: no
/// path, address, range or build note.
pub(crate) fn release(text: &str) -> Option<Version> {
    let version = Version::parse(text).ok()?;
    let candidate = match version.pre.split_once('.') {
        None => version.pre.is_empty(),
        Some((word, number)) => {
            matches!(word, "alpha" | "beta" | "rc") && number.bytes().all(|b| b.is_ascii_digit())
        }
    };
    (candidate && version.text == text && !text.contains('+')).then_some(version)
}

/// A series such as `0.66`: its releases, never a candidate.
pub(crate) fn series(text: &str) -> bool {
    text.matches('.').count() == 1
        && release(&[text, ".0"].concat()).is_some_and(|v| v.pre.is_empty())
}

/// The text of an application's kscript.json that asks for this KScript, or for
/// none. Everything else stays as it was written.
#[cfg(feature = "ide")]
pub(crate) fn set_version_pin(text: &str, pin: Option<&str>) -> String {
    let all = places(text);
    // A repeated key is the later one.
    let found = all.iter().rev().find(|p| p.pointer == "/kscript");
    let Some(pin) = pin else {
        return found.map_or_else(|| text.to_owned(), |place| without(text, place));
    };
    let value = Value::from(pin).to_string();
    if let Some(place) = found {
        return [&text[..place.value.0], &value, &text[place.value.1..]].concat();
    }
    let member = ["\"kscript\": ", &value].concat();
    // After the last member, on a line of its own where it has one.
    let top = |p: &&Place| p.pointer.matches('/').count() == 1;
    match all.iter().rev().find(top) {
        Some(last) => {
            let before = &text[..last.name.0];
            let space = &before[before.trim_end().len()..];
            let space = if space.is_empty() { " " } else { space };
            let at = last.value.1;
            [&text[..at], ",", space, &member, &text[at..]].concat()
        }
        None => {
            let at = text.find('{').map_or(0, |at| at + 1);
            [&text[..at], &member, &text[at..]].concat()
        }
    }
}

/// Put the place of `pointer` into a diagnostic about this text.
#[cfg(feature = "host")]
pub(super) fn locate(mut found: Value, text: &str, pointer: &str, value: bool) -> Value {
    found["key"] = json!(pointer);
    let all = places(text);
    // A repeated key is the later one.
    if let Some(place) = all.iter().rev().find(|p| p.pointer == pointer) {
        let span = if value { place.value } else { place.name };
        mark(&mut found, text, &all, span);
    }
    found
}

fn mark(found: &mut Value, text: &str, all: &[Place], (start, end): Span) {
    let from = text[..start].rfind('\n').map_or(0, |n| n + 1);
    let to = text[start..].find('\n').map_or(text.len(), |n| start + n);
    // The span shows its whole line. A setting may hold a secret by mistake,
    // also below a misspelt key, so a line with one is only named.
    let shows = all.iter().any(|p| {
        let top = p.pointer.split('/').nth(1).unwrap_or_default();
        let ours = known(top) && !matches!(top, "settings" | "environments");
        let single = !text[p.value.0..].starts_with(['{', '[']);
        !ours && single && p.name.0 < to && p.value.1 > from
    });
    let line = text[..from].matches('\n').count() + 1;
    let column = text[from..start].chars().count() + 1;
    for (key, value) in [
        ("line", line),
        ("column", column),
        ("start", start),
        ("end", end),
    ] {
        if !shows || key == "line" || key == "column" {
            found[key] = json!(value);
        } else if let Some(found) = found.as_object_mut() {
            found.remove(key);
        }
    }
}

/// A member with something wrong, for a reader.
fn say(text: &str, all: &[Place], library: bool, wrong: Wrong) -> Value {
    let (place, reason, near) = wrong;
    let mut key = place.key.clone();
    if place.name == place.value {
        let list = place.pointer.rsplit('/').nth(1).unwrap_or_default();
        key = ["Item ", &key, " of ", list].concat();
    }
    let (before, after) = match reason {
        "unknown" => ("kscript.json has no key named ", ""),
        "duplicate" => ("kscript.json gives ", " twice"),
        "notHere" if library => ("A library cannot set ", ""),
        "notHere" => ("An application cannot set ", ""),
        "type" => ("", " has a value of the wrong type"),
        _ => ("", " has a value that is not allowed"),
    };
    let mut message = [before, &key, after].concat();
    let mut found = manifest_error();
    if let Some(near) = near {
        message = [&message, ". Did you mean ", near, "?"].concat();
        found["suggestion"] = json!(near);
    }
    if place.key == "origin" {
        found["help"] = json!(
            "Write one https address without a path, such as \"origin\": \"https://shop.example\". For http://localhost leave it out and start with --env local."
        );
    }
    if place.pointer == "/name" && reason == "value" {
        found["help"] = json!(
            "A name has a namespace and a package, such as \"name\": \"acme/shop\". An application needs no name."
        );
    }
    found["message"] = json!(message);
    found["reason"] = json!(reason);
    found["key"] = json!(place.pointer);
    let whole = matches!(reason, "type" | "value");
    mark(
        &mut found,
        text,
        all,
        if whole { place.value } else { place.name },
    );
    found
}

type Wrong<'a> = (&'a Place, &'static str, Option<&'static str>);

/// The entry of a key in one of the tables.
fn entry(table: &'static str, key: &str) -> Option<&'static str> {
    table
        .split_ascii_whitespace()
        .find(|entry| entry[2..] == *key)
}

/// Whether kscript.json has this key at the top.
pub(super) fn known(key: &str) -> bool {
    entry(KEYS, key).is_some()
}

/// What a member's own name, type or grant says is wrong with it.
fn misfit<'a>(text: &str, place: &'a Place, library: bool) -> Option<Wrong<'a>> {
    let written = &text[place.value.0..place.value.1];
    let parts: Vec<&str> = place.pointer.split('/').collect();
    let table = match parts[..] {
        [_, _] => KEYS,
        [_, "http", _] => HTTP,
        [_, "dependencies" | "devDependencies", _, _] => DEPENDENCY,
        [_, "environments", _, _] => ENVIRONMENT,
        #[cfg(feature = "host")]
        [_, "dependencies" | "devDependencies", _, "host", _] => {
            let name = written.trim_matches('"');
            let near = || nearest(name, super::grants::NAMES.into_iter());
            return (!super::grants::known(name)).then(|| (place, "value", near()));
        }
        _ => return None,
    };
    let other = if library { "a" } else { "l" };
    let Some(entry) = entry(table, &place.key) else {
        let own = table.split_ascii_whitespace();
        let own = own.filter(|entry| entry[1..2] != *other);
        let near = nearest(&place.key, own.map(|entry| &entry[2..]));
        return Some((place, "unknown", near));
    };
    if entry[1..2] == *other {
        return Some((place, "notHere", None));
    }
    let kind = match written.as_bytes()[0] {
        b'{' => "o",
        b'[' => "l",
        b'"' => "s",
        b't' | b'f' => "b",
        b'n' => "0",
        _ => "n",
    };
    if entry[..1] != *kind {
        return Some((place, "type", None));
    }
    let version = place.pointer == "/schemaVersion" && written != "1";
    version.then_some((place, "value", None))
}

/// What is wrong with a kscript.json that `check` refuses. `library` says
/// which of the two schemas applies.
pub(super) fn explain(text: &str, library: bool, check: &dyn Fn(&str) -> Result<()>) -> Value {
    if let Err(e) = serde_json::from_str::<Value>(text) {
        let mut found = manifest_error();
        found["reason"] = json!("syntax");
        found["message"] = json!("kscript.json is not valid JSON here");
        // Only the place: nothing says what else that line holds.
        found["line"] = json!(e.line());
        found["column"] = json!(e.column());
        return found;
    }
    let all = places(text);
    let mut seen = BTreeSet::new();
    for place in &all {
        let twice = (!seen.insert(&*place.pointer)).then_some((place, "duplicate", None));
        // Names first: a misspelt key also fails every other check.
        if let Some(wrong) = twice.or_else(|| misfit(text, place, library)) {
            return say(text, &all, library, wrong);
        }
    }
    if !seen.contains("/schemaVersion") {
        let mut found = manifest_error();
        found["message"] = json!("schemaVersion is missing");
        found["reason"] = json!("missing");
        found["key"] = json!("/schemaVersion");
        found["suggestion"] = json!("schemaVersion");
        return found;
    }
    // Without the one wrong part the rest is right. With several, the parts
    // after the first go too: what stands before them keeps its place.
    let tries = std::cell::Cell::new(TRIES);
    let passes = |text: &str| {
        tries.set(tries.get().saturating_sub(1));
        let wrong = |e: Value| e["code"] == "KS_MANIFEST";
        tries.get() > 0 && !check(text).is_err_and(wrong)
    };
    let mut rest = text.to_owned();
    let mut wrong = String::new();
    loop {
        let parts = places(&rest);
        let parts: Vec<&Place> = parts
            .iter()
            .filter(|p| p.pointer.rsplit_once('/').map(|p| p.0) == Some(&*wrong))
            .filter(|p| p.pointer != "/schemaVersion")
            .collect();
        let alone = parts.iter().find(|part| passes(&without(&rest, part)));
        let mut found = alone.map(|part| part.pointer.clone());
        for part in parts.iter().rev().filter(|_| found.is_none()) {
            let cut = without(&rest, part);
            if passes(&cut) {
                found = Some(part.pointer.clone());
                break;
            }
            rest = cut;
        }
        // Closer: a part of what was found already.
        let Some(found) = found else { break };
        wrong = found;
    }
    match all.iter().find(|place| place.pointer == wrong) {
        Some(place) => say(text, &all, library, (place, "value", None)),
        None => manifest_error(),
    }
}

#[cfg(feature = "host")]
#[test]
fn a_lock_pins_a_manifest_without_its_settings() {
    let plain = "{\n  \"schemaVersion\": 1,\n  \"dependencies\": {}\n}\n";
    let same = |text: String| {
        let data = serde_json::from_str(&text).unwrap();
        assert_eq!(pinned(&text, &data, false), plain, "{text}");
    };
    same(plain.into());
    let settings = r#""settings": {"a": "},\"", "b": [1]}"#;
    let last = |keys: &str| plain.replace("{}\n}", &format!("{{}},\n  {keys}\n}}"));
    same(last(settings));
    same(last(&format!("{settings},\n  \"environments\": {{}}")));
    same(last("\"http\": {\"port\": 1}"));
    same(plain.replace("  \"dep", &format!("  {settings},\n  \"dep")));
}

#[cfg(feature = "ide")]
#[test]
fn a_version_pin_leaves_the_rest_as_written() {
    for (before, after) in [
        ("{}", r#"{"kscript": "1.2"}"#),
        (
            r#"{"schemaVersion":1}"#,
            r#"{"schemaVersion":1, "kscript": "1.2"}"#,
        ),
        (
            "{\n\t\"a\": {\"kscript\": 1},\n\t\"b\": []\n}\n",
            "{\n\t\"a\": {\"kscript\": 1},\n\t\"b\": [],\n\t\"kscript\": \"1.2\"\n}\n",
        ),
        (
            r#"{ "kscript" : "9", "a": 1 }"#,
            r#"{ "kscript" : "1.2", "a": 1 }"#,
        ),
    ] {
        assert_eq!(set_version_pin(before, Some("1.2")), after, "{before}");
    }
    for (before, after) in [
        (r#"{"kscript": "1.2"}"#, "{}"),
        (r#"{"kscript": "1.2", "a": 1}"#, r#"{"a": 1}"#),
        (r#"{"a": 1, "kscript": "1.2"}"#, r#"{"a": 1}"#),
        (r#"{"a": 1}"#, r#"{"a": 1}"#),
    ] {
        assert_eq!(set_version_pin(before, None), after, "{before}");
    }
}

#[test]
fn a_line_that_may_hold_a_value_is_only_named() {
    let shown = |part: &str| {
        let text = format!("{{\n  \"schemaVersion\": 1,\n  {part}\n}}");
        let found = explain(&text, false, &|_| Err(manifest_error()));
        assert_eq!(found["line"], 3, "{found}");
        found.get("start").is_some()
    };
    for part in [
        r#""settings": {"token": "made-up" "port": 1}"#,
        r#""settings": "made-up""#,
        r#""settings": ["made-up"]"#,
        r#""setings": {"token": "made-up"}"#,
        r#""token": "made-up""#,
        r#""environments": {"staging": {"setings": {"token": "made-up"}}}"#,
    ] {
        assert!(!shown(part), "{part}");
    }
    assert!(shown(r#""dependancies": {}"#));
    assert!(shown(r#""main": 1"#));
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

/// `test` in `kscript.json`: what `kscript test` does when it is not told.
#[derive(Default)]
pub(crate) struct TestSettings {
    /// Folders and files below the project, run when no path is given.
    pub paths: Vec<String>,
    /// How many processes `--parallel` starts at most.
    pub workers: Option<usize>,
    /// How long one test may take.
    pub timeout: Option<std::time::Duration>,
    /// Each case has data of its own with `--temp-data`, not each file.
    pub data_each_case: bool,
}

/// `log`: how much a run writes and in which shape. No key names a place to
/// write to, so the file cannot choose where the lines go.
#[cfg(feature = "host")]
pub(super) fn log_settings(value: &Value) -> bool {
    value.as_object().is_some_and(|fields| {
        fields.iter().all(|(key, value)| match key.as_str() {
            "level" => value
                .as_str()
                .is_some_and(|v| crate::log::LEVELS.contains(&v)),
            "format" => matches!(value.as_str(), Some("text" | "json")),
            // A function of the application, which gets each error line.
            "send" => value.as_str().is_some_and(|name| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric())
            }),
            _ => false,
        })
    })
}

/// Nothing when a part is unknown or wrong. A path stays below the project.
pub(crate) fn test_settings(value: &Value) -> Option<TestSettings> {
    let below = |path: &str| {
        let parts = std::path::Path::new(path).components();
        !path.is_empty()
            && !path.starts_with('-')
            && parts
                .into_iter()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
    };
    let mut settings = TestSettings::default();
    for (key, value) in value.as_object()? {
        match key.as_str() {
            "paths" => {
                for path in value.as_array()? {
                    let path = path.as_str().filter(|path| below(path))?;
                    settings.paths.push(path.to_owned());
                }
            }
            "workers" => {
                let n = value.as_u64().filter(|n| (1..=64).contains(n))?;
                settings.workers = usize::try_from(n).ok();
            }
            "timeout" => {
                let written = crate::values::Val::Str(value.as_str()?.into());
                let Ok(crate::values::Val::Duration(ms)) = written.coerce("duration") else {
                    return None;
                };
                let ms = u64::try_from(ms).ok().filter(|&ms| ms > 0)?;
                settings.timeout = Some(std::time::Duration::from_millis(ms));
            }
            "data" => {
                settings.data_each_case = match value.as_str()? {
                    "case" => true,
                    "file" => false,
                    _ => return None,
                };
            }
            // Named sets of the same, for `--set NAME`. A set holds no set, and
            // none holds a right, a dependency or an environment.
            "sets" => {
                for (name, set) in value.as_object()? {
                    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
                    if name.is_empty() || !name.chars().all(plain) || set.get("sets").is_some() {
                        return None;
                    }
                    test_settings(set)?;
                }
            }
            _ => return None,
        }
    }
    Some(settings)
}
