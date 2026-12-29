//! `settings App { port: int = 8080, databaseUrl: hidden string }`: the typed
//! settings of an application. The library decides what a value is. The
//! compiler knows the declared names, holds the committed values to their
//! types and gives `App` the declared type, so that every backend and the
//! debugger read the same thing.
use super::{Compiler, Context, S, Span, err, rule_id, span};
use crate::json::json;
use crate::{
    Result,
    modules::{
        environment::{self, Layer, Sources},
        escaped,
    },
    syntax::{Arg, E, Expr, Function, Stmt},
    values::Val,
    vm::Op,
};
use serde_json::Value;

/// One program declares at most this many settings.
const MAX_FIELDS: usize = 128;
const MAX_DEPTH: usize = 8;

/// One value, with the names that lead to it: `mail.from`.
pub(super) struct Field {
    path: String,
    /// The environment variable, or none for a list or map, which no text says.
    variable: Option<String>,
    kind: String,
    /// The type as a reader wrote it.
    written: String,
    default: Option<Val>,
    required: bool,
    /// The nullable group it is part of. Without any value the group is null.
    group: Option<String>,
    at: Span,
}

impl Field {
    fn hidden(&self) -> bool {
        self.kind.starts_with("hidden ")
    }
}

pub(super) struct Block {
    module: usize,
    pub(super) name: String,
    /// The library module, and the type its functions take.
    owner: usize,
    state: String,
    record: usize,
    prefix: Option<String>,
    /// Where the block starts.
    at: usize,
    fields: Vec<Field>,
    /// The function that reads the block.
    pub(super) reads: usize,
}

#[derive(Default)]
pub(super) struct Settings {
    pub(super) blocks: Vec<Block>,
    /// What the library sees: the blocks, the environment and its layers.
    program: Option<Expr>,
    /// Every declared variable on a line, a `!` before each secret one.
    names: String,
    set: std::collections::BTreeMap<String, String>,
}

/// A problem with one setting, as data.
fn problem(at: Span, reason: &str, field: &str, message: &str) -> Value {
    let mut found = err("KS_SETTING", at, message);
    found["reason"] = json!(reason);
    found["field"] = json!(field);
    found
}

/// A package that reaches for the settings.
pub(super) fn belongs(at: Span) -> Value {
    let text = "Only the application has settings. Take the value as a parameter";
    problem(at, "package", "", text)
}

/// A line of a `.env` file that says something else than the person meant.
fn unreadable(name: &str, field: &str) -> Result<()> {
    let Some((file, line)) = environment::unreadable(name) else {
        return Ok(());
    };
    let text = format!("Line {line} of {file} gives {name} a value that cannot be read");
    let mut found = problem((0, 0), "invalid", field, &text);
    found["from"] = json!(file);
    found["line"] = json!(line);
    Err(found)
}

/// Where the committed files hold a setting: `mail.from`.
fn place(block: &Block, field: &Field) -> String {
    match &block.prefix {
        Some(prefix) => format!("{prefix}.{}", field.path),
        None => field.path.clone(),
    }
}

/// `databaseUrl` is `DATABASE_URL`.
fn variable(path: &str) -> String {
    let mut name = String::new();
    let mut before = '.';
    for c in path.chars() {
        if c == '.' {
            name.push('_');
        } else {
            if c.is_ascii_uppercase() && (before.is_ascii_lowercase() || before.is_ascii_digit()) {
                name.push('_');
            }
            name.push(c.to_ascii_uppercase());
        }
        before = c;
    }
    name
}

/// `settings App(..) { .. }` as the factory a module keeps for it.
fn declared(stmt: &Stmt) -> Option<(&Function, &str, &[Arg], &[crate::syntax::Child])> {
    let S::Fn(f) = &stmt.kind else { return None };
    let [
        Stmt {
            kind: S::Return(Some(value)),
            ..
        },
    ] = f.body.as_slice()
    else {
        return None;
    };
    let E::Scope(target, args, children) = &value.kind else {
        return None;
    };
    let E::Name(alias) = &target.kind else {
        return None;
    };
    let named = args.first().and_then(Arg::implicit_name) == Some(&f.name);
    (f.params.is_empty() && named).then_some((f, alias, args, children))
}

/// A default as data. A text type is its text.
fn plain(value: &Val) -> Value {
    match value {
        Val::Bool(b) => json!(b),
        Val::Int(n) => json!(n),
        Val::Float(n) => json!(n),
        other => other.checked_text().map_or(Value::Null, |text| json!(text)),
    }
}

/// A committed value, for the check of its type.
fn whole(value: &Value) -> Val {
    use crate::gc::Shared;
    match value {
        Value::Null => Val::Null,
        Value::Bool(b) => Val::Bool(*b),
        Value::String(s) => Val::Str(s.as_str().into()),
        Value::Number(n) => match n.as_i64() {
            Some(n) => Val::Int(n),
            None => Val::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::Array(items) => Val::List(Shared::new(items.iter().map(whole).collect())),
        Value::Object(items) => {
            let items = items.iter().map(|(k, v)| (k.clone(), whole(v)));
            Val::Map(Shared::new(items.collect()))
        }
    }
}

/// Whether `name` of this module is a block of settings, for the editor.
pub(crate) fn is_settings(modules: &[crate::modules::Module], at: usize, name: &str) -> bool {
    let module = &modules[at];
    let found = module.stmts.iter().filter_map(declared);
    found
        .filter(|(f, ..)| f.name == name)
        .any(|(_, alias, ..)| {
            let library = module.imports.get(alias);
            library.is_some_and(|&library| modules[library].settings_library())
        })
}

/// A key inside a list that the declared type does not have.
fn extra(given: &Value, kept: &Val) -> Option<String> {
    match (given, kept) {
        (Value::Array(given), Val::List(kept)) => {
            given.iter().zip(kept.iter()).find_map(|(g, k)| extra(g, k))
        }
        (Value::Object(given), Val::Map(kept)) => {
            given.iter().find_map(|(key, value)| match kept.get(key) {
                Some(kept) => extra(value, kept),
                None => (!value.is_null()).then(|| key.clone()),
            })
        }
        _ => None,
    }
}

fn literal(value: &Value, at: Span) -> Expr {
    let kind = match value {
        Value::Null => E::Null,
        Value::Bool(b) => E::Bool(*b),
        Value::String(s) => E::Str(s.clone()),
        Value::Number(n) => match n.as_i64() {
            Some(n) => E::Int(n),
            None => E::Float(n.as_f64().unwrap_or_default()),
        },
        Value::Array(items) => E::List(items.iter().map(|v| literal(v, at)).collect()),
        Value::Object(items) => {
            let items = items.iter().map(|(k, v)| (k.clone(), literal(v, at)));
            E::Map(items.collect(), vec![])
        }
    };
    Expr {
        kind,
        start: at.0,
        end: at.1,
    }
}

impl<'a> Context<'a> {
    /// Find every block and the names its values have.
    pub(super) fn find_settings(&self) -> Result<Vec<Block>> {
        let mut blocks: Vec<Block> = vec![];
        for (module, source) in self.modules.iter().enumerate() {
            let here = |e| super::in_module(source, e);
            for stmt in &source.stmts {
                let Some((f, alias, args, children)) = declared(stmt) else {
                    continue;
                };
                let Some(&owner) = source.imports.get(alias) else {
                    continue;
                };
                let at = (stmt.start, stmt.end);
                let library = &self.modules[owner];
                if !library.settings_library() {
                    if library.names_settings() {
                        let text =
                            "This copy of kscript/settings is not the one this KScript reviewed";
                        return Err(here(err("KS_CATALOG_INCOMPATIBLE", at, text)));
                    }
                    continue;
                }
                if f.name.contains('.') {
                    continue;
                }
                if module != 0 && !source.is_local() {
                    return Err(here(belongs(at)));
                }
                let block = self
                    .block(module, f, owner, args, children, at)
                    .map_err(here)?;
                if blocks.iter().any(|b| b.name == block.name) {
                    let text = "Another block of this program has this name";
                    return Err(here(problem(at, "duplicate", &f.name, text)));
                }
                blocks.push(block);
                if blocks.iter().map(|b| b.fields.len()).sum::<usize>() > MAX_FIELDS {
                    return Err(here(err("KS_LIMIT", at, "Too many settings")));
                }
            }
        }
        Ok(blocks)
    }

    fn block(
        &self,
        module: usize,
        f: &Function,
        owner: usize,
        args: &[Arg],
        children: &[crate::syntax::Child],
        at: Span,
    ) -> Result<Block> {
        let record = self.type_ids[module]
            .get(f.name.as_str())
            .copied()
            .ok_or_else(|| err("KS_SIGNATURE", at, "Settings need at least one field"))?;
        let mut prefix = None;
        for arg in args.iter().filter(|a| a.label.as_deref() == Some("prefix")) {
            let E::Str(text) = &arg.value.kind else {
                let text = "The prefix is a literal name";
                return Err(err("KS_SETTING", span(&arg.value), text));
            };
            if !text.starts_with(|c: char| c.is_ascii_lowercase())
                || !text.chars().all(|c| c.is_ascii_alphanumeric())
            {
                let text = "A prefix is one lowerCamelCase name";
                return Err(err("KS_SETTING", span(&arg.value), text));
            }
            prefix = Some(text.clone());
        }
        let state = self.modules[owner]
            .stmts
            .iter()
            .find_map(|s| match &s.kind {
                S::Fn(f) if f.export && f.name == "block" => f.result.clone(),
                _ => None,
            });
        let mut block = Block {
            module,
            name: f.name.clone(),
            owner,
            state: self.resolve(owner, state.as_deref().unwrap_or("any")),
            record,
            prefix,
            at: at.0,
            fields: vec![],
            reads: 0,
        };
        let mut fields = vec![];
        self.fields(record, "", None, 0, at, &mut fields)?;
        // Settings are held to their types while building, and no check runs then.
        if let Some(field) = fields.iter().find(|f| self.kind_runs_code(&f.kind)) {
            let text = "A setting cannot have a type with a check";
            return Err(problem(field.at, "type", &field.path, text));
        }
        for mut field in fields {
            let own = children.iter().find(|c| {
                c.property.is_some() && c.name == field.path.split('.').next().unwrap_or("")
            });
            if let Some(child) = own {
                field.at = (child.start, child.end);
                if let Some(default) = child.args.first() {
                    let at = span(&default.value);
                    if field.path.contains('.') {
                        let text = "Give the defaults of a group in its interface";
                        return Err(problem(at, "type", &child.name, text));
                    }
                    let kind = field.kind.trim_end_matches('?');
                    let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
                    let value = match default.value.kind {
                        E::Null => Val::Null,
                        _ => self
                            .default_value(module, &default.value, kind)?
                            .and_then(|v| {
                                crate::runtime::boundary(v, kind, &self.program.rules)?
                                    .map_err(|_| "KS_TYPE".into())
                            })
                            .map_err(|code| err(&code, at, "Invalid default"))?,
                    };
                    self.with_default(&mut field, value, span(&default.value))?;
                }
            }
            let name = place(&block, &field);
            if let Some(found) = &mut field.variable {
                *found = variable(&name);
                if !crate::system::env_name(found) || found.starts_with("KSCRIPT_") {
                    let text = format!("{found} cannot be the name of a setting's variable");
                    return Err(problem(field.at, "name", &field.path, &text));
                }
                if block.fields.iter().any(|f| f.variable == field.variable) {
                    let text = format!("Two settings would read {}", variable(&name));
                    return Err(problem(field.at, "duplicate", &field.path, &text));
                }
            }
            block.fields.push(field);
        }
        Ok(block)
    }

    /// A default is source, which other people read.
    fn with_default(&self, field: &mut Field, value: Val, at: Span) -> Result<()> {
        let secret = field.hidden() && value != Val::Null && value != Val::Str("".into());
        if secret || value.holds_hidden() {
            let text =
                "A secret has no default in the source. Put it in .env or the server's environment";
            return Err(problem(at, "secretInFile", &field.path, text));
        }
        field.required = false;
        field.default = Some(value).filter(|v| *v != Val::Null);
        Ok(())
    }

    /// The values under one type, in the order they were declared.
    fn fields(
        &self,
        record: usize,
        path: &str,
        group: Option<&str>,
        depth: usize,
        at: Span,
        found: &mut Vec<Field>,
    ) -> Result<()> {
        if depth > MAX_DEPTH || found.len() > MAX_FIELDS {
            return Err(err("KS_LIMIT", at, "Settings are nested too deeply"));
        }
        let rule = &self.program.rules[record];
        let decl = self.declarations[record];
        let owner = self.owner_of(record);
        let own: Vec<&String> = decl.members.iter().map(|(name, _)| name).collect();
        let composed = rule.fields.keys().filter(|name| !own.contains(name));
        // A nested type states its defaults in the constructor it has.
        let constructor = self.modules[owner]
            .stmts
            .iter()
            .find_map(|s| match &s.kind {
                S::Fn(f) if depth > 0 && f.name == decl.name && !f.params.is_empty() => Some(f),
                _ => None,
            });
        for name in own.iter().copied().chain(composed) {
            let Some(kind) = rule.fields.get(name) else {
                continue;
            };
            let path = match path {
                "" => name.clone(),
                _ => format!("{path}.{name}"),
            };
            let nullable = kind.ends_with('?') || rule.optional.contains(name);
            let bare = kind.trim_end_matches('?');
            let plain = bare.strip_prefix("hidden ").unwrap_or(bare);
            let refused = |text: &str| Err(problem(at, "type", &path, text));
            let mut text = true;
            if let Some(id) = rule_id(plain).filter(|_| !plain.ends_with(']')) {
                let nested = &self.program.rules[id];
                match nested.base {
                    "map" if self.declarations[id].base == "interface" => {
                        if bare != plain {
                            return refused("Hide the secret fields of a group, not the group");
                        }
                        let inner = nullable.then_some(path.as_str()).or(group);
                        self.fields(id, &path, inner, depth + 1, at, found)?;
                        continue;
                    }
                    base if super::known(base) && !matches!(base, "any" | "map" | "list") => {}
                    _ => return refused("A setting is a single value, an enum or a group of them"),
                }
            } else if plain.ends_with("[]")
                || crate::refinement::entry(plain).is_some()
                || matches!(plain, "list" | "map")
            {
                text = false;
                if bare != plain {
                    return refused("A secret is one text, so that a variable can hold it");
                }
            } else if plain == "any" || !super::known(plain) || plain.contains('|') {
                return refused("Say which type this setting has");
            }
            let mut field = Field {
                variable: text.then(String::new),
                written: self.written_kind(plain),
                kind: kind.clone(),
                default: None,
                required: !nullable,
                group: group.map(str::to_owned),
                at,
                path,
            };
            if let Some(p) = constructor.and_then(|f| f.params.iter().find(|p| p.name == *name))
                && let Some(default) = &p.default
            {
                let value = self
                    .default_value(owner, default, plain)?
                    .map_err(|code| err(&code, at, "Invalid default"))?;
                self.with_default(&mut field, value, at)?;
            }
            found.push(field);
        }
        Ok(())
    }

    /// One function for each block, which the caller adds to the program.
    pub(super) fn settings_functions(&mut self) -> Result<Vec<(usize, Function)>> {
        let library = |m: &crate::modules::Module| m.settings_library() || m.names_settings();
        let library = self.modules.iter().any(library);
        if !library && !self.modules.iter().any(|m| !m.grants.env().is_empty()) {
            return Ok(vec![]);
        }
        let blocks = self.find_settings()?;
        let sources = environment::sources(&self.modules[0])?;
        self.settings.set = sources.chosen.set.clone();
        // A package would find nothing there, and say so nowhere.
        for name in self.modules.iter().flat_map(|m| m.grants.env()) {
            unreadable(name, name).map_err(|e| super::in_module(&self.modules[0], e))?;
        }
        if library {
            self.settings.names = blocks
                .iter()
                .flat_map(|b| &b.fields)
                .filter_map(|f| {
                    let mark = if f.hidden() { "!" } else { "" };
                    Some(format!("{mark}{}", f.variable.as_ref()?))
                })
                .collect::<Vec<_>>()
                .join("\n");
            self.settings.program = Some(self.settings_program(&blocks, sources)?);
        }
        let made = blocks.iter().map(|b| {
            let function = Function {
                builder: None,
                generic: None,
                name: format!("#settings.{}", b.name),
                export: false,
                params: vec![],
                result: Some(format!("#{}", b.record)),
                body: vec![],
            };
            (b.module, function)
        });
        let made = made.collect();
        self.settings.blocks = blocks;
        Ok(made)
    }

    fn settings_program(&self, blocks: &[Block], sources: Sources) -> Result<Expr> {
        let root = &self.modules[0];
        for layer in sources.layers.iter().chain(&sources.others) {
            self.check_layer(blocks, layer)
                .map_err(|e| root.in_manifest(e, layer.pointer.as_deref()))?;
        }
        // Nothing but what the source declares goes into the program.
        let mut set = json!({});
        for field in blocks.iter().flat_map(|b| &b.fields) {
            let Some(name) = &field.variable else {
                continue;
            };
            let here = |e| super::in_module(root, e);
            unreadable(name, &field.path).map_err(here)?;
            let Some(value) = sources.chosen.set.get(name) else {
                continue;
            };
            if field.hidden() {
                return Err(here(self.misplaced(field, "env(set:)")));
            }
            let parsed = crate::runtime::parse(
                Val::Str(value.as_str().into()),
                field.kind.trim_end_matches('?'),
                &self.program.rules,
            );
            if parsed == Val::Null {
                let text = format!(
                    "env(set:) gives {name} a value that is not {}",
                    field.written
                );
                return Err(here(problem((0, 0), "invalid", &field.path, &text)));
            }
            set[name] = json!(value);
        }
        let mut described = json!({});
        for block in blocks {
            let fields: Vec<Value> = block
                .fields
                .iter()
                .map(|f| {
                    json!({
                        "field": f.path, "variable": f.variable, "hidden": f.hidden(),
                        "required": f.required, "group": f.group, "type": f.written,
                        "default": f.default.as_ref().map(plain),
                    })
                })
                .collect();
            described[&block.name] = json!({"prefix": block.prefix, "fields": fields});
        }
        let layers: Vec<Value> = sources
            .layers
            .into_iter()
            .map(|l| {
                // The rest may be for a service, or a secret in the wrong place.
                let mut values = json!({});
                for block in blocks {
                    for field in &block.fields {
                        if let Some(value) = given(block, field, &l) {
                            let mut at = &mut values;
                            for key in place(block, field).split('.') {
                                at = &mut at[key];
                            }
                            *at = value.clone();
                        }
                    }
                }
                json!({"from": l.from, "values": values})
            })
            .collect();
        let chosen = sources.chosen;
        Ok(literal(
            &json!({
                "environment": chosen.name, "reason": chosen.reason,
                "built": environment::building(),
                "blocks": described, "set": set, "layers": layers,
            }),
            (0, 0),
        ))
    }

    fn misplaced(&self, field: &Field, from: &str) -> Value {
        let how = match &field.variable {
            Some(name) => format!("is hidden. Put {name} in .env.NAME or the server's environment"),
            None => "holds a hidden value. Give that one a setting of its own".to_owned(),
        };
        let text = format!(
            "{from} is a file other people read, and {} {how}",
            field.path
        );
        problem((0, 0), "secretInFile", &field.path, &text)
    }

    /// Hold the values of one file to the declared settings. A key nobody
    /// declared is a spelling mistake.
    fn check_layer(&self, blocks: &[Block], layer: &Layer) -> Result<()> {
        if blocks.is_empty() {
            return Ok(());
        }
        let Some(values) = layer.values.as_object() else {
            return Err(err("KS_SETTING", (0, 0), "Settings are an object"));
        };
        let known = |path: &str| -> Vec<(&Field, String)> {
            let all = blocks
                .iter()
                .flat_map(|b| b.fields.iter().map(move |f| (f, place(b, f))));
            all.filter(|(_, full)| full.starts_with(path)).collect()
        };
        let mut pending: Vec<(String, &serde_json::Map<String, Value>)> =
            vec![(String::new(), values)];
        while let Some((path, values)) = pending.pop() {
            let under = known(&path);
            for (key, value) in values {
                let full = format!("{path}{key}");
                let pointer = format!("/{}", path.replace('.', "/")) + &escaped(key);
                let pointer = json!(pointer);
                // `"mail.from"` is one key. The setting is `from` under `"mail"`.
                let one = !key.contains('.');
                let exact = under.iter().filter(|(_, name)| one && *name == full);
                let mut exact = exact.peekable();
                if exact.peek().is_none() {
                    let deeper = format!("{full}.");
                    if one && under.iter().any(|(_, name)| name.starts_with(&deeper)) {
                        if let Some(values) = value.as_object() {
                            pending.push((deeper, values));
                            continue;
                        }
                        let mut found = problem((0, 0), "invalid", &full, "Expected a group");
                        found["key"] = pointer;
                        return Err(found);
                    }
                    let names: Vec<&str> = under
                        .iter()
                        .filter_map(|(_, name)| name[path.len()..].split('.').next())
                        .collect();
                    let near = crate::modules::nearest(key, names.into_iter());
                    // `jobs` in `config({..})` names the queue of the local
                    // service, so it needs no setting of the application.
                    let queue = layer.pointer.is_none() && full == "jobs";
                    if queue || layer.shared && near.is_none() {
                        continue;
                    }
                    let text = format!("No setting is named {full}");
                    let mut found = problem((0, 0), "unknownKey", &full, &text);
                    found["key"] = pointer;
                    if let Some(near) = near {
                        found["suggestion"] = json!(near);
                    }
                    return Err(found);
                }
                for (field, _) in exact {
                    let checked =
                        crate::runtime::boundary(whole(value), &field.kind, &self.program.rules);
                    let holds = matches!(&checked, Ok(Ok(value)) if value.holds_hidden());
                    let mut found = if field.hidden() || holds {
                        let from = match &layer.pointer {
                            Some(_) => "kscript.json",
                            None => "config({..})",
                        };
                        self.misplaced(field, from)
                    } else {
                        let extra = match &checked {
                            Ok(Ok(kept)) => extra(value, kept),
                            _ => None,
                        };
                        if let Some(key) = extra {
                            let text = format!("Nothing in {full} is named {key}");
                            let mut found = problem((0, 0), "unknownKey", &full, &text);
                            found["key"] = pointer;
                            return Err(found);
                        }
                        if matches!(checked, Ok(Ok(_))) || value.is_null() && !field.required {
                            continue;
                        }
                        let text = format!("{full} is not {}", field.written);
                        problem((0, 0), "invalid", &field.path, &text)
                    };
                    found["key"] = pointer.clone();
                    return Err(found);
                }
            }
        }
        Ok(())
    }

    /// What the lock records: names, never a value.
    fn settings_names(&self) -> Result<Value> {
        let blocks = self.find_settings()?;
        let all = blocks.iter().flat_map(|b| {
            b.fields.iter().map(|f| {
                json!({
                    "block": b.name, "field": f.path, "variable": f.variable, "type": f.written,
                    "hidden": f.hidden(), "required": f.required,
                })
            })
        });
        Ok(all.collect())
    }
}

/// The settings a program declares, for its lock. Null when it has none.
pub(crate) fn settings_lock(modules: &[crate::modules::Module]) -> Result<Value> {
    if !modules.iter().any(|m| m.settings_library()) {
        return Ok(Value::Null);
    }
    let names = Context::new(modules, 0, false)?.settings_names()?;
    Ok(if names == json!([]) {
        Value::Null
    } else {
        names
    })
}

/// The value one committed file gives a setting.
fn given<'v>(block: &Block, field: &Field, layer: &'v Layer) -> Option<&'v Value> {
    let path = format!("/{}", place(block, field).replace('.', "/"));
    layer.values.pointer(&path).filter(|value| !value.is_null())
}

/// Where a committed file gives a setting its value, and that value.
fn layered(block: &Block, field: &Field, sources: &Sources) -> Option<(String, Value)> {
    let mut layers = sources.layers.iter();
    layers.find_map(|layer| Some((layer.from.clone(), given(block, field, layer)?.clone())))
}

/// The names a deployment has to know: the variables whose value goes into the
/// program, those the server must give it and those it may give.
#[cfg(feature = "ide")]
pub(crate) fn settings_plan(modules: &[crate::modules::Module]) -> Result<Value> {
    use crate::maps::BTreeSet;
    let mut cx = Context::new(modules, 0, false)?;
    cx.settings_functions()?;
    if cx.settings.blocks.is_empty() {
        return Ok(Value::Null);
    }
    let sources = environment::sources(&modules[0])?;
    let mut carried: BTreeSet<&str> = sources.chosen.set.keys().map(String::as_str).collect();
    let (mut server, mut optional) = (BTreeSet::new(), BTreeSet::new());
    for block in &cx.settings.blocks {
        let has = |f: &Field| {
            let name = f.variable.as_ref();
            name.is_some_and(|name| sources.chosen.set.contains_key(name))
                || layered(block, f, &sources).is_some()
        };
        for field in &block.fields {
            // A group without any value is null, and then needs none.
            let grouped = |f: &&Field| f.group.is_some() && f.group == field.group;
            let needed = field.required
                && (field.group.is_none() || block.fields.iter().filter(grouped).any(has));
            let names = match has(field) {
                true => &mut carried,
                false if needed => &mut server,
                false => &mut optional,
            };
            match &field.variable {
                Some(name) => names.insert(name),
                None if needed && !has(field) => {
                    let text = format!(
                        "No environment variable can give {}. Put it in kscript.json or config({{..}})",
                        field.path
                    );
                    let found = problem((0, 0), "missing", &field.path, &text);
                    return Err(super::in_module(&modules[0], found));
                }
                None => false,
            };
        }
    }
    let optional: Vec<_> = optional.difference(&server).collect();
    Ok(json!({"carried": carried, "server": server, "optional": optional}))
}

/// `kscript env`: the environments of the project, the one that runs, and
/// where each setting has its value from. A value shows only when a file that
/// is part of the source gives it.
pub(crate) fn settings_report(
    modules: &[crate::modules::Module],
    flags: &[String],
) -> Result<Value> {
    let mut allowed = vec![];
    for pair in flags.chunks(2) {
        match pair {
            [flag, name] if flag == "--read-env" && crate::system::env_name(name) => {
                allowed.push(name)
            }
            _ => return Err(crate::usage()),
        }
    }
    let mut cx = Context::new(modules, 0, false)?;
    cx.settings_functions()?;
    let sources = environment::sources(&modules[0])?;
    let mut settings = vec![];
    for block in &cx.settings.blocks {
        for field in &block.fields {
            let set = field.variable.as_ref().and_then(|name| {
                if let Some(value) = sources.chosen.set.get(name) {
                    return Some(("env(set:)".to_owned(), Some(json!(value))));
                }
                let shell = allowed.contains(&name)
                    && std::env::var_os(name).is_some_and(|value| !value.is_empty());
                match shell {
                    true => Some(("process".into(), None)),
                    false => crate::settings::line(name).map(|(_, file)| (file, None)),
                }
            });
            let given = || layered(block, field, &sources).map(|(from, value)| (from, Some(value)));
            let default = || Some(("default".into(), Some(plain(field.default.as_ref()?))));
            let found = set.or_else(given).or_else(default);
            let state = match &found {
                Some(_) => "set",
                None if field.required => "missing",
                None => "empty",
            };
            let mut line = json!({
                "block": block.name, "field": field.path, "variable": field.variable,
                "hidden": field.hidden(), "required": field.required, "state": state,
            });
            if let Some((from, value)) = found {
                line["from"] = json!(from);
                if let Some(value) = value.filter(|_| !field.hidden()) {
                    line["value"] = value;
                }
            }
            settings.push(line);
        }
    }
    Ok(json!({
        "environments": environment::all(&modules[0])?,
        "environment": sources.chosen.name, "reason": sources.chosen.reason,
        "settings": settings,
    }))
}

/// What a start found wrong, in the diagnostic of the run, or what a test
/// found that did not catch it.
pub(super) fn describe(found: &mut Value) {
    let mut all = crate::settings::failures();
    if found["code"] != "KS_SETTING" {
        found["code"] = json!("KS_SETTING");
        all.drain(..all.len().saturating_sub(1));
    }
    let messages: Vec<String> = all.iter().map(|(message, _)| message.clone()).collect();
    if !messages.is_empty() {
        found["message"] = json!(messages.join("\n"));
        found["problems"] = json!(all.into_iter().flat_map(|(_, p)| p).collect::<Vec<_>>());
    }
}

impl super::Compiled {
    /// Whether the function that reads a block stopped here, or one it called.
    pub(super) fn reads_settings(&self, f: &crate::vm::Fault) -> bool {
        let keeps =
            |op: &Op| matches!(*op, Op::Host(k) if &*self.program.strings[k] == "hostSettingKeep");
        let bodies = std::iter::once(f.body).chain(f.callers.iter().map(|at| at.0));
        let mut ops = bodies.flat_map(|body| &self.program.bodies[body].ops);
        ops.any(keeps)
    }

    /// Read the settings alone, before a launch step or a service starts.
    #[cfg(feature = "ide")]
    pub fn check_settings(&self) -> Result<()> {
        let ready =
            |op: &Op| matches!(*op, Op::Host(k) if &*self.program.strings[k] == "hostSettingReady");
        let mut bodies = self.program.bodies.clone();
        let Some(end) = bodies[0].ops.iter().position(ready) else {
            return Ok(());
        };
        bodies[0].ops.truncate(end + 1);
        bodies[0].ops.push(Op::Halt);
        let program = crate::vm::Program {
            bodies,
            strings: self.program.strings.clone(),
            slots: self.program.slots.clone(),
            rules: self.program.rules.clone(),
            places: Default::default(),
            ahead: Default::default(),
        };
        let ran = program.run();
        ran.map(drop).map_err(|fault| self.diagnostic(fault))
    }
}

impl Compiler<'_, '_> {
    /// The block `App` or `config.App` names, when it stands for its values.
    pub(super) fn settings_block(&self, e: &Expr) -> Option<usize> {
        if self.cx.settings.blocks.is_empty() {
            return None;
        }
        let (module, name) = match &e.kind {
            E::Name(name) => (self.module, name),
            E::Property(alias, name, false, _) => match &alias.kind {
                E::Name(alias) if self.find(alias).is_err() => {
                    (*self.cx.modules[self.module].imports.get(alias)?, name)
                }
                _ => return None,
            },
            _ => return None,
        };
        let at = self
            .cx
            .settings
            .blocks
            .iter()
            .position(|b| b.module == module && b.name == *name)?;
        // A local of the same name is its own thing. The script binds the block.
        if let E::Name(name) = &e.kind
            && let Ok(bound) = self.find(name)
            && bound.kind != self.cx.settings.blocks[at].state
        {
            return None;
        }
        Some(at)
    }

    /// Whether the library's own function takes the block here, not its values.
    pub(super) fn takes_settings(&self, e: &Expr, expected: &str) -> bool {
        self.settings_block(e)
            .is_some_and(|at| self.cx.settings.blocks[at].state == expected.trim_end_matches('?'))
    }

    pub(super) fn settings_values(&mut self, at: usize) -> String {
        let (reads, record) = {
            let block = &self.cx.settings.blocks[at];
            (block.reads, block.record)
        };
        let none = self.layout(vec![]);
        self.emit(Op::Call(reads as u32, none as u32));
        format!("#{record}")
    }

    fn settings_call(&mut self, owner: usize, name: &str, count: usize) -> Result<()> {
        let id = self.cx.names[owner].get(name).copied();
        let id = id.filter(|id| self.cx.functions[id - 1].1.params.len() == count);
        let id = id.ok_or_else(|| {
            let text = format!("The settings library needs fn {name} with {count} parameters");
            err("KS_SIGNATURE", self.at, &text)
        })?;
        let all = self.layout((0..count).collect());
        self.emit(Op::Call(id as u32, all as u32));
        Ok(())
    }

    /// Read a block once: the library says which text or value counts, and
    /// the declared types turn it into the record.
    pub(super) fn read_settings(&mut self, at: usize) -> Result<()> {
        let block = &self.cx.settings.blocks[at];
        let (owner, record) = (block.owner, format!("#{}", block.record));
        self.at = block.fields.first().map_or((0, 0), |f| f.at);
        let texts: Vec<(String, String)> = block
            .fields
            .iter()
            .filter_map(|f| {
                let kind = f.kind.trim_end_matches('?').to_owned();
                f.variable.as_ref().map(|_| (f.path.clone(), kind))
            })
            .collect();
        let id = self.key(&block.name.clone());
        let host = |c: &mut Self, name: &str| {
            let key = c.key(name);
            c.emit(Op::Host(key));
        };
        self.emit(Op::String(id));
        host(self, "hostSettingKept");
        let kept = self.emit(Op::KeepValue(0));
        let found = self.slot()?;
        let guard = self.emit(Op::Guard(0, false));
        self.emit(Op::String(id));
        self.settings_call(owner, "texts", 1)?;
        self.emit(Op::Store(found));
        self.emit(Op::String(id));
        self.emit(Op::Load(found));
        for (path, kind) in &texts {
            let path = self.key(path);
            self.emit(Op::String(path));
            self.emit(Op::Load(found));
            self.emit(Op::String(path));
            self.emit(Op::Index);
            let kind = self.key(kind);
            self.emit(Op::Parse(kind));
        }
        self.emit(Op::Map(texts.len()));
        self.settings_call(owner, "settle", 3)?;
        self.cast("any", &record, None)?;
        self.emit(Op::Unguard);
        self.emit(Op::Store(found));
        self.emit(Op::String(id));
        self.emit(Op::Load(found));
        host(self, "hostSettingKeep");
        self.patch(kept);
        self.emit(Op::Return);
        // Thrown on, once the host knows which settings are wrong.
        self.patch(guard);
        self.emit(Op::Store(found));
        self.emit(Op::Load(found));
        host(self, "hostSettingFailed");
        self.emit(Op::Pop);
        self.emit(Op::Load(found));
        self.emit(Op::Raise);
        Ok(())
    }

    /// Before the program does anything, read every block and say all that is
    /// wrong at once. A test reads what it needs itself.
    pub(super) fn check_settings(&mut self) -> Result<()> {
        let count = self.cx.settings.blocks.len();
        if count == 0 || crate::modules::is_test_source(&self.cx.modules[0].path) {
            return Ok(());
        }
        for at in 0..count {
            let block = &self.cx.settings.blocks[at];
            self.at = match block.module {
                0 => (block.at, block.at),
                _ => (0, 0),
            };
            // The next block may have something to say too.
            let guard = self.emit(Op::Guard(0, false));
            self.settings_values(at);
            self.emit(Op::Unguard);
            self.patch(guard);
            self.emit(Op::Pop);
        }
        let ready = self.key("hostSettingReady");
        self.emit(Op::Host(ready));
        self.emit(Op::Pop);
        Ok(())
    }

    /// The host names only the settings library has, or nothing for others.
    pub(super) fn settings_host(
        &mut self,
        name: &str,
        args: &[Arg],
        target: &Expr,
    ) -> Result<Option<String>> {
        if !self.cx.modules[self.module].settings_library() {
            return Ok(None);
        }
        let (count, result) = match name {
            "hostSettings" => (0, "map"),
            "hostSetting" | "hostSettingKept" => (1, "map?"),
            "hostSettingOverride" => (2, "bool"),
            _ => return Ok(None),
        };
        if args.len() != count || args.iter().any(|a| a.label.is_some()) {
            return Err(err("KS_ARGUMENT", span(target), "Invalid host operands"));
        }
        if name == "hostSettings" {
            let program = self.cx.settings.program.clone();
            let program = program.unwrap_or(literal(&json!({}), span(target)));
            self.expr(&program)?;
            return Ok(Some(result.into()));
        }
        for arg in args {
            self.expr(&arg.value)?;
        }
        if name == "hostSetting" {
            let names = self.cx.settings.names.clone();
            let names = self.key(&names);
            self.emit(Op::String(names));
        }
        let key = self.key(name);
        self.emit(Op::Host(key));
        Ok(Some(result.into()))
    }

    /// `env(set:)` gives a delegated package its variable too.
    pub(super) fn set_variable(&self, name: &str) -> Option<String> {
        self.cx.settings.set.get(name).cloned()
    }

    /// `settings.override(App, {..})` belongs to a test, and names real fields.
    pub(super) fn check_override(&self, owner: usize, name: &str, args: &[Arg]) -> Result<()> {
        if name != "override" || owner == self.module || !self.cx.modules[owner].settings_library()
        {
            return Ok(());
        }
        if !crate::modules::is_test_source(&self.cx.modules[self.module].path) {
            let text = "Only a .test.kscript file sets a value for a test";
            return Err(err("KS_TEST_ONLY", self.at, text));
        }
        let [block, values, ..] = args else {
            return Ok(());
        };
        let (Some(at), E::Map(items, keys)) =
            (self.settings_block(&block.value), &values.value.kind)
        else {
            return Ok(());
        };
        let fields = &self.cx.settings.blocks[at].fields;
        let names = || fields.iter().filter_map(|f| f.path.split('.').next());
        for (index, (key, value)) in items.iter().enumerate() {
            if !names().any(|n| n == key) {
                let at = keys.get(index).copied().unwrap_or(span(value));
                let text = format!("No setting is named {key}");
                let mut found = problem(at, "unknownKey", key, &text);
                if let Some(near) = crate::modules::nearest(key, names()) {
                    found["suggestion"] = json!(near);
                }
                return Err(found);
            }
        }
        Ok(())
    }
}

#[test]
fn a_variable_has_the_name_people_write() {
    for (path, name) in [
        ("databaseUrl", "DATABASE_URL"),
        ("mail.from", "MAIL_FROM"),
        ("port", "PORT"),
        ("s3Bucket", "S3_BUCKET"),
        ("apiURL", "API_URL"),
    ] {
        assert_eq!(variable(path), name);
    }
}
