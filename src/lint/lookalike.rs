//! Text and comments that do not do what they look like: `'Hi {name}'` prints
//! the braces, and in `total // count` the `//` starts a comment.
use crate::{
    json::json,
    maps::BTreeSet,
    modules::Module,
    naming::{Item, visit},
    syntax::{self, E, S},
};
use serde_json::Value;

/// The names that the file declares for values: only one of these is taken to
/// be meant.
fn declared(entry: &Module) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    visit(&entry.stmts, &mut |item| match item {
        Item::Stmt(stmt) => match &stmt.kind {
            S::Bind { name, .. } | S::Constant { name, .. } => {
                names.insert(name.as_str());
            }
            S::For(each) => {
                names.insert(each.name.as_str());
                names.extend(each.value.as_deref());
            }
            _ => {}
        },
        Item::Function(function) => {
            names.extend(function.params.iter().map(|p| p.name.as_str()));
        }
        Item::Expr(_) => {}
    });
    names
}

/// The name that starts a `{name}` or `{name.path}` of a text.
fn braced(text: &str) -> impl Iterator<Item = (usize, &str, &str)> {
    text.match_indices('{').filter_map(|(at, _)| {
        let inner = &text[at + 1..];
        let inner = &inner[..inner.find('}')?];
        let plain = |part: &str| {
            part.starts_with(|c: char| c.is_alphabetic() || c == '_')
                && part.chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        let first = inner.split('.').next()?;
        inner.split('.').all(plain).then_some((at, first, inner))
    })
}

/// Whether the `//` at `at` is written as a division is: `let h = minutes //
/// 60`, one space on each side, a name or a number before it, on a line that
/// takes the value. A comment that shows what a line prints is written so too,
/// but after `echo`, a call or wider blanks.
fn divides(source: &str, at: usize, previous: (usize, &str), comment: &str) -> bool {
    let (from, previous) = previous;
    let line = source[..at].rsplit('\n').next().unwrap_or_default();
    let named = previous.starts_with(|c: char| c.is_alphanumeric() || c == '_')
        && !matches!(previous, "else" | "return" | "in" | "not" | "and" | "or");
    let takes = line.contains(" = ") || line.trim_start().starts_with("return ");
    named
        && takes
        && &source[from + previous.len()..at] == " "
        && comment.starts_with(' ')
        && !comment.starts_with("  ")
}

pub(super) fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    let source: &str = &entry.source;
    let mut found = broken_json(entry);
    if !source.contains('\'') && !source.contains("//") {
        return found;
    }
    let names = declared(entry);
    let mut before: Option<(usize, &str)> = None;
    for (at, token) in syntax::editor_tokens(source) {
        if let Some(text) = token.strip_prefix('\'') {
            // The braces of a command such as `\begin{document}` are LaTeX.
            let command = |at: usize| {
                let before = text[..at].trim_end_matches(|c: char| c.is_ascii_alphabetic());
                before.len() < at && before.ends_with('\\')
            };
            if let Some((brace, _, inner)) =
                braced(text).find(|&(at, name, _)| names.contains(name) && !command(at))
            {
                let start = at + 1 + brace;
                found.push(json!({
                    "code":"KS_PLAIN_BRACES","severity":"warning",
                    "message":format!("Single quotes keep {{{inner}}} as it is written. Use double quotes to put the value in"),
                    "start":start,"end":start + inner.len() + 2
                }));
            }
        } else if let Some(comment) = token.strip_prefix("//") {
            // Only `value // value` on one line, with nothing else said.
            let word = comment.trim();
            let operand = !word.is_empty()
                && (word.chars().all(|c| c.is_ascii_digit()) || names.contains(word));
            if operand && before.is_some_and(|previous| divides(source, at, previous, comment)) {
                found.push(json!({
                    "code":"KS_COMMENT_DIVIDE","severity":"warning",
                    "message":format!("`//` starts a comment, so {word} is not used. Divide with ->divFloor({word})"),
                    "start":at,"end":at + token.len()
                }));
            }
        }
        if !token.starts_with("//") && !token.starts_with("/*") {
            before = Some((at, token));
        }
    }
    found
}

/// A ```` ```json ```` block that is not JSON. A library block of that name
/// reads its own.
fn broken_json(entry: &Module) -> Vec<Value> {
    let mut found = vec![];
    if !entry.source.contains("```json") || entry.imports.contains_key("json") {
        return found;
    }
    visit(&entry.stmts, &mut |item| {
        if let Item::Expr(expr) = item
            && let E::Fence { label, body, .. } = &expr.kind
            && label == "json"
            && let Err(fault) = serde_json::from_str::<Value>(body)
        {
            found.push(json!({
                "code":"KS_BAD_JSON","severity":"warning",
                "message":format!("This json block is not JSON: see line {} of the block", fault.line()),
                "start":expr.start,"end":expr.end
            }));
        }
    });
    found
}
