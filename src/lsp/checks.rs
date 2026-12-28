//! What `kscript check` says about each open file and each file it reaches.
//! The editor adds nothing of its own. Only the unsaved text differs.

use super::{
    Document, Server, range,
    workspace::{encoded, file_uri},
};
use crate::{
    Result, compiler, doc, frontend,
    json::json,
    maps::{BTreeMap, BTreeSet},
    modules::{
        self, Module,
        buffers::{self, Reads},
        mistakes::{self, Mistakes},
    },
    values::MAX_BYTES,
};
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
};

/// Loads the program again, without what the mistakes so far spoil.
type Load<'a> = dyn FnMut(&mut Reads, Option<&mut Mistakes>) -> Result<Vec<Module>> + 'a;

/// One check of a program.
#[derive(Default)]
struct Found {
    reads: Reads,
    errors: Vec<Value>,
    notes: Vec<Value>,
    types: compiler::ExpressionTypes,
    /// The program is this file alone.
    single: bool,
}

/// Whether a mistake can go away when another file appears.
/// The page that lists every error code.
const ERRORS: &str = "https://kscript.orimovo.co.uk/docs/reference/errors.html";

/// What `kscript explain` says about each mistake under the caret.
pub(super) fn explanations(document: &Document, at: usize) -> Vec<String> {
    let covers = |issue: &&Value| {
        let end = |key: &str| issue[key].as_u64().map(|n| n as usize);
        end("start").is_some_and(|start| start <= at) && end("end").is_some_and(|end| at <= end)
    };
    let mut seen = vec![];
    document
        .issues
        .iter()
        .chain(&document.notes)
        .filter(covers)
        .filter_map(|issue| {
            let code = issue["code"].as_str()?;
            let entry = crate::codes::lookup(code)?;
            (!seen.contains(&code)).then(|| seen.push(code))?;
            let help = issue["help"].as_str().unwrap_or(entry.help);
            Some(format!("{code}: {}\n{}\n{help}", entry.title, entry.why))
        })
        .take(4)
        .collect()
}

fn about_files(mistake: &Value) -> bool {
    let code = mistake["code"].as_str().unwrap_or_default();
    [
        "KS_IMPORT",
        "KS_LOCK",
        "KS_INPUT",
        "KS_MANIFEST",
        "KS_PACKAGE_CONFLICT",
    ]
    .iter()
    .any(|kind| code.starts_with(kind))
}

/// Checks `path` as a file of the program that starts at `entry`. Without a
/// folder there is no `lock` to look at.
fn check(path: &Path, entry: &Path, lock: bool, reads: Reads, load: &mut Load<'_>) -> Found {
    let mut found = Found {
        reads,
        ..Found::default()
    };
    let mut comments = vec![];
    let mut attempt = |list: Option<&mut Mistakes>| -> Result<()> {
        let first = list.is_none();
        let graph = load(&mut found.reads, list)?;
        // A lock that needs a review stops the command and has no place of
        // its own.
        if first
            && lock
            && path == entry
            && let Err(lock) = modules::verify(
                &graph,
                modules::is_test_source(entry),
                modules::Mode::Check,
                modules::Demand::Rights,
            )
        {
            found.errors.push(lock);
        }
        found.single = graph.len() == 1;
        // A command that the host answers is no program.
        if crate::host_call(&graph[0]) {
            return frontend::parse(&graph[0].source).map(drop);
        }
        let mut types = compiler::ExpressionTypes::default();
        let checked = compiler::check_editor(&graph, &mut types, !first);
        if path == entry {
            found.types.fill(types);
        }
        found.notes = checked?;
        // The warnings of `check` are about the file that it names.
        if first && path == entry {
            found.notes = crate::lint::warnings(&graph, &found.notes)?;
        }
        if first && let Some(own) = graph.iter().find(|m| m.path == path) {
            comments = doc::errors(own, &graph);
        }
        Ok(())
    };
    let first = attempt(None);
    let list = match first {
        Ok(()) => comments,
        Err(first) => mistakes::split(mistakes::all(first, &mut |list| attempt(Some(list)))).0,
    };
    found.errors.extend(list);
    found
}

impl Server {
    /// The text of every open file that has a path in a granted folder.
    pub(super) fn open_texts(&self) -> BTreeMap<PathBuf, String> {
        self.documents
            .iter()
            .filter_map(|(uri, doc)| Some((self.workspace.path(uri)?.1, doc.text.clone())))
            .collect()
    }

    /// Checks one open file and keeps what was found for each file.
    pub(super) fn check(&self, uri: &str, doc: &mut Document) {
        let place = self.workspace.readable(uri);
        let checked = place.and_then(|path| Some((self.check_file(&path, doc)?, path)));
        let (found, path, own) = match checked {
            Some((found, path)) => {
                let own = file_uri(&path).unwrap_or_else(|| uri.to_owned());
                (found, path, own)
            }
            None => {
                let path = buffer(uri);
                let own = path.to_string_lossy().into_owned();
                (self.check_buffers(uri, doc), path, own)
            }
        };
        let name = |path: &Path| {
            // The name an editor uses for a file is the one it sent.
            let name = file_uri(path).filter(|_| path.is_absolute());
            let name = name.unwrap_or_else(|| path.to_string_lossy().into_owned());
            if name == own { uri.to_owned() } else { name }
        };
        doc.valid = found.errors.is_empty() && found.single;
        doc.unsettled = found.errors.iter().any(about_files);
        doc.types = found.types;
        doc.notes = vec![];
        doc.issues = vec![];
        let reached = found.reads.reached(&path);
        let mut lists: BTreeMap<String, Vec<Value>> =
            reached.iter().map(|path| (name(path), vec![])).collect();
        lists.entry(uri.to_owned()).or_default();
        for mut mistake in found.errors {
            let file = mistake["file"].as_str().map(PathBuf::from);
            let placed = mistake["start"].is_u64();
            let file = file.filter(|_| placed).unwrap_or_else(|| path.clone());
            let Some(list) = lists.get_mut(&name(&file)) else {
                continue;
            };
            let text = found.reads.texts.get(&file).unwrap_or(&doc.text);
            if !placed {
                // It is about the whole program, whose imports need it.
                let import = doc.text.find("import ").filter(|_| file == path);
                let start = import.unwrap_or(0);
                let line = doc.text[start..].lines().next().unwrap_or_default();
                mistake["start"] = json!(start);
                mistake["end"] = json!(start + line.len());
            }
            list.push(shown(text, &mistake));
            if file == path {
                doc.issues.push(mistake);
            }
        }
        for note in found.notes {
            let file = note["file"].as_str().map(PathBuf::from);
            if file.is_none_or(|file| file == path) && doc.issues.is_empty() {
                doc.notes.push(note);
            }
        }
        doc.notes.extend(self.migration_notes(uri, doc));
        doc.reach = lists;
    }

    fn check_file(&self, path: &Path, document: &Document) -> Option<Found> {
        let texts = |text: &str| {
            let mut open = self.open_texts();
            open.insert(path.to_owned(), text.to_owned());
            Reads::of(open)
        };
        // A file of a library, or one that names a route, is only right in a
        // program that uses it.
        let mut entries = self.workspace.entries(path);
        entries.retain(|entry| entry != path);
        entries.truncate(4);
        let mut best = None;
        for entry in std::iter::once(path).chain(entries.iter().map(PathBuf::as_path)) {
            let load = &mut |reads: &mut Reads, list: Option<&mut Mistakes>| {
                buffers::load(entry, reads, list)
            };
            let mut found = check(path, entry, true, texts(&document.text), load);
            if !found.reads.texts.contains_key(path) {
                continue;
            }
            if entry == path
                && let Some(part) = finished(document, &found.errors)
                && let Ok(graph) = buffers::load(entry, &mut texts(part), None)
            {
                // Keep the types of the lines above one that is unfinished.
                let _ = compiler::check_editor(&graph, &mut found.types, false);
            }
            let clean = !found.errors.iter().any(|mistake| {
                mistake["file"]
                    .as_str()
                    .is_none_or(|file| Path::new(file) == path)
                    && mistake["start"].is_u64()
            });
            if clean {
                return Some(found);
            }
            // The second is the first program that uses it.
            if entry == path || entries.first().is_some_and(|first| first == entry) {
                best = Some(found);
            }
        }
        best
    }

    /// Checks a file of which no folder was granted. It sees the other open
    /// files and nothing else.
    fn check_buffers(&self, uri: &str, document: &Document) -> Found {
        let path = &*buffer(uri);
        let texts = |text: &str| {
            let open = self.documents.iter();
            let mut open: BTreeMap<PathBuf, String> = open
                .map(|(uri, doc)| (buffer(uri), doc.text.clone()))
                .collect();
            open.insert(path.to_owned(), text.to_owned());
            Reads::of(open)
        };
        let resolve = |from: &Path, spec: &str| {
            let target = beside(from.to_str()?, spec)?;
            let open = path == Path::new(&target) || self.documents.contains_key(&target);
            open.then(|| target.into())
        };
        let test = |file: &Path| {
            if file == path {
                document.test_source
            } else {
                modules::is_test_source(file)
            }
        };
        let load = &mut |reads: &mut Reads, list: Option<&mut Mistakes>| {
            buffers::load_open_files(path, reads, list, &resolve, &test)
        };
        let mut found = check(path, path, false, texts(&document.text), load);
        if let Some(part) = finished(document, &found.errors)
            && let Ok(graph) =
                buffers::load_open_files(path, &mut texts(part), None, &resolve, &test)
        {
            let _ = compiler::check_editor(&graph, &mut found.types, false);
        }
        found
    }

    /// Checks again the open files that the changed ones can touch.
    pub(super) fn check_others(&mut self, changed: &BTreeSet<String>, skip: Option<&str>) {
        let touched: Vec<String> = self
            .documents
            .iter()
            .filter(|(uri, doc)| {
                Some(uri.as_str()) != skip
                    && (doc.unsettled || changed.iter().any(|file| doc.reach.contains_key(file)))
            })
            .map(|(uri, _)| uri.clone())
            .collect();
        for uri in touched {
            let Some(old) = self.documents.get(&uri) else {
                continue;
            };
            let mut new = Document::new(old.version, old.text.clone(), old.test_source);
            self.check(&uri, &mut new);
            self.documents.insert(uri.clone(), new);
            self.relearn(&uri);
        }
    }

    /// The lists that differ from what the client shows, the changed file
    /// first. A file that nothing open reaches loses its list.
    pub(super) fn publish(&mut self, changed: Option<&str>) -> io::Result<Vec<Value>> {
        let mut now: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        let mut order: Vec<_> = self.documents.iter().collect();
        order.sort_by_key(|(uri, _)| *uri);
        for (uri, doc) in order {
            for (file, list) in &doc.reach {
                if file != uri && self.documents.contains_key(file) {
                    continue;
                }
                let known = now.entry(file).or_default();
                for issue in list {
                    if !known.contains(issue) {
                        known.push(issue.clone());
                    }
                }
            }
            let notes = doc.notes.iter().take(64).map(|note| {
                let mut sent = shown(&doc.text, note);
                let severity = note["severity"].as_str().unwrap_or("warning");
                sent["severity"] = json!(severity);
                sent
            });
            now.entry(uri).or_default().extend(notes);
        }
        let none = vec![];
        let files: BTreeSet<&str> = now
            .keys()
            .copied()
            .chain(self.shown.keys().map(String::as_str))
            .collect();
        let mut frames = vec![];
        for file in changed
            .into_iter()
            .chain(files.into_iter().filter(|&file| Some(file) != changed))
        {
            let list = now.get(file).unwrap_or(&none);
            if Some(file) == changed || list != self.shown.get(file).unwrap_or(&none) {
                let version = self.documents.get(file).map(|doc| doc.version);
                frames.push(self.diagnostics(file, version, list)?);
            }
        }
        self.shown = now
            .into_iter()
            .filter(|(_, list)| !list.is_empty())
            .map(|(file, list)| (file.to_owned(), list))
            .collect();
        Ok(frames)
    }

    pub(super) fn diagnostics(
        &self,
        uri: &str,
        version: Option<i64>,
        list: &[Value],
    ) -> io::Result<Value> {
        let mistake = |issue: &&Value| issue.get("severity").is_none();
        let rest = list.get(usize::from(list.first().filter(mistake).is_some())..);
        let mut reply = self.reply(
            &Value::Null,
            "textDocument/publishDiagnostics",
            json!({"uri":uri,"version":version,"issue":list.first().filter(mistake),
                "issues":rest}),
        )?;
        // The library knows mistakes and warnings.
        if let Some(sent) = reply["params"]["diagnostics"].as_array_mut() {
            for (sent, issue) in sent.iter_mut().zip(list) {
                match issue["severity"].as_str() {
                    Some("error") => sent["severity"] = json!(1),
                    Some("information") => sent["severity"] = json!(3),
                    _ => {}
                }
                // An editor fades what is not needed.
                if matches!(issue["code"].as_str(), Some("KS_UNUSED" | "KS_DEAD_CODE")) {
                    sent["tags"] = json!([1]);
                }
                // The code is a link to its explanation, which is also kept
                // here for a client without a browser.
                if let Some(code) = issue["code"].as_str()
                    && let Some(entry) = crate::codes::lookup(code)
                {
                    sent["codeDescription"] = json!({"href":format!("{ERRORS}#{code}")});
                    sent["data"] = json!({"why":entry.why,"help":entry.help});
                }
            }
        }
        Ok(reply)
    }
}

/// The name an open file has when no folder holds it. Only a file has a query
/// or a fragment behind its name.
fn buffer(uri: &str) -> PathBuf {
    let end = uri.find(['?', '#']).filter(|_| uri.starts_with("file:"));
    uri[..end.unwrap_or(uri.len())].into()
}

/// A mistake as the protocol library takes it.
fn shown(text: &str, mistake: &Value) -> Value {
    let message = mistake["message"]
        .as_str()
        .filter(|s| s.len() <= 8192)
        .unwrap_or("Invalid KScript");
    let mut issue = json!({
        "range":range(text, mistake),"code":mistake["code"],"message":message
    });
    if mistake["unread"] == true {
        issue["severity"] = json!("information");
    }
    issue
}

/// The statements before the one that is still being written.
fn finished<'a>(document: &'a Document, errors: &[Value]) -> Option<&'a str> {
    if errors.iter().all(|e| e["code"] != "KS_SYNTAX") || document.text.len() > MAX_BYTES {
        return None;
    }
    let end = super::analysis::prefix(&document.text).last()?.end;
    document.text.get(..end)
}

/// The URI of the file that `spec` names, beside the file at `from`.
fn beside(from: &str, spec: &str) -> Option<String> {
    let mut folder = from.rsplit_once('/')?.0;
    let mut rest = spec.strip_prefix("./").unwrap_or(spec);
    if rest.len() == spec.len() && !spec.starts_with("../") {
        return None;
    }
    while let Some(above) = rest.strip_prefix("../") {
        folder = folder.rsplit_once('/')?.0;
        rest = above;
    }
    let plain = rest
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..");
    // A folder above the first one leaves only `file://`.
    (plain && rest.ends_with(".kscript") && !folder.ends_with('/'))
        .then(|| format!("{folder}/{}", encoded(rest)))
}
