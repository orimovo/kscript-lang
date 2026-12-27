//! The tables and columns that the project's migrations make, read from their
//! text: what a name in a migration step can be. Nothing runs.
use super::{Document, Server, analysis::Analysis, queries::rich_item, range};
use crate::{
    json::json,
    maps::{BTreeMap, BTreeSet},
};
use serde_json::Value;

type Schema = BTreeMap<String, BTreeSet<String>>;

const LIBRARY: &str = "\"kscript/migration\"";

/// A quoted name without its quotes.
fn text(token: &str) -> Option<&str> {
    token.strip_prefix('"')?.strip_suffix('"')
}

fn tokens(source: &str) -> Vec<&str> {
    crate::syntax::cursor(source).map_or_else(Vec::new, |(_, tokens)| tokens)
}

/// The names a step inside a table gives that table.
fn makes<'a>(verb: &str, tokens: &[&'a str]) -> Vec<&'a str> {
    let named = tokens.first().and_then(|t| text(t));
    match verb {
        "id" | "numberedId" => vec![named.unwrap_or("id")],
        "timestamps" => vec!["created_at", "updated_at"],
        "softDeletes" => vec!["deleted_at"],
        "string" | "text" | "integer" | "bigInteger" | "boolean" | "float" | "foreignId"
        | "email" | "uuid" | "date" | "datetime" | "json" | "password" | "enum" => {
            named.into_iter().collect()
        }
        "renameColumn" => tokens.get(2).and_then(|t| text(t)).into_iter().collect(),
        _ => vec![],
    }
}

/// The table whose block holds the end of `tokens`.
fn inside<'a>(tokens: &[&'a str]) -> Option<&'a str> {
    let mut depth = 0usize;
    for (i, token) in tokens.iter().enumerate().rev() {
        match *token {
            "}" => depth += 1,
            "{" if depth > 0 => depth -= 1,
            "{" => {
                if let [.., "create" | "table", "(", name, ")"] = tokens[..i] {
                    return text(name);
                }
            }
            _ => {}
        }
    }
    None
}

fn read(source: &str, schema: &mut Schema) {
    let tokens = tokens(source);
    let (mut table, mut depth) = (None::<(&str, usize)>, 0usize);
    for i in 0..tokens.len() {
        match tokens[i] {
            "{" => {
                depth += 1;
                if let [.., "create" | "table", "(", name, ")"] = tokens[..i]
                    && let Some(name) = text(name)
                {
                    schema.entry(name.to_owned()).or_default();
                    table = Some((name, depth));
                }
            }
            "}" => {
                if table.is_some_and(|(_, at)| at == depth) {
                    table = None;
                }
                depth = depth.saturating_sub(1);
            }
            "(" if i > 0 => {
                if tokens[i - 1] == "rename"
                    && table.is_none()
                    && let Some(&[from, ",", to]) = tokens.get(i + 1..i + 4)
                    && let (Some(from), Some(to)) = (text(from), text(to))
                {
                    let columns = schema.get(from).cloned().unwrap_or_default();
                    schema.entry(to.to_owned()).or_default().extend(columns);
                }
                if let Some((name, _)) = table {
                    let columns = makes(tokens[i - 1], &tokens[i + 1..]);
                    let known = schema.entry(name.to_owned()).or_default();
                    known.extend(columns.into_iter().map(str::to_owned));
                }
            }
            _ => {}
        }
    }
}

/// What a name written after `tokens` stands for: `None` is a table, `Some`
/// a column of that table.
fn place<'a>(tokens: &[&'a str]) -> Option<Option<&'a str>> {
    match tokens {
        [
            ..,
            "table" | "drop" | "dropIfExists" | "rename" | "numberKey",
            "(",
        ] => Some(None),
        [.., "addReference", "(", _, ",", _, ",", "to", ":"] => Some(None),
        [.., "addReference", "(", table, ","] => Some(Some(text(table)?)),
        [.., "renameColumn" | "dropColumn", "("] => Some(Some(inside(tokens)?)),
        [before @ .., "primary", "(", "["] => Some(Some(inside(before)?)),
        _ => None,
    }
}

impl Server {
    fn schema(&self, uri: &str, source: &str) -> Schema {
        let mut schema = Schema::default();
        for script in self.workspace.scripts(uri) {
            if script.uri == uri {
                continue;
            }
            let text = match self.documents.get(&script.uri) {
                Some(open) => Some(open.text.clone()),
                None => script.read(),
            };
            if let Some(text) = text.filter(|text| text.contains(LIBRARY)) {
                read(&text, &mut schema);
            }
        }
        read(source, &mut schema);
        schema
    }

    /// The tables or columns that can be written in the quotes at the caret.
    pub(super) fn migration_names(&self, uri: &str, a: &Analysis<'_>, at: usize) -> Option<Value> {
        let source = a.source;
        if !source.contains(LIBRARY) {
            return None;
        }
        let before = source.get(..at)?;
        let quote = before
            .rfind(['"', '\n'])
            .filter(|i| before[*i..].starts_with('"'))?;
        let wanted = place(&tokens(&before[..quote]))?;
        let typed = &before[quote + 1..];
        // The text is half written, so the file is read up to it.
        let schema = self.schema(uri, &source[..quote]);
        let (names, kind): (Vec<&String>, _) = match wanted {
            None => (schema.keys().collect(), "type"),
            Some(table) => (schema.get(table)?.iter().collect(), "property"),
        };
        let items: Vec<_> = names
            .into_iter()
            .filter(|name| name.starts_with(typed))
            .take(256)
            .map(|name| rich_item(name, kind, name, ""))
            .collect();
        Some(
            json!({"items":items,"range":range(source, &json!({"start":quote + 1,"end":at})),"incomplete":false}),
        )
    }

    /// A step that names a table or a column which no migration makes.
    pub(super) fn migration_notes(&self, uri: &str, document: &Document) -> Vec<Value> {
        let source = document.text.as_str();
        if !source.contains(LIBRARY) {
            return vec![];
        }
        let tokens = tokens(source);
        // Where each token starts, found again in order.
        let mut from = 0;
        let starts: Vec<usize> = tokens
            .iter()
            .map(|token| {
                let found = source[from..].find(token).map_or(from, |i| from + i);
                from = found + token.len();
                found
            })
            .collect();
        let mut schema = None;
        let mut notes = vec![];
        for (i, token) in tokens.iter().enumerate() {
            let Some(name) = text(token) else {
                continue;
            };
            let wanted = match &tokens[..i] {
                [.., "renameColumn" | "dropColumn", "("] => inside(&tokens[..i]),
                _ => continue,
            };
            let Some(table) = wanted else {
                continue;
            };
            let schema = schema.get_or_insert_with(|| self.schema(uri, source));
            // A table that no migration here makes is not known to lack it.
            let Some(columns) = schema.get(table).filter(|c| !c.is_empty()) else {
                continue;
            };
            if !columns.contains(name) {
                notes.push(json!({
                    "code":"KS_COLUMN",
                    "message":format!("No migration here gives {table} a column {name}"),
                    "start":starts[i],"end":starts[i] + token.len(),"severity":"warning"
                }));
            }
        }
        notes
    }
}
