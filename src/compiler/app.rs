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
        let mut library: Option<(usize, &Expr)> = None;
        let mut joined = vec![];
        // Guarded prefixes, so a later file cannot answer under them.
        let mut guarded: Vec<(String, usize)> = vec![];
        let mut files = vec![];
        for (i, child) in children.iter().enumerate() {
            if child.name != "routes" {
                continue;
            }
            let Some(&module) = self.cx.modules[entry].imports.get(&format!("#app{i}")) else {
                return Err(err("KS_APP", at, "Declare app { … } at the top level of the entry"));
            };
            let found = self.cx.modules[module].stmts.iter().find_map(|s| match &s.kind {
                S::Expr(e) => match &e.kind {
                    E::Scope(target, args, kids) => Some((target, args, kids)),
                    _ => None,
                },
                _ => None,
            });
            let fail = |m| Err(err("KS_APP", (child.start, child.end), m));
            let Some((target, args, kids)) = found else {
                return fail("A routes file needs one routes { … } block");
            };
            let lib = match &target.kind {
                E::Name(n) => self.cx.modules[module].imports.get(n).copied(),
                _ => None,
            };
            match (lib, library) {
                (None, _) => return fail("A routes file needs one routes { … } block"),
                (Some(_), _) if !args.is_empty() => return fail("Configure routes in the app block"),
                (Some(l), Some((m, _))) if l != m => return fail("Every routes file must use one routes library"),
                (Some(l), None) => library = Some((l, target)),
                _ => {}
            }
            let mut prefix = None;
            let mut options = vec![];
            for arg in &child.args[1..] {
                match (arg.label.as_deref(), &arg.value.kind) {
                    (Some("prefix"), E::Str(p)) if p.starts_with('/') && prefix.is_none() => {
                        prefix = Some(p.clone())
                    }
                    (Some("prefix"), _) => return fail("Expected prefix: a literal path"),
                    (Some(_), _) => options.push(arg.clone()),
                    (None, _) => return fail("Expected prefix: or a guard label"),
                }
            }
            if !options.is_empty() {
                guarded.push((prefix.clone().unwrap_or_default(), files.len()));
            }
            files.push((module, kids, prefix.clone(), (child.start, child.end)));
            let scope = |kids: Vec<Child>, module: usize| Child {
                name: MODULE.into(),
                args: vec![Arg {
                    label: None,
                    start: child.start,
                    end: child.end,
                    value: Expr { kind: E::Int(module as i64), start: child.start, end: child.end },
                }],
                children: Some(kids),
                modifiers: vec![],
                property: None,
                method: None,
                body: None,
                start: child.start,
                end: child.end,
            };
            let inner = scope(kids.clone(), module);
            joined.push(if prefix.is_none() && options.is_empty() {
                inner
            } else {
                let mut args = vec![Arg {
                    label: None,
                    start: child.start,
                    end: child.end,
                    value: Expr {
                        kind: E::Str(prefix.unwrap_or_default()),
                        start: child.start,
                        end: child.end,
                    },
                }];
                args.extend(options);
                // The group's options are entry expressions.
                let group = Child {
                    name: "group".into(),
                    args,
                    children: Some(vec![inner]),
                    ..scope(vec![], entry)
                };
                scope(vec![group], entry)
            });
        }
        // The first matching route wins, so an unguarded literal route in
        // another file under a guarded prefix would skip that guard.
        for (prefix, owner) in &guarded {
            for (i, (_, kids, base, listed)) in files.iter().enumerate() {
                if i == *owner {
                    continue;
                }
                let mut paths = vec![];
                literal_routes(kids, base.clone().unwrap_or_default(), &mut paths);
                if paths.iter().any(|(p, _)| under(p, prefix)) {
                    return Err(err(
                        "KS_APP",
                        *listed,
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
        let first = files[0].0;
        self.module = first;
        let result = self.scoped_call(target, &[], &joined);
        self.module = entry;
        self.at = at;
        result
    }
}

/// Literal leaf paths under `base`, through literal groups only.
fn literal_routes<'a>(kids: &'a [Child], base: String, out: &mut Vec<(String, &'a Child)>) {
    for child in kids {
        let path = match child.args.first().map(|a| (&a.label, &a.value.kind)) {
            Some((None, E::Str(p))) => format!("{base}{p}"),
            _ => continue,
        };
        match &child.children {
            Some(nested) => literal_routes(nested, path, out),
            None => out.push((path, child)),
        }
    }
}

/// Whether `path` is `prefix` or below it, segment by segment.
fn under(path: &str, prefix: &str) -> bool {
    let p = prefix.trim_end_matches('/');
    p.is_empty() || path == p || path.starts_with(&format!("{p}/"))
}
