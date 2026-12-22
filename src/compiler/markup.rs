//! The compiler's side of a `view` whose library exports `sealed type Html`.
//! Only view lowering builds [`crate::syntax::E::Markup`]: the parser cannot
//! spell it, so this is the one place a string becomes another module's sealed
//! type, and only a string that the lowering put together.

use super::*;
use crate::syntax::Markup;

impl Compiler<'_, '_> {
    pub(super) fn markup(&mut self, kind: &Markup, alias: &str, value: &Expr) -> Result<String> {
        #[cfg(feature = "host")]
        if matches!(kind, Markup::Input) {
            return self.posted(alias, value);
        }
        let html = self
            .cx
            .checked_type(self.module, &format!("{alias}.Html"), self.at)?;
        let at = span(value);
        let Some(sealed) = rule_id(&html).filter(|&id| self.cx.sealed(id)) else {
            return Err(sealed_error(at));
        };
        let actual = self.expr(value)?;
        // Anything else would show the token as text.
        #[cfg(feature = "host")]
        if matches!(kind, Markup::Fields) {
            return if actual == html {
                Ok("string".into())
            } else {
                Err(err(
                    "KS_SIGNATURE",
                    at,
                    "on:submit needs fields(key: Key) to return the view library's Html",
                ))
            };
        }
        if matches!(kind, Markup::Seal) {
            return if actual == "string" && !self.copied {
                Ok(html)
            } else {
                Err(sealed_error(at))
            };
        }
        // Another view's `Html` is already markup, so only element text takes
        // it. `Html?` shows nothing when null.
        if rule_id(&actual) == Some(sealed) {
            if !matches!(kind, Markup::Text) {
                return Err(err("KS_TYPE", at, "Html belongs in element text"));
            }
            if actual.ends_with('?') {
                let jump = self.emit(Op::KeepValue(0));
                let empty = self.key("");
                self.emit(Op::String(empty));
                self.patch(jump);
            }
            return Ok("string".into());
        }
        let (name, literals) = match kind {
            Markup::Url(attribute, next) => ("escapeUrl", vec![attribute, next]),
            Markup::Path => ("escapePath", vec![]),
            _ => ("escapeValue", vec![]),
        };
        let owner = *self.cx.modules[self.module]
            .imports
            .get(alias)
            .ok_or_else(|| sealed_error(at))?;
        let signature = || {
            err(
                "KS_SIGNATURE",
                at,
                "A view library exports escapeValue(value: any), escapeUrl(value: any, attribute: string, next: string) and escapePath(value: any), each returning string",
            )
        };
        let id = *self.cx.names[owner].get(name).ok_or_else(signature)?;
        self.check_access(owner, id, at)?;
        let function = self.cx.functions[id - 1].1;
        let mut params = function.params.iter();
        let typed = function.params.len() == literals.len() + 1
            && function.generic.is_none()
            && function.result.as_deref() == Some("string")
            && params.next().is_some_and(|p| p.ty == "any")
            && params.all(|p| p.ty == "string");
        if !typed {
            return Err(signature());
        }
        for literal in &literals {
            let key = self.key(literal);
            self.emit(Op::String(key));
        }
        let layout = self.layout((0..=literals.len()).collect());
        self.emit(Op::Call(id, layout));
        Ok("string".into())
    }

    /// A form sends text. Canonical decimal text for an `int` input, or a type
    /// over one, becomes the number. Anything else stays as sent, so the typed
    /// boundary after this names the input that failed.
    #[cfg(feature = "host")]
    fn posted(&mut self, ty: &str, value: &Expr) -> Result<String> {
        let ty = self.cx.checked_type(self.module, ty, self.at)?;
        let plain = ty.trim_end_matches('?');
        let plain = plain.strip_prefix("hidden ").unwrap_or(plain);
        let base = rule_id(plain).map_or(plain, |id| self.cx.program.rules[id].base);
        self.expr(value)?;
        if base == "int" {
            let key = self.key("int");
            self.emit(Op::Parse(key));
            let read = self.emit(Op::KeepValue(0));
            self.expr(value)?;
            self.patch(read);
        }
        Ok("any".into())
    }
}
