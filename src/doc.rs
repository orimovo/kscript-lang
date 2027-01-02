//! F19 doc comments and attributes. The parser checks attribute syntax and
//! drops it. `kscript check` tells the mistakes in every build. Descriptions,
//! warnings and examples are in the developer build only. Everything here re-reads the source text: `///` lines and the closed
//! attribute set above each declaration, then checks and describes them.
use crate::json::json;
use crate::{
    modules::Module,
    syntax::{self, S, Stmt, diagnostic_at},
};
#[cfg(feature = "lsp")]
use crate::{
    naming::{Item, visit},
    syntax::{E, Expr, Function},
};
use serde_json::Value;
#[cfg(any(feature = "lsp", test))]
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct Attr {
    pub name: String,
    pub args: Vec<(Option<String>, String)>,
    pub body: Option<String>,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Entry {
    pub name: String,
    pub kind: &'static str,
    pub export: bool,
    /// Start of the declaration, after its attributes.
    pub start: usize,
    /// Doc lines with the offset of each line's text.
    pub lines: Vec<(usize, String)>,
    pub attrs: Vec<Attr>,
    pub members: Vec<Entry>,
    pub params: Vec<String>,
}

impl Entry {
    /// Whether its doc lines can describe parameters.
    fn takes_arguments(&self) -> bool {
        matches!(self.kind, "fn" | "modifier")
    }
}

/// Targets that accept each attribute.
fn allowed(attr: &str, entry: &Entry, member: bool) -> bool {
    match attr {
        "example" | "category" => !member,
        "throws" | "only" | "cases" => entry.kind == "fn",
        _ => true,
    }
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && matches!(bytes[0], b'"' | b'\'') && bytes[bytes.len() - 1] == bytes[0] {
        text[1..text.len() - 1].to_owned()
    } else {
        text.to_owned()
    }
}

fn split(raw: &str) -> Vec<(Option<String>, String)> {
    let mut parts = Vec::new();
    let (mut depth, mut from) = (0i32, 0);
    let mut tokens: Vec<(usize, &str)> = syntax::editor_tokens(raw).collect();
    tokens.push((raw.len(), ","));
    for (at, token) in tokens {
        match token {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            "," if depth == 0 => {
                let piece = raw[from..at].trim();
                if !piece.is_empty() {
                    let label = piece.split_once(':').and_then(|(l, rest)| {
                        let ok =
                            !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '_');
                        ok.then(|| (l.to_owned(), rest))
                    });
                    parts.push(match label {
                        Some((l, rest)) => (Some(l), unquote(rest)),
                        None => (None, unquote(piece)),
                    });
                }
                from = at + 1;
            }
            _ => {}
        }
    }
    parts
}

/// The start of the line where the declaration at `at` begins, with the
/// comments and attributes directly above it.
#[cfg(feature = "lsp")]
pub(crate) fn declaration_start(source: &str, at: usize) -> usize {
    let line = |at: usize| source[..at].rfind('\n').map_or(0, |i| i + 1);
    let tokens: Vec<(usize, &str)> = syntax::editor_tokens(&source[..at]).collect();
    let attribute = |i: usize| {
        let name = tokens[i].1.strip_prefix('@');
        name.is_some_and(|name| syntax::ATTRIBUTES.contains(&name))
    };
    let (mut from, mut cursor, mut next) = (line(at), at, tokens.len());
    while next > 0 {
        let mut i = next - 1;
        let (last, text) = tokens[i];
        // Only space and at most one line break separate the parts.
        let between = source.get(last + text.trim_end().len()..cursor);
        if between.is_none_or(|b| !b.trim().is_empty() || b.matches('\n').count() > 1) {
            break;
        }
        // The arguments or the example of an attribute.
        if let Some(open) = match text {
            ")" => Some("("),
            "}" => Some("{"),
            _ => None,
        } {
            let mut depth = 0;
            while i > 0 {
                depth += i32::from(tokens[i].1 == text) - i32::from(tokens[i].1 == open);
                if depth == 0 {
                    break;
                }
                i -= 1;
            }
            if i == 0 || !attribute(i - 1) {
                break;
            }
            i -= 1;
        } else if !text.starts_with("//") && !attribute(i) {
            break;
        }
        (cursor, next) = (tokens[i].0, i);
        // A comment after code on its line is not part of the declaration.
        if source[line(cursor)..cursor].trim().is_empty() {
            from = line(cursor);
        }
    }
    from
}

/// Doc lines and attributes in `source[from..to]`, offsets absolute.
fn leading(source: &str, from: usize, to: usize) -> (Vec<(usize, String)>, Vec<Attr>) {
    let region = &source[from..to];
    let tokens: Vec<(usize, &str)> = syntax::editor_tokens(region).collect();
    let (mut lines, mut attrs) = (Vec::new(), Vec::new());
    let mut plain: Vec<(usize, String)> = Vec::new();
    let mut i = 0;
    let close = |i: &mut usize, open: &str, end: &str| -> Option<(usize, usize)> {
        let (mut depth, begin) = (0, tokens[*i].0 + 1);
        while *i < tokens.len() {
            match tokens[*i].1 {
                t if t == open => depth += 1,
                t if t == end => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((begin, tokens[*i].0));
                    }
                }
                _ => {}
            }
            *i += 1;
        }
        None
    };
    while i < tokens.len() {
        let (at, text) = tokens[i];
        if let Some(rest) = text.strip_prefix("///")
            && !rest.starts_with('/')
        {
            lines.push((
                from + at + 3,
                clean(rest.strip_prefix(' ').unwrap_or(rest).trim_end()),
            ));
            plain.clear();
        } else if let Some(rest) = text.strip_prefix("//") {
            plain.push((from + at + 2, clean(rest.trim())));
        } else if let Some(name) = text.strip_prefix('@') {
            let mut attr = Attr {
                name: name.to_owned(),
                start: from + at,
                end: from + at + text.len(),
                ..Attr::default()
            };
            if tokens.get(i + 1).is_some_and(|t| t.1 == "(") {
                i += 1;
                if let Some((a, b)) = close(&mut i, "(", ")") {
                    attr.args = split(&region[a..b]);
                    attr.end = from + b + 1;
                }
            }
            if name == "example" && tokens.get(i + 1).is_some_and(|t| t.1 == "{") {
                i += 1;
                if let Some((a, b)) = close(&mut i, "{", "}") {
                    attr.body = Some(clean_body(&dedent(&region[a..b])));
                    attr.end = from + b + 1;
                }
            }
            attrs.push(attr);
        }
        i += 1;
    }
    // Older libraries describe an export with a plain `//` run.
    if lines.is_empty() {
        lines = plain;
    }
    (lines, attrs)
}

/// Doc text is untrusted data. Control characters never reach a terminal,
/// and one declaration's docs are capped so a hostile package stays cheap.
const MAX_DOC: usize = 16 * 1024;

fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .collect();
    text[..text.floor_char_boundary(MAX_DOC)].to_owned()
}

fn clean_body(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\n'))
        .collect();
    text[..text.floor_char_boundary(4 * MAX_DOC)].to_owned()
}

fn dedent(body: &str) -> String {
    let lines: Vec<&str> = body.trim_matches(['\r', '\n']).lines().collect();
    let width = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let text: Vec<&str> = lines.iter().map(|l| l.get(width..).unwrap_or("")).collect();
    text.join("\n").trim_end().to_owned()
}

fn declared(stmt: &Stmt) -> Option<(String, &'static str, bool)> {
    match &stmt.kind {
        S::Fn(f) if !f.name.starts_with('#') => Some((f.name.clone(), "fn", f.export)),
        S::Type(t) if t.name.contains('#') => None,
        S::Type(t) => Some((
            t.name.clone(),
            match t.base.as_str() {
                "interface" if t.error => "error",
                "interface" => "interface",
                "enum" => "enum",
                "json" => "json",
                _ => "type",
            },
            t.export,
        )),
        S::AddOn(a) if a.body.is_some() => Some((a.name.clone(), "modifier", a.export)),
        S::Constant { name, .. } => Some((name.clone(), "const", true)),
        S::Bind { mode, name, .. } if mode == "const" => Some((name.clone(), "const", false)),
        _ => None,
    }
}

fn members(source: &str, stmt: &Stmt) -> Vec<Entry> {
    let slice = &source[stmt.start..stmt.end];
    let mut result: Vec<Entry> = Vec::new();
    let (mut depth, mut expect) = (0i32, false);
    let (mut lines, mut attrs): (Vec<(usize, String)>, Vec<Attr>) = (vec![], vec![]);
    let tokens: Vec<(usize, &str)> = syntax::editor_tokens(slice).collect();
    let mut previous_end = 0;
    let mut previous = "";
    let mut i = 0;
    while i < tokens.len() {
        let (at, text) = tokens[i];
        let newline = slice[previous_end..at].contains('\n');
        if depth == 1 && newline && !matches!(previous, ":" | "|" | "," | ";" | "{") {
            expect = true;
        }
        match text {
            "{" => {
                depth += 1;
                if depth == 1 {
                    expect = true;
                }
            }
            // A tagged variant's payload list holds no members of its own.
            "(" if depth >= 1 => depth += 1,
            ")" if depth >= 2 => depth -= 1,
            "}" => depth -= 1,
            "," | ";" if depth == 1 => expect = true,
            _ if depth == 1 && text.starts_with("///") && !text.starts_with("////") => {
                let rest = &text[3..];
                lines.push((
                    stmt.start + at + 3,
                    clean(rest.strip_prefix(' ').unwrap_or(rest).trim_end()),
                ));
            }
            _ if depth == 1 && text.starts_with('@') => {
                let mut attr = Attr {
                    name: text[1..].to_owned(),
                    start: stmt.start + at,
                    end: stmt.start + at + text.len(),
                    ..Attr::default()
                };
                if tokens.get(i + 1).is_some_and(|t| t.1 == "(") {
                    let open = tokens[i + 1].0;
                    let mut level = 0;
                    let mut j = i + 1;
                    while j < tokens.len() {
                        match tokens[j].1 {
                            "(" => level += 1,
                            ")" => {
                                level -= 1;
                                if level == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    if j < tokens.len() {
                        attr.args = split(&slice[open + 1..tokens[j].0]);
                        attr.end = stmt.start + tokens[j].0 + 1;
                        i = j;
                    }
                }
                attrs.push(attr);
            }
            _ if depth == 1
                && expect
                && text.starts_with(|c: char| c.is_alphabetic() || c == '_') =>
            {
                result.push(Entry {
                    name: text.to_owned(),
                    kind: "member",
                    export: true,
                    start: stmt.start + at,
                    lines: std::mem::take(&mut lines),
                    attrs: std::mem::take(&mut attrs),
                    ..Entry::default()
                });
                expect = false;
            }
            _ => {}
        }
        previous = tokens[i].1;
        previous_end = tokens[i].0 + tokens[i].1.len();
        i += 1;
    }
    result
}

/// Every declaration with its doc lines and attributes.
pub(crate) fn entries(source: &str, stmts: &[Stmt]) -> Vec<Entry> {
    let mut result = Vec::new();
    let mut from = 0;
    for stmt in stmts {
        let (start, end) = (stmt.start, stmt.end);
        if end > source.len()
            || start > end
            || !source.is_char_boundary(start)
            || !source.is_char_boundary(end)
        {
            continue;
        }
        if let Some((name, kind, export)) = declared(stmt)
            && from <= start
        {
            let (lines, attrs) = leading(source, from, start);
            let params = match &stmt.kind {
                S::Fn(f) => f.params.iter().map(|p| p.name.clone()).collect(),
                S::AddOn(a) => a.inputs.iter().map(|p| p.name.clone()).collect(),
                _ => vec![],
            };
            let members = if kind == "interface" || kind == "enum" {
                members(source, stmt)
            } else {
                vec![]
            };
            result.push(Entry {
                name,
                kind,
                export,
                start,
                lines,
                attrs,
                members,
                params,
            });
        }
        from = end.max(from);
    }
    result
}

fn parameter_line(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim_start().strip_prefix("- ")?;
    let (name, doc) = rest.split_once(':')?;
    let name = name.trim().trim_matches('`');
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .then_some((name, doc.trim()))
}

struct Parts {
    prose: String,
    parameters: Vec<(String, String)>,
}

fn parts(entry: &Entry) -> Parts {
    let mut prose = Vec::new();
    let mut parameters = Vec::new();
    for (_, line) in &entry.lines {
        match parameter_line(line) {
            Some((name, doc)) if entry.takes_arguments() => {
                parameters.push((name.to_owned(), doc.to_owned()))
            }
            _ => prose.push(line.as_str()),
        }
    }
    let prose = prose.join("\n");
    Parts {
        prose: prose[..prose.floor_char_boundary(MAX_DOC)]
            .trim()
            .to_owned(),
        parameters,
    }
}

fn attr<'a>(entry: &'a Entry, name: &str) -> Option<&'a Attr> {
    entry.attrs.iter().find(|a| a.name == name)
}

fn metadata_of(entry: &Entry) -> Value {
    let doc = parts(entry);
    let mut item = json!({
        "docs": doc.prose,
        "examples": entry.attrs.iter().filter(|a| a.name == "example").map(|a| json!({
            "title": a.args.first().map(|x| &x.1),
            "code": a.body.clone().unwrap_or_default(),
        })).collect::<Vec<_>>(),
    });
    if let Some(a) = attr(entry, "deprecated") {
        item["deprecated"] =
            json!({"use": a.args.iter().find(|x| x.0.as_deref() == Some("use")).map(|x| &x.1)});
    }
    let see: Vec<_> = entry
        .attrs
        .iter()
        .filter(|a| a.name == "see")
        .flat_map(|a| a.args.iter().map(|x| x.1.clone()))
        .collect();
    if !see.is_empty() {
        item["see"] = json!(see);
    }
    if let Some(a) = attr(entry, "category") {
        item["category"] = json!(a.args.first().map(|x| &x.1));
    }
    for flag in ["experimental", "internal"] {
        if attr(entry, flag).is_some() {
            item[flag] = json!(true);
        }
    }
    if let Some(a) = attr(entry, "throws") {
        item["throws"] = json!(a.args.iter().map(|x| &x.1).collect::<Vec<_>>());
    }
    if entry.takes_arguments() {
        item["parameters"] = json!(
            doc.parameters
                .iter()
                .map(|(name, doc)| json!({"name": name, "docs": doc}))
                .collect::<Vec<_>>()
        );
    }
    if !entry.members.is_empty() {
        item["members"] = json!(
            entry
                .members
                .iter()
                .map(|m| {
                    let mut value = metadata_of(m);
                    value["name"] = json!(m.name);
                    value
                })
                .collect::<Vec<_>>()
        );
    }
    item
}

/// Documentation for the declaration that starts at `at`, in the shape
/// `kscript describe` and the docs command share.
#[cfg(feature = "docs")]
pub(crate) fn metadata(source: &str, at: usize) -> Option<Value> {
    let stmts = syntax::parse_source(source, true).ok()?;
    let entry = entries(source, &stmts)
        .into_iter()
        .find(|e| e.start == at)?;
    Some(public_metadata(&entry, &stmts))
}

/// What others see of a declaration: a `private` field is left out.
fn public_metadata(entry: &Entry, stmts: &[syntax::Stmt]) -> Value {
    let mut item = metadata_of(entry);
    let record = stmts.iter().find_map(|s| match &s.kind {
        S::Type(t) if t.name == entry.name => Some(t),
        _ => None,
    });
    if let (Some(t), Some(members)) = (
        record,
        item.get_mut("members").and_then(Value::as_array_mut),
    ) {
        members.retain(|m| m["name"].as_str().is_none_or(|n| t.access(n) != Some(true)));
    }
    item
}

/// Per-module documentation for `kscript describe FILE`.
pub(crate) fn describe(graph: &[Module]) -> Value {
    let mut result = Vec::new();
    for (index, module) in graph.iter().enumerate() {
        for entry in entries(&module.source, module.own_statements()) {
            if !entry.export && entry.attrs.is_empty() && entry.lines.is_empty() {
                continue;
            }
            let mut item = public_metadata(&entry, &module.stmts);
            item["module"] = json!(index);
            item["name"] = json!(entry.name);
            item["kind"] = json!(entry.kind);
            item["exported"] = json!(entry.export);
            result.push(item);
        }
    }
    json!(result)
}

/// Every declaration of `source`, parsed once per document.
pub(crate) fn index(source: &str) -> Vec<Entry> {
    syntax::parse_source(source, true)
        .map(|stmts| entries(source, &stmts))
        .unwrap_or_default()
}

fn find(all: &[Entry], at: usize) -> Option<&Entry> {
    all.iter().find_map(|e| {
        e.members
            .iter()
            .find(|m| m.start == at)
            .or((e.start == at).then_some(e))
    })
}

/// Markdown for editor hover: deprecation, prose, then the first example.
/// Only a declaration that starts at `at` has docs, never a local inside it.
pub(crate) fn hover_in(all: &[Entry], at: usize) -> Option<String> {
    let entry = find(all, at)?;
    let doc = parts(entry);
    let mut text = String::new();
    if let Some(a) = attr(entry, "deprecated") {
        text += "**Deprecated**";
        if let Some(name) = a.args.iter().find(|x| x.0.as_deref() == Some("use")) {
            text += &format!(": use `{}`", name.1);
        }
        text += "\n\n";
    }
    if attr(entry, "experimental").is_some() {
        text += "**Experimental**: the API may change.\n\n";
    }
    text += &doc.prose;
    for (name, doc) in &doc.parameters {
        text += &format!("\n- `{name}`: {doc}");
    }
    if let Some(body) = attr_example(entry) {
        text += &format!("\n\n```kscript\n{body}\n```");
    }
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
pub(crate) fn hover(source: &str, at: usize) -> Option<String> {
    hover_in(&index(source), at)
}

fn attr_example(entry: &Entry) -> Option<&str> {
    entry
        .attrs
        .iter()
        .find(|a| a.name == "example")
        .and_then(|a| a.body.as_deref())
}

/// The documentation of one parameter, for signature help.
pub(crate) fn parameter_doc_in(all: &[Entry], at: usize, name: &str) -> Option<String> {
    parts(find(all, at)?)
        .parameters
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, doc)| doc)
}

#[cfg(test)]
pub(crate) fn parameter_doc(source: &str, at: usize, name: &str) -> Option<String> {
    parameter_doc_in(&index(source), at, name)
}

fn error(code: &str, message: &str, start: usize, end: usize) -> Value {
    diagnostic_at(code, message, start, end)
}

fn resolves(path: &str, module: &Module, graph: &[Module]) -> bool {
    if module.imports.contains_key(path) {
        return true;
    }
    let (target, rest) = match module.qualified(path) {
        Some((index, rest)) => (&graph[index], rest),
        None => (module, path),
    };
    let mut parts = rest.split('.');
    let first = parts.next().unwrap_or("");
    let tail: Vec<&str> = parts.collect();
    // A member that only a comment names is not loaded, so nothing after it
    // can be looked up.
    target.member(first).is_some() || resolves_in(first, &tail, &target.stmts)
}

fn resolves_in(name: &str, tail: &[&str], stmts: &[Stmt]) -> bool {
    let named = |stmt: &&Stmt| declared(stmt).is_some_and(|(found, _, _)| found == name);
    let Some(stmt) = stmts.iter().rfind(named) else {
        return false;
    };
    match tail {
        [] => true,
        [member] => matches!(&stmt.kind, S::Type(t) if t.members.iter().any(|(m, _)| m == member)),
        _ => false,
    }
}

/// Errors for the entry module: placement, argument shape, parameter
/// names and links that name nothing.
pub(crate) fn errors(module: &Module, graph: &[Module]) -> Vec<Value> {
    let mut found = Vec::new();
    for entry in entries(&module.source, module.own_statements()) {
        check_entry(&entry, false, module, graph, &mut found);
        for member in &entry.members {
            check_entry(member, true, module, graph, &mut found);
        }
        if entry.takes_arguments() {
            for (at, line) in &entry.lines {
                if let Some((name, _)) = parameter_line(line)
                    && !entry.params.iter().any(|p| p == name)
                {
                    found.push(error(
                        "KS_DOC",
                        text!("Not a parameter of this function"),
                        *at,
                        *at + line.len(),
                    ));
                }
            }
        }
    }
    for mistake in &mut found {
        mistake["file"] = json!(module.path.to_string_lossy());
    }
    found
}

fn check_entry(
    entry: &Entry,
    member: bool,
    module: &Module,
    graph: &[Module],
    found: &mut Vec<Value>,
) {
    let mut seen: Vec<&str> = Vec::new();
    for a in &entry.attrs {
        macro_rules! bad {
            ($message:expr) => {
                found.push(error("KS_DOC", $message, a.start, a.end))
            };
        }
        if !allowed(&a.name, entry, member) {
            bad!(text!("This attribute does not apply to this declaration"));
            continue;
        }
        if !matches!(a.name.as_str(), "example" | "see") && seen.contains(&a.name.as_str()) {
            bad!(text!("Duplicate attribute"));
        }
        seen.push(&a.name);
        match a.name.as_str() {
            "example" => {
                if a.body.is_none() {
                    bad!(text!("Expected an example body"));
                }
                if a.args.len() > 1 || a.args.iter().any(|x| x.0.is_some()) {
                    bad!(text!("Expected at most one example title"));
                }
            }
            "deprecated" => {
                if a.args.len() > 1 || a.args.iter().any(|x| x.0.as_deref() != Some("use")) {
                    bad!(text!("Expected deprecated or deprecated(use: name)"));
                }
                for (_, target) in &a.args {
                    if !resolves(target, module, graph) {
                        found.push(error(
                            "KS_DOC_LINK",
                            text!("Names nothing in scope"),
                            a.start,
                            a.end,
                        ));
                    }
                }
            }
            "see" => {
                if a.args.is_empty() || a.args.iter().any(|x| x.0.is_some()) {
                    bad!(text!("Expected one or more names"));
                }
                for (_, target) in &a.args {
                    if !resolves(target, module, graph) {
                        found.push(error(
                            "KS_DOC_LINK",
                            text!("Names nothing in scope"),
                            a.start,
                            a.end,
                        ));
                    }
                }
            }
            "category" if a.args.len() != 1 || a.args[0].0.is_some() => {
                bad!(text!("Expected a category name"))
            }
            "throws"
                if a.args.is_empty()
                    || a.args.iter().any(|x| !x.1.starts_with(char::is_uppercase)) =>
            {
                bad!(text!("Expected one or more error type names"))
            }
            "cases" if a.args.len() != 1 || a.args[0].0.is_some() => {
                bad!(text!(
                    "Expected the name of the function that gives the rows"
                ))
            }
            "experimental" | "internal" | "only" if !a.args.is_empty() || a.body.is_some() => {
                bad!(text!("Takes no arguments"))
            }
            _ => {}
        }
        if a.name == "internal" && !entry.export {
            bad!(text!("Only an export can be internal"));
        }
    }
}

#[cfg(feature = "lsp")]
fn warning(
    code: &str,
    severity: &str,
    message: &str,
    start: usize,
    end: usize,
    extra: Value,
) -> Value {
    let mut item =
        json!({"code": code, "severity": severity, "message": message, "start": start, "end": end});
    if let Some(map) = extra.as_object() {
        for (k, v) in map {
            item[k] = v.clone();
        }
    }
    item
}

#[cfg(feature = "lsp")]
/// Whether a call of `old` is, as written, a call of `new`: `old` does nothing
/// but pass what it was given on to `new`, both take and give the same, neither
/// has a guard or an add-on, and nothing in the file makes either name mean
/// something else. Whatever cannot be told stays a suggestion.
fn forwards(module: &Module, old: &str, new: &str) -> bool {
    let source = module.source.as_str();
    let statements = module.own_statements();
    let function = |name: &str| {
        statements.iter().find_map(|s| match &s.kind {
            S::Fn(f) if f.name == name => source.get(s.start..s.end).map(|text| (f, text)),
            _ => None,
        })
    };
    let (Some((a, _)), Some((b, _))) = (function(old), function(new)) else {
        return false;
    };
    let ruled = |f: &Function| {
        f.generic.is_some()
            || f.builder.is_some()
            || f.body
                .iter()
                .any(|s| matches!(s.kind, S::Guard(..) | S::Apply(..)))
    };
    let value = |e: &Option<Expr>| e.as_ref().map(|e| source.get(e.start..e.end));
    let same = a.params.len() == b.params.len()
        && a.params.iter().zip(&b.params).all(|(x, y)| {
            (&x.name, &x.ty, x.optional, x.group, x.written)
                == (&y.name, &y.ty, y.optional, y.group, y.written)
                && value(&x.default) == value(&y.default)
                && x.group.is_none()
                && x.name != new
        });
    if !same || ruled(a) || ruled(b) || a.result != b.result || a.export && !b.export {
        return false;
    }
    // The whole body is the one call, with the parameters in their order, and
    // each name is declared once, inner functions included.
    if !passes_on(a, new)
        || functions_called(&module.stmts, old) != 1
        || functions_called(&module.stmts, new) != 1
    {
        return false;
    }
    // `new` must not come back to `old`: every function of the file that its
    // text names is read, defaults and method calls with it.
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric() && c != '_')
            .map(str::to_owned)
            .collect()
    };
    let mut reached = vec![new.to_owned()];
    let mut at = 0;
    while let Some(name) = reached.get(at).cloned() {
        at += 1;
        if let Some((_, text)) = function(&name) {
            for word in words(text) {
                if word == old {
                    return false;
                }
                if function(&word).is_some() && !reached.contains(&word) {
                    reached.push(word);
                }
            }
        }
    }
    only_called(source, old) && only_called(source, new)
}

#[cfg(feature = "lsp")]
/// Whether the body of `f` is `return new(its parameters)` and nothing else.
fn passes_on(f: &Function, new: &str) -> bool {
    let [
        Stmt {
            kind: S::Return(Some(value)),
            ..
        },
    ] = f.body.as_slice()
    else {
        return false;
    };
    let E::Call(callee, args) = &value.kind else {
        return false;
    };
    let named = |e: &Expr, name: &str| matches!(&e.kind, E::Name(found) if found == name);
    named(callee, new)
        && args.len() == f.params.len()
        && args
            .iter()
            .zip(&f.params)
            .all(|(arg, p)| arg.label.is_none() && named(&arg.value, &p.name))
}

#[cfg(feature = "lsp")]
/// How many functions of the program are called `name`, wherever they stand.
fn functions_called(stmts: &[Stmt], name: &str) -> usize {
    let mut found = 0;
    visit(stmts, &mut |item| {
        if let Item::Stmt(stmt) = item {
            found += usize::from(match &stmt.kind {
                S::Fn(f) => f.name == name,
                S::Lambda(bound, _) => bound == name,
                _ => false,
            });
        }
    });
    found
}

#[cfg(feature = "lsp")]
/// Whether `name` is never bound to anything: each place that has the word
/// calls it or declares the function. Comment lines and the `use:` of an
/// attribute do not count.
fn only_called(source: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    source
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("//"))
        .all(|line| {
            line.match_indices(name).all(|(at, _)| {
                let before = &line[..at];
                let after = &line[at + name.len()..];
                if before.chars().next_back().is_some_and(word)
                    || after.starts_with(word)
                    || line.starts_with('@') && before.trim_end().ends_with("use:")
                {
                    return true;
                }
                before.ends_with('.') || after.starts_with('(')
            })
        })
}

/// `@param name` of a parameter that the function does not have. It is read as
/// text elsewhere, so this is a warning.
fn unknown_params(source: &str, entry: &Entry, found: &mut Vec<Value>) {
    // A line of an example in ``` is not a tag.
    let mut fenced = false;
    for (at, line) in &entry.lines {
        let text = line.trim_start();
        fenced ^= text.starts_with("```");
        let Some(rest) = text.strip_prefix("@param ").filter(|_| !fenced) else {
            continue;
        };
        // As other languages write it: `{type} name`, `[name]` and `name?`.
        let mut rest = rest.trim_start();
        if rest.starts_with('{')
            && let Some((_, after)) = rest.split_once('}')
        {
            rest = after;
        }
        let name = rest.split_whitespace().next().unwrap_or_default();
        let name = name.trim_end_matches(':').trim_matches('`');
        let name = name.strip_prefix('[').unwrap_or(name);
        let name = name.split([']', '=', '?']).next().unwrap_or_default();
        if name.is_empty() || entry.params.iter().any(|p| p == name) {
            continue;
        }
        let has = match entry.params.is_empty() {
            true => "none".into(),
            false => entry.params.join(", "),
        };
        let said = format!(
            "{} has no parameter {name}. Its parameters: {has}",
            entry.name
        );
        // The offset of a line can be that of the space after the slashes.
        let start = at
            + source
                .get(*at..)
                .and_then(|rest| rest.find('@'))
                .unwrap_or(0);
        let mut warning = error("KS_DOC", &said, start, start + text.trim_end().len());
        warning["severity"] = json!("warning");
        found.push(warning);
    }
}

#[cfg(feature = "lsp")]
/// Deprecation and experimental use sites, and thrown types missing from
/// `@throws`, in the entry module. Only qualified imports, local names and
/// arrow methods whose name no other candidate shares are resolved.
pub(crate) fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    let mut named = Vec::new();
    // (module, name) -> (flag, use)
    let mut flagged: BTreeMap<(usize, String), (&'static str, Option<String>, bool)> =
        BTreeMap::new();
    for (index, module) in graph.iter().enumerate() {
        for e in entries(&module.source, module.own_statements()) {
            if index == 0 && e.takes_arguments() {
                unknown_params(&module.source, &e, &mut named);
            }
            let method = e.params.first().is_some_and(|p| p == "self");
            if let Some(a) = attr(&e, "deprecated") {
                let target = a.args.first().map(|x| x.1.clone());
                flagged.insert((index, e.name.clone()), ("KS_DEPRECATED", target, method));
            } else if attr(&e, "experimental").is_some() {
                flagged.insert((index, e.name.clone()), ("KS_EXPERIMENTAL", None, method));
            }
        }
    }
    let mut found = named;
    // `through` is a call as `alias.old(…)`, as the program was parsed.
    let mut report = |span: (usize, usize), key: &(usize, String), rewrite: bool, through: bool| {
        let (code, target, method) = &flagged[key];
        // A use written by name, or through an import's alias: what stands
        // there can be swapped when the two functions take the same. A bare
        // name must not be a binding of this file, old or new.
        // Called where it stands, and, from an import, as `alias.old(…)`: a
        // name from an import list would be left in the list.
        let called = entry
            .source
            .get(span.1..)
            .is_some_and(|t| t.starts_with('('));
        let certain = rewrite
            && !method
            && called
            && through == (key.0 != 0)
            && target.as_ref().is_some_and(|new| {
                !flagged.contains_key(&(key.0, new.clone())) && forwards(&graph[key.0], &key.1, new)
            });
        let (severity, message) = if *code == "KS_DEPRECATED" {
            ("warning", "This is deprecated")
        } else {
            ("information", "This is experimental and may change")
        };
        let mut item = warning(
            code,
            severity,
            message,
            span.0,
            span.1,
            json!({"use": target, "file": entry.path.to_string_lossy()}),
        );
        if certain {
            item["certain"] = json!(true);
        }
        found.push(item);
    };
    let imports: BTreeMap<&str, usize> = entry
        .imports
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    visit(&entry.stmts, &mut |item| {
        let Item::Expr(e) = item else { return };
        match &e.kind {
            E::Property(recv, name, _, at) | E::Method(recv, name, _, at) => {
                if let E::Name(alias) = &recv.kind
                    && let Some(&index) = imports.get(alias.as_str())
                {
                    let key = (index, name.clone());
                    if flagged.contains_key(&key) {
                        // Only where the alias stands at the call: a listed name
                        // is a member of the alias too.
                        let call =
                            recv.end < *at && entry.source.get(recv.start..recv.end) == Some(alias);
                        report((*at, *at + name.len()), &key, call, true);
                    }
                } else if matches!(&e.kind, E::Method(..)) {
                    let hits: Vec<_> = flagged
                        .iter()
                        .filter(|((m, n), (_, _, method))| *m != 0 && n == name && *method)
                        .map(|(k, _)| k.clone())
                        .collect();
                    if let [key] = hits.as_slice() {
                        report((*at, *at + name.len()), key, false, false);
                    }
                }
            }
            E::Name(name) => {
                let key = (0, name.clone());
                if flagged.contains_key(&key) {
                    report((e.start, e.end), &key, true, false);
                }
            }
            _ => {}
        }
    });
    for e in entries(&entry.source, entry.own_statements()) {
        let Some(a) = attr(&e, "throws") else {
            continue;
        };
        let Some(Stmt { kind: S::Fn(f), .. }) = entry
            .stmts
            .iter()
            .find(|s| matches!(&s.kind, S::Fn(f) if f.name == e.name))
        else {
            continue;
        };
        visit(&f.body, &mut |item| {
            if let Item::Expr(x) = item
                && let E::Throw(Some(value)) = &x.kind
                && let E::Map(fields, _) = &value.kind
                && let Some((_, kind)) = fields.iter().find(|(key, _)| key == "type")
                && let E::Str(kind) = &kind.kind
                && !a
                    .args
                    .iter()
                    .any(|d| d.1 == kind.rsplit('.').next().unwrap_or(kind))
            {
                found.push(warning(
                    "KS_THROWS",
                    "warning",
                    "This function throws a type that @throws does not list",
                    x.start,
                    x.end,
                    json!({"type": kind}),
                ));
            }
        });
    }
    found
}

#[cfg(any(feature = "testing", test))]
/// One runnable example: source for a module that imports the declaring
/// file under `alias` and then runs the example body.
pub(crate) struct Example {
    pub name: String,
    pub title: Option<String>,
    pub body: String,
    pub start: usize,
}

#[cfg(any(feature = "testing", test))]
pub(crate) fn examples(source: &str) -> crate::Result<Vec<Example>> {
    let stmts = syntax::parse_source(source, true)?;
    let mut result = Vec::new();
    for e in entries(source, &stmts) {
        for a in e.attrs.iter().filter(|a| a.name == "example") {
            result.push(Example {
                name: e.name.clone(),
                title: a.args.first().map(|x| x.1.clone()),
                body: a.body.clone().unwrap_or_default(),
                start: a.start,
            });
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "/// Redirects.\n/// - route: where to go\n/// - status: 303 by default\n@example {\n    echo 1\n}\n@deprecated(use: other)\nexport fn redirect(route: string, status: int = 303): int => status\nexport fn other(): int => 1\n";

    #[test]
    fn hover_leads_with_deprecation_and_ends_with_the_first_example() {
        let at = SOURCE.find("export fn redirect").unwrap();
        let text = hover(SOURCE, at).unwrap();
        assert!(text.starts_with("**Deprecated**"));
        assert!(text.contains("`other`"));
        assert!(text.trim_end().ends_with("```"));
        assert!(hover(SOURCE, SOURCE.len()).is_none());
    }

    #[test]
    fn parameter_docs_come_from_the_list_and_unknown_names_find_nothing() {
        let at = SOURCE.find("export fn redirect").unwrap();
        assert!(parameter_doc(SOURCE, at, "route").is_some());
        assert!(parameter_doc(SOURCE, at, "missing").is_none());
    }

    #[test]
    fn locals_never_inherit_docs_and_large_files_stay_linear() {
        let at = SOURCE.find("route: string").unwrap();
        assert!(
            hover(SOURCE, at).is_none(),
            "a parameter is not the function"
        );
        let big: String = (0..3000)
            .map(|i| format!("/// doc {i}\nexport fn f{i}(): int => 1\n"))
            .collect();
        let started = std::time::Instant::now();
        let all = index(&big);
        for entry in &all {
            assert!(hover_in(&all, entry.start).is_some());
        }
        assert!(started.elapsed().as_secs() < 5);
    }

    /// A link asked a map of all names before. In it, the last of two won.
    #[test]
    fn a_link_finds_the_last_declaration_of_a_name() {
        let source = "interface Card { size: int }\nfn free() { }\n\
            interface Card { name: string }\nlet other = 1\nstruct Side { size: int }\n\
            enum Card { RED }\nfn Side() { }\ninterface Card { size: int, of: string }\n";
        let all = crate::syntax::parse(source).unwrap();
        let mut members = 0;
        for end in 0..=all.len() {
            let stmts = &all[..end];
            let map: BTreeMap<_, _> = stmts
                .iter()
                .filter_map(|stmt| Some((declared(stmt)?.0, stmt)))
                .collect();
            for name in ["Card", "Side", "free", "other", "card", "", "#Card"] {
                assert_eq!(resolves_in(name, &[], stmts), map.contains_key(name));
                assert!(!resolves_in(name, &["size", "x"], stmts));
                for member in ["size", "name", "of", "RED", ""] {
                    let has = |stmt: &&Stmt| matches!(&stmt.kind, S::Type(t) if t.members.iter().any(|m| m.0 == member));
                    let found = map.get(name).is_some_and(has);
                    assert_eq!(
                        resolves_in(name, &[member], stmts),
                        found,
                        "{name}.{member}"
                    );
                    members += usize::from(found);
                }
            }
        }
        assert!(members > 0);
    }

    #[test]
    fn a_broken_file_reports_its_parse_error_for_examples() {
        assert!(examples("@example { echo (\n}\nexport fn f(): int => 1\n").is_err());
    }

    #[test]
    fn plain_comment_runs_still_document_older_exports() {
        let source = "// Old style.\nexport fn f(): int => 1\n";
        let stmts = syntax::parse_source(source, false).unwrap();
        let found = entries(source, &stmts);
        assert_eq!(found[0].lines[0].1, "Old style.");
    }

    #[test]
    fn examples_keep_their_titles_and_dedent_the_body() {
        let source = "@example(\"a\") {\n    let x = 1\n    echo x\n}\nexport fn f(): int => 1\n";
        let found = examples(source).unwrap();
        assert_eq!(found[0].title.as_deref(), Some("a"));
        assert_eq!(found[0].body, "let x = 1\necho x");
    }
}
