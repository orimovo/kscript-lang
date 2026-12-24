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
        // A renamed or misspelt name: apply the `fix` text.
        if only.is_none_or(|items| items.iter().any(|v| v.as_str() == Some("quickfix")))
            && matches!(
                self.doc.issue["code"].as_str(),
                Some("KS_RENAMED" | "KS_FIELD" | "KS_METHOD" | "KS_CALL")
            )
            && let (Some(start), Some(end), Some(fix)) = (
                self.doc.issue["start"].as_u64().map(|n| n as usize),
                self.doc.issue["end"].as_u64().map(|n| n as usize),
                self.doc.issue["fix"].as_str(),
            )
            && start <= selection.end
            && selection.start <= end
            && self.source.is_char_boundary(start)
            && self.source.is_char_boundary(end)
        {
            edits.push(json!({"name":fix,"kind":"quickfix","range":self.range(&(start..end)),"newText":fix}));
        }
        // `KS_MATCH`: add an arm for each variant the match leaves out.
        if only.is_none_or(|items| items.iter().any(|v| v.as_str() == Some("quickfix")))
            && self.doc.issue["code"] == "KS_MATCH"
            && let (Some(start), Some(end), Some(arms)) = (
                self.doc.issue["start"].as_u64().map(|n| n as usize),
                self.doc.issue["end"].as_u64().map(|n| n as usize),
                self.doc.issue["arms"].as_array(),
            )
            && start <= selection.end
            && selection.start <= end
            && self.source.is_char_boundary(start)
            && let arms = arms.iter().filter_map(|a| a.as_str()).collect::<Vec<_>>()
            && !arms.is_empty()
        {
            // A `rule match` line refuses until its fields are written.
            let result = self.doc.issue["result"].as_str().unwrap_or("null");
            let line = self.source[..start].rfind('\n').map_or(0, |i| i + 1);
            let before = &self.source[line..start];
            let (at, text) = if before.trim().is_empty() {
                // The brace has its own line: one arm a line above it.
                let eol = if self.source[..line].ends_with("\r\n") {
                    "\r\n"
                } else {
                    "\n"
                };
                let text: String = arms
                    .iter()
                    .map(|arm| format!("{before}    {arm} => {result}{eol}"))
                    .collect();
                (line, text)
            } else {
                let head = self.source[..start].trim_end();
                let sep = if head.ends_with(',') { " " } else { ", " };
                let text: Vec<_> = arms
                    .iter()
                    .map(|arm| format!("{arm} => {result}"))
                    .collect();
                (head.len(), format!("{sep}{}", text.join(", ")))
            };
            edits.push(json!({"name":"Add the missing match arms","kind":"quickfix","range":self.range(&(at..at)),"newText":text}));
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
                if self.workspace.selected() {
                    let Some(file) = self.workspace.files.get(old) else {
                        continue;
                    };
                    file.current(self.documents.contains_key(old))?;
                }
                if renames.insert((dir, old_name), new_name).is_some() {
                    return None;
                }
            }
        }
        if self.workspace.selected() && !renames.is_empty() {
            self.workspace.check_policy()?;
        }
        let mut changes = serde_json::Map::new();
        let mut budget = MAX_BYTES / 2;
        for (uri, doc) in self.snapshots() {
            let Some((dir, _)) = local_file(uri) else {
                continue;
            };
            let analysis = Analysis::new(doc);
            let mut edits = vec![];
            for (span, path, alias) in &analysis.imports {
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
        Some(match method {
            "textDocument/completion" => {
                let caret = offset(a.source, &params["position"])?;
                if let Some(answer) = a
                    .fence_complete(caret)
                    .or_else(|| a.route_complete(self, uri, caret))
                {
                    return Some(answer);
                }
                a.enrich(
                    doc.complete(self, uri, &params["position"])?,
                    caret,
                    &self.docs,
                )
            }
            "textDocument/signatureHelp" => {
                let at = offset(a.source, &params["position"])?;
                a.block_signature(self, uri, at)
                    .unwrap_or_else(|| a.signature(at, &self.docs))
            }
            "textDocument/foldingRange" => a.folding(),
            "textDocument/semanticTokens/full" => a.semantic(&self.legend)?,
            "textDocument/documentLink" => a.links(self, uri),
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
        })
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
        "error" => word(near(1)) && near(2) == "{",
        "private" => near(-1) == ":" && word(near(1)),
        "set" => near(-1) == "private",
        "can" => near(-1) == "->" && near(1) == "(",
        _ => false,
    }
}
