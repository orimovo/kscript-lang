//! Checks of `.ks.css`, `.ks.scss` and `.ks.sass` files while they are typed. What fills a
//! `{$name}` is only known when the stylesheet is compiled, so a plain 0 stands
//! in for each.
use super::{Server, offset, range};
use crate::{css, json::json};
use serde_json::Value;
use std::io;

/// Whether the sheet reads Sass comments, and whether it is indented.
fn kind(uri: &str) -> Option<(bool, bool)> {
    match uri.rsplit_once(".ks.")?.1 {
        "css" => Some((false, false)),
        "scss" => Some((true, false)),
        "sass" => Some((true, true)),
        _ => None,
    }
}

/// The first thing `kscript css` would refuse, on its line.
fn problem(text: &str, (scss, indented): (bool, bool)) -> Option<Value> {
    let vars = text
        .split("{$")
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| (name.to_owned(), "0".to_owned()))
        .collect();
    let refused = css::draft(text, scss, indented, &vars).err()?;
    let start = super::starts(text)
        .nth(refused.line.saturating_sub(1))
        .unwrap_or_default();
    let line = text[start..].lines().next().unwrap_or_default();
    Some(json!({
        "range":range(text, &json!({"start":start,"end":start + line.len()})),
        "code":"KS_CSS","message":refused.message
    }))
}

impl Server {
    /// The answer to a message about an open stylesheet, or `None` when it is
    /// about something else.
    pub(super) fn sheet(&mut self, method: &str, params: &Value) -> Option<io::Result<Vec<Value>>> {
        let doc = &params["textDocument"];
        let uri = doc["uri"].as_str().filter(|uri| uri.len() <= 8192)?;
        let kind = kind(uri)?;
        let version = doc["version"].as_i64();
        let problems = match method {
            "textDocument/didOpen" if self.sheets.len() < 64 => {
                self.sheets
                    .insert(uri.to_owned(), doc["text"].as_str()?.to_owned());
                problem(&self.sheets[uri], kind)
            }
            "textDocument/didChange" => {
                let text = self.sheets.get_mut(uri)?;
                for change in params["contentChanges"].as_array()? {
                    let new = change["text"].as_str()?;
                    let part = &change["range"];
                    if part.is_null() {
                        *text = new.to_owned();
                    } else {
                        let from = offset(text, &part["start"])?;
                        let to = offset(text, &part["end"])?;
                        text.get(from..to)?;
                        text.replace_range(from..to, new);
                    }
                    if text.len() > css::SOURCE_LIMIT {
                        break;
                    }
                }
                problem(text, kind)
            }
            "textDocument/didClose" => {
                self.sheets.remove(uri)?;
                None
            }
            _ => return Some(Ok(vec![])),
        };
        let list: Vec<_> = problems.into_iter().collect();
        Some(self.diagnostics(uri, version, &list).map(|sent| vec![sent]))
    }
}
