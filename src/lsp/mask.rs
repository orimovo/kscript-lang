//! The symbols of a `kscript/mask` drawing, offered as keys of its rules. Read
//! from the text only.
use super::{Server, analysis::Analysis, queries::rich_item, range};
use crate::json::json;
use serde_json::Value;

/// The text between the quotes or the fence marks of a token.
fn body(token: &str) -> Option<&str> {
    if token.starts_with("```") {
        let (_, rest) = token.trim_matches('`').split_once('\n')?;
        return Some(rest);
    }
    token.strip_prefix('"')?.strip_suffix('"')
}

impl Server {
    pub(super) fn mask_symbols(&self, a: &Analysis<'_>, at: usize) -> Option<Value> {
        let source = a.source;
        if !source.contains("\"kscript/mask\"") {
            return None;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let start = source.get(..at)?.trim_end_matches(word).len();
        let (_, tokens) = crate::syntax::cursor(&source[..start])?;
        // The `{` of the rules, and in front of it the call.
        let open = tokens.iter().rposition(|t| *t == "{")?;
        if !matches!(tokens.last(), Some(&("{" | ","))) {
            return None;
        }
        let call = tokens[..open].iter().rposition(|t| *t == "define")?;
        let comma = call + tokens[call..open].iter().position(|t| *t == ",")?;
        let layout = *tokens.get(comma + 1)?;
        let drawing = body(layout).or_else(|| {
            let bound = tokens[..call].iter().rposition(|t| *t == layout)?;
            tokens[bound..call].iter().find_map(|t| body(t))
        })?;
        let mut symbols: Vec<char> = drawing
            .chars()
            .filter(|c| !matches!(c, '\n' | '\r' | ' ' | '\t' | '"' | '\\'))
            .collect();
        symbols.sort_unstable();
        symbols.dedup();
        let items: Vec<_> = symbols
            .iter()
            .take(64)
            .map(|c| {
                let key = if c.is_alphabetic() {
                    format!("{c}: ")
                } else {
                    format!("\"{c}\": ")
                };
                rich_item(&key, "property", &key, "A symbol of the drawing")
            })
            .collect();
        Some(
            json!({"items":items,"range":range(source, &json!({"start":start,"end":at})),"incomplete":false}),
        )
    }
}
