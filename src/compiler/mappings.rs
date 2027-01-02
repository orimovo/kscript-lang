//! `json Name for Type`: the table behind a mapping, and the calls that read
//! or write through one. See `mapped` for what the table holds.
use super::*;
use crate::{
    form, mapped,
    syntax::{AT, JsonMapping, STEP},
};

const _: () = assert!(STEP == mapped::STEP && AT == mapped::AT);

const OWN: &str = "A type with its own toJson takes no mapping";

/// The `json` mapping an argument names, or a list of it.
#[derive(Clone, Copy)]
pub(super) struct Named {
    pub(super) id: usize,
    pub(super) list: bool,
}

/// Whether the path `a` is `b` or goes through it. `a` sorts after `b`.
fn within(a: &str, b: &str) -> bool {
    a.strip_prefix(b)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(STEP))
}

/// Whether two paths need a list and an object at one place.
fn differ(a: &str, b: &str) -> bool {
    let mut steps = a.split(STEP).zip(b.split(STEP));
    let other = steps.find(|(a, b)| a != b);
    other.is_some_and(|(a, b)| a.starts_with(AT) != b.starts_with(AT))
}

impl Context<'_> {
    /// Images and standalone builds carry a mapping's table as any rule, and no
    /// value is ever checked against it.
    pub(super) fn finish_mappings(&mut self, first: usize) -> Result<()> {
        for owner in first..self.modules.len() {
            let module = &self.modules[owner];
            for (index, stmt) in module.stmts.iter().enumerate() {
                let S::Type(decl) = &stmt.kind else { continue };
                let Some(mapping) = &decl.mapping else {
                    continue;
                };
                let id = self.type_ids[owner][decl.name.as_str()];
                let rule = self.mapping_rule(owner, mapping);
                let rule = rule.map_err(|e| in_declaration(module, index, e))?;
                let table = &mut self.program.rules[id];
                table.fields = rule.0;
                table.optional = rule.1;
            }
        }
        Ok(())
    }

    /// The struct a mapping is for.
    fn mapped_struct(&self, owner: usize, mapping: &JsonMapping) -> Result<usize> {
        let (target, start, end) = &mapping.target;
        let id = self.lookup(owner, target).filter(|&id| {
            let decl = self.declarations[id];
            decl.base == "interface"
                && decl.contract.is_empty()
                && decl.params.is_empty()
                && !decl.error
                && self.program.rules[id].base == "map"
        });
        id.ok_or_else(|| {
            err(
                "KS_TYPE",
                (*start, *end),
                text!("A JSON mapping names a struct"),
            )
        })
    }

    /// The mapping `name` in the module `owner`, for the struct `target`.
    pub(super) fn mapping_for(
        &self,
        owner: usize,
        name: &str,
        target: Option<usize>,
        at: Span,
    ) -> Result<usize> {
        let found = self.lookup(owner, name).filter(|&id| self.is_mapping(id));
        let id = found
            .ok_or_else(|| err("KS_TYPE", at, text!("Expected the name of a JSON mapping")))?;
        let mapping = self.declarations[id].mapping.as_ref().unwrap();
        let own = self.mapped_struct(self.owner_of(id), mapping).ok();
        match own.is_some() && own == target {
            true => Ok(id),
            false => Err(err("KS_TYPE", at, text!("The mapping is for another type"))),
        }
    }

    fn is_mapping(&self, id: usize) -> bool {
        let decl = self.declarations.get(id);
        decl.is_some_and(|d| d.mapping.is_some())
    }

    fn mapping_rule(
        &self,
        owner: usize,
        mapping: &JsonMapping,
    ) -> Result<(BTreeMap<String, String>, BTreeSet<String>)> {
        let id = self.mapped_struct(owner, mapping)?;
        let rule = &self.program.rules[id];
        let mut table = BTreeMap::from([("#json".to_owned(), format!("#{id}"))]);
        if mapping.strict {
            table.insert("#strict".to_owned(), String::new());
        }
        // Each path with its field, and the place of an entry that gives it.
        let mut paths: Vec<(&str, Option<Span>)> = vec![];
        for key in &mapping.keys {
            let at = (key.start, key.end);
            let Some(kind) = rule.fields.get(&key.field) else {
                return Err(err("KS_FIELD", at, text!("Unknown interface field")));
            };
            if rule.private(&key.field) == Some(true) {
                return Err(private_error(at));
            }
            // Input under a private field's name is refused, so no other
            // field could ever be read from it.
            let first = key.path.split(STEP).next().unwrap_or_default();
            if first != key.field && rule.private(first).is_some() {
                return Err(err(
                    "KS_DUPLICATE",
                    at,
                    text!("Two fields share a JSON key"),
                ));
            }
            if mapping.strict && key.path.contains(AT) {
                return Err(err(
                    "KS_TYPE",
                    at,
                    text!("A strict mapping cannot read one entry of a list"),
                ));
            }
            if table.insert(key.field.clone(), key.path.clone()).is_some() {
                return Err(err("KS_DUPLICATE", at, "Duplicate field"));
            }
            if let Some((name, start, end)) = &key.with {
                let mut kind = form::bare(kind).0;
                while let Some(item) = form::item(kind, &self.program.rules) {
                    kind = form::bare(item).0;
                }
                let nested = self.mapping_for(owner, name, rule_id(kind), (*start, *end))?;
                table.insert(format!("#={}", key.field), format!("#{nested}"));
            }
            paths.push((&key.path, Some(at)));
        }
        let rest = mapping.rest.first();
        if let Some((field, start, end)) = rest {
            let at = (*start, *end);
            if mapping.strict {
                return Err(err(
                    "KS_TYPE",
                    at,
                    text!("A strict mapping keeps no unknown keys"),
                ));
            }
            let Some(kind) = rule.fields.get(field) else {
                return Err(err("KS_FIELD", at, text!("Unknown interface field")));
            };
            if rule.private(field).is_some() {
                return Err(private_error(at));
            }
            if kind.trim_end_matches('?') != "map" {
                return Err(err(
                    "KS_TYPE",
                    at,
                    text!("Unknown keys are kept in a map field"),
                ));
            }
            if table.contains_key(field) {
                return Err(err("KS_DUPLICATE", at, "Duplicate field"));
            }
            table.insert("#rest".to_owned(), field.clone());
        }
        let mut omitted = BTreeSet::new();
        for (field, kind) in &rule.fields {
            // The field that keeps unknown keys has no key of its own.
            if rest.is_some_and(|(name, ..)| name == field) {
                continue;
            }
            if is_hidden(kind) || rule.private(field) == Some(true) {
                omitted.insert(field.clone());
            }
            if !table.contains_key(field) {
                paths.push((field, None));
                table.insert(field.clone(), field.clone());
            }
        }
        // Two fields at one place would make input and output ambiguous. Next
        // to each other stand a path and what goes through it.
        maps::sort(&mut paths);
        for pair in paths.windows(2) {
            let ((a, one), (b, two)) = (pair[0], pair[1]);
            let shared = within(b, a);
            if shared || differ(a, b) {
                // The later entry. A field without one has no place to show.
                let at = one.max(two).unwrap_or((mapping.target.1, mapping.target.2));
                return Err(match shared {
                    true => err("KS_DUPLICATE", at, text!("Two fields share a JSON key")),
                    false => err(
                        "KS_TYPE",
                        at,
                        text!(
                            "Another path reads an object where this reads a list, or the other way round"
                        ),
                    ),
                });
            }
        }
        Ok((table, omitted))
    }

    /// Why `value->toJson(Name)` cannot write through a mapping, if it cannot.
    fn unwritable(&self, id: usize, seen: &mut Vec<usize>) -> Option<&'static str> {
        if seen.contains(&id) {
            return None;
        }
        seen.push(id);
        let table = &self.program.rules[id].fields;
        // A type's own `toJson` may leave fields out, which a mapping must
        // not put back.
        if let Some(id) = rule_id(&table["#json"])
            && self.method_of(self.owner_of(id), id, "toJson").is_some()
        {
            return Some(OWN);
        }
        let mut nested = table.iter().filter(|(field, _)| field.starts_with("#="));
        match table.values().any(|path| path.contains(AT)) {
            true => Some(text!(
                "This mapping reads one entry of a list, which is not enough to write it"
            )),
            false => nested.find_map(|(_, id)| self.unwritable(rule_id(id)?, seen)),
        }
    }

    pub(super) fn describe_mapping(&self, rule: &Rule, into: &mut Value) {
        let table = &rule.fields;
        into["for"] = json!(self.written_kind(&table["#json"]));
        if table.contains_key("#strict") {
            into["strict"] = json!(true);
        }
        if let Some(rest) = table.get("#rest") {
            into["rest"] = json!(rest);
        }
        let (mut keys, mut with) = (json!({}), json!({}));
        for (field, value) in table {
            if let Some(field) = field.strip_prefix("#=") {
                let nested = rule_id(value).map(|id| &self.declarations[id].name);
                with[field] = json!(nested);
            } else if !field.starts_with('#') && !rule.optional.contains(field) {
                keys[field] = json!(mapped::spelled(value));
            }
        }
        into["keys"] = keys;
        if with != json!({}) {
            into["with"] = with;
        }
    }
}

impl Compiler<'_, '_> {
    /// The `json` mapping an argument names, unless a binding shadows it, or a
    /// list of it: `[Name]`.
    pub(super) fn json_mapping(&self, e: &Expr) -> Result<Option<Named>> {
        if let E::List(items) = &e.kind {
            let [item] = items.as_slice() else {
                return Ok(None);
            };
            return Ok(self.named_mapping(item).map(|id| Named { id, list: true }));
        }
        Ok(self.named_mapping(e).map(|id| Named { id, list: false }))
    }

    /// `let all: list<Repo> = text->parseJson(RepoApi)` needs `[RepoApi]`.
    pub(super) fn one_or_list(&self, value: &Expr, actual: &str, expected: &str) -> Result<()> {
        let E::Method(_, name, args, _) = &value.kind else {
            return Ok(());
        };
        let [arg] = args.as_slice() else {
            return Ok(());
        };
        let plain = |kind: &str| kind.trim_end_matches('?').trim_end_matches("[]").to_owned();
        let list = item_rule(expected).is_some();
        if name != "parseJson"
            || list == item_rule(actual).is_some()
            || plain(actual) != plain(expected)
            || self.json_mapping(&arg.value)?.is_none()
        {
            return Ok(());
        }
        let hint = match list {
            true => text!("A list is read with the mapping in brackets: parseJson([Name])"),
            false => text!("One value is read with the mapping without brackets: parseJson(Name)"),
        };
        Err(err("KS_TYPE", span(value), hint))
    }

    fn named_mapping(&self, e: &Expr) -> Option<usize> {
        let name = spelled(e)?;
        let local = self.find(name.split('.').next()?).is_ok();
        let id = self.cx.lookup(self.module, &name).filter(|_| !local)?;
        self.cx.is_mapping(id).then_some(id)
    }

    /// `text->parseJson(Name)` renames the wire keys, then checks the struct
    /// like any decoded data. `value->toJson(Name)` writes its declared
    /// fields under those keys. Both are a `Boundary`: `=` reads, `+` writes.
    pub(super) fn mapped_json(
        &mut self,
        receiver: &Expr,
        name: &str,
        mapping: Named,
        arg: &Expr,
        call: &Expr,
    ) -> Result<String> {
        let table = &self.cx.program.rules[mapping.id].fields;
        let one = table["#json"].clone();
        let list = if mapping.list { "[]" } else { "" };
        let target = format!("{one}{list}");
        let kind = self.expr(receiver)?;
        present(&kind, span(receiver))?;
        let reads = name == "parseJson";
        if reads {
            if !matches!(&*self.cx.underlying(&kind), "string" | "any") {
                return Err(err(
                    "KS_TYPE",
                    span(receiver),
                    text!("parseJson reads a string"),
                ));
            }
            self.cx.decodable(&one, span(call))?;
            let k = self.key(name);
            self.emit(Op::Method(k as u32, 0));
        } else {
            // Indexing a list reads `any`, and `map` makes an untyped list:
            // check it as the struct first.
            let kind = if kind == "any" || mapping.list && matches!(&*kind, "list" | "any[]") {
                self.cast_argument(&kind, &target, None, false)?;
                target.clone()
            } else {
                kind
            };
            if kind != target {
                let other = match mapping.list {
                    _ if kind == format!("{one}[]") => {
                        text!("A list takes the mapping in brackets: toJson([Name])")
                    }
                    true if kind == one => {
                        text!("One value takes the mapping without brackets: toJson(Name)")
                    }
                    _ => text!("The mapping is for another type"),
                };
                return Err(err("KS_TYPE", span(receiver), other));
            }
            if let Some(reason) = self.cx.unwritable(mapping.id, &mut vec![]) {
                let at = if reason == OWN { call } else { arg };
                return Err(err("KS_TYPE", span(at), reason));
            }
        }
        let how = if reads { '=' } else { '+' };
        let k = self.key(&format!("{how}#{}{list}", mapping.id));
        let pc = self.emit(Op::Boundary(k));
        self.spans[pc] = span(call);
        if reads {
            return Ok(target);
        }
        let k = self.key(name);
        self.emit(Op::Method(k as u32, 0));
        Ok("string".into())
    }
}
