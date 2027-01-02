//! The change to the text that puts a mistake right, where the compiler knows
//! it. The editor offers it as a quick fix, JSON carries it, and `kscript check
//! --fix` makes the ones that are `certain`: there the compiler knows what was
//! meant, and does not guess it from a similar name.
use crate::json::json;
use serde_json::Value;

pub(crate) struct Edit {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) text: String,
}

impl Edit {
    pub(crate) fn json(&self) -> Value {
        json!({"start":self.start,"end":self.end,"text":self.text})
    }
}

pub(crate) fn edit(source: &str, issue: &Value) -> Option<Edit> {
    let start = issue["start"].as_u64()? as usize;
    let end = issue["end"].as_u64()? as usize;
    source.get(start..end)?;
    // The `fix` of a lock is a command, not a text.
    let text = match issue["code"].as_str()? {
        "KS_RENAMED" | "KS_FIELD" | "KS_METHOD" | "KS_CALL" | "KS_NAME" | "KS_IMPORT"
        | "KS_SYNTAX" => issue["fix"].as_str()?,
        // A near name replaces the name alone.
        "KS_ENUM" | "KS_LABEL" => {
            let start = issue["replace"][0].as_u64()? as usize;
            let end = issue["replace"][1].as_u64()? as usize;
            source.get(start..end)?;
            let text = issue["fix"].as_str()?.to_owned();
            return Some(Edit { start, end, text });
        }
        "KS_DEPRECATED" => issue["use"].as_str()?,
        // An unused import goes with its line.
        "KS_UNUSED" => {
            let start = issue["remove"][0].as_u64()? as usize;
            let end = issue["remove"][1].as_u64()? as usize;
            source.get(start..end)?;
            let text = String::new();
            return Some(Edit { start, end, text });
        }
        "KS_MATCH" => return arms(source, issue, start),
        _ => return None,
    };
    let text = text.to_owned();
    Some(Edit { start, end, text })
}

/// What a fix does, in words that `check`, the editor and `--json` all show.
pub(crate) fn title(issue: &Value, edit: &Edit) -> String {
    match issue["code"].as_str() {
        Some("KS_MATCH") => "Add the missing match arms".into(),
        Some("KS_UNUSED") => "Remove the unused import".into(),
        _ if edit.text.is_empty() => "Remove it".into(),
        _ => format!("Change to {}", edit.text),
    }
}

/// Adds an arm for each variant that the match leaves out.
fn arms(source: &str, issue: &Value, start: usize) -> Option<Edit> {
    let arms = issue["arms"].as_array()?;
    let arms: Vec<_> = arms.iter().filter_map(Value::as_str).collect();
    if arms.is_empty() {
        return None;
    }
    // A `rule match` line refuses until its fields are written.
    let result = issue["result"].as_str().unwrap_or("null");
    let line = source[..start].rfind('\n').map_or(0, |i| i + 1);
    let before = &source[line..start];
    let (at, text) = if before.trim().is_empty() {
        // The brace has its own line: one arm a line above it.
        let eol = if source[..line].ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let text: String = arms
            .iter()
            .map(|arm| format!("{before}    {arm} => {result}{eol}"))
            .collect();
        (line, text)
    } else {
        let head = source[..start].trim_end();
        let sep = if head.ends_with(',') { " " } else { ", " };
        let text: Vec<_> = arms
            .iter()
            .map(|arm| format!("{arm} => {result}"))
            .collect();
        (head.len(), format!("{sep}{}", text.join(", ")))
    };
    Some(Edit {
        start: at,
        end: at,
        text,
    })
}
