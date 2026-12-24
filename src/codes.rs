// One registry for every diagnostic code: title, why and help. The CLI, JSON
// output and `kscript explain CODE` read the same text. Entries are constant
// plain text; runtime values travel in structured fields, never in them.
use serde_json::{Value, json};
use std::{fs, io::Read};

const REGISTRY: &str = include_str!("codes.tsv");

pub struct Entry {
    pub title: &'static str,
    pub why: &'static str,
    pub help: &'static str,
}

pub fn lookup(code: &str) -> Option<Entry> {
    REGISTRY.lines().find_map(|line| {
        let mut f = line.split('\t');
        (f.next()? == code).then(|| Entry {
            title: f.next().unwrap_or_default(),
            why: f.next().unwrap_or_default(),
            help: f.next().unwrap_or_default(),
        })
    })
}

/// One-based line and column (in characters) of a byte offset.
fn position(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let at = (0..=at)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    let before = &text[..at];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

fn read(file: &str) -> Option<String> {
    let meta = fs::symlink_metadata(file).ok()?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut text = String::new();
    fs::File::open(file).ok()?.read_to_string(&mut text).ok()?;
    Some(text)
}

fn span(file: &str, start: usize, end: usize) -> Option<Value> {
    let text = read(file)?;
    let (line, column) = position(&text, start);
    let (end_line, end_column) = position(&text, end.max(start));
    Some(json!({"line":line,"column":column,"endLine":end_line,"endColumn":end_column}))
}

/// Add the registry text and resolved positions to a diagnostic. The original
/// fields stay as they were, so existing consumers keep working.
pub fn enrich(error: &mut Value) {
    let Some(code) = error["code"].as_str().map(str::to_owned) else {
        return;
    };
    if let Some(entry) = lookup(&code) {
        error["title"] = json!(entry.title);
        error["why"] = json!(entry.why);
        // A site that knows its trigger supplies its own fix; the registry is the fallback.
        if error.get("help").is_none() {
            // A site that knows its trigger supplies its own fix; the registry is the fallback.
            if error.get("help").is_none() {
                error["help"] = json!(entry.help);
            }
        }
        error["explain"] = json!(format!("kscript explain {code}"));
    }
    for key in ["", "callSite"] {
        let target = if key.is_empty() {
            &mut *error
        } else {
            match error.get_mut(key) {
                Some(v) => v,
                None => continue,
            }
        };
        let (Some(file), Some(start)) = (target["file"].as_str(), target["start"].as_u64()) else {
            continue;
        };
        let end = target["end"].as_u64().unwrap_or(start) as usize;
        if let Some(found) = span(file, start as usize, end) {
            target["span"] = found;
        }
    }
    // Only a refused permission has a second place.
    #[cfg(feature = "host")]
    let related = error.get_mut("related").and_then(Value::as_array_mut);
    #[cfg(feature = "host")]
    for place in related.into_iter().flatten() {
        let (file, start) = (place["file"].as_str(), place["start"].as_u64());
        let end = place["end"].as_u64().or(start);
        if let (Some(file), Some(start), Some(end)) = (file, start, end)
            && let Some(found) = span(file, start as usize, end as usize)
        {
            place["span"] = found;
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
fn shorten(file: &str) -> String {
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

/// The rustc-style human form of a diagnostic that `enrich` has processed.
pub fn render(error: &Value) -> String {
    let clean = |k: &str| {
        error[k]
            .as_str()
            .map(super::terminal::clean)
            .unwrap_or_default()
    };
    let code = clean("code");
    // What a script itself says comes first.
    let told = &*code == "KS_THROW" && error["message"] != "Execution failed";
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
        json!({"code":"KS_CODE_UNKNOWN","message":"No such diagnostic code. Run 'kscript explain' with a KS_ code from an error."})
    })?;
    Ok(json!({"code":code,"title":entry.title,"why":entry.why,"help":entry.help}))
}
