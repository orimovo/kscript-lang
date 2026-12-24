//! Completion in a file that imports a bundle.
//!
//! `web.html.` completes as if the file imported the library of that member
//! itself. The text the completion reads has `web_html` in its place, a name of
//! the same length, so every offset stays. A block word such as `view` is read
//! as an alias of its library. What the completion offers is spelled back.

use super::*;
use crate::modules::open::{Spelled, member_alias};

/// The text a completion reads, and what its extra aliases stand for.
pub(super) struct Reading {
    pub text: String,
    pub names: Vec<(String, String)>,
    /// How many of the names are written in the text. The others are words.
    written: usize,
    graph: Vec<Module>,
}

/// The imports of a file that may be unfinished.
fn imports(source: &str, at: usize) -> Vec<Stmt> {
    let tree = syntax::parse(source).ok().or_else(|| {
        let (tree, _) = syntax::cursor(source.get(..at)?)?;
        Some(tree)
    });
    tree.unwrap_or_default()
}

impl Reading {
    /// `None` when the file imports no bundle.
    pub fn new(
        source: &str,
        at: usize,
        project: &impl Fn(&[Stmt], Spelled<'_>) -> Option<Vec<Module>>,
    ) -> Option<Self> {
        let tree = imports(source, at);
        let library =
            |s: &&Stmt| matches!(&s.kind, S::Import { path, .. } if !path.starts_with('.'));
        let libraries: Vec<Stmt> = tree.iter().filter(library).cloned().collect();
        if libraries.is_empty() {
            return None;
        }
        // The other statements may not check yet, and none is needed here.
        let import = |s: &&Stmt| matches!(s.kind, S::Import { .. });
        let every: Vec<Stmt> = tree.iter().filter(import).cloned().collect();
        let graph = project(&every, &[]).or_else(|| project(&libraries, &[]))?;
        let aliases = &graph[0].imports;
        let heads: Vec<&str> = (aliases.iter())
            .filter(|(alias, id)| {
                !syntax::is_hidden_alias(alias)
                    && !member_alias(alias)
                    && !graph[**id].members.is_empty()
            })
            .map(|(alias, _)| alias.as_str())
            .collect();
        if heads.is_empty() {
            return None;
        }
        let mut text = source.as_bytes().to_vec();
        let mut names: Vec<(String, String)> = vec![];
        for chain in &syntax::Names::read(source, &heads).found {
            let mut alias = chain[0].0.to_owned();
            let mut end = chain[0].1 + alias.len();
            for &(name, start) in &chain[1..] {
                alias = format!("{alias}.{name}");
                // The name at the caret is still being written.
                let caret = (start..=start + name.len()).contains(&at);
                if start != end + 1 || caret || !aliases.contains_key(&alias) {
                    break;
                }
                text[end] = b'_';
                end = start + name.len();
                names.push((alias.replace('.', "_"), alias.clone()));
            }
        }
        // Another name of that spelling keeps the file as it is.
        if names.iter().any(|(name, _)| source.contains(name.as_str())) {
            text = source.as_bytes().to_vec();
            names.clear();
        }
        let written = names.len();
        let own = |word: &str| {
            let declared = |s: &Stmt| match &s.kind {
                S::Fn(f) => f.name == word,
                S::Type(t) => t.name == word,
                S::Import { names, .. } => names.iter().any(|(name, ..)| name == word),
                _ => false,
            };
            aliases.contains_key(word) || tree.iter().any(declared)
        };
        for (alias, word) in aliases
            .keys()
            .filter_map(|a| Some((a, a.split_once('.')?.1)))
        {
            if !own(word) && modules::word(aliases, word).is_some_and(|(found, _)| found == alias) {
                names.push((word.to_owned(), alias.clone()));
            }
        }
        Some(Self {
            text: String::from_utf8(text).ok()?,
            names,
            written,
            graph,
        })
    }

    /// Spells an offered name as the file writes it.
    fn spell(&self, item: &str) -> Option<String> {
        for (at, (name, alias)) in self.names.iter().enumerate() {
            let Some(rest) = item.strip_prefix(name.as_str()) else {
                continue;
            };
            if rest.starts_with('.') {
                // A word is no value, so its library is offered as a member.
                return (at < self.written || rest.len() > 1).then(|| format!("{alias}{rest}"));
            }
        }
        Some(item.to_owned())
    }

    /// The members of the bundle written before the caret, or the block words
    /// where a statement starts.
    fn members(
        &self,
        source: &str,
        start: usize,
        needle: &str,
    ) -> Vec<(String, &Member, Option<&str>)> {
        let Some((_, tokens)) = syntax::cursor(&source[..start]) else {
            return vec![];
        };
        let aliases = &self.graph[0].imports;
        let version = |id: usize| self.graph[id].version();
        if let [head @ .., "."] = tokens.as_slice() {
            let mut from = head.len().saturating_sub(1);
            while from >= 2 && head[from - 1] == "." {
                from -= 2;
            }
            let alias = head[from..].concat();
            if from > 0 && matches!(head[from - 1], "->" | "?.") {
                return vec![];
            }
            let Some(&owner) = aliases.get(&alias) else {
                return vec![];
            };
            let members = self.graph[owner].members.iter();
            return members
                .filter(|m| m.name.starts_with(needle))
                .map(|m| (m.name.clone(), m, m.module.and_then(version)))
                .collect();
        }
        let line = source[..start].trim_end_matches([' ', '\t']);
        let first = tokens.is_empty()
            || line.ends_with('\n')
            || matches!(tokens.last(), Some(&(";" | "}")));
        if needle.is_empty() || !first || call_args(&tokens).is_some() {
            return vec![];
        }
        let block = |id: usize| functions(&self.graph[id].stmts, true).any(|f| f.name == "block");
        let words = self.names[self.written..].iter();
        words
            .filter(|(word, _)| word.starts_with(needle))
            .filter_map(|(word, alias)| {
                let (bundle, name) = alias.rsplit_once('.')?;
                let id = *aliases.get(alias)?;
                let member = self.graph[*aliases.get(bundle)?].member(name)?;
                block(id).then(|| (word.clone(), member, version(id)))
            })
            .collect()
    }

    /// Puts the answer in the words of the file, with the members it may name.
    pub fn answer(&self, mut answer: Value, source: &str, at: usize) -> Value {
        let mut items: Vec<String> = vec![];
        for item in answer["items"].as_array().into_iter().flatten() {
            let item = item.as_str().and_then(|item| self.spell(item));
            items.extend(item.filter(|item| !items.contains(item)));
        }
        let start = answer["start"].as_u64().unwrap_or_default() as usize;
        let mut members = vec![];
        for (name, member, version) in self.members(source, start, &source[start..at]) {
            let bundle = self
                .graph
                .iter()
                .find(|m| m.members.iter().any(|m| std::ptr::eq(m, member)));
            let docs = bundle.and_then(|bundle| {
                let line = bundle.stmts.iter().find(
                    |s| matches!(&s.kind, S::Reexport { member: m, .. } if *m == member.name),
                )?;
                Some(crate::lsp::doc_comment(&bundle.source, line.start))
            });
            members.push(json!({"name": name, "package": member.id, "version": version, "documentation": docs}));
            if !items.contains(&name) {
                items.push(name);
            }
        }
        answer["items"] = json!(items);
        if !members.is_empty() {
            answer["members"] = json!(members);
        }
        answer
    }
}
