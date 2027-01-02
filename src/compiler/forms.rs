//! Functions of one name for several receiver types: `clamp` for `int` and for
//! `float`. Each has `self` first, no value is of two of their types, and the
//! type of the receiver, as `check` knows it, chooses one. Nothing is chosen
//! when the program runs.
use super::*;

/// A function that is one of several of its name: its file and name, the
/// receiver it takes, as a built-in type's name or `#id` of a struct, and its
/// number. A list, as few files have any.
pub(super) struct Form<'a> {
    pub file: usize,
    pub name: &'a str,
    pub receiver: String,
    pub id: usize,
}

/// Built-in types of which no value is of two.
const APART: [&str; 10] = [
    "int", "float", "string", "bool", "date", "datetime", "duration", "money", "bytes", "ip",
];

/// What the editor knows a form by, beside its name.
#[cfg(feature = "lsp")]
pub(crate) fn editor_name(name: &str, receiver: &str) -> String {
    format!("{name}\0{receiver}")
}

impl<'a> Context<'a> {
    /// What `function` takes as `self`, where it can be told from every other
    /// receiver: one of the built-in types above, or a struct.
    pub(super) fn form_receiver(&self, owner: usize, function: &Function) -> Option<String> {
        let first = function.params.first().filter(|p| p.name == "self")?;
        if first.optional || first.default.is_some() || first.group.is_some() {
            return None;
        }
        if APART.contains(&first.ty.as_str()) {
            return Some(first.ty.clone());
        }
        let checked = self.checked_type(owner, &first.ty, (first.start, first.end));
        let id = rule_id(&checked.ok()?).filter(|_| !first.ty.contains(['?', '|', '[', '<']))?;
        self.is_struct(id).then(|| format!("#{id}"))
    }

    /// A struct of a file, made on no other type. An interface is not one: a
    /// value can be of it and of something else.
    fn is_struct(&self, id: usize) -> bool {
        let Some(decl) = self.declarations.get(id) else {
            return false;
        };
        if decl.structural || self.program.rules[id].fields.contains_key("#of") {
            return false;
        }
        let owner = self.owner_of(id);
        self.modules[owner]
            .stmts
            .iter()
            .any(|s| matches!(&s.kind, S::Fn(f) if f.name == decl.name))
    }

    /// The receiver of a value of type `t`, as a form names it.
    fn receiver_of(&self, t: &str) -> String {
        match rule_id(t).filter(|&id| self.is_struct(id)) {
            Some(id) if !t.ends_with(['?', ']']) => format!("#{id}"),
            _ => self.underlying(t).into_owned(),
        }
    }

    pub(super) fn has_forms(&self, owner: usize, name: &str) -> bool {
        self.forms.iter().any(|f| f.file == owner && f.name == name)
    }

    /// `None` where `name` of the file `owner` has one form. Else the one that
    /// takes a value of type `t`, if one does.
    pub(super) fn form(&self, owner: usize, name: &str, t: &str) -> Option<Option<usize>> {
        if !self.has_forms(owner, name) {
            return None;
        }
        let wanted = self.receiver_of(t);
        let found = self
            .forms
            .iter()
            .find(|f| f.file == owner && f.name == name && f.receiver == wanted);
        Some(found.map(|f| f.id))
    }

    /// Why no form of `name` takes a value of type `t`.
    pub(super) fn no_form(&self, owner: usize, name: &str, t: &str, at: Span) -> Value {
        let mut forms = vec![];
        for form in self
            .forms
            .iter()
            .filter(|f| f.file == owner && f.name == name)
        {
            forms.push(self.spell_kind(&form.receiver));
        }
        let forms = forms.join(", ");
        let said = if matches!(t.trim_end_matches('?'), "any" | "unknown") {
            format!(
                "{name} has a form for each of {forms}, and the type of this value is not known here; give it its type"
            )
        } else {
            let t = self.spell_kind(t);
            format!("No form of {name} takes {t}. Its forms take {forms}")
        };
        err("KS_TYPE", at, &said)
    }
}
