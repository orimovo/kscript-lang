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
    found.extend(broken_tables(entry));
    found.extend(broken_blocks(graph));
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

/// One rule of a library's `docblockLines`: a line that matches `line` is of a
/// `kind`, or is the mistake that `problem` words.
struct LineRule {
    line: std::rc::Rc<crate::regex::Regex>,
    kind: Option<String>,
    problem: Option<String>,
}

/// What a library declares about the lines of its block, as data: the fence
/// that `fn docblockLines(): string` returns, a rule a line. It is read from the
/// source and never called. `! words /pattern/` is a mistake and
/// `kind /pattern/` a line of a kind.
fn line_rules(module: &Module) -> Vec<LineRule> {
    let text = module.stmts.iter().find_map(|s| match &s.kind {
        S::Fn(f) if f.name == "docblockLines" => syntax::returned_fence(f).map(|(_, _, text)| text),
        _ => None,
    });
    let rule = |row: &str| {
        let (words, pattern) = row.split_once(" /")?;
        let words = words.trim();
        let problem = words.strip_prefix('!').map(|p| p.trim().to_owned());
        Some(LineRule {
            line: crate::regex::literal(&format!("/{}", pattern.trim_end()))?,
            kind: problem.is_none().then(|| words.to_owned()),
            problem,
        })
    };
    let rows = text.into_iter().flat_map(str::lines);
    rows.filter_map(rule).take(MOST_RULES).collect()
}

const MOST_RULES: usize = 16;
/// A longer block or line is left to the library.
const LONGEST_BLOCK: usize = 1 << 16;
const LONGEST_LINE: usize = 4096;

/// The first line that the rules call a mistake, or that is of another kind
/// than a line before it. A line that no rule matches is left alone.
fn broken_line(rules: &[LineRule], body: &str) -> Option<(usize, String)> {
    if body.len() > LONGEST_BLOCK {
        return None;
    }
    let mut first: Option<&str> = None;
    for (at, text) in body.lines().enumerate() {
        if text.len() > LONGEST_LINE {
            continue;
        }
        let found = rules
            .iter()
            .find(|rule| rule.line.is_match(text, true) == Ok(true));
        let Some(rule) = found else { continue };
        if let Some(problem) = &rule.problem {
            return Some((at + 1, problem.clone()));
        }
        let Some(kind) = &rule.kind else { continue };
        match first {
            None => first = Some(kind),
            Some(other) if other != kind => {
                return Some((
                    at + 1,
                    format!("A block does not mix {other} and {kind} lines"),
                ));
            }
            Some(_) => {}
        }
    }
    None
}

/// The blocks of a library that declares what a line of one looks like. Only
/// the data is read, so no code of the library runs.
fn broken_blocks(graph: &[Module]) -> Vec<Value> {
    let mut found = vec![];
    let Some(entry) = graph.first() else {
        return found;
    };
    if !entry.source.contains("```") {
        return found;
    }
    visit(&entry.stmts, &mut |item| {
        let Item::Expr(expr) = item else { return };
        let E::Fence { label, body, .. } = &expr.kind else {
            return;
        };
        let Some(&id) = entry.imports.get(label.as_str()) else {
            return;
        };
        if let Some((line, message)) = broken_line(&line_rules(&graph[id]), body) {
            found.push(json!({
                "code":"KS_BAD_BLOCK","severity":"warning",
                "message":format!("Line {line} of this {label} block: {message}"),
                "start":expr.start,"end":expr.end
            }));
        }
    });
    found
}

/// The two mistakes of a ```` ```csv ```` or ```` ```yaml ```` block that no
/// reader accepts. The rest is the library's to find, when the program runs.
fn broken_tables(entry: &Module) -> Vec<Value> {
    let mut found = vec![];
    let source: &str = &entry.source;
    if !source.contains("```csv") && !source.contains("```yaml") {
        return found;
    }
    visit(&entry.stmts, &mut |item| {
        let Item::Expr(expr) = item else { return };
        let E::Fence { label, body, .. } = &expr.kind else {
            return;
        };
        if entry.imports.contains_key(label.as_str()) {
            return;
        }
        let (code, message) = match label.as_str() {
            // Quotes come in pairs: around a field, and doubled inside one.
            "csv" if body.matches('"').count() % 2 == 1 => (
                "KS_BAD_CSV",
                "This csv block has a quote with no partner".to_owned(),
            ),
            "yaml" => match tab_indented(body) {
                Some(line) => (
                    "KS_BAD_YAML",
                    format!("Line {line} of this yaml block is indented with a tab"),
                ),
                None => return,
            },
            _ => return,
        };
        found.push(json!({
            "code":code,"severity":"warning","message":message,
            "start":expr.start,"end":expr.end
        }));
    });
    found
}

/// The first line that opens an entry after a tab. Quoted text, brackets and
/// block text can hold such a line rightly, so a block with any is left alone.
fn tab_indented(body: &str) -> Option<usize> {
    if body.contains(['"', '\'', '[', '{', '|', '>']) {
        return None;
    }
    let entry = |text: &str| text.starts_with("- ") || text.contains(": ") || text.ends_with(':');
    let first = body
        .lines()
        .map(str::trim)
        .find(|text| !text.is_empty() && !text.starts_with('#') && *text != "---")?;
    if !entry(first) {
        return None;
    }
    body.lines().enumerate().find_map(|(at, line)| {
        let text = line.trim_start();
        let indent = &line[..line.len() - text.len()];
        (indent.contains('\t') && entry(text.trim_end())).then_some(at + 1)
    })
}
