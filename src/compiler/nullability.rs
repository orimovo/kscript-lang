//! `T?` narrows to `T` while a null check is known to hold, and is rejected
//! wherever a value is used before that. A fact is a frame slot and a field
//! path. Values are immutable, so only assigning the root binding breaks one.
use super::*;
use crate::naming::{Item, visit};

pub(super) type Facts = maps::BTreeSet<(usize, String)>;

// Branches copy the facts, so their number bounds compile time. A fact left
// out only means the source has to check again.
const MOST: usize = 256;

/// Whether a value of this kind may be null. `any` is left unchecked.
pub(super) fn nullable(kind: &str) -> bool {
    !kind.split('|').any(|part| part.starts_with("any"))
        && kind
            .split('|')
            .any(|part| part == "null" || part.ends_with('?'))
}

pub(super) fn accepts_null(kind: &str) -> bool {
    kind.split('|')
        .any(|part| part.starts_with("any") || part == "null" || part.ends_with('?'))
}

pub(super) fn non_null(kind: &str) -> String {
    let parts: Vec<_> = kind
        .split('|')
        .filter(|part| *part != "null")
        .map(|part| part.trim_end_matches('?'))
        .collect();
    if parts.is_empty() {
        kind.into()
    } else {
        parts.join("|")
    }
}

pub(super) fn present(kind: &str, at: Span) -> Result<()> {
    if nullable(kind) {
        return Err(err(
            "KS_NULLABLE",
            at,
            text!("Value may be null. Check it against null or give a default with ??"),
        ));
    }
    Ok(())
}

/// Whether control never reaches the statement after this body.
pub(super) fn exits(body: &[Stmt]) -> bool {
    body.iter().any(|s| match &s.kind {
        S::Return(_)
        | S::Break
        | S::Continue
        | S::Expr(Expr {
            kind: E::Throw(_), ..
        }) => true,
        S::If(branches, no) => branches.iter().all(|(_, yes)| exits(yes)) && exits(no),
        S::Try(body, catches, cleanup) => {
            exits(cleanup) || (exits(body) && catches.iter().all(|c| exits(&c.body)))
        }
        _ => crate::naming::every_arm(s, exits),
    })
}

// The facts that hold on both of two paths.
pub(super) fn merge(all: &mut Option<Facts>, facts: &Facts) {
    match all {
        Some(all) => all.retain(|fact| facts.contains(fact)),
        None => *all = Some(facts.clone()),
    }
}

// The names a body assigns, at any depth. An element write cannot make its
// binding null, and every field below a writable one is already `any`.
// A bare `names->push(x)` keeps its binding present, so only the fields under
// it are in doubt. The flag tells the two apart.
pub(super) fn written(body: &[Stmt], takers: &HashSet<String>) -> HashSet<(String, bool)> {
    let mut names = HashSet::new();
    visit(body, &mut |item| {
        // A method that changes `this` also writes where its result is used.
        if let Item::Expr(Expr {
            kind: E::Method(receiver, method, ..),
            ..
        }) = item
            && takers.contains(method)
            && let E::Name(root) = &receiver.kind
        {
            names.insert((root.clone(), false));
        }
        let Item::Stmt(stmt) = item else { return };
        match &stmt.kind {
            S::Assign { name, path, .. } if path.is_empty() => {
                names.insert((name.clone(), true));
            }
            S::Expr(e) => {
                let mut updated = vec![];
                updates::may_update(e, &mut updated);
                names.extend(updated.into_iter().map(|name| (name.to_owned(), false)));
            }
            _ => {}
        }
    });
    names
}

impl Compiler<'_, '_> {
    // The binding and field path an expression reads, such as `book.author`.
    pub(super) fn path(&self, e: &Expr) -> Option<(usize, String)> {
        match &e.kind {
            E::Name(name) => self
                .scopes
                .iter()
                .rev()
                .find_map(|scope| scope.get(name))
                .map(|binding| (binding.slot, String::new())),
            E::Property(target, name, _, _) => {
                let (slot, mut path) = self.path(target)?;
                path.push('.');
                path.push_str(name);
                Some((slot, path))
            }
            _ => None,
        }
    }

    pub(super) fn narrowed(&self, fact: Option<(usize, String)>, kind: String) -> String {
        match fact {
            Some(fact) if self.facts.contains(&fact) => non_null(&kind),
            _ => kind,
        }
    }

    // What a test proves when it has the given result. A binding assigned
    // since `mark`, by a local function the test calls, proves nothing.
    pub(super) fn proves(&self, test: &Expr, truth: bool, mark: usize) -> Facts {
        let mut facts = self.implied(test, truth);
        facts.retain(|(slot, _)| !self.assigned[mark..].contains(slot));
        facts
    }

    fn implied(&self, test: &Expr, truth: bool) -> Facts {
        match &test.kind {
            E::Unary(op, x) if matches!(op.as_str(), "not" | "!") => self.implied(x, !truth),
            E::Binary(a, op, b) if matches!(op.as_str(), "and" | "&&" | "or" | "||") => {
                let mut left = self.implied(a, truth);
                let right = self.implied(b, truth);
                // A true `and` and a false `or` decide both operands.
                if matches!(op.as_str(), "and" | "&&") == truth {
                    left.extend(right);
                } else {
                    left.retain(|fact| right.contains(fact));
                }
                left
            }
            E::Binary(a, op, b) if matches!(op.as_str(), "==" | "===" | "!=" | "!==") => {
                let other = match (&a.kind, &b.kind) {
                    (_, E::Null) => a,
                    (E::Null, _) => b,
                    _ => return Facts::new(),
                };
                let mut facts = Facts::new();
                if op.starts_with('!') == truth
                    && let Some((slot, path)) = self.path(other)
                {
                    // A present field means each value on the way is present.
                    for (end, _) in path.match_indices('.') {
                        facts.insert((slot, path[..end].into()));
                    }
                    facts.insert((slot, path));
                }
                facts
            }
            _ => Facts::new(),
        }
    }

    pub(super) fn learn(&mut self, facts: Facts) {
        for fact in facts {
            if self.facts.len() >= MOST {
                return;
            }
            self.facts.insert(fact);
        }
    }

    // Compile with extra facts. Facts an assignment removes stay removed.
    pub(super) fn assume<T>(
        &mut self,
        facts: Facts,
        compile: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let added: Vec<_> = facts
            .into_iter()
            .filter(|fact| self.facts.len() < MOST && self.facts.insert(fact.clone()))
            .collect();
        let out = compile(self);
        for fact in added {
            self.facts.remove(&fact);
        }
        out
    }

    pub(super) fn forget(&mut self, slot: usize) {
        self.facts.retain(|(s, _)| *s != slot);
    }

    // Before code that can repeat or be skipped, drop what it may assign,
    // directly or through a local function.
    pub(super) fn forget_assigned(&mut self, body: &[Stmt]) {
        if self.facts.is_empty() {
            return;
        }
        let takers = &self.cx.take_names;
        let mut names = written(body, takers);
        for lambda in self.lambdas.values() {
            let written = lambda
                .writes
                .get_or_init(|| written(&lambda.function.body, takers));
            names.extend(written.iter().cloned());
        }
        let mut slots: HashSet<(usize, bool)> = HashSet::new();
        for (name, whole) in names {
            let same = self.scopes.iter().filter_map(|scope| scope.get(&name));
            slots.extend(same.filter(|b| b.mutable).map(|b| (b.slot, whole)));
        }
        self.facts.retain(|(slot, path)| {
            !slots.contains(&(*slot, true)) && (path.is_empty() || !slots.contains(&(*slot, false)))
        });
    }

    // Whether a `??` chain names every member of a required alternative.
    pub(super) fn covers_required(&self, e: &Expr) -> bool {
        if self.required.is_empty() || self.expanding != 0 {
            return false;
        }
        let mut slots = vec![];
        let mut pending = vec![e];
        while let Some(e) = pending.pop() {
            match &e.kind {
                E::Binary(a, op, b) if op == "??" => pending.extend([&**a, &**b]),
                E::Name(_) => slots.extend(self.path(e).map(|(slot, _)| slot)),
                _ => {}
            }
        }
        self.required
            .iter()
            .any(|group| group.iter().all(|slot| slots.contains(slot)))
    }

    // Compile an operand that must hold a value.
    pub(super) fn operand(&mut self, e: &Expr, required: bool) -> Result<String> {
        let kind = self.expr(e)?;
        if required {
            present(&kind, span(e))?;
        }
        Ok(kind)
    }
}
