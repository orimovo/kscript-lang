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
//! Refused: a slot in any attribute outside a short allowlist (`class`, `id`,
//! `title`, `alt`, `value`, `placeholder`, `name`, `for`, `lang`, `dir`,
//! `role`, `aria-*`, `data-*`), so URL, style, event, `srcdoc` and meta
//! sinks never take a slot (`KS_VIEW`); an unquoted slot other than `on=`
//! (`KS_VIEW`); a handler outside `on=` (`KS_VIEW`); a name nobody declared
//! (`KS_NAME`); an unclosed `{name` (`KS_VIEW`); an input over 1 MiB or an
//! attribute name over 64 bytes (`KS_VIEW`).
//!
//! The scanner follows the HTML tokenizer where it matters for safety:
//! whitespace around `=`, quotes that open only right after `=`, `<script/>`
//! as an open tag, `--!>` as a comment end, and raw text in `<script>` and
//! `<style>` (and tag-free text in `<textarea>` and `<title>`).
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
    /// The first slot of a URL attribute's value (`a href`, `img src`,
    /// `form action`). The library allows only a safe scheme or a relative
    /// URL.
    Url(String),
    /// Any later slot in such a value, or any slot after a literal path
    /// prefix such as `/books/`. The library percent-encodes it.
    Path(String),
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

const MAX_SOURCE: usize = 1 << 20;
const MAX_ATTRIBUTE: usize = 64;
const MAX_REFERENCES: usize = 4096;
const MAX_PATH: usize = 16;

/// Attributes that may hold a slot. Anything else can reach a URL, style,
/// script or navigation sink.
fn allowed(attribute: &str) -> bool {
    matches!(
        attribute,
        "class"
            | "id"
            | "title"
            | "alt"
            | "value"
            | "placeholder"
            | "name"
            | "for"
            | "lang"
            | "dir"
            | "role"
    ) || attribute.starts_with("aria-")
        || attribute.starts_with("data-") && !script_gadget(attribute)
}

/// `data-*` attributes that libraries on the page read as code or as
/// selectors: htmx, Knockout, Angular, Alpine, Stimulus, Turbo, Bootstrap and
/// Vue scoped styles. A page may use others, so a view author must still not
/// pass untrusted names.
fn script_gadget(attribute: &str) -> bool {
    [
        "data-hx",
        "data-bind",
        "data-ng",
        "data-x-",
        "data-alpine",
        "data-on",
        "data-action",
        "data-controller",
        "data-turbo",
        "data-bs-",
        "data-target",
        "data-toggle",
        "data-dismiss",
        "data-v-",
        "data-vue",
        "data-ember",
        "data-sveltekit",
        "data-script",
        "data-src",
        "data-href",
        "data-url",
        "data-template",
    ]
    .iter()
    .any(|prefix| attribute.starts_with(prefix))
}

fn name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn name_part(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// A reference that starts at `at`, which holds `{`. `Ok(None)` when no name
/// follows, so the brace is literal.
#[allow(clippy::type_complexity)]
fn reference(source: &str, at: usize) -> Result<Option<(usize, Vec<&str>)>, usize> {
    if !source[at + 1..].chars().next().is_some_and(name_start) {
        return Ok(None);
    }
    let mut end = at + 1;
    let mut parts = vec![];
    loop {
        let tail = &source[end..];
        let len = tail.find(|c: char| !name_part(c)).unwrap_or(tail.len());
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
    if source[end..].starts_with('}') {
        Ok(Some((end + 1, parts)))
    } else {
        Err(end)
    }
}

struct Scan<'a> {
    source: &'a str,
    base: usize,
    slots: &'a [&'a str],
    handlers: &'a [&'a str],
    found: Vec<Reference>,
    /// Open `<svg>` and `<math>` elements, where the parser's rules differ
    /// from HTML's, so no reference is allowed. A depth, not a flag: a nested
    /// element's end tag must not end the outer one.
    foreign: Vec<String>,
    /// Inside `<select>`, where older parsers ignore most start tags.
    select: bool,
}

impl Scan<'_> {
    fn reject(
        &self,
        code: &'static str,
        message: &'static str,
        from: usize,
        to: usize,
    ) -> Rejection {
        Rejection {
            code,
            message,
            span: (self.base + from, self.base + to),
        }
    }

    /// Check and record the reference at `at` for `site`. Returns the index
    /// after it, or `at + 1` for a literal brace.
    fn take(&mut self, at: usize, site: Site) -> Result<usize, Rejection> {
        let (end, parts) = match reference(self.source, at) {
            Ok(Some(found)) => found,
            Ok(None) => return Ok(at + 1),
            Err(end) => {
                return Err(self.reject(
                    "KS_VIEW",
                    "Expected } to close this reference",
                    at,
                    end.max(at + 1),
                ));
            }
        };
        // `<{x}` or `</{x}` lets a value open or end a tag.
        if self.source[..at].ends_with('<') || self.source[..at].ends_with("</") {
            return Err(self.reject("KS_VIEW", "A reference cannot follow <", at, end));
        }
        if !self.foreign.is_empty() {
            return Err(self.reject(
                "KS_VIEW",
                "A reference cannot appear inside svg or math",
                at,
                end,
            ));
        }
        if parts.len() > MAX_PATH {
            return Err(self.reject("KS_VIEW", "A reference path is too long", at, end));
        }
        let root = parts[0];
        let is_slot = self.slots.contains(&root);
        let is_handler = self.handlers.contains(&root);
        match &site {
            Site::Handler if parts.len() > 1 || !is_handler => {
                return Err(if is_slot || parts.len() > 1 {
                    self.reject("KS_VIEW", "on= takes a declared method", at, end)
                } else {
                    self.reject("KS_NAME", "Unknown method", at, end)
                });
            }
            Site::Text | Site::Attribute(_) | Site::Url(_) | Site::Path(_) if !is_slot => {
                return Err(if is_handler {
                    self.reject("KS_VIEW", "A method belongs in on=", at, end)
                } else {
                    self.reject("KS_NAME", "Unknown name", at, end)
                });
            }
            _ => {}
        }
        if self.found.len() >= MAX_REFERENCES {
            return Err(self.reject("KS_VIEW", "The view has too many references", at, end));
        }
        self.found.push(Reference {
            name: root.to_owned(),
            path: parts[1..].iter().map(|s| (*s).to_owned()).collect(),
            span: (self.base + at, self.base + end),
            site,
        });
        Ok(end)
    }

    /// Element text from `at` until a `<` that starts markup. `tags` is false
    /// in raw text, where only the closing tag ends it.
    fn text(&mut self, mut at: usize, close: Option<&str>) -> Result<usize, Rejection> {
        let bytes = self.source.as_bytes();
        while at < bytes.len() {
            match bytes[at] {
                b'\\' if bytes.get(at + 1) == Some(&b'{') => at += 2,
                b'{' if close.is_none() => at = self.take(at, Site::Text)?,
                // A script or style body is copied as written. A declared name
                // there would read like a slot and never be filled.
                b'{' => {
                    if let Ok(Some((end, parts))) = reference(self.source, at)
                        && (self.slots.contains(&parts[0]) || self.handlers.contains(&parts[0]))
                    {
                        return Err(self.reject(
                            "KS_VIEW",
                            "A raw text body takes no references",
                            at,
                            end,
                        ));
                    }
                    at += 1;
                }
                b'<' => {
                    if let Some(name) = close {
                        if closes(self.source, at, name) {
                            return Ok(at);
                        }
                        at += 1;
                    } else {
                        return Ok(at);
                    }
                }
                _ => at += self.source[at..].chars().next().map_or(1, char::len_utf8),
            }
        }
        Ok(at)
    }

    fn run(&mut self) -> Result<(), Rejection> {
        let bytes = self.source.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            at = self.text(at, None)?;
            if at >= bytes.len() {
                break;
            }
            // `<` here starts markup, or is a literal `<`.
            let rest = &self.source[at..];
            if let Some(body) = rest.strip_prefix("<!--") {
                at += 4 + comment_len(body);
            } else if rest.starts_with("<![CDATA[") {
                return Err(self.reject("KS_VIEW", "A view holds no CDATA section", at, at + 9));
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                at += rest.find('>').map_or(rest.len(), |n| n + 1);
            } else if rest.starts_with("</")
                && rest[2..].starts_with(|c: char| c.is_ascii_alphabetic())
            {
                // An end tag closes the innermost element only if it names it.
                // Any other end tag leaves the content foreign, the safe side.
                for name in ["svg", "math"] {
                    if closes(self.source, at, name)
                        && self.foreign.last().is_some_and(|open| open == name)
                    {
                        self.foreign.pop();
                    }
                }
                // A browser reads quoted values here too, so a `>` inside
                // one would not end the tag. No end tag needs a quote.
                let end = rest.find('>').map_or(rest.len(), |n| n + 1);
                if rest[..end].contains(['"', '\'']) {
                    return Err(self.reject("KS_VIEW", "An end tag holds no quote", at, at + end));
                }
                if closes(self.source, at, "select") {
                    self.select = false;
                }
                at += end;
            } else if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                let (next, name) = self.tag(at + 1)?;
                at = next;
                match name.as_str() {
                    "svg" | "math" => {
                        if self.foreign.len() >= MAX_PATH {
                            return Err(self.reject(
                                "KS_VIEW",
                                "svg and math nest too deeply",
                                at,
                                next,
                            ));
                        }
                        self.foreign.push(name.clone());
                    }
                    "select" => self.select = true,
                    // An older parser ignores `</select>` inside a template.
                    "template" if self.select => {
                        return Err(self.reject("KS_VIEW", "A select holds no template", at, next));
                    }
                    "plaintext" => {
                        return Err(self.reject(
                            "KS_VIEW",
                            "A view holds no plaintext element",
                            at,
                            next,
                        ));
                    }
                    // Raw text to a browser (`noscript` when scripting is on).
                    "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript" => {
                        let body = at;
                        at = self.text(at, Some(&name))?;
                        self.foreign_body(body, at)?;
                        // `<!--` changes where the parser thinks a script ends.
                        if name == "script" && self.source[body..at].contains("<!--") {
                            return Err(self.reject(
                                "KS_VIEW",
                                "A script holds no <!-- comment opener",
                                body,
                                at,
                            ));
                        }
                        if name == "noscript" {
                            self.noscript(body, at)?;
                        }
                    }
                    "textarea" | "title" => {
                        // Slots are text here, but tags are not markup.
                        let body = at;
                        at = self.rcdata(at, &name)?;
                        self.foreign_body(body, at)?;
                    }
                    _ => {}
                }
            } else {
                at += 1;
            }
        }
        Ok(())
    }

    /// With scripting off a `noscript` body is markup, so both readings must
    /// end it at the same `</noscript`: every tag closes inside the body, and
    /// nothing in it starts a comment or another raw text element.
    fn noscript(&mut self, mut at: usize, to: usize) -> Result<(), Rejection> {
        while let Some(found) = self.source[at..to].find('<') {
            at += found;
            let rest = &self.source[at..to];
            let next = if let Some(name) = rest.strip_prefix("</") {
                if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    at += 1;
                    continue;
                }
                rest.find('>')
                    .filter(|&end| !rest[..end].contains(['"', '\'']))
                    .map(|end| at + end + 1)
            } else if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                let (next, name) = self.tag(at + 1)?;
                let raw = matches!(
                    name.as_str(),
                    "script"
                        | "style"
                        | "xmp"
                        | "iframe"
                        | "noembed"
                        | "noframes"
                        | "textarea"
                        | "title"
                        | "plaintext"
                        | "svg"
                        | "math"
                        | "select"
                );
                (next <= to && !raw).then_some(next)
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                None
            } else {
                Some(at + 1)
            };
            at = next.ok_or_else(|| {
                self.reject(
                    "KS_VIEW",
                    "A noscript body holds only complete plain tags",
                    at,
                    to,
                )
            })?;
        }
        Ok(())
    }

    /// In `textarea` and `title`, a value written after `</`, `</tit` or the
    /// whole `</title` could complete the end tag, even when it is empty. The
    /// markup after it would then be live but checked as text.
    fn not_in_end_tag(&self, at: usize, name: &str) -> Result<(), Rejection> {
        if let Ok(Some((end, _))) = reference(self.source, at)
            && let Some(open) = self.source[..at].rfind('<')
            && format!("</{name}").starts_with(&self.source[open..at].to_ascii_lowercase())
        {
            return Err(self.reject("KS_VIEW", "A reference cannot extend an end tag", at, end));
        }
        Ok(())
    }

    /// Inside `svg`, `math` and `select` a browser may read `title`, `style` and the like
    /// as markup, not text. Without a `<` both readings agree.
    fn foreign_body(&self, from: usize, to: usize) -> Result<(), Rejection> {
        if (self.select || !self.foreign.is_empty())
            && let Some(at) = self.source[from..to].find('<')
        {
            return Err(self.reject(
                "KS_VIEW",
                "This element holds no markup here",
                from + at,
                from + at + 1,
            ));
        }
        Ok(())
    }

    /// Text that holds slots but no markup, up to `</name`.
    fn rcdata(&mut self, mut at: usize, name: &str) -> Result<usize, Rejection> {
        let bytes = self.source.as_bytes();
        while at < bytes.len() {
            match bytes[at] {
                b'\\' if bytes.get(at + 1) == Some(&b'{') => at += 2,
                b'{' => {
                    self.not_in_end_tag(at, name)?;
                    at = self.take(at, Site::Text)?;
                }
                b'<' if closes(self.source, at, name) => return Ok(at),
                _ => at += self.source[at..].chars().next().map_or(1, char::len_utf8),
            }
        }
        Ok(at)
    }

    /// Read a start tag whose name begins at `at`. Returns the index after
    /// `>` and the lower-case tag name.
    fn tag(&mut self, mut at: usize) -> Result<(usize, String), Rejection> {
        let bytes = self.source.as_bytes();
        let from = at;
        while at < bytes.len() && !blank(bytes[at]) && bytes[at] != b'/' && bytes[at] != b'>' {
            at += 1;
        }
        let name = self.source[from..at].to_ascii_lowercase();
        loop {
            while at < bytes.len() && (blank(bytes[at]) || bytes[at] == b'/') {
                at += 1;
            }
            if at >= bytes.len() {
                return Ok((at, name));
            }
            if bytes[at] == b'>' {
                return Ok((at + 1, name));
            }
            // An attribute name runs to whitespace, `=`, `/` or `>`.
            let start = at;
            while at < bytes.len() && !blank(bytes[at]) && !matches!(bytes[at], b'=' | b'/' | b'>')
            {
                at += 1;
            }
            if at == start {
                // A stray `=` starts a name in HTML.
                at += 1;
                continue;
            }
            if at - start > MAX_ATTRIBUTE {
                return Err(self.reject("KS_VIEW", "Attribute name is too long", start, at));
            }
            let attribute = self.source[start..at].to_ascii_lowercase();
            while at < bytes.len() && blank(bytes[at]) {
                at += 1;
            }
            if bytes.get(at) != Some(&b'=') {
                continue;
            }
            at += 1;
            while at < bytes.len() && blank(bytes[at]) {
                at += 1;
            }
            match bytes.get(at) {
                Some(&q @ (b'"' | b'\'')) => {
                    at += 1;
                    let value = at;
                    while at < bytes.len() && bytes[at] != q {
                        match bytes[at] {
                            b'\\' if bytes.get(at + 1) == Some(&b'{') => at += 2,
                            b'{' => {
                                let site = self.attribute_site(&name, &attribute, value, at, q)?;
                                at = self.take(at, site)?;
                            }
                            _ => at += self.source[at..].chars().next().map_or(1, char::len_utf8),
                        }
                    }
                    at += 1;
                }
                Some(_) => {
                    // Unquoted: quotes are ordinary characters here.
                    let value = at;
                    while at < bytes.len() && !blank(bytes[at]) && bytes[at] != b'>' {
                        if bytes[at] == b'{'
                            && reference(self.source, at).is_ok_and(|r| r.is_some())
                        {
                            if attribute == "on" && at == value {
                                at = self.take(at, Site::Handler)?;
                                continue;
                            }
                            let end = reference(self.source, at)
                                .ok()
                                .flatten()
                                .map_or(at + 1, |r| r.0);
                            return Err(self.reject(
                                "KS_VIEW",
                                "Quote an attribute value that holds a reference",
                                at,
                                end,
                            ));
                        }
                        at += self.source[at..].chars().next().map_or(1, char::len_utf8);
                    }
                }
                None => {}
            }
        }
    }

    fn attribute_site(
        &self,
        tag: &str,
        attribute: &str,
        value: usize,
        at: usize,
        quote: u8,
    ) -> Result<Site, Rejection> {
        if allowed(attribute) {
            return Ok(Site::Attribute(attribute.to_owned()));
        }
        if matches!(
            (tag, attribute),
            ("a", "href") | ("img", "src") | ("form", "action")
        ) {
            let head = &self.source[value..];
            // A slot that opens the value picks the scheme, so the library
            // checks it. After that, or after a literal prefix that cannot
            // hold a scheme, a slot is only a path part and is encoded.
            if at == value {
                // The literal text after the slot cannot add a scheme: the
                // library checks the slot's value alone.
                let (end, _) = reference(self.source, at)
                    .ok()
                    .flatten()
                    .unwrap_or((at + 1, vec![]));
                let mut i = end;
                while i < self.source.len() && self.source.as_bytes()[i] != quote {
                    let b = self.source.as_bytes()[i];
                    if b == b'{'
                        && let Ok(Some((next, _))) = reference(self.source, i)
                    {
                        i = next;
                        continue;
                    }
                    match b {
                        b'/' | b'?' | b'#' => break,
                        b':' => {
                            return Err(self.reject(
                                "KS_VIEW",
                                "A URL slot cannot be followed by a colon",
                                at,
                                i + 1,
                            ));
                        }
                        _ => i += 1,
                    }
                }
                return Ok(Site::Url(attribute.to_owned()));
            }
            let rooted = head.starts_with('/') && !head[1..].starts_with(['/', '\\']);
            let opened = reference(self.source, value).is_ok_and(|r| r.is_some());
            if rooted || head.starts_with(['#', '?']) || opened {
                return Ok(Site::Path(attribute.to_owned()));
            }
        }
        let end = self.source[at..].find('}').map_or(at + 1, |n| at + n + 1);
        Err(self.reject(
            "KS_VIEW",
            "A reference cannot appear in this attribute",
            at,
            end,
        ))
    }
}

/// Whether `</name` (any case) followed by a tag end starts at `at`.
fn closes(source: &str, at: usize, name: &str) -> bool {
    let tail = source.as_bytes();
    let n = name.len();
    tail.get(at..at + 2 + n).is_some_and(|w| {
        w[0] == b'<' && w[1] == b'/' && w[2..].eq_ignore_ascii_case(name.as_bytes())
    }) && tail
        .get(at + 2 + n)
        .is_none_or(|b| blank(*b) || matches!(b, b'>' | b'/'))
}

/// Length of a comment body after `<!--`, including its end. HTML ends it at
/// `-->` or `--!>`, and `<!-->` and `<!--->` close at once.
fn comment_len(body: &str) -> usize {
    if body.starts_with('>') {
        return 1;
    }
    if body.starts_with("->") {
        return 2;
    }
    let bytes = body.as_bytes();
    let mut at = 0;
    while at + 2 < bytes.len() + 1 {
        if body[at..].starts_with("-->") {
            return at + 3;
        }
        if body[at..].starts_with("--!>") {
            return at + 4;
        }
        at += 1;
        while at < bytes.len() && !body.is_char_boundary(at) {
            at += 1;
        }
    }
    body.len()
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
    if source.len() > MAX_SOURCE {
        return Err(Rejection {
            code: "KS_VIEW",
            message: "The view is too large",
            span: (base, base + source.len().min(1)),
        });
    }
    let mut scan = Scan {
        source,
        base,
        slots,
        handlers,
        found: vec![],
        foreign: vec![],
        select: false,
    };
    scan.run()?;
    Ok(scan.found)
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
            "<a href=\"x{label}\">x</a>",
            "<a href=\"javascript:{label}\">x</a>",
            "<a href=\" {label}\">x</a>",
            "<img src=\"//{label}\">",
            "<img src=\"/\\ {label}\">",
            "<form action='a/{label}'></form>",
            "<link href=\"{label}\">",
            "<base href=\"{label}\">",
            "<area href=\"{label}\">",
            "<iframe src=\"{label}\"></iframe>",
            "<img srcset=\"{label}\">",
            "<button formaction=\"{label}\">x</button>",
            "<p onclick=\"{label}\">x</p>",
            "<p style=\"color: {label}\">x</p>",
            "<input value={label}>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert_eq!(ok("<input name=\"label\" value=\"{label}\">").len(), 1);
    }

    #[test]
    fn a_url_slot_is_a_url_first_and_a_path_part_after_a_literal_root() {
        let sites =
            |source: &str| -> Vec<Site> { ok(source).into_iter().map(|r| r.site).collect() };
        let url = |a: &str| Site::Url(a.into());
        let path = |a: &str| Site::Path(a.into());
        assert_eq!(sites("<a href=\"{label}\">x</a>"), [url("href")]);
        assert_eq!(
            sites("<a href=\"{label}/{count}\">x</a>"),
            [url("href"), path("href")]
        );
        assert_eq!(sites("<a href=\"/b/{label}\">x</a>"), [path("href")]);
        assert_eq!(sites("<a href='#{label}'>x</a>"), [path("href")]);
        assert_eq!(sites("<a href=\"?q={label}\">x</a>"), [path("href")]);
        assert_eq!(sites("<img src=\"{label}\">"), [url("src")]);
        assert_eq!(
            sites("<form action=\"/go/{label}\"></form>"),
            [path("action")]
        );
    }

    #[test]
    fn review_findings_are_refused() {
        for source in [
            // A slot right after `<` opens or ends a tag.
            "<p>Price <{label}</p>",
            "<p></{label}>",
            // A nested svg cannot end the outer one early.
            "<svg><svg></svg><script>//<![CDATA[</script>]]>alert(\"{label}\")</script>",
            "<svg><svg></svg><p>{label}</p>",
            "<math><svg></svg><p>{label}</p>",
            "<svg><![CDATA[x]]></svg>",
            // A scheme cannot be built across the slot.
            "<a href=\"{label}:{count}\">x</a>",
            "<a href=\"{label}x:y\">x</a>",
            "<a href=\"{label}{count}:y\">x</a>",
            // Code sinks behind data-*.
            "<p data-hx-get=\"{label}\">x</p>",
            "<p data-bind=\"{label}\">x</p>",
            "<p data-ng-click=\"{label}\">x</p>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert_eq!(ok("<a href=\"{label}/x:y\">x</a>").len(), 1);
        assert_eq!(ok("<a href=\"{label}?q=a:b\">x</a>").len(), 1);
        assert_eq!(ok("<svg></svg><svg></svg><p>{label}</p>").len(), 1);
        assert_eq!(ok("<svg><svg></svg></svg><p>{label}</p>").len(), 1);
        assert_eq!(
            ok("<p data-id=\"{label}\" data-k=\"{count}\">x</p>").len(),
            2
        );
    }

    #[test]
    fn a_script_or_style_body_refuses_a_declared_name_and_keeps_other_braces() {
        for source in [
            "<script>var t = {label}</script>",
            "<style>p::after { content: \"{count}\" }</style>",
            "<script>go({book.title})</script>",
            "<script>x = {increment}</script>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert!(ok("<script>if (a) {return} else {nope}</script>").is_empty());
        assert!(ok("<script>var a = \\{label}</script>").is_empty());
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
    #[test]
    fn foreign_content_and_script_escapes_refuse_slots() {
        for source in [
            "<svg><title><a href=\"{label}\">x</a></title></svg>",
            "<svg><textarea><script>{label}</script></textarea></svg>",
            "<math><p>{label}</p></math>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert_eq!(
            code("<script><!--<script></script>{label}</script>"),
            "KS_VIEW"
        );
        // Leaving the foreign element restores ordinary slots.
        assert_eq!(ok("<svg></svg><p>{label}</p>").len(), 1);
        assert_eq!(ok("<SVG></SVG><p>{label}</p>").len(), 1);
    }

    #[test]
    fn a_long_path_is_refused_without_recursing() {
        let long = format!("<p>{{book{}}}</p>", ".a".repeat(MAX_PATH + 1));
        assert_eq!(code(&long), "KS_VIEW");
        let fine = format!("<p>{{book{}}}</p>", ".a".repeat(MAX_PATH - 1));
        assert_eq!(ok(&fine).len(), 1);
    }
}

#[cfg(test)]
mod review {
    use super::*;

    const SLOTS: &[&str] = &["x"];

    fn code(source: &str) -> Option<&'static str> {
        check(source, 0, SLOTS, &["go"]).err().map(|r| r.code)
    }

    #[test]
    fn a_reference_cannot_complete_a_textarea_or_title_end_tag() {
        for name in ["textarea", "title", "TextArea", "TITLE"] {
            let lower = name.to_ascii_lowercase();
            // Every cut of `</name`: an empty or blank value completes it.
            for cut in 1..=lower.len() + 2 {
                let tail = &format!("</{name}")[..cut];
                let rest = &format!("</{lower}")[cut..];
                let source = format!("<{lower}>{tail}{{x}}{rest}><a href=\"{{x}}\">");
                assert_eq!(code(&source), Some("KS_VIEW"), "{source}");
            }
        }
        for source in [
            "<textarea></textarea{x}><a href=\"{x}\">y</a></textarea>",
            "<title></Title{x}>",
            "<textarea></textarea{x} >",
            "<textarea></textarea{x}/>",
        ] {
            assert_eq!(code(source), Some("KS_VIEW"), "{source}");
        }
        // Whitespace or `/` already ends the name, so the element is closed
        // for the checker and the browser alike.
        for source in [
            "<textarea></textarea {x}>",
            "<textarea></textarea\t{x}></textarea>",
            "<textarea></textarea/{x}>",
            "<textarea>a < {x} </b>{x} </ {x}</textarea><p>{x}</p>",
            "<title>{x} - {x}</title>",
        ] {
            assert_eq!(code(source), None, "{source}");
        }
    }

    #[test]
    fn every_raw_text_element_and_end_tag_reads_as_a_browser_does() {
        for name in ["xmp", "iframe", "noembed", "noframes", "noscript", "XMP"] {
            // The `</name>` in the attribute value closes the element.
            let source = format!("<{name}><p title=\"</{name}><a href={{x}}>\">");
            assert_eq!(code(&source), Some("KS_VIEW"), "{source}");
            let source = format!("<{name}><p title=\"{{x}}\"></{name}>");
            assert_eq!(code(&source), Some("KS_VIEW"), "{source}");
            let source = format!("<{name}><p>words</p></{name}><p>{{x}}</p>");
            assert_eq!(code(&source), None, "{source}");
        }
        for source in [
            "<noscript><img src=\"</noscript><i title='\" x{x}'>",
            "<noscript><style></noscript><p title=\"{x}\">",
            "<noscript><!--</noscript><p title=\"{x}\">",
            "<noscript><select></noscript><title></select><a href=\"{x}\">",
            "<select><template></select></template><title></select><a href=\"{x}\">",
            "<plaintext><p>{x}</p>",
            "<p>a</p a=\"><i title='\"><a href={x}>'>z</i>",
            "<p></p title='>'>",
            "<textarea></textarea a=\">\">{x}",
            "<select><title></select><a href=\"{x}\">q</a></title>",
            "<select><style><a></style></select>",
        ] {
            assert_eq!(code(source), Some("KS_VIEW"), "{source}");
        }
        assert_eq!(
            code("<select><option>a</option></select><title>a < {x}</title>"),
            None
        );
        assert_eq!(
            code("<noscript><img src=\"/pixel.gif\" alt=\"a > b\"> 1 < 2</noscript>{x}"),
            None
        );
    }

    #[test]
    fn foreign_elements_read_as_text_hold_no_markup() {
        for source in [
            "<svg><title><script>/*</title></svg>*/{x}</script>",
            "<svg><style><foreignObject><script></style></svg>{x}</script>",
            "<math><textarea><a></textarea></math>",
            "<svg><script><g></script></svg>",
        ] {
            assert_eq!(code(source), Some("KS_VIEW"), "{source}");
        }
        assert_eq!(
            code("<svg><title>Close</title><style>a{fill:red}</style></svg><p>{x}</p>"),
            None
        );
    }

    #[test]
    fn whitespace_quotes_and_slashes_cannot_hide_an_attribute() {
        for source in [
            "<a xlink:href=\"{x}\">",
            "<video poster=\"{x}\">",
            "<iframe srcdoc=\"{x}\">",
            "<meta content=\"0;url={x}\">",
            "<a ping=\"{x}\">",
            "<script src=\"{x}\"></script>",
            "<a data=\"{x}\">",
        ] {
            assert_eq!(code(source), Some("KS_VIEW"), "{source}");
        }
        assert_eq!(
            code("<a title = \"{x}\" data-k='{x}' aria-label=\"{x}\">"),
            None
        );
        // Spelling around a URL attribute never hides it: each is a Url slot.
        for source in [
            "<a href = \"{x}\">",
            "<a href=\n\"{x}\">",
            "<a href\t=\t'{x}'>",
            "<a title=a\"b href='{x}'>",
            "<a/href=\"{x}\">",
            "<A HREF=\"{x}\">",
        ] {
            let found = check(source, 0, SLOTS, &["go"]).unwrap();
            assert_eq!(found[0].site, Site::Url("href".into()), "{source}");
        }
    }

    #[test]
    fn raw_text_and_comment_forms_match_the_browser() {
        // `<script/>` still opens a script, so its body is not scanned.
        assert_eq!(code("<script/>var a={y};</script>"), None);
        assert_eq!(code("<script/>var a={x};</script>"), Some("KS_VIEW"));
        assert_eq!(code("<SCRIPT>{y}</SCRIPT >{x}"), None);
        // `--!>` ends a comment, so the href after it is real.
        for source in ["<!-- c --!><a href=\"{x}\">", "<!--> <a href=\"{x}\">"] {
            let found = check(source, 0, SLOTS, &["go"]).unwrap();
            assert_eq!(found.len(), 1, "{source}");
        }
        assert_eq!(code("<!-- c --!><a href=\"x{x}\">"), Some("KS_VIEW"));
        assert_eq!(code("<!--> <a href=\"x{x}\">"), Some("KS_VIEW"));
        // Textarea and title hold slots but not markup.
        assert_eq!(code("<title>{x}</title>"), None);
        assert_eq!(code("<textarea><a href=\"{x}\"></textarea>"), None);
    }

    #[test]
    fn hostile_inputs_stay_linear_and_bounded() {
        let many = "<style></style>".repeat(40_000);
        let start = std::time::Instant::now();
        assert!(check(&many, 0, SLOTS, &[]).is_ok());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        let name = "a".repeat(200);
        assert_eq!(code(&format!("<a {name}=\"{{x}}\">")), Some("KS_VIEW"));
        let big = "x".repeat(MAX_SOURCE + 1);
        assert_eq!(code(&big), Some("KS_VIEW"));
    }
}

#[cfg(test)]
mod limits {
    use super::*;

    #[test]
    fn the_number_of_references_is_bounded() {
        let many = "{x}".repeat(MAX_REFERENCES + 1);
        assert_eq!(check(&many, 0, &["x"], &[]).unwrap_err().code, "KS_VIEW");
        assert!(check(&"{x}".repeat(MAX_REFERENCES), 0, &["x"], &[]).is_ok());
    }
}
