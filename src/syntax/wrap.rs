//! What a formatted file still needs: long lines broken where the grammar
//! allows it, and the parts a person switched off put back.
use super::{Parser, Token, indented, parse_source};
use crate::Result;

/// How `kscript fmt` lays a file out. `width` 0 wraps nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub indent: usize,
    pub width: usize,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            indent: 4,
            width: 100,
        }
    }
}

const OFF: &str = "// kscript-fmt: off";
const ON: &str = "// kscript-fmt: on";
/// Each round breaks one level of nesting.
const ROUNDS: usize = 12;
/// Lines tried one at a time when their breaks together change the program.
const ALONE: usize = 64;

pub fn format_with(source: &str, style: Style) -> Result<String> {
    let unit = " ".repeat(style.indent);
    let plain = indented(source, &unit)?;
    if style.width == 0 {
        return Ok(kept(source, plain));
    }
    let out = kept(source, wrap(plain.clone(), &unit, style.width));
    // Whatever was put back or reflowed, the program is the one written.
    Ok(if program(&out) == program(&plain) {
        out
    } else {
        kept(source, plain)
    })
}

/// The words of a program and what they parse to. The numbers of the tree are
/// blank, since most are offsets. The words hold the literals.
pub(super) fn program(source: &str) -> Option<String> {
    let tree = format!("{:?}", parse_source(source, true).ok()?);
    let mut out = String::new();
    for t in Parser::new(source, 0, 0).ok()?.tokens {
        out.push_str(match t.text {
            ";" => continue,
            "&&" => "and",
            "||" => "or",
            "!" => "not",
            text => text,
        });
        out.push('\n');
    }
    let mut quoted = false;
    let mut rest = tree.chars().peekable();
    while let Some(c) = rest.next() {
        quoted ^= c == '"';
        if quoted && c == '\\' {
            out.push(c);
            out.extend(rest.next());
        } else if c.is_ascii_digit()
            // A `set<T>` type is named after where it stands.
            && if quoted { out.ends_with("set#") } else { !out.ends_with(['.', '-']) }
        {
            while rest.next_if(char::is_ascii_digit).is_some() {}
            out.push('0');
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// The words of a file in order, without its comments.
fn words(source: &str) -> Vec<Token<'_>> {
    let Ok(mut parser) = Parser::new(source, 0, 0) else {
        return vec![];
    };
    parser.legacy = true;
    if parser.statements(true).is_err() {
        return vec![];
    }
    let mut tokens = parser.tokens;
    tokens.retain(|t| !t.text.is_empty() && t.text != ";");
    tokens.sort_unstable_by_key(|t| t.start);
    tokens
}

/// Where to break one line: before each of these places.
fn breaks(line: &[(usize, &str)]) -> Vec<usize> {
    // The depth of each word, counted from the line's own.
    let mut depth = 0isize;
    let depths: Vec<isize> = line
        .iter()
        .map(|(_, t)| match *t {
            "(" | "[" | "{" => {
                depth += 1;
                depth - 1
            }
            ")" | "]" | "}" => {
                depth -= 1;
                depth
            }
            _ => depth,
        })
        .collect();
    let lowest = depths.iter().copied().min().unwrap_or(0);
    let top = |words: &[&str]| -> Vec<usize> {
        (1..line.len())
            .filter(|&i| depths[i] == lowest && words.contains(&line[i].1))
            .map(|i| line[i].0)
            .collect()
    };
    let chain = top(&["->"]);
    if chain.len() > 1 {
        return chain;
    }
    // The longest pair of brackets that holds something.
    let pair = (0..line.len())
        .filter(|&i| depths[i] == lowest && matches!(line[i].1, "(" | "[" | "{"))
        .filter_map(|i| {
            let close = (i + 1..line.len()).find(|&j| depths[j] == lowest)?;
            (close > i + 1).then_some((i, close))
        })
        .max_by_key(|&(i, close)| line[close].0 - line[i].0);
    if let Some((mut open, mut close)) = pair {
        // A sole list or record opens with the call around it: `f([`.
        let mut level = lowest;
        while matches!(line[open + 1].1, "[" | "{")
            && close > open + 3
            && (open + 2..close - 1).all(|i| depths[i] > level + 1)
        {
            open += 1;
            close -= 1;
            level += 1;
        }
        let mut at = vec![line[open + 1].0];
        at.extend(
            (open + 1..close - 1)
                .filter(|&i| depths[i] == level + 1 && line[i].1 == ",")
                .map(|i| line[i + 1].0),
        );
        at.push(line[close].0);
        return at;
    }
    let joined = top(&["and", "or", "&&", "||", "+", "??"]);
    if joined.is_empty() { chain } else { joined }
}

/// The places to break in every line of `text` that is too long.
fn long(text: &str, width: usize) -> Vec<Vec<usize>> {
    let tokens = words(text);
    let (mut start, mut next, mut found) = (0, 0, vec![]);
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        let mut inside = vec![];
        // A word that runs over lines leaves them as they are.
        let mut whole = next == 0 || tokens[next - 1].end <= start;
        while let Some(t) = tokens.get(next).filter(|t| t.start < end) {
            whole &= t.end <= end;
            inside.push((t.start, t.text));
            next += 1;
        }
        if whole && line.trim_end().chars().count() > width {
            let at = breaks(&inside);
            if !at.is_empty() {
                found.push(at);
            }
        }
        start = end;
    }
    found
}

fn broken(text: &str, places: &[usize], unit: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len() + places.len());
    let mut from = 0;
    for &at in places {
        out.push_str(text[from..at].trim_end_matches([' ', '\t']));
        out.push('\n');
        from = at;
    }
    out.push_str(&text[from..]);
    indented(&out, unit).ok()
}

fn wrap(mut text: String, unit: &str, width: usize) -> String {
    let Some(meaning) = program(&text) else {
        return text;
    };
    let same = |new: &String| program(new).as_ref() == Some(&meaning);
    for _ in 0..ROUNDS {
        let lines = long(&text, width);
        if lines.is_empty() {
            break;
        }
        let all: Vec<usize> = lines.iter().flatten().copied().collect();
        match broken(&text, &all, unit).filter(same) {
            Some(new) if new != text => text = new,
            _ => {
                // One of them changes the program, so each is tried alone,
                // from the last, whose places the earlier ones do not move.
                let before = text.clone();
                for places in lines.iter().rev().take(ALONE) {
                    if let Some(new) = broken(&text, places, unit).filter(same) {
                        text = new;
                    }
                }
                if before == text {
                    break;
                }
            }
        }
    }
    comments(text, width)
}

/// Long comments on their own lines go on in a comment below.
fn comments(text: String, width: usize) -> String {
    let inside: Vec<(usize, usize)> = words(&text)
        .iter()
        .filter(|t| t.text.contains('\n'))
        .map(|t| (t.start, t.end))
        .collect();
    let mut out = String::with_capacity(text.len());
    let (mut start, mut example) = (0, false);
    for line in text.split_inclusive('\n') {
        let from = start;
        start += line.len();
        let body = line.trim_start_matches([' ', '\t']);
        let indent = &line[..line.len() - body.len()];
        let marker = ["/// ", "// "].into_iter().find(|m| body.starts_with(m));
        let rest = marker.map(|m| body[m.len()..].trim_end());
        if let Some(rest) = rest
            && rest.starts_with("```")
        {
            example = !example;
        }
        let fits = line.trim_end().chars().count() <= width;
        match (marker, rest) {
            (Some(marker), Some(rest))
                if !fits
                    && !example
                    && !rest.starts_with([' ', '|', '`'])
                    && !rest.starts_with("kscript")
                    && !inside.iter().any(|&(a, b)| a < from && from < b) =>
            {
                let room = width.saturating_sub(indent.len() + marker.len()).max(20);
                let mut written = String::new();
                for word in rest.split(' ') {
                    if !written.is_empty()
                        && written.chars().count() + 1 + word.chars().count() > room
                    {
                        out.extend([indent, marker, &written, "\n"]);
                        written.clear();
                    }
                    if !written.is_empty() {
                        written.push(' ');
                    }
                    written.push_str(word);
                }
                out.extend([indent, marker, &written]);
                if line.ends_with('\n') {
                    out.push('\n');
                }
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// Puts back what stands between `// kscript-fmt: off` and `on`, or the end.
fn kept(source: &str, out: String) -> String {
    /// The bounds of each part that is left alone.
    fn parts(text: &str) -> Vec<(usize, usize)> {
        let (mut at, mut from, mut found) = (0, None, vec![]);
        for line in text.split_inclusive('\n') {
            match (line.trim(), from) {
                (OFF, None) => from = Some(at + line.len()),
                (ON, Some(start)) => {
                    found.push((start, at));
                    from = None;
                }
                _ => {}
            }
            at += line.len();
        }
        found.extend(from.map(|start| (start, at)));
        found
    }
    let (written, mut own) = (parts(source), parts(&out));
    if written.is_empty() {
        return out;
    }
    if written.len() != own.len() {
        return source.to_owned();
    }
    let mut out = out;
    own.reverse();
    for ((start, end), &(from, to)) in own.into_iter().zip(written.iter().rev()) {
        // The line of `on` keeps the indentation that the formatter gave it.
        let close = source[from..to].trim_end_matches([' ', '\t']);
        out.replace_range(start..end, close);
    }
    out
}
