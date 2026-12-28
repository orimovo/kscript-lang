//! Code that nothing uses or runs. What is declared comes from the syntax
//! tree, and what is used from the words of the source, those in text and in
//! fences too: where the two leave a doubt, the name counts as used.
use crate::{
    json::json,
    maps::{BTreeMap, BTreeSet, HashMap, HashSet},
    modules::{Module, names_blocks, views_block},
    naming::{Item, visit},
    syntax::{self, Child, E, Expr, Function, S, Stmt},
};
use serde_json::Value;
use std::ops::Range;

/// The most tokens that `syntax::editor_tokens` gives.
const TOKENS: usize = 150_000;

/// One place where a name is written.
#[derive(Clone, Copy)]
struct Word<'a> {
    at: usize,
    before: &'a str,
    after: &'a str,
}

impl Word<'_> {
    /// `of.name`: a field or a method of something else.
    fn member(&self) -> bool {
        matches!(self.before, "." | "?." | "->" | "?->")
    }
    /// `name:` in a map or in a call, which reads nothing.
    fn key(&self) -> bool {
        self.after == ":" && matches!(self.before, "{" | "(" | ",")
    }
    fn declares(&self) -> bool {
        matches!(self.before, "let" | "var" | "const" | "for" | "fn")
    }
    fn written(&self) -> bool {
        !self.member() && matches!(self.after, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "??=")
    }
}

struct Code<'a> {
    source: &'a str,
    /// Each name with its places, which stand in the order of the file.
    words: HashMap<&'a str, Vec<Word<'a>>>,
    tokens: Vec<(usize, &'a str)>,
}

fn part(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl<'a> Code<'a> {
    /// `None` for a file that has more tokens than are read.
    fn read(source: &'a str) -> Option<Self> {
        let all: Vec<_> = syntax::editor_tokens(source).collect();
        if all.len() >= TOKENS {
            return None;
        }
        let comment = |text: &str| text.starts_with("//") || text.starts_with("/*");
        let tokens: Vec<_> = all.iter().copied().filter(|t| !comment(t.1)).collect();
        let mut words: HashMap<&str, Vec<Word<'a>>> = HashMap::new();
        let mut index: usize = 0;
        for &(at, text) in &all {
            if comment(text) {
                // A doc comment can name a type that it takes from an import.
                if text.starts_with("///") || text.starts_with("/**") {
                    inside(&mut words, at, text);
                }
                continue;
            }
            let near = |at: Option<usize>| at.and_then(|i| tokens.get(i)).map_or("", |t| t.1);
            if text.chars().all(part) {
                words.entry(text).or_default().push(Word {
                    at,
                    before: near(index.checked_sub(1)),
                    after: near(Some(index + 1)),
                });
            } else {
                inside(&mut words, at, text);
            }
            index += 1;
        }
        Some(Self {
            source,
            words,
            tokens,
        })
    }

    fn all(&self, name: &str) -> &[Word<'a>] {
        self.words.get(name).map_or(&[], Vec::as_slice)
    }

    /// The places of `name` in `range`, without a look at the others.
    fn within(&self, name: &str, range: Range<usize>) -> &[Word<'a>] {
        let all = self.all(name);
        let all = &all[all.partition_point(|word| word.at < range.start)..];
        &all[..all.partition_point(|word| word.at < range.end)]
    }

    /// The first place in `range` where `name` is a word of its own.
    fn find(&self, name: &str, range: Range<usize>, wanted: fn(&Word) -> bool) -> Option<usize> {
        let mut inside = self.within(name, range).iter();
        inside.find(|word| wanted(word)).map(|word| word.at)
    }
}

/// The words in text, in a fence or in a comment.
fn inside<'a>(words: &mut HashMap<&'a str, Vec<Word<'a>>>, at: usize, text: &'a str) {
    let mut from = 0;
    while let Some(skip) = text[from..].find(part) {
        let start = from + skip;
        let length = text[start..].find(|c| !part(c));
        let end = length.map_or(text.len(), |length| start + length);
        let before = if text[..start].ends_with('.') {
            "."
        } else {
            ""
        };
        words.entry(&text[start..end]).or_default().push(Word {
            at: at + start,
            before,
            after: "",
        });
        from = end;
    }
}

fn warn(found: &mut Vec<Value>, code: &str, at: (usize, usize), message: String) {
    found.push(json!({
        "code":code,"severity":"warning","message":message,"start":at.0,"end":at.1
    }));
}

fn named(name: &str) -> bool {
    name.starts_with(|c: char| c.is_alphabetic())
}

pub(super) fn warnings(graph: &[Module]) -> Vec<Value> {
    let Some(entry) = graph.first() else {
        return vec![];
    };
    let mut found = vec![];
    let tree = Tree::read(entry.own_statements());
    flow(&tree, entry, &mut found);
    if let Some(code) = Code::read(&entry.source) {
        imports(graph, entry, &code, &mut found);
        functions(&tree, entry, &code, &mut found);
        locals(&tree, &code, &mut found);
        else_return(&tree, &code, &mut found);
    }
    shown(graph, &tree, &mut found);
    let place = |w: &Value| (w["start"].as_u64(), w["end"].as_u64());
    crate::modules::sort_values(&mut found, &mut |a, b| place(a).cmp(&place(b)));
    found.dedup();
    found
}

/// The file's statements, taken apart.
struct Tree<'a> {
    top: &'a [Stmt],
    statements: Vec<&'a Stmt>,
    expressions: Vec<&'a Expr>,
    /// Every list of statements, and whether its last one is a value.
    blocks: Vec<(&'a [Stmt], bool)>,
}

impl<'a> Tree<'a> {
    fn read(top: &'a [Stmt]) -> Self {
        let mut tree = Self {
            top,
            statements: vec![],
            expressions: vec![],
            blocks: vec![(top, false)],
        };
        let mut items = vec![];
        visit(top, &mut |item| items.push(item));
        for item in items {
            match item {
                Item::Stmt(stmt) => tree.statement(stmt),
                Item::Function(function) => tree.blocks.push((&function.body, false)),
                Item::Expr(e) => {
                    tree.expressions.push(e);
                    match &e.kind {
                        E::Block(stmts) => tree.blocks.push((stmts, true)),
                        E::Scope(_, _, items) => tree.children(items),
                        _ => {}
                    }
                }
            }
        }
        tree
    }

    fn statement(&mut self, stmt: &'a Stmt) {
        self.statements.push(stmt);
        let blocks = &mut self.blocks;
        match &stmt.kind {
            S::If(branches, no) => {
                blocks.extend(branches.iter().map(|(_, yes)| (&yes[..], false)));
                blocks.push((no, false));
            }
            S::While(_, body) => blocks.push((body, false)),
            S::For(each) => blocks.push((&each.body, false)),
            S::Try(body, catches, cleanup) => {
                blocks.push((body, false));
                blocks.extend(catches.iter().map(|c| (&c.body[..], false)));
                blocks.push((cleanup, false));
            }
            _ => {}
        }
    }

    fn children(&mut self, items: &'a [Child]) {
        for child in items {
            if let Some(body) = &child.body {
                // A library block may take the last value of a body.
                self.blocks.push((body, true));
            }
            if let Some(nested) = &child.children {
                self.children(nested);
            }
        }
    }

    fn functions(&self) -> impl Iterator<Item = (&'a Stmt, &'a Function)> {
        self.top.iter().filter_map(|stmt| match &stmt.kind {
            S::Fn(f) => Some((stmt, f)),
            _ => None,
        })
    }
}

fn leaves(stmt: &Stmt) -> bool {
    matches!(
        stmt.kind,
        S::Return(_)
            | S::Break
            | S::Continue
            | S::Expr(Expr {
                kind: E::Throw(_),
                ..
            })
    )
}

fn comparison(e: &Expr) -> bool {
    match &e.kind {
        E::Binary(a, op, b) => match op.as_str() {
            "==" | "!=" | "===" | "!==" | "<" | "<=" | ">" | ">=" | "in" => true,
            "and" | "or" => comparison(a) && comparison(b),
            _ => false,
        },
        E::Unary(op, x) => op == "not" && comparison(x),
        _ => false,
    }
}

/// Code that never runs, and answers that are dropped.
fn flow(tree: &Tree<'_>, entry: &Module, found: &mut Vec<Value>) {
    let length = entry.source.len();
    for &(block, value) in &tree.blocks {
        if let Some(at) = block.iter().position(leaves)
            && let [left, next, ..] = &block[at..]
            && next.start >= left.end
            && next.end <= length
        {
            let message = "This never runs: the line before it always leaves".to_owned();
            warn(found, "KS_DEAD_CODE", (next.start, next.end), message);
        }
        let kept = if value {
            block.len().saturating_sub(1)
        } else {
            block.len()
        };
        for stmt in &block[..kept] {
            if let S::Expr(e) = &stmt.kind
                && comparison(e)
                && stmt.end <= length
            {
                let message = "The answer of this comparison is not used".to_owned();
                warn(found, "KS_DROPPED", (stmt.start, stmt.end), message);
            }
        }
    }
}

fn else_return(tree: &Tree<'_>, code: &Code<'_>, found: &mut Vec<Value>) {
    for stmt in &tree.statements {
        let S::If(branches, no) = &stmt.kind else {
            continue;
        };
        if branches
            .iter()
            .all(|(_, yes)| yes.last().is_some_and(leaves))
            && let Some(first) = no.first()
            && let Some(word) = code.within("else", stmt.start..first.start).last()
        {
            let message = "Every branch before this else leaves, so it needs no else".to_owned();
            warn(found, "KS_ELSE_RETURN", (word.at, word.at + 4), message);
        }
    }
}

/// The names a file declares at its top level.
fn declared(stmt: &Stmt) -> Option<&str> {
    match &stmt.kind {
        S::Fn(f) => Some(&f.name),
        S::Type(decl) => Some(&decl.name),
        S::AddOn(add_on) => Some(&add_on.name),
        S::Constant { name, .. } | S::Bind { name, .. } | S::Lambda(name, _) => Some(name),
        _ => None,
    }
}

/// Whether a statement of a module declares what is found without its name: a
/// job, a queue, a model or a policy.
fn collects(stmt: &Stmt, imports: &BTreeMap<String, usize>) -> bool {
    match &stmt.kind {
        S::Import { .. } | S::Reexport { .. } | S::Type(_) | S::AddOn(_) => false,
        S::Constant { value, .. } => names_blocks(value, imports),
        // An exported block is a function that makes it.
        S::Fn(f) => matches!(f.body.as_slice(), [Stmt { kind: S::Return(Some(value)), .. }]
            if names_blocks(value, imports)),
        S::Bind { value, .. } => !views_block(value),
        _ => true,
    }
}

/// Whether the module, or one of the application that it imports, has such a
/// statement: the import is then what brings it into the program.
fn brings(graph: &[Module], id: usize) -> bool {
    let mut waiting = vec![id];
    let mut seen = BTreeSet::new();
    while let Some(id) = waiting.pop() {
        let module = &graph[id];
        if !module.is_local() || !seen.insert(id) {
            continue;
        }
        if module.stmts.iter().any(|s| collects(s, &module.imports)) {
            return true;
        }
        waiting.extend(module.imports.values().copied());
    }
    false
}

/// Whether the file uses an import without writing its name: a value given
/// by type, a view for an html fence, a method or a type of the module, or a
/// block that is found by itself.
fn implied(graph: &[Module], id: usize, alias: &str, code: &Code<'_>) -> bool {
    let module = &graph[id];
    let view = |name: &str| name == "view" && code.source.contains("```");
    if view(alias) || module.members.iter().any(|m| view(&m.name)) || brings(graph, id) {
        return true;
    }
    if module.members.iter().any(|m| !code.all(&m.name).is_empty()) {
        return true;
    }
    let members: &[usize] = &if module.members.is_empty() {
        vec![]
    } else {
        module.imports.values().copied().collect()
    };
    std::iter::once(&id).chain(members).any(|&id| {
        graph[id].stmts.iter().any(|stmt| match &stmt.kind {
            S::Fn(f) if !f.export => false,
            S::Fn(f) if matches!(&*f.name, "provide" | "context" | "param" | "request") => true,
            S::Type(decl) => !code.all(&decl.name).is_empty(),
            S::Import { .. } | S::Reexport { .. } => false,
            _ => declared(stmt).is_some_and(|name| code.all(name).iter().any(Word::member)),
        })
    })
}

fn imports(graph: &[Module], entry: &Module, code: &Code<'_>, found: &mut Vec<Value>) {
    let stmts = entry.own_statements();
    let written: Vec<_> = stmts
        .iter()
        .filter(|s| matches!(s.kind, S::Import { .. }))
        .map(|s| s.start..s.end)
        .collect();
    let used = |name: &str| {
        let mut words = code.all(name).iter();
        words.any(|word| !written.iter().any(|range| range.contains(&word.at)))
    };
    for stmt in stmts {
        let S::Import { alias, names, .. } = &stmt.kind else {
            continue;
        };
        if stmt.end > code.source.len() || alias.starts_with('#') && !syntax::is_hidden_alias(alias)
        {
            continue;
        }
        let Some(&id) = entry.imports.get(alias) else {
            continue;
        };
        if implied(graph, id, alias, code) {
            continue;
        }
        if names.is_empty() {
            if !syntax::is_hidden_alias(alias) && named(alias) && !used(alias) {
                let at = code
                    .find(alias, stmt.start..stmt.end, |word| word.before == "as")
                    .map_or((stmt.start, stmt.end), |at| (at, at + alias.len()));
                let message = ["Nothing imported as ", alias, " is used"].concat();
                warn(found, "KS_UNUSED", at, message);
                remove(found, code, stmt.start..stmt.end);
            }
            continue;
        }
        let idle: Vec<_> = names.iter().filter(|(name, ..)| !used(name)).collect();
        for &(name, start, end) in &idle {
            let message = [name, " is imported and not used"].concat();
            warn(found, "KS_UNUSED", (*start, *end), message);
        }
        if idle.len() == names.len() {
            remove(found, code, stmt.start..stmt.end);
        }
    }
}

/// Marks the last warning as one whose import `check --fix` takes out.
fn remove(found: &mut [Value], code: &Code<'_>, stmt: Range<usize>) {
    let before = &code.source[..stmt.start];
    let line = before.rfind('\n').map_or(0, |i| i + 1);
    let rest = &code.source[stmt.end..];
    let end = stmt.end + rest.find('\n').map_or(rest.len(), |i| i + 1);
    // A line that holds more than the import is left to its writer.
    let alone = before[line..].trim().is_empty() && code.source[stmt.end..end].trim().is_empty();
    if alone && let Some(last) = found.last_mut() {
        last["fix"] = json!("");
        last["remove"] = json!([line, end]);
        last["certain"] = json!(true);
    }
}

/// Whether a contract part of the file, which shares its names, writes this
/// one.
fn in_parts(entry: &Module, name: &str) -> bool {
    #[cfg(feature = "lsp")]
    return entry.parts.iter().any(|(_, text)| text.contains(name));
    #[cfg(not(feature = "lsp"))]
    {
        let _ = (entry, name);
        false
    }
}

/// What follows `test` in the name of a test case.
fn is_case(rest: &str) -> bool {
    rest.starts_with(char::is_uppercase) || rest.starts_with('_')
}

/// The functions that are not exported, and their parameters.
fn functions(tree: &Tree<'_>, entry: &Module, code: &Code<'_>, found: &mut Vec<Value>) {
    let tests = crate::modules::is_test_source(&entry.path);
    for (stmt, function) in tree.functions() {
        let name = &*function.name;
        // What the program or `kscript test` calls by its name.
        let called = name == "main"
            || tests
                && (name == "beforeEach"
                    || name == "afterEach"
                    || name.strip_prefix("test").is_some_and(is_case));
        if function.export || called || !named(name) || stmt.end > code.source.len() {
            continue;
        }
        let Some(at) = code.find(name, stmt.start..stmt.end, |word| word.before == "fn") else {
            continue;
        };
        // An add-on can register the function, or read every argument.
        let added = function
            .body
            .iter()
            .any(|s| matches!(s.kind, S::Apply(..) | S::Guard(..)));
        if added {
            continue;
        }
        let elsewhere = |word: &&Word| !(stmt.start..stmt.end).contains(&word.at);
        let uses: Vec<_> = code.all(name).iter().filter(elsewhere).collect();
        if uses.is_empty() && in_parts(entry, name) {
            continue;
        }
        if uses.is_empty() {
            let message = ["The function ", name, " is never used"].concat();
            warn(found, "KS_UNUSED", (at, at + name.len()), message);
        } else if uses.iter().all(|word| word.after == "(" || word.member()) {
            // Whoever takes it as a value decides what it is passed.
            parameters(stmt, function, at + name.len(), code, found);
        }
    }
}

fn parameters(
    stmt: &Stmt,
    function: &Function,
    from: usize,
    code: &Code<'_>,
    found: &mut Vec<Value>,
) {
    // The parentheses after the name hold what is declared.
    let mut signature = from..from;
    let mut depth = 0;
    let first = code.tokens.partition_point(|t| t.0 < from);
    for &(at, text) in code.tokens[first..].iter().take_while(|t| t.0 < stmt.end) {
        match text {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    signature.end = at;
                    break;
                }
            }
            _ => {}
        }
    }
    for parameter in &function.params {
        let name = &*parameter.name;
        if name == "self" || !named(name) {
            continue;
        }
        let declares = |word: &Word| matches!(word.before, "(" | ",");
        let Some(at) = code.find(name, signature.clone(), declares) else {
            continue;
        };
        let mut inside = code.within(name, signature.start..stmt.end).iter();
        let read =
            inside.any(|word| word.at != at && !word.member() && !word.key() && !word.written());
        if !read {
            let message = ["The parameter ", name, " is never used"].concat();
            warn(found, "KS_UNUSED", (at, at + name.len()), message);
        }
    }
}

/// Bindings that nothing reads.
fn locals(tree: &Tree<'_>, code: &Code<'_>, found: &mut Vec<Value>) {
    let length = code.source.len();
    // The file in pieces that do not overlap, each with the first function of
    // the list that holds it. Functions that a block is lowered to share spans,
    // and they are not listed in the order of the file.
    let mut pieces: Vec<(Range<usize>, Range<usize>)> = vec![];
    for (stmt, _) in tree.functions() {
        let mut from = stmt.start;
        let mut i = pieces.partition_point(|piece| piece.0.end <= from);
        while from < stmt.end {
            match pieces.get(i) {
                Some((taken, _)) if taken.start <= from => from = taken.end,
                next => {
                    let to = next.map_or(stmt.end, |(taken, _)| taken.start.min(stmt.end));
                    pieces.insert(i, (from..to, stmt.start..stmt.end));
                    from = to;
                }
            }
            i += 1;
        }
    }
    let mut report = |name: &str, stmt: &Stmt, keyword: fn(&Word) -> bool| {
        if !named(name) || stmt.end > length {
            return;
        }
        let Some(at) = code.find(name, stmt.start..stmt.end, keyword) else {
            return;
        };
        // What an `export` names is for other files.
        let before = code.source[..at].trim_end();
        let before = before.strip_suffix("const").unwrap_or(before).trim_end();
        if before.ends_with("export") {
            return;
        }
        // A function's own names end with it.
        let ended = pieces.partition_point(|piece| piece.0.end <= at);
        let piece = pieces.get(ended).filter(|piece| piece.0.contains(&at));
        let scope = piece.map_or(0..length, |piece| piece.1.clone());
        let read = code
            .within(name, scope)
            .iter()
            .any(|word| !word.declares() && !word.member() && !word.key() && !word.written());
        if !read {
            let message = [name, " is never used"].concat();
            warn(found, "KS_UNUSED", (at, at + name.len()), message);
        }
    };
    for stmt in &tree.statements {
        match &stmt.kind {
            // `orm Book { … }` declares, and what it declares has its own use.
            S::Bind { value, .. } if matches!(value.kind, E::Scope(..)) => {}
            S::Bind { name, .. } | S::Constant { name, .. } | S::Lambda(name, _) => {
                report(name, stmt, |word| {
                    matches!(word.before, "let" | "var" | "const" | "fn")
                })
            }
            S::For(each) => {
                report(&each.name, stmt, |word| word.before == "for");
                if let Some(value) = &each.value {
                    report(value, stmt, |word| word.before == ",");
                }
            }
            _ => {}
        }
    }
}

/// A function that is printed where a call was meant.
fn shown(graph: &[Module], tree: &Tree<'_>, found: &mut Vec<Value>) {
    let Some(entry) = graph.first() else {
        return;
    };
    // A binding of the same name can hold anything.
    // `extend` of a sorted set orders all of it again, once per statement.
    let mut hidden = HashSet::new();
    for stmt in &tree.statements {
        match &stmt.kind {
            S::Fn(f) => hidden.extend(f.params.iter().map(|p| &*p.name)),
            S::For(each) => hidden.extend([&*each.name].into_iter().chain(each.value.as_deref())),
            _ => hidden.extend(declared(stmt)),
        }
    }
    let own: BTreeSet<&str> = tree.functions().map(|(_, f)| &*f.name).collect();
    let function = |e: &Expr| match &e.kind {
        E::Name(name) => own.contains(&**name) && !hidden.contains(&**name),
        E::Property(of, name, ..) => {
            let id = match &of.kind {
                E::Name(alias) => entry.imports.get(alias),
                _ => None,
            };
            id.is_some_and(|&id| {
                let mut stmts = graph[id].stmts.iter();
                stmts.any(|s| matches!(&s.kind, S::Fn(f) if f.export && f.name == *name))
            })
        }
        _ => false,
    };
    let printed = tree.statements.iter().filter_map(|stmt| match &stmt.kind {
        S::Echo(e) => Some(vec![e]),
        _ => None,
    });
    let slots = tree.expressions.iter().filter_map(|e| match &e.kind {
        E::Interpolate(parts) => Some(parts.iter().collect()),
        _ => None,
    });
    for e in printed.chain(slots).flatten() {
        if function(e) && e.end <= entry.source.len() {
            let message = "This prints the function. Add () to call it".to_owned();
            warn(found, "KS_NOT_CALLED", (e.start, e.end), message);
        }
    }
}
