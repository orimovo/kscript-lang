//! Form reading. A form sends only text, so the declared type decides what
//! each field becomes. A typed handler whose body is a form, `T.fromForm`
//! and the inputs of a component action read by these rules. Everything else
//! stays strict: no other text becomes a number.
use crate::{
    Name,
    gc::Shared,
    mapped,
    refinement::{Failure, MAX_FAILURES, Rule, name, owned, rule_id},
    runtime,
    values::{Val, distinct},
};

/// Digits on each side of the point of a decimal number.
const DIGITS: usize = 15;

/// `hidden T?` without its marks, and whether it takes null.
pub(crate) fn bare(kind: &str) -> (&str, bool) {
    let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
    (kind.trim_end_matches('?'), kind.ends_with('?'))
}

fn rule<'a>(kind: &str, rules: &'a [Rule]) -> Option<&'a Rule> {
    rules.get(rule_id(kind)?)
}

/// The type of the items, if `kind` is a list. An untyped `list` holds `any`.
pub(crate) fn item<'a>(kind: &'a str, rules: &'a [Rule]) -> Option<&'a str> {
    if kind == "list" {
        return Some("any");
    }
    if let Some(item) = kind.strip_suffix("[]") {
        return Some(item);
    }
    // A set is sent as a list is. Its check puts it in order.
    let rule = rule(kind, rules).filter(|rule| matches!(rule.base, "list" | "set"))?;
    rule.fields.get("#item").map(Name::as_str)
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
        // Or one file: a value that only the file declaring its type can make.
        Val::Map(ref items) if items.proof() > 1 => Val::List(Shared::new(vec![value])),
        Val::List(items) => Val::List(Shared::new(items.iter().cloned().map(one).collect())),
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

/// Whether a form says something about this field by sending nothing for it.
#[cfg(feature = "host")]
pub(crate) fn by_absence(kind: &str, rules: &[Rule]) -> bool {
    let (plain, _) = bare(kind);
    item(plain, rules).is_some() || rule(plain, rules).map_or(plain, |rule| rule.base) == "bool"
}

/// The fields of `rule` in `sent`, in the order sent, then those that it did
/// not send. A name it does not declare is dropped, so a spread never carries
/// `role=admin`.
fn fields(sent: &crate::values::Entries, rule: &Rule, rules: &[Rule]) -> crate::values::Entries {
    let given = sent
        .keys()
        .filter_map(|k| Some((k.as_str(), rule.fields.get(k.as_str())?.as_str())));
    let unsent = rule
        .fields
        .iter()
        .filter(|(k, _)| !sent.contains_key(k.as_str()))
        .map(|(k, kind)| (k.as_str(), kind.as_str()));
    crate::values::entries(given.chain(unsent).filter_map(|(key, kind)| {
        let value = sent.get(key);
        // Refused by the check, and never filled in here.
        if rule.private(key).is_some() {
            return Some((owned(key), value?.clone()));
        }
        let nullable = kind.ends_with('?');
        let value = match value.filter(|value| !(nullable && blank(value))) {
            Some(value) => convert(value.clone(), kind, rules),
            None if rule.optional.contains(key) => return None,
            None if nullable => Val::Null,
            None => unticked(kind, rules)?,
        };
        Some((owned(key), value))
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
    for (key, kind) in record.fields.iter() {
        let value = match sent.get(key.as_str()) {
            // Left blank, as in any other form.
            Some(value) if kind.ends_with('?') && blank(value) => Val::Null,
            Some(value) => convert(value.clone(), kind, rules),
            None => match unticked(kind, rules) {
                Some(value) => value,
                None => continue,
            },
        };
        read.insert(owned(key), value);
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
        Some(rule) => {
            let plain = rule.fields.keys().all(|key| key.starts_with('#'));
            !rule.hidden && plain && value_type(rule.base)
        }
        None => value_type(kind),
    }
}

pub(crate) fn value_type(kind: &str) -> bool {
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
    let names = members
        .iter()
        .filter(|rule| rule.base == "map")
        .flat_map(|rule| rule.fields.keys())
        .filter(|key| members.iter().all(|rule| open(rule, key)));
    distinct(names)
        .into_iter()
        .map(|name| owned(name))
        .collect()
}

/// How the language spells `list<…>` of the type named `item`.
pub fn list_name(item: &str, rules: &[Rule]) -> String {
    format!("list<{}>", name(item, rules))
}

/// Values one `ask` line may name.
const ASKED: usize = 100;

/// `failure` and what more is wrong, or null when nothing is.
fn together(failure: Val, more: &[Failure]) -> Val {
    match more {
        [] => failure,
        [first, ..] if failure == Val::Null => runtime::type_failure(&first.code, more),
        _ => runtime::with_failures(failure, more),
    }
}

/// Whether a failure names `field`, by its path or as part of a broken rule.
/// `field` is the path of a mapped field.
fn named(failures: &[Val], field: &str) -> bool {
    let is = |value: &Val| matches!(value, Val::Str(text) if &**text == field);
    failures.iter().any(|failure| {
        let Val::Map(failure) = failure else {
            return true;
        };
        let path = match failure.get("path") {
            Some(Val::Str(path)) => {
                let rest = path.strip_prefix(field);
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
            }
            _ => true,
        };
        path || matches!(failure.get("fields"), Some(Val::List(names)) if names.iter().any(is))
    })
}

/// The type a failure of `field` expects, as every other failure spells it.
fn declared(record: &Rule, field: &str, rules: &[Rule]) -> String {
    let kind = record.fields.get(field).map_or("", Name::as_str);
    match record.optional.contains(field) {
        true => name(kind.trim_end_matches('?'), rules),
        false => name(kind, rules),
    }
}

/// The name of `field` for whoever sent the body.
fn sender(mapping: Option<&str>, field: &str, rules: &[Rule]) -> String {
    mapping.map_or_else(|| field.into(), |id| mapped::key(id, field, rules))
}

/// What the `ask` lines of a body may ask. `input` is `[sent, how, failure]`
/// and `spec` the body's type with the field of each line. The answer is
/// `[failure, whether anything is asked, values…]`, where a line's values are
/// a list, or null when its field did not arrive or did not pass its rules.
/// A field is read again exactly as the whole body was: `how` says how. With
/// no failure the body is what the checks made of it.
pub fn planned(input: Val, spec: &str, rules: &[Rule]) -> Result<Val, String> {
    let mut fields = spec.split(' ');
    let ty = fields.next().unwrap_or_default();
    let record = rule(ty, rules).ok_or("KS_TYPE")?;
    let Val::List(parts) = &input else {
        return Err("KS_TYPE".into());
    };
    let [sent, Val::Str(how), failure] = &parts[..] else {
        return Err("KS_TYPE".into());
    };
    let known = match failure {
        Val::Map(failure) => match failure.get("errors") {
            Some(Val::List(errors)) => &errors[..],
            _ => return Err("KS_TYPE".into()),
        },
        _ => &[],
    };
    let checked = *failure == Val::Null;
    let mapping = how.strip_prefix('=');
    let body = match (&**how, mapping) {
        _ if checked => sent.clone(),
        ("&", _) => read(sent.clone(), ty, rules),
        ("~", _) => runtime::texts(sent.clone(), ty, rules),
        (_, Some(id)) => mapped::fields(sent, id, rules)?,
        _ => sent.clone(),
    };
    let passed = |field: &str| {
        let (Val::Map(body), Some(kind)) = (&body, record.fields.get(field)) else {
            return None;
        };
        // Past the bound a failure may be left out, so nothing is sure.
        if known.len() >= MAX_FAILURES || named(known, &sender(mapping, field, rules)) {
            return None;
        }
        let value = body.get(field)?.clone();
        match checked {
            true => Some(value),
            false => crate::refinement::dropped(Rule::kind(kind, value, rules, 0, true)),
        }
    };
    let mut wrong: Vec<Failure> = vec![];
    let mut values = vec![];
    for field in fields {
        let value = passed(field).unwrap_or(Val::Null);
        // What cannot be asked about is wrong. A check left out is no pass.
        let code = match &value {
            Val::Hidden(_) => Some("KS_HIDDEN"),
            Val::List(items) if items.len() > ASKED => Some("KS_REFINEMENT"),
            _ => None,
        };
        if let Some(code) = code
            && let path = sender(mapping, field, rules)
            && !wrong.iter().any(|w| w.path == path)
        {
            wrong.push(Failure {
                path,
                expected: declared(record, field, rules),
                code: code.into(),
                fields: vec![],
                rule: "",
                message: String::new(),
            });
        }
        values.push(match value {
            _ if code.is_some() => Val::Null,
            Val::Null => Val::Null,
            Val::List(items) if items.is_empty() => Val::Null,
            list @ Val::List(_) => list,
            value => Val::List(Shared::new(vec![value])),
        });
    }
    let any = values.iter().any(|value| *value != Val::Null);
    let mut plan = vec![together(failure.clone(), &wrong), Val::Bool(any)];
    plan.append(&mut values);
    Ok(Val::List(Shared::new(plan)))
}

/// `[failure, answers…, how]` as the failure that all of it makes, or null. `spec`
/// is the body's type with `field:word` for each line. Without one the body
/// was not asked about, because too much was asked before.
pub fn answered(input: Val, spec: &str, rules: &[Rule]) -> Result<Val, String> {
    let mut lines = spec.split(' ');
    let fault = |path: &str, expected: String, code: &str| Failure {
        path: path.into(),
        expected,
        code: code.into(),
        fields: vec![],
        rule: "",
        message: String::new(),
    };
    let Some(record) = lines.next().and_then(|ty| rule(ty, rules)) else {
        return Ok(together(Val::Null, &[fault("", String::new(), LIMIT)]));
    };
    let Val::List(parts) = &input else {
        return Err("KS_TYPE".into());
    };
    let (failure, answers) = parts.split_first().ok_or("KS_TYPE")?;
    let mapping = match parts.last() {
        Some(Val::Str(how)) => how.strip_prefix('='),
        _ => None,
    };
    let refused = lines
        .zip(answers)
        .filter(|(_, answer)| **answer != Val::Bool(true))
        .map(|(line, _)| {
            let (field, word) = line.split_once(':').unwrap_or((line, ""));
            let path = sender(mapping, field, rules);
            fault(&path, declared(record, field, rules), word)
        });
    let refused: Vec<Failure> = refused.collect();
    Ok(together(failure.clone(), &refused))
}

/// The code of a body nobody was asked about.
const LIMIT: &str = "limit";
