//! `rule` lines of a struct, checked after its fields.
use super::{Expr, Parser, Result};
use crate::json::json;
use crate::maps::HashSet;

pub type Named = (String, (usize, usize));

#[derive(Clone, Debug, PartialEq)]
pub enum StructRule {
    /// `rule <expression>` with its source text, which `describe` shows, and
    /// the message of an `else` after it.
    Check(Expr, String, Option<String>),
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
            return Err(at.error(text!("This list names too many fields")));
        }
        if !seen.insert(at.text) {
            return Err(at.error(text!("This field is already listed")));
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
            return Err(at.error(text!("Write the whole ask on one line")));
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

/// The source text of a rule, free of how it is broken over lines: comments and
/// the space around a line break go, so the formatter cannot change it. Text
/// on one line is kept as written.
fn written(source: &str) -> String {
    let mut out = String::new();
    let (mut gap, mut broken) = (String::new(), false);
    let mut rest = source.chars().peekable();
    while let Some(c) = rest.next() {
        if c.is_whitespace() {
            broken |= c == '\n';
            gap.push(c);
            continue;
        }
        if c == '/' && rest.peek() == Some(&'/') {
            while rest.next_if(|c| *c != '\n').is_some() {}
            broken = true;
            continue;
        }
        if c == '/' && rest.peek() == Some(&'*') {
            rest.next();
            let mut last = ' ';
            for c in rest.by_ref() {
                if last == '*' && c == '/' {
                    break;
                }
                last = c;
            }
            broken = true;
            continue;
        }
        if !broken {
            out.push_str(&gap);
        } else if !out.ends_with(['(', '[']) && !matches!(c, ')' | ']' | ',') {
            out.push(' ');
        }
        (gap, broken) = (String::new(), false);
        out.push(c);
        if c == '"' || c == '\'' {
            while let Some(inner) = rest.next() {
                out.push(inner);
                if inner == '\\' {
                    out.extend(rest.next());
                } else if inner == c {
                    break;
                }
            }
        }
    }
    out
}

/// What follows `rule` on its line.
pub(super) fn rule(p: &mut Parser<'_>) -> Result<StructRule> {
    let start = p.peek().start;
    if p.text() != "match" || p.ahead(1) != "(" {
        let rule = p.expr(0)?;
        let text = written(&p.source[start..p.end()]);
        return Ok(StructRule::Check(rule, text, p.rule_message()?));
    }
    p.bump();
    let open = p.bump();
    let fields = names(p, ")", 8)?;
    if fields.is_empty() {
        return Err(open.error(text!("A rule match names one to eight fields")));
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
            Some((test, written(&p.source[from..p.end()])))
        } else if p.take("any") {
            None
        } else {
            let mut error = line.error(text!("A rule match line starts with where or any"));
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
            let mut error = p
                .peek()
                .error(text!("A line gives a list of fields or refuse"));
            error["expected"] = json!("[");
            return Err(error);
        };
        if lines.len() >= 32 {
            return Err(line.error(text!("A rule match has at most 32 lines")));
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
        return Err(p.peek().error(text!("A rule match needs a line")));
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

#[cfg(test)]
mod tests {
    use super::super::{format, wrap};

    /// A rule keeps its text, which `describe` shows. The formatter indents a
    /// rule that is broken over lines, so the text must not hold the breaks.
    #[test]
    fn formatting_a_broken_rule_changes_neither_text_nor_meaning() {
        for source in [
            "struct S {\n    a: int\n    used // why\n: int\n    rule used <= // why\n     a else \"over\"\n}\n",
            "struct S {\n    a: int\n    rule a in [\n1,\n2\n]\n}\n",
            "struct S {\n    a: string\n    rule match (a) {\n        where a ==\n\"// no comment\" => []\n        any => refuse\n    }\n}\n",
        ] {
            let tree = wrap::program(source).unwrap();
            let once = format(source).unwrap();
            assert!(wrap::program(&once) == Some(tree), "{source}\n---\n{once}");
            assert_eq!(format(&once).unwrap(), once);
        }
    }

    #[test]
    fn a_rule_reads_the_same_on_one_line_and_on_several() {
        for (broken, line) in [
            ("a <= // why\n     b", "a <= b"),
            ("a in [\n    1,\n    2\n]", "a in [1, 2]"),
            ("a == \"x //  y\"", "a == \"x //  y\""),
            ("a  ==  1", "a  ==  1"),
            ("a == 'it\\'s' /* c */ or b", "a == 'it\\'s' or b"),
        ] {
            assert_eq!(super::written(broken), line);
        }
    }
}
