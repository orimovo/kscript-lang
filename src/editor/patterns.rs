//! What a match of a pattern offers: its fields, and the names of the groups
//! after `.groups.`.
use super::*;

/// The pattern that decides what `name` holds: a match, or an item of
/// `findAll`. The last binding of the name wins, as when it runs.
fn pattern_of<'a>(tokens: &[&'a str], name: &str) -> Option<&'a str> {
    let literal = |at: usize| {
        let text = *tokens.get(at)?;
        if text.len() > 2 && text.starts_with('/') {
            return Some(text);
        }
        let bound = |t: &[&str]| matches!(t, ["let" | "const", n, "=", _] if *n == text);
        let found = tokens.windows(4).rev().find(|t| bound(t))?[3];
        (found.len() > 2 && found.starts_with('/')).then_some(found)
    };
    let call = |at: usize, names: &[&str]| match tokens.get(at..at + 3)? {
        ["->", call, "("] if names.contains(call) => literal(at + 3),
        _ => None,
    };
    let at = tokens.iter().rposition(|t| *t == name);
    let mut places = (0..at?).rev().filter(|&at| tokens[at] == name);
    let at = places.find(|&at| {
        let before = at.checked_sub(1).map(|i| tokens[i]);
        let next = tokens.get(at + 1).copied();
        matches!(before, Some("let" | "const" | "var" | "for"))
            || matches!((before, next), (Some("(" | ","), Some(":")))
            || matches!((before, next), (Some("("), Some(")"))) && at > 1 && tokens[at - 2] == "fn"
    })?;
    match tokens[at - 1] {
        bind @ ("let" | "const" | "for") => {
            let method = if bind == "for" { "findAll" } else { "find" };
            let ends = |t: &&str| matches!(*t, "let" | "const" | "var" | "for" | "fn" | ";" | "{");
            let end = tokens[at..].iter().position(|t| ends(&t));
            let end = end.unwrap_or(tokens.len() - at);
            let place = (at..at + end).find(|&at| call(at, &[method]).is_some())?;
            // What is read from the match is another value.
            let read = matches!(
                tokens.get(place + 5),
                Some(&("." | "?." | "->" | "[" | "??"))
            );
            (!read).then(|| call(place, &[method])).flatten()
        }
        "(" => {
            let from = tokens[..at]
                .iter()
                .rposition(|t| matches!(*t, ";" | "{" | "}"));
            let mut places = (from.unwrap_or(0)..at).rev();
            places.find_map(|at| call(at, &["replace", "findAll"]))
        }
        _ => None,
    }
}

/// The names to offer after `m.` or `m.groups.`, when `m` is a match.
pub(super) fn names(tokens: &[&str]) -> Option<Vec<String>> {
    let (rest, last) = match tokens {
        [rest @ .., "." | "?."] => rest.split_last().map(|(last, rest)| (rest, *last))?,
        _ => return None,
    };
    if last == "groups"
        && let [.., name, "." | "?."] = rest
    {
        let (pattern, flags) = syntax::pattern_parts(pattern_of(&rest[..rest.len() - 1], name)?)?;
        let regex = crate::regex::Regex::new(pattern, flags).ok()?;
        return Some(regex.names.into_iter().map(|(name, ..)| name).collect());
    }
    if matches!(rest.last(), Some(&("." | "?." | "->"))) {
        return None;
    }
    pattern_of(&tokens[..tokens.len() - 1], last)?;
    let fields = ["text", "start", "end", "groups", "captures"];
    Some(fields.map(str::to_owned).to_vec())
}
