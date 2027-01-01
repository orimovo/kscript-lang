//! Read-only compiler queries and checked, same-buffer refactor previews.
use super::{
    Document,
    analysis::{Analysis, Span, Symbol},
    offset,
};
use crate::json::json;
use crate::{
    compiler, domain, frontend,
    syntax::{self, S},
    values::{FIELDS, MAX_BYTES, TYPES},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

fn entry(name: &str, signature: &str, description: &str) -> Value {
    json!({"name":name,"signature":signature,"description":description})
}

fn method(receiver: &str, name: &str, count: usize, result: &str) -> Value {
    let qualified = format!("{receiver}->{name}");
    let found = crate::method_docs::lookup(receiver, name, count);
    let args: Vec<String> = match &found {
        Some(doc) => doc.parameters.iter().map(|&p| p.to_owned()).collect(),
        None => (1..=count).map(|n| format!("arg{n}")).collect(),
    };
    let description = match &found {
        Some(doc) if !doc.example.is_empty() => {
            let example = doc.example.replace("; ", "\n");
            format!(
                "{}.\n\nExample:\n{example}\nprints {}",
                doc.description, doc.prints
            )
        }
        Some(doc) => format!("{}.", doc.description),
        None => format!("A {receiver} method taking {count} arguments. Returns {result}."),
    };
    let mut data = entry(
        &qualified,
        &format!("{qualified}({}): {result}", args.join(", ")),
        &description,
    );
    data["parameters"] = json!(args);
    data
}

pub(super) fn documentation() -> Vec<Value> {
    let mut items = vec![entry(
        "assert",
        "assert(condition: bool)",
        "Available only in .test.kscript files. Fails the test with KS_ASSERT if the condition is false.",
    )];
    items[0]["parameters"] = json!(["condition: bool"]);
    for &name in TYPES {
        let fields: Vec<_> = FIELDS
            .iter()
            .filter_map(|(t, f, _)| (*t == name).then_some(*f))
            .collect();
        let mut text = format!("KScript {name} type.");
        if !fields.is_empty() {
            text += &format!(" Properties: {}.", fields.join(", "));
        }
        items.push(entry(name, name, &text));
    }
    for &(name, field, result) in FIELDS {
        let key = format!("{name}.{field}");
        items.push(entry(
            &key,
            &format!("{key}: {result}"),
            &format!("A {name} property of type {result}."),
        ));
    }
    for (recv, name, count, ty) in domain::methods() {
        items.push(method(recv, name, count, ty));
    }
    for call in frontend::catalog()["calls"].as_array().unwrap() {
        let name = call["name"].as_str().unwrap();
        let args: Vec<_> = call["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let optional = if p["required"] == true || p["groupRequired"] == true {
                    ""
                } else {
                    "?"
                };
                format!(
                    "{}{optional}: {}",
                    p["name"].as_str().unwrap(),
                    p["type"].as_str().unwrap()
                )
            })
            .collect();
        let mut data = entry(
            name,
            &format!("{name}({})", args.join(", ")),
            &format!("Effects: {}", call["effects"]),
        );
        data["parameters"] = json!(args);
        items.push(data);
    }
    items
}

/// The words that shape a declaration: the word, its form and what it does.
const KEYWORDS: &[(&str, &str, &str)] = &[
    (
        "struct",
        "struct Name { field: Type }",
        "Concrete data with named fields and methods.",
    ),
    (
        "json",
        "json Name for Type { field: \"key\", other: \"parent.key\" }",
        "Names the JSON keys of a struct, for parseJson and toJson.",
    ),
    (
        "strict",
        "json Name for Type strict { }",
        "Refuses input with a key the mapping does not name.",
    ),
    (
        "reads",
        "post(\"/path\", handler)->reads(Name)",
        "Reads the JSON body of a route through a json mapping. A form keeps its field names.",
    ),
    (
        "error",
        "error Name(status: 409, exposed) { field: Type }",
        "A failure with a checked payload, for throw and catch. The brackets are for an error that a web visitor may meet.",
    ),
    (
        "status",
        "error Name(status: 409)",
        "The HTTP status of a request that ends with this error, 400 to 599.",
    ),
    (
        "exposed",
        "error Name(status: 409, exposed)",
        "The visitor also gets the message and the fields of this error.",
    ),
    (
        "private",
        "field: private Type",
        "Only constructor calls and literals in this file set or read the field.",
    ),
    (
        "set",
        "field: private set Type",
        "Anyone reads the field. Only this file sets it.",
    ),
    (
        "can",
        "fn name(...): Type->can(policy)",
        "A guard: the policy must allow the call before the function runs.",
    ),
];

pub(super) struct Call<'a> {
    pub(super) name: &'a str,
    pub(super) receiver: Option<&'a str>,
    /// The word before the `.` in `alias.name(..)`.
    pub(super) alias: Option<&'a str>,
    position: usize,
    label: Option<&'a str>,
}

/// The type of `name` in a record spelled `{ a: int, b: string }`, which is
/// how the compiler names a `parallel` result.
fn record_field<'a>(record: &'a str, name: &str) -> Option<&'a str> {
    let body = record.strip_prefix("{ ")?.strip_suffix(" }")?;
    let mut depth = 0usize;
    body.split(|c| {
        match c {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        c == ',' && depth == 0
    })
    .find_map(|field| field.trim().strip_prefix(name)?.strip_prefix(": "))
}

pub(super) fn active_call<'a>(tokens: &[&'a str]) -> Option<Call<'a>> {
    let (mut depth, mut commas, mut last) = (0, 0, None);
    for (i, t) in tokens.iter().enumerate().rev() {
        match *t {
            ")" | "]" | "}" => depth += 1,
            "(" | "[" | "{" if depth > 0 => depth -= 1,
            "," if depth == 0 => {
                commas += 1;
                last.get_or_insert(i + 1);
            }
            "[" | "{" => return None,
            "(" => {
                let (name, before) = tokens[..i].split_last()?;
                if matches!(before.last(), Some(&"fn" | &"?.")) {
                    return None;
                }
                let alias = match before {
                    [.., alias, "."] => Some(*alias),
                    _ => None,
                };
                let receiver = match before {
                    [.., receiver, "->"] => Some(*receiver),
                    _ => None,
                };
                let label = match &tokens[last.unwrap_or(i + 1)..] {
                    [label, ":", ..] | ["not", label] | [label] => Some(*label),
                    _ => None,
                };
                return Some(Call {
                    name,
                    receiver,
                    alias,
                    position: commas,
                    label,
                });
            }
            _ => {}
        }
    }
    None
}

pub(super) fn rich_item(name: &str, kind: &str, detail: &str, docs: &str) -> Value {
    json!({"label":name,"category":kind,"detail":detail,"documentation":docs,"deprecated":docs.starts_with("**Deprecated**")})
}

impl Analysis<'_> {
    fn receiver(&self, token: &str, at: usize) -> String {
        if let Some((_, s)) = self.visible(at).find(|(_, s)| s.name == token) {
            return s.ty.trim_end_matches('?').into();
        }
        if token.starts_with(['\'', '"']) {
            "string".into()
        } else if token.starts_with('@') {
            "handle".into()
        } else if token.parse::<i64>().is_ok() {
            "int".into()
        } else {
            token.to_owned()
        }
    }

    fn qualified(&self, call: &Call<'_>, at: usize) -> String {
        match call.receiver {
            Some(recv) => format!("{}->{}", self.receiver(recv, at), call.name),
            None => call.name.into(),
        }
    }

    pub fn block_signature(&self, server: &super::Server, uri: &str, at: usize) -> Option<Value> {
        let (_, tokens) = syntax::cursor(&self.source[..at])?;
        let call = active_call(&tokens).filter(|call| call.alias.is_none())?;
        let params = crate::editor::block_parameters(self.source, at, &tokens, |tree, names| {
            let graph = server.open_graph(uri, uri, self.source, tree, names)?;
            compiler::signatures(&graph).ok()?;
            Some(graph)
        })?;
        let active = params
            .iter()
            .position(|p| Some(p.name.as_str()) == call.label)
            .unwrap_or(call.position)
            .min(params.len().saturating_sub(1));
        let labels: Vec<_> = params
            .iter()
            .map(|p| {
                let optional = if p.optional || p.default.is_some() {
                    "?"
                } else {
                    ""
                };
                format!("{}{optional}: {}", p.name, p.ty)
            })
            .collect();
        let label = format!("{}({})", call.name, labels.join(", "));
        let parameters: Vec<_> = labels.iter().map(|label| json!({"label":label})).collect();
        Some(
            json!({"signatures":[{"label":label,"documentation":"","parameters":parameters}],"activeSignature":0,"activeParameter":active}),
        )
    }

    pub fn signature(&self, at: usize, docs: &[Value]) -> Value {
        let Some((_, tokens)) = syntax::cursor(&self.source[..at]) else {
            return Value::Null;
        };
        let Some(call) = active_call(&tokens).filter(|call| call.alias.is_none()) else {
            return Value::Null;
        };
        let name = self.qualified(&call, at);
        if name == "assert" && !self.doc.test_source {
            return Value::Null;
        }
        if let Some(&id) = self.functions.get(&name) {
            return self.declared_signature(id, &call);
        }
        let mut active = call.position;
        let mut signatures = Vec::new();
        for data in docs
            .iter()
            .filter(|d| d["name"] == name && d["parameters"].is_array())
        {
            let params: Vec<_> = data["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| json!({"label":p}))
                .collect();
            if let Some(label) = call.label
                && let Some(i) = params.iter().position(|p| {
                    p["label"]
                        .as_str()
                        .is_some_and(|s| s.split(['?', ':']).next() == Some(label))
                })
            {
                active = i;
            }
            signatures.push(json!({"label":data["signature"],"documentation":data["description"],"parameters":params}));
        }
        if signatures.is_empty() {
            return Value::Null;
        }
        let best = signatures
            .iter()
            .position(|s| s["parameters"].as_array().unwrap().len() > active)
            .unwrap_or_default();
        let n = signatures[best]["parameters"].as_array().unwrap().len();
        json!({"signatures":signatures,"activeSignature":best,"activeParameter":active.min(n.saturating_sub(1))})
    }

    /// Signature help for a function that this file declares.
    pub(super) fn declared_signature(&self, id: usize, call: &Call<'_>) -> Value {
        let s = &self.symbols[id];
        let params: Vec<_> = s.parameters.iter().map(|&i| &self.symbols[i]).collect();
        let active = params
            .iter()
            .position(|p| Some(p.name.as_str()) == call.label)
            .unwrap_or(call.position);
        let labels: Vec<_> = params
            .iter()
            .map(|p| {
                let from = self.utf16(p.selection.start) - self.utf16(s.span.start);
                let to = from + p.name.encode_utf16().count();
                json!({"label":[from,to],"documentation":crate::doc::parameter_doc_in(&self.docs, s.span.start, &p.name).unwrap_or_else(|| p.signature.clone())})
            })
            .collect();
        let n = labels.len();
        json!({"signatures":[{"label":s.signature,"documentation":s.docs,"parameters":labels}],"activeSignature":0,"activeParameter":active.min(n.saturating_sub(1))})
    }

    /// Inside `export { … }`: the file's declarations not yet listed.
    fn export_complete(&self, at: usize) -> Option<Value> {
        let before = self.source.get(..at)?;
        let prefix = before
            .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()?;
        let start = at - prefix.len();
        let head = &before[..before.rfind("export")?];
        let list = before[head.len() + 6..].trim_start().strip_prefix('{')?;
        if list.contains('}') || !(head.is_empty() || head.ends_with('\n')) {
            return None;
        }
        let listed: Vec<&str> = list.split(',').map(str::trim).collect();
        let mut items: Vec<_> = self
            .functions
            .values()
            .chain(self.types.values())
            .chain(self.constants.values())
            .map(|&id| &self.symbols[id])
            .filter(|s| {
                !s.exported
                    && !s.name.contains(['#', '.'])
                    && s.name.starts_with(prefix)
                    && !listed.contains(&s.name.as_str())
            })
            .collect();
        items.sort_unstable_by_key(|s| &s.name);
        items.dedup_by_key(|s| &s.name);
        let items: Vec<_> = items
            .iter()
            .map(|s| rich_item(&s.name, s.kind, &s.signature, &s.docs))
            .collect();
        Some(json!({"items":items,"range":self.range(&(start..at)),"incomplete":false}))
    }

    /// Completion inside the `{…}` of an html fence: slot names (view
    /// parameters, component fields), then the fields of the slot's type after
    /// a `.`, and the component's actions after `on={`.
    pub fn fence_complete(&self, at: usize) -> Option<Value> {
        if let Some(answer) = self.export_complete(at) {
            return Some(answer);
        }
        if let Some(answer) = self.markup_complete(at) {
            return Some(answer);
        }
        let fence = self
            .fences
            .iter()
            .find(|f| f.body.start <= at && at <= f.body.end)?;
        let before = &self.source[fence.body.start..at];
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
        let typed = before.trim_end_matches(word);
        let path = &before[typed.len()..];
        if let Some(answer) = self.tag_complete(before, at) {
            return Some(answer);
        }
        // After `{`, or anywhere in an unfinished `{…}` or `<k:…>` header.
        let brace = typed.strip_suffix('{').filter(|t| !t.ends_with('\\'));
        let inside = before.rfind('{').is_some_and(|i| {
            !before[..i].ends_with('\\') && syntax::closing_brace(before, i + 1).is_none()
        });
        let header = before
            .rfind("<k:")
            .is_some_and(|i| syntax::closing_angle(before, i + 3).is_none());
        if brace.is_none() && !(header || inside && !path.is_empty()) {
            return None;
        }
        let (names, prefix) = path.rsplit_once('.').unwrap_or(("", path));
        let start = at - prefix.len();
        let handler = brace.is_some_and(|open| {
            open.trim_end()
                .strip_suffix('=')
                .is_some_and(super::analysis::action_attribute)
        });
        let input = brace
            .and_then(|open| super::analysis::bound_action(open.trim_end().strip_suffix('=')?));
        let mut items = vec![];
        let mut push = |s: &Symbol| {
            items.push(rich_item(&s.name, s.kind, &s.signature, &s.docs));
        };
        if let Some(action) = input {
            if !names.is_empty() {
                return None;
            }
            fence
                .actions
                .iter()
                .map(|&id| &self.symbols[id])
                .filter(|s| s.name == action)
                .flat_map(|s| &s.parameters)
                .map(|&id| &self.symbols[id])
                .filter(|s| s.name.starts_with(prefix))
                .for_each(&mut push);
        } else if handler {
            if !names.is_empty() {
                return None;
            }
            fence
                .actions
                .iter()
                .map(|&id| &self.symbols[id])
                .filter(|s| s.name.starts_with(prefix))
                .for_each(&mut push);
        } else if names.is_empty() {
            fence
                .slots
                .iter()
                .chain(&fence.locals)
                .map(|&id| &self.symbols[id])
                .filter(|s| s.selection.start < at && s.name.starts_with(prefix))
                .for_each(&mut push);
            // Functions and views, once there is something to match.
            if !prefix.is_empty() {
                self.functions
                    .values()
                    .map(|&id| &self.symbols[id])
                    .filter(|s| s.name.starts_with(prefix))
                    .for_each(&mut push);
            }
        } else {
            let mut parts = names.split('.');
            let root = parts.next()?;
            // A loop's name is nearer than a parameter of the same name.
            let mut ty = fence
                .slots
                .iter()
                .chain(&fence.locals)
                .map(|&id| &self.symbols[id])
                .rfind(|s| s.name == root && s.selection.start < at)?
                .ty
                .clone();
            for part in parts {
                let id = *self
                    .members
                    .get(self.types.get(ty.trim_end_matches('?'))?)?
                    .get(part)?;
                ty = self.symbols[id].ty.clone();
            }
            let fields = self
                .members
                .get(self.types.get(ty.trim_end_matches('?'))?)?;
            let mut found: Vec<&Symbol> = fields
                .iter()
                .filter(|(name, _)| name.starts_with(prefix))
                .map(|(_, &id)| &self.symbols[id])
                .collect();
            found.sort_by_key(|s| s.selection.start);
            found.into_iter().for_each(&mut push);
        }
        items.truncate(256);
        Some(json!({"items":items,"range":self.range(&(start..at)),"incomplete":false}))
    }

    /// Tags, attributes and style properties of an html block.
    fn markup_complete(&self, at: usize) -> Option<Value> {
        // The opening line, with either line end.
        let opening = |t: &str| {
            let rest = t.strip_prefix("```html")?;
            let rest = rest.strip_prefix('\r').unwrap_or(rest);
            rest.strip_prefix('\n').map(|rest| t.len() - rest.len())
        };
        let (start, from) = self.tokens.iter().find_map(|&(i, t)| {
            let from = opening(t)?;
            (i < at && at + 3 <= i + t.len()).then_some((i, from))
        })?;
        let before = self.source.get(start + from..at)?;
        let (typed, found) = super::markup::names(before)?;
        let items: Vec<_> = found
            .iter()
            .map(|&(name, kind)| rich_item(name, kind, name, ""))
            .collect();
        let range = self.range(&(at - typed..at));
        Some(json!({"items":items,"range":range,"incomplete":false}))
    }

    /// The tag names after `<k:`, and the closing tag of the open block after
    /// `</`.
    fn tag_complete(&self, before: &str, at: usize) -> Option<Value> {
        let typed = before.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let mut prefix = &before[typed.len()..];
        let mut labels: Vec<String> = vec![];
        if typed.ends_with("<k:") {
            let tags = [
                "if", "else", "for", "match", "case", "let", "layout", "page", "raw",
            ];
            labels.extend(tags.map(str::to_owned));
        } else {
            let lead = before.rfind("</")?;
            prefix = &before[lead + 2..];
            if !"k:".starts_with(prefix) && !prefix.starts_with("k:") {
                return None;
            }
            let mut open = vec![];
            for (i, _) in before[..lead].match_indices('k') {
                let block = ["if", "for", "match", "page"].into_iter().find(|name| {
                    before[i..]
                        .strip_prefix("k:")
                        .is_some_and(|t| t.starts_with(name))
                });
                match (&before[..i], block) {
                    (head, Some(name)) if head.ends_with("</") => {
                        open.pop_if(|last| *last == name);
                    }
                    (head, Some(name)) if head.ends_with('<') => open.push(name),
                    _ => {}
                }
            }
            labels.push(format!("k:{}>", open.last()?));
        }
        let items: Vec<_> = labels
            .iter()
            .filter(|label| label.starts_with(prefix))
            .map(|label| rich_item(label, "keyword", label, ""))
            .collect();
        let start = at - prefix.len();
        Some(json!({"items":items,"range":self.range(&(start..at)),"incomplete":false}))
    }

    pub fn enrich(&self, mut data: Value, at: usize, docs: &[Value]) -> Value {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let start = self.source[..at].trim_end_matches(word).len();
        let prefix = &self.source[start..at];
        // What stands in `{ }` of a text is read without the text around it.
        let code = match crate::editor::written_in_text(self.source, at) {
            Some((quote, brace)) => {
                format!(
                    "{}{}",
                    &self.source[..quote],
                    &self.source[brace + 1..start]
                )
            }
            None => match crate::editor::written_on_fence(self.source, start) {
                Some((fence, typed)) => format!(
                    "{}null\nlet typed_block: {}",
                    &self.source[..fence],
                    &self.source[typed..start]
                ),
                None => self.source[..start].to_owned(),
            },
        };
        let Some((_, tokens)) = syntax::cursor(&code) else {
            data["items"] = json!([]);
            return data;
        };
        let member = match tokens.as_slice() {
            [.., recv, op @ ("." | "?." | "->")] => Some((
                self.receiver(recv, start),
                if *op == "->" { "->" } else { "." },
            )),
            _ => None,
        };
        let function = active_call(&tokens)
            .filter(|call| call.alias.is_none())
            .and_then(|call| self.functions.get(call.name))
            .map(|&i| &self.symbols[i]);
        let mut items = Vec::new();
        let mut budget = 120_000usize;
        let mut original = std::mem::take(&mut data["items"]);
        // What a bundle offers here, which no other entry of the reply holds.
        let libraries = data.as_object_mut().and_then(|data| data.remove("members"));
        let suffix = if self.source[at..]
            .trim_start_matches(word)
            .trim_start()
            .starts_with('(')
        {
            ""
        } else {
            "()"
        };
        // The cursor parser can recover the binding without knowing the
        // result of a binary expression or method chain. Use the checked
        // receiver only for a direct access on that same visible variable.
        if let Some(labels) = original.as_array_mut()
            && !matches!(tokens.as_slice(), [.., "." | "?." | "->", _, _])
            && let [.., name, op @ ("." | "?." | "->")] = tokens.as_slice()
            && let Some((_, symbol)) = self
                .visible(start)
                .find(|(_, s)| s.name == *name && s.kind != "function")
        {
            let mut seen: HashSet<String> = labels
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim_end_matches("()").to_owned())
                .collect();
            if *op == "->" {
                for (recv, method, _, _) in domain::methods() {
                    if compiler::accepts_receiver(recv, &symbol.ty)
                        && method.starts_with(prefix)
                        && seen.insert(method.into())
                    {
                        labels.push(json!(format!("{method}{suffix}")));
                    }
                }
            } else if *op == "?." || !symbol.ty.ends_with('?') {
                for &(recv, field, _) in FIELDS {
                    if recv == compiler::receiver(&symbol.ty)
                        && field.starts_with(prefix)
                        && seen.insert(field.into())
                    {
                        labels.push(json!(field));
                    }
                }
            }
        }
        let mut append = |item: Value| {
            let size = item.to_string().len();
            if size <= budget && items.len() < 256 {
                budget -= size;
                items.push(item);
            } else {
                data["incomplete"] = json!(true);
            }
        };
        for v in original.as_array().unwrap() {
            let label = v.as_str().unwrap();
            let name = label.trim_end_matches("()").trim_end_matches(": ");
            let mut detail = rich_item(label, "parameter", name, "");
            let library = libraries.as_ref().and_then(Value::as_array);
            if let Some(library) = library.and_then(|all| all.iter().find(|m| m["name"] == name)) {
                let text = |key: &str| library[key].as_str().unwrap_or_default();
                let version = library["version"].as_str().unwrap_or("not installed");
                let package = format!("{} {version}", text("package"));
                detail = rich_item(label, "module", &package, text("documentation"));
            } else if let Some((recv, op)) = &member {
                let category = if *op == "." { "property" } else { "method" };
                let key = format!("{recv}{op}{name}");
                if *op == "."
                    && let Some(&id) = self
                        .types
                        .get(recv)
                        .and_then(|id| self.members.get(id))
                        .and_then(|fields| fields.get(name))
                {
                    let m = &self.symbols[id];
                    detail = rich_item(label, m.kind, &m.signature, &m.docs);
                } else if let Some(d) = docs.iter().find(|d| d["name"] == key) {
                    detail = rich_item(
                        label,
                        category,
                        d["signature"].as_str().unwrap(),
                        d["description"].as_str().unwrap(),
                    );
                } else if let Some(ty) = record_field(recv, name).filter(|_| *op == ".") {
                    detail = rich_item(label, category, &format!("{name}: {ty}"), "");
                } else {
                    detail = rich_item(label, category, &key, "");
                }
            } else if name == "assert"
                && self.doc.test_source
                && let Some(d) = docs.iter().find(|d| d["name"] == name)
            {
                detail = rich_item(
                    label,
                    "function",
                    d["signature"].as_str().unwrap(),
                    d["description"].as_str().unwrap(),
                );
            } else if let Some(p) = function.and_then(|f| {
                f.parameters
                    .iter()
                    .map(|&i| &self.symbols[i])
                    .find(|p| p.name == name)
            }) {
                detail = rich_item(label, "parameter", &p.signature, &p.docs);
            } else if let Some(&id) = self.types.get(name) {
                let ty = &self.symbols[id];
                detail = rich_item(label, ty.kind, &ty.signature, &ty.docs);
            }
            append(detail);
        }
        // Keep the compiler's filtering for argument labels, fields and methods.
        // Add lexical bindings only where an expression can start.
        // With nothing typed yet, the names are offered where an expression
        // starts: after an operator, or on a line of its own.
        let line = self.source[..start].trim_end_matches([' ', '\t']);
        let fresh = line.ends_with('\n') && active_call(&tokens).is_none();
        if member.is_none()
            && (fresh && (!prefix.is_empty() || !line.trim_end().is_empty())
                || matches!(
                    tokens.last().copied(),
                    None | Some(
                        "echo"
                            | "return"
                            | "="
                            | "=>"
                            | "if"
                            | "while"
                            | "in"
                            | "+"
                            | "-"
                            | "*"
                            | "/"
                            | "=="
                            | "!="
                            | "??"
                            | "{"
                            | ";"
                            | "("
                            | ","
                            | "["
                            | "?"
                    )
                ) && (!prefix.is_empty() || !tokens.is_empty()))
        {
            let mut seen = HashSet::new();
            for (_, s) in self
                .visible(start)
                .filter(|(_, s)| s.name.starts_with(prefix))
            {
                if seen.insert(&s.name) {
                    let label = if s.kind == "function" {
                        format!("{}{suffix}", s.name)
                    } else {
                        s.name.clone()
                    };
                    append(rich_item(&label, s.kind, &s.signature, &s.docs));
                }
            }
        }
        data["items"] = json!(items);
        data
    }

    pub fn edits(
        &self,
        spans: &[Span],
        name: &str,
        context: Option<(&super::Server, &str)>,
        project: bool,
    ) -> Option<(String, Value)> {
        // Reject syntax injection, duplicate declarations, and subtle capture in
        // either direction by rebinding the proposed source and comparing IDs.
        if name.is_empty()
            || name.len() > 256
            || !name.chars().all(|c| c.is_alphanumeric() || c == '_')
            || !matches!(syntax::parse(&format!("let {name} = 1")).ok()?.as_slice(),[s] if matches!(&s.kind,S::Bind{name:n,..} if n==name))
        {
            return None;
        }
        let mut text = String::new();
        let mut edits = Vec::new();
        let mut start = 0;
        for span in spans {
            if edits.len() >= 1024 || span.start < start {
                return None;
            }
            text.push_str(&self.source[start..span.start]);
            text.push_str(name);
            start = span.end;
            edits.push(json!({"range":self.range(span),"newText":name}));
        }
        text.push_str(&self.source[start..]);
        if text.len() > MAX_BYTES {
            return None;
        }
        let mut doc = Document::new(self.doc.version, text, self.doc.test_source);
        if !project {
            doc.check().ok()?;
        }
        let after = Analysis::analyze(&doc, context);
        if self.symbols.len() != after.symbols.len()
            // A new spelling must not join or repeat a route segment.
            || !self.routing.same_links(&after.routing, self.symbols.len())
            || !self
                .uses
                .iter()
                .map(|u| u.id)
                .eq(after.uses.iter().map(|u| u.id))
        {
            return None;
        }
        Some((doc.text, Value::Array(edits)))
    }

    pub fn symbol(&self, s: &Symbol) -> Value {
        json!({"name":s.name,"detail":s.signature,"category":s.kind,"range":self.range(&s.span),"selectionRange":self.range(&s.selection)})
    }

    /// A struct declares a type and a constructor at one name. An outline
    /// lists the type.
    pub(super) fn constructor(&self, id: usize) -> bool {
        let s = &self.symbols[id];
        s.kind == "function"
            && self
                .types
                .get(&s.name)
                .is_some_and(|&ty| self.symbols[ty].selection == s.selection)
    }

    /// Hover over a word that has no declaration to show: a field of a
    /// `parallel` result, or a keyword a declaration is written with.
    fn described(&self, at: usize) -> Option<Value> {
        let inside = |span: &Span| span.start <= at && at <= span.end;
        if let Some((span, text)) = self.fields.iter().find(|(span, _)| inside(span)) {
            return Some(json!({"range":self.range(span),"text":text}));
        }
        let tokens: Vec<_> = self
            .tokens
            .iter()
            .copied()
            .filter(|(_, t)| !super::analysis::comment(t))
            .collect();
        let k = tokens.partition_point(|&(i, _)| i <= at).checked_sub(1)?;
        let (start, word) = tokens[k];
        let span = start..start + word.len();
        let declares = word == "struct"
            && tokens
                .get(k + 1)
                .is_some_and(|(_, t)| t.starts_with(char::is_alphabetic));
        if !inside(&span) || !(declares || super::features::contextual_keyword(&tokens, start)) {
            return None;
        }
        let (_, signature, description) = KEYWORDS.iter().find(|k| k.0 == word)?;
        Some(json!({"range":self.range(&span),"text":format!("{signature}\n\n{description}")}))
    }

    pub fn outline(&self) -> Value {
        let mut outline = vec![];
        let mut children: HashMap<usize, Vec<Value>> = HashMap::new();
        for s in self.symbols.iter().take(512) {
            if let Some(id) = s.parent {
                children.entry(id).or_default().push(self.symbol(s));
            }
        }
        for (id, s) in self
            .symbols
            .iter()
            .take(512)
            .enumerate()
            .filter(|(_, s)| s.parent.is_none() && !matches!(s.kind, "slot" | "action"))
            .filter(|&(id, _)| !self.constructor(id))
        {
            let mut symbol = self.symbol(s);
            if let Some(items) = children.remove(&id) {
                symbol["children"] = json!(items);
            }
            outline.push(symbol);
        }
        outline.sort_unstable_by_key(|s| {
            (
                s["range"]["start"]["line"].as_u64(),
                s["range"]["start"]["character"].as_u64(),
            )
        });
        json!(outline)
    }

    pub fn at(
        &self,
        method: &str,
        uri: &str,
        params: &Value,
        at: usize,
        docs: &[Value],
    ) -> Option<Value> {
        if method == "textDocument/signatureHelp" {
            return Some(self.signature(at, docs));
        }
        // Both halves of a `<k:…></k:…>` pair.
        if method == "textDocument/documentHighlight"
            && let Some((open, close)) = self.pairs.iter().find(|(open, close)| {
                [open, close]
                    .iter()
                    .any(|span| span.start <= at && at <= span.end)
            })
        {
            let half = |span: &Span| json!({"range":self.range(span),"write":false});
            return Some(json!([half(open), half(close)]));
        }
        let Some(u) = self.selected(at) else {
            if method == "textDocument/hover"
                && let Some(answer) = self.described(at)
            {
                return Some(answer);
            }
            if matches!(method, "textDocument/hover" | "kscript/docsAt")
                && let Some((span, name)) = self
                    .builtin
                    .values()
                    .find(|(s, _)| s.start <= at && at <= s.end)
                && let Some(info) = docs.iter().find(|d| d["name"] == *name)
            {
                if method == "kscript/docsAt" {
                    return Some(json!({"name":name,"range":self.range(span)}));
                }
                return Some(
                    json!({"range":self.range(span),"text":format!("{}\n\n{}",info["signature"].as_str()?,info["description"].as_str()?)}),
                );
            }
            return Some(
                if matches!(
                    method,
                    "textDocument/references" | "textDocument/documentHighlight"
                ) {
                    json!([])
                } else {
                    Value::Null
                },
            );
        };
        let s = &self.symbols[u.id];
        let location = |span: &Span| json!({"uri":uri,"range":self.range(span)});
        let group = self.routing.group(u.id);
        Some(match method {
            "textDocument/hover" => {
                json!({"text":format!("{}\n\n{}",s.signature,s.docs).trim_end(),"range":self.range(&u.span)})
            }
            "textDocument/definition" => location(&s.selection),
            "textDocument/typeDefinition" => self
                .types
                .get(s.ty.trim_end_matches('?'))
                .map_or(Value::Null, |&id| location(&self.symbols[id].selection)),
            "textDocument/references" | "textDocument/documentHighlight" => {
                let highlights = method == "textDocument/documentHighlight";
                let include = highlights || params["context"]["includeDeclaration"] != false;
                let results: Vec<_> = self
                    .uses
                    .iter()
                    .filter(|r| group.contains(&r.id) && (include || r.span != s.selection))
                    .take((MAX_BYTES / (uri.len() + 256)).min(2048))
                    .map(|r| {
                        if highlights {
                            json!({"range":self.range(&r.span),"write":r.write})
                        } else {
                            location(&r.span)
                        }
                    })
                    .collect();
                json!(results)
            }
            _ => Value::Null,
        })
    }

    pub fn requested_range(&self, params: &Value) -> Option<Span> {
        let r = &params["range"];
        let start = offset(self.source, &r["start"])?;
        let end = offset(self.source, &r["end"])?;
        (start <= end).then_some(start..end)
    }
}
