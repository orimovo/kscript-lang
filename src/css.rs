//! `.ks.css`, `.ks.scss` and `.ks.sass` stylesheets: `{$name}` slots filled
//! from `--var`.
//! The stylesheet is the author's text. Values are untrusted: each is checked for
//! the place its slot has in the CSS, and refused rather than repaired.
use std::{borrow::Cow, collections::BTreeMap};

#[path = "css_expr.rs"]
mod expr;

/// Largest stylesheet, value and number of values accepted.
pub const SOURCE_LIMIT: usize = 256 * 1024;
pub const VALUE_LIMIT: usize = 1024;
pub const VALUES_LIMIT: usize = 1024;
const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;
const NESTING_LIMIT: usize = 8;

/// Values by dotted name.
pub type Vars = BTreeMap<String, String>;

#[derive(Debug)]
pub struct Refused {
    pub line: usize,
    pub message: String,
}

/// Functions a value may call.
const VALUE_FUNCTIONS: &[&str] = &[
    "var",
    "calc",
    "clamp",
    "min",
    "max",
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "linear-gradient",
    "radial-gradient",
    "conic-gradient",
    "repeating-linear-gradient",
    "repeating-radial-gradient",
    "repeating-conic-gradient",
];
/// Further functions of the stylesheet itself that a slot may stand inside.
/// None of them loads a resource.
const AROUND_FUNCTIONS: &[&str] = &[
    "translate",
    "translatex",
    "translatey",
    "translatez",
    "translate3d",
    "scale",
    "scalex",
    "scaley",
    "rotate",
    "drop-shadow",
    "blur",
    "repeat",
    "minmax",
    "fit-content",
    "cubic-bezier",
    "color-mix",
];
/// Helpers of the C# stylesheets, refused so that none passes into the CSS.
const HELPERS: &[&str] = &[
    "rem",
    "fluid",
    "up",
    "down",
    "between",
    "alpha",
    "mix",
    "adjust_lightness",
    "lighten",
    "darken",
    "contrast_color",
    "css_var",
    "css_vars",
    "read",
    "stylesheet",
];

enum Within {
    Text(u8),
    Comment,
    LineComment,
    /// Sass `#{...}`, with the number of braces open inside it.
    Sass(usize),
}

struct Paren {
    close: u8,
    /// A slot inside may hold a value.
    values: bool,
    var: bool,
}

struct Slot {
    start: usize,
    end: usize,
    name: String,
    depth: usize,
    values: bool,
    var: bool,
}

fn ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')
}

/// What stands between `{` and `}` on one line when it starts with `$`, after
/// any brackets, and the byte after it. Sass writes its own variables as
/// `{$name: value}`, which is none.
fn braced(s: &[u8], i: usize) -> Option<(&[u8], usize)> {
    let brackets = s.get(i + 1..)?.iter().take_while(|&&c| c == b'(').count();
    if s[i] != b'{' || s.get(i + 1 + brackets) != Some(&b'$') || (i > 0 && s[i - 1] == b'#') {
        return None;
    }
    let end = i
        + 1
        + s[i + 1..]
            .iter()
            .position(|c| matches!(c, b'}' | b';' | b'{' | b'\n'))?;
    // Without the first `$`, unless brackets stand before it.
    let inner = &s[i + 1 + usize::from(brackets == 0)..end];
    let named = inner.iter().take_while(|&&c| ident(c)).count();
    let declared = named > 0 && inner[named..].trim_ascii_start().starts_with(b":");
    (s[end] == b'}' && !declared).then_some((inner, end + 1))
}

/// The `{$...}` slot starting at `i`, as what follows its brace and the byte
/// after it: a name such as `a.b`, or an expression that starts with `$`.
fn slot(s: &[u8], i: usize) -> Option<(String, usize)> {
    let (inner, end) = braced(s, i)?;
    let word = |part: &[u8]| {
        part.first()
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
    };
    if inner.starts_with(b"(") {
        return Some((String::from_utf8_lossy(inner).into_owned(), end));
    }
    // An expression starts with a name too.
    if !word(inner) {
        return None;
    }
    let name = inner
        .split(|&c| c == b'.')
        .all(|part| word(part) && part.iter().all(|&c| ident(c)));
    let text = String::from_utf8_lossy(inner);
    Some(match name {
        true => (text.into_owned(), end),
        false => (format!("${text}"), end),
    })
}

fn helper_call(rest: &[u8]) -> bool {
    let rest = rest.trim_ascii_start();
    let rest = rest.strip_prefix(b"!").unwrap_or(rest);
    let Some(rest) = rest.strip_prefix(b"@") else {
        return false;
    };
    HELPERS.iter().any(|name| {
        rest.strip_prefix(name.as_bytes())
            .is_some_and(|after| after.first() == Some(&b'('))
    })
}

fn control_tag(rest: &[u8]) -> bool {
    let rest = rest.strip_prefix(b"/").unwrap_or(rest);
    [&b"let"[..], b"for", b"if", b"else"].iter().any(|tag| {
        rest.strip_prefix(*tag).is_some_and(|after| {
            after
                .first()
                .is_some_and(|c| c.is_ascii_whitespace() || matches!(c, b'>' | b'/'))
        })
    })
}

struct Compiler<'a> {
    source: &'a [u8],
    scss: bool,
    /// Indented Sass: a line is a statement and the indent gives the blocks.
    indented: bool,
    /// The values are stand-ins, so an expression is read and not calculated.
    draft: bool,
    vars: &'a Vars,
    /// The source with comments, strings and Sass blanked, to classify slots.
    shape: Vec<u8>,
    out: Vec<u8>,
    copied: usize,
}

impl Compiler<'_> {
    fn refuse(&self, at: usize, message: impl Into<String>) -> Refused {
        Refused {
            line: 1 + self.source[..at.min(self.source.len())]
                .iter()
                .filter(|&&c| c == b'\n')
                .count(),
            message: message.into(),
        }
    }

    fn blank(&mut self, from: usize, to: usize, with: u8) {
        let to = to.min(self.shape.len());
        self.shape[from..to].fill(with);
    }

    fn scan(&mut self) -> Result<(), Refused> {
        let s = self.source;
        let mut within: Vec<Within> = Vec::new();
        let mut parens: Vec<Paren> = Vec::new();
        let mut slots: Vec<Slot> = Vec::new();
        let (mut i, mut start, mut braces) = (0, 0, 0usize);
        while i < s.len() {
            // In indented Sass a comment that starts a line takes the lines
            // that stand deeper below it.
            if self.indented
                && within.is_empty()
                && parens.is_empty()
                && (i == 0 || s[i - 1] == b'\n')
                && let Some(end) = self.comment_block(i)?
            {
                (i, start) = (end, end);
                continue;
            }
            let c = s[i];
            let pair = [c, s.get(i + 1).copied().unwrap_or(0)];
            match within.last_mut() {
                Some(Within::Comment) => {
                    if &pair == b"*/" {
                        within.pop();
                        self.blank(i, i + 2, b' ');
                        i += 2;
                        continue;
                    }
                    self.not_slot(i, "a comment")?;
                    self.blank(i, i + 1, b' ');
                }
                Some(Within::LineComment) => {
                    if c == b'\n' {
                        within.pop();
                        // The same byte ends the line of indented Sass.
                        if self.indented {
                            continue;
                        }
                    } else {
                        self.not_slot(i, "a comment")?;
                        self.blank(i, i + 1, b' ');
                    }
                }
                Some(&mut Within::Text(quote)) => {
                    if c == b'\\' {
                        self.blank(i, i + 2, b'"');
                        i += 2;
                        continue;
                    }
                    if c == b'\n' {
                        return Err(self.refuse(i, "A string is not closed on its line"));
                    }
                    if self.scss && &pair == b"#{" {
                        within.push(Within::Sass(0));
                        self.blank(i, i + 2, b'"');
                        i += 2;
                        continue;
                    }
                    self.not_slot(i, "a string")?;
                    self.blank(i, i + 1, b'"');
                    if c == quote {
                        within.pop();
                    }
                }
                Some(Within::Sass(open)) => {
                    let mut closed = false;
                    match c {
                        b'{' => {
                            *open += 1;
                        }
                        b'}' if *open == 0 => closed = true,
                        b'}' => *open -= 1,
                        _ => {}
                    }
                    self.not_slot(i, "Sass interpolation")?;
                    self.blank(i, i + 1, b'~');
                    if closed {
                        within.pop();
                    } else if matches!(c, b'"' | b'\'') {
                        within.push(Within::Text(c));
                    } else if &pair == b"/*" {
                        within.push(Within::Comment);
                        self.blank(i, i + 2, b' ');
                        i += 1;
                    }
                }
                None => match c {
                    b'/' if &pair == b"/*" => {
                        within.push(Within::Comment);
                        self.blank(i, i + 2, b' ');
                        i += 2;
                        continue;
                    }
                    b'/' if self.scss && &pair == b"//" && parens.is_empty() => {
                        within.push(Within::LineComment);
                        self.blank(i, i + 2, b' ');
                        i += 2;
                        continue;
                    }
                    b'"' | b'\'' => {
                        within.push(Within::Text(c));
                        self.blank(i, i + 1, b'"');
                    }
                    b'\\' => {
                        i += 2;
                        continue;
                    }
                    b'#' if &pair == b"#{" => {
                        within.push(Within::Sass(0));
                        self.blank(i, i + 2, b'~');
                        i += 2;
                        continue;
                    }
                    b'<' if control_tag(&s[i + 1..]) => {
                        return Err(self.refuse(
                            i,
                            "Control tags are not supported. Write the CSS out and use {$name} slots",
                        ));
                    }
                    b'(' | b'[' => {
                        let mut from = i;
                        while from > 0 && (ident(s[from - 1]) || s[from - 1] == b'\\') {
                            from -= 1;
                        }
                        let name = s[from..i].to_ascii_lowercase();
                        if c == b'(' && name.contains(&b'\\') {
                            return Err(self.refuse(i, "An escaped function name is not supported"));
                        }
                        if c == b'(' && name == b"url" {
                            let mut j = i + 1;
                            while s.get(j).is_some_and(u8::is_ascii_whitespace) {
                                j += 1;
                            }
                            if !matches!(s.get(j), Some(b'"' | b'\'')) {
                                i = self.plain_url(i + 1)?;
                                continue;
                            }
                        }
                        // A slot may not be part of a name, even with Sass after it.
                        let mut word = from;
                        // Sass and the strings inside it are blanked in the shape.
                        while word > 0
                            && (matches!(self.shape[word - 1], b'~' | b'"') || ident(s[word - 1]))
                        {
                            word -= 1;
                        }
                        if c == b'(' && slots.iter().any(|slot: &Slot| slot.end == word) {
                            return Err(self.refuse(i, "A slot cannot name a function"));
                        }
                        // A name built from a slot or from Sass is unknown.
                        let built = from > 0 && matches!(self.shape[from - 1], b'}' | b'~');
                        let outer = parens.last();
                        let values = !built
                            && c == b'('
                            && if name.is_empty() {
                                outer.is_some_and(|p| p.values)
                            } else {
                                outer.is_none_or(|p| p.values)
                                    && VALUE_FUNCTIONS
                                        .iter()
                                        .chain(AROUND_FUNCTIONS)
                                        .any(|f| f.as_bytes() == name)
                            };
                        parens.push(Paren {
                            close: if c == b'(' { b')' } else { b']' },
                            values,
                            var: name == b"var",
                        });
                    }
                    b')' | b']' if parens.pop().is_none_or(|p| p.close != c) => {
                        return Err(self.refuse(i, "Unbalanced brackets"));
                    }
                    b'{' if slot(s, i).is_some() => {
                        let (name, end) = slot(s, i).unwrap_or_default();
                        slots.push(Slot {
                            start: i,
                            end,
                            name,
                            depth: parens.len(),
                            values: parens.last().is_none_or(|p| p.values),
                            var: parens.last().is_some_and(|p| p.var),
                        });
                        i = end;
                        continue;
                    }
                    b'{' if helper_call(&s[i + 1..]) => {
                        return Err(self.refuse(
                            i,
                            "Helper calls are not supported. Pass the result with --var",
                        ));
                    }
                    b'{' if braced(s, i).is_some() => {
                        return Err(self.refuse(i, "This slot is not a name or an expression"));
                    }
                    b'\n' if self.indented && parens.is_empty() => {
                        let indent = self.indent(start);
                        let closer = match self.next_indent(i + 1) > indent {
                            true => b'{',
                            false => b';',
                        };
                        self.statement(start, i, closer, usize::from(indent > 0), &mut slots)?;
                        start = i + 1;
                    }
                    b'{' | b'}' | b';' if self.indented && parens.is_empty() => {
                        return Err(self.refuse(i, "Indented Sass has no braces or semicolons"));
                    }
                    b'{' | b'}' | b';' if c != b';' || parens.is_empty() => {
                        if !parens.is_empty() {
                            return Err(self.refuse(i, "Unbalanced brackets"));
                        }
                        self.statement(start, i, c, braces, &mut slots)?;
                        start = i + 1;
                        match c {
                            b'{' => braces += 1,
                            b'}' => {
                                braces = braces
                                    .checked_sub(1)
                                    .ok_or_else(|| self.refuse(i, "Unbalanced braces"))?;
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                },
            }
            i += 1;
        }
        if within.iter().any(|w| !matches!(w, Within::LineComment))
            || !parens.is_empty()
            || braces != 0
        {
            return Err(self.refuse(s.len(), "The stylesheet ends inside a block"));
        }
        if self.indented && start < s.len() {
            braces = usize::from(self.indent(start) > 0);
        }
        self.statement(start, s.len(), b';', braces, &mut slots)
    }

    /// The spaces and tabs at the start of the line that holds `at`.
    fn indent(&self, at: usize) -> usize {
        self.source[at..]
            .iter()
            .take_while(|c| matches!(c, b' ' | b'\t'))
            .count()
    }

    /// The indent of the next line that holds anything.
    fn next_indent(&self, mut at: usize) -> usize {
        while at < self.source.len() {
            let indent = self.indent(at);
            if !matches!(self.source.get(at + indent), None | Some(b'\n')) {
                return indent;
            }
            at += indent + 1;
        }
        0
    }

    /// The end of the comment that starts the line at `from`, if one does.
    fn comment_block(&mut self, from: usize) -> Result<Option<usize>, Refused> {
        let s = self.source;
        let own = self.indent(from);
        let text = &s[from + own..];
        if !text.starts_with(b"//") && !text.starts_with(b"/*") {
            return Ok(None);
        }
        let line = |at: usize| {
            s[at..]
                .iter()
                .position(|&c| c == b'\n')
                .map_or(s.len(), |n| at + n + 1)
        };
        let mut end = line(from);
        while end < s.len() {
            let indent = self.indent(end);
            let blank = matches!(s.get(end + indent), None | Some(b'\n'));
            if !blank && indent <= own {
                break;
            }
            end = line(end);
        }
        for (at, &c) in s.iter().enumerate().take(end).skip(from) {
            self.not_slot(at, "a comment")?;
            if c != b'\n' {
                self.blank(at, at + 1, b' ');
            }
        }
        Ok(Some(end))
    }

    fn not_slot(&self, i: usize, place: &str) -> Result<(), Refused> {
        if slot(self.source, i).is_some() {
            return Err(self.refuse(i, format!("A slot cannot stand in {place}")));
        }
        Ok(())
    }

    /// An unquoted `url(...)`, which CSS reads as one token. Returns its end.
    fn plain_url(&mut self, from: usize) -> Result<usize, Refused> {
        let s = self.source;
        let (mut i, mut sass) = (from, 0usize);
        while i < s.len() {
            self.not_slot(i, "url()")?;
            match s[i] {
                b'\\' => i += 1,
                b'#' if self.scss && s.get(i + 1) == Some(&b'{') => {
                    sass += 1;
                    i += 1;
                }
                b'}' if sass > 0 => sass -= 1,
                b')' if sass == 0 => {
                    self.blank(from, i, b'"');
                    return Ok(i + 1);
                }
                _ => {}
            }
            i += 1;
        }
        Err(self.refuse(from, "url( is not closed"))
    }

    /// Check and fill the slots of the statement that `end` closes.
    fn statement(
        &mut self,
        start: usize,
        end: usize,
        closer: u8,
        braces: usize,
        slots: &mut Vec<Slot>,
    ) -> Result<(), Refused> {
        if slots.is_empty() {
            return Ok(());
        }
        let text = &self.shape[start..end];
        let lead = start + (text.len() - text.trim_ascii_start().len());
        let last = start + text.trim_ascii_end().len();
        let at_rule = (self.shape.get(lead) == Some(&b'@')).then(|| {
            self.shape[lead + 1..end]
                .iter()
                .take_while(|&&c| c.is_ascii_alphabetic() || c == b'-')
                .map(|c| c.to_ascii_lowercase() as char)
                .collect::<String>()
        });
        // The first colon outside brackets ends a property name.
        let mut depth = 0usize;
        let colon = (lead..end).find(|&i| {
            match self.shape[i] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b':' => return depth == 0,
                _ => {}
            }
            false
        });
        for slot in std::mem::take(slots) {
            let before = if slot.start > start {
                self.shape[slot.start - 1]
            } else {
                b' '
            };
            let after = self.source.get(slot.end).copied().unwrap_or(b' ');
            if after == b'(' {
                return Err(self.refuse(slot.start, "A slot cannot name a function"));
            }
            let text = if closer == b'{' {
                match at_rule.as_deref() {
                    Some("media" | "container")
                        if slot.depth == 0
                            && (before.is_ascii_whitespace() || before == b',')
                            && (after.is_ascii_whitespace() || matches!(after, b',' | b'{')) =>
                    {
                        self.condition(&slot)?
                    }
                    Some("keyframes" | "-webkit-keyframes")
                        if slot.depth == 0
                            && (before.is_ascii_whitespace() || matches!(before, b'-' | b'_')) =>
                    {
                        self.identifier(&slot, !matches!(before, b'-' | b'_'))?
                    }
                    None if matches!(before, b'.' | b'-' | b'_') => {
                        self.identifier(&slot, before == b'.')?
                    }
                    _ => {
                        return Err(self.refuse(
                            slot.start,
                            "A slot here may only finish a class, id or keyframes name, or be a media condition",
                        ));
                    }
                }
            } else if at_rule.is_some() {
                return Err(self.refuse(slot.start, "A slot cannot stand in this at-rule"));
            } else if slot.start == lead && slot.end == last {
                if braces == 0 {
                    return Err(self.refuse(slot.start, "A map slot belongs inside a rule"));
                }
                self.properties(&slot)?
            } else {
                let Some(colon) = colon else {
                    return Err(self.refuse(slot.start, "A slot here is not in a property value"));
                };
                // The word the slot is part of, as far as the slot.
                let mut word = slot.start;
                while word > start
                    && (ident(self.source[word - 1]) || self.source[word - 1] == b'}')
                {
                    word -= 1;
                }
                let custom = self.source[word..slot.start].starts_with(b"--");
                if slot.start < colon {
                    if !(custom && word == lead) {
                        return Err(
                            self.refuse(slot.start, "A slot in a property name must follow --")
                        );
                    }
                    self.identifier(&slot, false)?
                } else if slot.var && custom {
                    self.identifier(&slot, false)?
                } else if slot.values {
                    self.value(&slot, &slot.name)?.into_owned()
                } else {
                    return Err(self.refuse(slot.start, "A slot cannot stand inside this function"));
                }
            };
            self.out
                .extend_from_slice(&self.source[self.copied..slot.start]);
            self.out.extend_from_slice(text.as_bytes());
            self.copied = slot.end;
            if self.out.len() > OUTPUT_LIMIT {
                return Err(self.refuse(slot.start, "The stylesheet grows past its limit"));
            }
        }
        Ok(())
    }

    fn name(name: &str) -> &str {
        name.strip_prefix("vars.").unwrap_or(name)
    }

    /// The value of a name of `--var`, or of an expression of such names.
    fn lookup(&self, slot: &Slot, name: &str) -> Result<Cow<'_, str>, Refused> {
        let get = |name: &str| self.vars.get(Self::name(name)).map(|v| v.trim_matches(' '));
        let missing = |name: &str| {
            self.refuse(
                slot.start,
                format!("No value for {{${name}}}. Pass it with --var"),
            )
        };
        if !name.starts_with(['$', '(']) {
            return get(name).map(Cow::Borrowed).ok_or_else(|| missing(name));
        }
        if self.draft && expr::parses(name).is_ok() {
            return Ok(Cow::Borrowed("0"));
        }
        // A value may not choose how it is read: only the author's text is parsed.
        expr::evaluate(name, &|name| get(name).map(str::to_owned))
            .map(Cow::Owned)
            .map_err(|fault| match fault {
                expr::Fault::Missing(name) => missing(&name),
                expr::Fault::Message(text) => self.refuse(slot.start, text),
                expr::Fault::Form => {
                    self.refuse(slot.start, "This slot is not a name or an expression")
                }
            })
    }

    fn scalar(&self, slot: &Slot) -> Result<Cow<'_, str>, Refused> {
        self.lookup(slot, &slot.name)
    }

    fn unsafe_value(&self, slot: &Slot, name: &str, position: &str) -> Refused {
        self.refuse(slot.start, format!("The value of {name} is not {position}"))
    }

    fn value(&self, slot: &Slot, name: &str) -> Result<Cow<'_, str>, Refused> {
        let value = self.lookup(slot, name)?;
        if !safe_value(&value) {
            return Err(self.unsafe_value(slot, name, "a safe property value"));
        }
        Ok(value)
    }

    fn identifier(&self, slot: &Slot, leading: bool) -> Result<String, Refused> {
        let value = self.scalar(slot)?;
        let value: &str = &value;
        let bare = value.strip_prefix('-').unwrap_or(value);
        if value.is_empty()
            || value.len() > VALUE_LIMIT
            || !value.bytes().all(ident)
            || leading && !bare.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        {
            return Err(self.unsafe_value(slot, &slot.name, "a name"));
        }
        Ok(value.to_owned())
    }

    fn condition(&self, slot: &Slot) -> Result<String, Refused> {
        let value = self.scalar(slot)?;
        let value: &str = &value;
        let one = |part: &str| {
            let size = part
                .strip_prefix("(min-width:")
                .or_else(|| part.strip_prefix("(max-width:"))
                .and_then(|rest| rest.strip_suffix("px)"));
            size.is_some_and(|size| {
                let size = size.strip_prefix(' ').unwrap_or(size);
                !size.is_empty()
                    && !size.contains(['+', '-'])
                    && number(size.as_bytes()) == size.len()
            })
        };
        if value.len() > VALUE_LIMIT || !value.split(" and ").all(one) {
            return Err(self.unsafe_value(
                slot,
                &slot.name,
                "(min-width: Npx) or (max-width: Npx)",
            ));
        }
        Ok(value.to_owned())
    }

    /// A map slot writes one custom property for each value under its name.
    fn properties(&self, slot: &Slot) -> Result<String, Refused> {
        let prefix = format!("{}.", Self::name(&slot.name));
        let line = self.source[..slot.start]
            .iter()
            .rposition(|&c| c == b'\n')
            .map_or(0, |n| n + 1);
        let indent: String = self.source[line..slot.start]
            .iter()
            .take_while(|c| matches!(c, b' ' | b'\t'))
            .map(|&c| c as char)
            .collect();
        let mut text = String::new();
        for name in self
            .vars
            .keys()
            .filter_map(|name| name.strip_prefix(&prefix))
        {
            let value = self.value(slot, &format!("{prefix}{name}"))?;
            if !text.is_empty() {
                text.push('\n');
                text.push_str(&indent);
            }
            let end = if self.indented { "" } else { ";" };
            text.push_str(&format!("--{}: {value}{end}", name.replace('.', "-")));
            if text.len() > OUTPUT_LIMIT {
                return Err(self.refuse(slot.start, "The stylesheet grows past its limit"));
            }
        }
        if text.is_empty() {
            return Err(self.refuse(
                slot.start,
                format!(
                    "A slot on its own needs values named {}.NAME",
                    Self::name(&slot.name)
                ),
            ));
        }
        Ok(text)
    }
}

/// The length of the unsigned number at the start of `s`, or 0.
fn number(s: &[u8]) -> usize {
    let digits = |from: usize| s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let whole = digits(0);
    if s.get(whole) == Some(&b'.') {
        let part = digits(whole + 1);
        if part > 0 {
            return whole + 1 + part;
        }
    }
    whole
}

/// Colours, words, numbers, lists and the listed functions. Nothing that can
/// leave the declaration, open a comment or string, or load a resource.
fn safe_value(value: &str) -> bool {
    let s = value.as_bytes();
    !s.is_empty()
        && s.len() <= VALUE_LIMIT
        && s.iter().all(|c| {
            matches!(c, b' '..=b'~') && !matches!(c, b';' | b'{' | b'}' | b'<' | b'\\' | b'$')
        })
        && !value.contains("/*")
        && !value.contains("*/")
        && !value.starts_with('/')
        && !value.ends_with('/')
        && items(s, 0, 0) == Some(s.len())
}

/// Comma separated items from `i`, up to the end or an unmatched `)`.
fn items(s: &[u8], mut i: usize, depth: usize) -> Option<usize> {
    let (mut components, mut operator) = (0, false);
    loop {
        while s.get(i) == Some(&b' ') {
            i += 1;
        }
        match s.get(i) {
            None | Some(b')') => return (components > 0 && !operator).then_some(i),
            Some(b',') => {
                if components == 0 || operator {
                    return None;
                }
                components = 0;
                i += 1;
                continue;
            }
            Some(&c @ (b'+' | b'-' | b'*' | b'/')) if s.get(i + 1) == Some(&b' ') => {
                if components == 0 || operator || depth == 0 && c != b'/' {
                    return None;
                }
                operator = true;
                i += 1;
                continue;
            }
            _ => {}
        }
        i = component(s, i, depth)?;
        components += 1;
        operator = false;
        if !matches!(s.get(i), None | Some(b' ' | b',' | b')')) {
            return None;
        }
    }
}

fn component(s: &[u8], i: usize, depth: usize) -> Option<usize> {
    let c = s[i];
    let run = |from: usize, keep: fn(u8) -> bool| {
        from + s[from..].iter().take_while(|&&c| keep(c)).count()
    };
    if matches!(c, b'"' | b'\'') {
        // A quoted font name.
        let end = run(i + 1, |c| {
            c.is_ascii_alphanumeric() || matches!(c, b' ' | b'-')
        });
        return (end > i + 1 && s.get(end) == Some(&c)).then_some(end + 1);
    }
    if c == b'#' {
        let end = run(i + 1, |c| c.is_ascii_hexdigit());
        return matches!(end - i - 1, 3 | 4 | 6 | 8).then_some(end);
    }
    let signed = i + usize::from(matches!(c, b'+' | b'-'));
    let digits = number(&s[signed..]);
    if digits > 0 {
        let end = signed + digits;
        return Some(if s.get(end) == Some(&b'%') {
            end + 1
        } else {
            run(end, |c| c.is_ascii_alphabetic())
        });
    }
    let dashes = s[i..].iter().take_while(|&&c| c == b'-').count();
    let first = i + dashes;
    if dashes > 2
        || !s
            .get(first)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
    {
        return None;
    }
    let end = run(first, ident);
    if s.get(end) != Some(&b'(') {
        return Some(end);
    }
    let name = s[i..end].to_ascii_lowercase();
    if depth >= NESTING_LIMIT || !VALUE_FUNCTIONS.iter().any(|f| f.as_bytes() == name) {
        return None;
    }
    let close = items(s, end + 1, depth + 1)?;
    (s.get(close) == Some(&b')')).then_some(close + 1)
}

/// Fill every slot of a stylesheet, or refuse all of it.
/// `scss` reads Sass comments and `#{...}`, and `indented` the syntax without
/// braces.
pub fn compile(source: &str, scss: bool, indented: bool, vars: &Vars) -> Result<String, Refused> {
    filled(source, scss, indented, false, vars)
}

/// What `compile` would refuse of a stylesheet whose values are not known yet,
/// for the check of an editor.
#[allow(dead_code)] // `kscript-css` has no editor.
pub fn draft(source: &str, scss: bool, indented: bool, vars: &Vars) -> Result<String, Refused> {
    filled(source, scss, indented, true, vars)
}

fn filled(
    source: &str,
    scss: bool,
    indented: bool,
    draft: bool,
    vars: &Vars,
) -> Result<String, Refused> {
    let refuse = |message: &str| Refused {
        line: 1,
        message: message.into(),
    };
    if source.len() > SOURCE_LIMIT {
        return Err(refuse("The stylesheet is too large"));
    }
    if source.contains('\0') {
        return Err(refuse("The stylesheet contains a NUL byte"));
    }
    // CSS reads each of these as a line break.
    let source = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n")
        .replace(['\r', '\x0c'], "\n");
    let mut compiler = Compiler {
        source: source.as_bytes(),
        scss: scss || indented,
        indented,
        draft,
        vars,
        shape: source.as_bytes().to_vec(),
        out: Vec::with_capacity(source.len()),
        copied: 0,
    };
    compiler.scan()?;
    let mut out = compiler.out;
    out.extend_from_slice(&source.as_bytes()[compiler.copied..]);
    String::from_utf8(out).map_err(|_| refuse("The stylesheet is not UTF-8"))
}
