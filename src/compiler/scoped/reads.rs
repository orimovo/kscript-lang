//! `post("/repos", store)->reads(RepoApi)`: the JSON body of a route arrives
//! under the keys of a `json` mapping, `->reads([RepoApi])` a list of them. Only the check of the body changes, so
//! a form keeps its field names. Host builds only.
use super::*;
use crate::compiler::mappings::Named;

/// `inputList(self): list?`: the items of a JSON list in the body.
pub(super) const LIST_INPUT: &str = "inputList";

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
            [] => {
                return Err(err(
                    "KS_MISSING",
                    at,
                    text!("Expected the name of a JSON mapping"),
                ));
            }
            [_, second, ..] => {
                let at = (second.start, second.end);
                return Err(err("KS_ARGUMENT", at, "reads takes one mapping"));
            }
        };
        let mapping = self.json_mapping(arg)?;
        let fields = |m: &Named| &self.cx.program.rules[m.id].fields;
        let many = mapping.as_ref().filter(|m| m.list);
        let many = many.and_then(|m| Some(format!("{}[]", fields(m).get("#json")?)));
        // The other form of the argument would fit, or the mapping is wrong.
        let mut hint = None;
        let body = handler
            .and_then(|handler| self.declared_function(handler))
            .and_then(|(owner, id)| {
                let params = &self.cx.functions[id - 1].1.params;
                let kind = |p: &crate::syntax::Param| self.cx.resolve(owner, &p.ty);
                let one = params.iter().find(|p| self.bodied(c, owner, p));
                let Some(wanted) = &many else {
                    let list = params.iter().any(|p| item_rule(&kind(p)).is_some());
                    hint = list
                        .then_some("A list is read with the mapping in brackets: reads([Name])");
                    return one.map(kind);
                };
                let lists = || params.iter().filter(|p| item_rule(&kind(p)).is_some());
                hint = match (one, lists().next()) {
                    (_, Some(_)) => Some(text!("The mapping is for another type")),
                    (Some(_), _) => {
                        Some("One value is read with the mapping without brackets: reads(Name)")
                    }
                    _ => None,
                };
                let same = |p: &&_| kind(p).trim_end_matches('?') == wanted;
                lists().find(same).map(kind)
            });
        let body = match (body, hint) {
            (Some(body), _) => body,
            (None, Some(hint)) => return Err(err("KS_TYPE", span(arg), hint)),
            _ => {
                let text =
                    "This route reads no body. Give the handler a parameter of the mapped struct";
                return Err(err("KS_ROUTE_PARAM", at, text));
            }
        };
        // Without this hook a form would be read by the keys of the JSON.
        if self.form_hook(c)?.is_none() {
            let text = "This library cannot tell a form from JSON: it exports no form(self)";
            return Err(err("KS_SIGNATURE", at, text));
        }
        let id = match mapping {
            Some(mapping) if !mapping.list => mapping.id,
            Some(mapping) => {
                self.listed_body(c, &body, at)?;
                return Ok(Some(format!("#{}[]", mapping.id)));
            }
            _ => {
                return Err(err(
                    "KS_TYPE",
                    span(arg),
                    text!("Expected the name of a JSON mapping"),
                ));
            }
        };
        match self.cx.program.rules[id].fields.get("#json") {
            Some(target) if body.trim_end_matches('?') == target => Ok(Some(format!("#{id}"))),
            _ => Err(err(
                "KS_TYPE",
                span(arg),
                text!("The mapping is for another type"),
            )),
        }
    }

    /// What a list of `->reads([Name])` needs: a library that reads one, and a
    /// struct whose lines need no question for each item.
    fn listed_body(&self, c: &Contract, body: &str, at: Span) -> Result<()> {
        if !self.exported(c.owner, LIST_INPUT) {
            let text = "This library reads no list: it exports no inputList(self)";
            return Err(err("KS_SIGNATURE", at, text));
        }
        let Some(id) = item_rule(body) else {
            return Ok(());
        };
        if self.cx.asks_inside(id) || !self.cx.questions(id)?.is_empty() {
            let text = "The database checks of a struct are for one body, not for a list of them";
            return Err(err("KS_TYPE", at, text));
        }
        Ok(())
    }

    /// Whether `ty` is the list that `->reads([Name])` of this leaf fills.
    pub(super) fn listed(&self, c: &Contract, ty: &str) -> bool {
        let id = c.reads.as_deref().and_then(item_rule);
        let target = id.and_then(|id| self.cx.program.rules[id].fields.get("#json"));
        target.is_some_and(|target| ty.trim_end_matches('?').strip_suffix("[]") == Some(&**target))
    }
}
