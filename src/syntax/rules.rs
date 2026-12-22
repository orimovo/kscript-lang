//! `rule` lines of a struct, checked after its fields.
use super::{Expr, Parser, Result};
use serde_json::json;
use std::collections::HashSet;

pub type Named = (String, (usize, usize));

#[derive(Clone, Debug, PartialEq)]
pub enum StructRule {
    /// `rule <expression>` with its source text, which `describe` shows.
    Check(Expr, String),
    Match(RuleMatch),
}

/// `rule match (a, b) { where a == 1 => [c] }`. The first line that applies
/// decides, and `(start, end)` ends at the closing brace.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleMatch {
    pub fields: Vec<Named>,
    pub lines: Vec<RuleLine>,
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

/// What follows `rule` on its line.
pub(super) fn rule(p: &mut Parser<'_>) -> Result<StructRule> {
    let start = p.peek().start;
    if p.text() != "match" || p.ahead(1) != "(" {
        let rule = p.expr(0)?;
        return Ok(StructRule::Check(rule, p.source[start..p.end()].to_owned()));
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
    Ok(StructRule::Match(RuleMatch {
        fields,
        lines,
        start,
        end: p.end(),
    }))
}
