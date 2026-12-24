//! LSP transport and compiler access. A URI is an opaque key, never a file path.
use crate::json::json;
use crate::{compiler, editor, embedded::Handler, frontend, modules, stdio, values::MAX_BYTES};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{self, BufRead, ErrorKind::InvalidData, Read, Write},
};

mod analysis;
mod features;
mod navigation;
mod queries;
mod routes;
mod sql;
mod workspace;
pub(crate) use analysis::doc_comment;
pub(crate) use workspace::Workspace;

const HEADER_BYTES: u64 = 8192;

pub(crate) fn frame(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut headers = input.by_ref().take(HEADER_BYTES);
    let mut length = None;
    let mut line = String::new();
    loop {
        line.clear();
        if headers.read_line(&mut line)? == 0 && headers.limit() == HEADER_BYTES {
            return Ok(None);
        }
        let field = line.strip_suffix("\r\n").ok_or(InvalidData)?;
        if field.is_empty() {
            break;
        }
        let (key, value) = field.split_once(':').ok_or(InvalidData)?;
        if !field.is_ascii() || key.is_empty() || key.contains(char::is_whitespace) {
            return Err(InvalidData.into());
        }
        if key.eq_ignore_ascii_case("Content-Length") {
            let value = value.trim();
            let size = value.parse::<usize>().map_err(|_| InvalidData)?;
            if length.is_some() || size > MAX_BYTES || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(InvalidData.into());
            }
            length = Some(size);
        }
    }
    let mut body = vec![0; length.ok_or(InvalidData)?];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

pub(crate) fn write_frame(output: &mut impl Write, reply: Value) -> io::Result<()> {
    let body = serde_json::to_vec(&reply)?;
    if body.len() > MAX_BYTES {
        return Err(InvalidData.into());
    }
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()
}

pub(crate) fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    workspace: Workspace,
) -> io::Result<()> {
    let mut server = Server::new(workspace)?;
    while let Some(body) = frame(&mut input)? {
        let request = serde_json::from_slice::<Value>(&body);
        let reply = match request {
            Err(_) => server.error(&Value::Null, -32700, "Parse error")?,
            Ok(request) => {
                if request["jsonrpc"] == "2.0"
                    && request["method"] == "exit"
                    && request.get("id").is_none()
                {
                    return if server.shutdown {
                        Ok(())
                    } else {
                        Err(InvalidData.into())
                    };
                }
                let Some(reply) = server.handle(&request)? else {
                    continue;
                };
                reply
            }
        };
        write_frame(&mut output, reply)?;
    }
    Ok(())
}

// LSP positions count UTF-16 code units and treat CRLF as a single line break.
pub(crate) fn starts(source: &str) -> impl Iterator<Item = usize> {
    std::iter::once(0).chain(
        source.match_indices(['\r', '\n']).filter_map(|(i, c)| {
            (c != "\r" || !source[i + 1..].starts_with('\n')).then_some(i + 1)
        }),
    )
}

fn offset(source: &str, position: &Value) -> Option<usize> {
    let start = starts(source).nth(position["line"].as_u64()?.try_into().ok()?)?;
    let mut units = position["character"].as_u64()?;
    let mut at = start;
    for c in source[start..].chars() {
        // A character beyond the line clamps to the line's length. Only a
        // position inside a surrogate pair is refused.
        if units == 0 || matches!(c, '\r' | '\n') {
            break;
        }
        units = units.checked_sub(c.len_utf16() as u64)?;
        at += c.len_utf8();
    }
    Some(at)
}

fn range(source: &str, span: &Value) -> Value {
    let position = |byte: &Value| {
        let at = byte.as_u64().unwrap_or_default() as usize;
        let (line, start) = starts(source)
            .enumerate()
            .take_while(|&(_, start)| start <= at)
            .last()
            .unwrap();
        let character = source
            .get(start..at)
            .unwrap_or_default()
            .encode_utf16()
            .count();
        json!({"line":line, "character":character})
    };
    json!({"start":position(&span["start"]), "end":position(&span["end"])})
}

struct Document {
    test_source: bool,
    version: i64,
    text: String,
    valid: bool,
    issue: Value,
    /// Compiler warnings for this file, with its byte offsets.
    notes: Vec<Value>,
    types: compiler::ExpressionTypes,
}

impl Document {
    fn new(version: i64, text: String, test_source: bool) -> Self {
        Self {
            test_source,
            version,
            text,
            valid: false,
            issue: Value::Null,
            notes: vec![],
            types: compiler::ExpressionTypes::default(),
        }
    }

    fn check(&mut self) -> crate::Result<()> {
        let module = modules::memory_source(&self.text, self.test_source)?;
        if crate::host_call(&module) {
            frontend::parse(&self.text)?;
        } else {
            self.notes = compiler::check_editor(std::slice::from_ref(&module), &mut self.types)?;
            if let Some(error) = crate::doc::errors(&module, std::slice::from_ref(&module))
                .into_iter()
                .next()
            {
                return Err(error);
            }
        }
        self.valid = true;
        Ok(())
    }

    // Edits are relative to the result of each preceding edit. Commit only
    // after validating the entire batch, including Unicode boundaries.
    fn changed(&self, version: i64, changes: &[Value]) -> Option<Self> {
        if version <= self.version || changes.is_empty() || changes.len() > 256 {
            return None;
        }
        let mut text = self.text.clone();
        for change in changes {
            let new = change["text"].as_str()?;
            let (start, end) = match change.get("range") {
                None => (0, text.len()),
                Some(r) => (offset(&text, &r["start"])?, offset(&text, &r["end"])?),
            };
            if end < start || text.len() - (end - start) + new.len() > MAX_BYTES {
                return None;
            }
            text.replace_range(start..end, new);
        }
        Some(Self::new(version, text, self.test_source))
    }

    fn complete(&self, server: &Server, uri: &str, position: &Value) -> Option<Value> {
        let at = offset(&self.text, position)?;
        let answer = editor::complete_with(&self.text, at, self.test_source, |tree, names| {
            let graph = server
                .open_graph(uri, uri, &self.text, tree, names)
                .or_else(|| server.imported_graph(uri, &self.text, tree, names))?;
            compiler::signatures(&graph).ok()?;
            Some(graph)
        })
        .ok()?;
        // Bound expansion of source-defined labels into repeated text edits.
        let mut budget = 64 * 1024_usize;
        let all = answer["items"].as_array()?;
        let items: Vec<_> = all
            .iter()
            .take(256)
            .map_while(|item| {
                let name = item.as_str()?;
                budget = budget.checked_sub(name.len())?;
                Some(name)
            })
            .collect();
        Some(
            json!({"items":items, "range":range(&self.text,&answer), "incomplete":items.len()<all.len(), "members":answer["members"]}),
        )
    }
}

struct Server {
    protocol: Handler,
    editor: bool,
    formatting: bool,
    docs: Vec<Value>,
    legend: Value,
    documents: HashMap<String, Document>,
    workspace: Workspace,
    initialized: bool,
    shutdown: bool,
}

impl Server {
    fn new(workspace: Workspace) -> io::Result<Self> {
        let libraries =
            crate::catalogue::Catalogue::load().map_err(|e| io::Error::other(e.to_string()))?;
        let source = libraries
            .package("kscript/lsp")
            .map_err(|e| io::Error::other(e.to_string()))?
            .1;
        Ok(Self {
            protocol: Handler::compile(source, "reply").map_err(io::Error::other)?,
            documents: HashMap::new(),
            editor: false,
            formatting: cfg!(feature = "fmt")
                && !workspace.omit_fmt
                && crate::tool_root().is_ok_and(|root| modules::check_fmt(&root).is_ok()),
            workspace,
            docs: vec![],
            legend: Value::Null,
            initialized: false,
            shutdown: false,
        })
    }

    fn reply(&self, id: &Value, method: &str, data: Value) -> io::Result<Value> {
        let args = [id.clone(), json!(method), data]
            .into_iter()
            .map(stdio::from_json)
            .collect::<Result<Vec<_>, _>>()
            .map_err(io::Error::other)?;
        self.protocol
            .call(args)
            .and_then(|v| stdio::to_json(&v))
            .map_err(io::Error::other)
    }

    fn error(&self, id: &Value, code: i32, message: &str) -> io::Result<Value> {
        self.reply(id, "error", json!({"code":code,"message":message}))
    }

    fn update(&mut self, method: &str, params: &Value) -> Option<Value> {
        let doc = &params["textDocument"];
        let uri = doc["uri"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 8192)?;
        if method == "textDocument/didClose" {
            self.documents.remove(uri)?;
            return Some(json!({"uri":uri, "version":null, "issue":null}));
        }
        let version = doc["version"].as_i64()?;
        let mut document = match method {
            "textDocument/didOpen"
                if self.documents.len() < 64 && !self.documents.contains_key(uri) =>
            {
                Document::new(
                    version,
                    doc["text"].as_str()?.into(),
                    uri.strip_prefix("file:").is_some_and(|file| {
                        let path = file.split_once(['?', '#']).map_or(file, |(path, _)| path);
                        modules::is_test_source(std::path::Path::new(path))
                    }),
                )
            }
            "textDocument/didChange" => self
                .documents
                .get(uri)?
                .changed(version, params["contentChanges"].as_array()?)?,
            _ => return None,
        };
        let issue = self.check_document(uri, &mut document).err().map(|e| {
            document.issue = e.clone();
            if e["code"] == "KS_SYNTAX"
                && let Some(last) = analysis::prefix(&document.text).last()
                && let Ok(module) =
                    modules::memory_source(&document.text[..last.end], document.test_source)
            {
                // Preserve types for earlier expressions while typing an
                // unfinished call, without clearing the actual diagnostic.
                let _ = compiler::check_editor(&[module], &mut document.types);
            }
            let message = e["message"]
                .as_str()
                .filter(|s| s.len() <= 8192)
                .unwrap_or("Invalid KScript");
            json!({"range":range(&document.text,&e), "code":e["code"], "message":message})
        });
        let mut reply = json!({"uri":uri, "version":version, "issue":issue});
        if !document.notes.is_empty() {
            let note = |n: &Value| {
                json!({"range":range(&document.text, n), "code":n["code"],
                    "message":n["message"], "severity":"warning"})
            };
            reply["issues"] = document.notes.iter().take(64).map(note).collect();
        }
        self.documents.insert(uri.into(), document);
        Some(reply)
    }

    fn handle(&mut self, request: &Value) -> io::Result<Option<Value>> {
        let id = &request["id"];
        let method = request["method"].as_str().unwrap_or_default();
        let params = &request["params"];
        if request["jsonrpc"] != "2.0"
            || method.is_empty()
            || !(id.is_null() || id.is_i64() || id.as_str().is_some_and(|s| s.len() <= 8192))
        {
            return self
                .error(&Value::Null, -32600, "Invalid request")
                .map(Some);
        }
        if request.get("id").is_none() {
            if self.initialized
                && !self.shutdown
                && let Some(data) = self.update(method, params)
            {
                return self
                    .reply(id, "textDocument/publishDiagnostics", data)
                    .map(Some);
            }
            return Ok(None);
        }
        let reply = match method {
            "initialize" if !self.initialized => {
                self.initialized = true;
                // A 0.1 protocol library has only the original initialization
                // method. Probe the rich contract without changing that call.
                let version = env!("CARGO_PKG_VERSION");
                let init = self.reply(
                    id,
                    "initializeEditor",
                    json!({
                        "version":version,"format":self.formatting,
                        "codeLens":params["initializationOptions"]["codeLens"]==true
                    }),
                )?;
                if init["result"]["capabilities"].is_object() {
                    self.editor = true;
                    self.docs = queries::documentation();
                    self.legend =
                        init["result"]["capabilities"]["semanticTokensProvider"]["legend"].clone();
                    Ok(init)
                } else {
                    self.reply(id, method, json!(version))
                }
            }
            _ if !self.initialized => self.error(id, -32002, "Server not initialized"),
            _ if self.shutdown || method == "initialize" => {
                self.error(id, -32600, "Invalid request")
            }
            "shutdown" => {
                self.shutdown = true;
                self.reply(id, method, Value::Null)
            }
            "textDocument/completion" if !self.editor => {
                let result = params["textDocument"]["uri"].as_str().and_then(|uri| {
                    self.documents
                        .get(uri)?
                        .complete(self, uri, &params["position"])
                });
                match result {
                    Some(data) => self.reply(id, method, data),
                    None => self.error(id, -32602, "Invalid document or position"),
                }
            }
            "textDocument/completion"
            | "textDocument/hover"
            | "textDocument/signatureHelp"
            | "textDocument/definition"
            | "textDocument/typeDefinition"
            | "textDocument/references"
            | "textDocument/documentHighlight"
            | "textDocument/prepareRename"
            | "textDocument/rename"
            | "textDocument/documentSymbol"
            | "textDocument/foldingRange"
            | "textDocument/inlayHint"
            | "textDocument/semanticTokens/full"
            | "textDocument/documentLink"
            | "textDocument/codeLens"
            | "textDocument/codeAction"
            | "kscript/workspaceFiles"
            | "workspace/symbol"
            | "workspace/willRenameFiles"
            | "kscript/blocks"
            | "kscript/tests"
            | "kscript/docs"
            | "kscript/searchDocs"
            | "kscript/docsAt"
            | "kscript/docsForSuggestion"
            | "kscript/docsAssets"
            | "kscript/manifestOptions"
            | "kscript/runExample"
            | "kscript/convertExample"
            | "textDocument/formatting"
            | "kscript/formatWithFences"
                if self.editor
                    && (self.formatting
                        || !matches!(
                            method,
                            "textDocument/formatting" | "kscript/formatWithFences"
                        )) =>
            {
                match self.query(method, params) {
                    Some(data) => {
                        let operation = if method == "textDocument/completion" {
                            "editorCompletion"
                        } else if method == "textDocument/rename" {
                            // The 0.2 protocol has a shared WorkspaceEdit shape
                            // for import changes and a single-file rename helper.
                            "workspace/willRenameFiles"
                        } else {
                            method
                        };
                        match self.reply(id, operation, data) {
                            Ok(reply) if reply.to_string().len() <= MAX_BYTES => Ok(reply),
                            _ => self.error(
                                id,
                                -32803,
                                "The editor response exceeds the protocol limits",
                            ),
                        }
                    }
                    None if method == "textDocument/rename" => {
                        self.error(id, -32803, "Invalid name or conflicting declaration")
                    }
                    None => self.error(id, -32602, "Invalid document, position or range"),
                }
            }
            _ => self.error(id, -32601, "Method not found"),
        };
        reply.map(Some)
    }
}
