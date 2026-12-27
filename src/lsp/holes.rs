//! The pieces of a text block that a formatter of its language has to give
//! back unchanged: what KScript or a library fills in. An editor that finds
//! any of them changed leaves the block as it was typed.
use crate::syntax;

/// A name or a dotted path, which `{ }` or `{$ }` holds.
fn name(inner: &str) -> bool {
    let inner = inner.strip_prefix('$').unwrap_or(inner);
    inner.split('.').all(|part| {
        part.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && part.chars().all(|c| c.is_alphanumeric() || c == '_')
    })
}

/// Where the `<style>` or `<script>` that starts at `at` ends.
fn raw_end(body: &str, at: usize) -> Option<usize> {
    let rest = &body[at..];
    let tag = ["style", "script"].into_iter().find(|tag| {
        rest.get(1..=tag.len())
            .is_some_and(|name| name.eq_ignore_ascii_case(tag))
    })?;
    let end = rest.to_ascii_lowercase().find(&format!("</{tag}"));
    Some(end.map_or(body.len(), |end| at + end))
}

/// The pieces, in the order they are written.
pub(super) fn holes<'a>(language: &str, body: &'a str) -> Vec<&'a str> {
    let markup = language.eq_ignore_ascii_case("html");
    let sql = language.eq_ignore_ascii_case("sql");
    let mut found = vec![];
    // Up to here the text is a style or a script, whose braces are its own.
    let mut raw = 0;
    let mut next = 0;
    for (at, c) in body.char_indices() {
        if at < next || found.len() == 1024 {
            continue;
        }
        match c {
            '<' if markup => raw = raw_end(body, at).unwrap_or(raw),
            '{' => {
                let end = if markup && at >= raw {
                    syntax::closing_brace(body, at + 1)
                } else {
                    let close = body[at + 1..].find(['{', '}', '\n']);
                    close
                        .map(|i| at + 1 + i)
                        .filter(|&i| body[i..].starts_with('}') && name(&body[at + 1..i]))
                };
                // `closing_brace` gives the place of the `}`.
                if let Some(end) = end {
                    found.push(&body[at..=end]);
                    next = end + 1;
                }
            }
            '?' if sql => found.push(&body[at..=at]),
            ':' | '$' if sql && !body[..at].ends_with(':') => {
                let rest = &body[at + 1..];
                let length = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                if length > 0 {
                    found.push(&body[at..at + 1 + length]);
                    next = at + 1 + length;
                }
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::holes;

    #[test]
    fn a_block_keeps_what_is_filled_in_and_nothing_else() {
        let sql = "select a::text from t where id = {id} and x = :name or y = $1 or z = ?";
        assert_eq!(holes("sql", sql), ["{id}", ":name", "$1", "?"]);
        // The braces of an object are its own.
        let json = "{\"a\": {\"b\": 1}, \"c\": {name}}";
        assert_eq!(holes("json", json), ["{name}"]);
        let css = ".a { color: {$brand}; }";
        assert_eq!(holes("css", css), ["{$brand}"]);
        let html = "<p title={user.name}>{n > 1 ? \"{n} books\" : \"one\"}</p>\n<style>\n.a { color: red }\n</style>";
        assert_eq!(
            holes("html", html),
            ["{user.name}", "{n > 1 ? \"{n} books\" : \"one\"}"]
        );
        assert!(holes("", "a { b } c").is_empty());
    }
}
