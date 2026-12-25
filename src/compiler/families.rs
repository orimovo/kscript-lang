//! `error FileNotFound extends IO`: a child holds its parent's fields, a
//! `catch` of a name takes every error below it, and a child without a status
//! answers a visitor with its parent's.
use super::*;

/// The names that a parent may have without a declaration, and the status that
/// a web visitor gets for each.
pub(crate) const PARENTS: &[(&str, Option<i64>)] = &[
    ("BadRequest", Some(400)),
    ("Conflict", Some(409)),
    ("IO", None),
    ("Index", None),
    ("Math", None),
    ("NotFound", Some(404)),
    ("TooManyRequests", Some(429)),
    ("Type", None),
    ("Unauthorized", Some(401)),
    ("Unavailable", Some(503)),
    ("Validation", Some(422)),
];

/// The error's own name at run time: `alias.Name` is `Name`.
fn short(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

impl<'a> Context<'a> {
    /// The names above the error `id`, the nearest first. An error has one
    /// parent, and a circle ends at the length no family has.
    fn parents(&self, id: usize) -> Vec<&'a str> {
        let (mut found, mut at) = (vec![], Some(id));
        while let Some(id) = at {
            let Some(parent) = self.declarations[id].with.first() else {
                break;
            };
            at = self.lookup(self.owner_of(id), parent);
            found.push(short(parent));
            if found.len() > 32 {
                break;
            }
        }
        found
    }

    /// The status a child without one answers with: that of the nearest error
    /// above it that says one, else of the name at the top.
    pub(super) fn inherited_status(&self, id: usize) -> (Option<i64>, bool) {
        let mut at = id;
        for _ in 0..32 {
            let Some(parent) = self.declarations[at].with.first() else {
                break;
            };
            let Some(next) = self.lookup(self.owner_of(at), parent) else {
                let known = PARENTS.iter().find(|p| p.0 == short(parent));
                return (known.and_then(|p| p.1), false);
            };
            let rule = &self.program.rules[next];
            if rule.min.is_some() {
                return (rule.min, rule.one_of);
            }
            at = next;
        }
        (None, false)
    }

    /// The errors below one of `names`, each with its type. A name that two
    /// modules declare has no one type to check it by.
    pub(super) fn checked_below(&self, names: &str) -> Vec<(&'a str, usize)> {
        let below = self.below(names);
        let declared = |name: &str| {
            let ids = 0..self.declarations.len();
            let mut ids = ids.filter(|&id| {
                let decl = self.declarations[id];
                decl.error && decl.name == name
            });
            ids.next().filter(|_| ids.next().is_none())
        };
        let typed = below
            .into_iter()
            .filter_map(|name| Some((name, declared(name)?)));
        typed.collect()
    }

    /// The names of the errors below one of `names`.
    pub(super) fn below(&self, names: &str) -> Vec<&'a str> {
        let named = |parent: &&str| names.split('|').any(|name| short(name) == *parent);
        let mut found = vec![];
        for (id, decl) in self.declarations.iter().enumerate() {
            if decl.error && !decl.with.is_empty() && self.parents(id).iter().any(named) {
                found.push(decl.name.as_str());
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }
}

impl Compiler<'_, '_> {
    /// What a `catch` of `kind` takes: the names it says and every child.
    pub(super) fn family(&self, kind: &str) -> String {
        let mut all = kind.to_owned();
        for child in self.cx.below(kind) {
            all.push('|');
            all.push_str(child);
        }
        all
    }
}
