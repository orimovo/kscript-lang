//! Navigation uses already resolved edges, never a client-supplied file path.
use super::{
    Server,
    analysis::{Analysis, Span, Symbol},
    features::{local_file, script_path},
};
use crate::json::json;
use crate::syntax;
use crate::values::MAX_BYTES;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

impl Analysis<'_> {
    // Avoid rescanning the whole import list for each alias in a document
    // containing incomplete or duplicate declarations.
    pub(super) fn unique_imports(&self) -> std::collections::HashMap<&str, Option<&str>> {
        let mut aliases = std::collections::HashMap::new();
        for (alias, path) in &self.bundled {
            aliases.insert(alias.as_str(), Some(path.as_str()));
        }
        for (_, path, alias) in &self.imports {
            aliases
                .entry(alias.as_str())
                .and_modify(|path| *path = None)
                .or_insert(Some(path.as_str()));
        }
        aliases
    }
}

impl Server {
    pub(super) fn imported_uri(&self, uri: &str, path: &str, alias: &str) -> Option<String> {
        if let Some(target) = self.workspace.imported(uri, alias, path) {
            return Some(target.into());
        }
        if self.workspace.selected() {
            return None;
        }
        // Outside a checked graph only an already open sibling can match.
        let (directory, _) = local_file(uri)?;
        let file = path.strip_prefix("./")?;
        if file.contains('/') || !script_path(file) {
            return None;
        }
        let target = format!("{directory}/{file}");
        (target != uri && self.documents.contains_key(&target)).then_some(target)
    }

    fn owner<'a>(&'a self, uri: &'a str) -> &'a str {
        self.workspace
            .files
            .get(uri)
            .map_or(uri, |f| f.owner.as_str())
    }

    /// An attribute after the `@` that starts a line, or a parameter of the
    /// next function after `/// - `.
    pub(super) fn doc_complete(&self, a: &Analysis<'_>, at: usize) -> Option<Value> {
        let line = a.source[..at].rsplit('\n').next()?.trim_start();
        let word = |part: &str| part.chars().all(|c| c.is_alphanumeric() || c == '_');
        let (part, names): (&str, Vec<&str>) = if let Some(part) = line.strip_prefix('@')
            && word(part)
        {
            (part, syntax::ATTRIBUTES.to_vec())
        } else {
            let part = line.strip_prefix("///")?.trim_start().strip_prefix("- ")?;
            if !word(part) {
                return None;
            }
            let functions = a.symbols.iter().filter(|s| s.kind == "function");
            let next = functions
                .filter(|s| s.span.start >= at)
                .min_by_key(|s| s.span.start)?;
            // A name that already has its line is not offered again.
            let described = |name: &str| a.source.contains(&format!("/// - {name}:"));
            let names = next.parameters.iter().map(|&id| &a.symbols[id].name);
            (
                part,
                names
                    .map(String::as_str)
                    .filter(|name| !described(name))
                    .collect(),
            )
        };
        let items: Vec<_> = names
            .into_iter()
            .filter(|name| name.starts_with(part))
            .map(|name| json!({"label": name, "category": "keyword"}))
            .collect();
        let range = a.range(&(at - part.len()..at));
        Some(json!({"items":items,"range":range,"incomplete":false}))
    }

    /// Completion inside the path of an `import`.
    pub(super) fn import_complete(&self, uri: &str, a: &Analysis<'_>, at: usize) -> Option<Value> {
        let line = a.source[..at].rsplit('\n').next()?.trim_start();
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let typed = line
            .strip_prefix("import ")?
            .trim_start()
            .strip_prefix('"')?;
        if typed.contains('"') {
            return None;
        }
        // In a relative path only the last segment is written over.
        let (folder, part) = if typed.starts_with('.') {
            typed.split_at(typed.rfind('/').map_or(0, |i| i + 1))
        } else {
            ("", typed)
        };
        let names = if folder.is_empty() {
            let files = self.workspace.listing(uri, "./").into_iter();
            let chosen = self.workspace.chosen(uri).into_iter();
            chosen
                .chain(files.map(|name| format!("./{name}")))
                .collect()
        } else {
            self.workspace.listing(uri, folder)
        };
        let items: Vec<_> = names
            .iter()
            .filter(|name| name.starts_with(part))
            .take(256)
            .map(|name| json!({"label": name, "category": "file"}))
            .collect();
        let range = a.range(&(at - part.len()..at));
        Some(json!({"items":items,"range":range,"incomplete":false}))
    }

    /// Signature help for a call of a function that another file declares.
    pub(super) fn imported_signature(
        &self,
        uri: &str,
        a: &Analysis<'_>,
        at: usize,
    ) -> Option<Value> {
        let (_, tokens) = syntax::cursor(&a.source[..at])?;
        let call = super::queries::active_call(&tokens)?;
        let alias = match call.alias {
            Some(alias) => alias,
            None if call.receiver.is_none() && !a.functions.contains_key(call.name) => {
                a.listed.get(call.name)?
            }
            None => return None,
        };
        let path = a.unique_imports().get(alias).copied().flatten()?;
        let target = self.imported_uri(uri, path, alias)?;
        let (_, library, id) = self.declaration(&target, call.name, true, true)?;
        Some(library.declared_signature(id, &call))
    }

    // A module and its contract parts share one namespace. External clients
    // only see public declarations, including those in the parts.
    pub(super) fn declaration<'a>(
        &'a self,
        target: &'a str,
        name: &str,
        call: bool,
        public: bool,
    ) -> Option<(&'a str, Analysis<'a>, usize)> {
        let parts = self
            .workspace
            .files
            .get(target)
            .into_iter()
            .flat_map(|m| m.parts.iter().map(String::as_str));
        let mut found = None;
        for uri in std::iter::once(target).chain(parts.filter(|_| !call)) {
            let document = self.snapshot(uri)?;
            // A nested struct `Outer.Name` is declared by its last part, and
            // one form of several by its name before the receiver.
            let written = name.split('\0').next().unwrap_or(name);
            if !document
                .text
                .contains(written.rsplit('.').next().unwrap_or(written))
            {
                continue;
            }
            // Its imports say which blocks are components.
            let analysis = Analysis::analyze(document, Some((self, uri)));
            if let Some(id) = analysis.exported_method(name) {
                if found.is_some() {
                    return None;
                }
                found = Some((uri, analysis, id));
                continue;
            }
            let mut matching = analysis.symbols.iter().enumerate().filter(|&(id, s)| {
                // A method of a `type` block is called for by `#Type.method`.
                (s.name == name || analysis.functions.get(name) == Some(&id))
                    && (s.kind == "function") == call
                    && (s.exported || !public && matches!(s.kind, "type" | "enum" | "interface"))
            });
            if let Some((id, _)) = matching.next() {
                if found.is_some() || matching.next().is_some() {
                    return None;
                }
                found = Some((uri, analysis, id));
            }
        }
        found
    }

    // A single walk supplies both references and edits. References may be
    // truncated, but rename must either return all occurrences or refuse.
    fn occurrences(
        &self,
        uri: &str,
        a: &Analysis<'_>,
        id: usize,
        project_only: bool,
        mut add: impl FnMut(&str, &Analysis<'_>, &Span) -> Option<()>,
    ) -> Option<()> {
        self.each_occurrence(uri, a, &[id], project_only, |_, file, source, span| {
            add(file, source, span)
        })
    }

    /// The uses of several declarations of one file, reading each other file
    /// once. `add` is told which of `ids`, by its place, a use is of.
    pub(super) fn each_occurrence(
        &self,
        uri: &str,
        a: &Analysis<'_>,
        ids: &[usize],
        project_only: bool,
        mut add: impl FnMut(usize, &str, &Analysis<'_>, &Span) -> Option<()>,
    ) -> Option<()> {
        for (place, &id) in ids.iter().enumerate() {
            let group = a.routing.group(id);
            for usage in a.uses.iter().filter(|u| group.contains(&u.id)) {
                add(place, uri, a, &usage.span)?;
            }
        }
        // Only these are seen outside their file.
        let outside: Vec<_> = ids
            .iter()
            .enumerate()
            .filter(|&(_, &id)| {
                let symbol = &a.symbols[id];
                symbol.exported || matches!(symbol.kind, "enum" | "interface" | "type")
            })
            .map(|(place, &id)| (place, &a.symbols[id], a.outside_names(id)))
            .collect();
        if outside.is_empty() {
            return Some(());
        }
        let owner = self.owner(uri);
        for (other, doc) in self.snapshots() {
            let named = |symbol: &Symbol| {
                doc.text.contains(&symbol.name)
                    || matches!(symbol.name.as_str(), "block" | "field") && doc.text.contains('{')
                    || symbol.name == "handleRefused" && doc.text.contains("refused")
                    || ["optional", "required", "modify", "guard"]
                        .iter()
                        .any(|prefix| {
                            crate::compiler::scope_member(&symbol.name, prefix)
                                .is_some_and(|member| doc.text.contains(&member))
                        })
            };
            if other == uri
                || project_only && !self.workspace.files.contains_key(other)
                || !outside.iter().any(|(_, symbol, _)| named(symbol))
            {
                continue;
            }
            let other_doc = Analysis::analyze(doc, Some((self, other)));
            let same = self.owner(other) == owner;
            let aliases: HashSet<_> = other_doc
                .unique_imports()
                .into_iter()
                .filter_map(|(alias, path)| {
                    let target = self.imported_uri(other, path?, alias)?;
                    (target == owner).then_some(alias)
                })
                .collect();
            for (place, symbol, names) in &outside {
                for usage in &other_doc.external {
                    // A listed name does not say which kind it is.
                    if (usage.call == (symbol.kind == "function")
                        || other_doc.listed.contains_key(usage.name))
                        && (!usage.scoped || symbol.scope_child)
                        && names.iter().any(|name| name == usage.name)
                        && usage
                            .alias
                            .as_deref()
                            .map_or(same, |alias| symbol.exported && aliases.contains(alias))
                    {
                        add(*place, other, &other_doc, &usage.span)?;
                    }
                }
            }
        }
        Some(())
    }

    fn references(&self, uri: &str, a: &Analysis<'_>, id: usize, params: &Value) -> Value {
        let include = params["context"]["includeDeclaration"] != false;
        let mut results = vec![];
        let mut budget = MAX_BYTES / 2;
        let _ = self.occurrences(uri, a, id, false, |file, source, span| {
            if include || file != uri || *span != a.symbols[id].selection {
                budget = budget.checked_sub(file.len() + 256)?;
                results.push(json!({"uri":file,"range":source.range(span)}));
            }
            Some(())
        });
        Value::Array(results)
    }

    fn rename(&self, uri: &str, a: &Analysis<'_>, id: usize, name: &str) -> Option<Value> {
        let project = self.workspace.files.contains_key(uri);
        let mut changes = serde_json::Map::new();
        let mut preview = HashMap::new();
        let mut spans = HashMap::<String, Vec<Span>>::new();
        let mut budget = MAX_BYTES / 2;
        let mut count = 0;
        if name.len() > 256
            || matches!(name, "block" | "docblock") && a.symbols[id].kind == "function"
        {
            return None;
        }
        self.occurrences(uri, a, id, true, |file, _, span| {
            if !project && file != uri || count >= 1024 {
                return None;
            }
            count += 1;
            budget = budget.checked_sub(file.len() + name.len() + 256)?;
            spans.entry(file.into()).or_default().push(span.clone());
            Some(())
        })?;
        // All or nothing: a partial rename would leave the package behind.
        if project && !spans.keys().all(|file| self.workspace.editable(file)) {
            return None;
        }
        for (file, mut spans) in spans {
            spans.sort_unstable_by_key(|s| s.start);
            let context = Some((self, file.as_str()));
            let source = Analysis::analyze(self.snapshot(&file)?, context);
            let (text, edits) = source.edits(&spans, name, context, project)?;
            preview.insert(file.clone(), text);
            changes.insert(file, edits);
        }
        if project {
            self.validate_rename(uri, &preview)?;
        }
        Some(Value::Object(changes))
    }

    fn renameable(&self, uri: &str, a: &Analysis<'_>, s: &Symbol) -> bool {
        // Map keys and enum members can occur as data. Exported parameter
        // labels and extension dispatch require more than qualified references.
        let project = self.workspace.files.contains_key(uri);
        // Of a name with several forms, not every call says which it means.
        let forms = s.kind == "function"
            && a.symbols
                .iter()
                .filter(|f| f.kind == "function" && f.name == s.name && f.parent == s.parent)
                .count()
                > 1;
        if forms {
            return false;
        }
        let protocol = |f: &Symbol| {
            f.kind == "function"
                && f.exported
                && (matches!(f.name.as_str(), "block" | "docblock")
                    || (project || a.functions.contains_key("block"))
                        && f.parameters
                            .first()
                            .is_some_and(|&p| a.symbols[p].name == "self"))
        };
        (project && self.workspace.editable(uri) || !project && a.doc.valid)
            && a.symbol_id(s).is_some_and(|id| !a.routing.frozen(id))
            && !matches!(s.kind, "property" | "enumMember" | "builder" | "module")
            && !s.wire
            && !protocol(s)
            && !(s.kind == "parameter"
                && s.parent.is_some_and(|p| {
                    let f = &a.symbols[p];
                    project && f.exported || protocol(f)
                }))
    }

    /// F11: the SQL shape of the library query chain whose verb is at `at`,
    /// from each verb's `<verb>Sql` string constant. Reads declarations only.
    fn query_sql(&self, uri: &str, a: &Analysis<'_>, at: usize) -> Option<Vec<String>> {
        let mut link = a
            .links
            .values()
            .find(|l| l.name.start <= at && at <= l.name.end)?;
        let mut chain = vec![link];
        while let Some(key) = link.receiver {
            let Some(next) = a.links.get(&key) else { break };
            if chain.len() == super::sql::MAX_LINKS {
                return None;
            }
            chain.push(next);
            link = next;
        }
        let imports = a.unique_imports();
        let mut clauses = super::sql::Clauses::default();
        // Analyse each library module once per hover, not once per link.
        let mut libraries: std::collections::HashMap<String, Vec<Analysis<'_>>> =
            std::collections::HashMap::new();
        for link in chain.iter().rev() {
            let path = imports.get(link.alias.as_ref()).copied().flatten()?;
            let owner = self.imported_uri(uri, path, &link.alias)?;
            if !libraries.contains_key(&owner) {
                let parts = self
                    .workspace
                    .files
                    .get(&owner)
                    .into_iter()
                    .flat_map(|m| m.parts.iter().map(String::as_str));
                let analyses = std::iter::once(owner.as_str())
                    .chain(parts)
                    .filter_map(|part| self.snapshot(part).map(Analysis::new))
                    .collect();
                libraries.insert(owner.clone(), analyses);
            }
            let analyses = &libraries[&owner];
            // A name declared more than once is ambiguous and gives no SQL.
            let find = |name: &str, function: bool| {
                let mut found = analyses.iter().flat_map(|an| {
                    an.symbols.iter().enumerate().filter_map(move |(id, sym)| {
                        (sym.name == name && sym.exported && (sym.kind == "function") == function)
                            .then_some((an, id))
                    })
                });
                let first = found.next()?;
                found.next().is_none().then_some(first)
            };
            let constant = format!("{}Sql", link.export);
            let Some((library, id)) = find(&constant, false) else {
                continue;
            };
            let declared = &library.symbols[id];
            if declared.kind != "constant" {
                continue;
            }
            let Some(template) = super::sql::template(&library.source[declared.span.clone()])
            else {
                continue;
            };
            let params: Vec<String> = find(&link.export, true)
                .map(|(f, id)| {
                    f.symbols[id]
                        .parameters
                        .iter()
                        .map(|&p| f.symbols[p].name.clone())
                        .filter(|n| n != "self")
                        .collect()
                })
                .unwrap_or_default();
            clauses.apply(&template, &params, &link.args);
        }
        // A declared model names no table in a call: the compiler does.
        clauses.lines().or_else(|| {
            let (start, end) = link.receiver?;
            let name = a.source.get(start..end)?.trim_end_matches("()");
            let (declaring, name) = match name.rsplit_once('.') {
                Some((alias, name)) => (Some(alias), name),
                None => (a.listed.get(name).map(|alias| &**alias), name),
            };
            let source = match declaring {
                Some(alias) => {
                    let path = imports.get(alias).copied().flatten()?;
                    let target = self.imported_uri(uri, path, alias)?;
                    &self.snapshot(&target)?.text
                }
                None => a.source,
            };
            let stmts = syntax::parse(source).ok()?;
            let (_, table) = crate::compiler::declared_table(&stmts, name)?;
            let first = super::sql::Arg {
                label: None,
                shape: super::sql::Shape::Text(table),
            };
            let from = libraries.get(&self.imported_uri(
                uri,
                imports.get(link.alias.as_ref()).copied().flatten()?,
                &link.alias,
            )?)?;
            let template = from.iter().find_map(|library| {
                let declared = library
                    .symbols
                    .iter()
                    .find(|s| s.name == "modelSql" && s.exported && s.kind == "constant")?;
                super::sql::template(&library.source[declared.span.clone()])
            })?;
            clauses.apply(&template, &["table".into()], &[first]);
            clauses.lines()
        })
    }

    pub(super) fn navigate(
        &self,
        uri: &str,
        a: &Analysis<'_>,
        at: usize,
        method: &str,
        params: &Value,
    ) -> Option<Value> {
        if method == "textDocument/definition"
            && let Some((_, path, alias)) = a
                .imports
                .iter()
                .find(|(span, _, _)| span.start <= at && at <= span.end)
            && let Some(target) = self.workspace.imported(uri, alias, path)
        {
            let start = json!({"line":0,"character":0});
            return Some(json!({"uri":target,"range":{"start":start,"end":start}}));
        }
        if a.selected(at).is_none()
            && let Some(answer) = self.segment(uri, a, at, method)
        {
            return Some(answer);
        }
        let target;
        let external;
        let (file, source, id, span) = if let Some(u) = a.selected(at) {
            (uri, a, u.id, &u.span)
        } else if let Some(u) = a
            .external
            .iter()
            .find(|u| u.span.start <= at && at <= u.span.end)
            && let Some(owner) = match &u.alias {
                Some(alias) => a
                    .unique_imports()
                    .get(alias.as_ref())
                    .copied()
                    .flatten()
                    .and_then(|path| self.imported_uri(uri, path, alias)),
                None => self.workspace.files.get(uri).map(|s| s.owner.clone()),
            }
        {
            target = owner;
            let public = u.alias.is_some();
            let Some((file, analysis, id)) = self
                .declaration(&target, u.name, u.call, public)
                .or_else(|| {
                    a.listed
                        .contains_key(u.name)
                        .then(|| self.declaration(&target, u.name, !u.call, public))?
                })
            else {
                return a.at(method, uri, params, at, &self.docs);
            };
            if u.scoped && !analysis.symbols[id].scope_child {
                return a.at(method, uri, params, at, &self.docs);
            }
            external = analysis;
            (file, &external, id, &u.span)
        } else {
            return a.at(method, uri, params, at, &self.docs);
        };
        let s = &source.symbols[id];
        Some(match method {
            "textDocument/definition" => json!({"uri":file,"range":source.range(&s.selection)}),
            "textDocument/hover" => {
                let mut text = format!("{}\n\n{}", s.signature, s.docs)
                    .trim_end()
                    .to_owned();
                if let Some(lines) = self.query_sql(uri, a, at) {
                    text.push_str("\n\nSQL (? are bound values):\n");
                    text.push_str(&lines.join("\n"));
                }
                json!({"range":a.range(span),"text":text})
            }
            "textDocument/references" => self.references(file, source, id, params),
            "textDocument/prepareRename" | "textDocument/rename"
                if !self.renameable(file, source, s)
                    || file != uri && !self.workspace.files.contains_key(uri) =>
            {
                Value::Null
            }
            "textDocument/prepareRename" => json!({
                "range":a.range(span),
                // `Outer.Name` is renamed by its last part.
                "placeholder":s.name.rsplit('.').next(),
            }),
            "textDocument/rename" => self.rename(file, source, id, params["newName"].as_str()?)?,
            "textDocument/typeDefinition" => {
                let ty = s.ty.trim_end_matches('?');
                let public = self.owner(uri) != self.owner(file);
                // `Outer.Name` is one type of this file or of a listed import.
                let imported = ty
                    .split_once('.')
                    .filter(|_| !source.types.contains_key(ty));
                let imported = imported.map(|(first, name)| match source.listed.get(first) {
                    Some(alias) => (alias.as_ref(), ty),
                    None => (first, name),
                });
                let resolved = if let Some((alias, name)) = imported {
                    source.unique_imports().get(alias).copied().flatten()
                        .and_then(|path| self.imported_uri(file,path,alias))
                        .and_then(|owner| self.declaration(&owner,name,false,true)
                            .map(|(part,a,id)| json!({"uri":part,"range":a.range(&a.symbols[id].selection)})))
                } else {
                    self.declaration(self.owner(file),ty,false,public)
                        .map(|(part,a,id)| json!({"uri":part,"range":a.range(&a.symbols[id].selection)}))
                };
                resolved.unwrap_or_default()
            }
            _ => return None,
        })
    }
}
