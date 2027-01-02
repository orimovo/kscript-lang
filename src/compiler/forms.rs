//! Functions of one name for several receiver types: `clamp` for `int` and for
//! `float`. Each has `self` first, no value can have both of their types as its
//! static type or be of one and given where the other is asked, and the type of
//! the receiver, as `check` knows it, chooses one. Nothing is chosen when the
//! program runs.
use super::*;

/// A function that is one of several of its name: its file and name, the
/// receiver it takes, as a built-in type's name, `#id` of a struct or `~id` of
/// an interface, each with `?` where it is optional, and its number. A list, as few files have any.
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

/// Why two receivers cannot each have a form of one name, if they cannot.
pub(super) fn clash(a: &str, b: &str) -> Option<&'static str> {
    let (a, b) = (a.trim_end_matches('?'), b.trim_end_matches('?'));
    let interface = |r: &str| r.starts_with('~');
    let declared = |r: &str| r.starts_with(['~', '#']);
    if a == b || interface(a) && interface(b) {
        return Some(text!("Duplicate or reserved function"));
    }
    (interface(a) && declared(b) || interface(b) && declared(a))
        .then(|| text!("A struct and an interface cannot each have a form of one name yet"))
}

/// What the editor knows a form by, beside its name.
#[cfg(feature = "lsp")]
pub(crate) fn editor_name(name: &str, receiver: &str) -> String {
    format!("{name}\0{receiver}")
}

impl<'a> Context<'a> {
    /// What `function` takes as `self`, where it can be told from another
    /// receiver: one of the built-in types above, a struct or an interface.
    pub(super) fn form_receiver(&self, owner: usize, function: &Function) -> Option<String> {
        let first = function.params.first().filter(|p| p.name == "self")?;
        if first.optional || first.default.is_some() || first.group.is_some() {
            return None;
        }
        let core = first.ty.strip_suffix('?').unwrap_or(&first.ty);
        if APART.contains(&core) {
            return Some(first.ty.clone());
        }
        let checked = self.checked_type(owner, core, (first.start, first.end));
        let id = rule_id(&checked.ok()?).filter(|_| !core.contains(['?', '|', '[', '<']))?;
        let named = match self.is_struct(id) {
            true => '#',
            false if self.declarations.get(id)?.structural => '~',
            false => return None,
        };
        Some(format!("{named}{id}{}", &first.ty[core.len()..]))
    }

    /// A struct of a file, made on no other type.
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
        let core = t.strip_suffix('?').unwrap_or(t);
        let of = match rule_id(core).filter(|_| !core.ends_with(']')) {
            Some(id) if self.is_struct(id) => format!("#{id}"),
            Some(id) if self.declarations.get(id).is_some_and(|d| d.structural) => {
                format!("~{id}")
            }
            _ => self.underlying(core).into_owned(),
        };
        of + &t[core.len()..]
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
        let optional = wanted.ends_with('?');
        let of = |takes: &dyn Fn(&str) -> bool| {
            let mut all = self.forms.iter();
            all.find(|f| f.file == owner && f.name == name && takes(&f.receiver))
        };
        // Its own type, then the same that also takes null. A struct can be
        // given where an interface is asked, and one name has one such form for
        // it at most.
        let found = of(&|r| r == wanted)
            .or_else(|| of(&|r| !optional && r.strip_suffix('?') == Some(&wanted)))
            .or_else(|| {
                of(&|r| {
                    wanted.starts_with('#') && r.starts_with('~') && (!optional || r.ends_with('?'))
                })
            });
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
            forms.push(self.spell_kind(&form.receiver.replace('~', "#")));
        }
        let forms = forms.join(", ");
        let said = if t == "null" {
            format!(
                "null does not say which form of {name} to call, of {forms}. Give the value its type"
            )
        } else if matches!(t.trim_end_matches('?'), "any" | "unknown") {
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
