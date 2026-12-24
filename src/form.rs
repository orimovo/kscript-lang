//! Form reading. A form sends only text, so the declared type decides what
//! each field becomes. A typed handler whose body is a form, `T.fromForm`
//! and the inputs of a component action read by these rules. Everything else
//! stays strict: no other text becomes a number.
use crate::{
    gc::Shared,
    refinement::{Failure, Rule, name, rule_id},
    values::{Val, ordered},
};
use std::collections::BTreeMap;

/// Digits on each side of the point of a decimal number.
const DIGITS: usize = 15;

/// `hidden T?` without its marks, and whether it takes null.
fn bare(kind: &str) -> (&str, bool) {
    let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
    (kind.trim_end_matches('?'), kind.ends_with('?'))
}

fn rule<'a>(kind: &str, rules: &'a [Rule]) -> Option<&'a Rule> {
    rules.get(rule_id(kind)?)
}

/// The type of the items, if `kind` is a list. An untyped `list` holds `any`.
fn item<'a>(kind: &'a str, rules: &'a [Rule]) -> Option<&'a str> {
    if kind == "list" {
        return Some("any");
    }
    if let Some(item) = kind.strip_suffix("[]") {
        return Some(item);
    }
    let rule = rule(kind, rules).filter(|rule| rule.base == "list")?;
    rule.fields.get("#item").map(String::as_str)
}

fn blank(value: &Val) -> bool {
    match value {
        Val::Str(text) => text.trim().is_empty(),
        Val::Hidden(inner) => blank(inner),
        _ => false,
    }
}

/// One canonical text per number, so `+7`, `007` and `7.0` cannot alias `7`.
fn number(text: &str) -> Option<(&str, &str)> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, part) = digits.split_once('.').unwrap_or((digits, "0"));
    let plain = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let zero = whole.starts_with('0') && whole != "0";
    // Nothing is written `-0`.
    let signed = text.len() != digits.len() && digits.bytes().all(|b| matches!(b, b'0' | b'.'));
    (plain(whole) && plain(part) && !zero && !signed).then_some((whole, part))
}

/// The value one text has as `kind`. Text that is none stays text, so the
/// type's own check refuses it.
fn scalar(value: Val, kind: &str, rules: &[Rule]) -> Val {
    let Val::Str(text) = &value else {
        return value;
    };
    let read = match rule(kind, rules).map_or(kind, |rule| rule.base) {
        "int" => number(text)
            .filter(|_| !text.contains('.'))
            .and_then(|_| text.parse().ok())
            .map(Val::Int),
        "float" => number(text)
            .filter(|(whole, part)| whole.len() <= DIGITS && part.len() <= DIGITS)
            .and_then(|_| text.parse().ok())
            .map(Val::Float),
        // A checkbox without a value sends `on`.
        "bool" => match &**text {
            "on" | "true" | "1" => Some(Val::Bool(true)),
            "off" | "false" | "0" => Some(Val::Bool(false)),
            _ => None,
        },
        _ => None,
    };
    read.unwrap_or(value)
}

/// What was sent for `kind`, by the rules above. A cover stays on.
pub fn convert(value: Val, kind: &str, rules: &[Rule]) -> Val {
    if value.is_private() {
        return value;
    }
    if matches!(value, Val::Hidden(_)) {
        return convert(value.reveal(), kind, rules).hide();
    }
    let (kind, _) = bare(kind);
    let Some(kind) = item(kind, rules) else {
        return scalar(value, kind, rules);
    };
    let (inner, nullable) = bare(kind);
    let one = |value: Val| match nullable && blank(&value) {
        true => Val::Null,
        false => scalar(value, inner, rules),
    };
    match value {
        // A name sent once is one text.
        Val::Str(_) => Val::List(Shared::new(vec![one(value)])),
        Val::List(items) => Val::List(Shared::new(items.iter().cloned().map(one).collect())),
        // A file, or whatever else a form may send later, is the type's own.
        other => other,
    }
}

/// The value of a field that a browser does not send: a checkbox without a
/// tick, or a list without a choice.
fn unticked(kind: &str, rules: &[Rule]) -> Option<Val> {
    let (plain, nullable) = bare(kind);
    let tick = rule(plain, rules).map_or(plain, |rule| rule.base) == "bool";
    match item(plain, rules).is_some() {
        _ if nullable && tick => Some(Val::Null),
        true if !nullable => Some(Val::List(Shared::new(vec![]))),
        _ => tick.then_some(Val::Bool(false)),
    }
}

/// The fields of `rule` in `sent`. A name it does not declare is dropped, so
/// a spread never carries `role=admin`.
fn fields(sent: &BTreeMap<String, Val>, rule: &Rule, rules: &[Rule]) -> BTreeMap<String, Val> {
    ordered(rule.fields.iter().filter_map(|(key, kind)| {
        let value = sent.get(key);
        // Refused by the check, and never filled in here.
        if rule.private(key).is_some() {
            return Some((key.clone(), value?.clone()));
        }
        let nullable = kind.ends_with('?');
        let value = match value.filter(|value| !(nullable && blank(value))) {
            Some(value) => convert(value.clone(), kind, rules),
            None if rule.optional.contains(key) => return None,
            None if nullable => Val::Null,
            None => unticked(kind, rules)?,
        };
        Some((key.clone(), value))
    }))
}

/// The inputs of a component action, before their check. An input that did not
/// arrive is refused by it, except where a browser sends nothing: a checkbox
/// without a tick and a list without a choice.
pub fn inputs(value: Val, ty: &str, rules: &[Rule]) -> Val {
    let (Val::Map(sent), Some(record)) = (&value, rule(ty, rules)) else {
        return value;
    };
    let mut read = (**sent).clone();
    for (key, kind) in &record.fields {
        let value = match sent.get(key) {
            Some(value) => convert(value.clone(), kind, rules),
            None => match unticked(kind, rules) {
                Some(value) => value,
                None => continue,
            },
        };
        read.insert(key.clone(), value);
    }
    Val::Map(Shared::new(read))
}

/// `value` as `ty` reads it from a form, before its check.
pub fn read(value: Val, ty: &str, rules: &[Rule]) -> Val {
    let Val::Map(sent) = &value else {
        return value;
    };
    let shape = match rule(ty, rules) {
        // The struct its literal field names. Without one the check reports.
        Some(union) if union.base == "union" => union
            .member(sent, 0, rules)
            .ok()
            .and_then(|kind| rule(kind, rules)),
        other => other,
    };
    match shape.filter(|rule| rule.base == "map") {
        Some(rule) => Val::Map(Shared::new(fields(sent, rule, rules))),
        None => value,
    }
}

/// A field nobody filled in is missing, whatever its type says of blank text.
pub fn unfilled(failures: &mut [Failure], read: &Val) {
    let Val::Map(fields) = read else {
        return;
    };
    for failure in failures {
        let (key, at) = match failure.path.split_once('[') {
            Some((key, at)) => (key, at.trim_end_matches(']').parse().ok()),
            None => (&*failure.path, None),
        };
        let sent = match (fields.get(key).cloned().map(Val::reveal), at) {
            (Some(Val::List(items)), Some(at)) => items.get::<usize>(at).cloned(),
            (value, _) => value,
        };
        if failure.code != "KS_PRIVATE" && sent.as_ref().is_some_and(blank) {
            failure.code = "KS_FIELD".into();
        }
    }
}

/// Whether a page may show what was sent for `kind`: one value, or a list of
/// them. A type this does not know is not shown.
fn shown(kind: &str, list: bool, rules: &[Rule]) -> bool {
    if kind.starts_with("hidden ") {
        return false;
    }
    let (kind, _) = bare(kind);
    if let Some(item) = item(kind, rules) {
        return list && shown(item, false, rules);
    }
    match rule(kind, rules) {
        Some(rule) => !rule.hidden && rule.fields.is_empty() && value_type(rule.base),
        None => value_type(kind),
    }
}

fn value_type(kind: &str) -> bool {
    matches!(
        kind,
        "string" | "int" | "float" | "bool" | "uuid" | "email" | "handle" | "money" | "duration"
    ) || crate::domain::TYPES.contains(&kind)
}

/// The declared fields a page may show again: not hidden, not private, and
/// one value or a list of them. It follows from the declaration only.
pub fn showable(ty: &str, rules: &[Rule]) -> Vec<String> {
    let Some(found) = rule(ty, rules) else {
        return vec![];
    };
    let members: Vec<&Rule> = match found.base {
        "union" => found
            .fields
            .values()
            .filter_map(|k| rule(k, rules))
            .collect(),
        _ => vec![found],
    };
    let open = |rule: &Rule, key: &str| {
        let kind = rule.fields.get(key);
        kind.is_none_or(|kind| rule.private(key).is_none() && shown(kind, true, rules))
    };
    let mut names: Vec<String> = members
        .iter()
        .filter(|rule| rule.base == "map")
        .flat_map(|rule| rule.fields.keys())
        .filter(|key| members.iter().all(|rule| open(rule, key)))
        .cloned()
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// How the language spells `list<…>` of the type named `item`.
pub fn list_name(item: &str, rules: &[Rule]) -> String {
    format!("list<{}>", name(item, rules))
}
