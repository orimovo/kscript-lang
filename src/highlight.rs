//! A small TextMate tokenizer for `kscript docs`. It reads the editor's
//! grammar as data and splits code into scoped runs. Only the regex subset
//! the grammar uses is supported: classes, groups, alternation, greedy and
//! lazy repeats, `\b`, `$`, `^` and lookahead. Nothing here runs code, and a
//! step budget bounds every match, so hostile input cannot hang a build.

use crate::json::json;
use serde_json::Value;
use std::collections::BTreeMap;

const STEP_BUDGET: usize = 200_000;
const MAX_REGEX: usize = 2_048;
const MAX_TEXT: usize = 256 * 1024;
const MAX_LINE: usize = 2_000;
const MAX_DEPTH: usize = 32;
const MAX_INCLUDES: usize = 4_096;

enum Node {
    Char(char),
    Any,
    Class(Vec<Item>, bool),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Group(Box<Node>, Option<usize>),
    Look(Box<Node>, bool),
    Repeat(Box<Node>, usize, usize, bool),
    WordEdge(bool),
    Start,
    End,
    /// `\G`: where the search started.
    Anchor,
}

#[derive(Clone)]
enum Item {
    Range(char, char),
    Word(bool),
    Digit(bool),
    Space(bool),
    Alpha,
}

pub(crate) struct Regex {
    node: Node,
    groups: usize,
}

type Caps = Vec<Option<(usize, usize)>>;

struct Parser<'a> {
    chars: &'a [char],
    at: usize,
    groups: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn alt(&mut self) -> Option<Node> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let mut branches = vec![self.seq()?];
        while self.peek() == Some('|') {
            self.at += 1;
            branches.push(self.seq()?);
        }
        self.depth -= 1;
        Some(if branches.len() == 1 {
            branches.pop()?
        } else {
            Node::Alt(branches)
        })
    }

    fn seq(&mut self) -> Option<Node> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            items.push(self.quantify(atom)?);
        }
        Some(Node::Seq(items))
    }

    fn number(&mut self) -> Option<usize> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        let text: String = self.chars[start..self.at].iter().collect();
        text.parse().ok().filter(|n| *n <= 1000)
    }

    fn quantify(&mut self, atom: Node) -> Option<Node> {
        let (min, max) = match self.peek() {
            Some('*') => (0, usize::MAX),
            Some('+') => (1, usize::MAX),
            Some('?') => (0, 1),
            Some('{') => {
                self.at += 1;
                let min = self.number()?;
                let max = if self.peek() == Some(',') {
                    self.at += 1;
                    if self.peek() == Some('}') {
                        usize::MAX
                    } else {
                        self.number()?
                    }
                } else {
                    min
                };
                if self.peek() != Some('}') {
                    return None;
                }
                (min, max)
            }
            _ => return Some(atom),
        };
        self.at += 1;
        let greedy = if self.peek() == Some('?') {
            self.at += 1;
            false
        } else {
            true
        };
        Some(Node::Repeat(Box::new(atom), min, max, greedy))
    }

    fn atom(&mut self) -> Option<Node> {
        let c = self.peek()?;
        self.at += 1;
        Some(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                let mut capture = true;
                let mut look = None;
                if self.peek() == Some('?') {
                    self.at += 1;
                    match self.peek()? {
                        ':' => capture = false,
                        '=' => look = Some(true),
                        '!' => look = Some(false),
                        _ => return None,
                    }
                    self.at += 1;
                }
                let index = if capture && look.is_none() {
                    self.groups += 1;
                    Some(self.groups)
                } else {
                    None
                };
                let inner = self.alt()?;
                if self.peek() != Some(')') {
                    return None;
                }
                self.at += 1;
                match look {
                    Some(positive) => Node::Look(Box::new(inner), positive),
                    None => Node::Group(Box::new(inner), index),
                }
            }
            '[' => self.class()?,
            '\\' => self.escape()?,
            '*' | '+' | '?' | '{' | ')' => return None,
            c => Node::Char(c),
        })
    }

    fn escape(&mut self) -> Option<Node> {
        let c = self.peek()?;
        self.at += 1;
        Some(match c {
            'G' => Node::Anchor,
            'b' => Node::WordEdge(true),
            'B' => Node::WordEdge(false),
            'w' => Node::Class(vec![Item::Word(true)], false),
            'W' => Node::Class(vec![Item::Word(false)], false),
            'd' => Node::Class(vec![Item::Digit(true)], false),
            'D' => Node::Class(vec![Item::Digit(false)], false),
            's' => Node::Class(vec![Item::Space(true)], false),
            'S' => Node::Class(vec![Item::Space(false)], false),
            'n' => Node::Char('\n'),
            't' => Node::Char('\t'),
            c if c.is_ascii_alphanumeric() => return None,
            c => Node::Char(c),
        })
    }

    fn class(&mut self) -> Option<Node> {
        let negate = self.peek() == Some('^');
        if negate {
            self.at += 1;
        }
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let c = self.peek()?;
            self.at += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let low = match c {
                '[' if self.peek() == Some(':') => {
                    let rest: String = self.chars[self.at..].iter().take(8).collect();
                    if rest.starts_with(":alpha:]") {
                        self.at += ":alpha:]".len();
                        items.push(Item::Alpha);
                        continue;
                    }
                    return None;
                }
                '\\' => {
                    let e = self.peek()?;
                    self.at += 1;
                    match e {
                        'w' => {
                            items.push(Item::Word(true));
                            continue;
                        }
                        'd' => {
                            items.push(Item::Digit(true));
                            continue;
                        }
                        's' => {
                            items.push(Item::Space(true));
                            continue;
                        }
                        'n' => '\n',
                        't' => '\t',
                        e if e.is_ascii_alphanumeric() => return None,
                        e => e,
                    }
                }
                c => c,
            };
            // A range, unless the dash ends the class.
            if self.peek() == Some('-') && self.chars.get(self.at + 1).is_some_and(|n| *n != ']') {
                self.at += 1;
                let mut high = self.peek()?;
                self.at += 1;
                if high == '\\' {
                    high = self.peek()?;
                    self.at += 1;
                }
                if high < low {
                    return None;
                }
                items.push(Item::Range(low, high));
            } else {
                items.push(Item::Range(low, low));
            }
        }
        Some(Node::Class(items, negate))
    }
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn item_matches(item: &Item, c: char) -> bool {
    match item {
        Item::Range(low, high) => (*low..=*high).contains(&c),
        Item::Word(yes) => word(c) == *yes,
        Item::Digit(yes) => c.is_ascii_digit() == *yes,
        Item::Space(yes) => c.is_whitespace() == *yes,
        Item::Alpha => c.is_alphabetic(),
    }
}

struct Run<'a> {
    text: &'a [char],
    steps: usize,
    from: usize,
}

/// What must match after the current node.
enum Cont<'a> {
    Done,
    Seq(&'a [Node], &'a Cont<'a>),
    Close(usize, usize, &'a Cont<'a>),
    Rep(&'a Node, usize, usize, bool, usize, usize, &'a Cont<'a>),
}

impl Regex {
    pub(crate) fn new(pattern: &str) -> Option<Regex> {
        let chars = pattern.chars().collect::<Vec<_>>();
        if chars.len() > MAX_REGEX {
            return None;
        }
        let mut parser = Parser {
            chars: &chars,
            at: 0,
            groups: 0,
            depth: 0,
        };
        let node = parser.alt()?;
        (parser.at == chars.len()).then_some(Regex {
            node,
            groups: parser.groups,
        })
    }

    /// The leftmost match at or after `from`, with capture ranges.
    pub(crate) fn find(&self, text: &[char], from: usize) -> Option<Caps> {
        let mut run = Run {
            text,
            steps: 0,
            from,
        };
        for start in from..=text.len() {
            let mut caps: Caps = vec![None; self.groups + 1];
            let end = run.node(&self.node, start, &mut caps, &Cont::Done);
            if run.steps > STEP_BUDGET {
                return None;
            }
            if let Some(end) = end {
                caps[0] = Some((start, end));
                return Some(caps);
            }
        }
        None
    }
}

impl<'a> Run<'a> {
    fn node(&mut self, node: &Node, i: usize, caps: &mut Caps, k: &Cont<'_>) -> Option<usize> {
        self.steps += 1;
        if self.steps > STEP_BUDGET {
            return None;
        }
        let one = |ok: bool| ok.then_some(i + 1);
        match node {
            Node::Char(c) => one(self.text.get(i) == Some(c)).and_then(|n| self.cont(k, n, caps)),
            Node::Any => one(self.text.get(i).is_some_and(|c| *c != '\n'))
                .and_then(|n| self.cont(k, n, caps)),
            Node::Class(items, negate) => one(self
                .text
                .get(i)
                .is_some_and(|c| items.iter().any(|item| item_matches(item, *c)) != *negate))
            .and_then(|n| self.cont(k, n, caps)),
            Node::Seq(items) => self.seq(items, i, caps, k),
            Node::Alt(branches) => {
                for branch in branches {
                    if let Some(end) = self.node(branch, i, caps, k) {
                        return Some(end);
                    }
                }
                None
            }
            Node::Group(inner, None) => self.node(inner, i, caps, k),
            Node::Group(inner, Some(n)) => self.node(inner, i, caps, &Cont::Close(*n, i, k)),
            Node::Look(inner, positive) => {
                let mut scratch = caps.clone();
                let found = self.node(inner, i, &mut scratch, &Cont::Done).is_some();
                if found == *positive {
                    self.cont(k, i, caps)
                } else {
                    None
                }
            }
            Node::Repeat(inner, min, max, greedy) => {
                self.repeat(inner, *min, *max, *greedy, 0, i, usize::MAX, caps, k)
            }
            Node::WordEdge(wanted) => {
                let before = i > 0 && word(self.text[i - 1]);
                let after = self.text.get(i).is_some_and(|c| word(*c));
                if (before != after) == *wanted {
                    self.cont(k, i, caps)
                } else {
                    None
                }
            }
            Node::Anchor => {
                if i == self.from {
                    self.cont(k, i, caps)
                } else {
                    None
                }
            }
            Node::Start => {
                if i == 0 || self.text[i - 1] == '\n' {
                    self.cont(k, i, caps)
                } else {
                    None
                }
            }
            Node::End => {
                if i == self.text.len() || self.text[i] == '\n' {
                    self.cont(k, i, caps)
                } else {
                    None
                }
            }
        }
    }

    fn seq(&mut self, items: &[Node], i: usize, caps: &mut Caps, k: &Cont<'_>) -> Option<usize> {
        match items.split_first() {
            None => self.cont(k, i, caps),
            Some((first, rest)) => self.node(first, i, caps, &Cont::Seq(rest, k)),
        }
    }

    fn cont(&mut self, k: &Cont<'_>, i: usize, caps: &mut Caps) -> Option<usize> {
        match k {
            Cont::Done => Some(i),
            Cont::Seq(rest, next) => self.seq(rest, i, caps, next),
            Cont::Close(n, start, next) => {
                let old = caps[*n];
                caps[*n] = Some((*start, i));
                let end = self.cont(next, i, caps);
                if end.is_none() {
                    caps[*n] = old;
                }
                end
            }
            Cont::Rep(inner, min, max, greedy, count, last, next) => {
                self.repeat(inner, *min, *max, *greedy, *count, i, *last, caps, next)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn repeat(
        &mut self,
        inner: &Node,
        min: usize,
        max: usize,
        greedy: bool,
        count: usize,
        i: usize,
        last: usize,
        caps: &mut Caps,
        k: &Cont<'_>,
    ) -> Option<usize> {
        // An empty iteration cannot repeat again.
        let more = count < max && !(count > 0 && i == last);
        let stop = |run: &mut Self, caps: &mut Caps| {
            (count >= min).then(|| run.cont(k, i, caps)).flatten()
        };
        let again = |run: &mut Self, caps: &mut Caps| {
            more.then(|| {
                run.node(
                    inner,
                    i,
                    caps,
                    &Cont::Rep(inner, min, max, greedy, count + 1, i, k),
                )
            })
            .flatten()
        };
        if greedy {
            again(self, caps).or_else(|| stop(self, caps))
        } else {
            stop(self, caps).or_else(|| again(self, caps))
        }
    }
}

/// A rule of the grammar, compiled once.
struct Rule {
    scope: String,
    matcher: Option<Regex>,
    begin: Option<Regex>,
    end: Option<Regex>,
    captures: BTreeMap<usize, String>,
    begin_captures: BTreeMap<usize, String>,
    end_captures: BTreeMap<usize, String>,
    patterns: Vec<Include>,
}

enum Include {
    Rule(usize),
    Named(String),
    Own,
}

pub(crate) struct Grammar {
    rules: Vec<Rule>,
    root: Vec<Include>,
    names: BTreeMap<String, usize>,
}

fn captures_of(value: &Value) -> BTreeMap<usize, String> {
    value
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.parse().ok()?, v["name"].as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

impl Grammar {
    pub(crate) fn new(grammar: &Value) -> Option<Grammar> {
        let mut built = Grammar {
            rules: Vec::new(),
            root: Vec::new(),
            names: BTreeMap::new(),
        };
        if let Some(repository) = grammar["repository"].as_object() {
            for (name, rule) in repository {
                let id = built.add(rule, 0)?;
                built.names.insert(name.clone(), id);
            }
        }
        built.root = built.includes(&grammar["patterns"], 0)?;
        Some(built)
    }

    fn includes(&mut self, patterns: &Value, depth: usize) -> Option<Vec<Include>> {
        let mut found = Vec::new();
        for pattern in patterns.as_array().map_or(&[][..], Vec::as_slice) {
            if let Some(target) = pattern["include"].as_str() {
                match target {
                    "$self" | "$base" => found.push(Include::Own),
                    // Another language's grammar is not loaded here, so its
                    // text stays plain.
                    name => {
                        found.extend(name.strip_prefix('#').map(|n| Include::Named(n.to_owned())))
                    }
                }
            } else {
                found.push(Include::Rule(self.add(pattern, depth)?));
            }
        }
        Some(found)
    }

    fn add(&mut self, rule: &Value, depth: usize) -> Option<usize> {
        if depth > MAX_DEPTH || self.rules.len() > 512 {
            return None;
        }
        let regex = |key: &str| -> Option<Option<Regex>> {
            match rule[key].as_str() {
                None => Some(None),
                Some(pattern) => Regex::new(pattern).map(Some),
            }
        };
        let id = self.rules.len();
        self.rules.push(Rule {
            scope: rule["name"].as_str().unwrap_or("").to_owned(),
            matcher: regex("match")?,
            begin: regex("begin")?,
            end: regex("end")?,
            captures: captures_of(&rule["captures"]),
            begin_captures: captures_of(&rule["beginCaptures"]),
            end_captures: captures_of(&rule["endCaptures"]),
            patterns: Vec::new(),
        });
        let patterns = self.includes(&rule["patterns"], depth + 1)?;
        self.rules[id].patterns = patterns;
        Some(id)
    }

    fn resolve<'a>(
        &'a self,
        list: &'a [Include],
        out: &mut Vec<usize>,
        depth: usize,
        budget: &mut usize,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        for include in list {
            // Depth alone lets rules that include each other twice run for ever.
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            match include {
                Include::Rule(id) => out.push(*id),
                Include::Named(name) => {
                    if let Some(id) = self.names.get(name) {
                        // A named rule is a pattern when it matches, and a
                        // group of patterns otherwise.
                        let rule = &self.rules[*id];
                        if rule.matcher.is_some() || rule.begin.is_some() {
                            out.push(*id);
                        } else {
                            self.resolve(&rule.patterns, out, depth + 1, budget);
                        }
                    }
                }
                Include::Own => self.resolve(&self.root, out, depth + 1, budget),
            }
        }
    }

    /// Split `text` into `(scope, run)` pairs that spell it exactly.
    pub(crate) fn tokenize(&self, text: &str) -> Option<Vec<(String, String)>> {
        if text.len() > MAX_TEXT {
            return None;
        }
        let mut out: Vec<(String, String)> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        let push = |out: &mut Vec<(String, String)>, scope: &str, text: &[char]| {
            if text.is_empty() {
                return;
            }
            let chunk: String = text.iter().collect();
            match out.last_mut() {
                Some((last, run)) if last == scope => run.push_str(&chunk),
                _ => out.push((scope.to_owned(), chunk)),
            }
        };
        let content = |stack: &[usize], rules: &[Rule]| -> String {
            stack
                .last()
                .map(|id| rules[*id].scope.clone())
                .filter(|s| !s.starts_with("meta."))
                .unwrap_or_default()
        };
        for (n, line) in text.split('\n').enumerate() {
            let chars = line.chars().collect::<Vec<_>>();
            if chars.len() > MAX_LINE {
                return None;
            }
            if n > 0 {
                let scope = content(&stack, &self.rules);
                push(&mut out, &scope, &['\n']);
            }
            let (mut at, mut stalled, mut rounds) = (0, 0, 0);
            while at <= chars.len() {
                rounds += 1;
                if rounds > 8 * chars.len() + 16 {
                    return None;
                }
                let mut candidates = Vec::new();
                self.resolve(
                    stack
                        .last()
                        .map_or(&self.root, |id| &self.rules[*id].patterns),
                    &mut candidates,
                    0,
                    &mut { MAX_INCLUDES },
                );
                // (start, captures, rule, closes)
                let mut best: Option<(usize, Caps, usize, bool)> = None;
                if let Some(id) = stack.last()
                    && let Some(end) = &self.rules[*id].end
                    && let Some(caps) = end.find(&chars, at)
                {
                    best = Some((caps[0]?.0, caps, *id, true));
                }
                for id in candidates {
                    let rule = &self.rules[id];
                    let Some(regex) = rule.matcher.as_ref().or(rule.begin.as_ref()) else {
                        continue;
                    };
                    if let Some(caps) = regex.find(&chars, at) {
                        let start = caps[0]?.0;
                        if best.as_ref().is_none_or(|(s, ..)| start < *s) {
                            best = Some((start, caps, id, false));
                        }
                    }
                }
                let scope = content(&stack, &self.rules);
                let Some((start, caps, id, closes)) = best else {
                    push(&mut out, &scope, &chars[at.min(chars.len())..]);
                    break;
                };
                let (_, end) = caps[0]?;
                push(&mut out, &scope, &chars[at..start]);
                let rule = &self.rules[id];
                let table = if closes {
                    &rule.end_captures
                } else if rule.begin.is_some() {
                    &rule.begin_captures
                } else {
                    &rule.captures
                };
                // Capture groups colour their range. The rest uses the rule's scope.
                let mut groups: Vec<(usize, usize, &str)> = table
                    .iter()
                    .filter_map(|(n, name)| {
                        caps.get(*n)
                            .copied()
                            .flatten()
                            .map(|(a, b)| (a, b, name.as_str()))
                    })
                    .collect();
                groups.sort();
                let mut cursor = start;
                for (a, b, name) in groups {
                    if a < cursor || b > end {
                        continue;
                    }
                    push(&mut out, &rule.scope, &chars[cursor..a]);
                    push(&mut out, name, &chars[a..b]);
                    cursor = b;
                }
                push(&mut out, &rule.scope, &chars[cursor..end]);
                if closes {
                    stack.pop();
                } else if rule.begin.is_some() {
                    if stack.len() >= MAX_DEPTH {
                        return None;
                    }
                    stack.push(id);
                }
                if end > at {
                    at = end;
                    stalled = 0;
                } else {
                    // No progress: after a few empty matches, step over one character.
                    stalled += 1;
                    at = end;
                    if stalled > 4 {
                        if at < chars.len() {
                            let scope = content(&stack, &self.rules);
                            push(&mut out, &scope, &chars[at..=at]);
                        }
                        at += 1;
                        stalled = 0;
                    }
                }
            }
        }
        Some(out)
    }
}

/// Tokens as JSON pairs, for the renderer.
pub(crate) fn pairs(tokens: Vec<(String, String)>) -> Value {
    Value::Array(
        tokens
            .into_iter()
            .map(|(scope, text)| json!([scope, text]))
            .collect(),
    )
}

/// The bodies of the fenced `kscript` blocks in Markdown. A fence closes on a
/// line of at least as many backticks, as the renderer reads it.
pub(crate) fn kscript_blocks(markdown: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut lines = markdown.lines();
    while let Some(line) = lines.next() {
        let ticks = line.bytes().take_while(|b| *b == b'`').count();
        let language = line.get(ticks..).map(str::trim).unwrap_or("");
        if ticks < 3 || language.split(' ').next() != Some("kscript") {
            continue;
        }
        let mut body = Vec::new();
        for next in lines.by_ref() {
            let close = next.trim();
            if close.len() >= ticks && close.bytes().all(|b| b == b'`') {
                break;
            }
            body.push(next);
        }
        found.push(body.join("\n"));
    }
    found
}

/// Example code in described library data. An example is text or `{code}`.
pub(crate) fn examples_in(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if key == "examples" {
                    for item in inner.as_array().map_or(&[][..], Vec::as_slice) {
                        if let Some(text) = item.as_str().or_else(|| item["code"].as_str()) {
                            out.push(text.to_owned());
                        }
                    }
                } else {
                    examples_in(inner, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| examples_in(item, out)),
        _ => {}
    }
}

/// `{code: [[scope, text], ...]}` for every distinct block, within a size cap.
pub(crate) fn highlight(grammar: &Value, blocks: Vec<String>) -> Value {
    let mut map = serde_json::Map::new();
    let Some(grammar) = Grammar::new(grammar) else {
        return Value::Object(map);
    };
    let mut total = 0;
    for block in blocks.into_iter().take(4_096) {
        if map.contains_key(&block) {
            continue;
        }
        if let Some(tokens) = grammar.tokenize(&block) {
            total += block.len() * 3 + tokens.iter().map(|(s, _)| s.len() + 8).sum::<usize>();
            if total > 8 * 1024 * 1024 {
                break;
            }
            map.insert(block, pairs(tokens));
        }
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grammar() -> Grammar {
        let value: Value =
            serde_json::from_str(include_str!("../tests/fixtures/kscript.tmLanguage.json"))
                .unwrap();
        Grammar::new(&value).unwrap()
    }

    fn scopes(text: &str) -> Vec<(String, String)> {
        grammar().tokenize(text).unwrap()
    }

    fn scope_of(tokens: &[(String, String)], word: &str) -> String {
        tokens
            .iter()
            .find(|(_, t)| t == word)
            .map(|(s, _)| s.clone())
            .unwrap_or_default()
    }

    #[test]
    fn tokens_spell_the_source_exactly() {
        for text in [
            "let x = 1 // note\nfn add(a: int): int => a + 1\n",
            "echo \"a {b + 1} \\\" c\"\n```html\n<p>\n```\n/* open\nstill */ done",
            "'unterminated\nnext",
            "total(GBP12.50, 3m) @read ->name ?. ..=",
            "",
            "{{{{ \"{\" }",
        ] {
            let joined: String = scopes(text).into_iter().map(|(_, t)| t).collect();
            assert_eq!(joined, text);
        }
    }

    #[test]
    fn scopes_follow_the_grammar() {
        let tokens = scopes("let total = price(12) // done\nfn run() {}\nexport const n = true");
        assert!(scope_of(&tokens, "let").starts_with("storage.modifier"));
        assert!(scope_of(&tokens, "12").starts_with("constant.numeric"));
        assert!(scope_of(&tokens, "price").starts_with("entity.name.function"));
        assert!(scope_of(&tokens, "// done").starts_with("comment"));
        assert!(scope_of(&tokens, "fn").starts_with("storage.type"));
        assert!(scope_of(&tokens, "run").starts_with("entity.name"));
        assert!(scope_of(&tokens, "true").starts_with("constant.language"));
    }

    #[test]
    fn the_search_anchor_matches_only_where_the_search_started() {
        let chars = "aab".chars().collect::<Vec<_>>();
        let regex = Regex::new(r"(^|\G)a").unwrap();
        assert_eq!(regex.find(&chars, 1).unwrap()[0], Some((1, 2)));
        assert!(Regex::new(r"\Gb").unwrap().find(&chars, 1).is_none());
    }

    #[test]
    fn another_languages_grammar_is_skipped() {
        let grammar = json!({"patterns": [
            {"include": "text.html.basic"},
            {"name": "keyword", "match": "let"},
        ]});
        let tokens = Grammar::new(&grammar).unwrap().tokenize("let").unwrap();
        assert_eq!(tokens[0].0, "keyword");
    }

    #[test]
    fn rules_that_include_each_other_are_bounded() {
        let grammar = json!({"patterns": [
            {"include": "$self"},
            {"include": "$self"},
            {"name": "keyword", "match": "let"},
        ]});
        let tokens = Grammar::new(&grammar).unwrap().tokenize("let").unwrap();
        assert_eq!(
            tokens.iter().map(|(_, t)| t.as_str()).collect::<String>(),
            "let"
        );
    }

    #[test]
    fn strings_comments_and_embedded_code() {
        let tokens = scopes("\"hi {name}\" 'raw' /* a\nb */ x");
        assert!(
            tokens
                .iter()
                .any(|(s, t)| s.starts_with("string.quoted.double") && t.contains("hi"))
        );
        assert!(
            tokens
                .iter()
                .any(|(s, t)| s.starts_with("string.quoted.single") && t.contains("raw"))
        );
        assert!(
            tokens
                .iter()
                .any(|(s, t)| s.starts_with("comment.block") && t.contains('\n'))
        );
        // An interpolation is code again, so it is not coloured as a string.
        assert_eq!(scope_of(&tokens, "name"), "");
    }

    #[test]
    fn hostile_input_is_bounded() {
        let long = "a".repeat(MAX_LINE + 1);
        assert!(grammar().tokenize(&long).is_none());
        let deep = "{".repeat(10_000);
        assert!(grammar().tokenize(&deep).is_none() || !deep.is_empty());
        assert!(Regex::new(&"(".repeat(100)).is_none());
        assert!(Regex::new("(a+)+$").is_some());
        let evil: Vec<char> = "a".repeat(40).chars().chain(['!']).collect();
        assert!(Regex::new("(a+)+$").unwrap().find(&evil, 0).is_none());
    }

    #[test]
    fn regex_subset() {
        let find = |pattern: &str, text: &str| {
            let chars: Vec<char> = text.chars().collect();
            Regex::new(pattern)
                .unwrap()
                .find(&chars, 0)
                .map(|c| c[0].unwrap())
        };
        assert_eq!(find(r"\b(a|ab)c\b", "xx abc"), Some((3, 6)));
        assert_eq!(
            find(r"[[:alpha:]_]\w*(?=\s*\()", "1 + foo (2)"),
            Some((4, 7))
        );
        assert_eq!(find(r"[A-Z]{3}\d+(?:\.\d+)?", "x GBP12.50"), Some((2, 10)));
        assert_eq!(find(r"a+?", "aaa"), Some((0, 1)));
        assert_eq!(find(r"[!+*/%=<>?&|-]+", "a ?? b"), Some((2, 4)));
        assert!(
            Regex::new(r"\p").is_none()
                && Regex::new("[").is_none()
                && Regex::new("a{2,1").is_none()
        );
    }

    #[test]
    fn blocks_and_examples() {
        let text = "x\n````kscript fragment\nlet a = 1\n```\nstill\n````\n```sh\nls\n```\n```kscript\nb\n```";
        assert_eq!(
            kscript_blocks(text),
            vec!["let a = 1\n```\nstill".to_owned(), "b".to_owned()]
        );
        let mut out = Vec::new();
        examples_in(
            &json!({"functions": [{"examples": ["a", {"title": "t", "code": "b"}]}]}),
            &mut out,
        );
        assert_eq!(out, ["a", "b"]);
    }
}
