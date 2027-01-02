//! `User.schema`: the JSON Schema of a struct, written where the program is
//! built, so that nothing reads a type while it runs.
use super::*;

/// A struct inside itself, or deeper than this, is only an object.
const DEEPEST: usize = 8;
/// So is each one after this many in one schema: structs that name each other
/// would else be written out without end.
const MOST: usize = 256;

impl Compiler<'_, '_> {
    /// The expression that `of.schema` stands for, when `of` names a struct.
    pub(super) fn schema(&self, of: &Expr, at: &Expr) -> Option<Expr> {
        let id = self.named_struct(of)?;
        let mut kind = self.object(id, at, &mut Seen::default());
        if let E::Map(entries, _) = &mut kind.kind {
            let name = &self.cx.declarations[id].name;
            let name = part(at, E::Str(name.clone()));
            entries.insert(0, ("title".into(), name));
        }
        Some(kind)
    }

    fn object(&self, id: usize, at: &Expr, seen: &mut Seen) -> Expr {
        let decl = self.cx.declarations[id];
        if seen.inside.contains(&id) || seen.inside.len() >= DEEPEST || seen.written >= MOST {
            return map(at, vec![("type", text(at, "object"))]);
        }
        seen.inside.push(id);
        seen.written += 1;
        let rule = &self.cx.program.rules[id];
        // JSON writes a struct with a reader as its one field, which may lead
        // back to the struct.
        if let Some(field) = rule.hooks.iter().find_map(|hook| hook.reads.as_deref())
            && let Some(kind) = rule.fields.get(field)
        {
            let written = self.of_kind(kind, at, seen);
            seen.inside.pop();
            return written;
        }
        let mut fields = vec![];
        let mut required = vec![];
        // As written, and without what only the program may see.
        for (name, _) in &decl.members {
            let Some(kind) = rule.fields.get(name) else {
                continue;
            };
            if name.starts_with('#') || decl.access(name) == Some(true) {
                continue;
            }
            if !rule.optional.contains(name) && !kind.ends_with('?') {
                required.push(text(at, name));
            }
            fields.push((name.as_str(), self.of_kind(kind, at, seen)));
        }
        seen.inside.pop();
        map(
            at,
            vec![
                ("type", text(at, "object")),
                ("properties", map(at, fields)),
                ("required", part(at, E::List(required))),
                ("additionalProperties", part(at, E::Bool(false))),
            ],
        )
    }

    fn of_kind(&self, kind: &str, at: &Expr, seen: &mut Seen) -> Expr {
        // What is covered tells none of its values, as `describe` tells none,
        // and neither does anything inside it.
        let outer = seen.covered;
        seen.covered |= kind.starts_with("hidden ");
        let found = self.of_open_kind(kind, at, seen);
        seen.covered = outer;
        found
    }

    fn of_open_kind(&self, kind: &str, at: &Expr, seen: &mut Seen) -> Expr {
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let kind = kind.trim_end_matches('?');
        if let Some(item) = kind.strip_suffix("[]") {
            return list(at, self.of_kind(item, at, seen));
        }
        if let Some(item) = crate::refinement::entry(kind) {
            let value = self.of_kind(item, at, seen);
            return map(
                at,
                vec![
                    ("type", text(at, "object")),
                    ("additionalProperties", value),
                ],
            );
        }
        let Some(id) = rule_id(kind) else {
            return scalar(at, kind);
        };
        let rule = &self.cx.program.rules[id];
        // A hidden type covers what a list of it holds too.
        seen.covered |= rule.hidden;
        match rule.base {
            "list" | "set" => match rule.fields.get("#item") {
                Some(item) => {
                    let items = self.of_kind(item, at, seen);
                    let mut entries = vec![("type", text(at, "array")), ("items", items)];
                    let bounds = [("minItems", rule.min), ("maxItems", rule.max)];
                    for (key, bound) in bounds {
                        if let Some(bound) = bound.filter(|_| rule.base == "list") {
                            entries.push((key, part(at, E::Int(bound))));
                        }
                    }
                    map(at, entries)
                }
                None => map(at, vec![("type", text(at, "array"))]),
            },
            "map"
                if self
                    .cx
                    .declarations
                    .get(id)
                    .is_some_and(|d| d.base == "interface") =>
            {
                self.object(id, at, seen)
            }
            base => {
                let mut entries = vec![("type", text(at, json_type(base)))];
                // JSON Schema has no keyword for the bounds of money or time.
                let (low, high) = match base {
                    "int" | "float" => ("minimum", "maximum"),
                    _ => ("minLength", "maxLength"),
                };
                let bound = |n: i64| match base {
                    "float" => E::Float(f64::from_bits(crate::refinement::ordered_bits(n))),
                    _ => E::Int(n),
                };
                let counted = !matches!(base, "money" | "duration");
                if let Some(min) = rule.min.filter(|_| counted) {
                    entries.push((low, part(at, bound(min))));
                }
                if let Some(max) = rule.max.filter(|_| counted) {
                    entries.push((high, part(at, bound(max))));
                }
                let names = if rule.variants.is_empty() {
                    &rule.text
                } else {
                    &rule.variants
                };
                let mut listed: Vec<Expr> = names.iter().map(|v| text(at, v)).collect();
                listed.extend(rule.numbers.iter().map(|&n| part(at, E::Int(n))));
                let named = !rule.variants.is_empty();
                if !seen.covered && (rule.one_of && !listed.is_empty() || named) {
                    entries.push(("enum", part(at, E::List(listed))));
                }
                if let Some(pattern) = &rule.pattern {
                    entries.push(("pattern", text(at, &pattern.pattern)));
                }
                map(at, entries)
            }
        }
    }
}

/// The structs that the one being written is inside of, and how many are
/// written so far.
#[derive(Default)]
struct Seen {
    inside: Vec<usize>,
    written: usize,
    /// Whether what is being written is covered.
    covered: bool,
}

fn json_type(base: &str) -> &'static str {
    match base {
        "int" => "integer",
        "float" => "number",
        "bool" => "boolean",
        "map" => "object",
        "list" => "array",
        _ => "string",
    }
}

/// A built-in type: what JSON calls it, and its own name as the format.
fn scalar(at: &Expr, kind: &str) -> Expr {
    if matches!(kind, "any" | "") || kind.contains(['|', '(', '<']) {
        return map(at, vec![]);
    }
    let mut entries = vec![("type", text(at, json_type(kind)))];
    if !matches!(
        kind,
        "int" | "float" | "bool" | "string" | "map" | "list" | "null"
    ) {
        entries.push(("format", text(at, kind)));
    }
    map(at, entries)
}

fn list(at: &Expr, items: Expr) -> Expr {
    map(at, vec![("type", text(at, "array")), ("items", items)])
}

fn part(at: &Expr, kind: E) -> Expr {
    Expr {
        kind,
        start: at.start,
        end: at.end,
    }
}

fn text(at: &Expr, value: &str) -> Expr {
    part(at, E::Str(value.into()))
}

fn map(at: &Expr, entries: Vec<(&str, Expr)>) -> Expr {
    let entries = entries.into_iter().map(|(k, v)| (k.to_owned(), v));
    part(at, E::Map(entries.collect(), vec![]))
}
