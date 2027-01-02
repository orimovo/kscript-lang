//! What a person is told of a `Validation` or `Type` failure that nothing
//! caught: each entry of its `errors`, and never a value from it.
use crate::{runtime::shown, values::Val};
use std::cell::RefCell;

/// One entry of `errors`. A missing text is empty.
#[derive(Clone, Debug)]
pub struct Problem {
    pub path: String,
    pub code: String,
    pub expected: String,
    pub message: String,
    pub fields: Vec<String>,
}

/// The problems of one failure, and how many it has.
pub type Listed = (Vec<Problem>, usize);

/// How many are kept, how many of them a terminal shows, and the length of
/// each text.
const KEPT: usize = 64;
const SHOWN: usize = 16;
const LENGTH: usize = 256;

thread_local! {
    static LAST: RefCell<Option<(String, Listed)>> = const { RefCell::new(None) };
}

/// Keeps the problems of a failure that no handler takes.
#[cold]
pub fn note(failure: &Val, code: &str) {
    // A failure that the runtime made ends a run as the check it stands for
    // did, with its code and no list.
    let listed = listed(failure).filter(|_| crate::faults::code_of(failure).is_none());
    LAST.set(listed.map(|found| (code.to_owned(), found)));
}

/// The failure of a call where no type is written, of a method that needs a
/// right. It names the method as the call wrote it, and nothing of the value.
#[cold]
pub fn untyped(method: &str) -> String {
    let code = "KS_UNTYPED_CALL";
    let problem = Problem {
        path: shown(method, LENGTH),
        code: String::new(),
        expected: String::new(),
        message: "needs a right, so give the variable its type".into(),
        fields: vec![],
    };
    LAST.set(Some((code.to_owned(), (vec![problem], 1))));
    code.to_owned()
}

/// The failed check of what a picked method gave. The built-in did not run,
/// and nothing else would say so. `words` are the method and its result type.
#[cold]
pub fn picked(code: &str, words: &str) {
    let (method, gives) = words.split_once(' ').unwrap_or((words, "another type"));
    let message = format!("ran in place of the built-in, and gives {gives}");
    let problem = Problem {
        path: shown(method, LENGTH),
        code: String::new(),
        expected: String::new(),
        message: shown(&message, LENGTH),
        fields: vec![],
    };
    LAST.set(Some((code.to_owned(), (vec![problem], 1))));
}

/// A handler took the failure after all, such as one of a `parallel` branch
/// that found none of its own.
pub fn forget() {
    LAST.take();
}

/// Runs `f` without losing the problems that were noted before.
pub(crate) fn aside<T>(f: impl FnOnce() -> T) -> T {
    let last = LAST.take();
    let out = f();
    LAST.set(last);
    out
}

/// The problems of the failure that ended a run with `code`.
pub fn take(code: &str) -> Listed {
    let last = LAST.take().filter(|(of, _)| of == code);
    last.map(|(_, found)| found).unwrap_or_default()
}

fn listed(failure: &Val) -> Option<Listed> {
    let Val::Map(fields) = failure else {
        return None;
    };
    let Some(Val::Str(kind)) = fields.get("type") else {
        return None;
    };
    let Some(Val::List(all)) = fields
        .get("errors")
        .filter(|_| matches!(&**kind, "Validation" | "Type"))
    else {
        return None;
    };
    let entries = all.iter().filter(|entry| matches!(entry, Val::Map(_)));
    Some((
        entries.clone().take(KEPT).filter_map(problem).collect(),
        entries.count(),
    ))
}

/// Hidden text is no `Val::Str`, so it is left out.
fn problem(entry: &Val) -> Option<Problem> {
    let Val::Map(entry) = entry else {
        return None;
    };
    let line = |value: Option<&Val>| match value {
        Some(Val::Str(text)) => shown(text, LENGTH),
        _ => String::new(),
    };
    let text = |name: &str| line(entry.get(name));
    let code = text("code");
    // The type of a private field is as private as the field.
    let expected = if code == "KS_PRIVATE" {
        String::new()
    } else {
        text("expected")
    };
    let mut fields = vec![];
    if let Some(Val::List(names)) = entry.get("fields") {
        fields.extend(names.iter().take(SHOWN).map(|name| line(Some(name))));
        fields.retain(|name| !name.is_empty());
    }
    Some(Problem {
        path: text("path"),
        expected: expected
            .strip_prefix("hidden ")
            .unwrap_or(&expected)
            .to_owned(),
        message: text("message"),
        code,
        fields,
    })
}

/// `items[0].price: expected float`, for a terminal.
pub fn lines((found, all): &Listed) -> Vec<String> {
    let mut lines: Vec<_> = found.iter().take(SHOWN).map(line).collect();
    if *all > lines.len() {
        lines.push(format!("{} more", all - lines.len()));
    }
    lines
}

fn line(problem: &Problem) -> String {
    let between = !problem.fields.is_empty();
    let path = match problem.path.as_str() {
        _ if between => problem.fields.join(", "),
        "" => "the whole value".into(),
        path => path.into(),
    };
    // What a form refused has a code of its own, such as `unique`.
    let own = !problem.code.is_empty() && !problem.code.starts_with("KS");
    let text = match problem.message.as_str() {
        "" if between => "a rule between these fields",
        // The code of a missing field, which would have named its type.
        "" if problem.code == "KS_FIELD" && problem.expected.is_empty() => "no such field",
        "" if own || problem.expected.is_empty() => &problem.code,
        "" => return format!("{path}: expected {}", problem.expected),
        message => message,
    };
    format!("{path}: {text}")
}
