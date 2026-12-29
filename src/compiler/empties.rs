//! `= []` and `= {}` as the default of a field or a parameter. They
//! are constants. Anything else that is built from parts runs: `defaults`.
use super::*;

/// The value of an empty list or map as it is written.
pub(super) fn empty(e: &Expr) -> Option<Val> {
    match &e.kind {
        E::List(items) if items.is_empty() => Some(Val::List(crate::gc::Shared::new(vec![]))),
        E::Map(items, _) if items.is_empty() => {
            Some(Val::Map(crate::gc::Shared::new(Default::default())))
        }
        _ => None,
    }
}

impl Context<'_> {
    /// `value` for a slot of the type `expected`. A `{}` is a map and never a
    /// struct whose fields all have a default.
    pub(super) fn empty_default(
        &self,
        value: Val,
        expected: &str,
    ) -> std::result::Result<Val, String> {
        let base = self.underlying(expected);
        let base = base.trim_end_matches('?');
        let decl = rule_id(expected).and_then(|id| self.declarations.get(id));
        let record = decl.is_some_and(|d| d.base == "interface");
        let fits = match value {
            _ if base == "any" => true,
            Val::List(_) => base == "list" || base.ends_with("[]"),
            _ => (base == "map" || crate::refinement::entry(base).is_some()) && !record,
        };
        if fits {
            Ok(value)
        } else {
            Err("KS_TYPE".into())
        }
    }
}
