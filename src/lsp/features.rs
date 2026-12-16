//! Bounded document requests. Query only open buffers and approved snapshots.
use super::{
    Server,
    analysis::{Analysis, comment},
    offset,
};
#[cfg(feature = "fmt")]
use crate::syntax;
use crate::values::{MAX_BYTES, TYPES};
use serde_json::{Value, json};

fn local_file(uri: &str) -> Option<(&str, &str)> {
    if !uri.starts_with("file:///") || uri.contains(['?', '#', '\\']) {
        return None;
    }
    uri.rsplit_once('/')
}

fn script_path(path: &str) -> bool {
    path.ends_with(".kscript")
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
}

impl Analysis<'_> {
    fn folding(&self) -> Value {
        let mut pairs = vec![];
        let mut stack = vec![];
        for &(i, t) in &self.tokens {
            match t {
                "{" | "[" | "(" => stack.push(i),
                "}" | "]" | ")" => {
                    if let Some(start) = stack.pop() {
                        pairs.push((start, i, false))
                    }
                }
                _ if t.starts_with("/*") || t.starts_with("```") => {
                    pairs.push((i, i + t.len(), comment(t)))
                }
                _ => {}
            }
        }
        pairs.sort_unstable();
        let items: Vec<_> = pairs
            .into_iter()
            .filter_map(|(a, b, is_comment)| {
                let start = self.position(a);
                let end = self.position(b);
                if start["line"] == end["line"] {
                    return None;
                }
                let mut item = json!({
                    "startLine":start["line"], "endLine":end["line"],
                    "startCharacter":start["character"], "endCharacter":end["character"]
                });
                if is_comment {
                    item["kind"] = json!("comment");
                }
                Some(item)
            })
            .take(1024)
            .collect();
        json!(items)
    }

    fn semantic(&self, legend: &Value) -> Option<Value> {
        let names = legend["tokenTypes"].as_array()?;
        let mut output = Vec::new();
        let mut previous = (0, 0);
        for &(i, t) in &self.tokens {
            let usage = self
                .uses
                .binary_search_by_key(&i, |u| u.span.start)
                .ok()
                .map(|j| &self.uses[j]);
            let mut declaration = false;
            let category = if let Some(u) = usage {
                let s = &self.symbols[u.id];
                declaration = s.selection == u.span;
                if s.kind == "constant" {
                    "variable"
                } else {
                    s.kind
                }
            } else if let Some((_, name)) = self.builtin.get(&i) {
                if name.contains("->") {
                    "method"
                } else if name.contains('.') {
                    "property"
                } else if TYPES.contains(&t) {
                    "type"
                } else {
                    "function"
                }
            } else if comment(t) {
                "comment"
            } else if t.starts_with(['\'', '"', '`', '@']) {
                "string"
            } else if t.starts_with(|c: char| c.is_ascii_digit()) {
                "number"
            } else if matches!(
                t,
                "fn" | "let"
                    | "var"
                    | "const"
                    | "if"
                    | "else"
                    | "while"
                    | "for"
                    | "in"
                    | "not"
                    | "and"
                    | "or"
                    | "break"
                    | "continue"
                    | "return"
                    | "echo"
                    | "import"
                    | "as"
                    | "export"
                    | "interface"
                    | "enum"
                    | "type"
                    | "with"
                    | "true"
                    | "false"
                    | "null"
            ) {
                "keyword"
            } else {
                continue;
            };
            let Some(kind) = names.iter().position(|name| name == category) else {
                continue;
            };
            let mut lines = super::starts(t).peekable();
            while let Some(start) = lines.next() {
                let end = lines.peek().copied().unwrap_or(t.len());
                let width = t[start..end]
                    .trim_end_matches(['\n', '\r'])
                    .encode_utf16()
                    .count() as u64;
                if width == 0 {
                    continue;
                }
                let p = self.position(i + start);
                let (row, col) = (p["line"].as_u64()?, p["character"].as_u64()?);
                let delta = if previous.0 == row {
                    col.checked_sub(previous.1)?
                } else {
                    col
                };
                output.extend([
                    row.checked_sub(previous.0)?,
                    delta,
                    width,
                    kind as u64,
                    u64::from(declaration),
                ]);
                previous = (row, col);
                if output.len() == 10000 {
                    return Some(json!(output));
                }
            }
        }
        Some(json!(output))
    }

    fn links(&self, uri: &str) -> Value {
        let mut links = vec![];
        if let Some((base, _)) = local_file(uri) {
            for (span, path, _) in self.imports.iter().take(64) {
                if let Some(path) = path.strip_prefix("./")
                    && script_path(path)
                {
                    links.push(json!({"range":self.range(span),"target":format!("{base}/{path}")}));
                }
            }
        }
        json!(links)
    }

    fn lenses(&self, uri: &str) -> Value {
        let mut items = vec![];
        let mut remaining = MAX_BYTES / 2;
        for (id, s) in self
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, s)| matches!(s.kind, "function" | "type" | "interface" | "enum"))
            .take(128)
        {
            let mut refs = vec![];
            for u in self
                .uses
                .iter()
                .filter(|u| u.id == id && u.span != s.selection)
            {
                let Some(budget) = remaining.checked_sub(uri.len() + 256) else {
                    return json!(items);
                };
                remaining = budget;
                refs.push(json!({"uri":uri,"range":self.range(&u.span)}));
            }
            if !refs.is_empty() {
                items.push(json!({"range":self.range(&s.selection),"references":refs}));
            }
        }
        json!(items)
    }

    fn actions(&self, uri: &str, params: &Value) -> Option<Value> {
        let selection = self.requested_range(params)?;
        let mut edits = vec![];
        let only = params["context"]["only"].as_array();
        for u in self
            .uses
            .iter()
            .filter(|u| u.span.start <= selection.end && selection.start <= u.span.end)
            .take(64)
        {
            let s = &self.symbols[u.id];
            let (kind, before, after) = if self.doc.issue["code"] == "KS_IMMUTABLE"
                && u.write
                && s.selection != u.span
                && self.doc.issue["start"].as_u64() == Some(u.span.start as u64)
            {
                ("quickfix", "let", "var")
            } else if self.doc.valid
                && s.selection == u.span
                && !self
                    .uses
                    .iter()
                    .any(|r| r.id == u.id && r.write && r.span != s.selection)
            {
                ("refactor.rewrite", "var", "let")
            } else {
                continue;
            };
            if self.source[s.span.start..].starts_with(before)
                && only.is_none_or(|items| {
                    items
                        .iter()
                        .any(|v| v.as_str().is_some_and(|p| kind.starts_with(p)))
                })
            {
                edits.push(json!({"name":s.name,"kind":kind,"range":self.range(&(s.span.start..s.span.start+before.len())),"newText":after}));
            }
        }
        Some(json!({"uri":uri,"actions":edits}))
    }

    #[cfg(feature = "fmt")]
    fn formatted(&self, fences: bool) -> Value {
        let Ok(text) = syntax::format(self.source) else {
            return Value::Null;
        };
        if !fences {
            if text == self.source {
                return Value::Null;
            }
            return json!({"range":self.range(&(0..self.source.len())),"newText":text});
        }
        // Preserve raw bodies exactly, regardless of the package handling the fence.
        let blocks: Vec<_> = syntax::editor_tokens(&text)
            .filter(|(_, t)| t.starts_with("```"))
            .take(128)
            .filter_map(|(i, t)| {
                let (language, rest) = t[3..].split_once('\n')?;
                let end = i + t.len() - 3;
                let start = i + t.len() - rest.len();
                Some(json!({
                    "language":language.trim(), "text":&text[start..end],
                    "start":text[..start].encode_utf16().count(),
                    "end":text[..end].encode_utf16().count(), "indent":"", "length":3
                }))
            })
            .collect();
        json!({"text":text,"version":self.doc.version,"fences":blocks})
    }

    fn suggestion(&self, uri: &str, params: &Value, docs: &[Value]) -> Option<Value> {
        let r = self.requested_range(params)?;
        let text = params["text"].as_str()?;
        let mut picked = self.source.to_owned();
        picked.replace_range(r.clone(), text);
        if picked.len() > MAX_BYTES {
            return None;
        }
        let mut doc = super::Document::new(self.doc.version, picked);
        let _ = doc.check();
        let next = Analysis::new(&doc);
        let at = r.start + text.find(|c: char| c.is_alphabetic() || c == '_')?;
        if let Some(u) = next.selected(at) {
            let s = &next.symbols[u.id];
            if let Some(original) = self.symbols.iter().find(|o| {
                o.kind == s.kind && o.name == s.name && o.selection.start == s.selection.start
            }) {
                return Some(
                    json!({"definition":{"uri":uri,"range":self.range(&original.selection)}}),
                );
            }
        }
        let mut answer = next.at("kscript/docsAt", uri, params, at, docs)?;
        if let Some(obj) = answer.as_object_mut() {
            obj.remove("range");
        }
        Some(answer)
    }
}

impl Analysis<'_> {
    // Avoid rescanning the whole import list for each alias in a document
    // containing incomplete or duplicate declarations.
    fn unique_imports(&self) -> std::collections::HashMap<&str, Option<&str>> {
        let mut aliases = std::collections::HashMap::new();
        for (_, path, alias) in &self.imports {
            aliases
                .entry(alias.as_str())
                .and_modify(|path| *path = None)
                .or_insert(Some(path.as_str()));
        }
        aliases
    }

    // Resolve only an unshadowed, directly qualified member. The lexer keeps
    // comments and quoted text out of both definition and reference queries.
    fn member(&self, index: usize) -> Option<(&str, bool)> {
        let mut prior = self.tokens[..index]
            .iter()
            .rev()
            .filter(|(_, t)| !comment(t));
        if prior.next()?.1 != "." {
            return None;
        }
        let &(start, alias) = prior.next()?;
        if matches!(prior.next().map(|(_, t)| *t), Some("." | "?." | "->"))
            || self
                .uses
                .binary_search_by_key(&start, |u| u.span.start)
                .is_ok()
        {
            return None;
        }
        let call = self.tokens[index + 1..]
            .iter()
            .find(|(_, t)| !comment(t))
            .is_some_and(|(_, t)| *t == "(");
        Some((alias, call))
    }
}

impl Server {
    fn imported_uri(&self, uri: &str, path: &str, alias: &str) -> Option<String> {
        if let Some(target) = self.workspace.imported(uri, alias, path) {
            return Some(target.into());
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

    fn exported<'a>(
        &'a self,
        target: &'a str,
        name: &str,
        call: bool,
    ) -> Option<(&'a str, Analysis<'a>, usize)> {
        let parts = self
            .workspace
            .files
            .get(target)
            .into_iter()
            .flat_map(|m| m.parts.iter().map(String::as_str));
        for uri in std::iter::once(target).chain(parts.filter(|_| !call)) {
            let analysis = Analysis::new(self.snapshot(uri)?);
            if let Some(id) = analysis
                .symbols
                .iter()
                .position(|s| s.exported && s.name == name && (s.kind == "function") == call)
            {
                return Some((uri, analysis, id));
            }
        }
        None
    }

    fn references(&self, uri: &str, source: &Analysis<'_>, id: usize, params: &Value) -> Value {
        let symbol = &source.symbols[id];
        let include = params["context"]["includeDeclaration"] != false;
        let mut results = vec![];
        let mut budget = MAX_BYTES / 2;
        let mut add = |uri: &str, range: Value| {
            budget = budget.checked_sub(uri.len() + 256)?;
            results.push(json!({"uri":uri,"range":range}));
            Some(())
        };
        for u in &source.uses {
            if u.id == id
                && (include || u.span != symbol.selection)
                && add(uri, source.range(&u.span)).is_none()
            {
                return json!(results);
            }
        }
        if symbol.exported {
            for (other, doc) in self.snapshots() {
                if other == uri || !doc.text.contains(&symbol.name) {
                    continue;
                }
                let a = Analysis::new(doc);
                let aliases: std::collections::HashSet<_> = a
                    .unique_imports()
                    .into_iter()
                    .filter_map(|(alias, path)| {
                        let target = self.imported_uri(other, path?, alias)?;
                        (target == uri
                            || self
                                .workspace
                                .files
                                .get(&target)
                                .is_some_and(|f| f.parts.iter().any(|p| p == uri)))
                        .then_some(alias)
                    })
                    .collect();
                if aliases.is_empty() {
                    continue;
                }
                for (i, &(start, name)) in a.tokens.iter().enumerate() {
                    if name == symbol.name
                        && let Some((alias, call)) = a.member(i)
                        && aliases.contains(alias)
                        && call == (symbol.kind == "function")
                        && add(other, a.range(&(start..start + name.len()))).is_none()
                    {
                        return json!(results);
                    }
                }
            }
        }
        json!(results)
    }

    fn imported_definition(
        &self,
        uri: &str,
        source: &Analysis<'_>,
        at: usize,
        method: &str,
        params: &Value,
    ) -> Option<Value> {
        let index = source
            .tokens
            .partition_point(|(i, _)| *i <= at)
            .checked_sub(1)?;
        let (start, name) = source.tokens[index];
        if at > start + name.len() {
            return None;
        }
        let (alias, call) = source.member(index)?;
        let path = source.unique_imports().get(alias).copied().flatten()?;
        let target = self.imported_uri(uri, path, alias)?;
        let (mut file, analysis, id) = self.exported(&target, name, call)?;
        let public = &analysis.symbols[id];
        if method == "textDocument/hover" {
            return Some(json!({"range":source.range(&(start..start+name.len())),
                "text":format!("{}\n\n{}",public.signature,public.docs).trim_end()}));
        }
        if method == "textDocument/references" {
            return Some(self.references(file, &analysis, id, params));
        }
        let range = if method == "textDocument/typeDefinition" && call {
            let (part, types, ty) =
                self.exported(&target, public.ty.trim_end_matches('?'), false)?;
            file = part;
            types.range(&types.symbols[ty].selection)
        } else {
            analysis.range(&public.selection)
        };
        Some(json!({"uri":file,"range":range}))
    }

    // Suggest edits only to open buffers. Do not turn the client's URIs into
    // filesystem paths or substitute directory traversals into source text.
    fn renamed_files(&self, params: &Value) -> Option<Value> {
        let files = params["files"].as_array()?;
        if files.len() > 64 {
            return None;
        }
        let mut renames = std::collections::HashMap::new();
        for file in files {
            let old = file["oldUri"].as_str()?;
            let new = file["newUri"].as_str()?;
            if let (Some((dir, old_name)), Some((new_dir, new_name))) =
                (local_file(old), local_file(new))
                && dir == new_dir
                && old_name != new_name
                && script_path(old_name)
                && script_path(new_name)
                && new_name.len() <= 255
            {
                renames.insert((dir, old_name), new_name);
            }
        }
        let mut changes = serde_json::Map::new();
        let mut budget = MAX_BYTES / 2;
        for (uri, doc) in &self.documents {
            let Some((dir, _)) = local_file(uri) else {
                continue;
            };
            let analysis = Analysis::new(doc);
            let mut edits = vec![];
            for (span, path, _) in &analysis.imports {
                if let Some(name) = path.strip_prefix("./")
                    && let Some(new_name) = renames.get(&(dir, name))
                {
                    budget = budget.checked_sub(256 + new_name.len())?;
                    edits.push(
                        json!({"range":analysis.range(span),"newText":format!("./{new_name}")}),
                    );
                }
            }
            if !edits.is_empty() {
                budget = budget.checked_sub(uri.len())?;
                changes.insert(uri.clone(), Value::Array(edits));
            }
        }
        Some(Value::Object(changes))
    }

    fn workspace(&self, query: &str) -> Value {
        let query = query.to_lowercase();
        let mut results = vec![];
        let mut budget = MAX_BYTES / 2;
        for (uri, doc) in self.snapshots() {
            let analysis = Analysis::new(doc);
            for s in analysis
                .symbols
                .iter()
                .filter(|s| s.parent.is_none() && s.name.to_lowercase().contains(&query))
            {
                let Some(rest) = budget.checked_sub(uri.len() + s.name.len() + 256) else {
                    return json!(results);
                };
                budget = rest;
                results.push(json!({"name":s.name,"category":s.kind,"location":{"uri":uri,"range":analysis.range(&s.selection)}}));
                if results.len() == 256 {
                    return json!(results);
                }
            }
        }
        json!(results)
    }

    pub(super) fn query(&self, method: &str, params: &Value) -> Option<Value> {
        match method {
            "workspace/willRenameFiles" => return self.renamed_files(params),
            "workspace/symbol" => return Some(self.workspace(params["query"].as_str()?)),
            "kscript/docs" => {
                return Some(
                    self.docs
                        .iter()
                        .find(|d| d["name"] == params["name"])
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            "kscript/searchDocs" => {
                let query = params["query"].as_str()?.to_lowercase();
                let limit = params["limit"].as_u64().unwrap_or(30).min(100) as usize;
                return Some(json!(
                    self.docs
                        .iter()
                        .filter(|d| d["name"]
                            .as_str()
                            .is_some_and(|s| s.to_lowercase().contains(&query)))
                        .take(limit)
                        .collect::<Vec<_>>()
                ));
            }
            "kscript/docsAssets" | "kscript/runExample" | "kscript/convertExample" => {
                return Some(Value::Null);
            }
            "kscript/manifestOptions" => {
                return Some(
                    if params["textDocument"]["uri"]
                        .as_str()?
                        .ends_with("/kscript.json")
                    {
                        json!(crate::compiler::REFINEMENT_BASES)
                    } else {
                        Value::Null
                    },
                );
            }
            _ => {}
        }
        let uri = params["textDocument"]["uri"].as_str()?;
        let doc = match method {
            "textDocument/hover"
            | "textDocument/definition"
            | "textDocument/typeDefinition"
            | "textDocument/references"
            | "textDocument/documentSymbol" => self.snapshot(uri)?,
            _ => self.documents.get(uri)?,
        };
        let a = Analysis::new(doc);
        Some(match method {
            "textDocument/completion" => {
                let caret = offset(a.source, &params["position"])?;
                a.enrich(
                    doc.complete(self, uri, &params["position"])?,
                    caret,
                    &self.docs,
                )
            }
            "textDocument/foldingRange" => a.folding(),
            "textDocument/semanticTokens/full" => a.semantic(&self.legend)?,
            "textDocument/documentLink" => a.links(uri),
            "textDocument/codeLens" => json!({"uri":uri,"lenses":a.lenses(uri)}),
            "textDocument/codeAction" => a.actions(uri, params)?,
            "textDocument/documentSymbol" => a.outline(),
            "textDocument/inlayHint" => {
                let r = a.requested_range(params)?;
                let hints: Vec<_> = a
                    .hints
                    .iter()
                    .filter(|(at, _, _)| r.start <= *at && *at <= r.end)
                    .take(512)
                    .map(|(at, label, kind)| {
                        json!({
                            "position":a.position(*at),"label":label,"category":kind
                        })
                    })
                    .collect();
                json!(hints)
            }
            #[cfg(feature = "fmt")]
            "textDocument/formatting" | "kscript/formatWithFences" => {
                a.formatted(method == "kscript/formatWithFences")
            }
            "kscript/docsForSuggestion" => a.suggestion(uri, params, &self.docs)?,
            "kscript/blocks" => json!(
                a.blocks
                    .iter()
                    .take(512)
                    .map(|(span, label)| json!({"label":label,"range":a.range(span)}))
                    .collect::<Vec<_>>()
            ),
            "kscript/tests" => json!(
                a.symbols
                    .iter()
                    .filter(|s| s.kind == "function"
                        && s.parameters.is_empty()
                        && s.name
                            .strip_prefix("test")
                            .is_some_and(|name| name.starts_with('_')
                                || name.starts_with(char::is_uppercase)))
                    .take(512)
                    .map(|s| json!({"name":s.name,"range":a.range(&s.span)}))
                    .collect::<Vec<_>>()
            ),
            "textDocument/definition"
            | "textDocument/typeDefinition"
            | "textDocument/hover"
            | "textDocument/references" => {
                let at = offset(a.source, &params["position"])?;
                if let Some(result) = self.imported_definition(uri, &a, at, method, params) {
                    result
                } else if method == "textDocument/references"
                    && let Some(u) = a.selected(at)
                    && a.symbols[u.id].exported
                {
                    self.references(uri, &a, u.id, params)
                } else {
                    a.at(method, uri, params, at, &self.docs)?
                }
            }
            _ => a.at(
                method,
                uri,
                params,
                offset(a.source, &params["position"])?,
                &self.docs,
            )?,
        })
    }
}
