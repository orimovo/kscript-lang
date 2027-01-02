// One registry for every diagnostic code: title, why and help. The CLI, JSON
// output and `kscript explain CODE` read the same text. Entries are constant
// plain text; runtime values travel in structured fields, never in them.
use crate::json::json;
use serde_json::Value;
use std::{fs, io::Read, sync::OnceLock};

/// `codes.tsv` and `regex.tsv`, packed by build.rs and unpacked once an error
/// needs them.
fn packed() -> (&'static str, &'static str) {
    static TEXT: OnceLock<String> = OnceLock::new();
    let text = TEXT.get_or_init(|| {
        let packed = include_bytes!(concat!(env!("OUT_DIR"), "/codes.pack"));
        let text = crate::pack_codec::decode(packed).expect("compiler-owned code registry");
        String::from_utf8(text).expect("compiler-owned code registry")
    });
    text.split_once('\0').unwrap_or_default()
}

fn registry() -> &'static str {
    packed().0
}

/// The words for a fault of a pattern, by its number.
pub fn pattern_fault(say: usize) -> &'static str {
    let line = packed().1.lines().nth(say).unwrap_or_default();
    line.split_once('\t').unwrap_or_default().1
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub title: &'static str,
    pub why: &'static str,
    pub help: &'static str,
}

pub fn lookup(code: &str) -> Option<Entry> {
    registry().lines().find_map(|line| {
        let mut f = line.split('\t');
        (f.next()? == code).then(|| Entry {
            title: f.next().unwrap_or_default(),
            why: f.next().unwrap_or_default(),
            help: f.next().unwrap_or_default(),
        })
    })
}

/// Where each line after the first one starts.
fn lines(text: &str) -> Vec<usize> {
    text.match_indices('\n').map(|(at, _)| at + 1).collect()
}

/// One-based line and column (in characters) of a byte offset.
fn position(text: &str, lines: &[usize], at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let at = (0..=at)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    let line = lines.partition_point(|&from| from <= at);
    let from = line.checked_sub(1).map_or(0, |last| lines[last]);
    (line + 1, text[from..at].chars().count() + 1)
}

/// What was typed in the shell, and the name that a diagnostic gives it.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) static TYPED: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) const SHELL: &str = "shell";

pub fn read(file: &str) -> Option<String> {
    #[cfg(all(feature = "host", feature = "ide"))]
    if file == SHELL
        && let Ok(typed) = TYPED.lock()
        && !typed.is_empty()
    {
        return Some(typed.clone());
    }
    let meta = fs::symlink_metadata(file).ok()?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut text = String::new();
    fs::File::open(file).ok()?.read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(feature = "mcp")]
pub fn span_in(text: &str, start: usize, end: usize) -> Value {
    span(text, &lines(text), start, end)
}

fn span(text: &str, lines: &[usize], start: usize, end: usize) -> Value {
    let (line, column) = position(text, lines, start);
    let (end_line, end_column) = position(text, lines, end.max(start));
    json!({"line":line,"column":column,"endLine":end_line,"endColumn":end_column})
}

/// The file and the code of the last diagnostic, so that a long list reads
/// and searches each once: `check` can warn about every line of a file.
#[derive(Default)]
struct Last {
    file: Option<String>,
    text: String,
    lines: Vec<usize>,
    code: String,
    entry: Option<Entry>,
}

/// Add the registry text and resolved positions to a diagnostic. The original
/// fields stay as they were, so existing consumers keep working.
pub fn enrich(error: &mut Value) {
    add(error, &mut Last::default());
}

/// `enrich` for each diagnostic of one list.
pub fn enrich_all(errors: &mut [Value]) {
    let mut last = Last::default();
    for error in errors {
        add(error, &mut last);
    }
}

fn add(error: &mut Value, last: &mut Last) {
    let Some(code) = error["code"].as_str().map(str::to_owned) else {
        return;
    };
    if last.code != code {
        last.entry = lookup(&code);
        last.code.clone_from(&code);
    }
    if let Some(entry) = last.entry {
        error["title"] = json!(entry.title);
        error["why"] = json!(entry.why);
        // A site that knows its trigger supplies its own fix; the registry is the fallback.
        if error.get("help").is_none() {
            error["help"] = json!(entry.help);
        }
        error["explain"] = json!(format!("kscript explain {code}"));
    }
    locate(error, last);
    if let Some(site) = error.get_mut("callSite") {
        locate(site, last);
    }
    // The callers of a throw, and the second place of a refused permission.
    for key in ["calls", "related"] {
        let places = error.get_mut(key).and_then(Value::as_array_mut);
        for place in places.into_iter().flatten() {
            locate(place, last);
        }
    }
}

fn locate(target: &mut Value, last: &mut Last) {
    if let (Some(file), Some(start)) = (target["file"].as_str(), target["start"].as_u64()) {
        if last.file.as_deref() != Some(file) {
            let Some(text) = read(file) else { return };
            last.lines = lines(&text);
            last.text = text;
            last.file = Some(file.to_owned());
        }
        let end = target["end"].as_u64().unwrap_or(start) as usize;
        let edit = crate::fixes::edit(&last.text, target);
        target["span"] = span(&last.text, &last.lines, start as usize, end);
        if let Some(edit) = edit {
            let certain = target["certain"] == true;
            let title = crate::fixes::title(target, &edit);
            let mut change = edit.json();
            change["file"] = target["file"].clone();
            target["fixes"] = json!([{"title":title,"certain":certain,"edits":[change]}]);
            target["edits"] = json!([edit.json()]);
            target["certain"] = json!(certain);
        }
    }
}

fn snippet(out: &mut String, file: &str, at: &Value) {
    let (Some(line), Some(col)) = (at["line"].as_u64(), at["column"].as_u64()) else {
        return;
    };
    let Some(text) = read(file) else { return };
    let Some(source) = text.lines().nth(line as usize - 1) else {
        return;
    };
    let width = if at["endLine"] == at["line"] {
        (at["endColumn"].as_u64().unwrap_or(col).saturating_sub(col)).max(1)
    } else {
        1
    };
    let gutter = line.to_string();
    let pad = " ".repeat(gutter.len());
    out.push_str(&format!(
        "{pad} |\n{gutter} | {}\n",
        super::terminal::clean(source)
    ));
    out.push_str(&format!(
        "{pad} | {}{}\n",
        " ".repeat(col as usize - 1),
        "^".repeat(width as usize)
    ));
}

/// A path relative to the working directory when it lies beneath it.
pub(crate) fn shorten(file: &str) -> String {
    std::env::current_dir()
        .and_then(|cwd| cwd.canonicalize())
        .ok()
        .and_then(|cwd| {
            std::path::Path::new(file)
                .strip_prefix(cwd)
                .ok()
                .map(|p| p.display().to_string())
        })
        .unwrap_or_else(|| file.to_owned())
}

/// What an uncaught failure of a form or a document found wrong.
fn problems(error: &Value) -> Vec<String> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let listed = error["problems"].as_array();
    let found = listed
        .into_iter()
        .flatten()
        .map(|p| crate::problems::Problem {
            path: text(&p["path"]),
            code: text(&p["code"]),
            expected: text(&p["expected"]),
            message: text(&p["message"]),
            fields: p["fields"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text)
                .collect(),
        });
    let found: Vec<_> = found.collect();
    let more = error["problemsLeftOut"].as_u64().unwrap_or_default();
    let all = found.len() + more as usize;
    crate::problems::lines(&(found, all))
}

/// The rustc-style human form of a diagnostic that `enrich` has processed.
pub fn render(error: &Value) -> String {
    let clean = |k: &str| {
        error[k]
            .as_str()
            .map(super::terminal::clean)
            .unwrap_or_default()
    };
    let code = clean("code");
    // What a script itself says, and which of its words is wrong, comes first.
    let told = error["reason"].is_string()
        || &*code == "KS_THROW" && error["message"] != "Execution failed";
    let head = if error["title"].is_string() && !told {
        clean("title")
    } else {
        clean("message")
    };
    let mut out = format!("error[{code}]: {head}\n");
    let place = |v: &Value| -> Option<(String, String)> {
        let raw = v["file"].as_str()?;
        let file = super::terminal::clean(&shorten(raw));
        let at = match (v["span"]["line"].as_u64(), v["span"]["column"].as_u64()) {
            (Some(l), Some(c)) => format!("{file}:{l}:{c}"),
            // A line that may hold a value nobody should repeat has no span.
            _ => match (
                v["line"].as_u64(),
                v["column"].as_u64(),
                v["start"].as_u64(),
            ) {
                (Some(l), Some(c), None) => format!("{file}:{l}:{c}"),
                (.., Some(n)) => format!("{file} (byte {n})"),
                _ => file.clone(),
            },
        };
        Some((raw.to_owned(), at))
    };
    // A fault inside a package leads with the application's own call.
    let (primary, inner) = if error["callSite"].is_object() {
        (&error["callSite"], Some(error))
    } else {
        (error, None)
    };
    if let Some((file, at)) = place(primary) {
        out.push_str(&format!("  --> {at}\n"));
        snippet(&mut out, &file, &primary["span"]);
    }
    #[cfg(feature = "host")]
    let inner = inner.or(error["related"].get(0));
    if let Some(inner) = inner
        && let Some((file, at)) = place(inner)
    {
        out.push_str(&format!("  = inside: {at}\n"));
        snippet(&mut out, &file, &inner["span"]);
    }
    // Other codes name two types in fields of these names.
    let sides: &[_] = match &*code {
        "KS_ASSERT" => &[("left: ", "left"), ("right:", "right")],
        "KS_THROW" => &[("expected:", "expected"), ("actual:  ", "actual")],
        _ => &[],
    };
    for (label, key) in sides {
        if error[key].is_string() {
            out.push_str(&format!("  = {label} {}\n", clean(key)));
        }
    }
    for problem in problems(error) {
        out.push_str(&format!("  = {}\n", super::terminal::clean(&problem)));
    }
    let calls = error["calls"].as_array().map_or(&[][..], Vec::as_slice);
    let most = crate::words::calls(true);
    for call in calls.iter().take(most) {
        if let Some((_, at)) = place(call)
            && place(primary).is_none_or(|(_, shown)| shown != at)
        {
            out.push_str(&format!("  = called at: {at}"));
            if let Some(name) = call["function"].as_str().filter(|name| !name.is_empty()) {
                out.push_str(&format!(" in {}", super::terminal::clean(name)));
            }
            if let Some(times) = call["times"].as_u64() {
                out.push_str(&format!(" ({times} times)"));
            }
            out.push('\n');
        }
    }
    if calls.len() > most {
        out.push_str(crate::words::MORE.trim_start_matches('\n'));
        out.push('\n');
    }
    for (label, key) in [("note", "message"), ("why", "why"), ("help", "help")] {
        // A start names every wrong setting, one on each line.
        for text in error[key].as_str().unwrap_or_default().lines() {
            let text = super::terminal::clean(text);
            let said = key == "message" && (text == head || text == "Execution failed");
            if !text.is_empty() && !said {
                out.push_str(&format!("  = {label}: {text}\n"));
            }
        }
    }
    if let Some(more) = error["explain"].as_str() {
        out.push_str(&format!("  = more: {}\n", super::terminal::clean(more)));
    }
    out
}

/// `kscript explain CODE`: the registry text for one code.
pub fn explain(code: &str) -> Result<Value, Value> {
    let entry = lookup(code).ok_or_else(|| {
        json!({"code":"KS_CODE_UNKNOWN","message":text!("No such diagnostic code. Run 'kscript explain' with a KS_ code from an error.")})
    })?;
    Ok(json!({"code":code,"title":entry.title,"why":entry.why,"help":entry.help}))
}

#[test]
fn the_packed_registry_is_the_file() {
    assert_eq!(registry(), include_str!("codes.tsv"));
    assert_eq!(packed().1, include_str!("regex.tsv"));
}

/// The words for a fault are found by its number.
#[test]
fn each_fault_has_its_line_of_words() {
    let long = "a".repeat(1025);
    let groups = "()".repeat(33);
    let deep = "(".repeat(17);
    let samples = [
        ("(?=a)", ""),
        ("(?!a)", ""),
        ("(?>a)", ""),
        ("(a)\\1", ""),
        ("\\", ""),
        ("(?<=a)", ""),
        ("{", ""),
        ("a{", ""),
        ("[]", ""),
        ("[a", ""),
        ("(a", ""),
        ("\\u00", ""),
        ("\\x41", ""),
        ("a{3,2}", ""),
        ("a{,2}", ""),
        (&deep, ""),
        ("", ""),
        ("a\\z", ""),
        ("\\q", ""),
        ("a", "y"),
        ("a", "ii"),
        ("(?i)a", ""),
        ("a", "g"),
        (&groups, ""),
        ("[\\b]", ""),
        (&long, ""),
        ("(?<1>a)", ""),
        ("(?<a>)(?<a>)", ""),
        ("(?P<a>)", ""),
        ("(?:a{1000}){2}", ""),
        ("[[:alpha:]]", ""),
        ("a*+", ""),
        ("\\p{X}", ""),
        ("[a-\\d]", ""),
        ("[z-a]", ""),
        ("^*", ""),
        ("a**", ""),
        ("\\Aa", ""),
        ("a{1001}", ""),
        ("a)", ""),
        ("*", ""),
    ];
    let lines: Vec<_> = include_str!("regex.tsv").lines().collect();
    assert_eq!(lines.len(), samples.len());
    for ((pattern, flags), line) in samples.iter().zip(lines) {
        let say = crate::regex::Regex::new(pattern, flags).unwrap_err().say;
        assert_eq!(format!("{say:?}"), line.split('\t').next().unwrap());
        assert_eq!(
            pattern_fault(say as usize),
            line.split_once('\t').unwrap().1
        );
    }
}
