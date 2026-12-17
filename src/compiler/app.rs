//! F17: the entry's `app { … }` block. Each `routes(path, prefix:, use:)`
//! file keeps its own `routes { … }` block; the compiler joins them into one
//! program block, in listed order. A file with `prefix` or `use` becomes a
//! `group`. Its children resolve names in their own module, the group's
//! options in the entry. The loader has already resolved every listed path.
use super::*;
use crate::syntax::Child;

/// A child that compiles its children in another module's scope.
pub(super) const MODULE: &str = "#module";

impl Compiler<'_, '_> {
    pub(super) fn app_block(&mut self, alias: &Expr, children: &[Child]) -> Result<String> {
        let entry = self.module;
        let at = span(alias);
        // Only the top-level block the loader registered: one nested in a
        // function would reuse its listing by position.
        let top = self.cx.modules[entry].stmts.iter().any(|s| {
            matches!(&s.kind, S::Expr(Expr { kind: E::Scope(t, ..), .. }) if t.start == alias.start)
        });
        if !top {
            return Err(err(
                "KS_APP",
                at,
                "Declare app { … } at the top level of the entry",
            ));
        }
        let mut library = None;
        let mut joined = vec![];
        // (module, children, prefix, guarded, listing span)
        let mut files: Vec<(usize, &[Child], &str, bool, Span)> = vec![];
        for (i, child) in children.iter().enumerate() {
            if child.name != "routes" {
                continue;
            }
            let here = (child.start, child.end);
            let invalid = |m| err("KS_APP", here, m);
            let module = self.cx.modules[entry].imports[&format!("#app{i}")];
            let block = self.cx.modules[module]
                .stmts
                .iter()
                .find_map(|s| match &s.kind {
                    S::Expr(Expr {
                        kind: E::Scope(target, args, kids),
                        ..
                    }) if args.is_empty() => {
                        let E::Name(n) = &target.kind else {
                            return None;
                        };
                        Some((target, *self.cx.modules[module].imports.get(n)?, kids))
                    }
                    _ => None,
                });
            let Some((target, lib, kids)) = block.filter(|b| library.is_none_or(|(l, _)| l == b.1))
            else {
                return Err(invalid(
                    "A routes file needs one routes { … } block without arguments, from one routes library",
                ));
            };
            library.get_or_insert((lib, target));
            let mut prefix = "";
            let mut group = vec![];
            for arg in &child.args[1..] {
                match (arg.label.as_deref(), &arg.value.kind) {
                    (Some("prefix"), E::Str(p)) if p.starts_with('/') && prefix.is_empty() => {
                        prefix = p
                    }
                    (Some(l), _) if l != "prefix" => group.push(arg.clone()),
                    _ => return Err(invalid("Expected prefix: \"/path\" or guard labels")),
                }
            }
            files.push((module, kids, prefix, !group.is_empty(), here));
            let mut inner = scoped(module, kids.clone(), here);
            if !prefix.is_empty() || !group.is_empty() {
                // The group's options are entry expressions.
                group.insert(0, scoped(0, vec![], here).args[0].clone());
                group[0].value.kind = E::Str(prefix.into());
                inner = Child {
                    name: "group".into(),
                    args: group,
                    ..scoped(entry, vec![inner], here)
                };
                inner = scoped(entry, vec![inner], here);
            }
            joined.push(inner);
        }
        // The first matching route wins, so an unguarded literal route in
        // another file under a guarded prefix would skip that guard.
        for &(owner, _, prefix, guarded, _) in &files {
            for &(module, kids, base, _, listed) in &files {
                if guarded && module != owner && answers(kids, base, prefix.trim_end_matches('/')) {
                    return Err(err(
                        "KS_APP",
                        listed,
                        "This routes file answers under another file's guarded prefix",
                    ));
                }
            }
        }
        let Some((_, target)) = library else {
            self.emit(Op::Null);
            return Ok("null".into());
        };
        // The routes library alias belongs to the first routes file.
        self.module = files[0].0;
        let result = self.scoped_call(target, &[], &joined);
        self.module = entry;
        self.at = at;
        result
    }
}

/// A child whose children compile in `module`.
fn scoped(module: usize, children: Vec<Child>, (start, end): Span) -> Child {
    Child {
        name: MODULE.into(),
        args: vec![Arg {
            label: None,
            start,
            end,
            value: Expr {
                kind: E::Int(module as i64),
                start,
                end,
            },
        }],
        children: Some(children),
        modifiers: vec![],
        property: None,
        method: None,
        body: None,
        start,
        end,
    }
}

/// Whether a literal leaf path under `base`, through literal groups only,
/// is `prefix` or below it.
fn answers(kids: &[Child], base: &str, prefix: &str) -> bool {
    kids.iter().any(|child| {
        let Some(E::Str(p)) = child
            .args
            .first()
            .filter(|a| a.label.is_none())
            .map(|a| &a.value.kind)
        else {
            return false;
        };
        let path = base.to_owned() + p;
        match &child.children {
            Some(nested) => answers(nested, &path, prefix),
            None => {
                prefix.is_empty()
                    || path
                        .strip_prefix(prefix)
                        .is_some_and(|r| r.is_empty() || r.starts_with('/'))
            }
        }
    })
}
