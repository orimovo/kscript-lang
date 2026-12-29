//! Bounded document requests. Query only open buffers and approved snapshots.
use super::{
    Server,
    analysis::{Analysis, comment},
    offset,
};
use crate::json::json;
#[cfg(feature = "fmt")]
use crate::syntax;
use crate::values::{MAX_BYTES, TYPES};
use serde_json::Value;

pub(super) fn local_file(uri: &str) -> Option<(&str, &str)> {
    if !uri.starts_with("file:///") || uri.contains(['?', '#', '\\']) {
        return None;
    }
    uri.rsplit_once('/')
}

fn folder(uri: &str) -> Option<&str> {
    local_file(uri).map(|(dir, _)| dir)
}

/// The import that leads from the file `from` to the script `to`, when every
/// part of it can be written.
pub(super) fn relative(from: &str, to: &str) -> Option<String> {
    let from: Vec<&str> = folder(from)?.split('/').collect();
    let (dir, name) = local_file(to)?;
    let dir: Vec<&str> = dir.split('/').collect();
    let shared = from.iter().zip(&dir).take_while(|(a, b)| a == b).count();
    let mut path = "../".repeat(from.len() - shared);
    for part in &dir[shared..] {
        path = path + part + "/";
    }
    path += name;
    let written = path.trim_start_matches("../");
    script_path(written).then(|| {
        if path.starts_with("../") {
            path
        } else {
            format!("./{path}")
        }
    })
}

pub(super) fn script_path(path: &str) -> bool {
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
        for (open, close) in &self.pairs {
            pairs.push((open.start, close.start, false));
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
        // A view's fence is HTML to the grammar, so only its KScript gets
        // tokens, not one string over the whole fence.
        let mut tokens: Vec<(usize, &str)> = self
            .tokens
            .iter()
            .filter(|&&(i, t)| {
                !((t.starts_with("```") || crate::syntax::is_markup(t))
                    && self
                        .fences
                        .iter()
                        .any(|f| i <= f.body.start && f.body.end <= i + t.len()))
            })
            .chain(&self.fence_tokens)
            .copied()
            .collect();
        tokens.sort_unstable_by_key(|&(i, _)| i);
        let mut significant = tokens.clone();
        significant.retain(|&(_, t)| !comment(t));
        for (i, t) in tokens {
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
            } else if crate::syntax::pattern_parts(t).is_some() {
                // A client that knows no patterns shows text.
                let known = names.iter().any(|name| name == "regexp");
                if known { "regexp" } else { "string" }
            } else if t.starts_with(|c: char| c.is_ascii_digit()) {
                "number"
            } else if matches!(
                t,
                "fn" | "let"
                    | "var"
                    | "const"
                    | "if"
                    | "else"
                    | "try"
                    | "catch"
                    | "when"
                    | "finally"
                    | "throw"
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
                    | "struct"
                    | "enum"
                    | "type"
                    | "with"
                    | "true"
                    | "false"
                    | "null"
            ) || contextual_keyword(&significant, i)
                || starts_expression(self.source, &significant, i)
            {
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

    fn links(&self, server: &Server, uri: &str) -> Value {
        let mut links = vec![];
        if let Some((base, _)) = local_file(uri) {
            for (span, path, alias) in self.imports.iter().take(64) {
                if server.workspace.selected() {
                    if let Some(target) = server.workspace.imported(uri, alias, path) {
                        links.push(json!({"range":self.range(span),"target":target}));
                    }
                    continue;
                }
                // F17 app listings are project-relative without "./".
                if let Some(path) = path
                    .strip_prefix("./")
                    .or_else(|| alias.starts_with('#').then_some(path.as_str()))
                    && script_path(path)
                {
                    links.push(json!({"range":self.range(span),"target":format!("{base}/{path}")}));
                }
            }
        }
        json!(links)
    }

    /// How often each function and type is used, in the open file and, for
    /// one that others can see, in the project around it.
    fn lenses(&self, server: &Server, uri: &str) -> Value {
        let ids: Vec<usize> = self
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, s)| matches!(s.kind, "function" | "type" | "interface" | "enum"))
            .take(128)
            .map(|(id, _)| id)
            .collect();
        let mut refs = vec![vec![]; ids.len()];
        let mut remaining = MAX_BYTES / 2;
        // A reply that is too large keeps the counts of what it could hold.
        let _ = server.each_occurrence(uri, self, &ids, false, |place, file, source, span| {
            if file != uri || *span != self.symbols[ids[place]].selection {
                remaining = remaining.checked_sub(file.len() + 256)?;
                refs[place].push(json!({"uri":file,"range":source.range(span)}));
            }
            Some(())
        });
        let items: Vec<_> = ids
            .iter()
            .zip(refs)
            .filter(|(_, refs)| !refs.is_empty())
            .map(|(&id, refs)| {
                json!({"range":self.range(&self.symbols[id].selection),"references":refs})
            })
            .collect();
        json!(items)
    }

    /// The edit that puts one mistake right.
    fn fix(&self, issue: &Value, selection: &super::analysis::Span) -> Option<Value> {
        let start = issue["start"].as_u64()? as usize;
        let end = issue["end"].as_u64()? as usize;
        if start > selection.end
            || selection.start > end
            || !self.source.is_char_boundary(start)
            || !self.source.is_char_boundary(end)
        {
            return None;
        }
        let edit = crate::fixes::edit(self.source, issue)?;
        let name = match issue["code"].as_str() {
            Some("KS_MATCH") => "Add the missing match arms",
            Some("KS_UNUSED") => "Remove the unused import",
            _ => &*edit.text,
        };
        let range = self.range(&(edit.start..edit.end));
        Some(json!({"name":name,"kind":"quickfix","range":range,"newText":edit.text}))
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
            let (kind, before, after) = if u.write
                && s.selection != u.span
                && self.doc.issues.iter().any(|issue| {
                    issue["code"] == "KS_IMMUTABLE"
                        && issue["start"].as_u64() == Some(u.span.start as u64)
                }) {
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
        if only.is_none_or(|items| items.iter().any(|v| v.as_str() == Some("quickfix"))) {
            let issues = self.doc.issues.iter().chain(&self.doc.notes);
            edits.extend(issues.filter_map(|issue| self.fix(issue, &selection)));
        }
        // `@deprecated(use: name)`: replace a flagged use with the named one.
        if only.is_none_or(|items| items.iter().any(|v| v.as_str() == Some("quickfix")))
            && let Ok(module) = crate::modules::memory_source(self.source, false)
        {
            for w in crate::doc::warnings(std::slice::from_ref(&module)) {
                let (Some(start), Some(end), Some(target)) = (
                    w["start"].as_u64().map(|n| n as usize),
                    w["end"].as_u64().map(|n| n as usize),
                    w["use"].as_str(),
                ) else {
                    continue;
                };
                if w["code"] == "KS_DEPRECATED"
                    && start <= selection.end
                    && selection.start <= end
                    && self.source.is_char_boundary(start)
                    && self.source.is_char_boundary(end)
                {
                    edits.push(json!({"name":target,"kind":"quickfix","range":self.range(&(start..end)),"newText":target}));
                }
            }
        }
        Some(json!({"uri":uri,"actions":edits}))
    }

    #[cfg(feature = "fmt")]
    fn formatted(&self, fences: bool, settings: &crate::fmt_settings::Settings) -> Value {
        let style = syntax::Style {
            indent: settings.indent,
            width: settings.width,
        };
        let Ok(text) = syntax::format_with(self.source, style) else {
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
                // A longer fence holds a shorter one, and ends with as many.
                let marks = t.len() - t.trim_start_matches('`').len();
                let (language, rest) = t[marks..].split_once('\n')?;
                let end = i + t.len() - marks;
                let start = i + t.len() - rest.len();
                // The words after `json` name its type.
                let language = language.split_whitespace().next().unwrap_or("");
                // A block whose pieces cannot all be named is left as typed.
                let holes = super::holes::holes(language, &text[start..end])?;
                Some(json!({
                    "language":language, "text":&text[start..end],
                    "start":text[..start].encode_utf16().count(),
                    "end":text[..end].encode_utf16().count(), "indent":"", "length":marks,
                    "holes":holes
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
        let mut doc = super::Document::new(self.doc.version, picked, self.doc.test_source);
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

impl Server {
    // Preserve the original import directory and quote style. Only replace
    // a simple filename, using checked edges for a selected project.
    fn renamed_files(&self, params: &Value) -> Option<Value> {
        let files = params["files"].as_array()?;
        if files.len() > 64 {
            return None;
        }
        let mut renames = std::collections::HashMap::new();
        let mut moves = std::collections::HashMap::new();
        for file in files {
            let old = file["oldUri"].as_str()?;
            let new = file["newUri"].as_str()?;
            if let (Some((dir, old_name)), Some((new_dir, new_name))) =
                (local_file(old), local_file(new))
                // Another folder is followed only where the graph says what
                // each import leads to, and only inside the granted folder.
                && (dir == new_dir && old_name != new_name
                    || dir != new_dir
                        && self.workspace.selected()
                        && self.workspace.path(new).is_some())
                && script_path(old_name)
                && script_path(new_name)
                && new_name.len() <= 255
            {
                if self.workspace.selected() {
                    let Some(file) = self.workspace.files.get(old) else {
                        continue;
                    };
                    file.current(self.documents.contains_key(old))?;
                    self.workspace.check_policy(old)?;
                }
                if renames.insert((dir, old_name), new_name).is_some() {
                    return None;
                }
                moves.insert(old, new);
            }
        }
        let mut changes = serde_json::Map::new();
        let mut budget = MAX_BYTES / 2;
        for (uri, doc) in self.snapshots() {
            let Some((dir, _)) = local_file(uri) else {
                continue;
            };
            let analysis = Analysis::new(doc);
            let mut edits = vec![];
            let from = moves.get(uri.as_str()).copied().unwrap_or(uri);
            for (span, path, alias) in &analysis.imports {
                if self.workspace.selected()
                    && (path.starts_with("./") || path.starts_with("../"))
                    && &analysis.source[span.clone()] == path
                    && let Some(target) = self.workspace.imported(uri, alias, path)
                    && let to = moves.get(target).copied().unwrap_or(target)
                    && (folder(from) != folder(uri) || folder(to) != folder(target))
                {
                    if let Some(written) = relative(from, to).filter(|written| written != path) {
                        budget = budget.checked_sub(256 + written.len())?;
                        edits.push(json!({"range":analysis.range(span),"newText":written}));
                    }
                    continue;
                }
                let (directory, name) = if self.workspace.selected() {
                    let Some(target) = self.workspace.imported(uri, alias, path) else {
                        continue;
                    };
                    local_file(target)?
                } else {
                    let Some(name) = path.strip_prefix("./") else {
                        continue;
                    };
                    (dir, name)
                };
                if let Some(new_name) = renames.get(&(directory, name))
                    && let Some(prefix) = path.strip_suffix(name)
                    && (prefix.starts_with("./") || prefix.starts_with("../"))
                    && prefix.ends_with('/')
                    && &analysis.source[span.clone()] == path
                {
                    budget = budget.checked_sub(256 + prefix.len() + new_name.len())?;
                    edits.push(json!({"range":analysis.range(span),"newText":format!("{prefix}{new_name}")}));
                }
            }
            if !edits.is_empty() {
                if self.workspace.selected() && !self.workspace.editable(uri) {
                    return None;
                }
                if let Some(file) = self.workspace.files.get(uri) {
                    file.current(self.documents.contains_key(uri))?;
                }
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
            for (_, s) in analysis.symbols.iter().enumerate().filter(|&(id, s)| {
                s.parent.is_none()
                    && !analysis.constructor(id)
                    && !matches!(s.kind, "slot" | "action")
                    && s.name.to_lowercase().contains(&query)
            }) {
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
            "kscript/workspaceFiles" => {
                return Some(Value::Object(
                    self.workspace
                        .files
                        .iter()
                        .map(|(uri, file)| {
                            (uri.clone(), json!(crate::modules::digest(&file.doc.text)))
                        })
                        .collect(),
                ));
            }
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
            // The pieces of a block's new text, as for the block as typed.
            #[cfg(feature = "fmt")]
            "kscript/holes" => {
                let language = params["language"].as_str()?;
                let text = params["text"].as_str()?;
                return Some(json!({"holes":super::holes::holes(language, text)}));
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
            | "textDocument/rename"
            | "textDocument/prepareRename"
            | "textDocument/documentLink"
            | "textDocument/documentSymbol" => self.snapshot(uri)?,
            _ => self.documents.get(uri)?,
        };
        let a = Analysis::analyze(doc, Some((self, uri)));
        let answer = match method {
            "textDocument/completion" => {
                let caret = offset(a.source, &params["position"])?;
                // With nothing typed, the file often does not parse, and then
                // its names are not known. A name at the caret brings them.
                let word = |c: char| c.is_alphanumeric() || c == '_';
                let mut filled = a.source.to_owned();
                filled.insert(caret, '_');
                let filled = (!a.source[..caret].ends_with(word)
                    && crate::syntax::parse(a.source).is_err()
                    && crate::syntax::parse(&filled).is_ok())
                .then(|| super::Document::new(doc.version, filled, doc.test_source));
                let named = filled
                    .as_ref()
                    .map(|filled| Analysis::analyze(filled, Some((self, uri))));
                let named = named.as_ref().unwrap_or(&a);
                if let Some(answer) = self
                    .import_complete(uri, &a, caret)
                    .or_else(|| self.migration_names(uri, &a, caret))
                    .or_else(|| self.mask_symbols(&a, caret))
                    .or_else(|| self.doc_complete(&a, caret))
                    .or_else(|| named.fence_complete(caret))
                    .or_else(|| a.route_complete(self, uri, caret))
                {
                    return Some(answer);
                }
                let answer = doc.complete(self, uri, &params["position"])?;
                let mut answer = named.enrich(answer, caret, &self.docs);
                self.offer_imports(uri, &a, caret, &mut answer);
                answer
            }
            "textDocument/signatureHelp" => {
                let at = offset(a.source, &params["position"])?;
                a.block_signature(self, uri, at)
                    .or_else(|| self.imported_signature(uri, &a, at))
                    .unwrap_or_else(|| a.signature(at, &self.docs))
            }
            "textDocument/foldingRange" => a.folding(),
            "textDocument/semanticTokens/full" => a.semantic(&self.legend)?,
            "textDocument/documentLink" => a.links(self, uri),
            "textDocument/codeLens" => json!({"uri":uri,"lenses":a.lenses(self, uri)}),
            "textDocument/codeAction" => {
                let mut answer = a.actions(uri, params)?;
                let only = params["context"]["only"].as_array();
                if only.is_none_or(|items| items.iter().any(|v| v == "quickfix"))
                    && let Some(selection) = a.requested_range(params)
                    && let Some(actions) = answer["actions"].as_array_mut()
                {
                    actions.extend(self.import_fixes(uri, &a, &selection));
                }
                if self.file_actions
                    && only.is_none_or(|items| {
                        items
                            .iter()
                            .any(|v| v.as_str().is_some_and(|k| "refactor.move".starts_with(k)))
                    })
                    && let Some(actions) = answer["actions"].as_array_mut()
                {
                    // A file that is there already is never written over.
                    actions.extend(a.move_type(uri, params).filter(|action| {
                        action["edit"]["documentChanges"][0]["uri"]
                            .as_str()
                            .and_then(|target| self.workspace.path(target))
                            .is_none_or(|(_, path)| !path.exists())
                    }));
                }
                answer
            }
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
                let fences = method == "kscript/formatWithFences";
                match self.workspace.fmt_settings(uri) {
                    Some(settings) => a.formatted(fences, &settings),
                    // The project leaves this file alone.
                    None => Value::Null,
                }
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
            | "textDocument/references"
            | "textDocument/prepareRename"
            | "textDocument/rename" => self.navigate(
                uri,
                &a,
                offset(a.source, &params["position"])?,
                method,
                params,
            )?,
            _ => a.at(
                method,
                uri,
                params,
                offset(a.source, &params["position"])?,
                &self.docs,
            )?,
        };
        if method != "textDocument/hover" {
            return Some(answer);
        }
        Some(explained(
            &a,
            offset(a.source, &params["position"])?,
            answer,
        ))
    }
}

/// A hover also says why a mistake under the caret is one.
fn explained(a: &Analysis<'_>, at: usize, mut answer: Value) -> Value {
    let said = super::checks::explanations(a.doc, at);
    if said.is_empty() {
        return answer;
    }
    let text = said.join("\n\n");
    match answer["text"].as_str() {
        Some(shown) => answer["text"] = json!(format!("{shown}\n\n{text}")),
        None => answer = json!({"range":a.range(&(at..at)),"text":text}),
    }
    answer
}

// `match`, `parallel`, `spawn` and `await` are keywords where an expression
// begins with them, and ordinary names elsewhere, as the parser reads them.
fn starts_expression(source: &str, tokens: &[(usize, &str)], at: usize) -> bool {
    let Ok(k) = tokens.binary_search_by_key(&at, |&(i, _)| i) else {
        return false;
    };
    let word = tokens[k].1;
    if !matches!(word, "match" | "parallel" | "spawn" | "await") {
        return false;
    }
    let before = k.checked_sub(1).map_or("", |k| tokens[k].1);
    if matches!(before, "." | "->" | "?->" | "let" | "var" | "const" | "fn") {
        return false;
    }
    let (start, next) = tokens.get(k + 1).copied().unwrap_or((source.len(), ""));
    let same_line = source
        .get(at + word.len()..start)
        .is_some_and(|between| !between.contains('\n'));
    match word {
        "match" => !matches!(
            next,
            "" | "(" | "." | "->" | "=" | ":" | "," | ")" | "]" | "}"
        ),
        "parallel" => {
            same_line
                && next == "{"
                && !matches!(before, "if" | "while" | "struct" | "interface" | "as")
        }
        _ => {
            same_line
                && next.starts_with(|c: char| c.is_alphabetic() || c == '_')
                && !matches!(
                    next,
                    "and" | "or" | "in" | "is" | "as" | "if" | "else" | "catch" | "with" | "where"
                )
        }
    }
}

// Words that are keywords only where a declaration puts them.
pub(super) fn contextual_keyword(tokens: &[(usize, &str)], at: usize) -> bool {
    let Ok(k) = tokens.binary_search_by_key(&at, |&(i, _)| i) else {
        return false;
    };
    let near = |offset: isize| {
        k.checked_add_signed(offset)
            .and_then(|k| tokens.get(k))
            .map_or("", |&(_, t)| t)
    };
    let word = |t: &str| t.starts_with(|c: char| c.is_alphabetic() || c == '_');
    match tokens[k].1 {
        "json" => word(near(1)) && near(2) == "for",
        "for" => near(-2) == "json",
        "strict" => near(1) == "{" && near(-2) == "for",
        "reads" => near(-2) == ")" && near(-1) == "->" && near(1) == "(",
        "error" => word(near(1)) && matches!(near(2), "{" | "("),
        "status" | "exposed" => {
            (3..=8).any(|n| near(-n) == "error" && word(near(1 - n)) && near(2 - n) == "(")
        }
        "private" => near(-1) == ":" && word(near(1)),
        "set" => near(-1) == "private",
        "can" => near(-1) == "->" && near(1) == "(",
        _ => false,
    }
}
