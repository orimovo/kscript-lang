//! What a failed check compared, written as a person would write the values.
use crate::values::Val;
use std::cell::RefCell;

/// The most characters of one value that a report shows.
const MOST: usize = 2000;

/// Both sides of a comparison that did not hold.
pub struct Sides {
    pub left: String,
    pub right: String,
    pub operator: String,
}

thread_local! {
    static SIDES: RefCell<Option<Sides>> = const { RefCell::new(None) };
}

/// The comparison directly inside an `assert`.
pub fn compare(left: Val, operator: &str, right: Val) -> Result<Val, String> {
    let (a, b) = (left.clone(), right.clone());
    let held = left.binary(operator, right)?;
    if held == Val::Bool(false) {
        SIDES.set(Some(Sides {
            left: literal(&a),
            right: literal(&b),
            operator: operator.to_owned(),
        }));
    }
    Ok(held)
}

/// Takes them, so that they never describe a later failure.
pub fn sides() -> Option<Sides> {
    SIDES.take()
}

/// What the exception that ended a test compared.
#[cfg(feature = "testing")]
pub struct Thrown {
    /// The type that the helpers of `kscript/test` throw.
    pub failure: bool,
    pub expected: Option<String>,
    pub actual: Option<String>,
    /// Why `test.skip` of `kscript/test` ended the test.
    pub skipped: Option<String>,
    /// The names in the table that the runner asked for.
    pub rows: Option<Vec<Option<String>>>,
}

#[cfg(feature = "testing")]
thread_local! {
    static THROWN: RefCell<Option<Thrown>> = const { RefCell::new(None) };
}

/// Notes an exception that no handler takes. Only `kscript test` asks for it.
#[cfg(feature = "testing")]
#[cold]
pub fn threw(value: &Val) {
    let kind = |expected| matches!(value.field("type"), Ok(Val::Str(name)) if &*name == expected);
    let failure = kind("TestFailure");
    let text = |value: &Val, field| match value.field(field) {
        Ok(Val::Str(text)) => Some(text.to_string()),
        _ => None,
    };
    let skipped = kind("TestSkipped").then(|| text(value, "message").unwrap_or_default());
    let rows = match value.field("rows") {
        Ok(Val::List(rows)) if kind("TestRows") => {
            Some(rows.iter().map(|row| text(row, "name")).collect())
        }
        _ => None,
    };
    let side = |name| {
        let Val::Map(fields) = value else { return None };
        fields.get(name).filter(|_| failure).map(literal)
    };
    THROWN.set(Some(Thrown {
        failure,
        expected: side("expected"),
        actual: side("actual"),
        skipped,
        rows,
    }));
}

/// Takes it, so that it never describes a later failure.
#[cfg(feature = "testing")]
pub fn thrown() -> Option<Thrown> {
    THROWN.take()
}

/// Whether a character turns the direction of a terminal's text.
pub(crate) fn turns(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One bounded line. Text stands in quotes, so `"4"` and `4` differ.
pub fn literal(value: &Val) -> String {
    let mut line = Line {
        text: String::new(),
        left: MOST,
    };
    if line.value(value).is_none() {
        line.text.push('…');
    }
    line.text
}

struct Line {
    text: String,
    left: usize,
}

impl Line {
    fn push(&mut self, text: &str) -> Option<()> {
        for c in text.chars() {
            self.left = self.left.checked_sub(1)?;
            self.text.push(c);
        }
        Some(())
    }

    fn quoted(&mut self, text: &str) -> Option<()> {
        self.push("\"")?;
        for c in text.chars() {
            match c {
                '\n' => self.push("\\n"),
                '\r' => self.push("\\r"),
                '\t' => self.push("\\t"),
                '"' | '\\' | '{' => self.push(&format!("\\{c}")),
                c if c.is_control() || turns(c) || matches!(c, '\u{2028}' | '\u{2029}') => {
                    self.push(&c.escape_unicode().to_string())
                }
                c => self.push(c.encode_utf8(&mut [0; 4])),
            }?;
        }
        self.push("\"")
    }

    fn value(&mut self, value: &Val) -> Option<()> {
        match value {
            Val::Str(s) | Val::Uuid(s) | Val::Handle(s) | Val::Email(s) | Val::Path(s) => {
                self.quoted(s)
            }
            Val::Native(native) => self.quoted(&native.to_string()),
            Val::Bytes(bytes) => self.push(&format!("<{} bytes>", bytes.len())),
            Val::List(items) => {
                self.push("[")?;
                for (i, item) in items.iter().enumerate() {
                    self.push(if i > 0 { ", " } else { "" })?;
                    self.value(item)?;
                }
                self.push("]")
            }
            Val::Map(items) => {
                self.push("{")?;
                for (i, (key, item)) in items.iter().enumerate() {
                    self.push(if i > 0 { ", " } else { "" })?;
                    let plain = key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                    match plain {
                        true => self.push(key),
                        false => self.quoted(key),
                    }?;
                    self.push(": ")?;
                    self.value(item)?;
                }
                self.push("}")
            }
            // Its text is its literal, and a hidden one is masked.
            other => self.push(&other.text()),
        }
    }
}
