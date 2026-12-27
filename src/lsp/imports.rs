//! Names that a file does not import yet: the exports of the other scripts of
//! its project, inside the folders that were granted, and of the libraries its
//! kscript.json already chose. Taking one writes the import line. No library
//! is added, and no lock is written.
use super::{Document, Server, analysis::Analysis};
use crate::json::json;
use crate::syntax::{self, S};
use serde_json::Value;
use std::{collections::HashMap, path::PathBuf, rc::Rc};

/// More names than this are not offered at once.
const MAX_OFFERS: usize = 64;

#[derive(Clone)]
pub(super) struct Export {
    pub name: String,
    pub kind: &'static str,
    pub signature: String,
    pub docs: String,
}

/// The exports of a project's libraries, each with the library, and the
/// manifest and locks they were read with.
type Read = ([String; 3], Rc<Vec<(String, Export)>>);

#[derive(Default)]
pub(super) struct Libraries(pub(super) HashMap<PathBuf, Read>);

/// A name and what an import of it is written from.
pub(super) struct Offer {
    pub export: Export,
    pub spec: String,
}

fn exports(source: &str) -> Vec<Export> {
    let document = Document::new(0, source.to_owned(), false);
    let analysis = Analysis::new(&document);
    let mut found: Vec<Export> = vec![];
    for symbol in analysis.symbols.iter().filter(|s| {
        s.exported
            && s.parent.is_none()
            && matches!(
                s.kind,
                "function" | "type" | "interface" | "enum" | "constant"
            )
    }) {
        // A struct declares a type and a constructor at one name.
        if !found.iter().any(|e| e.name == symbol.name) {
            found.push(Export {
                name: symbol.name.clone(),
                kind: symbol.kind,
                signature: symbol.signature.clone(),
                docs: symbol.docs.clone(),
            });
        }
    }
    found
}

/// Whether a script holds declarations only, so that another can import it.
fn importable(source: &str) -> bool {
    syntax::parse(source).is_ok_and(|tree| {
        tree.iter().all(|stmt| {
            matches!(
                stmt.kind,
                S::Import { .. }
                    | S::Reexport { .. }
                    | S::Fn(_)
                    | S::Type(_)
                    | S::AddOn(_)
                    | S::Constant { .. }
            )
        })
    })
}

impl Server {
    /// The names that `wanted` takes and that the file does not have, with
    /// where each comes from.
    pub(super) fn offers(
        &self,
        uri: &str,
        a: &Analysis<'_>,
        wanted: impl Fn(&str) -> bool,
    ) -> Vec<Offer> {
        if !self.workspace.selected() {
            return vec![];
        }
        let known = |name: &str| {
            a.symbols.iter().any(|s| s.name == name)
                || a.listed.contains_key(name)
                || a.imports.iter().any(|(_, _, alias)| alias == name)
        };
        let mut offers = vec![];
        let mut take = |export: &Export, spec: &str| {
            if offers.len() < MAX_OFFERS && wanted(&export.name) && !known(&export.name) {
                offers.push(Offer {
                    export: export.clone(),
                    spec: spec.to_owned(),
                });
            }
        };
        for (target, text) in self.workspace.scripts(uri) {
            let Some(spec) = super::features::relative(uri, &target) else {
                continue;
            };
            // What was typed and not saved wins over the file.
            let text = self.documents.get(&target).map_or(&text, |d| &d.text);
            if importable(text) {
                for export in exports(text) {
                    take(&export, &spec);
                }
            }
        }
        for (spec, export) in self.libraries(uri).iter() {
            take(export, spec);
        }
        offers
    }

    fn libraries(&self, uri: &str) -> Rc<Vec<(String, Export)>> {
        let Some((project, state)) = self.workspace.state(uri) else {
            return Rc::default();
        };
        if let Some((read, names)) = self.offered.borrow().0.get(&project)
            && *read == state
        {
            return names.clone();
        }
        let mut names = vec![];
        for library in self.workspace.chosen(uri).into_iter().take(32) {
            for source in self.workspace.library(uri, &library).unwrap_or_default() {
                names.extend(exports(&source).into_iter().map(|e| (library.clone(), e)));
            }
        }
        let names = Rc::new(names);
        let mut offered = self.offered.borrow_mut();
        if offered.0.len() >= 8 {
            offered.0.clear();
        }
        offered.0.insert(project, (state, names.clone()));
        names
    }
}

impl Server {
    /// Adds to a completion the names that an import would bring.
    pub(super) fn offer_imports(&self, uri: &str, a: &Analysis<'_>, at: usize, data: &mut Value) {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let start = a.source[..at].trim_end_matches(word).len();
        let prefix = &a.source[start..at];
        if prefix.is_empty() || !a.takes_a_name(start) {
            return;
        }
        let called = a.source[at..]
            .trim_start_matches(word)
            .trim_start()
            .starts_with('(');
        let offers = self.offers(uri, a, |name| name.starts_with(prefix));
        let Some(items) = data["items"].as_array_mut() else {
            return;
        };
        for offer in &offers {
            let suffix = match offer.export.kind {
                "function" if !called => "()",
                _ => "",
            };
            items.push(a.import_item(offer, suffix, start..at));
        }
    }

    /// A quick fix for each unknown name under the selection that another file
    /// or a chosen library exports.
    pub(super) fn import_fixes(
        &self,
        uri: &str,
        a: &Analysis<'_>,
        selection: &std::ops::Range<usize>,
    ) -> Vec<Value> {
        let mut fixes = vec![];
        for issue in &a.doc.issues {
            let code = issue["code"].as_str().unwrap_or_default();
            let at = |key: &str| issue[key].as_u64().map_or(usize::MAX, |n| n as usize);
            let (start, end) = (at("start"), at("end"));
            if !matches!(code, "KS_NAME" | "KS_CALL" | "KS_TYPE")
                || start > selection.end
                || selection.start > end
            {
                continue;
            }
            let Some(text) = a.source.get(start..end) else {
                continue;
            };
            // The name that the mistake is about: the last of those in it that
            // some file exports.
            let words: Vec<&str> = text
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .filter(|w| !w.is_empty())
                .take(8)
                .collect();
            for offer in self.offers(uri, a, |name| words.contains(&name)) {
                let (span, edit) = a.import_edit(&offer.spec, &offer.export.name);
                let name = format!("Import {} from {}", offer.export.name, offer.spec);
                fixes.push(
                    json!({"name":name,"kind":"quickfix","range":a.range(&span),"newText":edit}),
                );
            }
        }
        fixes.truncate(16);
        fixes
    }
}

impl Analysis<'_> {
    /// Whether a name of this file or of an import can be written at `at`:
    /// where a value or a type starts, and in no text, comment or block.
    fn takes_a_name(&self, at: usize) -> bool {
        let inside = |&(i, t): &(usize, &str)| {
            (t.starts_with("```") || t.starts_with(['\'', '"', '/'])) && i < at && at < i + t.len()
        };
        if self.tokens.iter().any(inside) {
            return false;
        }
        let line = self.source[..at].rsplit('\n').next().unwrap_or_default();
        if line.trim_start().starts_with("import ") {
            return false;
        }
        let Some((_, tokens)) = syntax::cursor(&self.source[..at]) else {
            return false;
        };
        let starts = matches!(
            tokens.last().copied(),
            None | Some(
                "echo"
                    | "return"
                    | "throw"
                    | "="
                    | "=>"
                    | "if"
                    | "while"
                    | "in"
                    | "not"
                    | "and"
                    | "or"
                    | "+"
                    | "-"
                    | "*"
                    | "/"
                    | "=="
                    | "!="
                    | "<"
                    | ">"
                    | "??"
                    | "?"
                    | ":"
                    | "|"
                    | "("
                    | "["
                    | "{"
                    | ","
                    | ";"
                    | "}"
            )
        );
        // A line of its own also starts a statement.
        starts || line.trim().is_empty()
    }

    /// The edit that lists `name` from `spec`: in the import that the file
    /// already has of it, else on a line of its own.
    pub(super) fn import_edit(&self, spec: &str, name: &str) -> (std::ops::Range<usize>, String) {
        let tokens: Vec<_> = self
            .tokens
            .iter()
            .copied()
            .filter(|(_, t)| !super::analysis::comment(t))
            .collect();
        let existing = self.imports.iter().find(|(_, path, _)| path == spec);
        if let Some((span, _, _)) = existing
            && let Some(path) = tokens.iter().position(|&(i, _)| i + 1 == span.start)
        {
            let mut last = path;
            if tokens.get(last + 1).is_some_and(|(_, t)| *t == "as") {
                last += 2;
            }
            if tokens.get(last + 1).is_some_and(|(_, t)| *t == "{")
                && let Some(close) = tokens[last + 1..].iter().position(|(_, t)| *t == "}")
            {
                let (before, word) = tokens[last + close];
                let at = before + word.len();
                let text = match word {
                    "{" => format!(" {name} "),
                    "," => format!(" {name}"),
                    _ => format!(", {name}"),
                };
                return (at..at, text);
            }
            if let Some(&(i, t)) = tokens.get(last) {
                return (i + t.len()..i + t.len(), format!(" {{ {name} }}"));
            }
        }
        let line = format!("import \"{spec}\" {{ {name} }}\n");
        // After the last import, else above the first declaration and its
        // documentation.
        if let Some((span, _, _)) = self.imports.iter().max_by_key(|(span, _, _)| span.start) {
            let mut at = self.source[span.end..]
                .find('\n')
                .map_or(self.source.len(), |i| span.end + i + 1);
            // An import with a list can go over several lines.
            let rest = &self.source[span.end..at];
            if rest.contains('{') && !rest.contains('}') {
                at = self.source[at..]
                    .find('}')
                    .and_then(|close| {
                        let from = at + close;
                        self.source[from..].find('\n').map(|i| from + i + 1)
                    })
                    .unwrap_or(self.source.len());
            }
            let lead = if self.source[..at].ends_with('\n') {
                ""
            } else {
                "\n"
            };
            return (at..at, format!("{lead}{line}"));
        }
        let at = self
            .tokens
            .iter()
            .find(|(_, t)| !super::analysis::comment(t) || t.starts_with("///"))
            .map_or(self.source.len(), |&(i, _)| i);
        (at..at, format!("{line}\n"))
    }

    /// A completion that writes the import of its name as well.
    pub(super) fn import_item(
        &self,
        offer: &Offer,
        suffix: &str,
        at: std::ops::Range<usize>,
    ) -> Value {
        let Export {
            name,
            kind,
            signature,
            docs,
        } = &offer.export;
        let label = format!("{name}{suffix}");
        let (span, text) = self.import_edit(&offer.spec, name);
        debug_assert!(span.end <= at.start || span.start >= at.end);
        let docs = format!("Imports from {}.\n\n{docs}", offer.spec);
        json!({
            "label":label,"category":kind,"detail":signature,"documentation":docs.trim_end(),
            // Below the names that need nothing written.
            "deprecated":false,"sortText":format!("~{label}"),
            "additionalTextEdits":[{"range":self.range(&span),"newText":text}]
        })
    }
}
