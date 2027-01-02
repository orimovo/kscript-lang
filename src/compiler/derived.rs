//! `field from Type.name` takes the type, rules and marks of the source field,
//! so a changed source applies to it. A nested variant only adds fields.
use super::{
    Compiler, Context, Op, Result, Span, accepts_null, err, is_hidden, present, private_error,
    rule_id, span, type_owner,
};
use crate::maps::{HashMap, HashSet};
use crate::{
    modules::Module,
    syntax::{Arg, E, Expr, Refinement, S},
};

/// How a derived member's type is written, as `from Type.field`.
pub(super) const FROM: &str = "from ";

/// The value `toJson(Struct, {..})` reads derived fields from. No source can
/// write this name.
const VIEWED: &str = "#viewed";

pub(super) struct Derived {
    /// The resolved type, an inline rule of the source included.
    pub(super) kind: String,
    /// The strictest mark on the source: `private set` is `true`.
    mark: Option<bool>,
    /// Another file marked the source `private`, so only it may name it.
    foreign: bool,
}

/// The records and their modules by name, for `link_marks`.
type Records<'a> = Vec<HashMap<&'a str, &'a Refinement>>;

/// Whether a source in another file is `private set`. A `private` one is left
/// to the compiler, which refuses it, as it does every mark missed here.
fn sets_only(graph: &[Module], records: &Records<'_>, owner: usize, spec: &str) -> bool {
    let (mut owner, mut spec, mut found) = (owner, spec, false);
    let record = |owner, name| {
        let (module, name) = type_owner(graph, owner, name)?;
        Some((module, *records[module].get(name)?))
    };
    // Bounded, so two records deriving from each other end.
    for _ in 0..32 {
        let Some((name, field)) = spec.rsplit_once('.') else {
            break;
        };
        let mut parts: Vec<_> = record(owner, name).into_iter().collect();
        let mut next = 0;
        while let Some(&(module, decl)) = parts.get(next) {
            next += 1;
            for part in decl.with.iter().filter_map(|name| record(module, name)) {
                if parts.len() <= 32 && !parts.iter().any(|p| std::ptr::eq(p.1, part.1)) {
                    parts.push(part);
                }
            }
        }
        for (_, decl) in &parts {
            match decl.access(field) {
                Some(true) => return false,
                Some(false) => found = true,
                None => {}
            }
        }
        let source = parts.iter().find_map(|(module, decl)| {
            let (_, kind) = decl.members.iter().find(|(n, _)| n == field)?;
            Some((*module, kind.strip_prefix(FROM)?))
        });
        let Some(from) = source else { break };
        (owner, spec) = from;
    }
    found
}

/// Once every file is linked: a field derived from another file's `private
/// set` field is `private set` too, for the file that derives it. The parser
/// already copied the marks of sources in the same file.
pub(crate) fn link_marks(graph: &mut [Module]) {
    let mut records: Records<'_> = vec![];
    let mut marks = vec![];
    for (owner, module) in graph.iter().enumerate() {
        for (index, stmt) in module.stmts.iter().enumerate() {
            let S::Type(decl) = &stmt.kind else { continue };
            for (field, kind) in &decl.members {
                let Some(spec) = kind.strip_prefix(FROM) else {
                    continue;
                };
                if decl.access(field).is_some() {
                    continue;
                }
                if records.is_empty() {
                    records = graph
                        .iter()
                        .map(|m| {
                            m.stmts
                                .iter()
                                .filter_map(|s| match &s.kind {
                                    S::Type(d) => Some((d.name.as_str(), d)),
                                    _ => None,
                                })
                                .collect()
                        })
                        .collect();
                }
                if sets_only(graph, &records, owner, spec) {
                    marks.push((owner, index, field.clone()));
                }
            }
        }
    }
    for (owner, index, field) in marks {
        if let S::Type(decl) = &mut graph[owner].stmts[index].kind {
            decl.private.push((field, true));
        }
    }
}

impl Context<'_> {
    pub(super) fn derived(&self, owner: usize, spec: &str, at: Span) -> Result<Derived> {
        let (file, mut owner, mut spec) = (owner, owner, spec);
        let (mut mark, mut foreign) = (None::<bool>, false);
        // Bounded, so two records deriving from each other end.
        for _ in 0..32 {
            let (name, field) = spec.rsplit_once('.').unwrap_or_default();
            let id = self.lookup(owner, name).filter(|&id| {
                let decl = self.declarations[id];
                decl.base == "interface"
                    && decl.contract.is_empty()
                    && decl.params.is_empty()
                    && !decl.error
            });
            let Some(id) = id else {
                return Err(err(
                    "KS_TYPE",
                    at,
                    text!("Expected a visible struct to derive from"),
                ));
            };
            let contributors = self.contributors(id, at)?;
            let found = contributors.iter().find_map(|&c| {
                let decl = self.declarations[c];
                let member = decl.members.iter().find(|(n, _)| n == field)?;
                Some((c, decl, member.1.as_str()))
            });
            let Some((c, decl, kind)) = found.filter(|_| field != "#class") else {
                return Err(err("KS_FIELD", at, text!("Unknown field to derive from")));
            };
            let module = self.owner_of(c);
            // The strictest mark wins: any `private` over `private set`.
            for &c in &contributors {
                if let Some(hidden) = self.declarations[c].access(field) {
                    mark = Some(!hidden && mark != Some(false));
                    foreign |= hidden && self.owner_of(c) != file;
                }
            }
            if let Some(next) = kind.strip_prefix(FROM) {
                (owner, spec) = (module, next);
                continue;
            }
            let kind = self.checked_type(module, kind, at)?;
            return Ok(Derived {
                kind: self.inline_rule(module, &decl.name, field, kind),
                mark,
                foreign,
            });
        }
        Err(err("KS_LIMIT", at, text!("Fields derive from each other")))
    }

    /// Where a field is written in a record's constructor, else `fallback`.
    fn field_at(&self, owner: usize, decl: &Refinement, field: &str, fallback: Span) -> Span {
        self.modules[owner]
            .stmts
            .iter()
            .find_map(|stmt| match &stmt.kind {
                S::Fn(f) if f.name == decl.name => f.params.iter().find(|p| p.name == field),
                _ => None,
            })
            .map_or(fallback, |p| (p.start, p.end))
    }

    /// A derived member keeps its source's private mark. A `private` source is
    /// only named in its own file. `private set` is then set by the file that
    /// derives it, which never makes a value of the source.
    pub(super) fn check_derived(
        &self,
        owner: usize,
        decl: &Refinement,
        field: &str,
        kind: &str,
        at: Span,
    ) -> Result<()> {
        let Some(spec) = kind.strip_prefix(FROM) else {
            return Ok(());
        };
        // The field's own span, looked up only for a diagnostic.
        let here = || self.field_at(owner, decl, field, at);
        let source = self.derived(owner, spec, at).map_err(|mut error| {
            (error["start"], error["end"]) = (here().0.into(), here().1.into());
            error
        })?;
        if source.foreign || source.mark != decl.access(field).map(|hidden| !hidden) {
            return Err(private_error(here()));
        }
        Ok(())
    }

    /// Only the file that marks a private field declares it. Any other part of
    /// a composed struct, marked or not, could set it, read it, give it a
    /// default or clear the one it has.
    pub(super) fn check_marks(&self, id: usize, traits: &[usize], at: Span) -> Result<()> {
        let parts = || std::iter::once(&id).chain(traits);
        let mut files: HashMap<&str, usize> = HashMap::new();
        for &part in parts() {
            for (field, _) in &self.declarations[part].private {
                files.entry(field).or_insert_with(|| self.owner_of(part));
            }
        }
        if files.is_empty() {
            return Ok(());
        }
        for &part in parts() {
            let file = self.owner_of(part);
            for (field, _) in &self.declarations[part].members {
                if files
                    .get(field.as_str())
                    .is_some_and(|&marked| marked != file)
                {
                    let own = self.declarations[id];
                    return Err(private_error(self.field_at(
                        self.owner_of(id),
                        own,
                        field,
                        at,
                    )));
                }
            }
        }
        Ok(())
    }

    /// A nested variant cannot declare a field its parent already has, which
    /// could make it optional or loosen it.
    pub(super) fn check_variant(
        &self,
        owner: usize,
        decl: &Refinement,
        traits: &[usize],
        at: Span,
    ) -> Result<()> {
        // `Enum#name` payload records are not variants.
        if !decl.name.contains('.') || decl.name.contains('#') {
            return Ok(());
        }
        for (field, _) in &decl.members {
            if traits
                .iter()
                .any(|&t| self.declarations[t].members.iter().any(|(n, _)| n == field))
            {
                return Err(err(
                    "KS_DUPLICATE",
                    self.field_at(owner, decl, field, at),
                    text!("A nested struct already has this field from its parent"),
                ));
            }
        }
        Ok(())
    }

    /// The `name` of `alias.Outer.name(..)`, the constructor of an imported
    /// nested variant. A local one is an ordinary dotted name.
    pub(super) fn imported_variant(
        &self,
        module: usize,
        alias: &str,
        outer: &str,
        name: &str,
    ) -> Option<(usize, String)> {
        let target = *self.modules[module].imports.get(alias)?;
        let variant = format!("{outer}.{name}");
        self.names[target]
            .contains_key(variant.as_str())
            .then_some((target, variant))
    }

    /// A constructor parameter's type as `describe` writes it.
    pub(super) fn param_kind(&self, owner: usize, kind: &str) -> String {
        if kind.starts_with(FROM) {
            return self.derived_kind(owner, kind);
        }
        kind.to_owned()
    }

    /// The source type of a derived field as `describe` writes it.
    pub(super) fn derived_kind(&self, owner: usize, kind: &str) -> String {
        let resolved = self.resolve(owner, kind);
        let plain = resolved.strip_prefix("hidden ").unwrap_or(&resolved);
        let mark = if is_hidden(&resolved) { "hidden " } else { "" };
        let name = plain.trim_end_matches('?');
        let inline = rule_id(name)
            .map(|id| self.declarations[id])
            .filter(|decl| decl.name.contains('#'));
        match inline {
            Some(decl) => format!("{mark}{}{}", decl.base, &plain[name.len()..]),
            None => format!("{mark}{}", self.written_kind(plain)),
        }
    }
}

impl Compiler<'_, '_> {
    /// `value->toJson(Struct, {extra: 1})`: each field `Struct` derives from
    /// the value's type is read from the value, the rest are written in the
    /// second argument and a default fills what is left. The result is checked like
    /// the struct's own literal and only ever written out, so a `private set`
    /// field may take the source's value in any file.
    pub(super) fn derived_json(
        &mut self,
        receiver: &Expr,
        target: usize,
        args: &[Arg],
        call: &Expr,
    ) -> Result<String> {
        let shape = span(&args[0].value);
        let kind = self.expr(receiver)?;
        self.model = None;
        present(&kind, span(receiver))?;
        let source = rule_id(&kind)
            .filter(|_| !kind.ends_with("[]"))
            .map(|id| self.cx.base_of(id))
            .filter(|&id| {
                let decl = self.cx.declarations.get(id);
                decl.is_some_and(|d| d.base == "interface" && d.contract.is_empty())
            })
            .ok_or_else(|| {
                err(
                    "KS_TYPE",
                    span(receiver),
                    text!("Writing it as another struct needs a value of a struct type"),
                )
            })?;
        // A `toJson` of its own that takes arguments may take a constructor.
        if let Some((owner, method)) = self.cx.method_of(self.module, source, "toJson")
            && self.cx.functions[method - 1].1.params.len() > 1
        {
            #[cfg(feature = "host")]
            self.cx.check_grants(self.module, owner, span(call))?;
            return self.bind_call(owner, method, args, Some((&kind, receiver)));
        }
        // Either struct's own `toJson` may leave out what this would write.
        for id in [source, target] {
            let owner = self.cx.owner_of(id);
            if self.cx.method_of(owner, id, "toJson").is_some() {
                return Err(err(
                    "KS_TYPE",
                    span(call),
                    text!("A type with its own toJson is not written as another struct"),
                ));
            }
        }
        let (extra, keys) = match args.get(1).map(|arg| (&arg.value.kind, arg)) {
            None => (&[][..], &[][..]),
            Some((E::Map(items, keys), arg))
                if arg.label.is_none() && items.len() == keys.len() =>
            {
                (items.as_slice(), keys.as_slice())
            }
            Some((_, arg)) => {
                return Err(err(
                    "KS_ARGUMENT",
                    (arg.start, arg.end),
                    "Write the other fields here, as {field: value}",
                ));
            }
        };
        let owner = self.cx.owner_of(target);
        #[cfg(feature = "host")]
        self.cx.check_grants(self.module, owner, span(call))?;
        for ((name, _), &at) in extra.iter().zip(keys) {
            if !self.cx.program.rules[target].fields.contains_key(name) {
                return Err(err("KS_FIELD", at, text!("Unknown field of this struct")));
            }
            self.private_key(&format!("#{target}"), name, true, at)?;
        }
        let name = self.cx.declarations[target].name.as_str();
        let id = *self.cx.names[owner]
            .get(name)
            .ok_or_else(|| err("KS_TYPE", shape, text!("This struct cannot be built")))?;
        let mut items = self.derived_reads(source, target, extra, shape)?;
        items.extend(extra.iter().cloned());
        let constructor = self.cx.functions[id - 1].1;
        let defaults = constructor.params.iter().enumerate().filter_map(|(i, p)| {
            let default = p.default.as_ref()?;
            let given = items.iter().any(|(name, _)| *name == p.name);
            (!given).then_some((i, p, default))
        });
        let defaults: Vec<_> = defaults.collect();
        let saved = std::mem::replace(&mut self.at, shape);
        let rule = &self.cx.program.rules[target];
        let missing = rule.fields.keys().find(|name| {
            !(rule.optional.contains(*name)
                || items.iter().any(|(given, _)| given == *name)
                || defaults.iter().any(|(_, p, _)| p.name == **name))
        });
        if let Some(name) = missing {
            let text = format!("Missing required field {name}");
            return Err(err("KS_FIELD", shape, &text));
        }
        self.scopes.push(HashMap::new());
        let slot = self.bind(VIEWED, kind, false)?;
        self.emit(Op::Store(slot));
        let count = items.len() + defaults.len();
        let mut keys = HashSet::new();
        for (name, value) in &items {
            if !keys.insert(name) {
                return Err(err("KS_DUPLICATE", span(value), text!("Duplicate map key")));
            }
            let key = self.key(name);
            self.emit(Op::String(key));
            let kind = self.cx.program.rules[target].fields[name].clone();
            let actual = self.expr_for(value, &kind)?;
            self.cast(&actual, &kind, Some(value))?;
        }
        for (i, param, default) in defaults {
            let key = self.key(&param.name);
            self.emit(Op::String(key));
            let from = self.cx.default_owners.get(&(id, i)).copied();
            self.default_argument(from.unwrap_or(owner), &param.ty, default)?;
        }
        self.pop_scope();
        self.emit(Op::Map(count));
        let checked = match self.cx.program.rules[target].numbers.is_empty() {
            true => target,
            false => self.own_rule(target),
        };
        let pc = self.emit(Op::Refine(checked, false, false));
        self.spans[pc] = span(call);
        self.at = saved;
        let key = self.key("toJson");
        self.emit(Op::Method(key as u32, 0));
        Ok("string".into())
    }

    /// The fields of `target` derived from `source` or a struct it composes
    /// and not `given`, each with the expression that reads it. That has no
    /// width, so the editor keeps the written argument's own type.
    fn derived_reads(
        &self,
        source: usize,
        target: usize,
        given: &[(String, Expr)],
        at: Span,
    ) -> Result<Vec<(String, Expr)>> {
        let node = |kind| Expr {
            kind,
            start: at.0,
            end: at.0,
        };
        let sources = self.cx.contributors(source, at)?;
        let mut found = vec![];
        let mut seen = HashSet::new();
        for part in self.cx.contributors(target, at)? {
            let owner = self.cx.owner_of(part);
            for (name, kind) in &self.cx.declarations[part].members {
                // The nearest declaration is the field's. A value written in
                // the second argument replaces the one read here.
                if !seen.insert(name) || given.iter().any(|(n, _)| n == name) {
                    continue;
                }
                let Some((from, field)) = kind
                    .strip_prefix(FROM)
                    .and_then(|spec| spec.rsplit_once('.'))
                else {
                    continue;
                };
                let derives = self
                    .cx
                    .lookup(owner, from)
                    .is_some_and(|id| sources.contains(&id));
                if !derives {
                    continue;
                }
                let optional = self.cx.program.rules[target].optional.contains(name);
                // Only its own file reads a `private` field, and it is never
                // written, so another file leaves an optional one out.
                if let Some((module, false)) = self.cx.private_field(source, field)
                    && module != self.module
                {
                    if optional {
                        continue;
                    }
                    return Err(private_error(at));
                }
                let kind = |id: usize, name: &str| self.cx.program.rules[id].fields.get(name);
                let absent = kind(source, field).is_some_and(|k| accepts_null(k))
                    || self.cx.program.rules[source].optional.contains(field);
                if absent && !optional && !kind(target, name).is_some_and(|k| accepts_null(k)) {
                    return Err(err(
                        "KS_NULLABLE",
                        at,
                        &format!("{name} may be null here. Give it in the second argument"),
                    ));
                }
                let value = Box::new(node(E::Name(VIEWED.into())));
                let read = E::Property(value, field.to_owned(), false, at.0);
                found.push((name.clone(), node(read)));
            }
        }
        Ok(found)
    }
}
