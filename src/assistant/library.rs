//! What the assistant server knows without a project: the built-in chapters,
//! the installed libraries, the language, the commands and the error codes.
use crate::{Result, catalogue::Catalogue, codes, diagnostic, doc, docs, docs_guide};
use serde_json::{Value, json};
use std::{
    cell::{OnceCell, RefCell},
    collections::BTreeMap,
};

/// Most entries that go to the library for one search. It ranks them.
const FOUND: usize = 400;
const NAMES: usize = 20;
const WORDS: usize = 16;
const SUMMARY: usize = 200;

struct Entry {
    kind: &'static str,
    name: String,
    page: String,
    /// The line of the page it starts at, counted from 1.
    from: usize,
    text: String,
    /// Both in lowercase, for the search.
    title: String,
    body: String,
}

impl Entry {
    fn new(kind: &'static str, name: &str, page: &str, from: usize, text: String) -> Self {
        Self {
            kind,
            name: name.to_owned(),
            page: page.to_owned(),
            from,
            title: name.to_lowercase(),
            body: text.to_lowercase(),
            text,
        }
    }

    /// `compose` of `kscript/mail.compose`, `upper` of `string->upper`.
    fn bare(&self) -> &str {
        let after = self.title.rsplit("->").next().unwrap_or_default();
        match self.kind {
            "function" | "type" | "constant" | "modifier" | "property" => {
                after.rsplit('.').next().unwrap_or_default()
            }
            "library" => after.rsplit('/').next().unwrap_or_default(),
            _ => after,
        }
    }

    fn described(&self, full: bool) -> Value {
        let text = match full {
            true => self.text.as_str(),
            false => {
                let end = self.text.floor_char_boundary(SUMMARY);
                &self.text[..end]
            }
        };
        json!({"kind":self.kind,"name":self.name,"page":self.page,"from":self.from,"text":text})
    }
}

pub(super) struct Library {
    catalogue: &'static Catalogue,
    index: OnceCell<Vec<Entry>>,
    described: RefCell<BTreeMap<String, Value>>,
}

fn unknown() -> Value {
    diagnostic("KS_DOCS_PAGE", "No such page")
}

impl Library {
    pub(super) fn new(catalogue: &'static Catalogue) -> Self {
        Self {
            catalogue,
            index: OnceCell::new(),
            described: RefCell::default(),
        }
    }

    /// Every page by its address below `kscript://docs/`.
    pub(super) fn pages(&self) -> Result<Vec<Value>> {
        let chapters = docs_guide::CHAPTERS
            .iter()
            .map(|c| json!({"page":format!("guide/{}", c.slug),"title":c.label,"group":c.group}));
        let names = self.catalogue.library_names()?;
        let libraries = names
            .iter()
            .map(|name| json!({"page":library_page(name),"title":name,"group":"Libraries"}));
        Ok(chapters.chain(libraries).collect())
    }

    /// Parses every library, which takes a moment, so only the first search
    /// or lookup pays for it.
    fn index(&self) -> &[Entry] {
        self.index.get_or_init(|| {
            let mut all = Vec::new();
            for chapter in docs_guide::CHAPTERS {
                sections(chapter, &mut all);
            }
            for name in self.catalogue.library_names().unwrap_or_default() {
                self.exports(&name, &mut all);
            }
            language(&mut all);
            reference(&mut all);
            all
        })
    }

    fn exports(&self, name: &str, all: &mut Vec<Entry>) {
        let page = library_page(name);
        let folder = name.replacen('/', "-", 1);
        all.push(Entry::new("library", name, &page, 1, String::new()));
        let Ok((raw, source)) = self.catalogue.package(name) else {
            return;
        };
        let manifest = serde_json::from_str(raw).unwrap_or(Value::Null);
        let parts = crate::modules::part_names(&manifest).unwrap_or_default();
        let parts = parts
            .into_iter()
            .filter_map(|part| self.catalogue.file(&format!("{folder}/{part}")).ok());
        for source in std::iter::once(source).chain(parts) {
            for entry in doc::index(source).iter().filter(|e| e.export) {
                let kind = match entry.kind {
                    "fn" => "function",
                    "const" => "constant",
                    "modifier" => "modifier",
                    _ => "type",
                };
                let mut text = words(entry);
                for member in &entry.members {
                    text += &format!(" {} {}", member.name, words(member));
                }
                let full = format!("{name}.{}", entry.name);
                all.push(Entry::new(kind, &full, &page, 1, text.trim().to_owned()));
            }
        }
    }

    pub(super) fn answer(&self, ask: &Value) -> Result<Value> {
        let text = |key: &str| ask[key].as_str().ok_or_else(crate::usage);
        match ask["op"].as_str() {
            Some("find") => Ok(self.find(&ask["words"])),
            Some("names") => Ok(self.names(text("name")?)),
            Some("read") => {
                let slug = text("page")?.strip_prefix("guide/");
                let chapter = docs_guide::CHAPTERS
                    .iter()
                    .find(|c| Some(c.slug) == slug)
                    .ok_or_else(unknown)?;
                let number = |key: &str| ask[key].as_u64().and_then(|n| usize::try_from(n).ok());
                let (from, limit) = (number("from"), number("limit"));
                part(
                    &chapter.body(),
                    from.ok_or_else(crate::usage)?,
                    limit.ok_or_else(crate::usage)?,
                )
            }
            Some("describe") => self.describe(text("library")?),
            _ => Err(crate::usage()),
        }
    }

    fn find(&self, wanted: &Value) -> Value {
        let wanted = wanted
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(WORDS)
            .map(str::to_lowercase)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>();
        let mut found = Vec::new();
        for entry in self.index() {
            let hits = wanted
                .iter()
                .map(|word| entry.body.matches(word.as_str()).take(9).count())
                .collect::<Vec<_>>();
            let matched = wanted
                .iter()
                .zip(&hits)
                .filter(|(word, hits)| **hits > 0 || entry.title.contains(word.as_str()))
                .count();
            if matched > 0 {
                found.push((matched, entry, hits));
            }
        }
        // Only what is cut depends on this order. It is stable.
        found.sort_by_key(|(matched, ..)| std::cmp::Reverse(*matched));
        found
            .into_iter()
            .take(FOUND)
            .map(|(_, entry, hits)| {
                let mut item = entry.described(false);
                item["hits"] = json!(hits);
                item
            })
            .collect()
    }

    fn names(&self, name: &str) -> Value {
        let name = name.to_lowercase();
        // `->replace` is a method. A library can have a function of that name.
        let method = name.starts_with("->");
        let name = name.strip_suffix("()").unwrap_or(&name);
        let named = |e: &&Entry| match method {
            true => e.kind == "method",
            false => !matches!(e.kind, "page" | "section"),
        };
        let all = || self.index().iter().filter(named);
        let mut found = all().filter(|e| e.title == name).collect::<Vec<_>>();
        if found.is_empty() {
            let bare = name.strip_prefix("->").unwrap_or(name);
            found = all().filter(|e| e.bare() == bare).collect();
        }
        found
            .into_iter()
            .take(NAMES)
            .map(|e| e.described(true))
            .collect()
    }

    fn describe(&self, name: &str) -> Result<Value> {
        if let Some(value) = self.described.borrow().get(name) {
            return Ok(value.clone());
        }
        if !self.catalogue.library_names()?.iter().any(|n| n == name) {
            return Err(unknown());
        }
        let value = docs::describe(self.catalogue, name)?;
        self.described
            .borrow_mut()
            .insert(name.to_owned(), value.clone());
        Ok(value)
    }
}

fn library_page(name: &str) -> String {
    format!("lib/{}", name.trim_start_matches("kscript/"))
}

/// Whole lines from line `from` on, counted from 1, and the line after them.
fn part(body: &str, from: usize, limit: usize) -> Result<Value> {
    let mut text = String::new();
    let mut lines = body.split_inclusive('\n').enumerate();
    let mut next = None;
    for (i, line) in lines.by_ref().skip(from.saturating_sub(1)) {
        if !text.is_empty() && text.len() + line.len() > limit {
            next = Some(i + 1);
            break;
        }
        text.push_str(&line[..line.floor_char_boundary(limit)]);
    }
    if text.is_empty() {
        return Err(unknown());
    }
    Ok(json!({"text":text,"next":next}))
}

fn words(entry: &doc::Entry) -> String {
    let lines = entry.lines.iter().map(|(_, line)| line.trim());
    lines.collect::<Vec<_>>().join(" ")
}

/// The chapter, and each heading with the text below it.
fn sections(chapter: &docs_guide::Chapter, all: &mut Vec<Entry>) {
    let body = chapter.body();
    let page = format!("guide/{}", chapter.slug);
    let mut current = Entry::new("page", chapter.label, &page, 1, String::new());
    let mut fenced = false;
    for (i, line) in body.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let title = line.trim_start_matches('#');
        let level = line.len() - title.len();
        if !fenced && (2..=6).contains(&level) && title.starts_with(' ') {
            current.body = current.text.to_lowercase();
            all.push(current);
            current = Entry::new("section", title.trim(), &page, i + 1, String::new());
        } else if level != 1 || fenced {
            current.text += line;
            current.text += "\n";
        }
    }
    current.body = current.text.to_lowercase();
    all.push(current);
}

fn language(all: &mut Vec<Entry>) {
    let mut add = |kind, name: &str, text: String| {
        all.push(Entry::new(kind, name, "guide/native-types", 1, text));
    };
    for &(owner, name, result) in crate::values::FIELDS {
        add(
            "property",
            &format!("{owner}.{name}"),
            format!("{owner}.{name}: {result}"),
        );
    }
    for (owner, name, count, result) in crate::domain::methods() {
        let args = vec!["_"; count].join(", ");
        let name = format!("{owner}->{name}");
        add("method", &name, format!("{name}({args}): {result}"));
    }
    let catalog = crate::catalog();
    for call in catalog["calls"].as_array().into_iter().flatten() {
        let name = call["name"].as_str().unwrap_or_default();
        add("call", name, call.to_string());
    }
}

fn reference(all: &mut Vec<Entry>) {
    let data = docs_guide::reference().unwrap_or_default();
    let rows = |key: &str| data[key].as_array().cloned().unwrap_or_default();
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    for row in rows("errors") {
        let code = text(&row, "code");
        if let Some(entry) = codes::lookup(&code) {
            let body = format!("{}\n{}\n{}", entry.title, entry.why, entry.help);
            all.push(Entry::new("error", &code, "guide/errors", 1, body));
        }
    }
    for row in rows("commands") {
        let name = format!("kscript {}", text(&row, "name"));
        let body = format!("{}\n\n{}", text(&row, "summary"), text(&row, "usage"));
        all.push(Entry::new("command", &name, "guide/status", 1, body));
    }
    for (key, kind, page) in [
        ("settings", "setting", "guide/packages"),
        ("environment", "variable", "guide/install"),
    ] {
        for row in rows(key) {
            let name = text(&row, "name");
            all.push(Entry::new(kind, &name, page, 1, text(&row, "summary")));
        }
    }
}
