//! `error SeatTaken(status: 409, exposed) { seat: string }`: what a web
//! visitor gets when a handler throws it.
use super::{Expr, Parser, Result, diagnostic_at};

/// The brackets after the name: the status as the one entry of `choices`, and
/// whether the message and fields may be sent.
pub(super) fn answer(p: &mut Parser<'_>) -> Result<(Vec<Expr>, bool)> {
    let open = p.peek();
    let (mut status, mut exposed) = (vec![], false);
    if p.text() != "(" {
        return Ok((status, exposed));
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
            "status" | "exposed" => return fail("KS_DUPLICATE", "Written twice"),
            _ => return fail("KS_LABEL", "An error takes status: and exposed"),
        }
        if !p.take(",") && p.text() != ")" {
            return Err(p.peek().error("Expected , or )"));
        }
    }
    p.need(")")?;
    if status.is_empty() {
        let text = "Name the HTTP status, as in status: 409";
        return Err(diagnostic_at("KS_MISSING", text, open.start, p.end()));
    }
    Ok((status, exposed))
}
