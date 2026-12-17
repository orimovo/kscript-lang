//! Navigation uses already resolved edges, never a client-supplied file path.
use super::{
    Server,
    analysis::{Analysis, Span, Symbol},
    features::{local_file, script_path},
};
use crate::values::MAX_BYTES;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

impl Analysis<'_> {
    // Avoid rescanning the whole import list for each alias in a document
    // containing incomplete or duplicate declarations.
    pub(super) fn unique_imports(&self) -> std::collections::HashMap<&str, Option<&str>> {
        let mut aliases = std::collections::HashMap::new();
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

    // A module and its contract parts share one namespace. External clients
    // only see public declarations, including those in the parts.
    fn declaration<'a>(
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
            if !document.text.contains(name) {
                continue;
            }
            let analysis = Analysis::new(document);
            let mut matching = analysis.symbols.iter().enumerate().filter(|(_, s)| {
                s.name == name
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
        let symbol = &a.symbols[id];
        for usage in a.uses.iter().filter(|u| u.id == id) {
            add(uri, a, &usage.span)?;
        }
        if !symbol.exported && !matches!(symbol.kind, "enum" | "interface" | "type") {
            return Some(());
        }
        let owner = self.owner(uri);
        for (other, doc) in self.snapshots() {
            if other == uri
                || project_only && !self.workspace.files.contains_key(other)
                || !(doc.text.contains(&symbol.name)
                    || matches!(symbol.name.as_str(), "block" | "field") && doc.text.contains('{')
                    || ["optional", "required", "modify", "guard"]
                        .iter()
                        .any(|prefix| {
                            crate::compiler::scope_member(&symbol.name, prefix)
                                .is_some_and(|member| doc.text.contains(&member))
                        }))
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
                    (symbol.exported && target == owner).then_some(alias)
                })
                .collect();
            for usage in &other_doc.external {
                if usage.call == (symbol.kind == "function")
                    && (!usage.scoped || symbol.scope_child)
                    && usage.name == symbol.name
                    && usage
                        .alias
                        .as_deref()
                        .map_or(same, |alias| aliases.contains(alias))
                {
                    add(other, &other_doc, &usage.span)?;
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
        for (file, mut spans) in spans {
            spans.sort_unstable_by_key(|s| s.start);
            let source = Analysis::new(self.snapshot(&file)?);
            let (text, edits) = source.edits(&spans, name, project)?;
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
        let protocol = |f: &Symbol| {
            f.kind == "function"
                && f.exported
                && (matches!(f.name.as_str(), "block" | "docblock")
                    || (project || a.functions.contains_key("block"))
                        && f.parameters
                            .first()
                            .is_some_and(|&p| a.symbols[p].name == "self"))
        };
        (project || a.doc.valid)
            && !matches!(s.kind, "property" | "enumMember" | "builder")
            && !protocol(s)
            && !(s.kind == "parameter"
                && s.parent.is_some_and(|p| {
                    let f = &a.symbols[p];
                    project && f.exported || protocol(f)
                }))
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
            let Some((file, analysis, id)) =
                self.declaration(&target, u.name, u.call, u.alias.is_some())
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
                json!({"range":a.range(span),"text":format!("{}\n\n{}",s.signature,s.docs).trim_end()})
            }
            "textDocument/references" => self.references(file, source, id, params),
            "textDocument/prepareRename" | "textDocument/rename"
                if !self.renameable(file, source, s)
                    || file != uri && !self.workspace.files.contains_key(uri) =>
            {
                Value::Null
            }
            "textDocument/prepareRename" => json!({"range":a.range(span),"placeholder":s.name}),
            "textDocument/rename" => self.rename(file, source, id, params["newName"].as_str()?)?,
            "textDocument/typeDefinition" => {
                let ty = s.ty.trim_end_matches('?');
                let public = self.owner(uri) != self.owner(file);
                let resolved = if let Some((alias, name)) = ty.split_once('.') {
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
