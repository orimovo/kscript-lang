//! The checker for a `view` fence whose library exports `sealed type Html`
//! with `[string]`. Unlike [`crate::views::check`] the markup becomes code: the
//! compiler concatenates the literal text with escaped values, so anything that
//! could move the browser into another state is refused here.
//!
//! It splits a fence into literal text, slots and directives, and checks:
//!
//! | Rule | Why |
//! | --- | --- |
//! | A slot sits in text, `title`/`textarea`, a quoted allowlisted attribute, a URL attribute, or is a whole unquoted boolean or allowlisted attribute | The compiler knows how to escape there |
//! | No slot after `<`, `</`, `<!` or a part of `</textarea` | A value or a branch could finish a tag |
//! | Directives only in element text | Each branch is checked once |
//! | A block ends with the `svg`/`math` depth it started with | The same |
//! | Every tag, comment, raw text element and block is closed | The result is safe to put in another view |
//! | No braces in tag names, attribute names, end tags or declarations | A slot there is never filled |

use crate::syntax::{self, Arg, E, Expr, Markup, S, Stmt, closing_brace};
use crate::views::{
    FOREIGN, LABEL, MAX_ATTRIBUTE, MAX_REFERENCES, MAX_SOURCE, Rejection, allowed, blank, closes,
    comment_len, foreign_refused, name_start, plain_label, splits_end,
};

const MAX_EXPRESSION: usize = 1024;
const MAX_NESTING: usize = 32;
const MAX_FOREIGN: usize = 16;

/// Byte offsets into the fence, `from..to`.
pub(crate) type Range = (usize, usize);

pub(crate) enum Context {
    Text,
    /// `title` and `textarea`.
    Rcdata,
    Attribute,
    /// The first slot of a URL, with the attribute and the literal character
    /// after the slot (or nothing).
    Url(String, String),
    Path,
}

/// One part of a checked fence. A `code` range holds the source between the
/// braces (after the keyword), `at` covers the braces.
pub(crate) enum Piece {
    Static(String),
    Slot(Range, Context),
    /// `disabled={done}`: the whole attribute.
    Bool(String, Range),
    /// `title={note}`: omitted when the value is null.
    Nullable(String, Range),
    Block(Directive, Range, Range),
    Else,
    End,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Directive {
    If,
    ElseIf,
    For,
    Let,
    Match,
    Case,
    Layout,
}

#[derive(PartialEq)]
enum Kind {
    If,
    For,
    Match,
}

struct Block {
    kind: Kind,
    foreign: Vec<String>,
    otherwise: bool,
    cases: usize,
    at: Range,
}

/// Attributes that are true by being present.
fn boolean(attribute: &str) -> bool {
    [
        "allowfullscreen",
        "async",
        "autofocus",
        "autoplay",
        "checked",
        "controls",
        "default",
        "defer",
        "disabled",
        "formnovalidate",
        "hidden",
        "inert",
        "ismap",
        "itemscope",
        "loop",
        "multiple",
        "muted",
        "nomodule",
        "novalidate",
        "open",
        "playsinline",
        "readonly",
        "required",
        "reversed",
        "selected",
    ]
    .contains(&attribute)
}

/// The text ends part way into markup that a following value or branch could
/// finish.
fn partial(text: &str) -> bool {
    ["<", "</", "<!", "<!-", "<?"]
        .iter()
        .any(|end| text.ends_with(end))
}

fn word(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    &text[..end]
}

/// The word a directive opens with, when the brace holds one.
fn keyword(code: &str) -> Option<&str> {
    let word = word(code);
    ["if", "else", "end", "for", "match", "case", "let", "layout"]
        .contains(&word)
        .then_some(word)
}

/// Whether `{` followed by a name, which opens a slot or directive, is at `at`.
pub(crate) fn opens(source: &str, at: usize) -> bool {
    source.as_bytes().get(at) == Some(&b'{')
        && source[at + 1..].chars().next().is_some_and(name_start)
}

fn holds_brace(text: &str) -> bool {
    text.match_indices('{').any(|(i, _)| opens(text, i))
}

struct Scan<'a> {
    source: &'a str,
    base: usize,
    /// Parameters and every `let` and `for` name, which a script or style body
    /// must not seem to fill.
    names: Vec<String>,
    pieces: Vec<Piece>,
    /// Start of the literal text not yet pushed.
    from: usize,
    count: usize,
    foreign: Vec<String>,
    blocks: Vec<Block>,
}

impl Scan<'_> {
    fn reject(&self, message: &'static str, from: usize, to: usize) -> Rejection {
        Rejection {
            code: "KS_VIEW",
            message,
            span: (self.base + from, self.base + to.max(from)),
        }
    }

    /// The offset of the `}` closing the brace at `at`.
    fn close(&self, at: usize) -> Result<usize, Rejection> {
        // The limit also bounds the work an unclosed brace can cost.
        let mut limit = self.source.len().min(at + MAX_EXPRESSION + 2);
        while !self.source.is_char_boundary(limit) {
            limit -= 1;
        }
        closing_brace(&self.source[..limit], at + 1).ok_or_else(|| {
            self.reject(
                "Expected } to close this expression within 1 KiB",
                at,
                at + 1,
            )
        })
    }

    /// Literal text up to `to`, with `\{` read as `{`.
    fn flush(&mut self, to: usize) {
        if to > self.from {
            let text = self.source[self.from..to].replace("\\{", "{");
            self.pieces.push(Piece::Static(text));
            self.from = to;
        }
    }

    fn push(&mut self, piece: Piece, at: usize, end: usize) -> Result<(), Rejection> {
        self.count += 1;
        if self.count > MAX_REFERENCES {
            return Err(self.reject("The view has too many references", at, end));
        }
        self.pieces.push(piece);
        self.from = end;
        Ok(())
    }

    fn slot(&mut self, at: usize, context: Context) -> Result<usize, Rejection> {
        let close = self.close(at)?;
        let end = close + 1;
        if keyword(&self.source[at + 1..close]).is_some() {
            return Err(self.reject("A directive belongs in element text", at, end));
        }
        if partial(&self.source[..at]) {
            return Err(self.reject("A slot cannot follow <", at, end));
        }
        if !self.foreign.is_empty() {
            return Err(self.reject("A slot cannot appear inside svg or math", at, end));
        }
        self.flush(at);
        self.push(Piece::Slot((at + 1, close), context), at, end)?;
        Ok(end)
    }

    /// A directive or slot in element text.
    fn unit(&mut self, at: usize) -> Result<usize, Rejection> {
        let close = self.close(at)?;
        let end = close + 1;
        let source = self.source;
        let inner = &source[at + 1..close];
        let Some(found) = keyword(inner) else {
            return self.slot(at, Context::Text);
        };
        if partial(&source[..at]) {
            return Err(self.reject("A directive cannot follow <", at, end));
        }
        let rest = inner[found.len()..].trim();
        let span = (at, end);
        let after = (at + 1 + found.len(), close);
        self.flush(at);
        let piece = match found {
            "if" => {
                self.open(Kind::If, span)?;
                Piece::Block(Directive::If, after, span)
            }
            "for" => {
                self.open(Kind::For, span)?;
                let (first, tail) = (word(rest), rest[word(rest).len()..].trim_start());
                self.names.push(first.to_owned());
                if let Some(tail) = tail.strip_prefix(',') {
                    self.names.push(word(tail.trim_start()).to_owned());
                }
                Piece::Block(Directive::For, (at + 1, close), span)
            }
            "match" => {
                self.open(Kind::Match, span)?;
                Piece::Block(Directive::Match, after, span)
            }
            "case" => {
                let Some(index) = self.innermost(Kind::Match) else {
                    return Err(self.reject("case belongs in match", at, end));
                };
                self.balanced(index, span)?;
                if self.blocks[index].otherwise {
                    return Err(self.reject("case cannot follow else", at, end));
                }
                self.blocks[index].cases += 1;
                if self.blocks[index].cases == 1 {
                    // Only blank text sits between `match` and its first case.
                    let start = self.blocks[index].at.1;
                    if !source[start..at].trim().is_empty() {
                        return Err(self.reject("Expected case after match", start, at));
                    }
                    if matches!(self.pieces.last(), Some(Piece::Static(_))) {
                        self.pieces.pop();
                    }
                }
                Piece::Block(Directive::Case, after, span)
            }
            "let" => {
                self.names.push(word(rest).to_owned());
                Piece::Block(Directive::Let, (at + 1, close), span)
            }
            "else" => {
                let chained = word(rest) == "if";
                let Some(index) = self.blocks.len().checked_sub(1).filter(|&i| {
                    let block = &self.blocks[i];
                    !block.otherwise
                        && match block.kind {
                            Kind::If => rest.is_empty() || chained,
                            Kind::Match => rest.is_empty() && block.cases > 0,
                            Kind::For => false,
                        }
                }) else {
                    return Err(self.reject("else does not belong here", at, end));
                };
                self.balanced(index, span)?;
                if chained {
                    let from = at + 1 + inner.find("if").unwrap_or(0) + 2;
                    Piece::Block(Directive::ElseIf, (from, close), span)
                } else {
                    self.blocks[index].otherwise = true;
                    Piece::Else
                }
            }
            "end" => {
                if !rest.is_empty() {
                    return Err(self.reject("end takes nothing", at, end));
                }
                let Some(index) = self.blocks.len().checked_sub(1) else {
                    return Err(self.reject("end closes no block", at, end));
                };
                if self.blocks[index].kind == Kind::Match && self.blocks[index].cases == 0 {
                    return Err(self.reject("match needs a case", at, end));
                }
                self.balanced(index, span)?;
                self.blocks.pop();
                Piece::End
            }
            _ => {
                if self.count != 0 || !source[..at].trim().is_empty() {
                    return Err(self.reject("layout opens the view", at, end));
                }
                Piece::Block(Directive::Layout, after, span)
            }
        };
        self.push(piece, at, end)?;
        Ok(end)
    }

    fn open(&mut self, kind: Kind, at: Range) -> Result<(), Rejection> {
        if self.blocks.len() >= MAX_NESTING {
            return Err(self.reject("Blocks nest too deeply", at.0, at.1));
        }
        self.blocks.push(Block {
            kind,
            foreign: self.foreign.clone(),
            otherwise: false,
            cases: 0,
            at,
        });
        Ok(())
    }

    fn innermost(&self, kind: Kind) -> Option<usize> {
        let index = self.blocks.len().checked_sub(1)?;
        (self.blocks[index].kind == kind).then_some(index)
    }

    fn balanced(&self, block: usize, at: Range) -> Result<(), Rejection> {
        if self.blocks[block].foreign == self.foreign {
            Ok(())
        } else {
            Err(self.reject("A block opens and closes svg and math equally", at.0, at.1))
        }
    }

    /// The offset after the `>` of a declaration, bogus comment or end tag,
    /// none of which fills a slot.
    fn skip(&self, at: usize) -> Result<usize, Rejection> {
        let rest = &self.source[at..];
        let Some(n) = rest.find('>') else {
            return Err(self.reject("This markup is not closed", at, at + 2));
        };
        if holds_brace(&rest[..n]) {
            return Err(self.reject("A slot cannot appear here", at, at + n + 1));
        }
        Ok(at + n + 1)
    }

    fn markup(&mut self, at: usize) -> Result<usize, Rejection> {
        let source = self.source;
        let rest = &source[at..];
        if let Some(body) = rest.strip_prefix("<!--") {
            let len = comment_len(body);
            let closed = body.starts_with('>')
                || body.starts_with("->")
                || body[..len].ends_with("-->")
                || body[..len].ends_with("--!>");
            if !closed {
                return Err(self.reject("A comment is not closed", at, at + 4));
            }
            return Ok(at + 4 + len);
        }
        if rest.starts_with("<![CDATA[") {
            return Err(self.reject("A view holds no CDATA section", at, at + 9));
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            return self.skip(at);
        }
        if let Some(tail) = rest.strip_prefix("</") {
            let next = self.skip(at)?;
            if tail.starts_with(|c: char| c.is_ascii_alphabetic()) {
                // A quoted `>` would not end the tag in a browser.
                if source[at + 2..next - 1].contains(['"', '\'', '<']) {
                    return Err(self.reject("An end tag holds only its name", at, next));
                }
                for name in ["svg", "math"] {
                    if closes(source, at, name)
                        && self.foreign.last().is_some_and(|open| open == name)
                    {
                        self.foreign.pop();
                    }
                }
            }
            return Ok(next);
        }
        if !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Ok(at + 1);
        }
        let (next, name) = self.tag(at)?;
        if !self.foreign.is_empty() {
            if matches!(name.as_str(), "title" | "desc") {
                return plain_label(source, next, &name)
                    .ok_or_else(|| self.reject(LABEL, at, next));
            }
            if foreign_refused(&name) {
                return Err(self.reject(FOREIGN, at, next));
            }
        }
        match name.as_str() {
            "svg" | "math" => {
                if self.foreign.len() >= MAX_FOREIGN {
                    return Err(self.reject("svg and math nest too deeply", at, next));
                }
                self.foreign.push(name);
                Ok(next)
            }
            "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript"
            | "plaintext" => self.raw(next, &name),
            "textarea" | "title" => self.rcdata(next, &name),
            _ => Ok(next),
        }
    }

    /// A body copied as written, up to `</name`.
    fn raw(&self, from: usize, name: &str) -> Result<usize, Rejection> {
        let source = self.source;
        for (at, c) in source[from..].char_indices().map(|(i, c)| (from + i, c)) {
            if c == '<' && closes(source, at, name) {
                if name == "script" && source[from..at].contains("<!--") {
                    return Err(self.reject("A script holds no <!-- comment opener", from, at));
                }
                return Ok(at);
            }
            if c == '{' && !source[..at].ends_with('\\') {
                let found = word(&source[at + 1..]);
                let after = &source[at + 1 + found.len()..];
                if matches!(found, "end" | "else") && after.starts_with('}')
                    || self.names.iter().any(|n| n == found) && after.starts_with(['}', '.'])
                {
                    return Err(self.reject(
                        "A raw text body takes no slots or directives",
                        at,
                        at + found.len() + 2,
                    ));
                }
            }
        }
        Err(self.reject("A raw text element is not closed", from, from))
    }

    /// Text that holds slots but no markup, up to `</name`.
    fn rcdata(&mut self, mut at: usize, name: &str) -> Result<usize, Rejection> {
        let source = self.source;
        while at < source.len() {
            match source.as_bytes()[at] {
                b'\\' if source.as_bytes().get(at + 1) == Some(&b'{') => at += 2,
                b'{' if opens(source, at) => {
                    if splits_end(source, at, name) {
                        return Err(self.reject("A slot cannot finish an end tag", at, at + 1));
                    }
                    at = self.slot(at, Context::Rcdata)?;
                }
                b'<' if closes(source, at, name) => return Ok(at),
                _ => at += source[at..].chars().next().map_or(1, char::len_utf8),
            }
        }
        Err(self.reject("A title or textarea is not closed", at, at))
    }

    /// A start tag at `at`, which holds `<`. Returns the index after `>` and
    /// the lower-case tag name.
    fn tag(&mut self, start: usize) -> Result<(usize, String), Rejection> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut at = start + 1;
        while at < bytes.len() && !blank(bytes[at]) && !matches!(bytes[at], b'/' | b'>') {
            at += 1;
        }
        if holds_brace(&source[start..at]) {
            return Err(self.reject("A slot cannot name a tag", start, at));
        }
        let name = source[start + 1..at].to_ascii_lowercase();
        loop {
            while at < bytes.len() && (blank(bytes[at]) || bytes[at] == b'/') {
                at += 1;
            }
            if at >= bytes.len() {
                return Err(self.reject("A tag is not closed", start, start + 1));
            }
            if bytes[at] == b'>' {
                return Ok((at + 1, name));
            }
            let from = at;
            // A stray `=` starts a name in HTML.
            at += 1;
            while at < bytes.len() && !blank(bytes[at]) && !matches!(bytes[at], b'=' | b'/' | b'>')
            {
                at += 1;
            }
            if holds_brace(&source[from..at]) {
                return Err(self.reject("A slot cannot name an attribute", from, at));
            }
            if at - from > MAX_ATTRIBUTE {
                return Err(self.reject("Attribute name is too long", from, at));
            }
            let attribute = source[from..at].to_ascii_lowercase();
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
                Some(&quote @ (b'"' | b'\'')) => {
                    at += 1;
                    let value = at;
                    while at < bytes.len() && bytes[at] != quote {
                        if bytes[at] == b'\\' && bytes.get(at + 1) == Some(&b'{') {
                            at += 2;
                        } else if opens(source, at) {
                            let context = self.quoted(&name, &attribute, value, at, quote)?;
                            at = self.slot(at, context)?;
                        } else {
                            at += source[at..].chars().next().map_or(1, char::len_utf8);
                        }
                    }
                    if at >= bytes.len() {
                        return Err(self.reject("A tag is not closed", start, start + 1));
                    }
                    at += 1;
                }
                Some(_) if opens(source, at) => at = self.bare(&attribute, from, at)?,
                Some(_) => {
                    while at < bytes.len() && !blank(bytes[at]) && bytes[at] != b'>' {
                        if opens(source, at) {
                            return Err(self.reject(
                                "A slot is the whole of an unquoted value",
                                at,
                                at + 1,
                            ));
                        }
                        at += source[at..].chars().next().map_or(1, char::len_utf8);
                    }
                }
                None => {}
            }
        }
    }

    /// `attribute={value}`, which starts at `name` and whose brace is at `at`.
    fn bare(&mut self, attribute: &str, name: usize, at: usize) -> Result<usize, Rejection> {
        let close = self.close(at)?;
        let end = close + 1;
        let tail = &self.source[end..];
        let ends =
            tail.starts_with("/>") || tail.bytes().next().is_some_and(|b| blank(b) || b == b'>');
        let flag = boolean(attribute);
        if !ends || !(flag || allowed(attribute)) || keyword(&self.source[at + 1..close]).is_some()
        {
            return Err(self.reject("Quote an attribute value that holds a slot", at, end));
        }
        if !self.foreign.is_empty() {
            return Err(self.reject("A slot cannot appear inside svg or math", at, end));
        }
        self.flush(name);
        let code = (at + 1, close);
        let attribute = attribute.to_owned();
        let piece = if flag {
            Piece::Bool(attribute, code)
        } else {
            Piece::Nullable(attribute, code)
        };
        self.push(piece, at, end)?;
        Ok(end)
    }

    /// The context of a slot at `at` in the quoted value starting at `value`.
    fn quoted(
        &self,
        tag: &str,
        attribute: &str,
        value: usize,
        at: usize,
        quote: u8,
    ) -> Result<Context, Rejection> {
        if allowed(attribute) {
            return Ok(Context::Attribute);
        }
        let source = self.source;
        let refused = || {
            self.reject(
                "A slot cannot appear in this attribute",
                at,
                self.close(at).map_or(at + 1, |c| c + 1),
            )
        };
        if !matches!(
            (tag, attribute),
            ("a", "href") | ("img", "src") | ("form", "action")
        ) {
            return Err(refused());
        }
        if at != value {
            // Browsers decode references and drop tabs and newlines before
            // they read a URL, so the literal prefix holds neither.
            let head = &source[value..source[value..at].find('{').map_or(at, |n| value + n)];
            let rooted = head.starts_with('/') && !head[1..].starts_with(['/', '\\'])
                || head.starts_with(['#', '?']);
            let clean = !head.contains(|c: char| c == '&' || c.is_control());
            return if clean && (rooted || opens(source, value)) {
                Ok(Context::Path)
            } else {
                Err(refused())
            };
        }
        let after = self.close(at)? + 1;
        let next = match source[after..].chars().next() {
            Some(c) if c as u32 == u32::from(quote) || opens(source, after) => String::new(),
            Some('\\') if source[after + 1..].starts_with('{') => "{".to_owned(),
            Some(c) => c.to_string(),
            None => String::new(),
        };
        // The literal text after the slot cannot add a scheme or an authority:
        // the library checks the slot's value alone.
        let mut i = after;
        while i < source.len() && source.as_bytes()[i] != quote {
            if opens(source, i) {
                i = self.close(i)? + 1;
                continue;
            }
            let c = source[i..].chars().next().unwrap_or(' ');
            match c {
                '/' | '?' | '#' => break,
                _ if c == ':' || c == '&' || c.is_control() => {
                    return Err(self.reject(
                        "A URL slot cannot be followed by this character",
                        at,
                        i + 1,
                    ));
                }
                _ => i += c.len_utf8(),
            }
        }
        Ok(Context::Url(attribute.to_owned(), next))
    }

    fn run(&mut self) -> Result<(), Rejection> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'\\' && bytes.get(at + 1) == Some(&b'{') {
                at += 2;
            } else if opens(source, at) {
                at = self.unit(at)?;
            } else if bytes[at] == b'<' {
                at = self.markup(at)?;
            } else {
                at += source[at..].chars().next().map_or(1, char::len_utf8);
            }
        }
        self.flush(source.len());
        if let Some(block) = self.blocks.last() {
            return Err(self.reject("This block has no end", block.at.0, block.at.1));
        }
        if !self.foreign.is_empty() {
            return Err(self.reject("svg or math is not closed", source.len(), source.len()));
        }
        let text = source.trim_end_matches(|c: char| c.is_ascii_whitespace());
        if partial(text) {
            return Err(self.reject("The view ends inside markup", text.len(), text.len()));
        }
        Ok(())
    }
}

/// Split and check `source`, which starts at byte `base` of its file. The
/// outer literal text is trimmed.
pub(crate) fn check(source: &str, base: usize, params: &[&str]) -> Result<Vec<Piece>, Rejection> {
    let mut scan = Scan {
        source,
        base,
        names: params.iter().map(|p| (*p).to_owned()).collect(),
        pieces: vec![],
        from: 0,
        count: 0,
        foreign: vec![],
        blocks: vec![],
    };
    if source.len() > MAX_SOURCE {
        return Err(scan.reject("The view is too large", 0, 1));
    }
    scan.run()?;
    let space = |c: char| c.is_ascii_whitespace();
    let mut pieces = scan.pieces;
    if let Some(Piece::Static(text)) = pieces.first_mut() {
        *text = text.trim_start_matches(space).to_owned();
    }
    // Text before `layout` is blank, so the content starts after it.
    let layout = pieces
        .iter()
        .position(|p| matches!(p, Piece::Block(Directive::Layout, ..)));
    if let Some(Piece::Static(text)) = layout.and_then(|i| pieces.get_mut(i + 1)) {
        *text = text.trim_start_matches(space).to_owned();
    }
    if let Some(Piece::Static(text)) = pieces.last_mut() {
        *text = text.trim_end_matches(space).to_owned();
    }
    Ok(pieces)
}

/// A view's `{layout …}` call: the module alias, when qualified, and the name.
pub(crate) struct Layout {
    pub alias: Option<String>,
    pub name: String,
    pub span: Range,
}

/// The accumulator. No source name holds `#`, so no slot can reach it.
const OUT: &str = "#out";

struct Lower<'a> {
    /// The fence at its file offset, so parsed spans are the file's.
    source: String,
    base: usize,
    alias: &'a str,
    pieces: std::vec::IntoIter<Piece>,
    temporaries: usize,
    layout: Option<(Expr, Layout)>,
}

/// The piece that closes a branch.
enum Stop {
    ElseIf(Range),
    Case(Range),
    Else,
    End,
}

fn node(kind: E, at: Range) -> Expr {
    Expr {
        kind,
        start: at.0,
        end: at.1,
    }
}

fn statement(kind: S, at: Range) -> Stmt {
    Stmt {
        kind,
        start: at.0,
        end: at.1,
    }
}

fn bind(mode: &str, name: String, value: Expr, at: Range) -> Stmt {
    statement(
        S::Bind {
            mode: mode.into(),
            name,
            ty: None,
            value,
        },
        at,
    )
}

/// A scope of its own for temporaries.
fn scoped(body: Vec<Stmt>, at: Range) -> Stmt {
    statement(S::If(vec![(node(E::Bool(true), at), body)], vec![]), at)
}

/// Append the pending parts in one step.
fn append(body: &mut Vec<Stmt>, parts: &mut Vec<Expr>, at: Range) {
    if parts.is_empty() {
        return;
    }
    let value = if parts.len() == 1 {
        parts.remove(0)
    } else {
        node(E::Interpolate(std::mem::take(parts)), at)
    };
    body.push(statement(
        S::Assign {
            name: OUT.into(),
            op: "+=".into(),
            value,
        },
        at,
    ));
}

impl Lower<'_> {
    fn file(&self, at: Range) -> Range {
        (self.base + at.0, self.base + at.1)
    }

    fn invalid(&self, at: Range) -> Rejection {
        Rejection {
            code: "KS_VIEW",
            message: "Expected a KScript expression or directive",
            span: at,
        }
    }

    fn parse<T>(
        &self,
        code: Range,
        with: impl Fn(&str, usize) -> Result<T, serde_json::Value>,
    ) -> Result<T, Rejection> {
        let code = self.file(code);
        with(&self.source[..code.1], code.0).map_err(|_| self.invalid(code))
    }

    fn expr(&self, code: Range) -> Result<Expr, Rejection> {
        self.parse(code, syntax::fragment)
    }

    fn markup(&self, kind: Markup, value: Expr) -> Expr {
        let at = (value.start, value.end);
        node(E::Markup(kind, self.alias.into(), Box::new(value)), at)
    }

    /// Statements up to the piece that closes this branch.
    fn branch(&mut self, at: Range) -> Result<(Vec<Stmt>, Stop), Rejection> {
        let (mut body, mut parts) = (vec![], vec![]);
        loop {
            // The checker closed every block, so only the fence itself ends
            // without a closing piece.
            let Some(piece) = self.pieces.next() else {
                append(&mut body, &mut parts, at);
                return Ok((body, Stop::End));
            };
            match piece {
                Piece::Static(text) => {
                    if !text.is_empty() {
                        parts.push(node(E::Str(text), at));
                    }
                }
                Piece::Slot(code, context) => {
                    let value = self.expr(code)?;
                    let kind = match context {
                        Context::Text => Markup::Text,
                        Context::Rcdata | Context::Attribute => Markup::Attribute,
                        Context::Url(attribute, next) => Markup::Url(attribute, next),
                        Context::Path => Markup::Path,
                    };
                    parts.push(self.markup(kind, value));
                }
                Piece::Bool(name, code) => {
                    let value = self.expr(code)?;
                    let at = (value.start, value.end);
                    parts.push(node(
                        E::Ternary(
                            Box::new(value),
                            Box::new(node(E::Str(name), at)),
                            Box::new(node(E::Str(String::new()), at)),
                        ),
                        at,
                    ));
                }
                Piece::Nullable(name, code) => {
                    append(&mut body, &mut parts, at);
                    let value = self.expr(code)?;
                    let at = (value.start, value.end);
                    self.temporaries += 1;
                    let temporary = format!("#v{}", self.temporaries);
                    let local = node(E::Name(temporary.clone()), at);
                    let mut filled = vec![
                        node(E::Str(format!("{name}=\"")), at),
                        self.markup(Markup::Attribute, local.clone()),
                        node(E::Str("\"".into()), at),
                    ];
                    let mut inner = vec![];
                    append(&mut inner, &mut filled, at);
                    let present = node(
                        E::Binary(Box::new(local), "!=".into(), Box::new(node(E::Null, at))),
                        at,
                    );
                    body.push(scoped(
                        vec![
                            bind("let", temporary, value, at),
                            statement(S::If(vec![(present, inner)], vec![]), at),
                        ],
                        at,
                    ));
                }
                Piece::Block(directive, code, span) => {
                    let span = self.file(span);
                    match directive {
                        Directive::ElseIf => {
                            append(&mut body, &mut parts, at);
                            return Ok((body, Stop::ElseIf(code)));
                        }
                        Directive::Case => {
                            append(&mut body, &mut parts, at);
                            return Ok((body, Stop::Case(code)));
                        }
                        Directive::Layout => {
                            let mut call = self.expr(code)?;
                            let E::Call(callee, _) = &call.kind else {
                                return Err(self.invalid(span));
                            };
                            let (alias, name) = match &callee.kind {
                                E::Name(name) => (None, name.clone()),
                                E::Property(base, name, false, _) => {
                                    let E::Name(alias) = &base.kind else {
                                        return Err(self.invalid(span));
                                    };
                                    (Some(alias.clone()), name.clone())
                                }
                                _ => return Err(self.invalid(span)),
                            };
                            call.start = span.0;
                            call.end = span.1;
                            let layout = Layout { alias, name, span };
                            self.layout = Some((call, layout));
                            continue;
                        }
                        _ => append(&mut body, &mut parts, at),
                    }
                    body.push(self.block(directive, code, span)?);
                }
                Piece::Else => {
                    append(&mut body, &mut parts, at);
                    return Ok((body, Stop::Else));
                }
                Piece::End => {
                    append(&mut body, &mut parts, at);
                    return Ok((body, Stop::End));
                }
            }
        }
    }

    fn block(&mut self, directive: Directive, code: Range, at: Range) -> Result<Stmt, Rejection> {
        match directive {
            Directive::Let => {
                let (name, value) = self.parse(code, syntax::let_fragment)?;
                Ok(bind("let", name, value, at))
            }
            Directive::For => {
                let mut loops = self.parse(code, syntax::for_fragment)?;
                loops.body = self.branch(at)?.0;
                Ok(statement(S::For(Box::new(loops)), at))
            }
            Directive::Match => {
                let subject = self.expr(code)?;
                self.temporaries += 1;
                let temporary = format!("#v{}", self.temporaries);
                let (_, mut stop) = self.branch(at)?;
                let mut arms = vec![];
                let mut otherwise = vec![];
                while let Stop::Case(code) = stop {
                    let pattern = self.expr(code)?;
                    let span = (pattern.start, pattern.end);
                    let test = node(
                        E::Binary(
                            Box::new(node(E::Name(temporary.clone()), span)),
                            "==".into(),
                            Box::new(pattern),
                        ),
                        span,
                    );
                    let (body, next) = self.branch(at)?;
                    arms.push((test, body));
                    stop = next;
                }
                if matches!(stop, Stop::Else) {
                    otherwise = self.branch(at)?.0;
                }
                Ok(scoped(
                    vec![
                        bind("let", temporary, subject, at),
                        statement(S::If(arms, otherwise), at),
                    ],
                    at,
                ))
            }
            // `if`, the only directive left.
            _ => {
                let mut test = self.expr(code)?;
                let mut arms = vec![];
                let mut otherwise = vec![];
                loop {
                    let (body, stop) = self.branch(at)?;
                    arms.push((test, body));
                    match stop {
                        Stop::ElseIf(code) => test = self.expr(code)?,
                        Stop::Else => {
                            otherwise = self.branch(at)?.0;
                            break;
                        }
                        _ => break,
                    }
                }
                Ok(statement(S::If(arms, otherwise), at))
            }
        }
    }
}

/// The body of a checked view: it builds the string from literals and escaped
/// slots and returns it as the library's `Html`, through the layout if any.
pub(crate) fn lower(
    source: &str,
    base: usize,
    params: &[&str],
    alias: &str,
    at: Range,
) -> Result<(Vec<Stmt>, Option<Layout>), Rejection> {
    let pieces = check(source, base, params)?;
    let mut padded = " ".repeat(base);
    padded.push_str(source);
    let mut lower = Lower {
        source: padded,
        base,
        alias,
        pieces: pieces.into_iter(),
        temporaries: 0,
        layout: None,
    };
    let mut body = vec![bind("var", OUT.into(), node(E::Str(String::new()), at), at)];
    body.extend(lower.branch(at)?.0);
    let mut result = lower.markup(Markup::Seal, node(E::Name(OUT.into()), at));
    let mut layout = None;
    if let Some((mut call, target)) = lower.layout.take() {
        if let E::Call(_, args) = &mut call.kind {
            args.push(Arg {
                label: Some("content".into()),
                start: at.0,
                end: at.1,
                value: result,
            });
        }
        result = call;
        layout = Some(target);
    }
    body.push(statement(S::Return(Some(result)), at));
    Ok((body, layout))
}
