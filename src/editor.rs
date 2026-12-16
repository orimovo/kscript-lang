use crate::{
    compiler::{self, Extension},
    modules::{self, Module},
    syntax::{self, E, Expr, Refinement, S, Stmt},
    values::FIELDS,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

// cursor() can only return finished top-level statements. Give the parser a
// complete member and close the surrounding expression and blocks so it can
// recover the enclosing declarations even while the user is still typing.
fn member_tree(source: &str, at: usize, tokens: &[&str]) -> Option<Vec<Stmt>> {
    if let Ok(tree) = syntax::parse(source) {
        return Some(tree);
    }
    // Preserve later imports for the lock check when just a name is missing.
    if at < source.len() {
        let mut filled = source.to_owned();
        filled.insert(at, '_');
        if let Ok(tree) = syntax::parse(&filled) {
            return Some(tree);
        }
    }
    let hole = match tokens {
        [.., "let" | "var" | "const", _, ":", _, "."] | [.., "let" | "var" | "const", _, ":"] => {
            "_ = null"
        }
        [.., ")", "->"] => "_",
        [.., "->"] => "_()",
        _ => "_",
    };
    recover(&source[..at], tokens, hole)
}

fn recover(prefix: &str, tokens: &[&str], hole: &str) -> Option<Vec<Stmt>> {
    let mut close = Vec::new();
    for &token in tokens {
        match token {
            "(" => close.push(')'),
            "[" => close.push(']'),
            "{" => close.push('}'),
            ")" | "]" | "}" => {
                close.pop()?;
            }
            _ => {}
        }
    }
    let mut recovered = prefix.to_owned();
    recovered.push_str(hole);
    recovered.extend(close.into_iter().rev());
    syntax::parse(&recovered).ok().or_else(|| {
        // A condition or iterable can still be missing its block.
        recovered.insert_str(recovered.trim_end_matches('}').len(), " {}");
        syntax::parse(&recovered).ok()
    })
}

#[derive(Clone, Copy)]
enum Binding<'a> {
    // Optional parameters and choices can be nullable without a written '?'.
    Typed(&'a str, bool),
    // Look up just the selected binding's result in its defining module.
    Call(&'a E),
    Block(&'a E, bool),
}
type Scope<'a> = HashMap<&'a str, Binding<'a>>;

enum Site<'a> {
    Kind(&'a str, Option<&'a Refinement>),
    Fields(&'a [(String, String)]),
    Annotation,
    Call(&'a E),
}

// A scoped call can occur anywhere an expression can. Follow the parsed
// path, so a nested call, a map and a handler have distinct completion sites.
fn enclosing_call<'a>(e: &'a Expr, at: usize) -> Option<&'a E> {
    if !(e.start..e.end).contains(&at) {
        return None;
    }
    let visit = |item| enclosing_call(item, at);
    let arg = |arg: &'a syntax::Arg| enclosing_call(&arg.value, at);
    match &e.kind {
        E::Scope(_, args, children) => args
            .iter()
            .find_map(arg)
            .or_else(|| children.iter().flat_map(|c| &c.args).find_map(arg))
            .or(Some(&e.kind)),
        E::Call(target, args) | E::Method(target, _, args) => visit(target)
            .or_else(|| args.iter().find_map(arg))
            .or(Some(&e.kind)),
        E::List(items) | E::Interpolate(items) => items.iter().find_map(visit),
        E::Map(items) => items.iter().find_map(|(_, item)| visit(item)),
        E::Unary(_, item) | E::Property(item, ..) => visit(item),
        E::Binary(left, _, right) | E::Index(left, right) => visit(left).or_else(|| visit(right)),
        E::Ternary(test, yes, no) => visit(test).or_else(|| visit(yes)).or_else(|| visit(no)),
        _ => None,
    }
}

fn literal_type<'a>(value: &E, fence: &impl Fn(&str) -> &'a str) -> &'a str {
    match value {
        E::Bool(_) => "bool",
        E::Int(_) => "int",
        E::Float(_) => "float",
        E::Str(_) | E::Interpolate(_) => "string",
        E::Fence { label, .. } => fence(label),
        E::Money(_) => "money",
        E::Duration(_) => "duration",
        E::Handle(_) => "handle",
        E::List(_) => "list",
        E::Map(_) => "map",
        _ => "any",
    }
}

fn declaration<'a>(
    decls: &'a [Stmt],
    graph: Option<&'a [Module]>,
    owner: usize,
    ty: &str,
) -> Option<&'a Refinement> {
    if let Some(graph) = graph {
        return compiler::declaration(graph, owner, ty).filter(|d| owner == 0 || d.export);
    }
    // Single buffers and failed imports can still use local declarations.
    decls.iter().find_map(|stmt| match &stmt.kind {
        S::Type(d) if d.name == ty => Some(d),
        _ => None,
    })
}

// A colon can introduce a type, map value, alternative or named argument.
// Only classify annotations from the enclosing parsed declaration.
fn completion_site<'a>(
    decls: &'a [Stmt],
    at: usize,
    member: Option<(&str, &str)>,
    graph: Option<&'a [Module]>,
) -> Option<Site<'a>> {
    let fence = |label: &str| {
        if !decls
            .iter()
            .any(|s| matches!(&s.kind, S::Import { alias, .. } if alias == label))
        {
            return "string";
        }
        graph
            .and_then(|g| compiler::docblock_result(g, 0, label))
            .unwrap_or("any")
    };
    // Follow only the path to the caret. Unknown values must still shadow
    // outer names. An initializer sees the previous binding, if any.
    let mut bindings = Scope::new();
    let mut block = decls;
    loop {
        let (before, rest) = block.split_at(block.partition_point(|s| s.end <= at));
        for stmt in before {
            if let S::Bind {
                name, ty, value, ..
            } = &stmt.kind
            {
                let binding = match (ty, &value.kind) {
                    (Some(ty), _) => Binding::Typed(ty, false),
                    (_, E::Name(n)) => bindings
                        .get(n.as_str())
                        .copied()
                        .unwrap_or(Binding::Typed("any", false)),
                    (_, E::Call(target, _)) => Binding::Call(&target.kind),
                    (_, E::Scope(target, _, children)) => Binding::Block(
                        &target.kind,
                        children.iter().any(|child| child.body.is_some()),
                    ),
                    (_, literal) => Binding::Typed(literal_type(literal, &fence), false),
                };
                bindings.insert(name, binding);
            }
        }
        let contains = |body: &[Stmt]| {
            body.first().is_some_and(|s| s.start <= at) && body.last().is_some_and(|s| at < s.end)
        };
        let current = &rest.first()?.kind;
        block = match current {
            S::Fn(f) if contains(&f.body) => {
                bindings.clear(); // Functions do not capture top-level bindings.
                for p in &f.params {
                    let nullable = p.group.is_some() || p.optional && p.default.is_none();
                    bindings.insert(&p.name, Binding::Typed(&p.ty, nullable));
                }
                &f.body
            }
            S::Fn(f)
                if !f.params.iter().any(|p| {
                    p.default
                        .as_ref()
                        .is_some_and(|v| v.start <= at && at < v.end)
                }) =>
            {
                return Some(Site::Annotation);
            }
            S::Type(d) if d.base == "interface" => return Some(Site::Annotation),
            S::Bind { value, .. } | S::Constant { value, .. } if at < value.start => {
                return Some(Site::Annotation);
            }
            S::Fn(_) | S::Type(_) | S::Constant { .. } | S::Import { .. } => return None,
            S::If(_, yes, _) if contains(yes) => yes,
            S::If(_, _, no) if contains(no) => no,
            S::While(_, body) if contains(body) => body,
            S::For(name, items, body) if contains(body) => {
                let range = matches!(&items.kind, E::Binary(_, op, _) if matches!(op.as_str(), ".." | "..="));
                bindings.insert(
                    name,
                    Binding::Typed(if range { "int" } else { "any" }, false),
                );
                body
            }
            _ => {
                let call = match current {
                    S::Bind { value, .. }
                    | S::Assign { value, .. }
                    | S::If(value, ..)
                    | S::While(value, _)
                    | S::For(_, value, _)
                    | S::Expr(value)
                    | S::Echo(value)
                    | S::Return(Some(value)) => enclosing_call(value, at),
                    _ => None,
                };
                if let Some(E::Scope(_, _, children)) = call
                    && let Some(handler) = children
                        .iter()
                        .filter_map(|c| c.body.as_deref())
                        .find(|body| contains(body))
                {
                    handler
                } else if member.is_none() {
                    return call.map(Site::Call);
                } else {
                    break;
                }
            }
        };
    }
    let (var, op) = member?;
    let Some(&binding) = bindings.get(var) else {
        // A single literal token can also be the receiver. Let the parser
        // recognise it so quoted text, numbers and handles agree with locals.
        let parsed = syntax::parse(var).ok()?;
        let S::Expr(value) = &parsed.first()?.kind else {
            return None;
        };
        return (!matches!(value.kind, E::Name(_)))
            .then(|| Site::Kind(literal_type(&value.kind, &fence), None));
    };
    let (ty, nullable, owner) = match binding {
        Binding::Typed(ty, nullable) => (ty, nullable, 0),
        Binding::Block(target, handles) => {
            let E::Name(alias) = target else { return None };
            let graph = graph?;
            let owner = *graph[0].imports.get(alias)?;
            let name = if handles { "finish" } else { "block" };
            let block = functions(&graph[owner].stmts, true).find(|f| f.name == name)?;
            (block.result.as_deref()?, false, owner)
        }
        Binding::Call(target) => {
            let (owner, stmts, name) = match target {
                E::Name(name) => (0, decls, name),
                E::Property(alias, name, false) => {
                    let E::Name(alias) = &alias.kind else {
                        return None;
                    };
                    let graph = graph?;
                    let owner = *graph[0].imports.get(alias)?;
                    (owner, graph[owner].stmts.as_slice(), name)
                }
                _ => return None,
            };
            let f = functions(stmts, owner != 0).find(|f| f.name == *name)?;
            (f.result.as_deref()?, false, owner)
        }
    };
    if op == "." && (nullable || ty.ends_with('?')) {
        return None;
    }
    if op == "->" && ty.trim_end_matches('?').ends_with("[]") {
        return Some(Site::Kind(ty.trim_end_matches('?'), None));
    }
    let kind = compiler::receiver(ty);
    let Some(rule) = declaration(decls, graph, owner, kind) else {
        return Some(Site::Kind(kind, None));
    };
    Some(match rule.base.as_str() {
        "interface" if op != "->" => Site::Fields(&rule.members),
        "interface" => Site::Kind("map", Some(rule)),
        "enum" => Site::Kind("string", Some(rule)),
        base => Site::Kind(base, Some(rule)),
    })
}

fn functions(stmts: &[Stmt], public: bool) -> impl Iterator<Item = &syntax::Function> {
    stmts.iter().filter_map(move |stmt| match &stmt.kind {
        S::Fn(f) if !public || f.export => Some(f),
        _ => None,
    })
}

// Isolated LSP buffers never open files. A project completion must honour
// locks even when the caret is inside a partially written call.
fn project(path: &Path, decls: &[Stmt], dev: bool) -> Option<Vec<Module>> {
    if path.as_os_str().is_empty() || !decls.iter().any(|s| matches!(&s.kind, S::Import { .. })) {
        return None;
    }
    let graph = modules::load_with(path, Some(decls.to_vec()), dev).ok()?;
    modules::lock(&graph, false, false).ok()?;
    compiler::signatures(&graph).ok()?;
    Some(graph)
}

fn extensions<'a>(
    graph: &'a [Module],
    kind: &str,
    rule: Option<&Refinement>,
) -> BTreeMap<&'a str, Extension<'a>> {
    let exports = graph[0].imports.iter().flat_map(|(alias, &owner)| {
        functions(&graph[owner].stmts, true).map(move |f| (alias.as_str(), owner, f))
    });
    compiler::extensions(graph, kind, rule, exports)
}

// Only collect arguments at this call's nesting level.
fn call_args<'a>(tokens: &'a [&'a str]) -> Option<(usize, Vec<&'a [&'a str]>)> {
    let mut depth = 0;
    let mut end = tokens.len();
    let mut args = vec![];
    for (i, token) in tokens.iter().enumerate().rev() {
        match *token {
            ")" | "]" | "}" => depth += 1,
            "(" | "{" if depth == 0 => {
                if i + 1 < end {
                    args.push(&tokens[i + 1..end]);
                }
                args.reverse();
                return Some((i, args));
            }
            "(" | "[" | "{" if depth > 0 => depth -= 1,
            "[" => return None,
            "," if depth == 0 => {
                if i + 1 < end {
                    args.push(&tokens[i + 1..end])
                }
                end = i;
            }
            _ => {}
        }
    }
    None
}

enum BlockSite<'a> {
    Header,
    Fields,
    Members(&'a [syntax::Child]),
    Child(&'a str),
}

fn block_site(tree: &[Stmt], start: usize, body: bool) -> Option<(&str, BlockSite<'_>)> {
    let Site::Call(call) = completion_site(tree, start, None, None)? else {
        return None;
    };
    match call {
        E::Scope(target, _, children) => {
            let E::Name(alias) = &target.kind else {
                return None;
            };
            let site = if body {
                BlockSite::Members(children)
            } else if let Some(child) = children.iter().find(|c| (c.start..c.end).contains(&start))
            {
                BlockSite::Child(&child.name)
            } else {
                BlockSite::Header
            };
            Some((alias, site))
        }
        E::Call(target, _) => match &target.kind {
            E::Property(receiver, name, false) if receiver.end == target.end && name == "block" => {
                let E::Name(alias) = &receiver.kind else {
                    return None;
                };
                Some((
                    alias,
                    if body {
                        BlockSite::Fields
                    } else {
                        BlockSite::Header
                    },
                ))
            }
            // The opening brace may not have been typed yet.
            E::Name(alias) if !body => Some((alias, BlockSite::Header)),
            _ => None,
        },
        _ => None,
    }
}

pub fn complete(path: &Path, s: &str, pos: usize, dev: bool) -> crate::Result<Value> {
    complete_with(s, pos, |tree| project(path, tree, dev))
}

pub(crate) fn complete_with(
    s: &str,
    pos: usize,
    project: impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> crate::Result<Value> {
    let prefix = s.get(..pos).ok_or_else(crate::usage)?;
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let start = prefix.trim_end_matches(word).len();
    let end = s.len() - s[pos..].trim_start_matches(word).len();
    let needle = &s[start..pos];
    let after = s[end..].trim_start();
    let empty = json!({"items":[],"start":start,"end":end});
    let Some((decls, mut tokens)) = syntax::cursor(&prefix[..start]) else {
        return Ok(empty);
    };
    if let Some(answer) = crate::frontend::complete(s, pos)
        && !answer["items"].as_array().unwrap().is_empty()
    {
        return Ok(answer);
    }
    let mut items = Vec::new();
    let mut offer = |name: &str, suffix: &str| {
        if name.starts_with(needle) {
            let insertion = format!("{name}{suffix}");
            if !items.contains(&insertion) {
                items.push(insertion);
            }
        }
    };
    let parens = if after.starts_with('(') { "" } else { "()" };
    if matches!(tokens.as_slice(), [.., ":"] | [.., ")", "->"]) {
        let Some(tree) = member_tree(s, start, &tokens) else {
            return Ok(empty);
        };
        if !matches!(
            completion_site(&tree, start, None, None),
            Some(Site::Annotation)
        ) {
            return Ok(empty);
        }
        let dotted = after.starts_with('.');
        if !dotted {
            for stmt in &tree {
                if let S::Type(d) = &stmt.kind {
                    offer(&d.name, "");
                }
            }
        }
        if let Some(graph) = project(&tree) {
            for (alias, &owner) in &graph[0].imports {
                if graph[owner]
                    .stmts
                    .iter()
                    .any(|s| matches!(&s.kind, S::Type(d) if d.export))
                {
                    offer(alias, if dotted { "" } else { "." });
                }
            }
        }
    } else if let [.., receiver, op @ ("." | "?." | "->")] = tokens.as_slice() {
        let Some(tree) = member_tree(s, start, &tokens) else {
            return Ok(empty);
        };
        let graph = project(&tree);
        let target = match tokens.as_slice() {
            [.., "." | "?." | "->", _, ".", _, "."] => return Ok(empty),
            [.., alias, ".", name, "."] => {
                let Some(d) = declaration(&tree, graph.as_deref(), 0, &format!("{alias}.{name}"))
                    .filter(|d| d.base == "enum")
                else {
                    return Ok(empty);
                };
                Some(Site::Fields(&d.members))
            }
            [.., ")", "->", _, "."] => Some(Site::Annotation),
            [.., "." | "?." | "->", _, _] => return Ok(empty),
            _ => completion_site(&tree, start, Some((receiver, op)), graph.as_deref()),
        };
        match target {
            Some(Site::Kind(kind, rule)) if *op == "->" => {
                let methods = graph
                    .as_deref()
                    .map(|g| extensions(g, kind, rule))
                    .unwrap_or_default();
                for (recv, n, _, _) in crate::domain::methods() {
                    if compiler::accepts_receiver(recv, kind) && !methods.contains_key(n) {
                        offer(n, parens)
                    }
                }
                for (name, method) in methods {
                    if matches!(method, Extension::Export(..)) {
                        offer(name, parens)
                    }
                }
            }
            Some(Site::Kind(kind, _)) => {
                for &(recv, n, _) in FIELDS {
                    if recv == kind {
                        offer(n, "")
                    }
                }
            }
            Some(Site::Fields(fields)) => {
                for (name, _) in fields {
                    offer(name, "")
                }
            }
            target if *op == "." => {
                let annotation = matches!(target, Some(Site::Annotation));
                if let Some(g) = graph.as_deref()
                    && let Some(&owner) = g[0].imports.get(*receiver)
                {
                    for stmt in &g[owner].stmts {
                        match &stmt.kind {
                            S::Type(d) if d.export && (annotation || d.base == "enum") => {
                                offer(&d.name, "")
                            }
                            S::Fn(f) if f.export && !annotation => offer(&f.name, parens),
                            S::Constant { name, .. } if !annotation => offer(name, ""),
                            _ => {}
                        }
                    }
                } else if !annotation
                    && let Some(d) = declaration(&tree, graph.as_deref(), 0, receiver)
                    && d.base == "enum"
                {
                    for (name, _) in &d.members {
                        offer(name, "")
                    }
                }
            }
            _ => {}
        }
    } else {
        let negated = tokens.last() == Some(&"not");
        if negated {
            tokens.pop();
        }
        let sibling = matches!(tokens.last(), Some(&")" | &"}" | &";"));
        if !sibling && !matches!(tokens.last(), Some(&"(" | &"{" | &",")) {
            return Ok(empty);
        }
        let Some((at, mut args)) = call_args(&tokens) else {
            return Ok(empty);
        };
        let block = tokens[at] == "{";
        if block && negated || sibling && !block {
            return Ok(empty);
        }
        let target = &tokens[..at];
        let graph;
        let mut members = None;
        let params = match target {
            [.., "." | "?." | "->", _] if block => return Ok(empty),
            [.., "." | "?." | "->", _, "->", _] => return Ok(empty),
            [.., receiver, "->", name] => {
                let Some(tree) = member_tree(s, start, &tokens) else {
                    return Ok(empty);
                };
                let Some(g) = project(&tree) else {
                    return Ok(empty);
                };
                graph = g;
                let Some(Site::Kind(kind, rule)) =
                    completion_site(&tree, start, Some((receiver, "->")), Some(&graph))
                else {
                    return Ok(empty);
                };
                let Some(Extension::Export(_, _, fun)) =
                    extensions(&graph, kind, rule).remove(*name)
                else {
                    return Ok(empty);
                };
                Some(&fun.params[1..])
            }
            [.., "->" | "?." | "fn", _] => return Ok(empty),
            [.., alias, ".", name] => {
                // A lock covers imports after the caret too. Use a recovered
                // prefix only if the complete source cannot be parsed.
                let Some(g) = project(&syntax::parse(s).unwrap_or(decls)) else {
                    return Ok(empty);
                };
                graph = g;
                let Some(&owner) = graph[0].imports.get(*alias) else {
                    return Ok(empty);
                };
                functions(&graph[owner].stmts, true)
                    .find(|f| f.name == *name)
                    .map(|f| f.params.as_slice())
            }
            [.., name] => {
                // Ask the parser which block owns the caret. Preserve later
                // imports for the lock check whenever the full buffer parses.
                let hole = if sibling {
                    "_()"
                } else if block {
                    "_: null"
                } else {
                    "_"
                };
                let tree = syntax::parse(s)
                    .ok()
                    .or_else(|| recover(&s[..start], &tokens, hole));
                let site = tree.as_deref().and_then(|t| block_site(t, start, block));
                let local = functions(&decls, false).find(|f| f.name == *name);
                if !block && local.is_some() && !matches!(site, Some((_, BlockSite::Child(_)))) {
                    local.map(|f| f.params.as_slice())
                } else {
                    let Some((alias, site)) = site else {
                        return Ok(empty);
                    };
                    let Some(g) = project(tree.as_deref().unwrap()) else {
                        return Ok(empty);
                    };
                    graph = g;
                    let Some(&owner) = graph[0].imports.get(alias) else {
                        return Ok(empty);
                    };
                    let library = &graph[owner].stmts;
                    let Some(init) = functions(library, true).find(|f| f.name == "block") else {
                        return Ok(empty);
                    };
                    let scoped = init
                        .result
                        .as_deref()
                        .filter(|ty| !ty.ends_with('?'))
                        .and_then(|ty| compiler::declaration(&graph, owner, ty))
                        .is_some_and(|d| d.export && d.base == "interface");
                    match site {
                        BlockSite::Header => Some(init.params.as_slice()),
                        BlockSite::Child(child) => functions(library, true)
                            .find(|f| scoped && f.name == child && compiler::scope_child(init, f))
                            .map(|f| &f.params[1..]),
                        BlockSite::Members(children) => {
                            if !scoped
                                || children.iter().any(|c| c.start < start && start < c.end)
                                || sibling
                                    && *tokens.last().unwrap() != ";"
                                    && !children
                                        .iter()
                                        .rev()
                                        .find(|c| c.end <= start)
                                        .is_some_and(|c| s[c.end..start].contains('\n'))
                            {
                                return Ok(empty);
                            }
                            members = Some((library, init));
                            Some(&[][..])
                        }
                        BlockSite::Fields => {
                            if sibling {
                                return Ok(empty);
                            }
                            if *name == ")" {
                                let Some((open, mut header)) = call_args(&target[..at - 1]) else {
                                    return Ok(empty);
                                };
                                if open == 0 || target[open - 1] != alias {
                                    return Ok(empty);
                                }
                                header.append(&mut args);
                                args = header;
                            } else if *name != alias {
                                return Ok(empty);
                            }
                            if scoped && tokens.len() == at + 1 && !after.starts_with(':') {
                                members = Some((library, init));
                            }
                            Some(init.params.as_slice())
                        }
                    }
                }
            }
            _ => return Ok(empty),
        };
        let Some(params) = params else {
            return Ok(empty);
        };
        let mut used = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let explicit = match *arg {
                [name, ":", ..] | ["not", name] => Some(*name),
                [flag] if params.iter().any(|p| p.name == *flag && p.ty == "bool") => Some(*flag),
                _ => None,
            };
            if let Some(p) = explicit
                .and_then(|n| params.iter().find(|p| p.name == n))
                .or_else(|| params.get(i))
            {
                used.push(p)
            }
        }
        for param in params {
            if used
                .iter()
                .any(|p| p.name == param.name || p.group.is_some() && param.group == p.group)
            {
                continue;
            }
            let flag = !block && param.ty == "bool";
            if !negated || flag {
                offer(
                    &param.name,
                    if flag || after.starts_with(':') {
                        ""
                    } else {
                        ": "
                    },
                )
            }
        }
        if let Some((library, init)) = members {
            for child in functions(library, true).filter(|f| compiler::scope_child(init, f)) {
                offer(&child.name, parens);
            }
        }
    }
    Ok(json!({"items":items,"start":start,"end":end}))
}
