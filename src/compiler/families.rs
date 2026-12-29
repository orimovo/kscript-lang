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

    /// The declared errors below the declared error `id`.
    pub(super) fn descendants(&self, id: usize) -> Vec<usize> {
        let above = |mut at: usize| {
            for _ in 0..32 {
                let Some(parent) = self.declarations[at].with.first() else {
                    break;
                };
                match self.lookup(self.owner_of(at), parent) {
                    Some(next) if next == id => return true,
                    Some(next) => at = next,
                    None => break,
                }
            }
            false
        };
        (0..self.declarations.len())
            .filter(|&child| child != id && self.declarations[child].error && above(child))
            .collect()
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
        // A program's own error of such a name is no part of the built-in family.
        if names.split('|').any(|name| name == "IO") {
            let own = |name: &str| self.declarations.iter().any(|d| d.error && d.name == name);
            found.extend(crate::faults::FILES.into_iter().filter(|name| !own(name)));
        }
        crate::maps::sort(&mut found);
        found.dedup();
        found
    }
}

impl Compiler<'_, '_> {
    /// The declaration that a part of a `catch` names, where this file sees one.
    pub(super) fn named_error(&self, part: &str) -> Option<usize> {
        let id = self.cx.lookup(self.module, part)?;
        self.cx.declarations[id].error.then_some(id)
    }

    /// Jump past a `catch` of `kind` unless it takes the error in `slot`. A
    /// name that a declaration stands behind takes that error and its
    /// children, never another of the same name. A value that no declaration
    /// made, such as one from JSON, has only its name to go by.
    pub(super) fn filter_kind(&mut self, slot: usize, kind: &str) -> usize {
        let field = self.key("type");
        let equal = self.key("==");
        let mut taken = vec![];
        for part in kind.split('|') {
            let (names, ids) = match self.named_error(part) {
                Some(id) => {
                    let mut ids = vec![id];
                    ids.extend(self.cx.descendants(id));
                    let mut names: Vec<_> = ids
                        .iter()
                        .map(|&id| self.cx.declarations[id].name.as_str())
                        .collect();
                    crate::maps::sort(&mut names);
                    names.dedup();
                    (names, ids)
                }
                None => {
                    let name = part.rsplit('.').next().unwrap_or(part);
                    let mut names = vec![name];
                    names.extend(self.cx.below(name));
                    (names, vec![])
                }
            };
            let named = self.any_of(&names, |compiler, name| {
                let word = compiler.key(name);
                compiler.emit(Op::LocalField(slot as u32, field as u32, false));
                compiler.emit(Op::String(word));
                compiler.emit(Op::Binary(equal));
            });
            let mut next = vec![named];
            if !ids.is_empty() {
                let marks: Vec<i64> = std::iter::once(0)
                    .chain(ids.iter().map(|&id| id as i64 + 1))
                    .collect();
                next.push(self.any_of(&marks, |compiler, &mark| {
                    compiler.emit(Op::Load(slot));
                    compiler.emit(Op::Mark);
                    compiler.emit(Op::Int(mark));
                    compiler.emit(Op::Binary(equal));
                }));
            }
            taken.push(self.emit(Op::Jump(0)));
            for jump in next {
                self.patch(jump);
            }
        }
        let skip = self.emit(Op::Jump(0));
        for jump in taken {
            self.patch(jump);
        }
        skip
    }

    /// Jump on unless one of the tests that `test` writes for `items` holds.
    fn any_of<T>(&mut self, items: &[T], mut test: impl FnMut(&mut Self, &T)) -> usize {
        let mut found = vec![];
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                found.push(self.emit(Op::KeepTrue(0)));
            }
            test(self, item);
        }
        for jump in found {
            self.patch(jump);
        }
        self.emit(Op::BranchFalse(0))
    }
}
