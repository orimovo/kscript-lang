//! LSP transport and compiler access. A URI is an opaque key. It names a file
//! only inside a folder that was granted when the server started.
use crate::json::json;
use crate::maps::{BTreeMap, BTreeSet};
use crate::{compiler, editor, embedded::Handler, frontend, modules, stdio, values::MAX_BYTES};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{self, BufRead, ErrorKind::InvalidData, Read, Write},
    sync::mpsc::{Receiver, sync_channel},
};

mod analysis;
mod checks;
mod features;
#[cfg(feature = "fmt")]
mod holes;
mod imports;
mod markup;
mod mask;
mod migrations;
mod move_type;
mod navigation;
mod queries;
mod routes;
#[cfg(feature = "css")]
mod sheets;
mod sql;
mod workspace;
pub(crate) use analysis::doc_comment;
#[cfg(test)]
pub(crate) use workspace::file_uri;
pub(crate) use workspace::{FOLDERS, Workspace};

const HEADER_BYTES: u64 = 8192;
/// The request that asks the client to watch files.
const WATCH: &str = "kscript/watch";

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

/// One message, or the end of the input.
type Heard = io::Result<Option<serde_json::Result<Value>>>;

/// Reads ahead on a thread of its own, so the server sees what was typed while
/// it worked.
fn listen(mut input: impl BufRead + Send + 'static) -> io::Result<Receiver<Heard>> {
    let (sender, heard) = sync_channel(64);
    let read = move || {
        loop {
            let next: Heard =
                frame(&mut input).map(|body| body.map(|body| serde_json::from_slice(&body)));
            let more = matches!(next, Ok(Some(_)));
            if sender.send(next).is_err() || !more {
                return;
            }
        }
    };
    std::thread::Builder::new()
        .name("kscript-lsp-in".into())
        .spawn(read)?;
    Ok(heard)
}

/// The file that a message changes the text of.
fn typed(request: &Value) -> Option<&str> {
    let change = request["jsonrpc"] == "2.0"
        && request["method"] == "textDocument/didChange"
        && request.get("id").is_none();
    request["params"]["textDocument"]["uri"]
        .as_str()
        .filter(|_| change)
}

/// A server that a test hands one message at a time, on its own thread.
#[cfg(test)]
pub(crate) fn driven(workspace: Workspace) -> impl FnMut(Value) -> Vec<Value> {
    let mut server = Server::new(workspace).unwrap();
    move |message| server.handle(&message).unwrap()
}

pub(crate) fn serve(
    input: impl BufRead + Send + 'static,
    mut output: impl Write,
    workspace: Workspace,
) -> io::Result<()> {
    let mut server = Server::new(workspace)?;
    let heard = listen(input)?;
    let mut next: Option<Heard> = None;
    while let Some(request) = match next.take() {
        Some(ready) => ready?,
        None => heard.recv().unwrap_or(Ok(None))?,
    } {
        // One check answers for all keys that already came for this file.
        server.more = false;
        if let Ok(change) = &request
            && let Some(uri) = typed(change)
        {
            next = heard.try_recv().ok();
            server.more = matches!(&next, Some(Ok(Some(Ok(then)))) if typed(then) == Some(uri));
        }
        let replies = match request {
            Err(_) => vec![server.error(&Value::Null, -32700, "Parse error")?],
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
                server.handle(&request)?
            }
        };
        for reply in replies {
            write_frame(&mut output, reply)?;
        }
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
    /// The mistakes of this file, with its byte offsets.
    issues: Vec<Value>,
    /// Compiler warnings for this file, with its byte offsets.
    notes: Vec<Value>,
    types: compiler::ExpressionTypes,
    /// Each file this one reaches, with what the client shows for it.
    reach: BTreeMap<String, Vec<Value>>,
    /// A mistake is about a file that can still appear.
    unsettled: bool,
}

impl Document {
    fn new(version: i64, text: String, test_source: bool) -> Self {
        Self {
            test_source,
            version,
            text,
            valid: false,
            issues: vec![],
            notes: vec![],
            types: compiler::ExpressionTypes::default(),
            reach: BTreeMap::new(),
            unsettled: false,
        }
    }

    /// Checks a fragment by itself.
    fn check(&mut self) -> crate::Result<()> {
        let module = modules::memory_source(&self.text, self.test_source)?;
        if crate::host_call(&module) {
            frontend::parse(&self.text)?;
        } else {
            self.notes =
                compiler::check_editor(std::slice::from_ref(&module), &mut self.types, false)?;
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
            // The program around a file names more than the file by itself.
            let graph = server
                .imported_graph(uri, &self.text, tree, names)
                .or_else(|| server.open_graph(uri, uri, &self.text, tree, names))?;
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
    /// The library and the client both take a code action that makes a file.
    file_actions: bool,
    formatting: bool,
    docs: Vec<Value>,
    legend: Value,
    documents: HashMap<String, Document>,
    workspace: Workspace,
    /// The names that other scripts and libraries export, as they were read.
    offered: std::cell::RefCell<imports::Exports>,
    /// The text of each open stylesheet.
    #[cfg(feature = "css")]
    sheets: BTreeMap<String, String>,
    /// What the client shows for each file.
    shown: BTreeMap<String, Vec<Value>>,
    watching: bool,
    initialized: bool,
    shutdown: bool,
    /// The next message changes the same file again.
    more: bool,
    /// The text changed since the last check.
    unchecked: bool,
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
            file_actions: false,
            formatting: cfg!(feature = "fmt")
                && !workspace.omit_fmt
                && crate::tool_root().is_ok_and(|root| modules::check_fmt(&root).is_ok()),
            workspace,
            offered: Default::default(),
            #[cfg(feature = "css")]
            sheets: BTreeMap::new(),
            shown: BTreeMap::new(),
            watching: false,
            docs: vec![],
            legend: Value::Null,
            initialized: false,
            shutdown: false,
            more: false,
            unchecked: false,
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

    /// Follows the text of one open file, and answers whether it did.
    fn update(&mut self, method: &str, params: &Value) -> Option<String> {
        let doc = &params["textDocument"];
        let uri = doc["uri"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 8192)?
            .to_owned();
        let changed = BTreeSet::from([uri.clone()]);
        match method {
            "textDocument/didClose" => {
                // The file counts again, and not what was typed.
                self.documents.remove(&uri)?;
                let open = self.open_texts();
                self.workspace.refresh(&changed, &open);
            }
            "textDocument/didSave" => {
                self.documents.get(&uri)?;
                self.offered.get_mut().libraries.clear();
                self.compare(&uri);
            }
            "textDocument/didOpen"
                if self.documents.len() < 64 && !self.documents.contains_key(&uri) =>
            {
                let test = uri.strip_prefix("file:").is_some_and(|file| {
                    let path = file.split_once(['?', '#']).map_or(file, |(path, _)| path);
                    modules::is_test_source(std::path::Path::new(path))
                });
                let document =
                    Document::new(doc["version"].as_i64()?, doc["text"].as_str()?.into(), test);
                self.documents.insert(uri.clone(), document);
                self.compare(&uri);
                let open = self.open_texts();
                self.workspace.learn(&uri, &open);
            }
            "textDocument/didChange" => {
                let change = || {
                    let changes = params["contentChanges"].as_array()?;
                    let known = self.documents.get(&uri)?;
                    known.changed(doc["version"].as_i64()?, changes)
                };
                if let Some(document) = change() {
                    self.documents.insert(uri.clone(), document);
                    self.unchecked = true;
                }
                if self.more || !std::mem::take(&mut self.unchecked) {
                    return None;
                }
            }
            _ => return None,
        }
        if let Some(old) = self.documents.get(&uri) {
            let mut document = Document::new(old.version, old.text.clone(), old.test_source);
            self.check(&uri, &mut document);
            self.documents.insert(uri.clone(), document);
            self.relearn(&uri);
        }
        self.check_others(&changed, Some(&uri));
        Some(uri)
    }

    /// Finds what changed on disk for a client that cannot say so.
    fn compare(&mut self, uri: &str) {
        if !self.watching {
            let stale = self.workspace.stale(uri);
            self.changed(&stale);
        }
    }

    /// Reads changed files again, and checks the open files they reach.
    fn changed(&mut self, uris: &BTreeSet<String>) {
        if !uris.is_empty() {
            // A library that is edited where it lies is read again.
            self.offered.get_mut().libraries.clear();
            let open = self.open_texts();
            self.workspace.refresh(uris, &open);
            self.check_others(uris, None);
        }
    }

    /// The files that a message of the client says are not as they were.
    fn events(method: &str, params: &Value) -> Option<BTreeSet<String>> {
        let (list, keys): (_, &[&str]) = match method {
            "workspace/didChangeWatchedFiles" => ("changes", &["uri"]),
            "workspace/didCreateFiles" | "workspace/didDeleteFiles" => ("files", &["uri"]),
            "workspace/didRenameFiles" => ("files", &["oldUri", "newUri"]),
            _ => return None,
        };
        let files = params[list].as_array()?.iter();
        let uris = files.flat_map(|file| keys.iter().filter_map(|key| file[*key].as_str()));
        Some(
            uris.filter(|uri| uri.len() <= 8192)
                .map(str::to_owned)
                .collect(),
        )
    }

    /// Answers a message that expects no reply.
    fn notify(&mut self, method: &str, params: &Value) -> io::Result<Vec<Value>> {
        if !self.initialized || self.shutdown {
            return Ok(vec![]);
        }
        if method == "initialized" && self.watching {
            let watch = |glob: &str| json!({"globPattern":glob});
            return Ok(vec![json!({
                "jsonrpc":"2.0","id":WATCH,"method":"client/registerCapability",
                "params":{"registrations":[{
                    "id":WATCH,"method":"workspace/didChangeWatchedFiles",
                    "registerOptions":{"watchers":[
                        watch("**/*.kscript"),watch("**/kscript.json"),
                        watch("**/kscript.{libs,dev}.lock")
                    ]}
                }]}
            })]);
        }
        #[cfg(feature = "css")]
        if let Some(sent) = self.sheet(method, params) {
            return sent;
        }
        if let Some(uris) = Self::events(method, params) {
            self.changed(&uris);
            return self.publish(None);
        }
        let Some(uri) = self.update(method, params) else {
            return Ok(vec![]);
        };
        self.publish(Some(uri.as_str()).filter(|_| method != "textDocument/didSave"))
    }

    fn handle(&mut self, request: &Value) -> io::Result<Vec<Value>> {
        let id = &request["id"];
        let method = request["method"].as_str().unwrap_or_default();
        let params = &request["params"];
        // The client answers whether it watches files. Nothing waits for it.
        if method.is_empty() && request["jsonrpc"] == "2.0" && *id == WATCH {
            self.watching &= request.get("error").is_none();
            return Ok(vec![]);
        }
        if request["jsonrpc"] != "2.0"
            || method.is_empty()
            || !(id.is_null() || id.is_i64() || id.as_str().is_some_and(|s| s.len() <= 8192))
        {
            return Ok(vec![self.error(&Value::Null, -32600, "Invalid request")?]);
        }
        if request.get("id").is_none() {
            return self.notify(method, params);
        }
        let reply = match method {
            "initialize" if !self.initialized => {
                self.initialized = true;
                // A 0.1 protocol library has only the original initialization
                // method. Probe the rich contract without changing that call.
                let version = env!("CARGO_PKG_VERSION");
                self.watching = self.workspace.selected()
                    && params["capabilities"]["workspace"]["didChangeWatchedFiles"]["dynamicRegistration"]
                        == true;
                let mut init = self.reply(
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
                    self.file_actions = init["result"]["capabilities"]["experimental"]
                        ["kscriptFileActions"]
                        == true
                        && params["capabilities"]["workspace"]["workspaceEdit"]
                            ["resourceOperations"]
                            .as_array()
                            .is_some_and(|all| all.iter().any(|kind| kind == "create"));
                    let capabilities = &mut init["result"]["capabilities"];
                    self.legend = capabilities["semanticTokensProvider"]["legend"].clone();
                    // An editor checks what its formatter returns with this.
                    capabilities["experimental"]["kscriptHoles"] = json!(cfg!(feature = "fmt"));
                    if cfg!(feature = "css") {
                        capabilities["experimental"]["kscriptStylesheets"] = json!(true);
                    }
                    self.follow(capabilities);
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
            | "kscript/holes"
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
        Ok(vec![reply?])
    }

    /// Asks for the messages that say which files changed.
    fn follow(&self, capabilities: &mut Value) {
        if !self.workspace.selected() {
            return;
        }
        let operations = &mut capabilities["workspace"]["fileOperations"];
        let filters = operations["willRename"].clone();
        if filters.is_object() {
            for name in ["didCreate", "didRename", "didDelete"] {
                operations[name] = filters.clone();
            }
        }
        if !self.watching && capabilities["textDocumentSync"].is_object() {
            capabilities["textDocumentSync"]["save"] = json!(true);
        }
    }
}
