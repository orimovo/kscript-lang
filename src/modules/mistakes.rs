//! Every mistake of a program, not only the first. After a mistake the program
//! is read again without the statement that holds it, and without what depends
//! on that statement, until nothing else is wrong. One reading tells as many
//! as it can (../compiler/every.rs), so a large file takes a few of them. A mistake is only listed
//! when no earlier one can be its cause, so the list can miss one but never
//! invents one. A program without a mistake never comes here.

use super::{error, named::Walk, sort_values};
use crate::{
    Result,
    json::json,
    maps::{BTreeMap, BTreeSet, HashMap, distinct},
    naming::{self, Item},
    syntax::{self, Child, E, Expr, Function, S, Stmt, Word},
};
use serde_json::Value;
use std::path::Path;

/// What one file and one run list. The rest is only counted.
const FILE: usize = 50;
const RUN: usize = 200;
/// Bounds the work by what was read, so every reader stops at the same place.
const WORK: usize = 32 * 1024 * 1024;
const PASSES: usize = 500;
/// Looking through a file for one mistake costs about this part of reading it.
const LOOK: usize = 8;

/// The code of an import whose file has mistakes of its own.
const BROKEN: &str = "#broken";
const LARGE: &str = "KS_LIMIT";
/// Starts a gone name that was given as text, such as the name of a route.
const GIVEN: char = '"';

type Span = (usize, usize);

/// Where an import or a constant is known, which is also in each function.
const EVERYWHERE: Span = (0, usize::MAX);

struct Seen {
    file: String,
    at: Span,
    /// Taken once it is listed or known to follow from another.
    mistake: Option<Value>,
}

#[derive(Default)]
pub(crate) struct Mistakes {
    seen: Vec<Seen>,
    found: Vec<Value>,
    more: usize,
    /// Declarations that are gone, by the word other files use.
    gone: BTreeSet<String>,
    broken: BTreeSet<String>,
    grew: bool,
    /// One of the last mistakes had a statement to take out.
    placed: bool,
    work: usize,
}

/// Lists what else is wrong after `first`. Each `attempt` reads and checks the
/// program again, and passes the list to the loader.
#[cold]
pub(crate) fn all(first: Value, attempt: &mut dyn FnMut(&mut Mistakes) -> Result<()>) -> Value {
    let mut list = Mistakes::default();
    list.found.push(first.clone());
    // One without a place, such as a lock to review, hides none in the source.
    list.push(vec![first]);
    for _ in 0..PASSES {
        list.grew = false;
        let result = attempt(&mut list);
        if list.work > WORK {
            // Those that wait, or whatever else there is.
            let wait = list.seen.iter().filter(|seen| seen.mistake.is_some());
            list.more += wait.count().max(usize::from(list.grew || result.is_err()));
            break;
        }
        if list.grew {
            continue;
        }
        let Err(next) = result else { break };
        // Nothing was taken out for the mistakes before, so these are they.
        let again = list
            .seen
            .last()
            .is_some_and(|seen| !list.broken.contains(&seen.file));
        if again && !list.placed || !list.push(split(next).0) {
            break;
        }
    }
    let mut first = list.found.remove(0);
    let place = |v: &Value| {
        let file = v["file"].as_str().unwrap_or_default().to_owned();
        (file, v["start"].as_u64())
    };
    sort_values(&mut list.found, &mut |a, b| place(a).cmp(&place(b)));
    if !list.found.is_empty() {
        first["also"] = Value::Array(list.found);
    }
    if list.more > 0 {
        first["more"] = json!(list.more);
    }
    first
}

/// Every mistake of the program at `path`, which `first` stopped.
#[cold]
pub(crate) fn program(first: Value, path: &Path, dev: bool) -> Value {
    all(first, &mut |list| {
        let graph = super::load_without(path, None, dev, Some(list))?;
        crate::compiler::mistakes(&graph)
    })
}

/// The result, with every mistake of the program at `path` when it failed.
pub(crate) fn of<T>(result: Result<T>, path: &Path, dev: bool) -> Result<T> {
    result.map_err(|first| program(first, path, dev))
}

/// Mistakes that were found together, as one error.
pub(crate) fn joined(mut found: Vec<Value>) -> Option<Value> {
    let also = found.split_off(found.len().min(1));
    let mut first = found.pop()?;
    if !also.is_empty() {
        first["also"] = Value::Array(also);
    }
    Some(first)
}

/// The list inside an error: itself first, then the others.
pub(crate) fn split(mut first: Value) -> (Vec<Value>, Value) {
    let Some(fields) = first.as_object_mut() else {
        return (vec![first], Value::Null);
    };
    let also = fields.remove("also");
    let more = fields.remove("more").unwrap_or_default();
    let mut all = vec![first];
    if let Some(Value::Array(also)) = also {
        all.extend(also);
    }
    (all, more)
}

fn inside(inner: Span, outer: Span) -> bool {
    outer.0 <= inner.0 && inner.1 <= outer.1
}

impl Mistakes {
    /// Takes the next mistakes that a reading told. Those after the first
    /// wait when they are in another file: it may miss a name of the first.
    fn push(&mut self, mistakes: Vec<Value>) -> bool {
        // The statement of one that is left here went with an earlier one.
        self.seen.retain(|seen| seen.mistake.is_none());
        self.placed = false;
        let before = self.seen.len();
        for mistake in mistakes {
            let at = |key: &str| Some(mistake[key].as_u64()? as usize);
            let (Some(file), Some(start), Some(end)) =
                (mistake["file"].as_str(), at("start"), at("end"))
            else {
                break;
            };
            let other = |seen: &Seen| seen.file != file;
            // A file that is too large is so without one of its lines, too.
            let large = |known: &Value| known["code"] == LARGE && known["file"] == file;
            if self.seen.get(before).is_some_and(other)
                || mistake["code"] == LARGE && before > 0 && self.found.iter().any(large)
            {
                break;
            }
            self.seen.push(Seen {
                file: file.to_owned(),
                at: (start, end),
                mistake: Some(mistake),
            });
        }
        self.seen.len() > before
    }

    fn list(&mut self, mistake: Value) {
        let same = |known: &Value| {
            ["file", "start", "end", "code"]
                .iter()
                .all(|key| known[key] == mistake[key])
        };
        if self.found.iter().any(same) {
            return;
        }
        let here = |known: &&Value| known["file"] == mistake["file"];
        if self.found.len() >= RUN || self.found.iter().filter(here).count() >= FILE {
            self.more += 1;
        } else {
            self.found.push(mistake);
        }
    }

    /// Lists the syntax mistakes of a file. Whoever imports it then loses the
    /// import and nothing more.
    pub(super) fn broken(&mut self, path: &Path, source: &str, test: bool) -> Value {
        self.work += source.len();
        let file = path.to_string_lossy();
        if self.broken.insert(file.clone().into_owned()) {
            self.grew = true;
            for mut mistake in syntax::mistakes(source, test, false) {
                mistake["file"] = json!(file);
                self.list(mistake);
            }
        }
        error(BROKEN, "")
    }

    /// Takes out of a file what its mistakes so far and the declarations that
    /// are gone spoil.
    pub(super) fn apply(&mut self, path: &Path, source: &str, stmts: &mut Vec<Stmt>) {
        self.work += source.len();
        let file = path.to_string_lossy();
        if self.gone.is_empty() && self.seen.iter().all(|seen| seen.file != file) {
            return;
        }
        let words = Words::of(source);
        let mut mask = Mask {
            source,
            all: (0, source.len()),
            ..Mask::default()
        };
        for stmt in stmts.iter() {
            if let S::Type(decl) = &stmt.kind {
                mask.types.push((stmt.start, stmt.end));
                let asks = decl.asks().iter().map(|ask| (ask.start, ask.end));
                mask.asks.extend(asks);
            }
        }
        let functions: Vec<Span> = stmts
            .iter()
            .filter(|stmt| matches!(stmt.kind, S::Fn(_)))
            .map(|stmt| (stmt.start, stmt.end))
            .collect();
        // Without the function that a block or a text calls, none can be read.
        mask.heads = ["block", "docblock"]
            .iter()
            .any(|&hook| self.gone.contains(hook));
        // The function around a place, or the whole file in a script.
        let around = |at: Span| {
            let own = functions.iter().find(|&&f| inside(at, f));
            own.copied().unwrap_or(EVERYWHERE)
        };
        let mut before: Vec<Span> = vec![];
        for index in 0..self.seen.len() {
            if self.seen[index].file != file {
                continue;
            }
            self.work += source.len() / LOOK;
            if self.work > WORK {
                return;
            }
            let at = self.seen[index].at;
            if self.seen[index].mistake.is_some() {
                // What follows from the ones before is gone by now.
                self.settle(&mut mask, stmts, &words, &functions);
            }
            mask.at = Some(at);
            mask.hit = None;
            mask.walk(stmts);
            if let Some(unit) = mask.hit
                && let Some(mistake) = self.seen[index].mistake.take()
            {
                // An earlier mistake inside the same statement can be the
                // cause. So can one that took a `return` out of the function.
                let whole = |span: Span| before.iter().any(|&known| inside(known, span));
                let code = mistake["code"].as_str().unwrap_or_default();
                // So can a name in it that is gone. In a signature each
                // parameter is by itself.
                let lost = |&(place, of): &(usize, Option<Span>)| {
                    of == Some(unit) && (!functions.contains(&unit) || inside((place, place), at))
                };
                let follows = whole(unit)
                    || mask.claims.iter().any(lost)
                    || code == BROKEN
                    || code == "KS_METHOD" && mask.unread
                    || code == "KS_RETURN" && whole(around(at))
                    || code == "KS_NULLABLE"
                        && mask.doubt.iter().any(|&test| around(test) == around(at));
                if self.work > WORK {
                    self.more += 1;
                } else if !follows {
                    self.list(mistake);
                }
                self.placed = true;
            }
            before.push(at);
        }
        self.settle(&mut mask, stmts, &words, &functions);
        stmts.retain(|stmt| !nothing(stmt));
    }

    /// Takes out what uses a declaration that is gone, until nothing does.
    fn settle(
        &mut self,
        mask: &mut Mask<'_>,
        stmts: &mut [Stmt],
        words: &Words<'_>,
        functions: &[Span],
    ) {
        mask.at = None;
        mask.changed = true;
        loop {
            for stmt in stmts.iter_mut() {
                let span = (stmt.start, stmt.end);
                if !nothing(stmt) && mask.cut.iter().any(|&cut| inside(span, cut)) {
                    mask.changed = true;
                    if let S::Fn(f) = &stmt.kind {
                        mask.gone(&f.name);
                    }
                    stmt.kind = NOTHING;
                }
            }
            for name in std::mem::take(&mut mask.gone) {
                if self.gone.insert(name) {
                    self.grew = true;
                    mask.changed = true;
                }
            }
            // Whatever is left in after too much work is never listed.
            self.work += mask.source.len() / LOOK;
            if !std::mem::take(&mut mask.changed) || self.work > WORK {
                break;
            }
            let mut claims: Vec<usize> = vec![];
            for name in &self.gone {
                // The name of a route is text, any other is code.
                let (word, text) = match name.strip_prefix(GIVEN) {
                    Some(word) => (word, true),
                    None => (name.as_str(), false),
                };
                let used = words.within(word, mask.all);
                claims.extend(
                    used.filter(|used| text == (used.1 == Word::Text))
                        .map(|u| u.0),
                );
            }
            for (name, span) in &mask.poison {
                // A function sees no variable of the script around it.
                let seen =
                    |at| *span != mask.all || !functions.iter().any(|&f| inside((at, at), f));
                let used = words.within(name, *span);
                let used = used.filter(|used| used.1 == Word::Name && seen(used.0));
                claims.extend(used.map(|used| used.0));
            }
            mask.claims = distinct(claims).into_iter().map(|at| (at, None)).collect();
            mask.walk(stmts);
        }
    }
}

/// Each word of a file, and where it is.
struct Words<'s>(HashMap<&'s str, Vec<(usize, Word)>>);

impl<'s> Words<'s> {
    fn of(source: &'s str) -> Self {
        let mut words: HashMap<&str, Vec<_>> = HashMap::new();
        for (at, word, kind) in syntax::words(source) {
            words.entry(word).or_default().push((at, kind));
        }
        Self(words)
    }

    fn within(&self, word: &str, span: Span) -> impl Iterator<Item = &(usize, Word)> {
        let all = self.0.get(word).map_or(&[][..], Vec::as_slice);
        let from = all.partition_point(|&(at, _)| at < span.0);
        let to = all.partition_point(|&(at, _)| at <= span.1);
        all[from..to].iter()
    }
}

/// A statement that does nothing and declares nothing.
const NOTHING: S = S::If(Vec::new(), Vec::new());

fn nothing(stmt: &Stmt) -> bool {
    matches!(&stmt.kind, S::If(branches, no) if branches.is_empty() && no.is_empty())
}

/// Stands for a value that could not be checked. Every type accepts it, and a
/// function that ends with it needs no result.
fn throw(at: Span) -> Expr {
    let kind = |kind| Expr {
        kind,
        start: at.0,
        end: at.1,
    };
    kind(E::Throw(Some(Box::new(kind(E::Str(String::new()))))))
}

fn thrown(e: &Expr) -> bool {
    matches!(&e.kind, E::Throw(Some(v)) if matches!(&v.kind, E::Str(s) if s.is_empty()))
}

fn is_yes(e: &Expr) -> bool {
    matches!(e.kind, E::Bool(true))
}

/// One file while its mistakes are taken out.
#[derive(Default)]
pub(super) struct Mask<'s> {
    source: &'s str,
    /// The mistake to place. Without one, the walk looks for statements that
    /// use a name whose declaration is spoiled.
    at: Option<Span>,
    /// The statement or block member that held the mistake.
    hit: Option<Span>,
    /// Each use of a spoiled name, and the innermost statement around it.
    claims: Vec<(usize, Option<Span>)>,
    /// Spoiled names that wait for the block they are declared in. A name that
    /// was assigned can be declared anywhere in its function.
    lost: Vec<(String, Span, bool)>,
    poison: Vec<(String, Span)>,
    /// Statements that tested for `null` before they were taken out.
    doubt: Vec<Span>,
    gone: Vec<String>,
    /// Records that are gone, with their methods and constructors.
    cut: Vec<Span>,
    types: Vec<Span>,
    /// The `ask` lines of its structs. Each can go without its struct.
    asks: Vec<Span>,
    /// A block or view that a function returned, or an unnamed part of a
    /// component. What is around it was known by it.
    returned: Option<Span>,
    /// An import of the file could not be read. A library also brings words
    /// that open blocks and label texts.
    unread: bool,
    words: bool,
    heads: bool,
    changed: bool,
    all: Span,
}

impl Mask<'_> {
    fn walk(&mut self, stmts: &mut [Stmt]) {
        let named = BTreeMap::new();
        let mut walk = Walk {
            named: &named,
            members: None,
            clash: None,
            views: None,
            #[cfg(all(feature = "host", feature = "ide"))]
            jobs: None,
            mask: Some(self),
        };
        for stmt in stmts.iter_mut() {
            let span = (stmt.start, stmt.end);
            if walk.mask.as_ref().is_some_and(|mask| mask.wants(span)) {
                walk.stmt(stmt);
            }
        }
        self.returned = None;
        for (name, ..) in std::mem::take(&mut self.lost) {
            self.poison.push((name, self.all));
        }
        let heads = std::mem::take(&mut self.heads);
        self.changed |= heads;
        if std::mem::take(&mut self.words) || heads {
            let known: BTreeSet<&str> = stmts
                .iter()
                .filter_map(|stmt| match &stmt.kind {
                    S::Import { alias, .. } => Some(alias.as_str()),
                    _ => None,
                })
                .collect();
            let poison = &mut self.poison;
            naming::visit(stmts, &mut |item| {
                let word = match item {
                    Item::Expr(Expr {
                        kind: E::Scope(target, ..),
                        ..
                    }) => match &target.kind {
                        E::Name(name) => name,
                        _ => return,
                    },
                    Item::Expr(Expr {
                        kind:
                            E::Fence {
                                label, shape: None, ..
                            },
                        ..
                    }) => label,
                    _ => return,
                };
                if heads || !known.contains(word.as_str()) {
                    poison.push((word.clone(), EVERYWHERE));
                }
            });
        }
    }

    /// Whether something in a statement of the file is looked for.
    fn wants(&self, span: Span) -> bool {
        let from = self.claims.partition_point(|&(at, _)| at < span.0);
        self.at.is_some_and(|at| inside(at, span))
            || self.returned.is_some_and(|at| inside(at, span))
            || self.claims.get(from).is_some_and(|&(at, _)| at < span.1)
            || self.lost.iter().any(|&(_, at, _)| inside(at, span))
    }

    /// Names that were spoiled in the block that ends here are unknown in all
    /// of it.
    fn settle(&mut self, span: Span, function: bool) {
        let poison = &mut self.poison;
        self.lost.retain_mut(|(name, at, anywhere)| {
            let ends = inside(*at, span) && *at != span && (function || !*anywhere);
            if ends {
                poison.push((std::mem::take(name), span));
            }
            !ends
        });
    }

    /// What is wrong in a statement outside the statements it holds: the
    /// mistake to place, or its uses of spoiled names.
    fn own(&mut self, span: Span) -> Vec<usize> {
        if let Some(at) = self.at {
            let line = |ask: &Span| inside(at, *ask) && *ask != span;
            if self.hit.is_some() || !inside(at, span) || self.asks.iter().any(line) {
                return vec![];
            }
            self.hit = Some(span);
            return vec![at.0];
        }
        let mut own = vec![];
        let from = self.claims.partition_point(|&(at, _)| at < span.0);
        for (at, claim) in &mut self.claims[from..] {
            if *at >= span.1 {
                break;
            }
            let line = |ask: &Span| inside((*at, *at), *ask) && *ask != span;
            if claim.is_none() && self.asks.iter().any(line) {
                continue;
            }
            if *claim.get_or_insert(span) == span {
                own.push(*at);
            }
        }
        own
    }

    fn gone(&mut self, name: &str) {
        let mut words = name.split(['.', '#', ':']);
        let last = words.next_back().unwrap_or_default();
        // A component is known by the functions that were made from it.
        let own = words.find(|word| word.starts_with(char::is_uppercase));
        for word in [Some(last), own].into_iter().flatten() {
            if !word.is_empty() {
                self.gone.push(word.to_owned());
            }
        }
    }

    /// A test for `null` says that a value is there. Without the test nothing
    /// is known of the names in it.
    fn facts(&mut self, e: &Expr, span: Span) {
        let (mut names, mut tests) = (vec![], false);
        naming::expr(e, &mut |item| match item {
            Item::Expr(Expr { kind: E::Null, .. }) => tests = true,
            Item::Expr(Expr {
                kind: E::Name(name),
                ..
            }) => names.push(name),
            _ => {}
        });
        if tests {
            self.doubt.push(span);
            let names = names.into_iter().filter(|name| *name != "assert");
            self.lost
                .extend(names.map(|name| (name.clone(), span, false)));
        }
    }

    /// Whether a member stays in its block.
    pub(super) fn child(&mut self, child: &mut Child) -> bool {
        if let Some(body) = &mut child.body {
            body.retain(|stmt| !nothing(stmt));
        }
        let span = (child.start, child.end);
        self.settle(span, true);
        if self.own(span).is_empty() {
            return true;
        }
        self.changed = true;
        if child.property.is_some() || child.method.is_some() {
            self.gone(&child.name);
        } else {
            self.returned = Some(span);
        }
        // Another file can use the name that a route or a job was given.
        let given = child.modifiers.iter().flat_map(|m| &m.args);
        for arg in child.args.iter().chain(given) {
            if let E::Str(text) = &arg.value.kind
                && !text.contains(['/', ' '])
            {
                self.gone.push(format!("{GIVEN}{text}"));
            }
        }
        false
    }

    pub(super) fn stmt(&mut self, stmt: &mut Stmt) {
        let span = (stmt.start, stmt.end);
        self.settle(span, matches!(stmt.kind, S::Fn(_)));
        if let S::Type(decl) = &mut stmt.kind {
            let left = |ask: &syntax::Ask| self.own((ask.start, ask.end)).is_empty();
            self.changed |= decl.keep_asks(left);
        }
        // A component without its view or another unnamed part.
        if let S::Expr(e) | S::Bind { value: e, .. } = &stmt.kind
            && let E::Scope(_, args, _) = &e.kind
            && self.returned.is_some_and(|at| inside(at, span))
            && let Some(name) = args.first().and_then(syntax::Arg::implicit_name)
        {
            self.gone(name);
        }
        let neutral = nothing(stmt) || matches!(&stmt.kind, S::Expr(e) if thrown(e));
        let failed = self.at.is_some();
        if neutral && failed {
            return;
        }
        let untyped = |f: &Function, at: Option<Span>| {
            f.result.is_none() && at.is_some_and(|at| inside(at, span))
        };
        let own = match &stmt.kind {
            S::Fn(f) if untyped(f, self.returned) => vec![],
            S::Lambda(_, f) if untyped(f, self.returned) => vec![],
            _ => {
                let own = self.own(span);
                if own.is_empty() || neutral {
                    return;
                }
                own
            }
        };
        let kind = std::mem::replace(&mut stmt.kind, NOTHING);
        stmt.kind = self.without(kind, span, &own, failed);
    }

    /// What is left of a statement without its own mistake.
    fn without(&mut self, kind: S, span: Span, own: &[usize], failed: bool) -> S {
        // A header that is already replaced still has the name in its text.
        let keep = |kind: S| if failed { None } else { Some(kind) };
        let yes = |at: Span| Expr {
            kind: E::Bool(true),
            start: at.0,
            end: at.1,
        };
        let same = match kind {
            S::Bind {
                mode,
                name,
                ty: Some(ty),
                value,
            } if mode != "const" && !ty.ends_with('?') && !ty.contains('|') => {
                // The name keeps the type that is written for it.
                let at = (value.start, value.end);
                let elsewhere = !failed && !own.iter().all(|&o| inside((o, o), at));
                if elsewhere || failed && thrown(&value) {
                    self.lost.push((name, span, false));
                    None
                } else {
                    self.changed |= !thrown(&value);
                    return S::Bind {
                        mode,
                        name,
                        ty: Some(ty),
                        value: throw(at),
                    };
                }
            }
            S::Bind { mode, name, .. } => {
                // A function also sees a constant of the script.
                if mode == "const" {
                    self.poison.push((name, EVERYWHERE));
                } else {
                    self.lost.push((name, span, false));
                }
                None
            }
            S::Assign { name, .. } => {
                self.lost.push((name, span, true));
                None
            }
            S::Return(value) => {
                if value.is_some_and(|v| matches!(v.kind, E::Scope(..) | E::Fence { .. })) {
                    self.returned = Some(span);
                }
                Some(S::Expr(throw(span)))
            }
            // What it throws is wrong, not that the block ends here.
            S::Expr(e) if matches!(e.kind, E::Throw(_)) => Some(S::Expr(throw(span))),
            S::If(mut branches, no) => {
                if branches.iter().all(|(test, _)| is_yes(test)) {
                    match keep(S::If(branches, no)) {
                        Some(kept) => return kept,
                        None => None,
                    }
                } else {
                    for (test, _) in &mut branches {
                        self.facts(test, span);
                        *test = yes((test.start, test.end));
                    }
                    Some(S::If(branches, no))
                }
            }
            S::While(test, body) => {
                if is_yes(&test) {
                    match keep(S::While(test, body)) {
                        Some(kept) => return kept,
                        None => None,
                    }
                } else {
                    self.facts(&test, span);
                    Some(S::While(yes((test.start, test.end)), body))
                }
            }
            S::For(each) => {
                let names = [Some(each.name), each.value];
                let names = names.into_iter().flatten().map(|name| (name, span));
                self.poison.extend(names);
                Some(S::While(yes((each.items.start, each.items.end)), each.body))
            }
            S::Try(body, catches, cleanup) => {
                if catches.is_empty() {
                    match keep(S::Try(body, catches, cleanup)) {
                        Some(kept) => return kept,
                        None => None,
                    }
                } else {
                    // Each body is still checked, and the last one is `else`,
                    // so the statement returns when all of them do.
                    let mut branches = vec![(yes(span), body)];
                    for each in catches {
                        self.poison.push((each.name, span));
                        branches.push((yes(span), each.body));
                    }
                    let last = branches.pop().map(|(_, body)| body).unwrap_or_default();
                    let all = S::If(branches, last);
                    Some(if cleanup.is_empty() {
                        all
                    } else {
                        let all = Stmt {
                            kind: all,
                            start: span.0,
                            end: span.1,
                        };
                        S::Try(vec![all], vec![], cleanup)
                    })
                }
            }
            S::Lambda(name, mut f) => match self.header(&mut f, span, own, failed) {
                Some(changed) => {
                    self.changed |= changed;
                    return S::Lambda(name, f);
                }
                None => {
                    self.lost.push((name, span, false));
                    None
                }
            },
            S::Fn(mut f) => {
                let record = self.types.iter().find(|&&of| inside(span, of)).copied();
                // The constructor of a record goes with it.
                let kept = if record == Some(span) {
                    None
                } else {
                    self.header(&mut f, span, own, failed)
                };
                if let Some(changed) = kept {
                    self.changed |= changed;
                    return S::Fn(f);
                }
                self.gone(&f.name);
                // Whoever wants the method finds the record without it.
                self.cut.extend(record);
                None
            }
            S::Type(decl) => {
                self.cut.push(span);
                self.gone(&decl.name);
                None
            }
            S::AddOn(decl) => {
                self.gone(&decl.name);
                None
            }
            S::Constant { name, .. } => {
                self.gone(&name);
                None
            }
            S::Reexport { member, .. } => {
                self.gone(&member);
                None
            }
            S::Import { path, alias, names } => {
                self.unread = true;
                self.words |= !path.starts_with('.');
                let names = names.into_iter().map(|(name, ..)| name).chain([alias]);
                self.poison.extend(names.map(|name| (name, EVERYWHERE)));
                None
            }
            S::Expr(e) => {
                self.facts(&e, span);
                if let E::Scope(_, args, _) = &e.kind
                    && let Some(name) = args.first().and_then(syntax::Arg::implicit_name)
                {
                    self.gone(name);
                }
                None
            }
            _ => None,
        };
        self.changed = true;
        same.unwrap_or(NOTHING)
    }

    /// Takes a parameter or result out of a signature, and answers whether
    /// that changed it. `None` when the function cannot stay.
    fn header(
        &mut self,
        f: &mut Function,
        span: Span,
        own: &[usize],
        failed: bool,
    ) -> Option<bool> {
        if own.is_empty() || f.generic.is_some() || f.builder.is_some() {
            return None;
        }
        let mut changed = false;
        for &at in own {
            // Only the name has a span. What follows it is its type, up to the
            // bracket that ends the list.
            let param = f.params.iter_mut().rfind(|p| p.start <= at).filter(|p| {
                let mut depth = 0;
                self.source[p.start..at].chars().all(|c| {
                    depth += i32::from(c == '(') - i32::from(c == ')');
                    depth >= 0
                })
            });
            if let Some(p) = param {
                // Only its uses are spoiled, not the parameter.
                if !failed && at < p.end {
                    continue;
                }
                if p.ty != "any" || p.default.is_some() {
                    p.ty = "any".into();
                    p.default = None;
                    self.poison.push((p.name.clone(), span));
                    changed = true;
                } else if failed {
                    return None;
                }
            } else if f.result.is_some() {
                f.result = None;
                self.gone(&f.name);
                changed = true;
            } else if failed {
                return None;
            }
        }
        Some(changed)
    }
}
