//! `json Name for Type`: a struct's fields under the keys of another program,
//! or behind a path into its nested data. A mapping is a rule that no value is
//! checked against. Its fields hold the path of each struct field, `#json` the
//! struct, `#rest` the field that keeps unknown keys, `#strict` that they are
//! refused and `#=field` the mapping of a nested struct.
use crate::{
    form,
    gc::Shared,
    refinement::{self, Failure, MAX_FAILURES, Rule, owned},
    runtime,
    values::{Val, distinct},
};
use std::collections::BTreeMap;

type Fields = crate::values::Entries;

/// Between the steps of a path. No key of a mapping holds it, and it sorts
/// before every character that one may hold.
pub const STEP: char = '\u{1}';
/// Before a step that is a position in a list.
pub const AT: char = '\u{2}';
/// An unknown key is named in a failure up to this many characters.
const MAX_KEY_SHOWN: usize = 128;

struct Mapping<'a> {
    table: &'a Rule,
    /// The struct, as a type and as its rule.
    target: &'a str,
    owner: &'a Rule,
}

impl<'a> Mapping<'a> {
    fn of(id: &str, rules: &'a [Rule]) -> Result<Self, String> {
        let find = |id: &str| rules.get(refinement::rule_id(id)?);
        let found = find(id).and_then(|table| {
            let target = table.fields.get("#json")?;
            Some(Self {
                table,
                target,
                owner: find(target)?,
            })
        });
        found.ok_or_else(|| "KS_TYPE".into())
    }

    /// Each field that has a key, with its path.
    fn fields(&self) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.table
            .fields
            .iter()
            .map(|(field, path)| (&**field, &**path))
            .filter(|(field, _)| !field.starts_with('#'))
    }

    /// Sorted, so the paths that share their first steps stand together.
    fn paths(&self) -> Vec<&'a str> {
        distinct(self.fields().map(|(_, path)| path))
            .into_iter()
            .collect()
    }

    fn nested(&self, field: &str) -> Option<&'a str> {
        let id = self.table.fields.get(format!("#={field}").as_str());
        id.map(|id| &**id)
    }

    /// Whether `key` may sit in the `...field` map: not the name of another
    /// declared field, so it can never pose as one.
    fn keeps(&self, key: &str) -> bool {
        self.table
            .fields
            .get("#rest")
            .is_some_and(|rest| *key == **rest)
            || !self.owner.fields.contains_key(key)
    }
}

/// Why a path leads to no value.
enum Miss {
    Absent,
    /// The value it goes through is null.
    Null,
    /// The path up to this length holds something else than this type.
    Wrong(usize, &'static str),
}

fn find<'a>(data: &'a Fields, path: &str) -> Result<&'a Val, Miss> {
    let mut steps = path.split(STEP);
    let first = steps.next().unwrap_or_default();
    let mut at = data.get(first).ok_or(Miss::Absent)?;
    let mut walked = first.len();
    for step in steps {
        at = match (step.strip_prefix(AT), at) {
            (_, Val::Null) => return Err(Miss::Null),
            (Some(n), Val::List(items)) => {
                let n = n.parse::<usize>().ok();
                n.and_then(|n| items.get(n)).ok_or(Miss::Absent)?
            }
            (None, Val::Map(items)) => items.get(step).ok_or(Miss::Absent)?,
            (Some(_), _) => return Err(Miss::Wrong(walked, "list")),
            (None, _) => return Err(Miss::Wrong(walked, "map")),
        };
        walked += STEP.len_utf8() + step.len();
    }
    Ok(at)
}

/// Adds `path` to `out` as a person writes it.
fn spell(out: &mut String, path: &str) {
    for step in path.split(STEP) {
        match step.strip_prefix(AT) {
            Some(n) => out.extend(["[", n, "]"]),
            None => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(step);
            }
        }
    }
}

pub fn spelled(path: &str) -> String {
    let mut out = String::new();
    spell(&mut out, path);
    out
}

/// The path of `field` in the mapping `id`, as a failure names it.
pub fn key(id: &str, field: &str, rules: &[Rule]) -> String {
    let path = Mapping::of(id, rules).map(|m| m.table.fields.get(field));
    path.ok()
        .flatten()
        .map_or_else(|| field.into(), |p| spelled(p))
}

fn wrong(path: String, expected: &str, code: &str) -> Failure {
    Failure {
        path,
        expected: expected.into(),
        code: code.into(),
        fields: vec![],
        rule: "",
        message: String::new(),
    }
}

/// `value` as `kind`, with the keys of the mapping `id` made field names. What
/// no later check can say goes to `found`, under the sender's keys after `at`.
fn renamed(
    value: &Val,
    kind: &str,
    id: &str,
    at: &str,
    found: &mut Vec<Failure>,
    rules: &[Rule],
) -> Result<Val, String> {
    let kind = form::bare(kind).0;
    let data = match (form::item(kind, rules), value) {
        (Some(item), Val::List(items)) => {
            let one = |(i, value)| renamed(value, item, id, &format!("{at}[{i}]"), found, rules);
            let items = items
                .iter()
                .enumerate()
                .map(one)
                .collect::<Result<_, _>>()?;
            return Ok(Val::List(Shared::new(items)));
        }
        (None, Val::Map(data)) => data,
        _ => return Ok(value.clone()),
    };
    crate::memory::check()?;
    let map = Mapping::of(id, rules)?;
    let mut fields = Fields::new();
    let mut declared: Vec<_> = map.fields().collect();
    // In the order sent. What was not sent comes last.
    let sent = |path: &str| {
        let first = path.split(STEP).next().unwrap_or(path);
        data.position(first).unwrap_or(usize::MAX)
    };
    crate::maps::arrange(&mut declared, &mut |a, b| sent(a.1).cmp(&sent(b.1)));
    for (field, path) in declared {
        let kind = map.owner.fields.get(field).map_or("", |kind| &**kind);
        // A supplied private field is refused, never dropped.
        let own = map.owner.private(field).and_then(|_| data.get(field));
        let value = match own.map_or_else(|| find(data, path), Ok) {
            Ok(value) => match map.nested(field).filter(|_| own.is_none()) {
                Some(id) => {
                    let mut at = at.to_owned();
                    spell(&mut at, path);
                    renamed(value, kind, id, &at, found, rules)?
                }
                None => value.clone(),
            },
            Err(Miss::Null) if kind.ends_with('?') => Val::Null,
            Err(Miss::Wrong(end, expected)) => {
                let mut at = at.to_owned();
                spell(&mut at, &path[..end]);
                // Every field behind it is missing for one reason.
                if found.len() < MAX_FAILURES && !found.iter().any(|f| f.path == at) {
                    found.push(wrong(at, expected, "KS_TYPE"));
                }
                continue;
            }
            Err(_) => continue,
        };
        fields.insert(owned(field), value);
    }
    if let Some(rest) = map.table.fields.get("#rest") {
        let extra = beside(data, &map.paths(), &|key| map.keeps(key), &mut |_, _| true);
        fields.insert(owned(rest), Val::Map(Shared::new(extra)));
    }
    if map.table.fields.contains_key("#strict") {
        // A private field's name is already refused as `KS_PRIVATE`.
        let unknown = |key: &str| map.owner.private(key).is_none();
        beside(data, &map.paths(), &unknown, &mut |above, key| {
            if found.len() < MAX_FAILURES {
                let mut path = at.to_owned();
                above.iter().for_each(|step| spell(&mut path, step));
                let short: String = key.chars().take(MAX_KEY_SHOWN).collect();
                spell(&mut path, &short);
                // Nothing is expected there. A missing field names its type.
                found.push(wrong(path, "", "KS_FIELD"));
            }
            false
        });
    }
    Ok(Val::Map(Shared::new(fields)))
}

/// What `data` holds beside `paths`, in the parents they go through too. What
/// a list holds is not looked at. `first` says which keys of the first level
/// count, and `keep` gets the steps above a key and the key.
fn beside(
    data: &Fields,
    paths: &[&str],
    first: &dyn Fn(&str) -> bool,
    keep: &mut dyn FnMut(&[&str], &str) -> bool,
) -> Fields {
    fn walk<'a>(
        data: &'a Fields,
        paths: &[&str],
        first: &dyn Fn(&str) -> bool,
        keep: &mut dyn FnMut(&[&str], &str) -> bool,
        above: &mut Vec<&'a str>,
    ) -> Fields {
        let mut left = Fields::new();
        for (key, value) in data {
            // The steps are compared, so a key that holds `STEP` is no path.
            let step = |path: &&str| path.split(STEP).next().unwrap_or_default().cmp(key);
            let from = paths.partition_point(|path| step(path).is_lt());
            let under = &paths[from..];
            let under = &under[..under.partition_point(|path| step(path).is_eq())];
            let value = match (under, value) {
                ([], _) if !above.is_empty() || first(key) => match keep(above, key) {
                    true => value.clone(),
                    false => continue,
                },
                ([path, ..], Val::Map(inner)) if path.len() > key.len() => {
                    let at = key.len() + STEP.len_utf8();
                    let under: Vec<&str> = under.iter().map(|path| &path[at..]).collect();
                    if under[0].starts_with(AT) {
                        continue;
                    }
                    above.push(key);
                    let inner = walk(inner, &under, first, keep, above);
                    above.pop();
                    if inner.is_empty() {
                        continue;
                    }
                    Val::Map(Shared::new(inner))
                }
                _ => continue,
            };
            left.insert(key.clone(), value);
        }
        left
    }
    walk(data, paths, first, keep, &mut vec![])
}

/// `failure` under the sender's keys. None for a field behind something that
/// is no object, which is reported there.
fn keyed(mut failure: Failure, sent: &Val, id: &str, rules: &[Rule]) -> Option<Failure> {
    let private = failure.code == "KS_PRIVATE";
    let (mut path, mut at) = (String::new(), Some(sent));
    let mut map = Mapping::of(id, rules).ok();
    let mut rest = failure.path.as_str();
    while let Some(current) = map.as_ref().filter(|_| !rest.is_empty()) {
        if let Some((n, tail)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            path.extend(["[", n, "]"]);
            at = match at {
                Some(Val::List(items)) => n.parse::<usize>().ok().and_then(|n| items.get(n)),
                _ => None,
            };
            rest = tail;
            continue;
        }
        let name = rest.strip_prefix('.').unwrap_or(rest);
        let (name, tail) = name.split_at(name.find(['.', '[']).unwrap_or(name.len()));
        let Some(key) = current.table.fields.get(name) else {
            break;
        };
        if let Some(Val::Map(data)) = at {
            at = match find(data, key) {
                Err(Miss::Wrong(..)) if !private => return None,
                found => found.ok(),
            };
        }
        spell(&mut path, key);
        rest = tail;
        map = current
            .nested(name)
            .and_then(|id| Mapping::of(id, rules).ok());
    }
    path.push_str(rest);
    // A rule of a mapped struct itself names its fields by its keys.
    if let Some(map) = map.filter(|_| rest.is_empty()) {
        for field in &mut failure.fields {
            if let Some(key) = map.table.fields.get(field.as_str()) {
                *field = spelled(key);
            }
        }
    }
    failure.path = path;
    Some(failure)
}

/// Data read through the mapping `spec`, or a list of it: `#4` or `#4[]`. The
/// struct's own check decides what the keys do not.
pub fn read(sent: Val, spec: &str, rules: &[Rule]) -> Result<Result<Val, Val>, String> {
    let id = spec.trim_end_matches("[]");
    let target = Mapping::of(id, rules)?.target;
    let kind = format!("{target}{}", &spec[id.len()..]);
    let mut found = vec![];
    let value = renamed(&sent, &kind, id, "", &mut found, rules)?;
    let (code, failures) = match runtime::cast_in(value.clone(), &kind, rules, true) {
        Ok(value) if found.is_empty() => return Ok(Ok(value)),
        Ok(_) => (String::new(), vec![]),
        Err(code) if code.ends_with("LIMIT") => return Err(code),
        Err(code) => (code, refinement::locate(value, &kind, rules, true)),
    };
    let failures = failures.into_iter();
    let mut failures: Vec<Failure> = failures
        .filter_map(|f| keyed(f, &sent, id, rules))
        .collect();
    failures.append(&mut found);
    failures.truncate(MAX_FAILURES);
    let first = failures
        .iter()
        .find(|f| f.code == code)
        .or(failures.first());
    let code = first.ok_or("KS_TYPE")?.code.clone();
    Ok(Err(runtime::type_failure(&code, &failures)))
}

/// The JSON object `sent` with the field names of the struct behind `id`.
pub fn fields(sent: &Val, id: &str, rules: &[Rule]) -> Result<Val, String> {
    let target = Mapping::of(id, rules)?.target;
    renamed(sent, target, id, "", &mut vec![], rules)
}

/// The declared fields of a checked struct under their keys, without the
/// hidden and private ones.
pub fn written(value: Val, spec: &str, rules: &[Rule]) -> Result<Val, String> {
    let id = spec.trim_end_matches("[]");
    match (&value, spec.len() > id.len()) {
        (Val::Map(data), false) => object(data, id, rules),
        (Val::List(_), true) => out(&value, id, rules),
        (Val::Hidden(_), _) => Err("KS_HIDDEN".into()),
        _ => Err("KS_TYPE".into()),
    }
}

fn out(value: &Val, id: &str, rules: &[Rule]) -> Result<Val, String> {
    match value {
        Val::List(items) => {
            let items = items.iter().map(|value| out(value, id, rules));
            Ok(Val::List(Shared::new(items.collect::<Result<_, _>>()?)))
        }
        // What `jsonAs` asked for stays as it is.
        Val::Map(data) if data.written().is_none() => object(data, id, rules),
        other => Ok(other.clone()),
    }
}

fn object(data: &Fields, id: &str, rules: &[Rule]) -> Result<Val, String> {
    crate::memory::check()?;
    let map = Mapping::of(id, rules)?;
    let mut all = Fields::new();
    // In the order that the value holds them.
    let held = |field: &str| data.position(field).unwrap_or(usize::MAX);
    let mut declared: Vec<_> = map.fields().collect();
    crate::maps::arrange(&mut declared, &mut |a, b| held(a.0).cmp(&held(b.0)));
    for (field, path) in declared {
        let value = match data.get(field) {
            Some(value) if !value.is_private() && !map.table.optional.contains(field) => value,
            _ => continue,
        };
        let value = match map.nested(field) {
            Some(id) => out(value, id, rules)?,
            None => value.clone(),
        };
        place(&mut all, path, value);
    }
    // Kept keys go back behind the declared ones and never replace one,
    // whatever code put in the map. A hidden map is not opened.
    let rest = map.table.fields.get("#rest");
    if let Some(Val::Map(extra)) = rest.and_then(|rest| data.get(&**rest)) {
        let keep = &mut |_: &[&str], _: &str| true;
        join(
            &mut all,
            beside(extra, &map.paths(), &|key| map.keeps(key), keep),
        );
    }
    Ok(Val::Map(Shared::new(all)))
}

/// Puts what `more` holds behind what `out` holds. What is there stays.
fn join(out: &mut Fields, more: Fields) {
    for (key, value) in more {
        match (out.get_mut(key.as_str()), value) {
            (Some(Val::Map(inner)), Val::Map(more)) => join(inner.make_mut(), (*more).clone()),
            (Some(_), _) => {}
            (None, value) => {
                out.insert(key, value);
            }
        }
    }
}

fn place(out: &mut Fields, path: &str, value: Val) {
    let Some((key, rest)) = path.split_once(STEP) else {
        out.insert(path.into(), value);
        return;
    };
    if !matches!(out.get(key), Some(Val::Map(_))) {
        out.insert(key.into(), Val::Map(Shared::new(Fields::new())));
    }
    if let Some(Val::Map(inner)) = out.get_mut(key) {
        place(inner.make_mut(), rest, value);
    }
}
