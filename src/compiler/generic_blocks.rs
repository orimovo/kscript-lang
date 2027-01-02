//! A typed block of a generic library type:
//! `let g: graph.Graph<City, Road> = ```graph`. The block is read as usual, the
//! library says what its nodes and edges are, each is checked as a parsed value
//! is, and the library builds the value from the checked ones. The library of
//! the label exports `docblockParts(parsed): list` (nodes, edges) and
//! `docblockOf(parsed, nodes, edges)`.
//!
//! The lines of the block are also tried while building, so that a wrong node or
//! edge is reported where it is written. A line read only here reports nothing:
//! what the program checks as it runs is what holds.
use super::*;
use crate::gc::Shared;
use crate::maps::BTreeSet;
use crate::values::Entries;

fn err(code: &str, span: Span, message: &str) -> Value {
    crate::syntax::diagnostic_at(code, message, span.0, span.1)
}

const LONGEST_BLOCK: usize = 1 << 16;
const MOST_FLAGS: usize = 16;

/// A line of a graph block, in the plain spellings.
struct Line {
    nodes: Vec<Val>,
    /// The weight and the named values of an edge.
    values: Option<Vec<(String, Val)>>,
}

fn number(word: &str) -> Option<Val> {
    if !word.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) {
        return None;
    }
    match word.parse::<i64>() {
        Ok(n) => Some(Val::Int(n)),
        Err(_) => word
            .parse()
            .ok()
            .filter(|n: &f64| n.is_finite())
            .map(Val::Float),
    }
}

/// A quoted text or a plain word, and what follows it. `None` for any other
/// spelling, which is left to the library.
fn token(text: &str) -> Option<(Val, &str)> {
    let text = text.trim_start();
    if let Some(quote) = text.chars().next().filter(|c| matches!(c, '\'' | '"')) {
        let (word, rest) = text[1..].split_once(quote)?;
        let plain = !word.is_empty() && !word.contains('\\');
        return plain.then(|| (Val::Str(word.into()), rest));
    }
    let end = text
        .char_indices()
        .find(|&(at, c)| {
            let rest = &text[at..];
            c.is_whitespace()
                || "(),".contains(c)
                || ["--", "->", "//"].iter().any(|mark| rest.starts_with(mark))
                || rest == ":"
                || rest.starts_with(": ")
        })
        .map_or(text.len(), |(at, _)| at);
    let word = &text[..end];
    if word.is_empty() || word.contains(['\'', '"', '<', '>']) {
        return None;
    }
    Some((
        number(word).unwrap_or_else(|| Val::Str(word.into())),
        &text[end..],
    ))
}

/// `None` for a line this reader does not know. An empty line has no node.
fn line(text: &str) -> Option<Line> {
    let over = |rest: &str| rest.is_empty() || rest.starts_with("//");
    let mut found = Line {
        nodes: vec![],
        values: None,
    };
    // A space of another kind is part of a word to the library.
    if text
        .chars()
        .any(|c| c.is_whitespace() && !c.is_ascii_whitespace())
    {
        return None;
    }
    if over(text.trim()) {
        return Some(found);
    }
    let (from, rest) = token(text)?;
    found.nodes.push(from);
    let rest = rest.trim_start();
    if over(rest) {
        return Some(found);
    }
    let rest = rest
        .strip_prefix("--")
        .or_else(|| rest.strip_prefix("->"))?;
    let (to, rest) = token(rest)?;
    found.nodes.push(to);
    let mut rest = rest.trim_start();
    let mut values = vec![("weight".to_owned(), Val::Int(1))];
    if let Some(inside) = rest.strip_prefix('(') {
        let (weight, after) = inside.split_once(')')?;
        values[0].1 = number(weight.trim())?;
        rest = after.trim_start();
    }
    if let Some(mut named) = rest.strip_prefix(':') {
        loop {
            let (name, mut after) = token(named)?;
            let Val::Str(mut name) = name else {
                return None;
            };
            let mut value = Val::Bool(true);
            if &*name == "not" {
                let (word, left) = token(after)?;
                let Val::Str(word) = word else { return None };
                (name, after, value) = (word, left, Val::Bool(false));
            } else if !over(after.trim_start()) && !after.trim_start().starts_with(',') {
                let quoted = after.trim_start().starts_with(['\'', '"']);
                let (word, left) = token(after)?;
                value = match &word {
                    Val::Str(w) if !quoted && &**w == "true" => Val::Bool(true),
                    Val::Str(w) if !quoted && &**w == "false" => Val::Bool(false),
                    _ => word,
                };
                after = left;
            }
            if &*name == "weight" {
                values[0].1 = value;
            } else {
                values.push((name.to_string(), value));
            }
            rest = after.trim_start();
            match rest.strip_prefix(',') {
                Some(next) => named = next,
                None => break,
            }
        }
    }
    found.values = Some(values);
    over(rest).then_some(found)
}

impl<'a> Compiler<'a, '_> {
    /// Turns the block on the stack into `kind<node, edge>`. `false` when the
    /// value is no block of a library that can.
    pub(super) fn generic_block(
        &mut self,
        value: Option<&Expr>,
        made: usize,
        kinds: &[String],
        expected: &str,
        at: Span,
    ) -> Result<bool> {
        let Some(Expr {
            kind: E::Fence {
                label, from, body, ..
            },
            ..
        }) = value
        else {
            return Ok(false);
        };
        let (Some(&owner), [node, edge]) = (self.blocks().get(label.as_str()), kinds) else {
            return Ok(false);
        };
        let hooks =
            ["docblock", "docblockParts", "docblockOf"].map(|n| self.cx.names[owner].get(n));
        let [Some(&read), Some(&parts), Some(&of)] = hooks else {
            return Ok(false);
        };
        self.check_access(owner, parts, at)?;
        self.check_access(owner, of, at)?;
        let erased = self.check_hooks(owner, [read, parts, of], made, at)?;
        self.check_lines(body, *from, [node, edge])?;
        let parsed = self.slot()?;
        self.emit(Op::Store(parsed));
        let held = self.slot()?;
        self.emit(Op::Load(parsed));
        let layout = self.layout(vec![0]);
        self.emit(Op::Call(parts as u32, layout as u32));
        self.emit(Op::Store(held));
        self.emit(Op::Load(parsed));
        for (index, kind) in [node, edge].into_iter().enumerate() {
            self.emit(Op::Load(held));
            self.emit(Op::Int(index as i64));
            let pc = self.emit(Op::Index);
            self.spans[pc] = at;
            let list = match kind.as_str() {
                "any" => "list".to_owned(),
                kind => format!("{kind}[]"),
            };
            self.cast_argument("any", &list, None, false)?;
        }
        let layout = self.layout(vec![0, 1, 2]);
        let pc = self.emit(Op::Call(of as u32, layout as u32));
        self.spans[pc] = at;
        // As for any call of a generic function: its body only proved the
        // erased result, so the whole value is checked against the wanted type.
        let erased = self.bound_type(owner, None, &erased)?;
        self.cast(&erased, expected, None)?;
        Ok(true)
    }

    /// The compiler calls the two functions itself, so what they declare is
    /// held here: each takes what it is given, and `docblockOf` gives the
    /// wanted type, its own two type variables in order.
    fn check_hooks(
        &self,
        owner: usize,
        [read, parts, of]: [usize; 3],
        made: usize,
        at: Span,
    ) -> Result<String> {
        let [read, parts, of] = [read, parts, of].map(|id| self.cx.functions[id - 1].1);
        let parsed = block_result(read).map(|kind| self.cx.resolve(owner, kind));
        let given = |kind: &str| Some(self.cx.resolve(owner, kind)) == parsed;
        let plain = |f: &Function, count: usize| {
            f.export
                && f.params.len() == count
                && f.params
                    .iter()
                    .all(|p| !p.optional && p.default.is_none() && p.group.is_none())
        };
        let parts_fit = plain(parts, 1)
            && parts.generic.is_none()
            && given(&parts.params[0].ty)
            && parts.result.as_deref() == Some("list");
        if !parts_fit {
            let text =
                text!("Expected export fn docblockParts(parsed): list, taking what docblock gives");
            return Err(err("KS_SIGNATURE", at, text));
        }
        let of_fits = plain(of, 3)
            && of.generic.as_deref().is_some_and(|g| {
                let [a, b] = g.vars.as_slice() else {
                    return false;
                };
                let list = |kind: &str, var: &str| {
                    kind == format!("list<{var}>") || kind == format!("{var}[]")
                };
                let head = g.result.as_deref().and_then(|r| {
                    let (head, args) = r.strip_suffix('>')?.split_once('<')?;
                    let named: Vec<&str> = args.split(',').map(str::trim).collect();
                    (named == [a, b]).then_some(head)
                });
                matches!(g.params.as_slice(), [first, nodes, edges]
                    if given(first) && list(nodes, a) && list(edges, b))
                    && head.is_some_and(|head| self.cx.lookup(owner, head) == Some(made))
            });
        if !of_fits {
            let text = text!(
                "Expected export fn docblockOf<N, E>(parsed, nodes: list<N>, edges: list<E>) \
                        with the wanted type of <N, E> as its result"
            );
            return Err(err("KS_SIGNATURE", at, text));
        }
        Ok(of.result.clone().unwrap_or_default())
    }

    fn check_lines(&self, body: &str, from: usize, [node, edge]: [&String; 2]) -> Result<()> {
        // A flag is false on the edges that do not have it.
        let mut read = vec![];
        let mut flags: BTreeSet<String> = BTreeSet::new();
        // Lines past these sizes are checked when the program runs.
        if body.len() > LONGEST_BLOCK {
            return Ok(());
        }
        let mut at = from;
        for text in body.split_inclusive('\n') {
            let start = at + text.len() - text.trim_start().len();
            let span = (start, at + text.trim_end().len());
            at += text.len();
            let Some(found) = line(text.trim_end()) else {
                continue;
            };
            for (name, value) in found.values.iter().flatten() {
                if matches!(value, Val::Bool(_)) && flags.len() <= MOST_FLAGS {
                    flags.insert(name.clone());
                }
            }
            read.push((span, found));
        }
        for (span, found) in read {
            for value in &found.nodes {
                if let Err(code) = self.holds(node, value) {
                    let name = match value {
                        Val::Str(s) => format!("'{}'", &**s),
                        Val::Int(n) => n.to_string(),
                        Val::Float(n) => n.to_string(),
                        _ => String::new(),
                    };
                    let kind = self.cx.written_kind(node);
                    return Err(err(
                        &code,
                        span,
                        &format!("The node {name} does not satisfy {kind}"),
                    ));
                }
            }
            // Every edge gets every flag, so with many the edges wait.
            if flags.len() > MOST_FLAGS {
                continue;
            }
            let (Some(values), [start, end]) = (found.values, found.nodes.as_slice()) else {
                continue;
            };
            let mut items = Entries::new();
            items.insert("from".into(), start.clone());
            items.insert("to".into(), end.clone());
            for (name, value) in values {
                items.insert(name.as_str().into(), value);
            }
            for name in &flags {
                if items.get(name.as_str()).is_none() {
                    items.insert(name.as_str().into(), Val::Bool(false));
                }
            }
            if let Err(code) = self.holds(edge, &Val::Map(Shared::new(items))) {
                let kind = self.cx.written_kind(edge);
                return Err(err(
                    &code,
                    span,
                    &format!("This edge does not satisfy {kind}"),
                ));
            }
        }
        Ok(())
    }

    /// Whether a written value passes the check a parsed one would get.
    fn holds(&self, kind: &str, value: &Val) -> std::result::Result<(), String> {
        if let Some(id) = rule_id(kind) {
            return self.cx.check_written(id, value, false, false).map(drop);
        }
        let fits = match kind {
            "string" => matches!(value, Val::Str(_)),
            "int" => matches!(value, Val::Int(_)),
            "bool" => false,
            _ => true,
        };
        if fits { Ok(()) } else { Err("KS_TYPE".into()) }
    }
}
