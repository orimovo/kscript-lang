//! `rule` lines of a struct, checked after its fields.
use super::{E, Expr, Parser, Result};
use crate::json::json;
use crate::maps::HashSet;

pub type Named = (String, (usize, usize));

#[derive(Clone, Debug, PartialEq)]
pub enum StructRule {
    /// `rule <expression>` with its source text, which `describe` shows, and
    /// what it says when it fails.
    Check(Expr, String, Option<String>),
    Match(RuleMatch),
    /// `check: free` or `tidy: withoutSpaces` of a type.
    Vet(&'static str, Named),
    /// What a rule of a type says when it fails, as in `min: 3, "Too short"`.
    Said(String, String),
}

/// `rule match (a, b) { where a == 1 => [c] }`. The first line that applies
/// decides, and `(start, end)` ends at the closing brace.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleMatch {
    pub fields: Vec<Named>,
    pub lines: Vec<RuleLine>,
    pub said: Option<String>,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuleLine {
    /// The tests after `where` with their source text. `any` has none.
    pub test: Option<(Expr, String)>,
    /// The fields that must be given, or `None` for `refuse`.
    pub requires: Option<Vec<Named>>,
    pub start: usize,
    pub end: usize,
}

/// `ask email free in User.email`: what a typed handler asks a model about one
/// field of its body. Nothing else that reads the struct asks.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub field: Named,
    pub word: Named,
    /// `User`, `User.email` or `models.User.email`, as written.
    pub target: Vec<Named>,
    pub start: usize,
    pub end: usize,
}

/// Fields one line may require.
const REQUIRED: usize = 64;

/// `=> [a, b]` and `(a, b)`: at most `limit` different names up to `close`.
fn names(p: &mut Parser<'_>, close: &str, limit: usize) -> Result<Vec<Named>> {
    let mut found: Vec<Named> = vec![];
    let mut seen = HashSet::new();
    while p.text() != close {
        let at = p.peek();
        let name = p.name()?;
        if found.len() >= limit {
            return Err(at.error("This list names too many fields"));
        }
        if !seen.insert(at.text) {
            return Err(at.error("This field is already listed"));
        }
        found.push((name, (at.start, at.end)));
        if !p.take(",") {
            break;
        }
    }
    p.need(close)?;
    Ok(found)
}

/// Whether an `ask` line starts here. A field may have that name: `ask: string`
/// and `ask from Other` declare one.
pub(super) fn ask_ahead(p: &Parser<'_>) -> bool {
    p.text() == "ask"
        && p.tokens
            .get(p.at + 1)
            .is_some_and(|next| next.word() && !next.newline)
        && (p.ahead(1) != "from" || p.ahead(3) == "in")
}

/// `ask FIELD WORD in MODEL[.column]` on one line.
pub(super) fn ask(p: &mut Parser<'_>) -> Result<Ask> {
    let start = p.bump().start;
    let word = |p: &mut Parser<'_>| -> Result<Named> {
        let at = p.peek();
        if at.newline {
            return Err(at.error("Write the whole ask on one line"));
        }
        Ok((p.name()?, (at.start, at.end)))
    };
    let (field, asked) = (word(p)?, word(p)?);
    p.need("in")?;
    let mut target = vec![word(p)?];
    while p.text() == "." && target.len() < 3 {
        p.join();
        target.push(word(p)?);
    }
    Ok(Ask {
        field,
        word: asked,
        target,
        start,
        end: p.end(),
    })
}

/// `, "Use at least 3 characters"` after a rule.
pub(super) fn said(p: &mut Parser<'_>) -> Result<Option<String>> {
    if p.text() != "," || !p.ahead(1).starts_with(['"', '\'']) {
        return Ok(None);
    }
    p.bump();
    let at = p.bump();
    match p.string(at)? {
        E::Str(text) if (1..=200).contains(&text.trim().len()) => Ok(Some(text)),
        _ => Err(at.error("A message is plain text of 1 to 200 characters")),
    }
}

/// What follows `rule` on its line.
pub(super) fn rule(p: &mut Parser<'_>) -> Result<StructRule> {
    let start = p.peek().start;
    if p.text() != "match" || p.ahead(1) != "(" {
        let rule = p.expr(0)?;
        let text = p.source[start..p.end()].to_owned();
        return Ok(StructRule::Check(rule, text, said(p)?));
    }
    p.bump();
    let open = p.bump();
    let fields = names(p, ")", 8)?;
    if fields.is_empty() {
        return Err(open.error("A rule match names one to eight fields"));
    }
    p.tokens[p.at].block = true;
    p.need("{")?;
    let mut lines = vec![];
    while p.text() != "}" {
        let line = p.peek();
        p.tokens[p.at].statement = true;
        let test = if p.take("where") {
            let from = p.peek().start;
            let test = p.expr(0)?;
            Some((test, p.source[from..p.end()].to_owned()))
        } else if p.take("any") {
            None
        } else {
            let mut error = line.error("A rule match line starts with where or any");
            error["expected"] = json!("where");
            return Err(error);
        };
        let end = p.end();
        p.need("=>")?;
        let requires = if p.take("[") {
            Some(names(p, "]", REQUIRED)?)
        } else if p.take("refuse") {
            None
        } else {
            let mut error = p.peek().error("A line gives a list of fields or refuse");
            error["expected"] = json!("[");
            return Err(error);
        };
        if lines.len() >= 32 {
            return Err(line.error("A rule match has at most 32 lines"));
        }
        lines.push(RuleLine {
            test,
            requires,
            start: line.start,
            end,
        });
        p.take(",");
    }
    if lines.is_empty() {
        return Err(p.peek().error("A rule match needs a line"));
    }
    p.tokens[p.at].block = true;
    p.need("}")?;
    let end = p.end();
    Ok(StructRule::Match(RuleMatch {
        fields,
        lines,
        said: said(p)?,
        start,
        end,
    }))
}
