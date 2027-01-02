//! Failures that a program can catch by their name. A mistake in a value is
//! caught only where a `catch` names it. What goes wrong outside the program,
//! such as a missing file, is caught like any exception.
use crate::{
    gc::Shared,
    runtime::{self, Place},
    values::Val,
};

/// The mistakes in a value. No `error` of a program can have such a name.
/// `Limit` is a limit of one call, never one of the whole run.
pub const NAMES: [&str; 5] = ["Index", "Key", "Limit", "Math", "Null"];

/// What `catch IO` takes too.
#[allow(dead_code)]
pub const FILES: [&str; 2] = ["FileExists", "FileNotFound"];

/// Marks a value that the runtime made for a mistake or for a failure outside.
/// A write clears it, and no program can set it.
const MISTAKE: u32 = 1 << 29;
const OUTSIDE: u32 = 1 << 28;

/// What a program calls a failure, and what it says.
fn mistake(code: &str, null: bool) -> Option<(&'static str, &'static str)> {
    Some(match code {
        "KS_FIELD" | "KS_METHOD" | "KS_OPERATOR" | "KS_COMPARE" | "KS_INDEX" if null => {
            ("Null", "The value is null")
        }
        "KS_INDEX" => ("Index", "Index out of range"),
        "KS_KEY" => ("Key", "Missing map key"),
        "KS_DIV_ZERO" => ("Math", "Division by zero"),
        "KS_OVERFLOW" => ("Math", "Number out of range"),
        _ => return None,
    })
}

/// What stopped a program, for one that has no list of all codes.
#[allow(dead_code)]
pub fn said(code: &str) -> &'static str {
    mistake(code, false).map_or("", |(_, said)| said)
}

/// Whether `caught` makes a value of this failure.
#[allow(dead_code)]
pub fn known(code: &str, null: bool) -> bool {
    mistake(code, null).is_some()
        || any_catch(code)
        || code == STOPPED && crate::meter::tidy::pending()
}

/// A value that does not fit its type, or two amounts of different
/// currencies. The data of a run causes it, so any `catch` that takes `Type`
/// does, without a name.
const VALUES: [&str; 24] = [
    "KS_CIDR",
    "KS_CURRENCY",
    "KS_DATE",
    "KS_DATETIME",
    "KS_DAYS",
    "KS_DECIMAL",
    "KS_NUMBER",
    "KS_DURATION",
    "KS_DURATION_PRECISION",
    "KS_EMAIL",
    "KS_ENUM",
    "KS_HANDLE",
    "KS_HEX",
    "KS_IP",
    "KS_IP_VERSION",
    "KS_MAC",
    "KS_MONEY",
    "KS_MONEY_PRECISION",
    "KS_PORT",
    "KS_REFINEMENT",
    "KS_REGEX",
    "KS_SEMVER",
    "KS_SEMVER_RANGE",
    "KS_UUID",
];

/// Whether a handler that names no mistake takes this one too.
pub fn any_catch(code: &str) -> bool {
    VALUES.contains(&code) || matches!(code, "KS_UUID_VERSION" | "KS_UUID_VARIANT" | "KS_SLUG")
}

/// The code of a run that Ctrl+C stopped.
const STOPPED: &str = "KS_CANCELLED";

fn text(value: &str) -> Val {
    Val::Str(value.into())
}

fn made(fields: Vec<(&str, Val)>, mark: u32) -> Val {
    let fields = fields
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value));
    Val::Map(Shared::new(crate::values::entries(fields)).with_mark(mark))
}

/// The mistake `code` as a value. `places` has where it happened and then each
/// caller.
#[cold]
#[inline(never)]
pub fn caught(code: &str, null: bool, places: Vec<Place>) -> Option<Val> {
    let value = if any_catch(code) {
        let said = crate::values::currency_said().filter(|_| code == "KS_CURRENCY");
        let said = said.unwrap_or("Invalid value type");
        let entry = made(vec![("code", text(code)), ("path", text(""))], 0);
        made(
            vec![
                ("type", text("Type")),
                ("message", text(said)),
                ("code", text(code)),
                (
                    "errors",
                    Val::List(Shared::new([entry].into_iter().collect())),
                ),
            ],
            OUTSIDE,
        )
    } else {
        let (kind, said) = match code {
            // No name catches it, so only a `finally` takes it on the way out.
            STOPPED if crate::meter::tidy::take() => ("#stop", "Stopped with Ctrl+C"),
            _ => mistake(code, null)?,
        };
        made(
            vec![
                ("type", text(kind)),
                ("message", text(said)),
                ("code", text(code)),
            ],
            MISTAKE,
        )
    };
    runtime::first(&value, places.into_iter());
    Some(value)
}

/// A marked limit, or a call too deep, as a value.
#[cold]
#[inline(never)]
pub fn limit(said: &str, places: Vec<Place>) -> Val {
    let value = made(
        vec![
            ("type", text("Limit")),
            ("message", text(said)),
            ("code", text(runtime::LIMIT)),
        ],
        MISTAKE,
    );
    runtime::first(&value, places.into_iter());
    value
}

/// `err->where()`: where a failure happened, and the calls from the handler to
/// there, the nearest first. `table` says where each was written. Null in a
/// program that names no places.
#[allow(dead_code)]
#[cold]
#[inline(never)]
pub fn came(places: &[Place], table: &str) -> Val {
    let mut found = places.iter().filter_map(|&place| {
        let at = crate::words::written(table, place)?;
        let fields = vec![
            ("file", text(&at.file.replace('\\', "/"))),
            ("line", Val::Int(at.line())),
            ("column", Val::Int(at.column())),
        ];
        Some((fields, at.name))
    });
    let Some((mut first, _)) = found.next() else {
        return Val::Null;
    };
    let calls = found.map(|(mut fields, name)| {
        fields.push(("function", text(name)));
        made(fields, 0)
    });
    first.push(("calls", Val::List(Shared::new(calls.collect()))));
    made(first, 0)
}

/// A currency has two ways to fail, and the failure says which it was.
#[cold]
pub fn which_currency(failure: Val) -> Val {
    let (Val::Map(fields), Some(said)) = (&failure, crate::values::currency_said()) else {
        return failure;
    };
    let mut fields = (**fields).clone();
    fields.insert("message".into(), text(said));
    Val::Map(Shared::new(fields))
}

/// A refused value keeps its code when a handler passes it on. `at` names the
/// field of a constructor that it was given to.
pub fn refused(failure: Val, at: Option<&str>) -> Val {
    let Val::Map(fields) = failure else {
        return failure;
    };
    let mut fields = (*fields).clone();
    if let Some(at) = at {
        let below = |fields: &mut crate::values::Entries| {
            let path = match fields.get("path") {
                // The place in a list or a map follows the name as it is.
                Some(Val::Str(path)) if path.starts_with('[') => format!("{at}{}", &**path),
                Some(Val::Str(path)) if !path.is_empty() => format!("{at}.{}", &**path),
                _ => at.to_owned(),
            };
            fields.insert("path".into(), text(&path));
        };
        below(&mut fields);
        if let Some(Val::List(all)) = fields.get("errors") {
            let all = all.iter().cloned().map(|entry| match entry {
                Val::Map(entry) => {
                    let mut entry = (*entry).clone();
                    below(&mut entry);
                    Val::Map(Shared::new(entry))
                }
                other => other,
            });
            let all = Val::List(Shared::new(all.collect()));
            fields.insert("errors".into(), all);
        }
    }
    Val::Map(Shared::new(fields).with_mark(OUTSIDE))
}

/// Whether `code` says that a value did not fit its type or rule.
pub fn unfit(code: &str) -> bool {
    code == "KS_TYPE" || any_catch(code)
}

/// Marks `value` as one that the runtime made, so that it keeps its code.
pub fn keeps_code(value: Val) -> Val {
    match value {
        Val::Map(fields) => Val::Map(fields.with_mark(OUTSIDE)),
        other => other,
    }
}

/// Whether only a `catch` that names it takes this value.
pub fn named_only(value: &Val) -> bool {
    matches!(value, Val::Map(fields) if fields.mark() == MISTAKE)
}

/// The code of a value that the runtime made. It ends a run that nobody saves.
pub fn code_of(value: &Val) -> Option<String> {
    match value {
        Val::Map(fields) if matches!(fields.mark(), MISTAKE | OUTSIDE) => {
            match fields.get("code") {
                Some(Val::Str(code)) => Some(code.to_string()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The handler that takes a failure: the innermost, or for a mistake the
/// innermost that asked for those.
pub fn landing<T>(guards: &mut Vec<(T, bool)>, value: &Val) -> Option<T> {
    let mistake = named_only(value);
    while let Some((guard, all)) = guards.pop() {
        if all || !mistake {
            return Some(guard);
        }
    }
    None
}

/// How many operands a call of the host has, and how many of the first of them
/// name a file. The second of two is the new one.
fn files(call: &str) -> (usize, usize) {
    match call {
        "hostRead" | "hostFileInfo" | "hostStat" | "hostCreated" | "hostCreateFolder" => (1, 1),
        "hostWrite" | "hostList" | "hostReplace" | "hostAppend" | "hostDelete" => (2, 1),
        "hostReadBytes" => (3, 1),
        "hostReadLines" => (4, 1),
        "hostCopy" | "hostMove" => (2, 2),
        _ => (0, 0),
    }
}

/// Runs a call of the host. A failure of the outside is also given as a value,
/// with the path as the program wrote it and never where that leads.
#[allow(dead_code)]
#[inline(never)]
pub fn outside(
    call: &str,
    stack: &mut Vec<Val>,
    run: impl FnOnce(&mut Vec<Val>) -> Result<Val, String>,
) -> Result<Val, (String, Option<Val>)> {
    let (operands, names) = files(call);
    let from = stack.len().saturating_sub(operands);
    let written: Vec<Val> = stack[from..].iter().take(names).cloned().collect();
    run(stack).map_err(|code| {
        let (kind, said) = match &*code {
            "KS_FILE_MISSING" => ("FileNotFound", "No such file or folder"),
            "KS_EXISTS" => ("FileExists", "Destination file already exists"),
            "KS_NOT_EMPTY" => ("FileExists", "Folder is not empty"),
            "KS_IO" => ("IO", "Input or output failed"),
            "KS_FILE_CHANGED" => ("Conflict", "The file changed while it was being used"),
            "KS_PROCESS_TIMEOUT" => ("Timeout", "Program ran longer than its time limit"),
            _ => return (code, None),
        };
        if names == 0 && kind != "Timeout" {
            return (code, None);
        }
        let path = match written.as_slice() {
            [_, to] if kind == "FileExists" => to.clone(),
            [path, ..] => path.clone(),
            [] => Val::Null,
        };
        let fields = vec![
            ("type", text(kind)),
            ("message", text(said)),
            ("code", text(&code)),
            ("path", path),
        ];
        (code, Some(made(fields, OUTSIDE)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parity row 01-050. No test can change a file at the right moment.
    #[test]
    fn a_file_that_changed_is_a_conflict_to_catch() {
        let mut stack = vec![Val::Str("notes.txt".into())];
        let failed = outside("hostRead", &mut stack, |_| Err("KS_FILE_CHANGED".into()));
        let Err((code, Some(Val::Map(fields)))) = failed else {
            panic!("{failed:?}");
        };
        assert_eq!(code, "KS_FILE_CHANGED");
        let kind = fields.get("type");
        assert_eq!(kind, Some(&Val::Str("Conflict".into())));
        assert_eq!(fields.get("path"), Some(&Val::Str("notes.txt".into())));
    }
}
