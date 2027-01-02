//! `error SeatTaken(status: 409, exposed) { seat: string }`: what a web
//! visitor gets when a handler throws it. `message:` and `field: T = value`
//! are what a `throw` of the name may leave out.
use super::{E, Expr, Parser, Result, diagnostic_at};

/// The status as the one entry of `choices`, whether the message and fields may
/// be sent, and the message.
type Answer = (Vec<Expr>, bool, Vec<(String, Expr)>);

/// The brackets after the name.
pub(super) fn answer(p: &mut Parser<'_>) -> Result<Answer> {
    let open = p.peek();
    let (mut status, mut exposed, mut defaults) = (vec![], false, vec![]);
    if p.text() != "(" {
        return Ok((status, exposed, defaults));
    }
    p.tokens[p.at].left = true;
    p.bump();
    while !matches!(p.text(), ")" | "") {
        let word = p.peek();
        let fail = |code, text| Err(diagnostic_at(code, text, word.start, word.end));
        let label = p.name()?;
        match label.as_str() {
            "status" if status.is_empty() => {
                p.need(":")?;
                status.push(p.expr(0)?);
            }
            "exposed" if !exposed => exposed = true,
            "message" if defaults.is_empty() => {
                p.need(":")?;
                defaults.push((label, default(p)?));
            }
            "status" | "exposed" | "message" => return fail("KS_DUPLICATE", "Written twice"),
            _ => {
                return fail(
                    "KS_LABEL",
                    text!("An error takes status:, message: and exposed"),
                );
            }
        }
        if !p.take(",") && p.text() != ")" {
            return Err(p.peek().error("Expected , or )"));
        }
    }
    p.need(")")?;
    if status.is_empty() && (exposed || defaults.is_empty()) {
        let text = text!("Name the HTTP status, as in status: 409");
        return Err(diagnostic_at("KS_MISSING", text, open.start, p.end()));
    }
    Ok((status, exposed, defaults))
}

/// A value written out, so that a `throw` in another file means the same.
pub(super) fn default(p: &mut Parser<'_>) -> Result<Expr> {
    let value = p.expr(0)?;
    let written = match &value.kind {
        E::Int(_) | E::Float(_) | E::Str(_) | E::Bool(_) | E::Null => true,
        E::List(items) => items.is_empty(),
        E::Map(items, _) => items.is_empty(),
        _ => false,
    };
    if !written {
        let text = text!("A default of an error is a value written out, such as 0 or \"none\"");
        return Err(diagnostic_at("KS_CONST", text, value.start, value.end));
    }
    Ok(value)
}
