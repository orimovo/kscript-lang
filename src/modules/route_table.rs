//! Every route of a program with its method, guards and the types of its
//! handler, for `routes.table()` of `kscript/routes` and `kscript routes`.
//! It reads declarations only: no library or application code runs. A library
//! opts in with `tableJson(): string`, and the data is built only when the
//! program asks for it.
use super::{Module, Result};
use crate::json::json;
use crate::{
    naming::{Item, visit},
    syntax::{self, Child, E, Expr, Function, Param, Refinement, S, Stmt},
};
use serde_json::{Map, Value};

const VERBS: [&str; 7] = ["get", "head", "post", "put", "patch", "delete", "options"];
const ROUTES: usize = 512;
const DEPTH: usize = 8;
/// Types named in one table, over all its routes. A type that holds itself, or
/// many of the next, would grow without this.
const NODES: usize = 20_000;

/// The library that opts in.
fn contract(module: &Module) -> bool {
    module.stmts.iter().any(|stmt| {
        matches!(&stmt.kind, S::Fn(f) if f.export && f.name == "tableJson"
            && f.params.is_empty() && f.result.as_deref() == Some("string"))
    })
}

fn declared<'a>(graph: &'a [Module], at: usize, name: &str) -> Option<(usize, &'a Refinement)> {
    let (at, name) = match name.split_once('.') {
        Some((alias, name)) => (*graph[at].imports.get(alias)?, name),
        None => match graph[at].named.get(name) {
            Some(alias) => (*graph[at].imports.get(alias)?, name),
            None => (at, name),
        },
    };
    graph[at].stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Type(d) if d.name == name => Some((at, d)),
        _ => None,
    })
}

fn function<'a>(graph: &'a [Module], at: usize, value: &Expr) -> Option<(usize, &'a Function)> {
    let (at, name) = match &value.kind {
        E::Name(name) => match graph[at].named.get(name) {
            Some(alias) => (*graph[at].imports.get(alias)?, name),
            None => (at, name),
        },
        E::Property(alias, name, false, _) => match &alias.kind {
            E::Name(alias) => (*graph[at].imports.get(alias)?, name),
            _ => return None,
        },
        _ => return None,
    };
    graph[at].stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Fn(f) if f.name == *name => Some((at, f)),
        _ => None,
    })
}

/// Where a type is being written: the types it is inside of, and what is left
/// of [`NODES`].
struct Types<'a> {
    graph: &'a [Module],
    inside: Vec<(usize, String)>,
    left: usize,
}

/// A JSON Schema for a written type. An unknown one says nothing, and so does
/// one past the limit.
fn schema(types: &mut Types, at: usize, ty: &str, output: bool) -> Value {
    let Some(left) = types.left.checked_sub(1) else {
        return json!({});
    };
    types.left = left;
    let graph = types.graph;
    let mut ty = ty.trim().trim_end_matches('?');
    ty = ty.strip_prefix("hidden ").unwrap_or(ty);
    ty = ty.strip_prefix("private ").unwrap_or(ty);
    let item = ty.strip_suffix("[]").or_else(|| {
        let inner = ty.strip_prefix("list<")?;
        inner.strip_suffix('>')
    });
    if let Some(item) = item {
        let items = schema(types, at, item, output);
        return json!({"type":"array","items":items});
    }
    if let Some(item) = crate::refinement::entry(ty) {
        let values = schema(types, at, item, output);
        return json!({"type":"object","additionalProperties":values});
    }
    match ty {
        "int" => return json!({"type":"integer"}),
        "float" | "decimal" => return json!({"type":"number"}),
        "bool" => return json!({"type":"boolean"}),
        "string" | "slug" | "uuid" | "email" | "url" => return json!({"type":"string"}),
        "date" => return json!({"type":"string","format":"date"}),
        "datetime" => return json!({"type":"string","format":"date-time"}),
        "list" => return json!({"type":"array","items":{}}),
        "map" => return json!({"type":"object"}),
        _ => {}
    }
    let Some((owner, declared)) = declared(graph, at, ty) else {
        return json!({});
    };
    let place = (owner, declared.name.clone());
    // Inside itself, or deep inside others, a type is only named.
    if types.inside.len() >= DEPTH || types.inside.contains(&place) {
        return json!({"type":"object"});
    }
    if declared.base == "enum" {
        let members: Vec<&str> = declared.members.iter().map(|m| m.0.as_str()).collect();
        return json!({"type":"string","enum":members});
    }
    // JSON writes a struct with a reader as its one field. The check for a
    // type inside itself stands above.
    if let Some(reader) = &declared.reader
        && let Some((_, kind)) = declared.members.iter().find(|m| m.0 == reader.field)
    {
        types.inside.push(place);
        let value = schema(types, owner, kind, output);
        types.inside.pop();
        return value;
    }
    if !matches!(declared.base.as_str(), "interface" | "struct" | "map") {
        // A rule may name a const. The compiler refuses one that it cannot.
        let found = super::named_rules::named_values(graph, owner, declared, (0, 0));
        let declared = match &found {
            Ok(found) => &**found,
            Err(_) => declared,
        };
        types.inside.push(place);
        let mut base = schema(types, owner, &declared.base, output);
        types.inside.pop();
        let [low, high] = match base["type"].as_str() {
            Some("string") => ["minLength", "maxLength"],
            Some("array") => ["minItems", "maxItems"],
            _ => ["minimum", "maximum"],
        };
        // JSON Schema has no keyword for the bounds of money or time.
        let bounds = [(low, declared.min, 0), (high, declared.max, 1)];
        for (key, given, side) in bounds {
            match &declared.written[side] {
                Some(written) => {
                    if let Ok(number) = written.parse::<f64>() {
                        base[key] = json!(number);
                    }
                }
                None => {
                    if let Some(given) = given {
                        base[key] = json!(given);
                    }
                }
            }
        }
        return base;
    }
    types.inside.push(place);
    let mut properties = Map::new();
    let mut required = vec![];
    let included = declared.with.iter().filter_map(|name| {
        let found = self::declared(graph, owner, name)?;
        Some(found)
    });
    for (owner, part) in included.chain([(owner, declared)]) {
        for (name, ty) in &part.members {
            // A response never holds what is hidden or private.
            if output && (ty.starts_with("hidden ") || ty.starts_with("private ")) {
                continue;
            }
            let value = schema(types, owner, ty, output);
            properties.insert(name.clone(), value);
            if !ty.ends_with('?') && !part.optional.contains(name) {
                required.push(json!(name));
            }
        }
    }
    types.inside.pop();
    json!({"type":"object","properties":properties,"required":required})
}

/// A literal value, for `->meta({..})`.
fn literal(value: &Expr) -> Value {
    match &value.kind {
        E::Str(text) => json!(text),
        E::Int(n) => json!(n),
        E::Bool(b) => json!(b),
        E::List(items) => Value::Array(items.iter().map(literal).collect()),
        E::Map(entries, _) => {
            // Inserted one by one: `collect` brings a sort of its own.
            let mut object = serde_json::Map::new();
            for (key, value) in entries {
                object.insert(key.clone(), literal(value));
            }
            Value::Object(object)
        }
        _ => Value::Null,
    }
}

fn written(value: &Expr) -> Option<String> {
    match &value.kind {
        E::Name(name) => Some(name.clone()),
        E::Property(base, name, false, _) => Some(format!("{}.{name}", written(base)?)),
        E::Call(callee, _) => written(callee),
        _ => None,
    }
}

/// What a group or a route says of who may pass.
fn guards(child: &Child) -> impl Iterator<Item = String> + '_ {
    let labelled = child
        .args
        .iter()
        .filter(|a| a.label.as_deref() == Some("use"))
        .filter_map(|a| written(&a.value));
    let modifiers = child
        .modifiers
        .iter()
        .filter(|m| matches!(m.name.as_str(), "can" | "use" | "require"))
        .filter_map(|m| written(&m.args.first()?.value));
    labelled.chain(modifiers)
}

fn path_names(path: &str) -> Vec<&str> {
    path.split('/')
        .filter_map(|part| part.strip_prefix(':'))
        .map(|part| part.split('<').next().unwrap_or(part).trim_end_matches('*'))
        .collect()
}

/// What the handler takes and gives, written into `row`.
fn typed(types: &mut Types, at: usize, f: &Function, path: &str, row: &mut Value) {
    let names = path_names(path);
    let mut params = vec![];
    for name in &names {
        let ty = f.params.iter().find(|p| p.name == *name).map(|p| &p.ty);
        let value = ty.map_or_else(
            || json!({"type":"string"}),
            |ty| schema(types, at, ty, false),
        );
        // A model is read by its key, which the address holds as text.
        let value = match value["type"].as_str() {
            Some("integer" | "number" | "boolean" | "string") => value,
            _ => json!({"type":"string"}),
        };
        params.push(json!({"name":name,"in":"path","required":true,"schema":value}));
    }
    let others = |p: &&Param| !names.contains(&p.name.as_str()) && !p.ty.ends_with("Request");
    for p in f.params.iter().filter(others) {
        let value = schema(types, at, &p.ty, false);
        match value["type"].as_str() {
            Some("object") => row["body"] = value,
            Some(_) => {
                let required = p.default.is_none() && !p.optional && !p.ty.ends_with('?');
                params.push(json!({"name":p.name,"in":"query","required":required,"schema":value}));
            }
            None => {}
        }
    }
    row["params"] = Value::Array(params);
    let Some(result) = f.result.as_deref() else {
        return;
    };
    row["response"] = match result.rsplit('.').next().unwrap_or(result) {
        "Html" | "View" => json!({"type":"text/html","schema":{"type":"string"}}),
        "string" => json!({"type":"text/plain","schema":{"type":"string"}}),
        "Redirect" => {
            row["status"] = json!(303);
            return;
        }
        "Response" => return,
        _ => json!({"type":"application/json","schema":schema(types, at, result, true)}),
    };
}

struct Walk<'a> {
    graph: &'a [Module],
    lib: usize,
    groups: Vec<String>,
    prefix: Vec<String>,
    guards: Vec<String>,
    out: Vec<Value>,
    types: Types<'a>,
}

impl Walk<'_> {
    fn add(
        &mut self,
        method: &str,
        path: &str,
        child: &Child,
        handler: Option<(usize, &Expr)>,
        name: Option<String>,
    ) {
        if self.out.len() >= ROUTES {
            return;
        }
        let mut full = self.prefix.concat();
        full = full.trim_end_matches('/').to_owned();
        if path != "/" || full.is_empty() {
            full.push_str(path);
        }
        let mut all = self.guards.clone();
        all.extend(guards(child));
        let meta = child
            .modifiers
            .iter()
            .find(|m| m.name == "meta")
            .and_then(|m| Some(literal(&m.args.first()?.value)))
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        let mut row = json!({"method":method,"path":full,"name":name,"guards":all,"meta":meta,"params":[],"status":200});
        row["handler"] = json!(handler.and_then(|(_, value)| written(value)));
        match handler.and_then(|(at, value)| function(self.graph, at, value)) {
            Some((at, f)) => typed(&mut self.types, at, f, &full, &mut row),
            None => {
                let names = path_names(&full);
                let params = names.iter().map(|name| {
                    json!({"name":name,"in":"path","required":true,"schema":{"type":"string"}})
                });
                row["params"] = Value::Array(params.collect());
            }
        }
        self.out.push(row);
    }

    fn collect(&mut self, items: &[Child], at: usize) {
        for child in items {
            #[cfg(feature = "host")]
            if child.name == syntax::APP_MODULE {
                let listed = match child.args.first().map(|a| &a.value.kind) {
                    Some(E::Int(module)) => *module as usize,
                    _ => at,
                };
                let before = self.guards.len();
                self.guards.extend(guards(child));
                self.collect(child.children.as_deref().unwrap_or(&[]), listed);
                self.guards.truncate(before);
                continue;
            }
            let first = child.args.first().and_then(|a| a.value.path());
            if self.groups.contains(&child.name) {
                let before = self.guards.len();
                self.guards.extend(guards(child));
                self.prefix
                    .push(first.unwrap_or("").trim_end_matches('/').to_owned());
                let nested: Vec<Child> = match (&child.children, &child.body) {
                    (Some(c), _) => c.clone(),
                    (_, Some(body)) => body.iter().filter_map(Child::from_statement).collect(),
                    _ => vec![],
                };
                self.collect(&nested, at);
                self.prefix.pop();
                self.guards.truncate(before);
                continue;
            }
            let Some(path) = first else { continue };
            let name = child
                .modifiers
                .iter()
                .find(|m| m.name == "name")
                .and_then(|m| written(&m.args.first()?.value));
            if let Some(routes) = super::index::resource(self.graph, self.lib, at, child) {
                let module = child.args.iter().filter(|a| a.label.is_none()).nth(1);
                let Some(alias) = module.and_then(|a| written(&a.value)) else {
                    continue;
                };
                for (action, path) in routes {
                    let method = match action.as_str() {
                        "store" => "post",
                        "update" => "put",
                        "destroy" => "delete",
                        _ => "get",
                    };
                    let handler = Expr {
                        kind: E::Property(
                            Box::new(Expr {
                                kind: E::Name(alias.clone()),
                                start: 0,
                                end: 0,
                            }),
                            action.clone(),
                            false,
                            0,
                        ),
                        start: 0,
                        end: 0,
                    };
                    let name = name
                        .as_deref()
                        .map(|name| super::index::action_name(name, &action));
                    let method = method.to_ascii_uppercase();
                    self.add(&method, &path, child, Some((at, &handler)), name);
                }
                continue;
            }
            let mut positional = child.args.iter().filter(|a| a.label.is_none()).skip(1);
            let second = positional.next();
            let (methods, handler): (Vec<String>, _) = if VERBS.contains(&child.name.as_str()) {
                (vec![child.name.to_ascii_uppercase()], second)
            } else if child.name == "any" {
                let all = ["GET", "POST", "PUT", "PATCH", "DELETE"];
                (all.map(str::to_owned).to_vec(), second)
            } else if child.name == "match" {
                let list = match second.map(|a| &a.value.kind) {
                    Some(E::List(items)) => items
                        .iter()
                        .filter_map(written)
                        .filter_map(|m| Some(m.rsplit('.').next()?.to_owned()))
                        .collect(),
                    _ => vec![],
                };
                (list, positional.next())
            } else {
                continue;
            };
            let handler = handler.map(|a| (at, &a.value));
            for method in methods {
                self.add(&method, path, child, handler, name.clone());
            }
        }
    }
}

/// The rows of every `routes` block of the library `lib`.
fn rows(graph: &[Module], lib: usize) -> Vec<Value> {
    let groups = graph[lib]
        .stmts
        .iter()
        .filter_map(|s| match &s.kind {
            S::Fn(f) if f.export => crate::compiler::scope_member(&f.name, "leave"),
            _ => None,
        })
        .collect();
    let mut walk = Walk {
        graph,
        lib,
        groups,
        prefix: vec![],
        guards: vec![],
        out: vec![],
        types: Types {
            graph,
            inside: vec![],
            left: NODES,
        },
    };
    for (at, module) in graph.iter().enumerate() {
        for stmt in &module.stmts {
            visit(std::slice::from_ref(stmt), &mut |item| {
                if let Item::Expr(Expr {
                    kind: E::Scope(target, _, items),
                    ..
                }) = item
                    && let E::Name(alias) = &target.kind
                    && module.imports.get(alias) == Some(&lib)
                {
                    walk.collect(items, at);
                }
            });
        }
    }
    walk.out
}

/// The routes of a program, for `kscript routes`.
#[cfg(feature = "ide")]
pub(crate) fn all(graph: &[Module]) -> Vec<Value> {
    (0..graph.len())
        .filter(|&lib| contract(&graph[lib]))
        .flat_map(|lib| rows(graph, lib))
        .collect()
}

/// Whether a file beside the library calls `table` on it.
fn asked(graph: &[Module], lib: usize) -> bool {
    graph.iter().enumerate().any(|(at, module)| {
        let mut found = false;
        if at == lib || !module.imports.values().any(|&target| target == lib) {
            return false;
        }
        visit(&module.stmts, &mut |item| {
            if let Item::Expr(Expr {
                kind: E::Property(base, name, ..) | E::Method(base, name, ..),
                ..
            }) = item
                && name == "table"
                && let E::Name(alias) = &base.kind
            {
                found |= module.imports.get(alias) == Some(&lib);
            }
        });
        found
    })
}

pub(super) fn link(graph: &mut [Module]) -> Result<()> {
    for lib in 0..graph.len() {
        if !contract(&graph[lib]) || !asked(graph, lib) {
            continue;
        }
        let data = Value::Array(rows(graph, lib)).to_string();
        for stmt in &mut graph[lib].stmts {
            let (start, end) = (stmt.start, stmt.end);
            if let S::Fn(f) = &mut stmt.kind
                && f.export
                && f.name == "tableJson"
            {
                f.body.truncate(syntax::prefix_count(f));
                let value = Expr {
                    kind: E::Str(data.clone()),
                    start,
                    end,
                };
                f.body.push(Stmt {
                    kind: S::Return(Some(value)),
                    start,
                    end,
                });
            }
        }
    }
    Ok(())
}
