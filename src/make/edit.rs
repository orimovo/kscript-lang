//! Adds lines to a file that a person wrote. Every other byte stays, and the
//! result must parse to the old file and the new lines.
use super::words::refused;
use super::*;
use crate::syntax::{self, Child, E, S, Stmt};

/// An import that new code needs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Import {
    /// The path, and the alias that is wanted.
    Alias(String, String),
    /// The path and one listed name.
    Name(String, String),
}

/// A route of a file, with the prefixes of its groups.
#[derive(Clone, Debug)]
pub(super) struct Route {
    pub method: String,
    pub path: String,
    pub line: usize,
    /// It is there only if this file, seen from this one, has this function.
    pub needs: Option<(String, String)>,
}

/// The routes of `resource`, by the function that answers each.
pub(super) const RESOURCE: [(&str, &str, &str); 8] = [
    ("index", "get", ""),
    ("create", "get", "/create"),
    ("store", "post", ""),
    ("show", "get", "/:key"),
    ("edit", "get", "/:key/edit"),
    ("update", "put", "/:key"),
    ("update", "patch", "/:key"),
    ("destroy", "delete", "/:key"),
];
const METHODS: [&str; 7] = ["get", "post", "put", "patch", "delete", "options", "any"];

/// A source file, read by the parser.
pub(super) struct Source {
    pub file: String,
    pub text: String,
    stmts: Vec<Stmt>,
}

/// A block with lines in it, as `routes { .. }`.
struct Block<'a> {
    children: &'a [Child],
    /// The place of its last bracket.
    close: usize,
    start: usize,
}

impl Source {
    pub fn read(file: &str, text: String) -> Result<Self> {
        let stmts = syntax::parse_source(&text, true).map_err(|mut e| {
            e["file"] = json!(file);
            e
        })?;
        Ok(Self {
            file: file.to_owned(),
            text,
            stmts,
        })
    }

    pub fn line(&self, at: usize) -> usize {
        self.text[..at.min(self.text.len())].matches('\n').count() + 1
    }

    /// The aliases and names that the file imports or declares.
    fn taken(&self, name: &str) -> bool {
        self.stmts.iter().any(|stmt| match &stmt.kind {
            S::Import { alias, names, .. } => {
                alias == name || names.iter().any(|(n, ..)| n == name)
            }
            S::Fn(f) => f.name == name,
            S::Type(ty) => ty.name == name,
            S::Bind { name: n, .. } => n == name,
            _ => false,
        })
    }

    /// The name that `import` has in this file, and the line to add for it.
    pub fn import(&self, import: &Import) -> Result<(String, Option<String>)> {
        let (path, wanted) = match import {
            Import::Alias(path, name) | Import::Name(path, name) => (path, name),
        };
        for stmt in &self.stmts {
            let S::Import {
                path: found,
                alias,
                names,
            } = &stmt.kind
            else {
                continue;
            };
            if found != path {
                continue;
            }
            match import {
                Import::Alias(..) if names.is_empty() => return Ok((alias.clone(), None)),
                Import::Name(..) if names.iter().any(|(n, ..)| n == wanted) => {
                    return Ok((wanted.clone(), None));
                }
                _ => {}
            }
        }
        match import {
            Import::Name(path, name) => {
                if self.taken(name) {
                    let help = format!("{} uses {name} for something else. Rename one", self.file);
                    return Err(refused("A name is taken", &help));
                }
                Ok((
                    name.clone(),
                    Some(format!("import \"{path}\" {{ {name} }}")),
                ))
            }
            Import::Alias(path, name) => {
                let free = |n: &String| !self.taken(n);
                let mut others = (2..100).map(|i| format!("{name}{i}"));
                let name = Some(name.clone()).filter(free);
                let name = name.or_else(|| others.find(free)).ok_or_else(conflict)?;
                let line = format!("import \"{path}\" as {name}");
                Ok((name, Some(line)))
            }
        }
    }

    fn block(&self, word: &str) -> Result<Block<'_>> {
        let is = |stmt: &&Stmt| {
            matches!(&stmt.kind, S::Expr(e) if matches!(&e.kind, E::Scope(target, ..)
                if matches!(&target.kind, E::Name(n) if n == word)))
        };
        let mut found = self.stmts.iter().filter(is);
        let (Some(stmt), None) = (found.next(), found.next()) else {
            let help = format!(
                "{} needs exactly one {word} block at its top level",
                self.file
            );
            let mut e = refused("There is no one block to add to", &help);
            e["file"] = json!(self.file);
            return Err(e);
        };
        let S::Expr(e) = &stmt.kind else {
            return Err(conflict());
        };
        let E::Scope(_, _, children) = &e.kind else {
            return Err(conflict());
        };
        let close = self.text[..e.end].rfind('}').ok_or_else(conflict)?;
        Ok(Block {
            children,
            close,
            start: stmt.start,
        })
    }

    pub fn holds(&self, word: &str) -> bool {
        self.block(word).is_ok()
    }

    /// The name under which this file imports `path`.
    pub fn alias(&self, path: &str) -> Option<&str> {
        self.stmts.iter().find_map(|stmt| match &stmt.kind {
            S::Import {
                path: found, alias, ..
            } if found == path => Some(alias.as_str()),
            _ => None,
        })
    }

    /// The path that is imported as `alias`.
    fn path(&self, alias: &str) -> Option<&str> {
        self.stmts.iter().find_map(|stmt| match &stmt.kind {
            S::Import { path, alias: a, .. } if a == alias => Some(path.as_str()),
            _ => None,
        })
    }

    pub fn declares(&self, name: &str) -> bool {
        self.stmts
            .iter()
            .any(|stmt| matches!(&stmt.kind, S::Fn(f) if f.name == name))
    }

    /// The names that this file imports from other files of the project.
    pub fn names(&self) -> Vec<String> {
        let mut found = vec![];
        for stmt in &self.stmts {
            if let S::Import { path, names, .. } = &stmt.kind
                && path.starts_with('.')
            {
                found.extend(names.iter().map(|(name, ..)| name.clone()));
            }
        }
        found
    }

    /// What the policy block called `name` decides, if there is one.
    pub fn abilities(&self, name: &str) -> Option<Vec<String>> {
        let policy = self.alias("kscript/policy")?;
        self.stmts.iter().find_map(|stmt| {
            let (_, _, value) = modules::named_block(stmt).filter(|b| b.1 == name)?;
            let E::Scope(target, _, children) = &value.kind else {
                return None;
            };
            matches!(&target.kind, E::Name(n) if n == policy).then_some(())?;
            let methods = children.iter().filter_map(|c| c.method.as_ref());
            Some(methods.map(|f| f.name.clone()).collect())
        })
    }

    /// The files a `bootstrap` block lists as `routes`, each with its prefix.
    pub fn listed(&self) -> Result<Vec<(String, String)>> {
        let mut files = vec![];
        for child in self.block("bootstrap")?.children {
            let Some(E::Str(file)) = child.args.first().map(|a| &a.value.kind) else {
                continue;
            };
            if child.name != "routes" {
                continue;
            }
            let prefix = child
                .args
                .iter()
                .find(|a| a.label.as_deref() == Some("prefix"));
            let prefix = match prefix.map(|a| &a.value.kind) {
                Some(E::Str(prefix)) => prefix.trim_end_matches('/').to_owned(),
                _ => String::new(),
            };
            let file = file.strip_prefix("./").unwrap_or(file);
            files.push((file.to_owned(), prefix));
        }
        Ok(files)
    }

    pub fn routes(&self, word: &str, prefix: &str) -> Result<Vec<Route>> {
        let mut routes = vec![];
        self.collect(self.block(word)?.children, prefix, &mut routes);
        Ok(routes)
    }

    fn collect(&self, children: &[Child], prefix: &str, routes: &mut Vec<Route>) {
        for child in children {
            let path = child.args.iter().find(|a| {
                let label = a.label.as_deref();
                label.is_none_or(|l| l == "path" || l == "prefix")
            });
            // The text shows the types of a typed path too.
            let path =
                path.map(|a| self.text[a.value.start..a.value.end].trim_matches(['"', '\'']));
            let Some(path) = path.filter(|p| p.starts_with('/')) else {
                continue;
            };
            let line = self.line(child.start);
            let full = format!("{prefix}{}", path.trim_end_matches('/'));
            let mut add = |method: &str, path: String, needs: Option<(String, String)>| {
                routes.push(Route {
                    method: method.to_owned(),
                    path,
                    line,
                    needs,
                });
            };
            match child.name.as_str() {
                method if METHODS.contains(&method) => add(method, full, None),
                "resource" => {
                    let module = child.args.iter().find_map(|a| match &a.value.kind {
                        E::Name(alias) => self.path(alias),
                        _ => None,
                    });
                    for (handler, method, end) in RESOURCE {
                        let needs = module.map(|m| (m.to_owned(), handler.to_owned()));
                        add(method, format!("{full}{end}"), needs);
                    }
                }
                _ => {
                    let nested: Vec<Child> = match (&child.children, &child.body) {
                        (Some(children), _) => children.clone(),
                        (_, Some(body)) => body.iter().filter_map(Child::from_statement).collect(),
                        _ => vec![],
                    };
                    self.collect(&nested, &full, routes);
                }
            }
        }
    }

    /// The text with `imports` after the last import, `lines` at the end of
    /// the block `word`, and `end` after everything.
    pub fn with(
        &self,
        imports: &[String],
        block: Option<(&str, &[String])>,
        end: &str,
    ) -> Result<String> {
        let newline = match self.text.find('\n') {
            Some(at) if self.text[..at].ends_with('\r') => "\r\n",
            _ => "\n",
        };
        let mut parts: Vec<(usize, String)> = vec![];
        if !imports.is_empty() {
            let last = self
                .stmts
                .iter()
                .rfind(|s| matches!(s.kind, S::Import { .. }));
            let text = imports.join(newline);
            match last {
                Some(stmt) => {
                    let rest = &self.text[stmt.end..];
                    let line = rest.find('\n').unwrap_or(rest.len());
                    let line = line - usize::from(rest[..line].ends_with('\r'));
                    // Another statement on this line keeps its place.
                    let comment = rest[..line].trim_start();
                    if !comment.is_empty() && !comment.starts_with("//") {
                        return Err(self.unchanged(imports, block));
                    }
                    parts.push((stmt.end + line, format!("{newline}{text}")));
                }
                None => parts.push((0, format!("{text}{newline}{newline}"))),
            }
        }
        if let Some((word, lines)) = block {
            let found = self.block(word)?;
            let above = found.children.last().map(|c| c.start);
            let indent = |at: usize| {
                let line = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
                let text = &self.text[line..];
                text[..text.len() - text.trim_start_matches([' ', '\t']).len()].to_owned()
            };
            let inside = match above {
                Some(at) if self.line(at) != self.line(found.start) => indent(at),
                _ => format!("{}    ", indent(found.start)),
            };
            let line = self.text[..found.close].rfind('\n').map_or(0, |i| i + 1);
            let own = self.text[line..found.close].trim().is_empty() && line > found.start;
            let mut text = String::new();
            for new in lines {
                text.push_str(&format!("{inside}{new}{newline}"));
            }
            if own {
                parts.push((line, text));
            } else {
                let last = indent(found.start);
                parts.push((found.close, format!("{newline}{text}{last}")));
            }
        }
        if !end.is_empty() {
            let gap = if self.text.is_empty() || self.text.ends_with('\n') {
                ""
            } else {
                newline
            };
            let end = end.replace('\n', newline);
            parts.push((self.text.len(), format!("{gap}{newline}{end}")));
        }
        let mut text = self.text.clone();
        parts.sort_by_key(|(at, _)| *at);
        for (at, part) in parts.iter().rev() {
            text.insert_str(*at, part);
        }
        let more = usize::from(!end.is_empty());
        self.same(
            &text,
            imports.len(),
            block.map(|(word, lines)| (word, lines.len())),
            more,
        )
        .then_some(text)
        .ok_or_else(|| self.unchanged(imports, block))
    }

    /// The new text holds every old statement, and exactly the new ones.
    fn same(&self, text: &str, imports: usize, block: Option<(&str, usize)>, end: usize) -> bool {
        let Ok(new) = Self::read(&self.file, text.to_owned()) else {
            return false;
        };
        let is_block = |source: &Self, stmt: &Stmt| {
            block.is_some_and(|(word, _)| source.block(word).is_ok_and(|b| b.start == stmt.start))
        };
        // The parser makes more than one statement of a declaration, so the
        // text of each counts once.
        let texts = |source: &Self| {
            let mut found = vec![];
            for stmt in &source.stmts {
                let text = if is_block(source, stmt) {
                    "\0block".to_owned()
                } else {
                    source.text[stmt.start..stmt.end].to_owned()
                };
                found.push(text);
            }
            found
        };
        let (old, now) = (texts(self), texts(&new));
        let mut rest = now.iter();
        if !old.iter().all(|text| rest.any(|t| t == text)) || now.len() < old.len() + imports + end
        {
            return false;
        }
        let added = new
            .stmts
            .iter()
            .filter(|s| matches!(s.kind, S::Import { .. }))
            .count();
        let had = self
            .stmts
            .iter()
            .filter(|s| matches!(s.kind, S::Import { .. }))
            .count();
        if added != had + imports || end == 0 && now.len() != old.len() + imports {
            return false;
        }
        let Some((word, lines)) = block else {
            return true;
        };
        let (Ok(was), Ok(is)) = (self.block(word), new.block(word)) else {
            return false;
        };
        let same = |a: &Child, b: &Child| self.text[a.start..a.end] == new.text[b.start..b.end];
        is.children.len() == was.children.len() + lines
            && was
                .children
                .iter()
                .zip(is.children)
                .all(|(a, b)| same(a, b))
    }

    /// Says by hand what could not be added.
    pub fn unchanged(&self, imports: &[String], block: Option<(&str, &[String])>) -> Value {
        let last = self
            .stmts
            .iter()
            .rfind(|s| matches!(s.kind, S::Import { .. }));
        let mut places = vec![];
        for line in imports {
            let after = last.map_or(0, |s| self.line(s.end));
            places.push(json!({"after":after,"line":line}));
        }
        let mut text = imports
            .iter()
            .map(|line| match last {
                Some(s) => format!("after line {}: {line}", self.line(s.end)),
                None => format!("at the top: {line}"),
            })
            .collect::<Vec<_>>();
        if let Some((word, lines)) = block {
            let start = self.block(word).ok().map(|b| self.line(b.start));
            let place = match start {
                Some(start) => format!("in the block that starts on line {start}"),
                None => format!("in one {word} block at the top level"),
            };
            for line in lines {
                places.push(json!({"block":start,"line":line}));
                text.push(format!("{place}: {line}"));
            }
        }
        let mut e = refused(
            "This file is not safe to change. Add the lines yourself",
            &format!("In {}, {}", self.file, text.join("; ")),
        );
        e["file"] = json!(self.file);
        e["lines"] = json!(places);
        e
    }
}

/// Whether every request that `new` answers reaches `old` first.
pub(super) fn covers(old: &str, new: &str) -> bool {
    let (a, b): (Vec<_>, Vec<_>) = (old.split('/').collect(), new.split('/').collect());
    let kind = |part: &str| {
        let kind = part.split_once('<').map_or("string", |(_, k)| k);
        kind.trim_end_matches('>').to_owned()
    };
    for (i, part) in a.iter().enumerate() {
        let Some(other) = b.get(i) else {
            return false;
        };
        if part.starts_with(':') {
            if part.contains('*') {
                return true;
            }
            // A typed segment lets some values through to the next route.
            let same = other.starts_with(':') && !other.contains('*') && kind(part) == kind(other);
            if kind(part) != "string" && !same || other.contains('*') {
                return false;
            }
        } else if part != other {
            return false;
        }
    }
    a.len() == b.len()
}

#[cfg(test)]
mod tests {
    use super::covers;

    #[test]
    fn a_route_hides_a_later_one_that_it_answers() {
        for (old, new, hidden) in [
            ("/a", "/a", true),
            ("/a/:id", "/a/new", true),
            ("/a/:id", "/a/:other", true),
            ("/a/new", "/a/:id", false),
            ("/a/:id", "/a/:id/b", false),
            ("/a/:rest*", "/a/b/c", true),
            ("/a/b", "/a/:rest*", false),
            ("/a/:id", "/a/:rest*", false),
            ("/a/:id<int>", "/a/:id", false),
            ("/a/:id<int>", "/a/:n<int>", true),
            ("/a/:id<string>", "/a/:n<int>", true),
            ("", "/a", false),
        ] {
            assert_eq!(covers(old, new), hidden, "{old} {new}");
        }
    }
}
