//! `post("/repos", store)->reads(RepoApi)`: the JSON body of a route arrives
//! under the keys of a `json` mapping. Only the check of the body changes, so
//! a form keeps its field names. Host builds only.
use super::*;

impl Compiler<'_, '_> {
    /// Whether this modifier names a mapping. A library that has a modifier
    /// of that name keeps it.
    pub(super) fn is_reads(&self, c: &Contract, name: &str) -> bool {
        name == READS_MODIFIER
            && !self.exported(c.owner, "modifyReads")
            && !self.exported(c.owner, "guardReads")
    }

    /// The mapping that `->reads(Name)` of a leaf names, for its body type.
    pub(super) fn body_mapping(
        &self,
        c: &Contract,
        child: &Child,
        handler: Option<&Expr>,
    ) -> Result<Option<String>> {
        let mut found = child.modifiers.iter().filter(|m| self.is_reads(c, &m.name));
        let Some(modifier) = found.next() else {
            return Ok(None);
        };
        let name = |m: &crate::syntax::Modifier| (m.start, m.start + m.name.len());
        if let Some(second) = found.next() {
            let text = "A route reads its body through one mapping";
            return Err(err("KS_DUPLICATE", name(second), text));
        }
        let at = name(modifier);
        let arg = match modifier.args.as_slice() {
            [arg] if arg.label.is_none() => &arg.value,
            [arg] => {
                let at = (arg.start, arg.end);
                return Err(err("KS_LABEL", at, "The mapping is the one argument"));
            }
            [] => return Err(err("KS_MISSING", at, "Expected the name of a JSON mapping")),
            [_, second, ..] => {
                let at = (second.start, second.end);
                return Err(err("KS_ARGUMENT", at, "reads takes one mapping"));
            }
        };
        let body = handler
            .and_then(|handler| self.declared_function(handler))
            .and_then(|(owner, id)| {
                let mut params = self.cx.functions[id - 1].1.params.iter();
                let body = params.find(|p| self.bodied(c, owner, p))?;
                Some(self.cx.resolve(owner, &body.ty))
            });
        let Some(body) = body else {
            let text =
                "This route reads no body. Give the handler a parameter of the mapped struct";
            return Err(err("KS_ROUTE_PARAM", at, text));
        };
        // Without this hook a form would be read by the keys of the JSON.
        if self.form_hook(c)?.is_none() {
            let text = "This library cannot tell a form from JSON: it exports no form(self)";
            return Err(err("KS_SIGNATURE", at, text));
        }
        let id = match self.json_mapping(arg)? {
            Some(mapping) if !mapping.list => mapping.id,
            _ => {
                return Err(err(
                    "KS_TYPE",
                    span(arg),
                    "Expected the name of a JSON mapping",
                ));
            }
        };
        match self.cx.program.rules[id].fields.get("#json") {
            Some(target) if body.trim_end_matches('?') == target => Ok(Some(format!("#{id}"))),
            _ => Err(err("KS_TYPE", span(arg), "The mapping is for another type")),
        }
    }
}
