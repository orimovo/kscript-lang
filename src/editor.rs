use crate::json::json;
#[cfg(feature = "lsp")]
use crate::modules::Member;
use crate::{
    compiler::{self, Extension},
    maps::{BTreeMap, HashMap},
    modules::{self, Module},
    syntax::{self, E, Expr, Refinement, S, Stmt},
    values::fields,
};
use serde_json::Value;
use std::path::Path;

mod asks;
#[cfg(feature = "lsp")]
mod bundles;
#[cfg(feature = "lsp")]
mod generic_blocks;
#[cfg(feature = "lsp")]
mod members;
#[cfg(feature = "lsp")]
mod models;
mod patterns;

// cursor() can only return finished top-level statements. Give the parser a
// complete member and close the surrounding expression and blocks so it can
// recover the enclosing declarations even while the user is still typing.
/// At a rule position of `type T with [base] { … }`: the base and the rule
/// names already given.
fn rule_keys<'a>(tokens: &[&'a str]) -> Option<(&'a str, Vec<&'a str>)> {
    let mut depth = 0;
    let open = tokens.iter().rposition(|t| match *t {
        "}" => {
            depth += 1;
            false
        }
        "{" if depth > 0 => {
            depth -= 1;
            false
        }
        "{" => true,
        _ => false,
    })?;
    let [.., "with", "[", base, "]"] = &tokens[..open] else {
        return None;
    };
    Some((base, tokens[open + 1..].to_vec()))
}

/// The name of the struct whose body holds the token `at`.
fn struct_around<'a>(tokens: &[&'a str], at: usize) -> Option<&'a str> {
    let mut depth = 0usize;
    let brace = tokens[..at].iter().rposition(|t| {
        match *t {
            "}" => depth += 1,
            "{" if depth == 0 => return true,
            "{" => depth -= 1,
            _ => {}
        }
        false
    })?;
    let head = tokens[..brace].iter().rposition(|t| *t == "struct")?;
    if tokens[head..brace].iter().any(|t| matches!(*t, "{" | "}")) {
        return None;
    }
    tokens.get(head + 1).copied()
}

/// The names that fit on a struct's `json field read function` line: a field
/// that JSON may show, or a function of this file that reads the struct.
fn json_line(s: &str, tokens: &[&str]) -> Option<Vec<String>> {
    let at = tokens.iter().rposition(|t| *t == "json")?;
    let reads = match &tokens[at + 1..] {
        [] => false,
        [_, "read"] => true,
        _ => return None,
    };
    let name = struct_around(tokens, at)?;
    // Fields and functions may stand below the line.
    let (_, all) = syntax::cursor(s)?;
    let mut names = vec![];
    if reads {
        for part in all.windows(9) {
            if let ["fn", function, "(", _, ":", "string", ")", ":", made] = part
                && *made == name
            {
                names.push((*function).to_owned());
            }
        }
        return Some(names);
    }
    let head = all.windows(2).position(|part| part == ["struct", name])?;
    let mut depth = 0usize;
    for (at, token) in all.iter().enumerate().skip(head) {
        match *token {
            "{" => depth += 1,
            "}" if depth <= 1 => break,
            "}" => depth -= 1,
            ":" if depth == 1 && !matches!(all.get(at + 1), Some(&("hidden" | "private"))) => {
                names.push(all[at - 1].to_owned());
            }
            _ => {}
        }
    }
    Some(names)
}

/// The struct `name` and every struct it composes.
fn composed<'a>(
    name: &str,
    find: &impl Fn(&str) -> Option<&'a Refinement>,
) -> Option<Vec<&'a Refinement>> {
    let mut structs = vec![find(name)?];
    let mut next = 0;
    while let Some(&current) = structs.get(next).filter(|_| next < 32) {
        next += 1;
        for part in current.with.iter().filter_map(|name| find(name)) {
            if !structs.iter().any(|d| std::ptr::eq(*d, part)) {
                structs.push(part);
            }
        }
    }
    Some(structs)
}

/// The words that fit after `rule` in a struct body, or anywhere inside a
/// `rule match`. `None` when the caret is elsewhere.
fn struct_rule(
    s: &str,
    tokens: &[&str],
    project: &impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<Vec<String>> {
    let at = tokens.iter().rposition(|t| *t == "rule")?;
    let last = *tokens.last()?;
    let body = &tokens[at + 1..];
    let close = body.iter().position(|t| *t == ")");
    let open = close.is_some_and(|i| body.get(i + 1) == Some(&"{"));
    if !body.is_empty()
        && (!body.starts_with(&["match", "("]) || close.is_some() && !open || body.contains(&"}"))
    {
        return None;
    }
    let around = struct_around(tokens, at)?;
    // Tokens borrow from the source, so an address gives an offset. Only what
    // is before the rule is read.
    let cut = (tokens[at].as_ptr() as usize).checked_sub(s.as_ptr() as usize)?;
    let tree = recover(s.get(..cut)?, &tokens[..at], "")?;
    let graph = project(&tree);
    let find = |name: &str| declaration(&tree, graph.as_deref(), 0, name);
    let structs = composed(around, &find)?;
    let plain = |ty: &str| {
        let ty = ty.strip_prefix("private set ").unwrap_or(ty);
        let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
        ty.trim_end_matches('?').to_owned()
    };
    let fields: Vec<(&String, String, bool)> = structs
        .iter()
        .flat_map(|d| {
            let public = d.members.iter().filter(|(n, _)| d.access(n) != Some(true));
            public.map(|(n, ty)| (n, plain(ty), ty.ends_with('?') || d.optional.contains(n)))
        })
        .collect();
    let testable = |ty: &str| {
        matches!(ty, "int" | "string" | "handle" | "bool")
            || find(ty).is_some_and(|d| matches!(d.base.as_str(), "enum" | "string" | "int"))
    };
    let all = |keep: &dyn Fn(&str, &str, bool) -> bool| -> Vec<String> {
        let kept = fields.iter().filter(|(n, ty, null)| keep(n, ty, *null));
        kept.map(|(n, ..)| (*n).clone()).collect()
    };
    let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let Some(close) = close else {
        let mut names = all(&|name, ty, _| testable(ty) && !body.contains(&name));
        if body.is_empty() {
            names.insert(0, "match".into());
        } else if !matches!(last, "(" | ",") {
            names.clear();
        }
        return Some(names);
    };
    let header = &body[2..close];
    let lines = &body[close + 2..];
    // The `[` the caret is in or that the last `]` closes, and what it follows.
    let list = lines.iter().rposition(|t| *t == "[");
    let before = |back: usize| list.and_then(|i| lines.get(i.checked_sub(back)?)).copied();
    let inside = list.is_some_and(|i| !lines[i..].contains(&"]"));
    let values = |field: Option<&str>| {
        let ty = fields.iter().find(|(n, ..)| Some(n.as_str()) == field);
        let ty = ty.map_or("", |(_, ty, _)| ty.as_str());
        match find(ty).filter(|d| d.base == "enum") {
            Some(d) => {
                let members = d.members.iter().map(|(name, _)| format!("\"{name}\""));
                members
                    .filter(|m| !inside || !lines[list.unwrap()..].contains(&m.as_str()))
                    .collect()
            }
            None if ty == "bool" => words(&["true", "false"]),
            None => vec![],
        }
    };
    let tested = lines.len().checked_sub(2).map(|i| lines[i]);
    Some(match last {
        "[" | "," if inside && before(1) == Some("=>") => {
            let given = &lines[list.unwrap()..];
            all(&|name, _, null| null && !given.contains(&name))
        }
        "[" | "," if inside => values(match before(2) {
            Some("not") => before(3),
            field => field,
        }),
        "]" if before(1) != Some("=>") => words(&["and"]),
        "{" | "," | "]" | "refuse" => words(&["where", "any"]),
        "=>" => words(&["refuse"]),
        "where" | "and" => words(header).into_iter().filter(|w| w != ",").collect(),
        "==" | "!=" => values(tested),
        "not" => words(&["in"]),
        word if header.contains(&word) && matches!(tested, Some("where" | "and")) => {
            words(&["in", "not"])
        }
        _ if tested.is_some_and(|t| matches!(t, "==" | "!=")) => words(&["and"]),
        _ => vec![],
    })
}

/// At a key position of `let x: T = { … }`, the annotated type and the keys
/// already given at that depth.
fn literal_keys<'a>(tokens: &[&'a str]) -> Option<(String, Vec<&'a str>)> {
    if !matches!(tokens.last(), Some(&("{" | ","))) {
        return None;
    }
    let mut depth = 0usize;
    let mut used = vec![];
    let mut open = None;
    for i in (0..tokens.len()).rev() {
        match tokens[i] {
            "}" | ")" | "]" => depth += 1,
            "{" | "(" | "[" if depth > 0 => depth -= 1,
            "{" => {
                open = Some(i);
                break;
            }
            "(" | "[" => return None,
            ":" if depth == 0 && i >= 2 && matches!(tokens[i - 2], "{" | ",") => {
                used.push(tokens[i - 1])
            }
            _ => {}
        }
    }
    let before = &tokens[..open?];
    let [.., "="] = before else { return None };
    let annotation = &before[..before.len() - 1];
    let colon = annotation.iter().rposition(|t| *t == ":")?;
    let ty = &annotation[colon + 1..];
    if colon < 2
        || !matches!(annotation[colon - 2], "let" | "var")
        || ty.is_empty()
        || ty.iter().any(|t| matches!(*t, "?" | "[" | "|"))
    {
        return None;
    }
    Some((ty.concat(), used))
}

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
        [.., "let" | "var" | "const", _, ":"]
        | [.., "let" | "var" | "const", _, ":", _, "."]
        | [.., "let" | "var" | "const", _, ":", _, ".", _, "."] => "_ = null",
        [.., "fn", "build", "(", _, ":"] => {
            let mut filled = source[..at].to_owned();
            filled.push_str("_) {} }");
            return syntax::parse(&filled).ok();
        }
        [.., ")", "->"] => {
            return recover(&source[..at], tokens, "_()")
                .or_else(|| recover(&source[..at], tokens, "_"));
        }
        [.., "->"] => "_()",
        _ => "_",
    };
    recover(&source[..at], tokens, hole)
}

/// Whether the caret sits inside the type arguments of a written type, as in
/// `let page: Page<` or `fn f(): list<Page<Issue, `.
fn generic_arguments(tokens: &[&str]) -> bool {
    let word = |t: &str| t.chars().all(|c| c.is_alphanumeric() || c == '_');
    let mut depth = 0;
    for (at, &token) in tokens.iter().enumerate().rev() {
        match token {
            ">" => depth += 1,
            "<" if depth > 0 => depth -= 1,
            "<" => {
                let Some(name) = at.checked_sub(1).map(|i| tokens[i]) else {
                    return false;
                };
                if !name.starts_with(char::is_uppercase) {
                    return false;
                }
                let before = tokens[..at - 1]
                    .iter()
                    .rposition(|t| !word(t) && *t != ".")
                    .map(|i| tokens[i]);
                return matches!(before, Some(":" | "->" | "<"));
            }
            "," | "." => {}
            t if word(t) => {}
            _ => return false,
        }
    }
    false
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
    // A type written in the given module, as a `fn(..)` signature does.
    Of(&'a str, usize),
    // The entry map of a `parallel` block, whose names are the result's fields.
    Entries(&'a E),
}
type Scope<'a> = HashMap<&'a str, Binding<'a>>;

enum Site<'a> {
    Kind(&'a str, Option<&'a Refinement>),
    Fields(&'a Refinement),
    Entries(&'a E),
    Annotation,
    Call(&'a E, Scope<'a>),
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
        E::Call(target, args) | E::Method(target, _, args, _) => visit(target)
            .or_else(|| args.iter().find_map(arg))
            .or(Some(&e.kind)),
        E::List(items) | E::Interpolate(items) | E::Either(items) => items.iter().find_map(visit),
        E::Block(stmts) => stmts.iter().find_map(|stmt| match &stmt.kind {
            S::Bind { value, .. }
            | S::Assign { value, .. }
            | S::Expr(value)
            | S::Echo(value)
            | S::Return(Some(value)) => visit(value),
            _ => None,
        }),
        E::Map(items, _) => items.iter().find_map(|(_, item)| visit(item)),
        E::Throw(Some(item))
        | E::Unary(_, item)
        | E::Property(item, ..)
        | E::Parallel(item)
        | E::Spawn(item)
        | E::Await(item) => visit(item),
        E::Catch(left, _, right) => visit(left).or_else(|| visit(right)),
        E::Match(input, cases, fallback) => visit(input)
            .or_else(|| {
                cases
                    .iter()
                    .find_map(|(a, b)| visit(a).or_else(|| visit(b)))
            })
            .or_else(|| fallback.as_ref().and_then(|(_, fallback)| visit(fallback))),
        E::Binary(left, _, right) | E::Index(left, right) | E::Safe(left, right) => {
            visit(left).or_else(|| visit(right))
        }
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
        E::Fence { shape: Some(_), .. } => "any",
        E::Fence { label, .. } => fence(label),
        E::Money(_) => "money",
        E::Duration(_) => "duration",
        E::Handle(_) => "handle",
        E::Regex(_) => "regex",
        E::List(_) => "list",
        E::Map(..) | E::Parallel(_) => "map",
        _ => "any",
    }
}

// Whether the edited file itself holds this declaration.
fn declared_here(decls: &[Stmt], rule: &Refinement) -> bool {
    decls
        .iter()
        .any(|s| matches!(&s.kind, S::Type(d) if d.name == rule.name && d.spans == rule.spans && d.members == rule.members))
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
    // `Page<Issue>` names the declaration `Page`.
    let ty = ty.split_once('<').map_or(ty, |(head, _)| head);
    decls.iter().find_map(|stmt| match &stmt.kind {
        S::Type(d) if d.name == ty => Some(d),
        _ => None,
    })
}

/// The `Name` of each nested struct `ty.Name`, where `ty` is written `Outer` or
/// `alias.Outer`.
fn nested_structs<'a>(decls: &'a [Stmt], graph: Option<&'a [Module]>, ty: &str) -> Vec<&'a str> {
    let Some(outer) = declaration(decls, graph, 0, ty).filter(|d| d.base == "interface") else {
        return vec![];
    };
    let holds = |stmts: &[Stmt]| {
        stmts
            .iter()
            .any(|s| matches!(&s.kind, S::Type(d) if std::ptr::eq(d, outer)))
    };
    let mut files = graph.into_iter().flatten().map(|m| m.stmts.as_slice());
    let stmts = files.find(|stmts| holds(stmts)).unwrap_or(decls);
    let nested = stmts.iter().filter_map(|s| match &s.kind {
        S::Type(d) if d.base == "interface" => {
            let name = d.name.strip_prefix(outer.name.as_str())?;
            let name = name.strip_prefix('.').filter(|n| !n.contains(['#', '.']))?;
            // The patch a component's methods return is not a struct to write.
            let part = |s: &Stmt| {
                matches!(&s.kind, S::Fn(f) if f.name.strip_prefix(outer.name.as_str())
                    .is_some_and(|rest| rest.starts_with(".@")))
            };
            (name != "Patch" || !stmts.iter().any(part)).then_some(name)
        }
        _ => None,
    });
    nested.collect()
}

/// The enum `alias.Outer.Name`.
fn outer_enum<'a>(
    decls: &'a [Stmt],
    graph: Option<&'a [Module]>,
    alias: &str,
    outer: &str,
    name: &str,
) -> Option<&'a Refinement> {
    graph?.first()?.imports.get(alias)?;
    let ty = format!("{alias}.{outer}.{name}");
    declaration(decls, graph, 0, &ty).filter(|d| d.base == "enum")
}

/// What follows `Card.` for a component `ty`, written `Card` or `alias.Card`:
/// its methods, and `Action`. Settings `App.` have their fields. The flag says
/// that the name is called.
fn component_members<'a>(
    decls: &'a [Stmt],
    graph: Option<&'a [Module]>,
    ty: &str,
) -> Vec<(&'a str, bool)> {
    let (Some(outer), Some(graph)) = (declaration(decls, graph, 0, ty), graph) else {
        return vec![];
    };
    let Some(home) = graph.iter().position(|m| {
        m.stmts
            .iter()
            .any(|s| matches!(&s.kind, S::Type(d) if std::ptr::eq(d, outer)))
    }) else {
        return vec![];
    };
    let member = |name: &'a str| {
        let name = name.strip_prefix(outer.name.as_str())?.strip_prefix('.')?;
        (!name.contains(['#', '@', '.'])).then_some(name)
    };
    let shared = |export: bool| home == 0 || export;
    #[cfg(feature = "host")]
    if shared(outer.export) && compiler::is_settings(graph, home, &outer.name) {
        let fields = outer.members.iter();
        return fields.map(|(name, _)| (name.as_str(), false)).collect();
    }
    graph[home]
        .stmts
        .iter()
        .filter_map(|s| match &s.kind {
            S::Fn(f) if shared(f.export) => Some((member(&f.name)?, true)),
            S::Type(d) if d.base == "enum" && shared(d.export) => {
                let name = member(&d.name)?;
                matches!(name, "Action" | "Field").then_some((name, false))
            }
            _ => None,
        })
        .collect()
}

// Whether the tokens end where a union names its next struct.
fn union_members(tokens: &[&str]) -> bool {
    matches!(tokens.last(), Some(&("=" | "|")))
        && tokens
            .iter()
            .rposition(|t| *t == "=")
            .is_some_and(|at| at >= 2 && tokens[at - 2] == "type")
}

// Where the pattern of each arm before the caret ends, in the innermost match.
fn arm_ends(tokens: &[&str]) -> Vec<usize> {
    let mut depth = 0i32;
    let mut ends = vec![];
    for (at, token) in tokens.iter().enumerate().rev() {
        match *token {
            "}" | ")" | "]" => depth += 1,
            "{" | "(" | "[" if depth == 0 => break,
            "{" | "(" | "[" => depth -= 1,
            "=>" if depth == 0 && at > 0 => ends.push(at),
            _ => {}
        }
    }
    ends
}

// A colon can introduce a type, map value, alternative or named argument.
// Only classify annotations from the enclosing parsed declaration.
fn completion_site<'a>(
    decls: &'a [Stmt],
    at: usize,
    member: Option<(&str, &str)>,
    graph: Option<&'a [Module]>,
) -> Option<Site<'a>> {
    site_at(decls, at, member, graph, false)
}

fn site_at<'a>(
    decls: &'a [Stmt],
    at: usize,
    member: Option<(&str, &str)>,
    graph: Option<&'a [Module]>,
    outer_scope: bool,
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
    let mut chain = Vec::new();
    let mut member = member;
    loop {
        // Not a binary search: the parser adds the types it makes, such as the
        // one of a `set<int>`, after the statements that are in order.
        let split = block.iter().position(|s| s.end > at);
        let (before, rest) = block.split_at(split.unwrap_or(block.len()));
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
                    (_, E::Call(target, _)) => {
                        signature_call(&target.kind, &bindings, decls, graph)
                            .unwrap_or(Binding::Call(&target.kind))
                    }
                    (_, E::Scope(target, _, children)) => Binding::Block(
                        &target.kind,
                        children.iter().any(|child| child.body.is_some()),
                    ),
                    (_, E::Parallel(map)) => Binding::Entries(&map.kind),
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
            S::AddOn(a) if a.body.as_deref().is_some_and(contains) => {
                bindings.clear();
                for p in &a.inputs {
                    bindings.insert(&p.name, Binding::Typed(&p.ty, false));
                }
                a.body.as_ref()?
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
            S::Fn(_) | S::Type(_) | S::Constant { .. } | S::Import { .. } | S::Reexport { .. } => {
                return None;
            }
            S::Try(body, _, _) if contains(body) => body,
            S::Try(_, _, cleanup) if contains(cleanup) => cleanup,
            S::Try(_, catches, _) => {
                let catch = catches.iter().find(|c| contains(&c.body))?;
                // A declared `error` gives the binding its payload fields.
                let declared = catch.kind.as_deref().filter(|kind| {
                    !kind.contains('|')
                        && declaration(decls, graph, 0, kind).is_some_and(|d| d.error)
                });
                bindings.insert(
                    &catch.name,
                    Binding::Typed(declared.unwrap_or("#exception"), false),
                );
                &catch.body
            }
            S::Lambda(_, f) if contains(&f.body) => {
                for p in &f.params {
                    bindings.insert(&p.name, Binding::Typed(&p.ty, false));
                }
                &f.body
            }
            S::If(branches, no)
                if branches.iter().any(|(_, yes)| contains(yes)) || contains(no) =>
            {
                branches
                    .iter()
                    .map(|(_, yes)| yes)
                    .find(|yes| contains(yes))
                    .unwrap_or(no)
            }
            S::While(_, body) if contains(body) => body,
            S::For(l) if contains(&l.body) => {
                let range = matches!(&l.items.kind, E::Binary(_, op, _) if matches!(op.as_str(), ".." | "..="));
                bindings.insert(
                    &l.name,
                    Binding::Typed(if range { "int" } else { "any" }, false),
                );
                if let Some(value) = &l.value {
                    bindings.insert(value, Binding::Typed("any", false));
                }
                &l.body
            }
            _ => {
                let call = match current {
                    S::If(branches, _) => branches
                        .iter()
                        .find_map(|(test, _)| enclosing_call(test, at)),
                    S::For(l) => enclosing_call(&l.items, at),
                    S::Assign { path, value, .. } => path
                        .iter()
                        .chain([value])
                        .find_map(|e| enclosing_call(e, at)),
                    S::Bind { value, .. }
                    | S::While(value, _)
                    | S::Expr(value)
                    | S::Echo(value)
                    | S::Return(Some(value)) => enclosing_call(value, at),
                    _ => None,
                };
                if !outer_scope
                    && let Some(E::Scope(target, _, children)) = call
                    && let Some(method) = children
                        .iter()
                        .filter_map(|c| c.method.as_ref())
                        .find(|m| contains(&m.body))
                {
                    bindings.insert("self", Binding::Block(&target.kind, false));
                    for p in &method.params {
                        bindings.insert(&p.name, Binding::Typed(&p.ty, false));
                    }
                    &method.body
                } else if !outer_scope
                    && let Some(E::Scope(_, args, children)) = call
                    && let Some((name, handler)) = children
                        .iter()
                        .filter_map(|c| Some((&*c.name, c.body.as_deref()?)))
                        .find(|(_, body)| contains(body))
                {
                    // A view's `let` lines read its parameters.
                    if name == "#let" {
                        view_parameters(args, children, graph, &mut bindings);
                    }
                    handler
                } else if member.is_none() {
                    return call.map(|e| Site::Call(e, bindings));
                } else if member == Some((")", "->")) {
                    let E::Method(receiver, ..) = call? else {
                        return None;
                    };
                    let mut value = &receiver.kind;
                    while let E::Method(base, name, _, _) = value {
                        chain.push(name.as_str());
                        value = &base.kind;
                    }
                    let E::Name(name) = value else { return None };
                    member = Some((name, "->"));
                    break;
                } else {
                    lambda_parameters(&rest[0], at, &mut bindings, decls, graph);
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
    let (mut ty, nullable, mut owner) = match binding {
        Binding::Typed(ty, nullable) => (ty, nullable, 0),
        Binding::Of(ty, owner) => (ty, false, owner),
        Binding::Entries(map) => {
            return Some(match op {
                "->" => Site::Kind("map", None),
                _ => Site::Entries(map),
            });
        }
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
                E::Name(name) => match graph.and_then(|g| listed_owner(g, name)) {
                    Some(owner) => (owner, graph?[owner].stmts.as_slice(), name),
                    None => (0, decls, name),
                },
                E::Property(alias, name, false, _) => {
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
    for name in chain.into_iter().rev() {
        let graph = graph?;
        let rule = declaration(decls, Some(graph), owner, compiler::receiver(ty))?;
        let Extension::Export(_, module, method) =
            extensions(graph, "map", Some(rule)).remove(name)?
        else {
            return None;
        };
        ty = method.result.as_deref()?;
        owner = module;
    }
    if op == "." && (nullable || ty.ends_with('?')) {
        return None;
    }
    if op == "->" && ty.trim_end_matches('?').ends_with("[]") {
        return Some(Site::Kind(ty.trim_end_matches('?'), None));
    }
    let kind = compiler::receiver(ty);
    let Some(rule) = declaration(decls, graph, owner, kind) else {
        return Some(Site::Kind(
            if kind == "#exception" && op == "->" {
                "map"
            } else {
                kind
            },
            None,
        ));
    };
    Some(match rule.base.as_str() {
        "interface" if op != "->" => Site::Fields(rule),
        "interface" => Site::Kind("map", Some(rule)),
        "enum" => Site::Kind("string", Some(rule)),
        base => Site::Kind(base, Some(rule)),
    })
}

// The type of a binding and the module that wrote it.
fn written<'a>(binding: Binding<'a>) -> Option<(&'a str, usize)> {
    match binding {
        Binding::Typed(ty, _) => Some((ty, 0)),
        Binding::Of(ty, owner) => Some((ty, owner)),
        _ => None,
    }
}

// `?` left the type of a parameter for a hidden child, see `view_params`.
fn view_parameters<'a>(
    args: &'a [syntax::Arg],
    children: &'a [syntax::Child],
    graph: Option<&'a [Module]>,
    bindings: &mut Scope<'a>,
) {
    let optional = children.iter().find(|c| c.name == "#optional");
    for arg in args {
        let Some(name) = arg.label.as_deref() else {
            continue;
        };
        let binding = match &arg.value.kind {
            E::Name(ty) => {
                let same = |a: &syntax::Arg| a.label.as_deref() == Some(name);
                Binding::Typed(ty, optional.is_some_and(|c| c.args.iter().any(same)))
            }
            E::Property(base, ty, ..) => {
                let owner = match (&base.kind, graph.and_then(|g| g.first())) {
                    (E::Name(alias), Some(module)) => module.imports.get(alias),
                    _ => None,
                };
                owner.map_or(Binding::Typed("any", false), |&at| Binding::Of(ty, at))
            }
            _ => Binding::Typed("any", false),
        };
        bindings.insert(name, binding);
    }
}

// The result of calling a typed function binding or record field.
fn signature_call<'a>(
    target: &'a E,
    bindings: &Scope<'a>,
    decls: &'a [Stmt],
    graph: Option<&'a [Module]>,
) -> Option<Binding<'a>> {
    let (ty, owner) = match target {
        E::Name(name) => written(*bindings.get(name.as_str())?)?,
        E::Property(base, field, false, _) => {
            let E::Name(base) = &base.kind else {
                return None;
            };
            let (record, owner) = written(*bindings.get(base.as_str())?)?;
            let rule = declaration(decls, graph, owner, compiler::receiver(record))?;
            let owner = graph
                .and_then(|g| {
                    g.iter().position(|m| {
                        m.stmts
                            .iter()
                            .any(|s| matches!(&s.kind, S::Type(d) if std::ptr::eq(d, rule)))
                    })
                })
                .unwrap_or(owner);
            let (_, ty) = rule.members.iter().find(|(name, _)| name == field)?;
            (ty.as_str(), owner)
        }
        _ => return None,
    };
    let (_, result) = syntax::signature_types(ty)?;
    Some(Binding::Of(result, owner))
}

// Bring the parameters of each `fn` expression around the caret into scope.
// One without a written type takes it from the `fn(..)` slot it fills.
fn lambda_parameters<'a>(
    stmt: &'a Stmt,
    at: usize,
    bindings: &mut Scope<'a>,
    decls: &'a [Stmt],
    graph: Option<&'a [Module]>,
) {
    let mut items = vec![];
    crate::naming::visit(std::slice::from_ref(stmt), &mut |item| items.push(item));
    let mut slots: Vec<(&'a Expr, &'a str, usize)> = vec![];
    if let S::Bind {
        ty: Some(ty),
        value,
        ..
    } = &stmt.kind
    {
        slots.push((value, ty, 0));
    }
    for item in items {
        let crate::naming::Item::Expr(e) = item else {
            continue;
        };
        if let E::Call(target, args) = &e.kind {
            for (i, arg) in args.iter().enumerate() {
                if let Some((ty, owner)) = slot_type(
                    &target.kind,
                    i,
                    arg.label.as_deref(),
                    bindings,
                    decls,
                    graph,
                ) {
                    slots.push((&arg.value, ty, owner));
                }
            }
        }
        let E::Fn(f) = &e.kind else { continue };
        if !(e.start <= at && at <= e.end) {
            continue;
        }
        let slot = slots
            .iter()
            .find(|(value, ..)| std::ptr::eq(*value, e))
            .and_then(|&(_, ty, owner)| Some((syntax::signature_types(ty)?.0, owner)));
        for (i, p) in f.params.iter().enumerate() {
            let binding = match &slot {
                Some((types, owner)) if p.ty == "any" && i < types.len() => {
                    Binding::Of(types[i], *owner)
                }
                _ => Binding::Typed(&p.ty, false),
            };
            bindings.insert(&p.name, binding);
        }
    }
}

// The declared type of a call's argument, with the module that wrote it.
fn slot_type<'a>(
    target: &'a E,
    index: usize,
    label: Option<&str>,
    bindings: &Scope<'a>,
    decls: &'a [Stmt],
    graph: Option<&'a [Module]>,
) -> Option<(&'a str, usize)> {
    let (owner, name) = match target {
        E::Name(name) => {
            if let Some(&binding) = bindings.get(name.as_str()) {
                let (ty, owner) = written(binding)?;
                return Some((*syntax::signature_types(ty)?.0.get(index)?, owner));
            }
            let listed = graph.and_then(|g| listed_owner(g, name));
            (listed.unwrap_or(0), name)
        }
        E::Property(alias, name, false, _) => {
            let E::Name(alias) = &alias.kind else {
                return None;
            };
            (*graph?[0].imports.get(alias)?, name)
        }
        _ => return None,
    };
    let stmts = match owner {
        0 => decls,
        _ => graph?[owner].stmts.as_slice(),
    };
    if let Some(f) = functions(stmts, owner != 0).find(|f| f.name == *name) {
        let param = match label {
            Some(label) => f.params.iter().find(|p| p.name == label)?,
            None => f.params.get(index)?,
        };
        return Some((&param.ty, owner));
    }
    let rule = declaration(decls, graph, owner, name)?;
    let (_, ty) = rule
        .members
        .iter()
        .find(|(n, _)| Some(n.as_str()) == label)?;
    Some((ty, owner))
}

// The module a listed name of the edited file comes from.
fn listed_owner(graph: &[Module], name: &str) -> Option<usize> {
    let entry = graph.first()?;
    entry.imports.get(entry.named.get(name)?).copied()
}

fn listed_alias<'a>(decls: &'a [Stmt], name: &str) -> Option<&'a str> {
    decls.iter().find_map(|stmt| match &stmt.kind {
        S::Import { alias, names, .. } if names.iter().any(|(n, ..)| n == name) => {
            Some(alias.as_str())
        }
        _ => None,
    })
}

type Names = Vec<(String, &'static str)>;

/// The `throw Name` whose payload holds the caret: the error, its import's
/// alias, the bracket the fields are written in, and whether that is the call
/// form `throw Name(…)`.
fn thrown_payload<'a>(tokens: &[&'a str]) -> Option<(&'a str, Option<&'a str>, usize, bool)> {
    let mut depth = 0usize;
    let mut open = None;
    for (at, token) in tokens.iter().enumerate().rev() {
        match *token {
            "}" | ")" | "]" => depth += 1,
            "{" | "(" | "[" if depth > 0 => depth -= 1,
            "{" | "(" => {
                open = Some(at);
                break;
            }
            "[" => return None,
            _ => {}
        }
    }
    let open = open?;
    let before = &tokens[..open];
    let throw = before.iter().rposition(|t| *t == "throw")?;
    let (name, alias, rest) = match &before[throw + 1..] {
        [alias, ".", name, rest @ ..] => (*name, Some(*alias), rest),
        [name, rest @ ..] => (*name, None, rest),
        [] => return None,
    };
    let call = tokens[open] == "(";
    // The call form follows the name. The other follows the message.
    let fits = if call {
        rest.is_empty()
    } else {
        rest.first().is_some_and(|t| *t != "(")
            && !rest.iter().any(|t| matches!(*t, "{" | "}" | ";"))
    };
    (fits && name.starts_with(char::is_uppercase)).then_some((name, alias, open, call))
}

// Positions where only a declared name can be written: a mapping, its struct
// and keys, a `->can` policy and an error after `throw` or `catch`.
fn declared_names(
    s: &str,
    start: usize,
    tokens: &[&str],
    decls: &[Stmt],
    project: &impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<Names> {
    // `alias.` narrows the names to one import.
    let (head, qualifier) = match tokens {
        [head @ .., alias, "."] if alias.starts_with(char::is_alphabetic) => (head, Some(*alias)),
        _ => (tokens, None),
    };
    #[derive(Clone, Copy)]
    enum Want<'a> {
        Mapping,
        // Also a struct that derives fields, which `toJson` can write.
        Written,
        Struct,
        Error,
        Policy(usize),
        Keys(&'a str, usize),
        // The mapping of a nested field: the struct around it and the field.
        Nested(&'a str, &'a str),
        // The payload of `throw Name`: its error, the bracket that holds the
        // fields, and whether `message` is one of them.
        Payload(&'a str, Option<&'a str>, usize, bool),
    }
    if let Some(open) = head.iter().rposition(|t| *t == "(")
        && matches!(head.last(), Some(&("(" | ",")))
        && qualifier.is_none()
        && matches!(head[..open], [.., "error", name] if name.starts_with(char::is_alphabetic))
    {
        let left = [("status", ": "), ("exposed", "")];
        let left = left
            .into_iter()
            .filter(|(word, _)| !head[open..].contains(word));
        return Some(left.map(|(word, after)| (word.to_owned(), after)).collect());
    }
    let want = match head {
        [.., ")", "->", compiler::READS_MODIFIER, "("]
        | [.., ")", "->", compiler::READS_MODIFIER, "(", "["] => Want::Mapping,
        [.., "->", "parseJson", "("] | [.., "->", "parseJson" | "toJson", "(", "["] => {
            Want::Mapping
        }
        [.., "->", "toJson", "("] => Want::Written,
        [.., "json", _, "for"] => Want::Struct,
        [.., "throw" | "catch"] => Want::Error,
        [.., "->", "can", "("] => {
            // Only a function header declares a guard.
            let open = head[..head.len() - 3]
                .iter()
                .rposition(|t| matches!(*t, "fn" | "{" | "}" | "=>" | "=" | ";"))?;
            (head[open] == "fn").then_some(Want::Policy(open))?
        }
        _ if thrown_payload(tokens).is_some() => {
            let (name, alias, open, call) = thrown_payload(tokens)?;
            let line = s[..start].trim_end_matches([' ', '\t']);
            let last = tokens.last();
            if !(matches!(last, Some(&",")) || open + 1 == tokens.len() || line.ends_with('\n')) {
                return None;
            }
            Want::Payload(name, alias, open, call)
        }
        _ => {
            let open = head.iter().rposition(|t| matches!(*t, "{" | "}"))?;
            let ty = match &head[..open] {
                [.., "json", _, "for", ty] | [.., "json", _, "for", ty, "strict"]
                    if head[open] == "{" =>
                {
                    *ty
                }
                _ => return None,
            };
            let line = s[..start].trim_end_matches([' ', '\t']);
            match &head[open..] {
                [.., field, ":"] | [.., field, ":", _, "with"] => Want::Nested(ty, field),
                [.., "{" | ","] => Want::Keys(ty, open),
                _ if line.ends_with('\n') => Want::Keys(ty, open),
                _ => return None,
            }
        }
    };
    let tree = syntax::parse(s)
        .ok()
        .or_else(|| recover(&s[..start], tokens, "_"));
    let tree = tree.as_deref().unwrap_or(decls);
    let graph = project(tree);
    if let Want::Keys(ty, open) = want {
        let rule = declaration(tree, graph.as_deref(), 0, ty).filter(|d| d.base == "interface")?;
        let used = |name: &str| head[open..].windows(2).any(|w| w == [name, ":"]);
        return Some(
            rule.members
                .iter()
                .filter(|(n, _)| rule.access(n) != Some(true) && !used(n))
                .map(|(n, _)| (n.clone(), ": "))
                .collect(),
        );
    }
    // The last part of a type's name, which a file may import another way.
    fn plain(ty: &str) -> &str {
        let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
        let ty = ty.trim_end_matches(['?', '[', ']']);
        ty.rsplit('.').next().unwrap_or(ty)
    }
    let nested = match want {
        Want::Nested(ty, field) => {
            let rule = declaration(tree, graph.as_deref(), 0, ty)?;
            let (_, kind) = rule.members.iter().find(|(name, _)| name == field)?;
            Some(plain(kind))
        }
        _ => None,
    };
    if let Want::Payload(name, alias, open, call) = want {
        let ty = alias.map_or_else(|| name.to_owned(), |alias| format!("{alias}.{name}"));
        let error = declaration(tree, graph.as_deref(), 0, &ty).filter(|d| d.error)?;
        let used = |name: &str| tokens[open..].windows(2).any(|w| w == [name, ":"]);
        let fields = error.members.iter().map(|(name, _)| name.as_str());
        return Some(
            call.then_some("message")
                .into_iter()
                .chain(fields.filter(|n| !matches!(*n, "type" | "message" | "cause")))
                .filter(|n| !used(n))
                .map(|n| (n.to_owned(), ": "))
                .collect(),
        );
    }
    let fits = |stmt: &S| -> Option<String> {
        match (want, stmt) {
            (Want::Mapping | Want::Written, S::Type(d)) if d.mapping.is_some() => {
                Some(d.name.clone())
            }
            (Want::Nested(..), S::Type(d))
                if d.mapping
                    .as_ref()
                    .is_some_and(|m| Some(plain(&m.target.0)) == nested) =>
            {
                Some(d.name.clone())
            }
            (Want::Written, S::Type(d))
                if d.members.iter().any(|(_, ty)| ty.starts_with("from ")) =>
            {
                Some(d.name.clone())
            }
            (Want::Struct, S::Type(d)) if d.base == "interface" && !d.error => Some(d.name.clone()),
            (Want::Error, S::Type(d)) if d.error => Some(d.name.clone()),
            // Every policy parameter takes the function's parameter of the
            // same name.
            (Want::Policy(open), S::Fn(f))
                if f.result.as_deref() == Some("bool")
                    && f.params
                        .iter()
                        .all(|p| head[open..].windows(2).any(|w| w == [p.name.as_str(), ":"])) =>
            {
                Some(f.name.clone())
            }
            _ => None,
        }
    };
    let mut names = vec![];
    if qualifier.is_none() {
        names.extend(tree.iter().filter_map(|s| fits(&s.kind)));
    }
    if let Some(graph) = &graph {
        for (alias, &owner) in &graph[0].imports {
            if qualifier.is_some_and(|q| q != alias) {
                continue;
            }
            for stmt in &graph[owner].stmts {
                let exported = match &stmt.kind {
                    S::Type(d) => d.export,
                    S::Fn(f) => f.export,
                    _ => false,
                };
                let Some(name) = fits(&stmt.kind).filter(|_| exported) else {
                    continue;
                };
                if qualifier.is_some() || listed_owner(graph, &name) == Some(owner) {
                    names.push(name);
                } else if !syntax::is_hidden_alias(alias) {
                    names.push(format!("{alias}.{name}"));
                }
            }
        }
    }
    // A user method may share a name with `toJson` or follow `throw`.
    let names: Names = names.into_iter().map(|n| (n, "")).collect();
    (!names.is_empty()).then_some(names)
}

// Inside `import "x" {`, the exports not yet listed. The recovered statement
// takes the whole module so that the project resolves and locks as usual.
fn listing(
    tokens: &[&str],
    decls: &[Stmt],
    project: impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<Vec<String>> {
    let open = tokens.iter().rposition(|t| *t == "{")?;
    let (head, listed) = tokens.split_at(open);
    let (spec, alias) = match head {
        [.., "import", spec] => (spec, None),
        [.., "import", spec, "as", alias] => (spec, Some(*alias)),
        _ => return None,
    };
    if listed.contains(&"}") || !matches!(listed.last(), Some(&"{" | &",")) {
        return None;
    }
    let path = spec.trim_matches(['"', '\'']).to_owned();
    let alias = alias.map_or_else(|| syntax::hidden_alias(&path), str::to_owned);
    let mut decls = decls.to_vec();
    decls.retain(|s| !matches!(&s.kind, S::Import { alias: a, .. } if *a == alias));
    decls.push(Stmt {
        kind: S::Import {
            path,
            alias: alias.clone(),
            names: Vec::new(),
        },
        start: 0,
        end: 0,
    });
    let graph = project(&decls)?;
    let owner = *graph[0].imports.get(&alias)?;
    let names = graph[owner]
        .stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            S::Fn(f) if f.export && !f.name.contains(['#', '.']) => Some(&f.name),
            S::Type(t) if t.export && !t.name.contains(['#', '.']) => Some(&t.name),
            S::AddOn(a) if a.export && a.body.is_some() => Some(&a.name),
            S::Constant { name, .. } => Some(name),
            _ => None,
        });
    Some(
        names
            .filter(|n| !listed.contains(&n.as_str()))
            .cloned()
            .collect(),
    )
}

// Whether the tokens end in the header of a declared function, before its body.
fn function_header(tokens: &[&str]) -> bool {
    let mut depth = 0;
    for (i, token) in tokens.iter().enumerate().rev() {
        match *token {
            "}" if depth == 0 => return false,
            ")" | "]" | "}" => depth += 1,
            "(" | "[" | "{" if depth > 0 => depth -= 1,
            "(" | "[" | "{" | ";" | "=>" | "=" if depth == 0 => return false,
            // `fn(` starts a function type or value.
            "fn" if depth == 0 && tokens.get(i + 1) != Some(&"(") => return true,
            _ => {}
        }
    }
    false
}

// After `->` in a function's header, the add-ons that fit it, and whether a
// result type can stand there instead. The parser finds the function from an
// add-on written at the caret.
fn fitting(
    s: &str,
    start: usize,
    end: usize,
    tokens: &[&str],
    project: &impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<(Vec<String>, bool)> {
    if tokens.last() != Some(&"->") || !function_header(tokens) {
        return None;
    }
    let (head, after) = (&s[..start], &s[end..]);
    let next = after.trim_start();
    let parens = if next.starts_with('(') { "" } else { "()" };
    let mut filled = vec![
        format!("{head}addOn{parens}{after}"),
        format!("{head}addOn() {{}}{after}"),
    ];
    // An add-on never comes before a `->can`.
    if !next.starts_with("->") {
        filled.push(format!("{head}addOn() {{}}"));
    }
    let (text, tree) = filled
        .iter()
        .find_map(|text| Some((text, syntax::parse(text).ok()?)))?;
    // A file without imports needs no project.
    let graph = project(&tree).or_else(|| Some(vec![modules::memory_source(text, false).ok()?]))?;
    // An imported file shown in the entry's place keeps its own grants.
    let own = (1..graph.len())
        .find(|&id| graph[id].path == graph[0].path)
        .unwrap_or(0);
    let here = |s: &Stmt| matches!(&s.kind, S::Apply(target, _) if target.start == start);
    let f = functions(&graph[0].stmts, false).find(|f| f.body.iter().any(here))?;
    let names = compiler::Fits::new(&graph).ok()?.of(own, f);
    let bare = f.result.is_none() && syntax::prefix_count(f) == 1;
    Some((names.into_iter().map(str::to_owned).collect(), bare))
}

// The struct `receiver` is known to be, when the tokens end inside a `match`
// arm that names one: `match m { UsaMember => m`.
fn narrowed_arm(tokens: &[&str], receiver: &str) -> Option<String> {
    let mut end = tokens.len();
    loop {
        let mut depth = 0usize;
        let open = tokens[..end].iter().rposition(|t| match *t {
            "}" => {
                depth += 1;
                false
            }
            "{" if depth > 0 => {
                depth -= 1;
                false
            }
            "{" => true,
            _ => false,
        })?;
        if matches!(&tokens[..open], [.., "match", subject] if *subject == receiver) {
            let mut depth = 0i32;
            let mut arm = None;
            for (at, token) in tokens[open + 1..end].iter().enumerate() {
                match *token {
                    "{" | "(" | "[" => depth += 1,
                    "}" | ")" | "]" => depth -= 1,
                    "=>" if depth == 0 => arm = Some(open + 1 + at),
                    _ => {}
                }
            }
            return arm.and_then(|at| arm_struct(&tokens[open + 1..at]));
        }
        end = open;
    }
}

// The dotted name the tokens end with, such as `lib.UsaMember`.
fn arm_struct(tokens: &[&str]) -> Option<String> {
    let mut name = (*tokens.last()?).to_owned();
    let mut rest = &tokens[..tokens.len() - 1];
    while let [before @ .., part, "."] = rest {
        name = format!("{part}.{name}");
        rest = before;
    }
    name.starts_with(char::is_alphabetic).then_some(name)
}

// The arms of `Post.Id | Video.Id`, as the open file writes them, each with
// the struct it narrows to. Another union has none.
fn id_arms<'a>(
    union: &Refinement,
    graph: Option<&'a [Module]>,
) -> Option<Vec<(String, Option<&'a Refinement>)>> {
    if union.spans.is_empty() {
        return None;
    }
    let graph = graph?;
    let own = |s: &Stmt| matches!(&s.kind, S::Type(t) if t.name == union.name && t == union);
    let owner = graph.iter().position(|m| m.stmts.iter().any(own))?;
    let mut imports = graph[0].imports.iter();
    let alias = imports.find(|(alias, at)| **at == owner && !syntax::is_hidden_alias(alias));
    let arms = union.members.iter().map(|(id, ty)| {
        let id = id.trim_start_matches('#');
        let listed = |id: &str| {
            let name = id.split('.').next().unwrap_or(id);
            graph[0].named.contains_key(name)
        };
        let id = match alias {
            Some((alias, _)) if owner != 0 && !listed(id) => format!("{alias}.{id}"),
            _ => id.to_owned(),
        };
        (id, crate::compiler::declaration(graph, owner, ty))
    });
    Some(arms.collect())
}

// The fields every struct of a union has with one type, as the compiler reads
// them. An inline rule or a literal makes a field's type its own struct's.
fn shared_fields<'a>(
    decls: &'a [Stmt],
    graph: Option<&'a [Module]>,
    union: &Refinement,
) -> Vec<&'a str> {
    type Field<'a> = (&'a str, &'a str, Option<&'a Refinement>);
    let home = |d: &Refinement| {
        let own = |s: &Stmt| matches!(&s.kind, S::Type(t) if std::ptr::eq(t, d));
        graph.and_then(|g| g.iter().position(|m| m.stmts.iter().any(own)))
    };
    let owner = home(union).unwrap_or(0);
    let mut shared: Option<Vec<Field<'a>>> = None;
    for (_, ty) in &union.members {
        let Some(member) = declaration(decls, graph, owner, ty) else {
            return vec![];
        };
        let mut parts = vec![member];
        let mut fields: Vec<Field<'a>> = vec![];
        let mut next = 0;
        while let Some(&part) = parts.get(next).filter(|_| next < 32) {
            next += 1;
            let owner = home(part).unwrap_or(0);
            for (name, ty) in &part.members {
                if name.starts_with('#') || part.access(name) == Some(true) {
                    continue;
                }
                let rule = format!("{}#{name}", part.name);
                let own = declaration(decls, graph, owner, &rule).map(|_| part);
                fields.push((name, ty, own));
            }
            for name in &part.with {
                if let Some(part) = declaration(decls, graph, owner, name)
                    && !parts.iter().any(|d| std::ptr::eq(*d, part))
                {
                    parts.push(part);
                }
            }
        }
        let same = |a: &Field<'_>, b: &Field<'_>| {
            a.0 == b.0
                && a.1 == b.1
                && match (a.2, b.2) {
                    (None, None) => true,
                    (Some(a), Some(b)) => std::ptr::eq(a, b),
                    _ => false,
                }
        };
        shared = Some(match shared {
            None => fields,
            Some(found) => found
                .into_iter()
                .filter(|a| fields.iter().any(|b| same(a, b)))
                .collect(),
        });
    }
    let mut names: Vec<_> = shared.unwrap_or_default().iter().map(|f| f.0).collect();
    crate::maps::sort(&mut names);
    names.dedup();
    names
}

// The subject name and the members already named, when the tokens end inside
// the braces of a `match` over one name.
type Arms<'a> = (&'a str, Option<String>, Vec<(&'a str, &'a str)>);
fn match_arms<'a>(tokens: &[&'a str]) -> Option<Arms<'a>> {
    let mut depth = 0usize;
    let open = tokens.iter().rposition(|t| match *t {
        "}" => {
            depth += 1;
            false
        }
        "{" if depth > 0 => {
            depth -= 1;
            false
        }
        "{" => true,
        _ => false,
    })?;
    let [.., "match", subject] = &tokens[..open] else {
        return None;
    };
    let mut named = vec![];
    for window in tokens[open..].windows(3) {
        if let [owner, ".", member] = window {
            named.push((*owner, *member));
        }
    }
    // How the first written arm qualifies the enum, such as `lib.Auth`.
    let mut chain = vec![];
    let mut at = open + 1;
    while let Some(&word) = tokens.get(at)
        && word.starts_with(char::is_alphabetic)
    {
        chain.push(word);
        if tokens.get(at + 1) != Some(&".") {
            break;
        }
        at += 2;
    }
    let qualifier = (chain.len() > 1).then(|| chain[..chain.len() - 1].join("."));
    Some((subject, qualifier, named))
}

fn functions(stmts: &[Stmt], public: bool) -> impl Iterator<Item = &syntax::Function> {
    stmts.iter().filter_map(move |stmt| match &stmt.kind {
        S::Fn(f) if !public || f.export => Some(f),
        _ => None,
    })
}

// Isolated LSP buffers never open files. A project completion must honour
// locks even when the caret is inside a partially written call.
fn project(path: &Path, decls: &[Stmt], dev: bool, _names: Spelled<'_>) -> Option<Vec<Module>> {
    if path.as_os_str().is_empty() || !decls.iter().any(|s| matches!(&s.kind, S::Import { .. })) {
        return None;
    }
    #[cfg(feature = "lsp")]
    if !_names.is_empty() {
        return modules::open::load_open(path, Some(decls.to_vec()), dev, _names, None).ok();
    }
    let graph = modules::load_with(path, Some(decls.to_vec()), dev).ok()?;
    #[cfg(feature = "lsp")]
    if graph[0]
        .imports
        .values()
        .any(|&id| !graph[id].members.is_empty())
    {
        return modules::open::load_open(path, Some(decls.to_vec()), dev, _names, None).ok();
    }
    compiler::signatures(&graph).ok()?;
    Some(graph)
}

// Use the consumer's import spelling. An indirect dependency cannot
// supply an annotation until the consumer imports it directly.
fn visible_type(graph: &[Module], owner: usize, ty: &str) -> Option<String> {
    let (module, name) = if let Some((alias, name)) = ty.split_once('.') {
        (*graph[owner].imports.get(alias)?, name)
    } else if compiler::declaration(
        graph,
        owner,
        ty.trim_end_matches('?').trim_end_matches("[]"),
    )
    .is_some()
    {
        (owner, ty)
    } else {
        return Some(ty.to_owned());
    };
    if listed_owner(graph, name.trim_end_matches('?').trim_end_matches("[]")) == Some(module) {
        return Some(name.to_owned());
    }
    let alias = graph[0]
        .imports
        .iter()
        .filter_map(|(alias, &id)| (id == module).then_some(alias))
        .filter(|alias| !syntax::is_hidden_alias(alias))
        .min()?;
    Some(format!("{alias}.{name}"))
}

// A lazy guard modifier shows the guard function in place of the decision
// that the library hook receives. See compiler `lazy_guard`.
fn guard_params<'a>(
    mut hooks: impl Iterator<Item = &'a syntax::Function>,
    name: &str,
) -> Option<Vec<syntax::Param>> {
    let page = name == compiler::PAGE_MODIFIER;
    let hook = hooks.find(|f| {
        compiler::scope_member(&f.name, "guard").as_deref() == Some(name)
            || page && f.name == "handleRefused"
    })?;
    let mut params = hook.params.get(1..)?.to_vec();
    if page {
        params.truncate(1);
    }
    let check = params.first_mut()?;
    check.name = if page { "page" } else { "check" }.into();
    check.ty = "function".into();
    Some(params)
}

/// Whether to offer `ty.fromForm(fields)`. A component reads its own inputs.
fn reads_form(decls: &[Stmt], graph: Option<&[Module]>, ty: &str) -> bool {
    declaration(decls, graph, 0, ty).is_some_and(|d| {
        matches!(d.base.as_str(), "interface" | syntax::UNION) && d.params.is_empty() && !d.error
    }) && !component_members(decls, graph, ty)
        .iter()
        .any(|(name, _)| *name == "view")
}

fn deferred_name(name: &str) -> Option<String> {
    compiler::scope_member(name, "required").or_else(|| compiler::scope_member(name, "optional"))
}

fn extensions<'a>(
    graph: &'a [Module],
    kind: &str,
    rule: Option<&Refinement>,
) -> BTreeMap<String, Extension<'a>> {
    let exports = graph[0].imports.iter().flat_map(|(alias, &owner)| {
        functions(&graph[owner].stmts, true)
            .filter(|f| graph[0].exposes(alias, &f.name))
            .map(move |f| (alias.as_str(), owner, f))
    });
    let mut blocks = HashMap::new();
    let mut methods = BTreeMap::new();
    for (raw, method) in compiler::extensions(graph, kind, rule, exports) {
        let name = match &method {
            Extension::Export(_, owner, hook)
                if blocks
                    .entry(*owner)
                    .or_insert_with(|| {
                        functions(&graph[*owner].stmts, true).find(|init| init.name == "block")
                    })
                    .is_some_and(|init| compiler::receiver_hook(init, hook)) =>
            {
                deferred_name(raw)
            }
            _ => None,
        }
        .unwrap_or_else(|| raw.to_owned());
        methods
            .entry(name)
            .and_modify(|e| *e = Extension::Conflict("block", "method"))
            .or_insert(method);
    }
    methods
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
    let Site::Call(call, _) = completion_site(tree, start, None, None)? else {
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
            E::Property(receiver, _, _, _) if target.block_alias().is_some() => {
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

// A group can contain ordinary statements until its library declares it a
// container. Follow only the group path containing the caret. A leaf's
// handler is ordinary code and must never inherit the container's children.
enum ContractSite {
    Names(Vec<String>),
    Args(Vec<Module>, usize, Vec<syntax::Param>, Vec<Stmt>),
}

fn contract_site(
    source: &str,
    at: usize,
    tokens: &[&str],
    after: &str,
    project: &impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<ContractSite> {
    let last = *tokens.last()?;
    let method = last == "fn";
    let member = method
        || matches!(last, "{" | "," | ";" | ")" | "}")
        || source[..at].trim_end_matches([' ', '\t']).ends_with('\n');
    let arrow = last == "->";
    let (open, _) = call_args(tokens)?;
    let body = tokens[open] == "{";
    let named_header = !body
        && open >= 2
        && tokens[open - 2..open]
            .iter()
            .all(|word| word.starts_with(|ch: char| ch.is_alphabetic() || ch == '_'));
    if !tokens[..=open].contains(&"{") && !named_header {
        return None;
    }
    let hole = match last {
        "fn" => "_() {}",
        "->" => "_()",
        ":" => "_",
        _ if body && member => "_()",
        _ => "_",
    };
    // Inside a group a partial name can parse as a standalone expression.
    // Complete that statement while retaining later siblings and imports.
    let filled = if body && member && !after.starts_with(['(', ':']) {
        let mut filled = source[..at].to_owned();
        filled.push_str(hole);
        filled.push_str(source[at..].trim_start_matches(|c: char| c.is_alphanumeric() || c == '_'));
        syntax::parse(&filled).ok()
    } else {
        None
    };
    let tree = filled.or_else(|| syntax::parse(source).ok()).or_else(|| {
        if named_header {
            recover(&source[..at], &tokens[..open], "_) { _() }")
        } else {
            recover(&source[..at], tokens, hole).or_else(|| {
                if body && member {
                    recover(&source[..at], tokens, "_: _")
                } else {
                    None
                }
            })
        }
    })?;
    let Site::Call(call, _) = site_at(&tree, at, None, None, true)? else {
        return None;
    };
    let fields;
    let (target, args, children) = match call {
        E::Scope(target, args, children) => (target.as_ref(), args, children),
        E::Call(target, args) if body => {
            let alias = target.block_alias()?;
            fields = compiler::scope_fields(args, target.end).ok()?;
            (alias, args, &fields)
        }
        _ => return None,
    };
    let E::Name(alias) = &target.kind else {
        return None;
    };
    let named = args.first().and_then(syntax::Arg::implicit_name).is_some();
    let graph = project(&tree)?;
    let owner = *graph[0].imports.get(alias)?;
    let library = &graph[owner].stmts;
    let init = functions(library, true).find(|f| f.name == "block")?;
    let state = declaration(&tree, Some(&graph), owner, init.result.as_deref()?)?;
    if state.base != "interface" {
        return None;
    }
    if named && init.block_name().is_none() {
        return Some(ContractSite::Names(vec![]));
    }
    let hooks = || {
        functions(library, true).filter(|f| {
            compiler::scope_hook(init, f)
                || compiler::receiver_hook(init, f) && deferred_name(&f.name).is_some()
                || compiler::page_hook(init, f)
        })
    };
    let declaration_block =
        named || hooks().any(|f| f.name == "field" || deferred_name(&f.name).is_some());
    let mut nested = false;
    let mut children = std::borrow::Cow::Borrowed(children.as_slice());
    let mut items = vec![];
    let parens = if after.starts_with('(') { "" } else { "()" };
    loop {
        let child = children.iter().find(|c| (c.start..c.end).contains(&at));
        if let Some(c) = child {
            let group =
                hooks().any(|f| compiler::scope_member(&f.name, "leave").as_ref() == Some(&c.name));
            if group {
                let inner = c.children.as_deref().map(|v| v.to_vec()).or_else(|| {
                    c.body
                        .as_ref()?
                        .iter()
                        .map(syntax::Child::from_statement)
                        .collect()
                });
                if let Some(inner) = inner
                    && (inner.iter().any(|i| (i.start..i.end).contains(&at))
                        || body && member && at > c.start && inner.iter().all(|i| i.end <= at))
                {
                    nested = true;
                    children = std::borrow::Cow::Owned(inner);
                    continue;
                }
            }
            if let Some(m) = c.modifiers.iter().find(|m| (m.start..m.end).contains(&at)) {
                if group
                    || !compiler::scope_child(
                        init,
                        functions(library, true).find(|f| f.name == c.name)?,
                    )
                {
                    return Some(ContractSite::Names(items));
                }
                if !body && !arrow && open > 0 && tokens[open - 1] == m.name {
                    if let Some(params) = guard_params(hooks(), &m.name) {
                        return Some(ContractSite::Args(graph, owner, params, tree));
                    }
                    let hook = hooks().find(|f| {
                        compiler::scope_member(&f.name, "modify").as_ref() == Some(&m.name)
                    })?;
                    let params = hook.params[1..].to_vec();
                    return Some(ContractSite::Args(graph, owner, params, tree));
                }
                if arrow {
                    items.extend(
                        hooks()
                            .filter_map(|hook| {
                                compiler::scope_member(&hook.name, "modify")
                                    .or_else(|| compiler::scope_member(&hook.name, "guard"))
                                    .or_else(|| {
                                        let page = compiler::page_hook(init, hook);
                                        page.then(|| compiler::PAGE_MODIFIER.to_owned())
                                    })
                            })
                            .map(|name| format!("{name}{parens}")),
                    );
                    // A library that tells a form from JSON reads by a mapping.
                    if functions(library, true).any(|f| compiler::form_receiver(init, f))
                        && !items.iter().any(|name| name.starts_with("reads("))
                    {
                        items.push(format!("{}{parens}", compiler::READS_MODIFIER));
                    }
                }
                return Some(ContractSite::Names(items));
            }
            if !body
                && open > 0
                && tokens[open - 1] == c.name
                && c.args.iter().any(|arg| (arg.start..=arg.end).contains(&at))
            {
                let f = functions(library, true)
                    .find(|f| f.name == c.name && compiler::scope_child(init, f))?;
                let mut params = f.params[1..].to_vec();
                // A group takes each guard hook as a lazy labelled guard.
                if group {
                    for hook in hooks() {
                        if let Some(label) = compiler::scope_member(&hook.name, "guard")
                            && !params.iter().any(|p| p.name == label)
                            && let Some(mut check) =
                                guard_params(hooks(), &label).and_then(|p| p.into_iter().next())
                        {
                            check.name = label;
                            check.optional = true;
                            params.push(check);
                            // Options such as `failure:` bind to that guard.
                            params.extend(hook.params[2..].iter().cloned());
                        }
                    }
                }
                // For a selection leaf, a final function reference takes
                // the place of an inline body. It is consumed by the compiler
                // before binding the ordinary child arguments.
                if !group
                    && c.body.is_none()
                    && c.children.is_none()
                    && functions(library, true).any(|f| f.name == "matches")
                    && let Some(value) = functions(library, true)
                        .find(|f| f.name == "handle")
                        .and_then(|f| f.params.get(1))
                {
                    let mut handler = value.clone();
                    handler.name = "handler".into();
                    handler.ty = format!("fn(): {}", value.ty);
                    if let Some(context) = functions(library, true)
                        .find(|f| f.name == "context")
                        .and_then(|f| f.result.as_deref())
                    {
                        handler
                            .ty
                            .push_str(&format!(" | fn({context}): {}", value.ty));
                    }
                    params.push(handler);
                }
                return Some(ContractSite::Args(graph, owner, params, tree));
            }
            if c.property.is_some() && last == ":" {
                if let Some(field) = hooks().find(|f| f.name == "field" && f.params.len() == 3)
                    && let Some(d) = declaration(&tree, Some(&graph), owner, &field.params[2].ty)
                        .filter(|d| d.base == "enum")
                {
                    items.extend(d.members.iter().map(|(word, _)| word.clone()));
                }
                return Some(ContractSite::Names(items));
            }
            if c.start < at && !(method && c.method.is_some()) {
                return None;
            }
        } else if named && named_header {
            let params = init.params.iter().skip(1).cloned().collect();
            return Some(ContractSite::Args(graph, owner, params, tree));
        }
        if !body || !member || !(nested || declaration_block) {
            return None;
        }
        let present = |name: &str| {
            children
                .iter()
                .any(|c| c.name == name && !(c.start..c.end).contains(&at))
        };
        for hook in hooks() {
            if declaration_block && !nested {
                if hook.name == "field"
                    && !method
                    && hook.params.len() == 3
                    && let Some(d) = declaration(&tree, Some(&graph), owner, &hook.params[1].ty)
                        .filter(|d| d.base == "enum")
                {
                    let suffix = if after.starts_with(':') { "" } else { ": " };
                    for (word, _) in &d.members {
                        if !present(word) {
                            items.push(format!("{word}{suffix}"));
                        }
                    }
                }
                if let Some(name) = deferred_name(&hook.name)
                    && !present(&name)
                {
                    let prefix = if method { "" } else { "fn " };
                    let mut text = format!("{prefix}{name}");
                    if !parens.is_empty() {
                        let Some(params) = hook.params[1..]
                            .iter()
                            .map(|p| {
                                if p.optional || p.group.is_some() || p.default.is_some() {
                                    return None;
                                }
                                let ty = visible_type(&graph, owner, &p.ty)?;
                                Some(format!("{}: {ty}", p.name))
                            })
                            .collect::<Option<Vec<_>>>()
                        else {
                            continue;
                        };
                        let params = params.join(", ");
                        text.push_str(&format!("({params})"));
                    }
                    items.push(text);
                }
            }
            if !method && compiler::scope_child(init, hook) {
                items.push(format!("{}{parens}", hook.name));
            }
        }
        return Some(ContractSite::Names(items));
    }
}

// Signature help and completion share the recovered contract, including
// implicit names, receivers and modifiers inside an unfinished group.
#[cfg(feature = "lsp")]
pub(crate) fn block_parameters(
    source: &str,
    at: usize,
    tokens: &[&str],
    project: impl Fn(&[Stmt], Spelled<'_>) -> Option<Vec<Module>>,
) -> Option<Vec<syntax::Param>> {
    if let Some(reading) = bundles::Reading::new(source, at, &project) {
        let (_, tokens) = syntax::cursor(&reading.text[..at])?;
        let project = |tree: &[Stmt]| project(tree, &reading.names);
        return parameters_in(&reading.text, at, &tokens, project);
    }
    parameters_in(source, at, tokens, |tree| project(tree, &[]))
}

#[cfg(feature = "lsp")]
fn parameters_in(
    source: &str,
    at: usize,
    tokens: &[&str],
    project: impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<Vec<syntax::Param>> {
    if let Some(ContractSite::Args(_, _, params, _)) =
        contract_site(source, at, tokens, source[at..].trim_start(), &project)
    {
        return Some(params);
    }
    let (open, _) = call_args(tokens)?;
    let name = *tokens.get(open.checked_sub(1)?)?;
    let tree = syntax::parse(source)
        .ok()
        .or_else(|| recover(&source[..at], tokens, "_"))?;
    if let [.., receiver, "->", _] = &tokens[..open] {
        let graph = project(&tree)?;
        let Site::Kind(kind, rule) =
            completion_site(&tree, at, Some((receiver, "->")), Some(&graph))?
        else {
            return None;
        };
        let Extension::Export(_, _, f) = extensions(&graph, kind, rule).remove(name)? else {
            return None;
        };
        return Some(f.params[1..].to_vec());
    }
    let (alias, BlockSite::Header) = block_site(&tree, at, false)? else {
        return None;
    };
    if name != alias || functions(&tree, false).any(|f| f.name == alias) {
        return None;
    }
    let graph = project(&tree)?;
    let owner = *graph[0].imports.get(alias)?;
    Some(
        functions(&graph[owner].stmts, true)
            .find(|f| f.name == "block")?
            .params
            .clone(),
    )
}

fn builder_at(tree: &[Stmt], at: usize) -> Option<&syntax::Builder> {
    tree.iter().find_map(|s| match &s.kind {
        S::Fn(f) if (s.start..s.end).contains(&at) => f.builder.as_ref(),
        _ => None,
    })
}

fn shadowed(
    tree: &[Stmt],
    at: usize,
    modules: Option<&[Module]>,
    scope: &Scope<'_>,
    name: &str,
) -> bool {
    let constant = |stmts: &[Stmt]| {
        stmts
            .iter()
            .any(|s| matches!(&s.kind,S::Constant{name:n,..} if n==name))
    };
    scope.contains_key(name)
        || constant(tree)
        || modules.is_some_and(|g| {
            builder_at(tree, at)
                .and_then(|b| g[0].imports.get(&b.alias))
                .is_some_and(|&owner| constant(&g[owner].stmts))
        })
}

// Whether `name` is what a `catch` around the cursor calls its error.
fn caught(source: &str, start: usize, tokens: &[&str], name: &str) -> bool {
    let at = |i: usize| {
        tokens[i + 1..]
            .iter()
            .position(|t| matches!(*t, "{" | "=>"))
    };
    let catches = (0..tokens.len()).filter(|&i| tokens[i] == "catch");
    let mut found = catches.filter_map(|i| Some((i, i + 1 + at(i)?)));
    found.any(|(i, open)| match tokens[open] {
        // The first `{` can also be the one after a filter.
        "{" => {
            let named = tokens[i + 1..open].iter().take(1);
            let after = tokens[i + 1..open].windows(2).filter(|t| t[0] == "as");
            let mut depth = 0;
            named.chain(after.map(|t| &t[1])).any(|t| *t == name)
                && tokens[open..].iter().all(|t| {
                    depth += i32::from(*t == "{") - i32::from(*t == "}");
                    depth > 0
                })
        }
        _ => {
            let line = source[..start].rfind('\n').map_or(0, |at| at + 1);
            name == "err" && source[line..start].contains("catch")
        }
    })
}

// A parameter name in a handler declaration completes from the `:name`
// segments of every route path that names the handler. Developer builds only.
#[cfg(feature = "lsp")]
fn handler_parameters(
    s: &str,
    start: usize,
    end: usize,
    tokens: &[&str],
    project: &impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Option<Vec<String>> {
    let open = tokens.iter().rposition(|t| *t == "(")?;
    let [.., "fn", name] = &tokens[..open] else {
        return None;
    };
    let params = &tokens[open + 1..];
    if !matches!(params.last(), None | Some(&","))
        || params.iter().any(|t| matches!(*t, "(" | ")" | "="))
    {
        return None;
    }
    let tree = syntax::parse(&format!("{}_: any{}", &s[..start], &s[end..])).ok()?;
    let graph = project(&tree)?;
    let declared: Vec<_> = params
        .windows(2)
        .filter(|w| w[1] == ":")
        .map(|w| w[0])
        .collect();
    let mut names = vec![];
    for (handler, _, paths, by_kind) in crate::naming::handler_uses(&graph) {
        if handler == *name {
            names.extend(
                paths
                    .into_iter()
                    .chain(by_kind)
                    .filter(|p| !declared.contains(&p.as_str())),
            );
        }
    }
    (!names.is_empty()).then_some(names)
}

pub fn complete(path: &Path, s: &str, pos: usize, dev: bool) -> crate::Result<Value> {
    complete_with(s, pos, modules::is_test_source(path), |tree, names| {
        project(path, tree, dev, names)
    })
}

/// The extra names a completion reads the members of a bundle by.
type Spelled<'a> = &'a [(String, String)];

pub(crate) fn complete_with(
    s: &str,
    pos: usize,
    test_source: bool,
    project: impl Fn(&[Stmt], Spelled<'_>) -> Option<Vec<Module>>,
) -> crate::Result<Value> {
    #[cfg(feature = "lsp")]
    if let Some(answer) = generic_blocks::complete(s, pos, test_source, &project) {
        return answer;
    }
    #[cfg(feature = "lsp")]
    if let Some((quote, brace)) = written_in_text(s, pos) {
        // What stands in `{ }` of a text is completed as code of its own,
        // without the text around it.
        let code = format!("{}{}", &s[..quote], &s[brace + 1..pos]);
        let mut answer = complete_with(&code, code.len(), test_source, project)?;
        let moved = brace + 1 - quote;
        let at = |key: &str| answer[key].as_u64().unwrap_or_default() as usize + moved;
        let (from, word) = (at("start"), |c: char| c.is_alphanumeric() || c == '_');
        answer["start"] = json!(from);
        answer["end"] = json!(s.len() - s[pos..].trim_start_matches(word).len());
        return Ok(answer);
    }
    #[cfg(feature = "lsp")]
    if let Some((fence, typed)) = written_on_fence(s, pos) {
        // The type on a `json` fence line is completed as that of a `let`.
        let code = format!("{}null\nlet typed_block: {}", &s[..fence], &s[typed..pos]);
        let mut answer = complete_with(&code, code.len(), test_source, project)?;
        let from = answer["start"].as_u64().unwrap_or_default() as usize;
        let written = code.len() - (pos - typed);
        let word = |c: char| c.is_alphanumeric() || c == '_';
        answer["start"] = json!(from.saturating_sub(written) + typed);
        answer["end"] = json!(s.len() - s[pos..].trim_start_matches(word).len());
        return Ok(answer);
    }
    #[cfg(feature = "lsp")]
    if s.is_char_boundary(pos)
        && let Some(reading) = bundles::Reading::new(s, pos, &project)
    {
        let project = |tree: &[Stmt]| project(tree, &reading.names);
        let answer = complete_in(&reading.text, pos, test_source, project)?;
        return Ok(reading.answer(answer, s, pos));
    }
    let answer = complete_in(s, pos, test_source, |tree| project(tree, &[]))?;
    #[cfg(feature = "lsp")]
    let answer = checked_members(answer, s, pos, |tree| project(tree, &[]));
    Ok(answer)
}

/// Where the fence line that holds the caret opens its `json` block, and
/// where its type starts.
#[cfg(feature = "lsp")]
pub(crate) fn written_on_fence(s: &str, pos: usize) -> Option<(usize, usize)> {
    let before = s.get(..pos)?;
    let line = before.rfind('\n').map_or(0, |at| at + 1);
    let label = line + before[line..].rfind("```json ")?;
    let typed = label + "```json ".len();
    let written = |c: char| c.is_alphanumeric() || "_.<> ?".contains(c);
    let fence = before[..label].trim_end_matches('`').len();
    before[typed..]
        .chars()
        .all(written)
        .then_some((fence, typed))
}

/// The quote and the brace of the `{ }` of a text that holds the caret.
#[cfg(feature = "lsp")]
pub(crate) fn written_in_text(s: &str, pos: usize) -> Option<(usize, usize)> {
    let before = s.get(..pos)?;
    let line = before.rfind('\n').map_or(0, |at| at + 1);
    let (mut quote, mut open, mut escaped) = (None, vec![], false);
    for (at, c) in before[line..].char_indices() {
        let at = line + at;
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' if quote.is_none() => quote = Some(at),
            '"' if open.is_empty() => quote = None,
            '{' if quote.is_some() => open.push(at),
            '}' => drop(open.pop()),
            '/' if quote.is_none() && before[at + 1..].starts_with('/') => break,
            _ => {}
        }
    }
    Some((quote?, *open.last()?))
}

/// A member list that the written types leave empty is filled from the types
/// that the compiler works out.
#[cfg(feature = "lsp")]
fn checked_members(
    mut answer: Value,
    s: &str,
    pos: usize,
    project: impl Fn(&[Stmt]) -> Option<Vec<Module>>,
) -> Value {
    if answer["items"].as_array().is_none_or(|all| !all.is_empty()) {
        return answer;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let start = s[..pos].trim_end_matches(word).len();
    let needle = &s[start..pos];
    let Some((_, tokens)) = syntax::cursor(&s[..start]) else {
        return answer;
    };
    let called = s[pos..]
        .trim_start_matches(word)
        .trim_start()
        .starts_with('(');
    // A list that the written types do fill, but not with this name, is left.
    if !needle.is_empty() {
        let bare = format!("{}{}", &s[..start], &s[pos..]);
        let known = complete_in(&bare, start, false, &project);
        if known.is_ok_and(|all| all["items"].as_array().is_some_and(|all| !all.is_empty())) {
            return answer;
        }
    }
    if let Some(names) = members::names(s, start, &tokens, &project) {
        let mut items: Vec<String> = vec![];
        for (name, suffix) in names {
            let item = format!("{name}{}", if called { "" } else { suffix });
            if name.starts_with(needle) && !name.contains(['#', '@']) && !items.contains(&item) {
                items.push(item);
            }
        }
        answer["items"] = json!(items);
    }
    answer
}

fn complete_in(
    s: &str,
    pos: usize,
    test_source: bool,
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
        // Neither a tagged enum's payload record nor a generated part of a
        // component is a spelling anyone writes.
        if name.starts_with(needle) && !name.contains(['#', '@']) {
            let insertion = format!("{name}{suffix}");
            if !items.contains(&insertion) {
                items.push(insertion);
            }
        }
    };
    let asked = asks::words(s, start, &tokens, &project).or_else(|| json_line(s, &tokens));
    if let Some(names) = asked.or_else(|| struct_rule(s, &tokens, &project)) {
        for name in names {
            offer(&name, "");
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    if let Some(names) = listing(&tokens, &decls, &project) {
        for name in names {
            offer(&name, "");
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    // Only offer exception clauses after a complete body at this depth.
    if !needle.is_empty() {
        let mut keywords: &[&str] = &[];
        if matches!(
            tokens.as_slice(),
            [.., "catch", _] | [.., "catch", "(", _, ")"]
        ) {
            keywords = &["when"];
        } else if tokens.last() == Some(&"}")
            && let Some((open, _)) = call_args(&tokens[..tokens.len() - 1])
        {
            let previous = &tokens[..open];
            if previous.last() == Some(&"try")
                || previous
                    .iter()
                    .rev()
                    .take_while(|t| !matches!(**t, "{" | "}" | ";"))
                    .any(|t| *t == "catch")
            {
                keywords = &["catch", "finally"];
            }
        }
        if keywords.is_empty()
            && (tokens.is_empty()
                || tokens.last() == Some(&";")
                || prefix[..start]
                    .trim_end_matches([' ', '\t'])
                    .ends_with('\n')
                    && call_args(&tokens).is_none())
        {
            keywords = &["try", "throw"];
        }
        if keywords.iter().any(|word| word.starts_with(needle)) {
            for keyword in keywords {
                offer(keyword, "")
            }
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
    }
    #[cfg(feature = "lsp")]
    if let Some(names) = handler_parameters(s, start, end, &tokens, &project) {
        for name in names {
            offer(&name, ": ");
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    // Rules of a `type … with [base] { }` declaration.
    if let Some((base, used)) = rule_keys(&tokens)
        && (matches!(tokens.last(), Some(&("{" | "," | ";")))
            || prefix[..start]
                .trim_end_matches([' ', '\t'])
                .ends_with('\n'))
    {
        let flags = if base == "string" {
            &["trim", "lower", "upper"][..]
        } else {
            &[]
        };
        for name in ["min", "max", "oneOf", "not", "tidy", "check"] {
            if !used.contains(&name) && (name != "not" || !used.contains(&"oneOf")) {
                offer(name, ": ");
            }
        }
        for name in flags {
            if !used.contains(name) {
                offer(name, "");
            }
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    // Keys of an annotated interface literal, required fields first.
    if let Some((ty, used)) = literal_keys(&tokens) {
        let graph = project(&decls);
        if let Some(d) =
            declaration(&decls, graph.as_deref(), 0, &ty).filter(|d| d.base == "interface")
        {
            let local = declared_here(&decls, d);
            let fresh = |name: &&String| {
                !used.contains(&name.as_str()) && (local || d.access(name).is_none())
            };
            let names = d.members.iter().map(|(name, _)| name).filter(fresh);
            let (optional, required): (Vec<_>, Vec<_>) =
                names.partition(|n| d.optional.contains(n));
            for name in required.into_iter().chain(optional) {
                offer(name, ": ");
            }
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
    }
    #[cfg(feature = "lsp")]
    if let Some(names) = models::names(s, start, end, &tokens, &project) {
        for (name, suffix) in names {
            offer(&name, suffix);
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    #[cfg(feature = "lsp")]
    if let Some(names) = models::starts(s, start, &tokens, &project) {
        for (name, suffix) in names {
            offer(&name, suffix);
        }
        // Only a field follows `and`, `or` and `not` in a condition.
        if matches!(tokens.last(), Some(&("and" | "or" | "not"))) {
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
    }
    if let Some(names) = declared_names(s, start, &tokens, &decls, &project) {
        for (name, suffix) in names {
            offer(&name, suffix);
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    let parens = if after.starts_with('(') { "" } else { "()" };
    if let Some((names, bare)) = fitting(s, start, end, &tokens, &project) {
        for name in names {
            offer(&name, parens);
        }
        if !bare {
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
    }
    let contract = contract_site(s, start, &tokens, after, &project);
    if let Some(ContractSite::Names(names)) = contract {
        for name in names {
            offer(&name, "");
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    if test_source
        && !needle.is_empty()
        && "assert".starts_with(needle)
        && (tokens.is_empty()
            || matches!(tokens.last(), Some(&";" | &"{"))
            || prefix[..start]
                .trim_end_matches([' ', '\t'])
                .ends_with('\n')
                && call_args(&tokens).is_none())
    {
        offer("assert", parens);
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    // `value->withHidden([.` offers the declared fields of `value`.
    if tokens.last() == Some(&".")
        && let Some(open) = tokens.iter().rposition(|t| *t == "[")
        && let [.., receiver, "->", "withHidden", "("] = &tokens[..open]
        && tokens[open + 1..].iter().all(|t| !matches!(*t, "]" | ")"))
    {
        let Some(tree) = member_tree(s, start, &tokens) else {
            return Ok(empty);
        };
        let graph = project(&tree);
        let rule = match completion_site(&tree, start, Some((receiver, "->")), graph.as_deref()) {
            Some(Site::Kind(kind, None)) => kind
                .strip_suffix("[]")
                .and_then(|item| declaration(&tree, graph.as_deref(), 0, item)),
            Some(Site::Kind(_, rule)) => rule,
            _ => None,
        };
        for (name, _) in rule.map_or(&[][..], |rule| &rule.members) {
            // A private field is never written out.
            if rule.and_then(|rule| rule.access(name)) != Some(true) {
                offer(name, "");
            }
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    // Inside `Page<` of a written type, offer the declared types.
    if generic_arguments(&tokens) {
        for stmt in &decls {
            if let S::Type(d) = &stmt.kind {
                offer(&d.name, "");
            }
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    // `type Pet = Cat | `: offer the file's structs and those it imports.
    if union_members(&tokens) {
        let graph = project(&decls);
        let plain = |d: &Refinement| d.base == "interface" && !d.error && d.contract.is_empty();
        for stmt in &decls {
            if let S::Type(d) = &stmt.kind
                && plain(d)
                && !d.name.contains('#')
                && !tokens
                    .iter()
                    .rev()
                    .take_while(|t| **t != "=")
                    .any(|t| **t == d.name)
            {
                offer(&d.name, "");
            }
        }
        if let Some(g) = &graph {
            for (alias, &owner) in &g[0].imports {
                if !syntax::is_hidden_alias(alias)
                    && g[owner]
                        .stmts
                        .iter()
                        .any(|s| matches!(&s.kind, S::Type(d) if d.export && plain(d)))
                {
                    offer(alias, ".");
                }
            }
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    // At the start of a `match` arm, offer an arm for each enum member the
    // match does not yet name.
    if let Some((subject, qualifier, named)) = match_arms(&tokens)
        && (matches!(tokens.last(), Some(&("{" | ",")))
            || prefix[..start]
                .trim_end_matches([' ', '\t'])
                .ends_with('\n'))
        && let Some(tree) = recover(&s[..start], &tokens, "_ => null")
    {
        let graph = project(&tree);
        if let Some(Site::Kind(_, Some(rule))) =
            completion_site(&tree, start, Some((subject, "->")), graph.as_deref())
            && rule.base == syntax::UNION
        {
            if let Some(ids) = id_arms(rule, graph.as_deref()) {
                let ends = arm_ends(&tokens).into_iter();
                let named: Vec<_> = ends.filter_map(|at| arm_struct(&tokens[..at])).collect();
                for (id, _) in ids.iter().filter(|(id, _)| !named.contains(id)) {
                    offer(id, "");
                }
                return Ok(json!({"items":items,"start":start,"end":end}));
            }
            let ends = arm_ends(&tokens).into_iter();
            let named: Vec<_> = ends.map(|at| tokens[at - 1]).collect();
            // A library's struct is written with the alias the first arm uses.
            let prefix = qualifier.map_or(String::new(), |alias| alias + ".");
            for (_, ty) in &rule.members {
                let last = ty.rsplit('.').next().unwrap_or(ty);
                if named.contains(&last) {
                    continue;
                }
                match ty.contains('.') {
                    true => offer(ty, ""),
                    false => offer(&format!("{prefix}{ty}"), ""),
                }
            }
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
        if let Some(Site::Kind(_, Some(rule))) =
            completion_site(&tree, start, Some((subject, "->")), graph.as_deref())
            && rule.base == "enum"
        {
            let kind = qualifier.unwrap_or_else(|| rule.name.clone());
            for (member, payload) in &rule.members {
                if named.contains(&(rule.name.as_str(), member.as_str())) {
                    continue;
                }
                let fields: Vec<&str> = declaration(&tree, graph.as_deref(), 0, payload)
                    .filter(|_| payload.contains('#'))
                    .map_or(vec![], |d| {
                        let names = d.members.iter().map(|(n, _)| n.as_str());
                        names.filter(|n| !n.starts_with('#')).collect()
                    });
                if fields.is_empty() {
                    offer(&format!("{kind}.{member}"), "");
                } else {
                    offer(&format!("{kind}.{member}({})", fields.join(", ")), "");
                }
            }
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
    }
    let mut label = None;
    if matches!(tokens.as_slice(), [.., ":"] | [.., ")", "->"]) {
        let Some(tree) = member_tree(s, start, &tokens).or_else(|| match &contract {
            Some(ContractSite::Args(_, _, _, tree)) => Some(tree.clone()),
            _ => None,
        }) else {
            return Ok(empty);
        };
        if matches!(
            completion_site(&tree, start, None, None),
            Some(Site::Annotation)
        ) {
            let dotted = after.starts_with('.');
            if !dotted {
                for stmt in &tree {
                    if let S::Type(d) = &stmt.kind
                        && d.base != "json"
                    {
                        offer(&d.name, "");
                    }
                }
            }
            if let Some(graph) = project(&tree) {
                // Named blocks can declare types, such as `model Book`.
                if !dotted {
                    for stmt in &graph[0].stmts {
                        if let S::Type(d) = &stmt.kind {
                            offer(&d.name, "");
                        }
                    }
                }
                if let Some(builder) = builder_at(&tree, start)
                    && let Some(&owner) = graph[0].imports.get(&builder.alias)
                    && let Some(ty) = functions(&graph[owner].stmts, true)
                        .find(|f| f.name == "block")
                        .and_then(|f| f.result.as_deref())
                    && declaration(&tree, Some(&graph), owner, ty)
                        .is_some_and(|d| d.base == "interface")
                {
                    offer(ty, "");
                }
                if !dotted {
                    for (name, alias) in &graph[0].named {
                        let owner = graph[0].imports.get(alias);
                        if owner.is_some_and(|&o| {
                            graph[o]
                                .stmts
                                .iter()
                                .any(|s| matches!(&s.kind, S::Type(d) if d.name == *name))
                        }) {
                            offer(name, "");
                        }
                    }
                }
                for (alias, &owner) in &graph[0].imports {
                    if syntax::is_hidden_alias(alias) {
                        continue;
                    }
                    if graph[owner]
                        .stmts
                        .iter()
                        .any(|s| matches!(&s.kind, S::Type(d) if d.export))
                    {
                        offer(alias, if dotted { "" } else { "." });
                    }
                }
            }
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
        if let [.., "(" | "," | "{", name, ":"] = tokens.as_slice() {
            label = Some(*name);
            tokens.truncate(tokens.len() - 2);
        } else if tokens.last() == Some(&":") {
            return Ok(empty);
        }
    }
    if let Some(names) = patterns::names(&tokens) {
        for name in names {
            offer(&name, "");
        }
        return Ok(json!({"items":items,"start":start,"end":end}));
    }
    if let [.., receiver, op @ ("." | "?." | "->")] = tokens.as_slice() {
        let Some(tree) = member_tree(s, start, &tokens) else {
            return Ok(empty);
        };
        // `datetime.now()`. The text before the cursor names no such variable.
        if *op == "."
            && !matches!(tokens.as_slice(), [.., "." | "->" | "?.", _, _])
            && let Some(call) = compiler::moments::type_call(receiver)
            && !tokens
                .windows(2)
                .any(|t| matches!(t[0], "let" | "var") && t[1] == *receiver)
        {
            offer(call, parens);
        }
        if *op == "->" && caught(s, start, &tokens, receiver) {
            offer("where", parens);
        }
        let graph = project(&tree);
        let target = match tokens.as_slice() {
            // `cards.Card.Action.` names an enum an imported block declares.
            [.., alias, ".", outer, ".", name, "."]
                if outer_enum(&tree, graph.as_deref(), alias, outer, name).is_some() =>
            {
                outer_enum(&tree, graph.as_deref(), alias, outer, name).map(Site::Fields)
            }
            [.., "." | "?." | "->", _, ".", _, "."] => return Ok(empty),
            [.., alias, ".", name, "."] => {
                let ty = format!("{alias}.{name}");
                let enumeration =
                    declaration(&tree, graph.as_deref(), 0, &ty).filter(|d| d.base == "enum");
                let Some(d) = enumeration else {
                    let site = completion_site(&tree, start, Some((name, op)), graph.as_deref());
                    let types = matches!(site, Some(Site::Annotation));
                    for name in nested_structs(&tree, graph.as_deref(), &ty) {
                        offer(name, if types { "" } else { parens });
                    }
                    for (name, call) in component_members(&tree, graph.as_deref(), &ty) {
                        if !(call && types) {
                            offer(name, if call { parens } else { "" });
                        }
                    }
                    if !types && reads_form(&tree, graph.as_deref(), &ty) {
                        offer("fromForm", parens);
                    }
                    return Ok(json!({"items":items,"start":start,"end":end}));
                };
                Some(Site::Fields(d))
            }
            [.., ")", "->", _, "."] => Some(Site::Annotation),
            [.., "." | "?." | "->", _, _] => return Ok(empty),
            _ => completion_site(&tree, start, Some((receiver, op)), graph.as_deref()),
        };
        // Inside an arm, a matched union reads as the struct the arm names.
        let target = match target {
            Some(Site::Kind(kind, Some(rule))) if rule.base == syntax::UNION => {
                let ids = id_arms(rule, graph.as_deref());
                let arm =
                    narrowed_arm(&tokens[..tokens.len() - 2], receiver).and_then(
                        |name| match ids {
                            Some(ids) => ids.into_iter().find(|(id, _)| *id == name)?.1,
                            None => declaration(&tree, graph.as_deref(), 0, &name),
                        },
                    );
                match arm {
                    Some(arm) if *op == "->" => Some(Site::Kind("map", Some(arm))),
                    Some(arm) => Some(Site::Fields(arm)),
                    None if *op == "->" => {
                        offer("toJson", parens);
                        Some(Site::Kind(kind, Some(rule)))
                    }
                    None => {
                        for name in shared_fields(&tree, graph.as_deref(), rule) {
                            offer(name, "");
                        }
                        return Ok(json!({"items":items,"start":start,"end":end}));
                    }
                }
            }
            target => target,
        };
        // `App` is bound to its block, and stands for its values.
        #[cfg(feature = "host")]
        if *op == "."
            && let Some(g) = graph.as_deref()
            && compiler::is_settings(g, 0, receiver)
        {
            for (name, _) in component_members(&tree, Some(g), receiver) {
                offer(name, "");
            }
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
        match target {
            // A behaviour contract exposes only its own methods.
            Some(Site::Kind(_, Some(rule))) if *op == "->" && !rule.contract.is_empty() => {
                for sig in &rule.contract {
                    offer(&sig.name, parens)
                }
            }
            Some(Site::Kind(kind, rule)) if *op == "->" => {
                let methods = graph
                    .as_deref()
                    .map(|g| extensions(g, kind, rule))
                    .unwrap_or_default();
                // A set has the methods of its list, except those that add to
                // one, and four of its own.
                let set = kind == "set" || kind.starts_with("set<");
                if set {
                    for name in ["add", "union", "intersect", "difference"] {
                        offer(name, parens)
                    }
                }
                for (recv, n, _, _) in crate::domain::methods() {
                    let adds = matches!(n, "push" | "prepend" | "insert" | "replaceAt");
                    let fits = compiler::accepts_receiver(recv, if set { "list" } else { kind });
                    if fits && !(set && adds) && !methods.contains_key(n) {
                        offer(n, parens)
                    }
                }
                // This file's own `self:` functions.
                for f in functions(&tree, false) {
                    if f.params.first().is_some_and(|p| {
                        p.name == "self" && compiler::accepts_receiver(&p.ty, kind)
                    }) {
                        offer(&f.name, parens)
                    }
                }
                if kind == "hidden" {
                    for name in ["reveal", "isHidden", "type"] {
                        offer(name, parens)
                    }
                }
                let hides =
                    |d: &Refinement| d.members.iter().any(|(_, t)| t.starts_with("hidden "));
                let item = kind
                    .strip_suffix("[]")
                    .and_then(|item| declaration(&tree, graph.as_deref(), 0, item));
                if rule.or(item).is_some_and(hides) {
                    offer("withHidden", parens)
                }
                if let Some(rule) = rule {
                    if let Some(block) = functions(&tree, true).find(|f| {
                        f.name == "block"
                            && f.result
                                .as_deref()
                                .and_then(|ty| declaration(&tree, graph.as_deref(), 0, ty))
                                .is_some_and(|d| std::ptr::eq(d, rule))
                    }) {
                        for hook in
                            functions(&tree, true).filter(|f| compiler::receiver_hook(block, f))
                        {
                            if let Some(name) = deferred_name(&hook.name) {
                                offer(&name, parens);
                            }
                        }
                    }
                    let prefix = format!("#{}.", rule.name);
                    for f in functions(&tree, false) {
                        if let Some(name) = f.name.strip_prefix(&prefix) {
                            offer(name, parens)
                        }
                    }
                    // Methods of the interfaces it composes, nearest first.
                    #[cfg(feature = "lsp")]
                    {
                        let home = |d: &Refinement| {
                            graph.as_deref().and_then(|g| {
                                g.iter().position(|m| {
                                    m.stmts.iter().any(
                                        |s| matches!(&s.kind, S::Type(t) if std::ptr::eq(t, d)),
                                    )
                                })
                            })
                        };
                        let mut queue = vec![rule];
                        let mut next = 0;
                        while let Some(&current) = queue.get(next).filter(|_| next < 32) {
                            next += 1;
                            let owner = home(current).unwrap_or(0);
                            for name in &current.with {
                                let Some(part) = declaration(&tree, graph.as_deref(), owner, name)
                                else {
                                    continue;
                                };
                                if queue.iter().any(|d| std::ptr::eq(*d, part)) {
                                    continue;
                                }
                                queue.push(part);
                                let stmts = match (graph.as_deref(), home(part)) {
                                    (Some(g), Some(module)) => g[module].stmts.as_slice(),
                                    _ => tree.as_slice(),
                                };
                                let prefix = format!("#{}.", part.name);
                                for f in functions(stmts, false) {
                                    if let Some(method) = f.name.strip_prefix(&prefix) {
                                        offer(method, parens)
                                    }
                                }
                            }
                        }
                    }
                }
                for (name, method) in methods {
                    if matches!(method, Extension::Export(..)) {
                        offer(&name, parens)
                    }
                }
            }
            Some(Site::Kind("#exception", _)) => {
                for field in ["type", "message", "value", "cause", "code"] {
                    offer(field, "")
                }
            }
            Some(Site::Kind(kind, _)) => {
                for (recv, n, _) in fields() {
                    if recv == kind {
                        offer(n, "")
                    }
                }
            }
            Some(Site::Entries(E::Map(entries, _))) => {
                for (name, _) in entries {
                    offer(name, "")
                }
            }
            Some(Site::Fields(rule)) => {
                // `private` members are read only in the declaring file.
                let local = declared_here(&decls, rule);
                // A nested variant `Parent.Name` also has its parent's.
                let nested = rule.name.split_once('.').filter(|_| rule.base != "enum");
                let nested = nested.filter(|(_, name)| !name.contains('.'));
                let parent = nested.and_then(|(parent, _)| {
                    [tree.as_slice(), decls.as_slice()]
                        .into_iter()
                        .chain(
                            graph
                                .iter()
                                .flat_map(|g| g.iter().map(|m| m.stmts.as_slice())),
                        )
                        .find(|stmts| {
                            stmts
                                .iter()
                                .any(|s| matches!(&s.kind, S::Type(d) if std::ptr::eq(d, rule)))
                        })?
                        .iter()
                        .find_map(|s| match &s.kind {
                            S::Type(d) if d.name == parent => Some(d),
                            _ => None,
                        })
                });
                for decl in std::iter::once(rule).chain(parent) {
                    for (name, _) in &decl.members {
                        if local || decl.access(name) != Some(true) {
                            offer(name, "")
                        }
                    }
                }
                if rule.base == "enum" && !rule.members.iter().any(|(_, r)| r.contains('#')) {
                    offer("values", "");
                }
            }
            target if *op == "." => {
                let annotation = matches!(target, Some(Site::Annotation));
                if let Some(g) = graph.as_deref()
                    && let Some(&owner) = g[0].imports.get(*receiver)
                {
                    for stmt in &g[owner].stmts {
                        match &stmt.kind {
                            S::Type(d)
                                if d.export
                                    && (annotation && d.base != "json" || d.base == "enum") =>
                            {
                                offer(&d.name, "")
                            }
                            S::Fn(f) if f.export && !annotation => offer(&f.name, parens),
                            S::Constant { name, .. } if !annotation => offer(name, ""),
                            _ => {}
                        }
                    }
                } else if annotation || !matches!(target, Some(Site::Kind(..))) {
                    for name in nested_structs(&tree, graph.as_deref(), receiver) {
                        offer(name, if annotation { "" } else { parens });
                    }
                    for (name, call) in component_members(&tree, graph.as_deref(), receiver) {
                        if !(call && annotation) {
                            offer(name, if call { parens } else { "" });
                        }
                    }
                }
                if !annotation
                    && let Some(d) = declaration(&tree, graph.as_deref(), 0, receiver)
                    && d.base == "enum"
                {
                    for (name, _) in &d.members {
                        offer(name, "")
                    }
                    // A tagged enum reads wire data with `Enum.decode(x)`.
                    if d.members.iter().any(|(_, record)| record.contains('#')) {
                        offer("decode", "")
                    } else {
                        offer("values", "")
                    }
                }
                if !annotation && reads_form(&tree, graph.as_deref(), receiver) {
                    offer("fromForm", parens)
                }
            }
            _ => {}
        }
    } else {
        let negated = tokens.last() == Some(&"not");
        if negated {
            tokens.pop();
        }
        let sibling = matches!(tokens.last(), Some(&")" | &"}" | &";"))
            || !matches!(tokens.last(), Some(&"{" | &"(" | &","))
                && prefix[..start]
                    .trim_end_matches([' ', '\t'])
                    .ends_with('\n');
        if matches!(tokens.last(), Some(&"[" | &"," | &"=>" | &"return" | &"="))
            && (tokens.last() != Some(&",") || call_args(&tokens).is_none())
            && let Some(tree) = member_tree(s, start, &tokens)
            && let Some(builder) = builder_at(&tree, start)
            && let Some(g) = project(&tree)
            && let Some(&owner) = g[0].imports.get(&builder.alias)
        {
            if let Some(Site::Call(_, scope)) = completion_site(&tree, start, None, None) {
                for stmt in &g[owner].stmts {
                    if let S::Constant { name, .. } = &stmt.kind
                        && !shadowed(&tree, start, None, &scope, name)
                    {
                        offer(name, "")
                    }
                }
            }
            return Ok(json!({"items":items,"start":start,"end":end}));
        }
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
        let mut graph = Vec::new();
        let mut param_owner = 0;
        let mut members = None;
        let mut app_children = false;
        let mut contract_tree = None;
        let params = match target {
            _ if contract.is_some() => {
                let Some(ContractSite::Args(g, owner, ref params, tree)) = contract else {
                    unreachable!()
                };
                graph = g;
                param_owner = owner;
                contract_tree = Some(tree);
                Some(params.as_slice())
            }
            [.., "." | "?." | "->", _] if block => return Ok(empty),
            [.., "." | "?." | "->", _, "->", _] => return Ok(empty),
            [.., receiver, "->", name] => {
                let Some(tree) = member_tree(s, start, &tokens) else {
                    return Ok(empty);
                };
                graph = project(&tree).unwrap_or_default();
                let modules = (!graph.is_empty()).then_some(graph.as_slice());
                let Some(Site::Kind(kind, rule)) =
                    completion_site(&tree, start, Some((receiver, "->")), modules)
                else {
                    return Ok(empty);
                };
                let method = modules.and_then(|g| extensions(g, kind, rule).remove(*name));
                if method.is_none()
                    && label.is_none()
                    && let Some((position, _, words)) = compiler::method_words(kind, name)
                {
                    let Some(Site::Call(E::Method(_, actual, _, _), scope)) =
                        completion_site(&tree, start, None, modules)
                    else {
                        return Ok(empty);
                    };
                    if negated || actual != name || args.len() != position {
                        return Ok(empty);
                    }
                    for word in words {
                        if !shadowed(&tree, start, modules, &scope, word) {
                            offer(word, "")
                        }
                    }
                    return Ok(json!({"items":items,"start":start,"end":end}));
                }
                if method.is_none()
                    && label.is_none()
                    && let Some((offset, flags)) = compiler::method_flags(kind, name)
                {
                    let Some(Site::Call(E::Method(_, actual, _, _), scope)) =
                        completion_site(&tree, start, None, modules)
                    else {
                        return Ok(empty);
                    };
                    if actual != name
                        || args.len() < offset
                        || args.len() >= offset + flags.len()
                        || args[..offset]
                            .iter()
                            .any(|arg| matches!(**arg, [_, ":", ..]))
                    {
                        return Ok(empty);
                    }
                    let bound = |n: &str| shadowed(&tree, start, modules, &scope, n);
                    let mut used = Vec::new();
                    for (i, arg) in args.iter().skip(offset).enumerate() {
                        let slot = match *arg {
                            [name, ":", ..] => *name,
                            [n] | ["not", n] if flags.contains(n) && !bound(n) => *n,
                            _ => flags[i],
                        };
                        if !flags.contains(&slot) || used.contains(&slot) {
                            return Ok(empty);
                        }
                        used.push(slot);
                    }
                    for flag in flags {
                        if !used.contains(flag) && (!bound(flag) || after.starts_with(':')) {
                            offer(flag, "")
                        }
                    }
                    return Ok(json!({"items":items,"start":start,"end":end}));
                }
                let Some(Extension::Export(_, owner, fun)) = method else {
                    return Ok(empty);
                };
                param_owner = owner;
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
                param_owner = owner;
                functions(&graph[owner].stmts, true)
                    .find(|f| f.name == *name)
                    .map(|f| f.params.as_slice())
            }
            [.., name] if !block && listed_alias(&decls, name).is_some() => {
                let Some(g) = project(&syntax::parse(s).unwrap_or(decls)) else {
                    return Ok(empty);
                };
                graph = g;
                let Some(owner) = listed_owner(&graph, name) else {
                    return Ok(empty);
                };
                param_owner = owner;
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
                    // F17: the entry's `app { … }` block lists project files.
                    let tree = tree.as_deref().unwrap();
                    // Only a top-level statement can hold the app block.
                    let top = tree.iter().any(|st| {
                        matches!(st.kind, S::Expr(_)) && st.start <= start && start <= st.end
                    });
                    if alias == "bootstrap"
                        && top
                        && !tree.iter().any(
                            |s| matches!(&s.kind, S::Import { alias, .. } if alias == "bootstrap"),
                        )
                    {
                        // The caret placeholder may parse as a field list.
                        if matches!(site, BlockSite::Members(_) | BlockSite::Fields)
                            && (!sibling
                                || s[..start].trim_end_matches([' ', '\t']).ends_with('\n'))
                        {
                            app_children = true;
                            Some(&[][..])
                        } else {
                            return Ok(empty);
                        }
                    } else {
                        let Some(g) = project(tree) else {
                            return Ok(empty);
                        };
                        graph = g;
                        let Some(&owner) = graph[0].imports.get(alias) else {
                            return Ok(empty);
                        };
                        param_owner = owner;
                        let library = &graph[owner].stmts;
                        let Some(init) = functions(library, true).find(|f| f.name == "block")
                        else {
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
                                .find(|f| {
                                    scoped && f.name == child && compiler::scope_child(init, f)
                                })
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
                                    let Some((open, mut header)) = call_args(&target[..at - 1])
                                    else {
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
            }
            _ => return Ok(empty),
        };
        let Some(params) = params else {
            return Ok(empty);
        };
        // Another file's constructor never takes its `private` fields.
        let shown: Vec<syntax::Param>;
        let params = match graph.get(param_owner).filter(|_| param_owner != 0) {
            Some(module) => {
                let record = functions(&module.stmts, false)
                    .find(|f| std::ptr::eq(f.params.as_slice(), params))
                    .and_then(|f| declaration(&[], Some(&graph), param_owner, &f.name));
                match record {
                    Some(rule) => {
                        shown = params
                            .iter()
                            .filter(|p| rule.access(&p.name) != Some(true))
                            .cloned()
                            .collect();
                        shown.as_slice()
                    }
                    None => params,
                }
            }
            None => params,
        };
        let mut used = Vec::new();
        let mut named = false;
        for (i, arg) in args.iter().enumerate() {
            let explicit = match *arg {
                [name, ":", ..] | ["not", name] => Some(*name),
                [flag] if params.iter().any(|p| p.name == *flag && p.ty == "bool") => Some(*flag),
                _ => None,
            };
            named |= explicit.is_some();
            if let Some(p) = explicit
                .and_then(|n| params.iter().find(|p| p.name == n))
                .or_else(|| params.get(i))
            {
                used.push(p)
            }
        }
        let expected = if let Some(label) = label {
            params.iter().find(|p| p.name == label)
        } else if !named && !negated && !block && !after.starts_with(':') {
            params.get(args.len()).filter(|p| p.group.is_none())
        } else {
            None
        };
        if let Some(p) = expected
            && !used
                .iter()
                .any(|u| u.name == p.name || p.group.is_some() && p.group == u.group)
            && let Some(tree) = contract_tree.or_else(|| member_tree(s, start, &tokens))
            && let Some(Site::Call(_, scope)) = completion_site(&tree, start, None, None)
        {
            let local_graph = if graph.is_empty() && p.ty.contains('.') {
                project(&tree)
            } else {
                None
            };
            let modules = local_graph
                .as_deref()
                .or_else(|| (!graph.is_empty()).then_some(graph.as_slice()));
            if let Some(d) = declaration(&tree, modules, param_owner, p.ty.trim_end_matches('?'))
                .filter(|d| d.base == "enum" || d.one_of)
            {
                // A library literal must stay data when inserted into a
                // double-quoted string, even if it contains interpolation.
                for choice in &d.choices {
                    match &choice.kind {
                        E::Str(value) => {
                            offer(&json!(value).to_string().replace('{', r"\u007b"), "")
                        }
                        E::Handle(value) => offer(value, ""),
                        E::Int(n) => offer(&n.to_string(), ""),
                        E::Unary(op, x) if op == "-" => {
                            if let E::Int(n) = x.kind {
                                offer(&format!("-{n}"), "");
                            }
                        }
                        _ => {}
                    }
                }
                for (word, _) in &d.members {
                    if !shadowed(&tree, start, modules, &scope, word) {
                        offer(word, "")
                    }
                }
            }
        }
        if label.is_some() {
            return Ok(json!({"items":items,"start":start,"end":end}));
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
        if app_children {
            for child in ["routes", "policies"] {
                offer(child, parens);
            }
        }
    }
    Ok(json!({"items":items,"start":start,"end":end}))
}
