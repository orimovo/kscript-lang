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
    let rest = &body.as_bytes()[at + 1..];
    let tag = ["style", "script"].into_iter().find(|tag| {
        // `<styled-x>` is another tag.
        rest.len() >= tag.len()
            && rest[..tag.len()].eq_ignore_ascii_case(tag.as_bytes())
            && rest
                .get(tag.len())
                .is_none_or(|&c| c.is_ascii_whitespace() || matches!(c, b'>' | b'/'))
    })?;
    // Searched in place: the rest of a large block is never copied.
    let closes = |from: &[u8]| {
        from.len() >= tag.len() + 2
            && from.starts_with(b"</")
            && from[2..2 + tag.len()].eq_ignore_ascii_case(tag.as_bytes())
    };
    let end = body[at..]
        .match_indices("</")
        .map(|(i, _)| at + i)
        .find(|&i| closes(&body.as_bytes()[i..]));
    Some(end.unwrap_or(body.len()))
}

/// A block with more pieces than this is not formatted at all.
const MAX_HOLES: usize = 1024;

/// The pieces, in the order they are written. None when there are too many to
/// name: a formatter could then change one that nobody compares.
pub(super) fn holes<'a>(language: &str, body: &'a str) -> Option<Vec<&'a str>> {
    let markup = language.eq_ignore_ascii_case("html");
    let sql = language.eq_ignore_ascii_case("sql");
    let mut found = vec![];
    // Up to here the text is a style or a script, whose braces are its own.
    let mut raw = 0;
    let mut next = 0;
    for (at, c) in body.char_indices() {
        if found.len() > MAX_HOLES {
            return None;
        }
        if at < next {
            continue;
        }
        match c {
            // Inside a style or a script no tag starts.
            '<' if markup && at >= raw => raw = raw_end(body, at).unwrap_or(raw),
            // An escaped brace is a piece of its own, so one that loses or
            // gains its backslash is seen.
            '{' if body[..at].ends_with('\\') => found.push(&body[at - 1..=at]),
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
    (found.len() <= MAX_HOLES).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::{MAX_HOLES, holes, raw_end};

    fn found<'a>(language: &str, body: &'a str) -> Vec<&'a str> {
        holes(language, body).unwrap()
    }

    #[test]
    fn a_block_keeps_what_is_filled_in_and_nothing_else() {
        let sql = "select a::text from t where id = {id} and x = :name or y = $1 or z = ?";
        assert_eq!(found("sql", sql), ["{id}", ":name", "$1", "?"]);
        // The braces of an object are its own.
        let json = "{\"a\": {\"b\": 1}, \"c\": {name}}";
        assert_eq!(found("json", json), ["{name}"]);
        let css = ".a { color: {$brand}; }";
        assert_eq!(found("css", css), ["{$brand}"]);
        let html = "<p title={user.name}>{n > 1 ? \"{n} books\" : \"one\"}</p>\n<STYLE>\n.a { color: red }\n</Style>";
        assert_eq!(
            found("html", html),
            ["{user.name}", "{n > 1 ? \"{n} books\" : \"one\"}"]
        );
        assert!(found("", "a { b } c").is_empty());
    }

    #[test]
    fn a_tag_that_only_starts_like_a_style_is_markup() {
        assert_eq!(found("html", "<styled-x>{a}</styled-x>{b}"), ["{a}", "{b}"]);
        assert_eq!(found("html", "<scripts>{a}</scripts>"), ["{a}"]);
        assert_eq!(raw_end("<style-guide>", 0), None);
        assert_eq!(raw_end("<style>a</style>", 0), Some(8));
        assert_eq!(raw_end("<script defer>a", 0), Some(15));
    }

    #[test]
    fn many_tags_inside_a_style_are_passed_over_once() {
        // A megabyte of openings. Searching the rest at each one would take
        // minutes, so the test would not end.
        let body = format!("<style>{}</style>{{a}}", "<style".repeat(160_000));
        assert_eq!(found("html", &body), ["{a}"]);
    }

    #[test]
    fn a_block_with_too_many_pieces_is_not_formatted() {
        assert_eq!(found("sql", &"?".repeat(MAX_HOLES)).len(), MAX_HOLES);
        assert_eq!(holes("sql", &"?".repeat(MAX_HOLES + 1)), None);
        assert_eq!(holes("sql", &"{a} ".repeat(MAX_HOLES + 1)), None);
    }
}
