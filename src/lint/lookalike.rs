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

/// Mistakes of a ```` ```csv ```` or ```` ```yaml ```` block that KScript's
/// readers refuse however they are asked. What depends on a setting of theirs
/// is left to the run.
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
            "csv" => match csv_fault(body) {
                Some(fault) => ("KS_BAD_CSV", fault),
                None => return,
            },
            "yaml" => match yaml_fault(body) {
                Some(fault) => ("KS_BAD_YAML", fault),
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

/// Whatever the separator is: it is never a letter or a digit.
fn csv_fault(body: &str) -> Option<String> {
    // Quotes come in pairs: around a field, and doubled inside one.
    if body.matches('"').count() % 2 == 1 {
        return Some("This csv block has a quote with no partner".to_owned());
    }
    let mut chars = body.chars().peekable();
    let (mut line, mut quoted, mut before) = (1, false, '\n');
    while let Some(c) = chars.next() {
        let word = |c: &char| c.is_alphanumeric();
        match c {
            '"' if !quoted => {
                if word(&before) {
                    return Some(format!(
                        "Line {line} of this csv block has a quote inside a field that does not start with one"
                    ));
                }
                quoted = true;
            }
            '"' if chars.next_if_eq(&'"').is_some() => {}
            '"' => {
                quoted = false;
                if chars.peek().is_some_and(word) {
                    return Some(format!(
                        "Line {line} of this csv block has text after a closing quote"
                    ));
                }
            }
            '\n' => line += 1,
            '\t' | '\r' => {}
            c if c.is_ascii_control() => {
                return Some(format!(
                    "Line {line} of this csv block has a control character"
                ));
            }
            _ => {}
        }
        before = c;
    }
    None
}

fn yaml_fault(body: &str) -> Option<String> {
    if let Some(line) = tab_indented(body) {
        return Some(format!(
            "Line {line} of this yaml block is indented with a tab"
        ));
    }
    unclosed(body).or_else(|| repeated(body))
}

/// A value that opens a list or a map and that no line closes. Quoted and block
/// text can hold a bracket rightly, so a block with either is left alone.
fn unclosed(body: &str) -> Option<String> {
    if body.contains(['"', '\'', '|', '>', '#']) {
        return None;
    }
    let mut open: Vec<(usize, char)> = vec![];
    for (at, text) in body.lines().enumerate() {
        let mut rest = text.trim_start();
        while let Some(item) = rest.strip_prefix("- ") {
            rest = item.trim_start();
        }
        let value = match rest.split_once(": ") {
            // Inside an open list every line is its content.
            Some((_, value)) if open.is_empty() && !rest.starts_with(['[', '{']) => value,
            _ => rest,
        };
        if open.is_empty() && !value.trim_start().starts_with(['[', '{']) {
            continue;
        }
        for c in value.chars() {
            match c {
                '[' | '{' => open.push((at + 1, c)),
                ']' | '}' => {
                    open.pop();
                }
                _ => {}
            }
        }
    }
    open.first().map(|(line, bracket)| {
        format!("Line {line} of this yaml block opens a {bracket} that is never closed")
    })
}

/// A key that stands twice in one map, or a second `: ` in plain text. Only a
/// block of plain entries is read: any mark that could change what a line is
/// leaves it alone.
fn repeated(body: &str) -> Option<String> {
    if body.contains(['"', '\'', '[', '{', '|', '>', '&', '*', '!', '?', '\t']) {
        return None;
    }
    // The keys of each map that is open, by the column where they start.
    let mut maps: Vec<(usize, Vec<&str>)> = vec![];
    for (at, text) in body.lines().enumerate() {
        let line = at + 1;
        let mut rest = text.trim_start_matches(' ');
        let mut column = text.len() - rest.len();
        rest = rest.split(" #").next().unwrap_or_default().trim_end();
        if rest.is_empty() || rest.starts_with('#') {
            continue;
        }
        if rest == "---" || rest == "..." {
            maps.clear();
            continue;
        }
        // Each item of a list starts a map of its own.
        while let Some(item) = rest.strip_prefix("- ") {
            column += 2;
            rest = item;
            maps.retain(|(start, _)| *start < column);
        }
        let entry = rest
            .split_once(": ")
            .or_else(|| rest.strip_suffix(':').map(|key| (key, "")));
        let Some((key, value)) = entry else {
            continue;
        };
        if value.contains(": ") || value.ends_with(':') {
            return Some(format!(
                "Line {line} of this yaml block has a second colon in plain text. Put it in quotes"
            ));
        }
        maps.retain(|(start, _)| *start <= column);
        if maps.last().is_none_or(|(start, _)| *start < column) {
            maps.push((column, vec![]));
        }
        let keys = &mut maps.last_mut()?.1;
        if keys.contains(&key) {
            return Some(format!(
                "Line {line} of this yaml block repeats the key {key}"
            ));
        }
        keys.push(key);
    }
    None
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
