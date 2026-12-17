//! The reference checker for a fenced html view (F14 B). `component Counter`
//! and a `view Name(...) { … }` declaration both run it, so a typo in
//! `{count}` or `on={incrment}` is a compile error with a source span and
//! never silent text.
//!
//! The source stays data: this module reads names and spans and never
//! changes the markup. The html library escapes each slot for its context.
//!
//! | Written | Meaning |
//! | --- | --- |
//! | `{name}` or `{name.field}` in text | A slot. The root must be a declared slot |
//! | `attr="… {name} …"` | A slot in a quoted attribute |
//! | `on={method}` | A handler reference. The method must be declared |
//! | `\{` | A literal `{` |
//! | `<style>` and `<script>` bodies | Never scanned |
//! | a `{` not followed by a name | A literal `{` |
//!
//! Refused: a slot in `href`, `src`, `action`, `formaction`, an `on…`
//! attribute or an unquoted attribute (`KS_VIEW`); a handler outside `on=`
//! (`KS_VIEW`); a name nobody declared (`KS_NAME`); an unclosed `{name`
//! (`KS_VIEW`).
// The checker is shared by `component` views and `view` declarations, which
// call it when the html fence child lands. Until then only its tests run it.
#![cfg_attr(not(test), allow(dead_code))]

/// Where a reference sits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Site {
    /// Element text.
    Text,
    /// A quoted attribute value, with the attribute name in lower case.
    Attribute(String),
    /// The value of `on=`.
    Handler,
}

/// One checked `{…}` reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reference {
    /// The root name: a slot, or a handler at `Site::Handler`.
    pub name: String,
    /// The `.field` accesses after the root, unchecked here.
    pub path: Vec<String>,
    /// Byte span of the whole `{…}` in the file, from `base`.
    pub span: (usize, usize),
    pub site: Site,
}

/// A rejected view: a diagnostic code, a fixed message and a span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rejection {
    pub code: &'static str,
    pub message: &'static str,
    pub span: (usize, usize),
}

/// Attributes whose value is a URL or script, never a slot.
fn forbidden(attribute: &str) -> bool {
    matches!(
        attribute,
        "href" | "src" | "action" | "formaction" | "srcset" | "style"
    ) || attribute.starts_with("on")
}

fn name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn name_part(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Check every reference in `source`, which starts at byte `base` of its
/// file. `slots` and `handlers` are the declared names. Returns the
/// references in source order.
pub(crate) fn check(
    source: &str,
    base: usize,
    slots: &[&str],
    handlers: &[&str],
) -> Result<Vec<Reference>, Rejection> {
    let bytes = source.as_bytes();
    let mut found = vec![];
    let mut at = 0;
    // The attribute being read inside a tag, and its quote.
    let mut tag = false;
    let mut attribute = String::new();
    let mut quote: Option<u8> = None;
    let reject = |code, message, from: usize, to: usize| Rejection {
        code,
        message,
        span: (base + from, base + to),
    };
    while at < bytes.len() {
        let c = bytes[at];
        // Raw text elements are data.
        if !tag
            && c == b'<'
            && let Some(skip) = raw_text(source, at)
        {
            at = skip;
            continue;
        }
        if !tag && source[at..].starts_with("<!--") {
            at = source[at..].find("-->").map_or(bytes.len(), |n| at + n + 3);
            continue;
        }
        if !tag && c == b'<' && bytes.get(at + 1).is_some_and(|b| b.is_ascii_alphabetic()) {
            tag = true;
            attribute.clear();
            quote = None;
            at += 1;
            continue;
        }
        if tag && quote.is_none() {
            match c {
                b'>' => {
                    tag = false;
                    attribute.clear();
                }
                b'"' | b'\'' => quote = Some(c),
                b'=' => {}
                c if (c as char).is_ascii_whitespace() => attribute.clear(),
                _ => {}
            }
        } else if tag && quote == Some(c) {
            quote = None;
            attribute.clear();
        }
        if c == b'\\' && bytes.get(at + 1) == Some(&b'{') {
            at += 2;
            continue;
        }
        if c != b'{' {
            if tag && quote.is_none() && (c.is_ascii_alphanumeric() || c == b'-' || c == b':') {
                attribute.push((c as char).to_ascii_lowercase());
            }
            // Step a whole character so slices stay on boundaries.
            at += source[at..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        // A reference needs a name right after the brace.
        let rest = &source[at + 1..];
        if !rest.chars().next().is_some_and(name_start) {
            at += 1;
            continue;
        }
        let mut end = at + 1;
        let mut parts: Vec<&str> = vec![];
        loop {
            let tail = &source[end..];
            let len = tail.find(|c: char| !name_part(c)).unwrap_or(tail.len());
            if len == 0 {
                break;
            }
            parts.push(&tail[..len]);
            end += len;
            if source[end..].starts_with('.')
                && source[end + 1..].chars().next().is_some_and(name_start)
            {
                end += 1;
                continue;
            }
            break;
        }
        if !source[end..].starts_with('}') {
            // `{count` or `{count + 1}`: a half-written reference.
            return Err(reject(
                "KS_VIEW",
                "Expected } to close this reference",
                at,
                end.max(at + 1),
            ));
        }
        let span = (at, end + 1);
        let root = parts[0];
        let path: Vec<String> = parts[1..].iter().map(|s| (*s).to_owned()).collect();
        let on = tag && quote.is_none() && attribute == "on" && source[..at].ends_with('=');
        let site = if on {
            Site::Handler
        } else if tag {
            if quote.is_none() {
                return Err(reject(
                    "KS_VIEW",
                    "Quote an attribute value that holds a reference",
                    span.0,
                    span.1,
                ));
            }
            if forbidden(&attribute) {
                return Err(reject(
                    "KS_VIEW",
                    "A reference cannot appear in a URL, style or event attribute",
                    span.0,
                    span.1,
                ));
            }
            Site::Attribute(attribute.clone())
        } else {
            Site::Text
        };
        let is_slot = slots.contains(&root);
        let is_handler = handlers.contains(&root);
        match &site {
            Site::Handler if !path.is_empty() || !is_handler => {
                return Err(if is_slot || !path.is_empty() {
                    reject("KS_VIEW", "on= takes a declared method", span.0, span.1)
                } else {
                    reject("KS_NAME", "Unknown method", span.0, span.1)
                });
            }
            Site::Text | Site::Attribute(_) if !is_slot => {
                return Err(if is_handler {
                    reject("KS_VIEW", "A method belongs in on=", span.0, span.1)
                } else {
                    reject("KS_NAME", "Unknown name", span.0, span.1)
                });
            }
            _ => {}
        }
        found.push(Reference {
            name: root.to_owned(),
            path,
            span: (base + span.0, base + span.1),
            site,
        });
        at = span.1;
    }
    Ok(found)
}

/// The end of a `<style>` or `<script>` element that starts at `at`.
fn raw_text(source: &str, at: usize) -> Option<usize> {
    let lower = |s: &str| s.to_ascii_lowercase();
    for tag in ["style", "script"] {
        let head = &source[at..];
        let open = format!("<{tag}");
        if head.len() > open.len()
            && head.get(..open.len()).is_some_and(|h| lower(h) == open)
            && head[open.len()..]
                .chars()
                .next()
                .is_some_and(|c| c == '>' || c.is_ascii_whitespace())
        {
            let close = format!("</{tag}");
            let after = lower(head).find(&close).unwrap_or(head.len());
            let end = head[after..]
                .find('>')
                .map_or(head.len(), |n| after + n + 1);
            return Some(at + end);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOTS: &[&str] = &["count", "label", "book"];
    const HANDLERS: &[&str] = &["increment", "rename"];

    fn ok(source: &str) -> Vec<Reference> {
        check(source, 0, SLOTS, HANDLERS).unwrap()
    }

    fn code(source: &str) -> &'static str {
        check(source, 0, SLOTS, HANDLERS).unwrap_err().code
    }

    #[test]
    fn slots_and_handlers_are_found_in_source_order() {
        let found = ok("<h2>{label}</h2><p>{count}</p><button on={increment}>+1</button>");
        let names: Vec<&str> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["label", "count", "increment"]);
        assert_eq!(found[2].site, Site::Handler);
        assert_eq!(found[0].site, Site::Text);
    }

    #[test]
    fn a_path_keeps_its_root_and_fields() {
        let found = ok("<p>{book.title.text}</p>");
        assert_eq!(found[0].name, "book");
        assert_eq!(found[0].path, ["title", "text"]);
    }

    #[test]
    fn spans_start_at_the_base_offset() {
        let found = check("<p>{count}</p>", 100, SLOTS, HANDLERS).unwrap();
        assert_eq!(found[0].span, (103, 110));
    }

    #[test]
    fn unknown_names_are_name_errors() {
        assert_eq!(code("<p>{cnt}</p>"), "KS_NAME");
        assert_eq!(code("<button on={incrment}>+</button>"), "KS_NAME");
    }

    #[test]
    fn a_handler_outside_on_and_a_slot_inside_it_are_view_errors() {
        assert_eq!(code("<p>{increment}</p>"), "KS_VIEW");
        assert_eq!(code("<button on={count}>+</button>"), "KS_VIEW");
        assert_eq!(code("<button on={increment.x}>+</button>"), "KS_VIEW");
    }

    #[test]
    fn urls_scripts_events_and_unquoted_values_refuse_slots() {
        for source in [
            "<a href=\"{label}\">x</a>",
            "<img src=\"/a/{label}\">",
            "<form action='{label}'></form>",
            "<p onclick=\"{label}\">x</p>",
            "<p style=\"color: {label}\">x</p>",
            "<input value={label}>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert_eq!(ok("<input name=\"label\" value=\"{label}\">").len(), 1);
    }

    #[test]
    fn style_script_comments_and_escapes_are_data() {
        let found = ok(
            "<style>.a { color: red } {nope}</style><script>if (x) { y }</script><!-- {gone} -->\\{count} {label}",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "label");
    }

    #[test]
    fn a_brace_without_a_name_is_literal_and_a_half_reference_is_refused() {
        assert!(ok("<p>{ } {1} {\"a\": 1}</p>").is_empty());
        assert_eq!(code("<p>{count</p>"), "KS_VIEW");
        assert_eq!(code("<p>{count + 1}</p>"), "KS_VIEW");
    }

    #[test]
    fn non_ascii_text_keeps_spans_on_byte_boundaries() {
        let found = check("<p>café {count}</p>", 0, SLOTS, HANDLERS).unwrap();
        assert_eq!(
            &"<p>café {count}</p>"[found[0].span.0..found[0].span.1],
            "{count}"
        );
    }

    #[test]
    fn every_prefix_of_a_document_is_checked_without_a_panic() {
        let doc = "<p class=\"é{label}\">café {count} \\{ <!-- { --> <style>{x</style> é<scriptx> <button on={increment}>日本</button> <a href='{label}'>";
        for (end, _) in doc.char_indices().chain([(doc.len(), ' ')]) {
            let _ = check(&doc[..end], 3, SLOTS, HANDLERS);
        }
    }
}
