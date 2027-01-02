//! `json Name for Type { login: "owner.login", owner: OwnerApi }`.
use super::{E, Parser, Refinement, Result, Token};

/// As in `mapped`, which the standalone formatter does not have.
pub(crate) const STEP: char = '\u{1}';
pub(crate) const AT: char = '\u{2}';

#[derive(Clone, Debug, PartialEq)]
pub struct JsonMapping {
    pub target: (String, usize, usize),
    pub keys: Vec<MappedField>,
    /// `strict`: unknown keys fail instead of being dropped.
    pub strict: bool,
    /// `...field`: the field that keeps unknown keys, with its span.
    pub rest: Vec<(String, usize, usize)>,
}

/// One entry of a mapping, with the span of all of it.
#[derive(Clone, Debug, PartialEq)]
pub struct MappedField {
    pub field: String,
    /// Its steps, as the table of a mapping holds them. Without a key of its
    /// own the field keeps its name.
    pub path: String,
    /// The mapping of a nested struct, with its span.
    pub with: Option<(String, usize, usize)>,
    pub start: usize,
    pub end: usize,
}

/// Steps in one path.
const STEPS: usize = 16;

/// Keys only: rules stay on the struct the mapping names.
pub(super) fn declaration(p: &mut Parser<'_>, export: bool) -> Result<Refinement> {
    p.bump();
    let name = p.type_name()?;
    p.need("for")?;
    let target = named(p)?;
    // `strict` is a word only here, between the type and its keys.
    let strict = p.take("strict");
    let at = p.at;
    p.tokens[at].block = true;
    p.need("{")?;
    let (mut keys, mut rest) = (vec![], vec![]);
    while !matches!(p.text(), "}" | "") {
        let at = p.at;
        p.tokens[at].statement = true;
        let first = p.peek();
        // `...field` lexes as `..` and an adjoining `.`.
        if p.take("..") {
            if p.text() != "." || p.peek().start != p.end() {
                return Err(first.error(text!("Expected ...field")));
            }
            p.bump();
            let label = p.name()?;
            rest.push((label, first.start, p.end()));
            if rest.len() > 1 {
                return Err(first.error(text!("A mapping keeps unknown keys in one field")));
            }
            p.key_separator()?;
            continue;
        }
        let field = p.name()?;
        p.need(":")?;
        let token = p.peek();
        let (path, with) = if token.word() {
            (field.clone(), Some(named(p)?))
        } else {
            let path = path(p)?;
            let with = match p.take("with") {
                true => Some(named(p)?),
                false => None,
            };
            (path, with)
        };
        if keys.len() >= 256 {
            return Err(first.error(text!("Too many mapped fields")));
        }
        keys.push(MappedField {
            field,
            path,
            with,
            start: first.start,
            end: p.end(),
        });
        p.key_separator()?;
    }
    let at = p.at;
    p.tokens[at].block = true;
    p.need("}")?;
    Ok(Refinement {
        export,
        name,
        base: "json".into(),
        mapping: Some(Box::new(JsonMapping {
            target,
            keys,
            strict,
            rest,
        })),
        ..Refinement::default()
    })
}

/// `Name` or `alias.Name`, with its span.
fn named(p: &mut Parser<'_>) -> Result<(String, usize, usize)> {
    let start = p.peek().start;
    let mut name = p.name()?;
    if p.take(".") {
        name = format!("{name}.{}", p.name()?);
    }
    Ok((name, start, p.end()))
}

fn text<'a>(p: &mut Parser<'a>, token: Token<'a>) -> Result<String> {
    match token.text.starts_with(['\'', '"']) {
        true => match p.string(token)? {
            E::Str(text) => Ok(text),
            _ => Err(token.error(text!("Expected a literal JSON key"))),
        },
        false => Err(token.error(text!("Expected a literal JSON key"))),
    }
}

/// `"owner.login"`, or its exact steps such as `["items", 0, "first name"]`.
fn path(p: &mut Parser<'_>) -> Result<String> {
    let token = p.bump();
    let mut steps: Vec<String> = vec![];
    let mut whole = token;
    if token.text == "[" {
        while !matches!(p.text(), "]" | "") {
            let step = p.bump();
            steps.push(match step.text.as_bytes() {
                [b'0'..=b'9', ..] if !steps.is_empty() => {
                    position(step.text).ok_or_else(|| unreadable(step))?
                }
                _ => text(p, step)?,
            });
            if !p.take(",") {
                break;
            }
        }
        whole.end = p.peek().end;
        p.need("]")?;
    } else {
        for part in text(p, token)?.split('.') {
            let (name, mut rest) = part.split_at(part.find(['[', ']']).unwrap_or(part.len()));
            steps.push(name.to_owned());
            while !rest.is_empty() {
                let index = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'));
                let (n, tail) = index.ok_or_else(|| unreadable(token))?;
                steps.push(position(n).ok_or_else(|| unreadable(token))?);
                rest = tail;
            }
        }
    }
    let bytes: usize = steps.iter().map(String::len).sum();
    let written = |step: &String| {
        let key = step.strip_prefix(AT).unwrap_or(step);
        !key.is_empty() && !key.contains(char::is_control)
    };
    if steps.is_empty() || !steps.iter().all(written) {
        return Err(unreadable(whole));
    }
    if steps.len() > STEPS || bytes > 256 {
        return Err(whole.error(text!("A JSON path holds up to 16 steps and 256 bytes")));
    }
    Ok(steps.join(STEP.encode_utf8(&mut [0; 4])))
}

fn position(text: &str) -> Option<String> {
    let digits = !text.is_empty() && text.len() < 10 && text.bytes().all(|b| b.is_ascii_digit());
    let n: u32 = text.parse().ok().filter(|_| digits)?;
    Some(format!("{AT}{n}"))
}

fn unreadable(token: Token<'_>) -> serde_json::Value {
    token.error(
        text!("A dot separates the steps of a path and [0] is a position in a list. Give keys that hold those characters as a list, such as [\"app.version\"] or [\"items\", 0, \"name\"]"),
    )
}
