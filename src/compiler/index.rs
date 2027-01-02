//! `routes.url(bookPage, id: 7)` and `ctx->redirect(bookPage, id: 7)` for a
//! library with a program index (F12).
//! Labels that are not parameters become the final `values: map` argument.
//! For a literal name, every `:param` segment of its index entry must be given.
use super::*;

impl Compiler<'_, '_> {
    pub(super) fn index_values(
        &self,
        owner: usize,
        id: usize,
        args: &[Arg],
    ) -> Result<Option<Vec<Arg>>> {
        let f = self.cx.functions[id - 1].1;
        let module = &self.cx.modules[owner];
        let Some(kind) = crate::modules::index::contract(module) else {
            return Ok(None);
        };
        // A `self` method such as `ctx->redirect(bookPage, id: 7)` takes the
        // name after its receiver.
        let at = usize::from(f.params.first().is_some_and(|p| p.name == "self"));
        if f.params.get(at).is_none_or(|p| p.ty != kind)
            || f.params
                .last()
                .is_none_or(|p| p.name != "values" || p.ty != "map")
        {
            return Ok(None);
        }
        let known = |label: &str| f.params.iter().any(|p| p.name == label);
        let (mut kept, extra): (Vec<Arg>, Vec<Arg>) = args
            .iter()
            .cloned()
            .partition(|a| a.label.as_deref().is_none_or(known));
        if let (Some(first), Some(last)) = (extra.first(), extra.last()) {
            let at = (first.start, last.end);
            if kept.iter().any(|a| a.label.as_deref() == Some("values")) {
                return Err(err(
                    "KS_ARGUMENT",
                    at,
                    text!("Pass values as a map or as labels, not both"),
                ));
            }
            let fields = extra
                .into_iter()
                .map(|a| (a.label.unwrap(), a.value))
                .collect();
            kept.push(Arg {
                label: Some("values".into()),
                value: Expr {
                    kind: E::Map(fields, vec![]),
                    start: at.0,
                    end: at.1,
                },
                start: at.0,
                end: at.1,
            });
        }
        let first = &f.params[at].name;
        let word = kept
            .iter()
            .find(|a| a.label.as_ref().is_none_or(|l| l == first));
        let values = kept.iter().find(|a| a.label.as_deref() == Some("values"));
        let given: Option<Vec<&str>> = match values.map(|a| &a.value.kind) {
            None => Some(vec![]),
            Some(E::Map(fields, _)) => Some(fields.iter().map(|(k, _)| k.as_str()).collect()),
            Some(_) => None,
        };
        if let (Some(a), Some(given)) = (word, given)
            && let E::Name(w) = &a.value.kind
            && !self.bound_word(w)
            && let Some(parts) = index_entry(module, w)
            && parts
                .split(['\n', '/'])
                .filter_map(|s| s.strip_prefix(':'))
                .any(|p| !given.contains(&p.trim_end_matches('*')))
        {
            return Err(err(
                "KS_ROUTE_PARAM",
                (a.start, a.end),
                text!("Missing a path parameter"),
            ));
        }
        Ok(Some(kept))
    }
}

/// The literal arguments the link pass recorded for `word`.
fn index_entry<'a>(module: &'a crate::modules::Module, word: &str) -> Option<&'a str> {
    module.stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Fn(f) if f.export && f.name == "index" => {
            match &f.body[crate::syntax::prefix_count(f)..] {
                [
                    Stmt {
                        kind:
                            S::Return(Some(Expr {
                                kind: E::Map(entries, _),
                                ..
                            })),
                        ..
                    },
                ] => match &entries.iter().find(|(k, _)| k == word)?.1.kind {
                    E::Str(args) => Some(args.as_str()),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    })
}
