//! `type AnyMember = UsaMember | GbMember`: one of several structs.
use super::{Lexer, Parser, Refinement, Result};

/// The declaration's `base`. Its members are `#Name` and the type as written:
/// no field is ever called that, so a member never reads as one.
pub(crate) const UNION: &str = "union";
const MOST: usize = 32;

pub(super) fn members(p: &mut Parser<'_>, name: String, export: bool) -> Result<Refinement> {
    let mut members: Vec<(String, String)> = vec![];
    loop {
        let at = p.peek();
        let mut ty = p.name()?;
        while p.text() == "." && !p.peek().newline {
            p.join();
            ty = format!("{ty}.{}", p.name()?);
        }
        let end = p.peek();
        if !end.newline && matches!(end.text, "<" | "?" | "[" | "." | "with") {
            return Err(end.error(text!("A union joins struct names only")));
        }
        if members.len() >= MOST {
            return Err(at.error(text!("Too many structs in a union")));
        }
        members.push((format!("#{ty}"), ty));
        if !p.take("|") {
            break;
        }
    }
    if members.len() < 2 {
        return Err(p.peek().error(text!("Expected | and another struct")));
    }
    Ok(Refinement {
        export,
        name,
        base: UNION.into(),
        members,
        ..Refinement::default()
    })
}

/// Where `type X = A | B` writes its member number `index`.
pub(crate) fn union_member(declaration: &str, index: usize) -> Option<(usize, usize)> {
    let mut lexer = Lexer::new(declaration, 0);
    let mut part = None;
    let mut found: Option<(usize, usize)> = None;
    while let Ok(token) = lexer.next(0) {
        let end = token.start + token.text.len();
        match token.text {
            "" => break,
            "=" if part.is_none() => part = Some(0),
            "|" => part = part.map(|part| part + 1),
            _ if part == Some(index) && !token.text.starts_with('/') => {
                found = Some((found.map_or(token.start, |found| found.0), end));
            }
            _ => {}
        }
    }
    found
}
